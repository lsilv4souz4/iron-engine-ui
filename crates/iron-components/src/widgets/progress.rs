//! UI-thread progress state and bound indicators, independent of demo actions.
use crate::prelude::*;
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::visibility::PaintVisibility;
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::{
    core::accessibility::{AccessibilityRole, AccessibleNode},
    layout::LayoutEngine,
};
use std::{cell::Cell, rc::Rc};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
/// Progress snapshot: value (or indeterminate) and whether it is running.
pub struct ProgressSnapshot {
    /// None means indeterminate; determinate values are finite and in 0..=1.
    pub value: Option<f32>,
    /// Whether progress is running (advancing or animating).
    pub running: bool,
}
/// Shared UI-thread state. Worker results must enter via the host task queue
/// (or a `RemoteSignal`).
///
/// The state lives in a graph `Signal<ProgressSnapshot>` owned by the
/// controller (freed when the last clone is dropped). Indicators and
/// `Prop`s read it with automatic tracking; `subscribe_disposable` is kept for
/// callers that want a callback and is implemented as an effect.
#[derive(Clone)]
pub struct ProgressController(Rc<ProgressState>);
struct ProgressState {
    snapshot: graph::Signal<ProgressSnapshot>,
    /// Last determinate value, restored when leaving the indeterminate mode.
    determinate: Cell<f32>,
    subscribers: Rc<Cell<usize>>,
}
impl Drop for ProgressState {
    fn drop(&mut self) {
        self.snapshot.dispose();
    }
}
impl std::fmt::Debug for ProgressController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProgressController")
            .field("snapshot", &self.snapshot())
            .finish()
    }
}
/// Counts live subscriptions; decrements when the subscription is dropped.
struct SubscriberCount(Rc<Cell<usize>>);
impl Drop for SubscriberCount {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
}
impl Default for ProgressController {
    fn default() -> Self {
        Self(Rc::new(ProgressState {
            snapshot: graph::Signal::new_unscoped(ProgressSnapshot {
                value: Some(0.0),
                running: false,
            }),
            determinate: Cell::new(0.0),
            subscribers: Rc::new(Cell::new(0)),
        }))
    }
}
impl ProgressController {
    /// Callback after each real change of the snapshot, until the returned
    /// subscription is dropped. It does not run for the current value.
    pub fn subscribe_disposable(
        &self,
        callback: impl Fn() + 'static,
    ) -> iron_engine_core::core::reactive::DisposableSubscription {
        let snapshot = self.0.snapshot;
        let counter = self.0.subscribers.clone();
        counter.set(counter.get() + 1);
        let scope = graph::Scope::new();
        scope.run(|| {
            graph::watch(move || snapshot.get(), move |_, _| callback());
        });
        iron_engine_core::core::reactive::DisposableSubscription::from_guard((
            scope,
            SubscriberCount(counter),
        ))
    }
    /// Live subscriptions plus indicators bound to this controller.
    pub fn subscriber_count(&self) -> usize {
        self.0.subscribers.get()
    }
    /// Tracks the snapshot for a widget that only needs to wake the host; it
    /// counts as a subscriber until dropped.
    fn follow(&self) -> Bind<ProgressSnapshot> {
        let counter = self.0.subscribers.clone();
        counter.set(counter.get() + 1);
        Bind::new(Prop::Signal(self.0.snapshot)).with_guard(SubscriberCount(counter))
    }
    /// The state as a graph signal, to build computeds or effects over it.
    /// Read-only by convention: write through the controller's methods.
    pub fn snapshot_signal(&self) -> graph::Signal<ProgressSnapshot> {
        self.0.snapshot
    }
    /// `value` (None = indeterminate) as a [`Prop`].
    pub fn value_prop(&self) -> Prop<Option<f32>> {
        let snapshot = self.0.snapshot;
        Prop::derived(move || snapshot.try_get().and_then(|s| s.value))
    }
    /// `running` as a [`Prop`].
    pub fn running_prop(&self) -> Prop<bool> {
        let snapshot = self.0.snapshot;
        Prop::derived(move || snapshot.try_get().is_some_and(|s| s.running))
    }
    /// Current state. Inside a computed or effect this records the dependency.
    pub fn snapshot(&self) -> ProgressSnapshot {
        self.0.snapshot.get()
    }
    fn change(&self, f: impl FnOnce(&mut ProgressSnapshot)) {
        let mut next = graph::untrack(|| self.snapshot());
        f(&mut next);
        // Equal snapshots are silent.
        self.0.snapshot.set(next);
    }
    /// Rejects NaN/infinity; clamps finite values. Completion stops automatic advancement.
    pub fn set_value(&self, value: f32) {
        if !value.is_finite() {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        self.0.determinate.set(value);
        self.change(|s| {
            s.value = Some(value);
            if s.value == Some(1.0) {
                s.running = false;
            }
        });
    }
    /// Switching back restores the last determinate value.
    pub fn set_indeterminate(&self, indeterminate: bool) {
        let restored = self.0.determinate.get();
        self.change(|s| {
            if indeterminate {
                s.value = None;
            } else if s.value.is_none() {
                s.value = Some(restored);
                if s.value == Some(1.0) {
                    s.running = false;
                }
            }
        });
    }
    /// Starts or stops the progress; it does not stay running once complete.
    pub fn set_running(&self, running: bool) {
        self.change(|s| s.running = running && s.value != Some(1.0));
    }
    /// Returns to value 0, stopped.
    pub fn reset(&self) {
        self.0.determinate.set(0.0);
        self.change(|s| {
            *s = ProgressSnapshot {
                value: Some(0.0),
                running: false,
            }
        });
    }
    /// Explicit optional simulation clock. Real work should report values with set_value.
    /// Call once per frame from one owner, never once per bound indicator.
    pub fn advance(&self, dt: f32, units_per_second: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 || !units_per_second.is_finite() || units_per_second <= 0.0
        {
            return false;
        }
        let s = self.snapshot();
        if !s.running {
            return false;
        }
        if let Some(value) = s.value {
            self.set_value((value as f64 + dt as f64 * units_per_second as f64).min(1.0) as f32);
            return self.snapshot() != s;
        }
        false
    }
}

#[derive(Debug, Clone)]
enum Indicator {
    Linear(Md3LinearProgress),
    Circular(Md3CircularProgress),
}
/// Indicator bound to shared progress state. Pausing freezes indeterminate animation.
#[derive(Debug)]
pub struct Md3ProgressIndicator {
    wake_bind: Bind<ProgressSnapshot>,
    /// Reactive progress source (None = driven by the controller only).
    source_bind: Option<Bind<Option<f32>>>,
    controller: ProgressController,
    indicator: Indicator,
    observed: ProgressSnapshot,
    strings: &'static UiStrings,
    /// Visibility from the last paint: off screen the indicator does not advance.
    visibility: PaintVisibility,
    /// Retained layout (a single node; value and animation are paint).
    retained: Retained,
    /// The last `tick` reported a change or a running animation.
    animating: bool,
    /// Reduced motion of the last request (no indeterminate animation).
    reduced: bool,
}
impl Md3ProgressIndicator {
    /// Linear indicator bound to `controller`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn linear(controller: ProgressController) -> Self {
        let observed = controller.snapshot();
        Self {
            wake_bind: controller.follow(),
            source_bind: None,
            controller,
            indicator: Indicator::Linear(Md3LinearProgress::determined(0.0)),
            observed,
            strings: UiStrings::of(Locale::default()),
            visibility: PaintVisibility::optimistic(),
            retained: Retained::new(),
            animating: false,
            reduced: false,
        }
    }
    /// Circular indicator bound to `controller`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn circular(controller: ProgressController) -> Self {
        let observed = controller.snapshot();
        Self {
            wake_bind: controller.follow(),
            source_bind: None,
            controller,
            indicator: Indicator::Circular(Md3CircularProgress::determined(0.0)),
            observed,
            strings: UiStrings::of(Locale::default()),
            visibility: PaintVisibility::optimistic(),
            retained: Retained::new(),
            animating: false,
            reduced: false,
        }
    }
    /// Linear indicator following a progress source: `Some(0..=1)` is
    /// determinate, `None` indeterminate. Use `Prop::some()` for an `f32` source.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn linear_from(progress: impl Into<Prop<Option<f32>>>) -> Self {
        Self::from_source(Self::linear(ProgressController::default()), progress.into())
    }
    /// Circular counterpart of [`linear_from`](Self::linear_from).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn circular_from(progress: impl Into<Prop<Option<f32>>>) -> Self {
        Self::from_source(
            Self::circular(ProgressController::default()),
            progress.into(),
        )
    }
    #[cfg_attr(feature = "inspector", track_caller)]
    fn from_source(mut indicator: Self, progress: Prop<Option<f32>>) -> Self {
        let (initial, bind) = progress.into_parts();
        indicator.apply_source(initial);
        indicator.source_bind = bind;
        indicator
    }
    fn apply_source(&self, progress: Option<f32>) {
        match progress {
            Some(value) => {
                self.controller.set_running(false);
                self.controller.set_value(value);
            }
            None => {
                self.controller.set_indeterminate(true);
                self.controller.set_running(true);
            }
        }
    }
    /// Moves a pending change of the progress source into the private controller.
    fn sync_source(&mut self) {
        if let Some(progress) = self.source_bind.as_ref().and_then(Bind::take) {
            self.apply_source(progress);
        }
    }
    fn widget(&self) -> &dyn Widget {
        match &self.indicator {
            Indicator::Linear(w) => w,
            Indicator::Circular(w) => w,
        }
    }
    fn sync(&mut self) {
        let p = self.controller.snapshot().value;
        let current = match &self.indicator {
            Indicator::Linear(w) => w.progress(),
            Indicator::Circular(w) => w.progress(),
        };
        if current != p {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        match &mut self.indicator {
            Indicator::Linear(w) => w.set_progress(p),
            Indicator::Circular(w) => w.set_progress(p),
        }
    }
}
impl Widget for Md3ProgressIndicator {
    fn ignores_position(&self) -> bool {
        true
    }
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
        true
    }
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    /// The controller is shared state: idle only when the snapshot is the one already
    /// seen, no source change is pending and nothing animates. An indeterminate
    /// running indicator that is visible is never idle.
    fn tick_idle(&self) -> bool {
        let s = self.controller.snapshot();
        !self.animating
            && !self.retained.flags().needs_tick()
            && s == self.observed
            && !self.source_bind.as_ref().is_some_and(Bind::has_pending)
            && !(s.running && s.value.is_none() && !self.reduced && self.visibility.is_visible())
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.wake_bind.set_wake(wake.clone());
        Bind::wake(self.source_bind.as_ref(), &wake);
        self.visibility.set_wakeup(wake);
    }

    fn id(&self) -> WidgetId {
        self.widget().id()
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        if let Some(reduced) = e.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        self.strings = c.strings();

        self.sync_source();
        self.sync();
        let style = match &self.indicator {
            Indicator::Linear(_) => {
                let mut style = FlexDivStyle::row().with_height(CssValue::Dp(4.0));
                style.width = CssValue::Percent(100.0);
                style.flex_shrink = 0.0;
                style
            }
            Indicator::Circular(w) => {
                let mut style = w.flex_style();
                style.flex_shrink = 0.0;
                style
            }
        };
        if let Some(node) = self.retained.recall(e, c, &style, 0) {
            return node;
        }
        let start = e.slot_cursor();
        let node = e
            .create_flex_node(&style, c)
            .unwrap_or_else(|_| e.fallback_leaf_node());
        self.retained.record(e, start, node, c, &style, 0)
    }
    fn render(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        o: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.visibility.note(r, c);
        // Read state at paint time too: callbacks need no extra tick to become visible.
        let value = self.controller.snapshot().value;
        match &self.indicator {
            Indicator::Linear(w) if w.progress() == value => w.render(r, c, t, o),
            Indicator::Circular(w) if w.progress() == value => w.render(r, c, t, o),
            // A copy shares the marks: the builder, which does not mark, is
            // used so painting marks nothing.
            Indicator::Linear(w) => w.clone().with_progress(value).render(r, c, t, o),
            Indicator::Circular(w) => w.clone().with_progress(value).render(r, c, t, o),
        }
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced != reduced {
            self.reduced = reduced;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        match &mut self.indicator {
            Indicator::Linear(w) => w.set_reduced_motion(reduced),
            Indicator::Circular(w) => w.set_reduced_motion(reduced),
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.sync_source();
        let s = self.controller.snapshot();
        let changed = s != self.observed;
        if changed {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let _ = self.wake_bind.take(); // the snapshot above is the source of truth
        self.observed = s;
        self.sync();
        // Off screen the indicator does not advance: no idle work.
        let anim = if s.running && self.visibility.is_visible() {
            match &mut self.indicator {
                Indicator::Linear(w) => w.tick(dt),
                Indicator::Circular(w) => w.tick(dt),
            }
        } else {
            false
        };
        self.animating = changed || anim;
        self.animating
    }
    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        let s = self.controller.snapshot();
        Some(
            AccessibleNode::new(self.id(), AccessibilityRole::ProgressBar, r)
                .with_label(self.strings.progress_label)
                .with_value(s.value.map_or_else(
                    || self.strings.indeterminate.into(),
                    |v| {
                        fill(
                            self.strings.percent_template,
                            &[&format!("{:.0}", v * 100.0)],
                        )
                    },
                )),
        )
    }
}

/// Ready-to-use composition of linear/circular indicators and a wrapping status label.
/// No action buttons or task-specific simulation are imposed on the application.
#[derive(Debug)]
pub struct Md3ProgressView {
    root: FlexContainer,
    controller: ProgressController,
    text: Signal<String>,
    observed: Option<ProgressSnapshot>,
    rate: Option<f32>,
    strings: &'static UiStrings,
    /// Retained layout; the root container keeps its own record.
    retained: Retained,
}
impl Md3ProgressView {
    /// Creates the view with linear and circular indicators and a status label for `controller`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(controller: ProgressController) -> Self {
        let mut root = FlexContainer::col();
        root.style.width = CssValue::Percent(100.0);
        root.style.flex_shrink = 0.0;
        root.style.gap_row = CssValue::Dp(12.0);
        root.add_child(Md3ProgressIndicator::linear(controller.clone()));
        root.add_child(Md3ProgressIndicator::circular(controller.clone()));
        let label = Md3Text::new("");
        let text = label.signal();
        root.add_child(label);
        let mut view = Self {
            root,
            controller,
            text,
            observed: None,
            rate: None,
            strings: UiStrings::of(Locale::default()),
            retained: Retained::new(),
        };
        view.sync();
        view
    }
    /// Opt-in simulation; this view becomes the single owner of automatic advancement.
    /// Use only one advancing view per controller; other views/indicators are passive.
    pub fn with_auto_advance(mut self, units_per_second: f32) -> Self {
        self.rate = units_per_second
            .is_finite()
            .then_some(units_per_second)
            .filter(|r| *r > 0.0);
        self.retained.mark(Dirty::PAINT);
        self
    }
    fn sync(&mut self) -> bool {
        let s = self.controller.snapshot();
        if self.observed == Some(s) {
            return false;
        }
        self.observed = Some(s);
        let status = if s.running {
            self.strings.running
        } else if s.value == Some(1.0) {
            self.strings.done
        } else {
            self.strings.paused
        };
        let value = s.value.map_or_else(
            || self.strings.progress_indeterminate_value.into(),
            |v| format!("{:.0}%", v * 100.0),
        );
        let text = fill(self.strings.progress_status_template, &[&value, status]);
        if self.text.with(|old| old != &text) {
            self.text.set(text);
        }
        true
    }
}
impl Widget for Md3ProgressView {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.root.layout_clean()
    }
    /// The controller is shared state: idle once the status text matches the snapshot
    /// and no automatic advancement is running.
    fn tick_idle(&self) -> bool {
        let s = self.controller.snapshot();
        !self.retained.flags().needs_tick()
            && self.observed == Some(s)
            && (self.rate.is_none() || !s.running)
            && self.root.tick_idle()
    }
    fn id(&self) -> WidgetId {
        self.root.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.root.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.root.cursor_at(point, rect)
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        let strings = c.strings();
        if !std::ptr::eq(self.strings, strings) {
            // New locale: the status text is rebuilt even with the same progress.
            self.strings = strings;
            self.observed = None;
        }
        self.sync();
        let node = self.root.laid_out(e, c);
        self.retained.flags().clear(Dirty::LAYOUT);
        node
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.root.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.root.children_mut()
    }
    fn tick(&mut self, dt: f32) -> bool {
        let advanced = self
            .rate
            .is_some_and(|rate| self.controller.advance(dt, rate));
        let changed = self.sync();
        let child = iron_engine_core::core::widget::tick_child(&mut self.root, dt);
        advanced || changed || child
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}
