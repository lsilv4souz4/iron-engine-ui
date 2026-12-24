//! What each component costs, by phase, while a recording is on.
//!
//! A frame's layout and paint totals say that a frame is slow; this says
//! which component made it so. Three phases are told apart: `layout` (the
//! component building its layout nodes), `measure` (the solver asking its
//! text or height measures) and `paint`. Each time is the component's own,
//! without the components inside it. A component is named by its type and by
//! the line of the app that created it.
//!
//! Off, each entry point costs one atomic load. The module exists only with
//! the `inspector` feature.

use crate::core::widget::WidgetId;
use crate::layout::NodeId;
use crate::time::Instant;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::Location;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

static RECORDING: AtomicBool = AtomicBool::new(false);
/// Own time under which a component is left out of a frame's list, in µs.
static FLOOR_US: AtomicU64 = AtomicU64::new(DEFAULT_FLOOR_US);

/// The default of [`set_floor`]: a component that takes less of a frame is
/// not what made the frame slow.
pub const DEFAULT_FLOOR_US: u64 = 250;
/// Components kept of one frame, the slowest first.
const FRAME_KEPT: usize = 64;
/// Components written down while a frame is built; the rest are counted.
const FRAME_SEEN: usize = 1024;
/// Kinds of component (type, creation line and phase) with a total.
const KINDS_KEPT: usize = 4096;
/// Layout nodes whose component is remembered for the measure phase.
const NODES_KEPT: usize = 65_536;

/// A part of a frame's work on a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Phase {
    /// The component building its layout nodes.
    Layout,
    /// The solver asking the component's text or height measures.
    Measure,
    /// The component painting itself.
    Paint,
}

impl Phase {
    /// Name used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Layout => "layout",
            Self::Measure => "measure",
            Self::Paint => "paint",
        }
    }
}

/// One component in one phase of one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentTime {
    /// The component.
    pub id: WidgetId,
    /// Its type.
    pub type_name: &'static str,
    /// Where the app created it, when the id was created by a constructor.
    pub origin: Option<&'static Location<'static>>,
    /// The phase.
    pub phase: Phase,
    /// Its own time, without the components inside it.
    pub own: Duration,
    /// Its time with the components inside it. Equal to `own` in the
    /// measure phase.
    pub whole: Duration,
}

/// The total of one kind of component (type and creation line) in one phase
/// since the recording started.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentTotal {
    /// The type.
    pub type_name: &'static str,
    /// Where the app created them.
    pub origin: Option<&'static Location<'static>>,
    /// The phase.
    pub phase: Phase,
    /// Times a component of this kind went through the phase.
    pub count: u64,
    /// Their own time, added up.
    pub own: Duration,
    /// The slowest one.
    pub slowest: Duration,
    /// The component of the slowest one.
    pub slowest_id: WidgetId,
}

/// What [`report`] gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// A recording is on.
    pub recording: bool,
    /// Own time under which a component is left out of `last_frame`.
    pub floor: Duration,
    /// Frames ended since the recording started.
    pub frames: u64,
    /// The components over the floor in the last frame, the slowest first.
    pub last_frame: Vec<ComponentTime>,
    /// Components over the floor that did not fit in a frame's list.
    pub left_out: u64,
    /// The kinds of component by own time since the start, the most
    /// expensive first.
    pub totals: Vec<ComponentTotal>,
    /// Measure time of layout nodes created before the recording started:
    /// no component is known for them.
    pub not_attributed: Duration,
}

type Kind = (&'static str, Option<(&'static str, u32, u32)>, Phase);

#[derive(Default)]
struct State {
    /// The components being timed, the innermost last: its start and the
    /// time already spent inside it by others.
    open: Vec<(WidgetId, &'static str, Instant, Duration)>,
    frame: Vec<ComponentTime>,
    /// Measure time of the frame by component.
    measured: Vec<(WidgetId, &'static str, Duration)>,
    last_frame: Vec<ComponentTime>,
    node_owner: HashMap<NodeId, (WidgetId, &'static str)>,
    totals: HashMap<Kind, ComponentTotal>,
    frames: u64,
    left_out: u64,
    not_attributed: Duration,
}

iron_thread_store::thread_store! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

iron_thread_store::thread_store! {
    /// What this thread does now is not work of the app (see [`paused`]).
    static PAUSED: Cell<bool> = const { Cell::new(false) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|state| state.try_borrow_mut().ok().map(|mut state| f(&mut state)))
}

fn floor() -> Duration {
    Duration::from_micros(FLOOR_US.load(Ordering::Relaxed))
}

impl State {
    fn note(&mut self, time: ComponentTime) {
        let key = (
            time.type_name,
            time.origin.map(|at| (at.file(), at.line(), at.column())),
            time.phase,
        );
        let room = self.totals.len() < KINDS_KEPT;
        if let Some(total) = match self.totals.get_mut(&key) {
            Some(total) => Some(total),
            None if room => Some(self.totals.entry(key).or_insert(ComponentTotal {
                type_name: time.type_name,
                origin: time.origin,
                phase: time.phase,
                count: 0,
                own: Duration::ZERO,
                slowest: Duration::ZERO,
                slowest_id: time.id,
            })),
            None => None,
        } {
            total.count += 1;
            total.own += time.own;
            if time.own >= total.slowest {
                total.slowest = time.own;
                total.slowest_id = time.id;
            }
        }
        if time.own < floor() {
            return;
        }
        if self.frame.len() < FRAME_SEEN {
            self.frame.push(time);
        } else {
            self.left_out += 1;
        }
    }

    fn leave(&mut self, phase: Phase) {
        let Some((id, type_name, start, inside)) = self.open.pop() else {
            return;
        };
        let whole = start.elapsed();
        self.note(ComponentTime {
            id,
            type_name,
            origin: id.origin(),
            phase,
            own: whole.saturating_sub(inside),
            whole,
        });
        // The component outside does not pay for this one, nor for the
        // bookkeeping above.
        if let Some(outer) = self.open.last_mut() {
            outer.3 += start.elapsed();
        }
    }
}

/// Starts or ends a recording. Starting one forgets the one before.
pub fn set_recording(on: bool) {
    if on {
        reset();
    }
    RECORDING.store(on, Ordering::Relaxed);
    if !on {
        with(|state| state.open.clear());
    }
}

/// A recording is on.
pub fn recording() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

/// What this thread does now goes into the recording.
#[inline]
fn timed() -> bool {
    recording() && !PAUSED.with(Cell::get)
}

/// Runs `f` out of the recording: what it does is not work of the app. Only
/// this thread pauses, and the switch is left alone: another thread may turn
/// it meanwhile, and what it chose stays.
pub(crate) fn paused(f: impl FnOnce()) {
    /// Ends the pause also when `f` panics.
    struct Resume(bool);
    impl Drop for Resume {
        fn drop(&mut self) {
            PAUSED.with(|paused| paused.set(self.0));
        }
    }
    let _resume = Resume(PAUSED.with(|paused| paused.replace(true)));
    f();
}

/// Own time under which a component is left out of a frame's list.
pub fn set_floor(floor: Duration) {
    let us = u64::try_from(floor.as_micros()).unwrap_or(u64::MAX);
    FLOOR_US.store(us, Ordering::Relaxed);
}

/// Forgets what was recorded.
pub fn reset() {
    with(|state| *state = State::default());
}

/// Runs `f` as `phase` of the component `who` gives.
pub(crate) fn scope<R>(
    phase: Phase,
    who: impl FnOnce() -> (WidgetId, &'static str),
    f: impl FnOnce() -> R,
) -> R {
    /// Closes the component also when `f` panics: a failure boundary
    /// catches the panic and the frame goes on.
    struct Leave(Phase);
    impl Drop for Leave {
        fn drop(&mut self) {
            with(|state| state.leave(self.0));
        }
    }
    if !timed() {
        return f();
    }
    let (id, type_name) = who();
    let entered = with(|state| {
        state
            .open
            .push((id, type_name, Instant::now(), Duration::ZERO));
    });
    let _leave = entered.map(|()| Leave(phase));
    f()
}

/// `node` was created by the component being laid out: its measures are of
/// that component.
pub(crate) fn owns(node: NodeId) {
    if !timed() {
        return;
    }
    with(|state| {
        let Some(&(id, type_name, ..)) = state.open.last() else {
            return;
        };
        if state.node_owner.len() >= NODES_KEPT {
            state.node_owner.clear();
        }
        state.node_owner.insert(node, (id, type_name));
    });
}

/// Runs the measure of `node` and adds its time to the node's component.
pub(crate) fn measure<R>(node: NodeId, f: impl FnOnce() -> R) -> R {
    if !timed() {
        return f();
    }
    let start = Instant::now();
    let result = f();
    let took = start.elapsed();
    with(|state| {
        match state.node_owner.get(&node).copied() {
            Some((id, type_name)) => {
                match state.measured.iter_mut().find(|(owner, ..)| *owner == id) {
                    Some(entry) => entry.2 += took,
                    None => state.measured.push((id, type_name, took)),
                }
            }
            None => state.not_attributed += took,
        }
        // A solve inside a component's layout is not that component's own.
        if let Some(outer) = state.open.last_mut() {
            outer.3 += took;
        }
    });
    result
}

/// The frame ended: what it recorded becomes the last frame. The host calls
/// it once per frame.
pub fn end_frame() {
    if !timed() {
        return;
    }
    with(|state| {
        for (id, type_name, own) in std::mem::take(&mut state.measured) {
            state.note(ComponentTime {
                id,
                type_name,
                origin: id.origin(),
                phase: Phase::Measure,
                own,
                whole: own,
            });
        }
        // A frame that drew nothing keeps the last one that did.
        if state.frame.is_empty() {
            return;
        }
        let mut frame = std::mem::take(&mut state.frame);
        frame.sort_by_key(|time| std::cmp::Reverse(time.own));
        state.left_out += frame.len().saturating_sub(FRAME_KEPT) as u64;
        frame.truncate(FRAME_KEPT);
        state.last_frame = frame;
        state.frames += 1;
    });
}

/// The components over the floor in the last frame, when a frame ended
/// since `seen` (which is brought up to date): `None` otherwise.
pub fn frame_since(seen: &mut u64) -> Option<Vec<ComponentTime>> {
    if !timed() {
        return None;
    }
    with(|state| {
        (state.frames != *seen).then(|| {
            *seen = state.frames;
            state.last_frame.clone()
        })
    })
    .flatten()
}

/// What was recorded: the last frame and at most `most` kinds of component
/// since the start.
pub fn report(most: usize) -> Report {
    with(|state| {
        let mut totals: Vec<ComponentTotal> = state.totals.values().cloned().collect();
        totals.sort_by(|a, b| {
            b.own
                .cmp(&a.own)
                .then_with(|| a.type_name.cmp(b.type_name))
                .then_with(|| a.phase.cmp(&b.phase))
        });
        totals.truncate(most);
        Report {
            recording: recording(),
            floor: floor(),
            frames: state.frames,
            last_frame: state.last_frame.clone(),
            left_out: state.left_out,
            totals,
            not_attributed: state.not_attributed,
        }
    })
    .unwrap_or_default()
}

/// The switch is of the whole process: the tests that turn it on take turns.
#[cfg(test)]
pub(crate) mod tests_support {
    use super::super::*;
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    static TURN: Mutex<()> = Mutex::new(());

    pub(crate) fn turn() -> MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn spin(time: Duration) {
        let start = crate::time::Instant::now();
        while start.elapsed() < time {
            std::hint::spin_loop();
        }
    }

    #[derive(Debug)]
    struct Slow(WidgetId);

    impl Widget for Slow {
        fn id(&self) -> WidgetId {
            self.0
        }
        fn layout(&mut self, engine: &mut LayoutEngine, _: &CssContext) -> NodeId {
            engine.fallback_leaf_node()
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            _: &mut Vec<GpuPrimitiveInstance>,
        ) {
            spin(Duration::from_millis(2));
        }
    }

    /// Ends the recording when dropped, and lets the next test in.
    pub(crate) struct Recorded(#[allow(dead_code)] MutexGuard<'static, ()>);

    impl Drop for Recorded {
        fn drop(&mut self) {
            super::set_recording(false);
        }
    }

    /// Records one frame with a component that takes 2 ms to paint.
    pub(crate) fn one_slow_frame() -> Recorded {
        let recorded = Recorded(turn());
        super::set_recording(true);
        let mut root: Box<dyn Widget> = Box::new(Slow(WidgetId(0x71_0003)));
        draw(&mut root, &mut LayoutEngine::new());
        super::end_frame();
        recorded
    }

    pub(crate) fn draw(root: &mut Box<dyn Widget>, engine: &mut LayoutEngine) {
        let (mut p, mut t, mut op, mut ot, mut hits) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut boxes = LayoutBoxes::default();
        let mut output = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
        let ctx = CssContext::new(400.0, 800.0);
        let theme = ThemeManager::default();
        render_widget_tree(root, engine, &ctx, &theme, 400.0, 800.0, &mut output);
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::tests_support::{draw, spin, turn};
    use super::{end_frame, paused, recording, report, set_recording, timed, Phase};
    use std::time::Duration;

    /// A component that takes a known time in each phase.
    #[derive(Debug)]
    struct Slow(WidgetId);

    const LAYOUT: Duration = Duration::from_millis(4);
    const MEASURE: Duration = Duration::from_millis(2);
    const PAINT: Duration = Duration::from_millis(3);

    impl Widget for Slow {
        fn id(&self) -> WidgetId {
            self.0
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            spin(LAYOUT);
            let measured =
                engine.create_height_measured_node(&FlexDivStyle::default(), ctx, |_| {
                    spin(MEASURE);
                    10.0
                });
            measured.unwrap_or_else(|_| engine.fallback_leaf_node())
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            _: &mut Vec<GpuPrimitiveInstance>,
        ) {
            spin(PAINT);
        }
    }

    /// The slow component is found in each phase with its own time, and the
    /// container around it is not blamed for it. One test: the switch is of
    /// the whole process.
    #[test]
    fn the_slow_component_is_named_in_each_phase_and_its_container_is_not() {
        let (outer, slow) = (WidgetId(0x71_0001), WidgetId(0x71_0002));
        let mut root: Box<dyn Widget> =
            Box::new(FlexContainer::col().with_id(outer).with_child(Slow(slow)));
        let mut engine = LayoutEngine::new();
        let _turn = turn();

        // Nothing is kept while no recording is on.
        draw(&mut root, &mut engine);
        end_frame();
        let off = report(10);
        assert!(
            off.last_frame.is_empty() && off.totals.is_empty(),
            "{off:?}"
        );

        set_recording(true);
        engine.mark_dirty();
        draw(&mut root, &mut engine);
        end_frame();
        let on = report(50);
        set_recording(false);

        assert_eq!(on.frames, 1);
        let own = |id: WidgetId, phase: Phase| {
            on.last_frame
                .iter()
                .find(|time| time.id == id && time.phase == phase)
                .map(|time| time.own)
        };
        for (phase, least) in [
            (Phase::Layout, LAYOUT),
            (Phase::Measure, MEASURE),
            (Phase::Paint, PAINT),
        ] {
            let took = own(slow, phase);
            assert!(
                took.is_some_and(|took| took >= least && took < least * 4),
                "{phase:?}: {took:?} in {on:#?}"
            );
        }
        assert!(on.last_frame[0].type_name.ends_with("Slow"), "{on:#?}");
        // The container took the slow layout and paint inside it, and its
        // own time is what is left.
        for phase in [Phase::Layout, Phase::Paint] {
            let total = on
                .totals
                .iter()
                .find(|total| total.slowest_id == outer && total.phase == phase);
            assert!(
                total.is_some_and(|total| total.own < Duration::from_millis(1)),
                "{phase:?}: {total:?}"
            );
        }
        assert_eq!(on.not_attributed, Duration::ZERO);
    }

    /// A pause is of one thread and does not touch the switch: turned off
    /// meanwhile, the recording stays off.
    #[test]
    fn a_pause_does_not_undo_what_the_switch_was_turned_to() {
        let _turn = turn();
        set_recording(true);
        paused(|| {
            assert!(recording() && !timed());
            #[cfg(not(target_arch = "wasm32"))]
            assert!(std::thread::spawn(timed).join().is_ok_and(|on| on));
            set_recording(false);
        });
        assert!(!recording() && !timed());
        set_recording(true);
        assert!(timed(), "the pause ended");
        set_recording(false);
    }
}
