//! "Timers": UI timers of the conductor with their real precision.
//!
//! Everything starts stopped, so the page is idle at rest. Each timer is a
//! `TaskHandle` owned by the page: stopping drops it, and leaving the page
//! drops them all (and cancels the page token). The texts change only when a
//! timer fires: the job reads `timer::current_fire()` (deadline and start on
//! the conductor clock), folds it into a fixed `TimerStats` and writes one
//! graph signal.
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::core::conductor::timer::{
    current_fire, retry_with_backoff, BackoffPolicy, RetryError, TimerStats,
};
use iron_engine_ui::core::conductor::TaskHandle;
use iron_engine_ui::prelude::*;
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Wake, Waker};
use std::time::Duration;

/// Periods of the three intervals of the page.
pub const INTERVALS_MS: [u64; 3] = [16, 100, 1_000];
/// Delay of the one-shot timer.
pub const ONE_SHOT_MS: u64 = 500;
/// Backoff of the retry demo: 100 ms, doubling, at most 5 attempts.
pub const RETRY_POLICY: BackoffPolicy = BackoffPolicy {
    initial_delay: Duration::from_millis(100),
    factor: 2.0,
    max_delay: Duration::from_secs(2),
    max_attempts: 5,
    jitter: None,
};

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Milliseconds with two decimals (a decimal comma in Portuguese).
pub fn ms_text(duration: Option<Duration>) -> String {
    match duration {
        Some(d) => {
            let text = format!("{:.2}", d.as_secs_f64() * 1000.0);
            if is_pt() {
                text.replace('.', ",")
            } else {
                text
            }
        }
        None => "—".to_owned(),
    }
}

/// One line of live statistics: fires, mean/p50/p95/max lateness, coalesced.
pub fn describe(name: &str, state: &str, stats: &TimerStats) -> String {
    let Some(slot) = stats.slots().next() else {
        return if is_pt() {
            format!("{name} · {state} · nenhum disparo ainda")
        } else {
            format!("{name} · {state} · no fires yet")
        };
    };
    let l = &slot.lateness;
    let early = if slot.early > 0 {
        if is_pt() {
            format!(" · {} ADIANTADOS", slot.early)
        } else {
            format!(" · {} EARLY", slot.early)
        }
    } else {
        String::new()
    };
    if is_pt() {
        format!(
            "{name} · {state} · {} disparos · atraso médio {} ms · p50 {} · p95 {} · máx {} ms · {} agrupados{early}",
            slot.fires,
            ms_text(l.mean()),
            ms_text(l.percentile(50.0)),
            ms_text(l.percentile(95.0)),
            ms_text(l.max()),
            slot.coalesced,
        )
    } else {
        format!(
            "{name} · {state} · {} fires · mean lateness {} ms · p50 {} · p95 {} · max {} ms · {} coalesced{early}",
            slot.fires,
            ms_text(l.mean()),
            ms_text(l.percentile(50.0)),
            ms_text(l.percentile(95.0)),
            ms_text(l.max()),
            slot.coalesced,
        )
    }
}

/// Minimal executor for one future on the UI thread: waking it posts one
/// job (coalesced) that polls it. Works the same natively and on the web; a
/// `sleep` inside it is driven by the UI conductor's timer queue.
struct UiTask {
    future: Mutex<Option<Pin<Box<dyn Future<Output = ()> + Send>>>>,
    main: MainHandle,
    queued: AtomicBool,
}

impl Wake for UiTask {
    fn wake(self: Arc<Self>) {
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        let task = self.clone();
        if self.main.post(move |_| task.poll()).is_err() {
            self.queued.store(false, Ordering::Release);
        }
    }
}

impl UiTask {
    fn spawn(main: MainHandle, future: impl Future<Output = ()> + Send + 'static) -> Arc<Self> {
        let task = Arc::new(Self {
            future: Mutex::new(Some(Box::pin(future))),
            main,
            queued: AtomicBool::new(false),
        });
        Waker::from(task.clone()).wake();
        task
    }
    fn poll(self: &Arc<Self>) {
        self.queued.store(false, Ordering::Release);
        let waker = Waker::from(self.clone());
        let mut cx = Context::from_waker(&waker);
        let mut slot = lock(&self.future);
        if let Some(future) = slot.as_mut() {
            if future.as_mut().poll(&mut cx).is_ready() {
                *slot = None;
            }
        }
    }
    /// Drops the future now (and with it its pending sleep timer).
    fn cancel(&self) {
        let future = lock(&self.future).take();
        drop(future);
    }
}

/// Timers owned by the page; dropping it (page unmounted) cancels them all.
#[derive(Default)]
struct PageTimers {
    intervals: [Option<TaskHandle>; 3],
    once: Option<TaskHandle>,
    retry: Option<Arc<UiTask>>,
}

impl PageTimers {
    fn stop_all(&mut self) {
        self.intervals = Default::default();
        self.once = None;
        if let Some(task) = self.retry.take() {
            task.cancel();
        }
    }
}

impl Drop for PageTimers {
    fn drop(&mut self) {
        self.stop_all();
    }
}

fn no_host() -> String {
    tr("No host: run the gallery as an app or in the browser.").to_owned()
}

fn interval_name(ms: u64) -> String {
    if is_pt() {
        format!("Intervalo de {ms} ms")
    } else {
        format!("{ms} ms interval")
    }
}

fn one_shot_name() -> String {
    if is_pt() {
        format!("Disparo único de {ONE_SHOT_MS} ms")
    } else {
        format!("{ONE_SHOT_MS} ms one-shot")
    }
}

fn start_label(ms: u64) -> String {
    if is_pt() {
        format!("Iniciar {ms} ms")
    } else {
        format!("Start {ms} ms")
    }
}

fn stop_label(ms: u64) -> String {
    if is_pt() {
        format!("Parar {ms} ms")
    } else {
        format!("Stop {ms} ms")
    }
}

pub const PAGE: Page = Page::new("timers",build_timers_demo,GallerySection::Animations,"Physics and curves","Timers","Intervals of 16, 100 and 1000 ms, a one-shot timer and retry with growing waits and real lateness.","let tick = main.interval(Duration::from_millis(100), |_| {\n    let lateness = timer::current_fire().map(|f| f.lateness());\n})?;\n// dropping the handle (TaskHandle) cancels the timer\nlet once = main.run_after(Duration::from_millis(500), |_| {})?;");

pub fn build_timers_demo() -> Box<dyn Widget> {
    let scope = TaskScope::new();
    let page = scope.token();
    let owner = Owner::new();
    let timers = Rc::new(RefCell::new(PageTimers::default()));
    let interval_names = INTERVALS_MS.map(interval_name);
    let (labels, texts, once_text, retry_text) = owner.run(|| {
        (
            INTERVALS_MS.map(|ms| Signal::new(start_label(ms))),
            interval_names
                .clone()
                .map(|name| Signal::new(describe(&name, tr("stopped"), &TimerStats::new()))),
            Signal::new(describe(
                &one_shot_name(),
                tr("stopped"),
                &TimerStats::new(),
            )),
            Signal::new(String::from(tr(
                "Stopped. The simulated operation fails a few times; the wait doubles between attempts: 100, 200, 400, 800 ms.",
            ))),
        )
    });
    let stats: [Arc<Mutex<TimerStats>>; 3] = Default::default();
    let once_stats: Arc<Mutex<TimerStats>> = Arc::default();

    let mut root = FlexContainer::col();
    root.style.gap_row = CssValue::Dp(12.0);
    root.style.flex_shrink = 0.0;
    root.add_child(Md3Text::new(
        tr("UI timers (MainHandle::interval and run_after). Everything starts stopped: with the page at rest no timer exists and the host sleeps with no deadline. Lateness is measured on the conductor clock, from the deadline to the start of the job; the text only changes when a timer fires."),
    ));

    let mut controls = wrap_row(8.0);
    for (index, period_ms) in INTERVALS_MS.into_iter().enumerate() {
        let (label, text, name) = (labels[index], texts[index], interval_names[index].clone());
        let stats = stats[index].clone();
        let timers = timers.clone();
        let page = page.clone();
        controls.add_child(
            Md3Button::new(label, ButtonVariant::Tonal).with_on_click(move || {
                let mut owned = timers.borrow_mut();
                let Some(slot) = owned.intervals.get_mut(index) else {
                    return;
                };
                if slot.take().is_some() {
                    label.set(start_label(period_ms));
                    text.set(describe(&name, tr("stopped"), &lock(&stats)));
                    return;
                }
                let Some(main) = current_main_handle() else {
                    text.set(no_host());
                    return;
                };
                lock(&stats).clear();
                let (job_stats, job_name) = (stats.clone(), name.clone());
                let scheduled = main.interval_scoped(
                    &page,
                    Duration::from_millis(period_ms),
                    move |_: &mut dyn MainContext| {
                        let Some(fire) = current_fire() else {
                            return;
                        };
                        let line = {
                            let mut stats = lock(&job_stats);
                            stats.record(&fire);
                            describe(&job_name, tr("running"), &stats)
                        };
                        text.set(line);
                    },
                );
                match scheduled {
                    Ok(handle) => {
                        *slot = Some(handle);
                        label.set(stop_label(period_ms));
                        text.set(describe(&name, tr("running"), &TimerStats::new()));
                    }
                    Err(error) => text.set(if is_pt() {
                        format!("{name}: não foi possível agendar ({error}).")
                    } else {
                        format!("{name}: could not schedule ({error}).")
                    }),
                }
            }),
        );
    }
    {
        let timers = timers.clone();
        let page = page.clone();
        let once_stats = once_stats.clone();
        let name = one_shot_name();
        controls.add_child(
            Md3Button::new(
                if is_pt() {
                    format!("Disparo único em {ONE_SHOT_MS} ms")
                } else {
                    format!("One-shot in {ONE_SHOT_MS} ms")
                },
                ButtonVariant::Tonal,
            )
            .with_on_click(move || {
                let Some(main) = current_main_handle() else {
                    once_text.set(no_host());
                    return;
                };
                let (job_stats, job_name) = (once_stats.clone(), name.clone());
                let scheduled = main.run_after_scoped(
                    &page,
                    Duration::from_millis(ONE_SHOT_MS),
                    move |_: &mut dyn MainContext| {
                        let Some(fire) = current_fire() else {
                            return;
                        };
                        let line = {
                            let mut stats = lock(&job_stats);
                            stats.record(&fire);
                            describe(&job_name, tr("fired"), &stats)
                        };
                        once_text.set(line);
                    },
                );
                match scheduled {
                    Ok(handle) => {
                        // Replacing a pending one cancels it.
                        timers.borrow_mut().once = Some(handle);
                        once_text.set(describe(&name, tr("scheduled"), &lock(&once_stats)));
                    }
                    Err(error) => once_text.set(if is_pt() {
                        format!("{name}: não foi possível agendar ({error}).")
                    } else {
                        format!("{name}: could not schedule ({error}).")
                    }),
                }
            }),
        );
    }
    {
        let timers = timers.clone();
        let names = interval_names.clone();
        let stats = stats.clone();
        let once_stats = once_stats.clone();
        controls.add_child(
            Md3Button::new(tr("Stop all"), ButtonVariant::Outlined).with_on_click(move || {
                timers.borrow_mut().stop_all();
                for (index, period_ms) in INTERVALS_MS.into_iter().enumerate() {
                    if let (Some(label), Some(text), Some(name), Some(stats)) = (
                        labels.get(index),
                        texts.get(index),
                        names.get(index),
                        stats.get(index),
                    ) {
                        label.set(start_label(period_ms));
                        text.set(describe(name, tr("stopped"), &lock(stats)));
                    }
                }
                once_text.set(describe(
                    &one_shot_name(),
                    tr("stopped"),
                    &lock(&once_stats),
                ));
            }),
        );
    }
    root.add_child(controls);
    let mut readouts = column(12.0);
    for text in texts {
        readouts.add_child(Md3Text::new(text));
    }
    readouts.add_child(Md3Text::new(once_text));
    root.add_child(section(
        tr("Readouts"),
        tr("Lateness measured on each fire; the text changes only when a timer fires."),
        readouts,
    ));

    let mut retry = FlexContainer::col();
    retry.style.gap_row = CssValue::Dp(12.0);
    retry.add_child(Md3Text::new(
        tr("timer::retry_with_backoff with a BackoffPolicy of 100 ms, factor 2 and 5 attempts. Each wait is a sleep woken by the UI timer queue."),
    ));
    let mut retry_controls = wrap_row(8.0);
    for (label, failures) in [
        ("Simulate: fails 2 times", 2u32),
        ("Simulate: always fails", u32::MAX),
    ] {
        let timers = timers.clone();
        let page = page.clone();
        retry_controls.add_child(
            Md3Button::new(tr(label), ButtonVariant::Tonal).with_on_click(move || {
                let Some(main) = current_main_handle() else {
                    retry_text.set(no_host());
                    return;
                };
                if let Some(previous) = timers.borrow_mut().retry.take() {
                    previous.cancel();
                }
                retry_text.set(tr("Starting…").to_owned());
                let task = UiTask::spawn(
                    main.clone(),
                    retry_run(main, page.child(), failures, retry_text),
                );
                timers.borrow_mut().retry = Some(task);
            }),
        );
    }
    retry.add_child(retry_controls);
    retry.add_child(Md3Text::new(retry_text));
    root.add_child(section(tr("Retry with growing wait"), "", retry));
    // The page keeps the scope, the owner and its timers alive; unmounting
    // drops all three: every timer leaves the queue.
    Box::new(StateObserver::new(root, move |_| {
        let _owned = (&scope, &owner, &timers);
    }))
}

/// The retry demo: an operation that fails `failures` times, retried with
/// [`RETRY_POLICY`]; each attempt and the real wait before it are written to
/// `text`.
async fn retry_run(
    main: MainHandle,
    token: CancellationToken,
    failures: u32,
    text: Signal<String>,
) {
    let start = main.now();
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let last = Arc::new(Mutex::new(None::<Duration>));
    let (op_lines, op_main) = (lines.clone(), main.clone());
    let result = retry_with_backoff(RETRY_POLICY, token, move |attempt| {
        let now = op_main.now().saturating_sub(start);
        let waited = lock(&last)
            .replace(now)
            .map(|before| now.saturating_sub(before));
        let failed = attempt <= failures;
        let mut line = if is_pt() {
            format!("Tentativa {attempt} em {} ms", ms_text(Some(now)))
        } else {
            format!("Attempt {attempt} at {} ms", ms_text(Some(now)))
        };
        if let Some(waited) = waited {
            let planned = RETRY_POLICY.delay_after(attempt - 1);
            line.push_str(&if is_pt() {
                format!(
                    " (espera planejada {} ms, real {} ms)",
                    ms_text(Some(planned)),
                    ms_text(Some(waited))
                )
            } else {
                format!(
                    " (planned wait {} ms, actual {} ms)",
                    ms_text(Some(planned)),
                    ms_text(Some(waited))
                )
            });
        }
        line.push_str(if failed {
            tr(": failed.")
        } else {
            tr(": succeeded.")
        });
        let summary = {
            let mut lines = lock(&op_lines);
            lines.push(line);
            lines.join("\n")
        };
        text.set(summary);
        std::future::ready(if failed {
            Err("simulated failure")
        } else {
            Ok(attempt)
        })
    })
    .await;
    let ending = match result {
        Ok(attempt) => {
            if is_pt() {
                format!("Concluído na tentativa {attempt}.")
            } else {
                format!("Done on attempt {attempt}.")
            }
        }
        Err(RetryError::Exhausted { attempts, .. }) => {
            if is_pt() {
                format!("Desistiu depois de {attempts} tentativas.")
            } else {
                format!("Gave up after {attempts} attempts.")
            }
        }
        Err(RetryError::Cancelled { attempts, .. }) => {
            if is_pt() {
                format!("Cancelado depois de {attempts} tentativas.")
            } else {
                format!("Cancelled after {attempts} attempts.")
            }
        }
        Err(other) => other.to_string(),
    };
    let mut lines = lock(&lines);
    lines.push(ending);
    text.set(lines.join("\n"));
}
