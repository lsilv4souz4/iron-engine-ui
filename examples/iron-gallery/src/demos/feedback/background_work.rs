//! "Background work" page: a worker with RemoteSignal and cancellation on
//! leave, and a `Resource` that loads slowly, with a time limit, with
//! retries or cancelled.
use crate::catalog::GallerySection;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{column, section, wrap};
use iron_engine_ui::prelude::*;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const PAGE: Page = Page::new("background_work",build_background_work_demo,GallerySection::Components,"Feedback and progress","Background work","A worker reports progress through RemoteSignal, without the host, and cancels when the page is left.","let progress = Signal::new(0.0_f32);\nlet remote = progress.remote_scoped(&main_handle, scope.token());\nconductor::spawn_dedicated(\"export\", move || {\n    for step in 1..=50 {\n        if remote.set(step as f32 / 50.0).is_err() { return; } // page unmounted\n    }\n});");

/// A worker thread reports progress through `RemoteSignal`s. It
/// receives two remote writers and a cancellation token; it never sees the
/// host, the widgets or the signals, and the page holds no `Rc<RefCell>`.
/// The page owns a `TaskScope`: leaving it unmounts the page, cancels the
/// worker and skips every write still queued for the UI thread.
pub fn build_background_work_demo() -> Box<dyn Widget> {
    let scope = TaskScope::new();
    let page = scope.token();
    // Three graph signals owned by the page. The indicator and the
    // status text read them; no bridge, no manual redraw.
    let owner = Owner::new();
    let (progress, status_text, running) = owner.run(|| {
        (
            Signal::new(0.0_f32),
            Signal::new(String::from(tr(
                "Stopped. The work runs on its own thread, created by the conductor.",
            ))),
            Signal::new(None::<CancellationToken>),
        )
    });
    let status = Md3Text::new(status_text);

    let mut root = crate::demos::common::page();
    let mut controls = column(12.0);
    controls.add_child(
        Md3Button::new(tr("Start work"), ButtonVariant::Filled).with_on_click(move || {
            if let Some(previous) = running.try_with(|token| token.clone()).flatten() {
                previous.cancel();
            }
            let Some(main) = current_main_handle() else {
                status_text.set(tr("No host: run the gallery as an application.").into());
                return;
            };
            let token = page.child();
            // CancellationToken has no equality: force the write.
            running.set(Some(token.clone()));
            progress.set(0.0);
            status_text.set(tr("Working…").into());
            let remote_progress = progress.remote_scoped(&main, token.clone());
            let remote_status = status_text.remote_scoped(&main, token.clone());
            let worker = move || {
                const STEPS: u32 = 50;
                for step in 1..=STEPS {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    // Err: cancelled or page unmounted. Stop working.
                    if token.is_cancelled()
                        || remote_progress.set(step as f32 / STEPS as f32).is_err()
                    {
                        return;
                    }
                    let _ = remote_status.set(if is_pt() {
                        format!("Processando lote {step} de {STEPS}")
                    } else {
                        format!("Processing batch {step} of {STEPS}")
                    });
                }
                let _ = remote_status.set(tr("Done by the worker.").into());
            };
            if iron_engine_ui::core::conductor::spawn_dedicated("gallery-background-work", worker)
                .is_err()
            {
                status_text.set(
                    tr("Could not start the thread (the browser has no threads in this version).")
                        .into(),
                );
            }
        }),
    );
    controls.add_child(
        Md3Button::new(tr("Cancel"), ButtonVariant::Outlined).with_on_click(move || {
            if let Some(token) = running.try_with(|token| token.clone()).flatten() {
                token.cancel();
                running.set(None);
                status_text.set(tr("Canceled; pending writes discarded.").into());
            }
        }),
    );
    root.add_child(section(
        "Worker",
        tr("The worker receives only RemoteSignals and a token; the interface applies each value on the main thread."),
        controls,
    ));
    let mut feedback = column(12.0);
    feedback.add_child(Md3ProgressIndicator::linear_from(
        Prop::from(progress).some(),
    ));
    feedback.add_child(status);
    root.add_child(section(
        tr("Progress"),
        tr("Bar and status text; the main thread applies the remote writes."),
        feedback,
    ));
    let data = owner.run(|| loading_section(&mut root));
    // The page keeps the scope, the owner and the load alive; unmounting
    // drops them, which cancels the work in flight.
    Box::new(StateObserver::new(root, move |_| {
        let _owned = (&scope, &owner, &data);
    }))
}

/// Steps of the slow load, 100 ms each.
const SLOW_STEPS: u32 = 12;

/// A slow load: twelve steps that each look at the token, so a cancel or a
/// time limit stops it between two of them. `fail` answers an error.
fn slow_answer(token: &CancellationToken, fail: bool) -> Result<String, String> {
    for _ in 0..SLOW_STEPS {
        if token.is_cancelled() {
            return Err(tr("Cancelled.").into());
        }
        // The browser cannot block: there the answer comes at once.
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::sleep(Duration::from_millis(100));
    }
    if fail {
        Err(tr("The server is busy.").into())
    } else {
        Ok(tr("Data loaded.").into())
    }
}

/// The "Loading data" section: one `Resource` and the four ways to load it.
/// Returns the resource for the page to keep (none without a host).
fn loading_section(root: &mut FlexContainer) -> Option<Rc<Resource<String, String>>> {
    let Some(handle) = current_main_handle() else {
        let mut body = column(12.0);
        body.add_child(Md3Text::new(tr(
            "No host: run the gallery as an application.",
        )));
        root.add_child(section(tr("Loading data"), "", body));
        return None;
    };
    let data: Rc<Resource<String, String>> = Rc::new(Resource::new(&handle));
    let io = iron_engine_ui::core::conductor::Traits::io;
    let mut buttons = wrap(8.0);
    let load = data.clone();
    buttons.add_child(
        Md3Button::new(tr("Load"), ButtonVariant::Filled).with_on_click(move || {
            let _ = load.load(io(), |token| slow_answer(token, false));
        }),
    );
    let limited = data.clone();
    buttons.add_child(
        Md3Button::new(tr("Load with a 0.5 s limit"), ButtonVariant::Tonal).with_on_click(
            move || {
                let _ = limited.load_with_timeout(io(), Duration::from_millis(500), |token| {
                    slow_answer(token, false)
                });
            },
        ),
    );
    let retried = data.clone();
    buttons.add_child(
        Md3Button::new(tr("Load with retries"), ButtonVariant::Tonal).with_on_click(move || {
            // The server answers "busy" twice, then the data.
            let tries = Arc::new(AtomicU32::new(0));
            let retry =
                Retry::new(3).with_waits(Duration::from_millis(400), Duration::from_secs(2));
            let _ = retried.load_with_retry(
                io(),
                retry,
                |_| true,
                move |token| {
                    let busy = tries.fetch_add(1, Ordering::SeqCst) < 2;
                    slow_answer(token, busy)
                },
            );
        }),
    );
    let cancel = data.clone();
    buttons.add_child(
        Md3Button::new(tr("Cancel load"), ButtonVariant::Outlined)
            .with_on_click(move || cancel.cancel()),
    );
    let shown = data.clone();
    let state = Md3Text::new(Prop::derived(move || match shown.state() {
        AsyncState::Idle => tr("Nothing loaded yet.").to_owned(),
        AsyncState::Loading => match shown.attempt() {
            n if n > 1 => format!("{} ({} {n})", tr("Loading…"), tr("try")),
            _ => tr("Loading…").to_owned(),
        },
        AsyncState::Data(text) | AsyncState::Error(text) => text,
    }));
    let told = data.clone();
    let status = Md3Text::new(Prop::derived(move || {
        let why = match told.status() {
            LoadStatus::Idle => tr("idle"),
            LoadStatus::Loading => tr("loading"),
            LoadStatus::Loaded => tr("loaded"),
            LoadStatus::Failed => tr("failed"),
            LoadStatus::Rejected => tr("refused"),
            LoadStatus::Cancelled => tr("cancelled"),
            LoadStatus::TimedOut => tr("timed out"),
        };
        format!(
            "{}: {why} · {}: {}",
            tr("Status"),
            tr("try"),
            told.attempt()
        )
    }));
    let mut body = column(12.0);
    body.add_child(buttons);
    body.add_child(state);
    body.add_child(status);
    root.add_child(section(
        tr("Loading data"),
        tr("A Resource loads off the UI thread in 1.2 s: plain, with a time limit, or trying again after an error. Cancelling goes back to what was shown before."),
        body,
    ));
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    /// Draws `root` after draining `host` until a text starts with `prefix`.
    fn wait_text(
        host: &mut iron_engine_ui::core::conductor::HeadlessHost,
        f: &mut Frame,
        root: &mut Box<dyn Widget>,
        prefix: &str,
    ) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            let _report = host.drain();
            f.text.clear();
            f.draw(root);
            if f.text.iter().any(|t| t.text.starts_with(prefix)) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn the_load_section_shows_a_time_limit_and_a_cancel() -> Result<(), String> {
        use iron_engine_ui::core::conductor::HeadlessHost;
        let mut host = HeadlessHost::new();
        // The section alone: on the page it sits below the test frame's
        // 600 px, out of reach of a pointer.
        let owner = Owner::new();
        let mut section = crate::demos::common::page();
        let _data = owner.run(|| loading_section(&mut section));
        let mut root: Box<dyn Widget> = Box::new(section);
        let limited = button_id(root.as_ref(), "Load with a 0.5 s limit").ok_or("limit button")?;
        let load = button_id(root.as_ref(), "Load").ok_or("Load button")?;
        let cancel = button_id(root.as_ref(), "Cancel load").ok_or("Cancel load button")?;
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        f.click_id(&mut root, &mut manager, limited);
        assert!(
            wait_text(&mut host, &mut f, &mut root, "Status: timed out"),
            "{:?}",
            f.text
        );
        assert!(f.text.iter().any(|t| t.text == "Nothing loaded yet."));
        f.click_id(&mut root, &mut manager, load);
        assert!(wait_text(&mut host, &mut f, &mut root, "Loading…"));
        f.click_id(&mut root, &mut manager, cancel);
        assert!(
            wait_text(&mut host, &mut f, &mut root, "Status: cancelled"),
            "{:?}",
            f.text.iter().map(|t| t.text.clone()).collect::<Vec<_>>()
        );
        Ok(())
    }

    #[test]
    fn background_worker_updates_the_page_and_cancel_discards_late_writes() -> Result<(), String> {
        use iron_engine_ui::core::conductor::HeadlessHost;
        let mut host = HeadlessHost::new(); // becomes the current main handle
        let baseline = iron_engine_ui::core::graph::live_node_count();
        let mut root = build_background_work_demo();
        let start = button_id(root.as_ref(), "Start work").ok_or("Start button")?;
        let cancel = button_id(root.as_ref(), "Cancel").ok_or("Cancel button")?;
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        f.click_id(&mut root, &mut manager, start);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut seen = false;
        while !seen && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let _report = host.drain();
            f.text.clear();
            f.draw(&mut root);
            seen = f
                .text
                .iter()
                .any(|t| t.text.starts_with("Processing batch"));
        }
        assert!(seen, "the worker's writes reached the page");
        f.click_id(&mut root, &mut manager, cancel);
        std::thread::sleep(std::time::Duration::from_millis(120));
        let _report = host.drain();
        f.text.clear();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text.starts_with("Canceled")));
        // Unmounting the page with a run in flight cancels it as well.
        f.click_id(&mut root, &mut manager, start);
        drop(root);
        // The page's signals die with its owner and its token is cancelled:
        // the worker's next write fails and ends the thread (a full run would
        // take 2 s); a write already queued finds no target and changes nothing.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _report = host.drain();
        assert_eq!(
            iron_engine_ui::core::graph::live_node_count(),
            baseline,
            "the page's signals were freed on unmount"
        );
        Ok(())
    }
}
