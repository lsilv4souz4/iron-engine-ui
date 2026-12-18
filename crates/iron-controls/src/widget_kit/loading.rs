//! Loading as a common state of the action controls.
//!
//! A control keeps one [`Loading`] and gets `with_loading`, `set_loading`
//! and `is_loading` from [`loading_builders!`](crate::loading_builders), so
//! the names and the behavior are the same on every button.
//!
//! While loading, a control:
//!
//! - does not activate, by pointer or by keyboard ([`Loading::blocks`]),
//!   but keeps the focus and is not painted as disabled;
//! - shows a spinner in its icon slot ([`paint_spinner`]), in the content
//!   color;
//! - reports `busy` and the localized "Loading" value to the screen reader
//!   ([`Loading::annotate`]);
//! - asks for frames for as long as the spinner may turn ([`Loading::tick`]),
//!   also in a frame where no time passed: none under reduced motion, where
//!   the arc stands still.
//!
//! A control bound to a source that was disposed is not loading: nothing
//! could end that loading any more.
//!
//! A control that never loads keeps a null pointer: nothing is allocated
//! and every query is one test.

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::prop::{Bind, HostWake, Prop};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::Argb;

use super::expressive_support::activation_key;
use super::progress_support::{advance_phase, progress_dot};

/// What a change of the loading state marks on the control: the icon slot
/// may appear, the content changes.
pub const LOADING_DIRTY: Dirty = Dirty::LAYOUT.union(Dirty::PAINT).union(Dirty::TEXT);

/// Seconds of one turn of the spinner.
pub const SPINNER_CYCLE: f32 = 1.2;

/// Part of the circle the spinner's arc covers.
const SPINNER_SWEEP: f32 = 0.7;

#[derive(Debug, Clone)]
struct State {
    on: bool,
    bind: Option<Bind<bool>>,
    /// Turn of the spinner, `0..1`.
    phase: f32,
    /// The texts of the last layout's locale.
    strings: &'static UiStrings,
    /// Seconds of one turn: [`SPINNER_CYCLE`] times the duration scale of
    /// the theme.
    cycle: f32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            on: false,
            bind: None,
            phase: 0.0,
            strings: UiStrings::of(Locale::default()),
            cycle: SPINNER_CYCLE,
        }
    }
}

impl State {
    /// Loading now: on, and not left on by a source that is gone.
    #[inline]
    fn active(&self) -> bool {
        self.on && self.bind.as_ref().is_none_or(Bind::source_alive)
    }
}

impl PartialEq for State {
    fn eq(&self, other: &Self) -> bool {
        self.on == other.on && self.bind == other.bind && self.phase == other.phase
    }
}

/// The loading state of one action control.
///
/// One pointer wide; empty until the control loads or is bound to a source.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Loading(Option<Box<State>>);

impl Loading {
    /// Not loading.
    pub const fn new() -> Self {
        Self(None)
    }

    /// The control is loading. A control whose source was disposed while
    /// it said "loading" is not: the source will never say otherwise.
    #[inline]
    pub fn is_loading(&self) -> bool {
        self.0.as_deref().is_some_and(State::active)
    }

    /// Starts or ends the loading; `true` when it changed. Ending it with
    /// no source bound frees the state.
    pub fn set(&mut self, loading: bool) -> bool {
        match self.0.as_deref_mut() {
            None if !loading => false,
            None => {
                self.0 = Some(Box::new(State {
                    on: true,
                    ..State::default()
                }));
                true
            }
            Some(state) => {
                let changed = state.on != loading;
                state.on = loading;
                if !loading {
                    state.phase = 0.0;
                    if state.bind.is_none() {
                        self.0 = None;
                    }
                }
                changed
            }
        }
    }

    /// The loading state from a fixed value or a reactive source. A change
    /// of the source marks `flags` (the control's node) with
    /// [`LOADING_DIRTY`]; the control applies it with [`Self::sync`].
    pub fn bind(&mut self, loading: Prop<bool>, flags: Option<DirtyFlags>) {
        let (value, bind) = loading.into_parts();
        let bind = match (bind, flags) {
            (Some(bind), Some(flags)) => Some(bind.marking(flags, LOADING_DIRTY)),
            (bind, _) => bind,
        };
        if let Some(state) = self.0.as_deref_mut() {
            state.bind = None;
        }
        self.set(value);
        if bind.is_some() {
            self.0.get_or_insert_with(Default::default).bind = bind;
        }
    }

    /// Applies what the reactive source changed; `true` when the state
    /// changed. Call from `tick` and `layout`. One test without a source.
    /// A source that was disposed ends the loading and is let go.
    #[inline]
    pub fn sync(&mut self) -> bool {
        let Some(State {
            bind: Some(bind), ..
        }) = self.0.as_deref()
        else {
            return false;
        };
        if bind.source_alive() {
            return match bind.take() {
                Some(loading) => self.set(loading),
                None => false,
            };
        }
        if let Some(state) = self.0.as_deref_mut() {
            state.bind = None;
        }
        self.set(false)
    }

    /// Hands the host's wake to the reactive source (call from
    /// `set_wakeup_notifier`).
    pub fn set_wake(&self, wake: &HostWake) {
        if let Some(state) = self.0.as_deref() {
            Bind::wake(state.bind.as_ref(), wake);
        }
    }

    /// Advances the spinner by `dt` seconds. `true` for as long as the
    /// control loads with motion: it repaints and asks for another frame,
    /// also when `dt` moved nothing (a frame of a clock that stood still),
    /// so the spinner goes on when time does. Always `false` when not
    /// loading, and under reduced motion (`reduced`), where the arc stands
    /// still.
    #[inline]
    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        match self.0.as_deref_mut() {
            Some(state) if state.active() => {
                if reduced {
                    state.phase = 0.0;
                    return false;
                }
                advance_phase(&mut state.phase, dt, state.cycle, false, false);
                true
            }
            _ => false,
        }
    }

    /// Turn of the spinner, `0..1` (0 while it stands still).
    pub fn phase(&self) -> f32 {
        self.0.as_deref().map_or(0.0, |s| s.phase)
    }

    /// Whether the loading control takes `event` and does nothing with it:
    /// a click, a double click, a press and Enter or Space. Hover and focus
    /// still reach the control. Always `false` when not loading.
    #[inline]
    pub fn blocks(&self, event: &DomEvent) -> bool {
        self.is_loading()
            && (matches!(
                event.kind,
                DomEventKind::Click | DomEventKind::DoubleClick | DomEventKind::PointerDown { .. }
            ) || activation_key(event).is_key())
    }

    /// Adopts the duration scale of the theme (call from `layout` with
    /// `ctx.motion`): one turn lasts [`SPINNER_CYCLE`] times the scale. A
    /// scale of zero keeps the Material 3 turn.
    #[inline]
    pub fn set_motion(&mut self, motion: &md3_design::MotionTokens) {
        if let Some(state) = self.0.as_deref_mut() {
            let scale = motion.duration_scale();
            state.cycle = if scale > 0.0 {
                SPINNER_CYCLE * scale
            } else {
                SPINNER_CYCLE
            };
        }
    }

    /// Adopts the texts of the layout's locale (call from `layout` with
    /// `ctx.strings()`); the "Loading" value of [`Self::annotate`] follows.
    #[inline]
    pub fn set_strings(&mut self, strings: &'static UiStrings) {
        if let Some(state) = self.0.as_deref_mut() {
            state.strings = strings;
        }
    }

    /// `node` with what the loading state tells a screen reader: busy, and
    /// the localized "Loading" as the value when the node has none.
    pub fn annotate(&self, mut node: AccessibleNode) -> AccessibleNode {
        match self.0.as_deref() {
            Some(state) if state.active() => {
                node = node.with_busy(true);
                if node.value.is_none() {
                    node = node.with_value(state.strings.loading);
                }
                node
            }
            _ => node,
        }
    }

    /// Paints the spinner in `slot` in `color` while loading; nothing
    /// otherwise.
    #[inline]
    pub fn paint(
        &self,
        slot: LayoutRect,
        color: Argb,
        clip: LayoutRect,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(state) = self.0.as_deref() {
            if state.active() {
                paint_spinner(slot, color, state.phase, clip, out);
            }
        }
    }
}

/// The one spinner of the loading state: an arc of round dots turning
/// inside `rect` (the icon slot it replaces), in `color`. `phase` is the
/// turn, `0..1`; a caller under reduced motion keeps it at 0 and the arc
/// stands still.
pub fn paint_spinner(
    rect: LayoutRect,
    color: Argb,
    phase: f32,
    clip: LayoutRect,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    let side = rect.width.min(rect.height);
    if side <= 0.0 {
        return;
    }
    let stroke = (side / 9.0).clamp(1.5, 4.0);
    let radius = (side - stroke) * 0.5 - side / 18.0;
    if radius <= 0.0 {
        return;
    }
    let cx = rect.x + rect.width * 0.5;
    let cy = rect.y + rect.height * 0.5;
    let arc = SPINNER_SWEEP * std::f32::consts::TAU;
    let steps = ((arc * radius) / (stroke * 0.5)).ceil().max(1.0) as usize;
    let start = phase.rem_euclid(1.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let clip = clip.intersect(rect);
    out.reserve(steps + 1);
    for step in 0..=steps {
        let angle = start + arc * step as f32 / steps as f32;
        out.push(progress_dot(
            cx + radius * angle.cos(),
            cy + radius * angle.sin(),
            stroke,
            clip,
            color,
        ));
    }
}

/// `loading_builders!` generates the same loading API on an action control
/// that keeps a [`Loading`] in a field and a `Retained` to mark:
///
/// - `with_loading(impl Into<Prop<bool>>)`: fixed or reactive;
/// - `set_loading(bool)`;
/// - `is_loading()`.
///
/// Usage, inside an `impl` block: `loading_builders!(field loading, retained
/// retained);`. With `delegate |this| expr` the state lives in an inner
/// control that has these same methods.
#[macro_export]
macro_rules! loading_builders {
    (field $($field:ident).+, retained $($retained:ident).+) => {
        /// Shows the control as loading, with a fixed value or a reactive
        /// source. While loading it does not activate (pointer or keyboard)
        /// but keeps the focus and its enabled colors; a spinner takes the
        /// place of its icon, and the screen reader hears "busy".
        #[must_use]
        pub fn with_loading(
            mut self,
            loading: impl Into<::iron_engine_core::core::prop::Prop<bool>>,
        ) -> Self {
            self.bind_loading(loading);
            self
        }

        /// [`with_loading`](Self::with_loading) on a control already built.
        pub fn bind_loading(
            &mut self,
            loading: impl Into<::iron_engine_core::core::prop::Prop<bool>>,
        ) {
            let flags = self.$($retained).+.handle();
            self.$($field).+.bind(loading.into(), Some(flags));
        }

        /// Starts or ends the loading; lays out and repaints when it changed.
        pub fn set_loading(&mut self, loading: bool) {
            if self.$($field).+.set(loading) {
                self.$($retained).+
                    .mark($crate::widget_kit::loading::LOADING_DIRTY);
            }
        }

        /// Whether the control is loading.
        pub fn is_loading(&self) -> bool {
            self.$($field).+.is_loading()
        }
    };
    (delegate |$t:ident| $inner:expr) => {
        /// Shows the control as loading, with a fixed value or a reactive
        /// source. While loading it does not activate (pointer or keyboard)
        /// but keeps the focus and its enabled colors; a spinner takes the
        /// place of its icon, and the screen reader hears "busy".
        #[must_use]
        pub fn with_loading(
            mut self,
            loading: impl Into<::iron_engine_core::core::prop::Prop<bool>>,
        ) -> Self {
            self.bind_loading(loading);
            self
        }

        /// [`with_loading`](Self::with_loading) on a control already built.
        pub fn bind_loading(
            &mut self,
            loading: impl Into<::iron_engine_core::core::prop::Prop<bool>>,
        ) {
            let $t = self;
            $inner.bind_loading(loading);
        }

        /// Starts or ends the loading; lays out and repaints when it changed.
        pub fn set_loading(&mut self, loading: bool) {
            let $t = self;
            $inner.set_loading(loading);
        }

        /// Whether the control is loading.
        pub fn is_loading(&self) -> bool {
            let $t = self;
            $inner.is_loading()
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::graph::Signal;

    #[test]
    fn a_control_that_never_loads_keeps_nothing() {
        let mut loading = Loading::new();
        assert!(!loading.set(false));
        assert!(!loading.tick(0.016, false));
        assert_eq!(loading, Loading::new());
        assert!(loading.set(true));
        assert!(loading.set(false));
        assert_eq!(loading, Loading::new());
        assert_eq!(std::mem::size_of::<Loading>(), std::mem::size_of::<usize>());
    }

    #[test]
    fn frames_are_asked_only_while_the_spinner_turns() {
        let mut loading = Loading::new();
        loading.set(true);
        assert!(loading.tick(0.1, false));
        assert!(loading.phase() > 0.0);
        // Reduced motion: a static arc and no frame.
        assert!(!loading.tick(0.1, true));
        assert_eq!(loading.phase(), 0.0);
        loading.set(false);
        assert!(!loading.tick(0.1, false));
    }

    #[test]
    fn a_signal_drives_the_loading_state() {
        let source = Signal::new(false);
        let mut loading = Loading::new();
        loading.bind(source.into(), None);
        assert!(!loading.is_loading());
        source.set(true);
        assert!(loading.sync());
        assert!(loading.is_loading());
        source.set(false);
        assert!(loading.sync());
        assert!(!loading.is_loading());
    }

    #[test]
    fn a_source_disposed_while_loading_ends_the_loading() {
        let source = Signal::new(true);
        let mut loading = Loading::new();
        loading.bind(source.into(), None);
        assert!(loading.is_loading());
        assert!(loading.tick(0.1, false));
        source.dispose();
        // At once: no spinner, no frame, nothing blocked.
        assert!(!loading.is_loading());
        assert!(!loading.tick(0.1, false));
        let click = DomEvent::new(DomEventKind::Click);
        assert!(!loading.blocks(&click));
        // The next sync tells the control and lets the source go.
        assert!(loading.sync());
        assert!(!loading.sync());
        assert_eq!(loading, Loading::new());
        // A source alive and off keeps its bind.
        let source = Signal::new(false);
        loading.bind(source.into(), None);
        assert!(!loading.sync());
        source.set(true);
        assert!(loading.sync() && loading.is_loading());
        source.dispose();
    }

    #[test]
    fn a_frame_where_no_time_passed_does_not_stop_the_spinner() {
        let mut loading = Loading::new();
        loading.set(true);
        assert!(loading.tick(0.0, false), "the frame was not asked for");
        assert!(loading.tick(f32::NAN, false));
        assert_eq!(loading.phase(), 0.0);
        assert!(loading.tick(0.1, false));
        assert!(loading.phase() > 0.0);
    }

    #[test]
    fn the_spinner_draws_an_arc_inside_its_slot() {
        let slot = LayoutRect::new(10.0, 20.0, 18.0, 18.0);
        let mut out = Vec::new();
        paint_spinner(slot, Argb::from_u32(0xFF11_2233), 0.0, slot, &mut out);
        assert!(out.len() > 8);
        for dot in &out {
            assert!(dot.bounds[0] >= slot.x && dot.bounds[0] + dot.bounds[2] <= slot.x + 18.0);
            assert!(dot.bounds[1] >= slot.y && dot.bounds[1] + dot.bounds[3] <= slot.y + 18.0);
        }
        let mut turned = Vec::new();
        paint_spinner(slot, Argb::from_u32(0xFF11_2233), 0.25, slot, &mut turned);
        assert_ne!(
            out.first().map(|d| d.bounds),
            turned.first().map(|d| d.bounds)
        );
    }
}
