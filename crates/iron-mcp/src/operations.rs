//! `compare_metrics` with action `measure`: how long single operations of the
//! engine take, on the machine and in the build that run the app. A slower
//! signal or message costs nanoseconds, which no frame time shows.
//!
//! The work is always the same: a comparison of two versions compares the
//! engine, not the app. One operation runs per frame, so the app stays alive.

use super::metrics::Run;
use super::metrics_stats::median;
use iron_components::widgets::actions::{ButtonVariant, Md3Button};
use iron_components::widgets::inputs::Md3TextField;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::widget::{render_widget_tree, FlexContainer, RenderOutput, Widget};
use iron_engine_core::core::Signal;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::engine::LayoutEngine;
use iron_engine_core::time::Instant;
use iron_engine_runtime::conductor::{Conductor, Overflow};
use iron_platform::CoreKind;
use md3_design::theme::ThemeManager;
use std::hint::black_box;

/// Shortest time of a batch: long enough for the clock to tell 1% (the clock
/// of a browser is coarser).
const BATCH_SECONDS: f64 = if cfg!(target_arch = "wasm32") {
    2.0e-3
} else {
    0.4e-3
};
/// Batches whose median is the time of a round.
const BATCHES: usize = 5;
/// Batches tried to have [`BATCHES`] on fast cores.
const MOST_BATCHES: usize = 12;
/// Fast batches that are enough to leave the slow ones out.
const ENOUGH_FAST: usize = 3;
/// Reads that a clock gets to move, a few ms of them: the coarsest one of a
/// browser moves long before.
const CLOCK_READS: u32 = 2_000_000;
/// Rounds of a call: each one is a run for `compare`.
pub(super) const ROUNDS: u64 = 8;
pub(super) const MOST_ROUNDS: u64 = 20;

/// The share of the time spent on slow cores, as a value of a run.
pub(super) const SLOW_SHARE: &str = "iron.process.cpu.core.slow_share";

/// Whether time passes. Not while automation holds the clock, nor where no
/// clock was installed: nothing can be measured then, and a batch would grow
/// without end.
fn clock_moves() -> bool {
    let start = Instant::now();
    (0..CLOCK_READS).any(|_| !black_box(start.elapsed()).is_zero())
}

type Work = Box<dyn FnMut()>;
/// Makes the work ready, warm caches apart.
type Prepare = fn() -> Work;

/// Every operation, by name, with what prepares it.
const OPERATIONS: &[(&str, Prepare)] = &[
    ("signals.read_x1000", signals_read),
    ("signals.write_x1000", signals_write),
    ("conductor.tell_x1000", conductor_tell),
    ("screen.build", screen_build),
    ("screen.open", screen_open),
    ("screen.idle_frame", screen_idle_frame),
    ("text_field.type_and_erase", text_field_type),
    ("buttons.relayout", buttons_relayout),
];

fn signals_read() -> Work {
    let signals: Vec<Signal<u64>> = (0..1000).map(Signal::new_unscoped).collect();
    let held = Held(signals);
    Box::new(move || {
        black_box(held.0.iter().map(Signal::get).sum::<u64>());
    })
}

fn signals_write() -> Work {
    let held = Held((0..1000).map(Signal::new_unscoped).collect());
    let mut n = 0u64;
    Box::new(move || {
        n += 1;
        for signal in &held.0 {
            signal.set(n);
        }
    })
}

/// Signals nothing owns: they go with the operation.
struct Held(Vec<Signal<u64>>);

impl Drop for Held {
    fn drop(&mut self) {
        for signal in self.0.drain(..) {
            signal.dispose();
        }
    }
}

fn conductor_tell() -> Work {
    let (mut conductor, handle) = Conductor::spawn_inline(0u64, 1024, Overflow::Fail);
    Box::new(move || {
        for i in 0..1000u64 {
            let _ = handle.tell(move |sum| *sum = sum.wrapping_add(i));
        }
        black_box(conductor.run_until_idle());
    })
}

/// 40 rows of two buttons and a field.
fn screen() -> Box<dyn Widget> {
    let mut column = FlexContainer::col();
    for i in 0..40 {
        column = column.with_child(
            FlexContainer::row()
                .with_child(Md3Button::new(format!("Action {i}"), ButtonVariant::Filled))
                .with_child(Md3Button::new("More", ButtonVariant::Text))
                .with_child(Md3TextField::new(format!("Field {i}"))),
        );
    }
    Box::new(column)
}

fn screen_build() -> Work {
    Box::new(|| drop(black_box(screen())))
}

fn screen_open() -> Work {
    Box::new(|| {
        let mut scene = Scene::new(screen());
        scene.frame();
    })
}

fn screen_idle_frame() -> Work {
    let mut scene = Scene::new(screen());
    scene.frame();
    Box::new(move || {
        black_box(scene.root.tick(1.0 / 60.0));
        scene.frame();
    })
}

fn text_field_type() -> Work {
    let mut scene = Scene::new(Box::new(Md3TextField::new("Name")));
    scene.frame();
    let rect = scene
        .boxes
        .get(&scene.root.id())
        .copied()
        .unwrap_or_default();
    scene
        .root
        .handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let letter = DomEvent::new(DomEventKind::TextInput("a".into()));
    let erase = DomEvent::new(DomEventKind::KeyDown {
        key_code: KeyCode::Backspace.vk(),
        shift: false,
        ctrl: false,
        alt: false,
    });
    Box::new(move || {
        for event in [&letter, &erase] {
            scene.root.handle_event(event, rect);
            scene.frame();
        }
    })
}

/// A window that changes its width: everything is laid out again.
fn buttons_relayout() -> Work {
    let mut scene = Scene::new(screen());
    scene.frame();
    Box::new(move || {
        for width in [900.0, 1280.0] {
            scene.width = width;
            scene.frame();
        }
    })
}

/// A window without a host: a frame is the layout and the list of what to
/// draw, everything the CPU does before the GPU.
struct Scene {
    root: Box<dyn Widget>,
    engine: LayoutEngine,
    theme: ThemeManager,
    width: f32,
    boxes: LayoutBoxes,
}

impl Scene {
    fn new(root: Box<dyn Widget>) -> Self {
        Self {
            root,
            engine: LayoutEngine::new(),
            theme: ThemeManager::default(),
            width: 1280.0,
            boxes: LayoutBoxes::default(),
        }
    }

    fn frame(&mut self) {
        const HEIGHT: f32 = 800.0;
        let (mut shapes, mut text) = (Vec::new(), Vec::new());
        let (mut over_shapes, mut over_text) = (Vec::new(), Vec::new());
        let mut hits = Vec::new();
        self.boxes.clear();
        let ctx = CssContext::new(self.width, HEIGHT).with_ui_metrics(self.theme.ui_metrics());
        render_widget_tree(
            &mut self.root,
            &mut self.engine,
            &ctx,
            &self.theme,
            self.width,
            HEIGHT,
            &mut RenderOutput::new(
                &mut shapes,
                &mut text,
                &mut over_shapes,
                &mut over_text,
                &mut hits,
                &mut self.boxes,
            ),
        );
        black_box((shapes, text, over_shapes, over_text, hits));
    }
}

struct Operation {
    name: &'static str,
    prepare: Prepare,
    /// Made when its first round comes.
    work: Option<Work>,
    /// Times it runs in a batch.
    times: u32,
}

/// A batch: seconds and allocations of one run of the operation, and where.
struct Batch {
    seconds: f64,
    allocations: Option<f64>,
    core: Option<CoreKind>,
}

/// The rounds of a call, one operation at a time.
pub(super) struct Measurement {
    operations: Vec<Operation>,
    next: usize,
    rounds: usize,
    runs: Vec<Run>,
    run: Run,
    /// Batches of the round on slow cores, and those whose core is known.
    slow: (usize, usize),
}

impl Measurement {
    /// `filter`: only the operations with it in their name.
    pub(super) fn new(filter: Option<&str>, rounds: usize) -> Result<Self, String> {
        let operations: Vec<_> = OPERATIONS
            .iter()
            .filter(|(name, _)| filter.is_none_or(|f| name.contains(f)))
            .map(|&(name, prepare)| Operation {
                name,
                prepare,
                work: None,
                times: 1,
            })
            .collect();
        if operations.is_empty() {
            let names: Vec<_> = OPERATIONS.iter().map(|(name, _)| *name).collect();
            return Err(format!(
                "no operation with {:?} in its name: {}",
                filter.unwrap_or_default(),
                names.join(", ")
            ));
        }
        if !clock_moves() {
            return Err(
                "the clock of the app stands still: nothing can be measured until `clock` with action resume"
                    .to_owned(),
            );
        }
        Ok(Self {
            operations,
            next: 0,
            rounds,
            runs: Vec::new(),
            run: Run::new(),
            slow: (0, 0),
        })
    }

    /// Measures the next operation; the runs once every round is done.
    pub(super) fn step(&mut self) -> Option<Vec<Run>> {
        let core = || iron_platform_detect::shared().process.core_kind();
        // Recording what happens is work too, and not the operation's.
        let observer = iron_engine_runtime::observe::global();
        let recording = observer.is_enabled();
        observer.set_enabled(false);
        if let Some(operation) = self.operations.get_mut(self.next) {
            let batches = operation.round(&core);
            let known = batches.iter().filter(|b| b.core.is_some()).count();
            let slow = batches.iter().filter(|b| b.core == Some(CoreKind::Slow));
            self.slow.0 += slow.count();
            self.slow.1 += known;
            let (seconds, allocations) = summary(&batches);
            let name = operation.name;
            self.run.insert(
                format!("iron.operation.duration{{iron.operation.name={name}}}"),
                seconds,
            );
            if let Some(allocations) = allocations {
                self.run.insert(
                    format!("iron.operation.allocations{{iron.operation.name={name}}}"),
                    allocations,
                );
            }
        }
        observer.set_enabled(recording);
        self.next += 1;
        if self.next >= self.operations.len() {
            self.next = 0;
            let (slow, known) = std::mem::take(&mut self.slow);
            if known > 0 {
                self.run
                    .insert(SLOW_SHARE.to_owned(), slow as f64 / known as f64);
            }
            self.runs.push(std::mem::take(&mut self.run));
        }
        (self.runs.len() >= self.rounds).then(|| std::mem::take(&mut self.runs))
    }
}

impl Operation {
    fn round(&mut self, core: &dyn Fn() -> Option<CoreKind>) -> Vec<Batch> {
        let prepare = self.prepare;
        let first = self.work.is_none();
        let work = self.work.get_or_insert_with(prepare);
        if first {
            // Warms the caches up and finds how many times make a batch.
            while self.times < 1 << 20 {
                let seconds = batch(work, self.times, core).seconds;
                // The clock may stop after the call began.
                if seconds * f64::from(self.times) >= BATCH_SECONDS
                    || (seconds <= 0.0 && !clock_moves())
                {
                    break;
                }
                self.times *= 2;
            }
        }
        let mut batches: Vec<Batch> = Vec::with_capacity(MOST_BATCHES);
        while batches.len() < MOST_BATCHES && useful(&batches) < BATCHES {
            batches.push(batch(work, self.times, core));
        }
        batches
    }
}

/// Batches not known to have run on a slow core.
fn useful(batches: &[Batch]) -> usize {
    let slow = |b: &&Batch| b.core == Some(CoreKind::Slow);
    batches.len() - batches.iter().filter(slow).count()
}

fn batch(work: &mut Work, times: u32, core: &dyn Fn() -> Option<CoreKind>) -> Batch {
    let allocations = || iron_platform_detect::alloc::stats().map(|s| s.allocations);
    let (from, before) = (core(), allocations());
    let start = Instant::now();
    for _ in 0..times {
        work();
    }
    let seconds = start.elapsed().as_secs_f64();
    let (after, to) = (allocations(), core());
    Batch {
        seconds: seconds / f64::from(times),
        allocations: before
            .zip(after)
            .map(|(b, a)| a.saturating_sub(b) as f64 / f64::from(times)),
        // Moved in the middle: part of it was slow.
        core: if from == to {
            to
        } else {
            from.and(Some(CoreKind::Slow))
        },
    }
}

/// The time and the allocations of a round: the median time of the batches on
/// fast cores when there are enough, and the fewest allocations (other threads
/// add theirs to some batches).
fn summary(batches: &[Batch]) -> (f64, Option<f64>) {
    let fast_only = useful(batches) >= ENOUGH_FAST;
    let times: Vec<f64> = batches
        .iter()
        .filter(|b| !fast_only || b.core != Some(CoreKind::Slow))
        .map(|b| b.seconds)
        .collect();
    let fewest = batches
        .iter()
        .filter_map(|b| b.allocations)
        .min_by(f64::total_cmp);
    (median(&times), fewest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: f64, core: Option<CoreKind>) -> Batch {
        Batch {
            seconds: ms / 1e3,
            allocations: Some(ms),
            core,
        }
    }

    #[test]
    fn slow_cores_are_left_out_when_enough_batches_ran_on_fast_ones() {
        let (fast, slow) = (Some(CoreKind::Fast), Some(CoreKind::Slow));
        let mixed = [
            at(1.0, fast),
            at(9.0, slow),
            at(1.2, fast),
            at(9.0, slow),
            at(9.0, slow),
            at(1.1, fast),
        ];
        assert_eq!(summary(&mixed), (1.1 / 1e3, Some(1.0)));
        assert_eq!(useful(&mixed), 3);
        // Nearly all slow: that is what this round measured.
        let slow_only = [at(9.0, slow), at(1.0, fast), at(9.0, slow)];
        assert_eq!(summary(&slow_only).0, 9.0 / 1e3);
        // One kind of core, or unknown: every batch counts.
        assert_eq!(summary(&[at(2.0, None), at(4.0, None)]).0, 3.0 / 1e3);
    }

    #[test]
    fn every_operation_gives_a_time_in_every_round() -> Result<(), String> {
        if !clock_moves() {
            // Node: no host installed a clock.
            let refused = Measurement::new(None, 2).err();
            assert!(refused.is_some_and(|why| why.contains("stands still")));
            eprintln!("SKIPPED (no clock): the operations cannot be timed");
            return Ok(());
        }
        let mut all = Measurement::new(None, 2)?;
        let mut steps = 1;
        let runs = loop {
            if let Some(runs) = all.step() {
                break runs;
            }
            steps += 1;
        };
        assert_eq!((runs.len(), steps), (2, 2 * OPERATIONS.len()));
        for run in &runs {
            for (name, _) in OPERATIONS {
                let key = format!("iron.operation.duration{{iron.operation.name={name}}}");
                assert!(run.get(&key).is_some_and(|s| *s > 0.0), "{name}");
            }
        }
        assert!(Measurement::new(Some("no such"), 1)
            .is_err_and(|why| why.contains("signals.read_x1000")));
        Ok(())
    }
}
