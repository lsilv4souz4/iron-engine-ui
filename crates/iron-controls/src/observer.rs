//! UI-thread observation without replacing a widget's geometry or lifecycle.
use iron_engine_core::core::prop::Watch;
use iron_engine_core::{
    core::{
        dirty::{Dirty, DirtyFlags},
        widget::{EventResponse, Widget, WidgetId},
    },
    css::values::CssContext,
    js::events::DomEvent,
    layout::{LayoutEngine, LayoutRect},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
type LayoutUpdate<T> = dyn Fn(&mut T);
type ContextUpdate<T> = dyn Fn(&mut T, &CssContext);

/// One declared input of the widget's layout (see
/// [`StateObserver::with_layout_input`]): the watch keeps the last value read,
/// and `apply` hands it to the widget once, before the next layout.
struct LayoutInput<T> {
    watch: Watch,
    /// A value was read and not applied yet.
    ready: Rc<Cell<bool>>,
    apply: Box<LayoutUpdate<T>>,
}

/// Wraps a widget and re-runs the `observer` projection over its state on every event and layout.
///
/// The observer is the observed widget's node (same id, layout node
/// and paint), so it answers for the retained contract with the widget's
/// marks: a page of observed fields, switches and chips rests like one of
/// bare widgets. The projection reads only the widget, which marks itself on
/// every change; [`update`](Self::update) and the
/// [`dependencies`](Self::with_dependencies) mark it too.
///
/// The app changes the observed widget before a layout through
/// declared inputs: [`with_layout_input`](Self::with_layout_input) (graph
/// signals, applied once per change) and
/// [`with_layout_context`](Self::with_layout_context) (the layout's
/// [`CssContext`], applied when it changes). Both mark the widget, so the
/// observer stays in the contract.
pub struct StateObserver<T> {
    inner: T,
    observer: Rc<dyn Fn(&T)>,
    dirty: bool,
    /// Graph dependencies that must re-run the projection.
    watch: Option<Watch>,
    /// Declared layout inputs, applied before the layout that follows
    /// a change.
    inputs: Vec<LayoutInput<T>>,
    /// Applied before the first layout and whenever the layout
    /// context differs from the last one.
    context_update: Option<Rc<ContextUpdate<T>>>,
    last_context: Option<CssContext>,
}
impl<T: std::fmt::Debug> std::fmt::Debug for StateObserver<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateObserver")
            .field("inner", &self.inner)
            .finish()
    }
}
impl<T: Widget + 'static> StateObserver<T> {
    /// Projection callback may run during layout, events and ticks. Keep it free
    /// of I/O and destructive side effects; for_text avoids identical Signal writes.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(widget: T, observer: impl Fn(&T) + 'static) -> Self {
        Self {
            inner: widget,
            observer: Rc::new(observer),
            dirty: false,
            watch: None,
            inputs: Vec::new(),
            context_update: None,
            last_context: None,
        }
    }
    /// Project public state into text using existing Signals, without a second state store.
    pub fn for_text(
        widget: T,
        text: &crate::text::Md3Text,
        project: impl Fn(&T) -> String + 'static,
    ) -> Self {
        // Publish only when this observer's own projection changes. Several
        // observers may share one text (a status line); comparing against the
        // shared value made them overwrite each other on every layout, so the
        // tree never settled and other writers (button callbacks) were erased.
        let signal = text.signal();
        let last = std::cell::RefCell::new(None::<String>);
        Self::new(widget, move |inner| {
            let value = project(inner);
            let changed = last.borrow().as_ref() != Some(&value);
            if changed {
                *last.borrow_mut() = Some(value.clone());
                signal.set_if_changed(value);
            }
        })
    }
    /// Project public state into a graph signal. Equal projections are silent
    /// (no wake, no dependent re-run), so the observer can run on every
    /// layout and event without the tree failing to settle.
    pub fn for_signal<S: PartialEq + 'static>(
        widget: T,
        target: iron_engine_core::core::graph::Signal<S>,
        project: impl Fn(&T) -> S + 'static,
    ) -> Self {
        Self::new(widget, move |inner| target.set(project(inner)))
    }
    /// Re-runs the projection whenever a signal read by `reads` changes.
    /// `reads` only has to read the signals, props or computeds the
    /// projection depends on; it is tracked automatically, the host is woken
    /// and only this widget's window redraws. Dropping the observer disposes
    /// the tracking.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_dependencies(mut self, reads: impl Fn() + 'static) -> Self {
        let watch = Watch::new(reads);
        // A change marks the widget's tick, so the containers above
        // (which remember an idle subtree until something is marked) visit
        // the observer and its `tick` re-runs the projection.
        self.watch = Some(match self.inner.dirty_flags().cloned() {
            Some(flags) => watch.marking(flags, Dirty::TICK),
            None => watch,
        });
        self
    }
    /// Reference to the observed widget.
    pub fn inner(&self) -> &T {
        &self.inner
    }

    /// A declared input of the widget's layout. `read` is tracked
    /// like [`with_dependencies`](Self::with_dependencies): it runs now and
    /// again whenever a signal, prop or computed it read changes. Its value
    /// is handed to `apply` once, before the next layout (the first one too).
    /// The change marks the widget, so a page holding the observer rests
    /// until a signal changes and shows the change on the next frame.
    ///
    /// A request from a button (undo, run a command) is a signal written by
    /// the click: `apply` runs once per write, also when the same value is
    /// written again (`Signal::set` notifies even equal values). Only signal
    /// reads are tracked: state read from a `Cell` or a `Mutex` inside `read`
    /// is never noticed, so put it in a signal, or bump a signal next to it.
    pub fn with_layout_input<V: 'static>(
        mut self,
        read: impl Fn() -> V + 'static,
        apply: impl Fn(&mut T, V) + 'static,
    ) -> Self {
        let value: Rc<RefCell<Option<V>>> = Rc::default();
        let ready = Rc::new(Cell::new(false));
        let (store, stored) = (value.clone(), ready.clone());
        let watch = Watch::new(move || {
            let next = read();
            if let Ok(mut slot) = store.try_borrow_mut() {
                *slot = Some(next);
                stored.set(true);
            }
        });
        // The change asks for the next layout; the containers above, which
        // remember a clean subtree until something is marked, visit the
        // observer again.
        let watch = match self.inner.dirty_flags().cloned() {
            Some(flags) => watch.marking(flags, Dirty::LAYOUT),
            None => watch,
        };
        let apply = Box::new(move |inner: &mut T| {
            if let Some(next) = value.take() {
                apply(inner, next);
            }
        });
        self.inputs.push(LayoutInput {
            watch,
            ready,
            apply,
        });
        self
    }
    /// Configuration read from the layout context (locale, viewport,
    /// metrics), applied before the first layout and before every layout
    /// whose [`CssContext`] differs from the last one. A changed context lays
    /// out the containers above again, so the observer is asked again; the
    /// observer stays in the retained contract. Keep `update` idempotent.
    pub fn with_layout_context(mut self, update: impl Fn(&mut T, &CssContext) + 'static) -> Self {
        self.context_update = Some(Rc::new(update));
        self
    }
    /// Programmatic UI-thread updates also refresh the projection and mark redraw.
    /// Use the host task queue when initiating updates from a worker.
    pub fn update(&mut self, update: impl FnOnce(&mut T)) {
        update(&mut self.inner);
        (self.observer)(&self.inner);
        self.dirty = true;
        // The callback changed the widget behind its own marks.
        self.inner.mark_dirty(Dirty::ALL);
    }

    /// A declared input waits for the next layout.
    fn inputs_pending(&self) -> bool {
        self.inputs.iter().any(|input| input.ready.get())
            || (self.context_update.is_some() && self.last_context.is_none())
    }
    /// Hands the declared inputs that changed to the widget, before
    /// its layout. `true` when one was applied.
    fn apply_inputs(&mut self, context: &CssContext) -> bool {
        let mut applied = false;
        for input in &self.inputs {
            let _ = input.watch.take();
            if input.ready.replace(false) {
                (input.apply)(&mut self.inner);
                applied = true;
            }
        }
        if let Some(update) = &self.context_update {
            if self.last_context.as_ref() != Some(context) {
                self.last_context = Some(*context);
                update(&mut self.inner, context);
                applied = true;
            }
        }
        applied
    }
    fn observe(&self, response: EventResponse) -> EventResponse {
        if response != EventResponse::Ignored {
            (self.observer)(&self.inner);
        }
        response
    }
}
// The observer is the observed widget's node; everything not written
// here is forwarded to it (`delegate_widget!`).
impl<T: Widget + 'static> Widget for StateObserver<T> {
    iron_engine_core::delegate_widget! {
        inner;
        fn dirty_flags(&self) -> Option<&DirtyFlags> {
            self.inner.dirty_flags()
        }
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            !self.inputs_pending() && self.inner.layout_clean()
        }
        /// Idle when the widget is, with no `update` or dependency change waiting
        /// for `tick` to report it.
        fn tick_idle(&self) -> bool {
            !self.dirty
                && !self.watch.as_ref().is_some_and(Watch::is_pending)
                && self.inner.tick_idle()
        }
        fn retains_paint(&self) -> bool {
            self.inner.retains_paint()
        }
        fn paint_subtree_cacheable(&self) -> bool {
            self.inner.paint_subtree_cacheable()
        }
        fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
            if let Some(watch) = &self.watch {
                watch.set_wake(wakeup.clone());
            }
            for input in &self.inputs {
                input.watch.set_wake(wakeup.clone());
            }
            self.inner.set_wakeup_notifier(wakeup);
        }
        fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
            if self.apply_inputs(c) {
                // The inputs changed the widget behind its own marks (public
                // fields, setters of a widget that does not mark them).
                self.inner.mark_dirty(Dirty::ALL);
            }
            let node = self.inner.laid_out(e, c);
            (self.observer)(&self.inner);
            node
        }
        fn handle_event(&mut self, e: &DomEvent, r: LayoutRect) -> EventResponse {
            let response = self.inner.handle_event(e, r);
            self.observe(response)
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            e: &DomEvent,
            r: LayoutRect,
        ) -> EventResponse {
            let response = self.inner.dispatch_event_to_target(target, e, r);
            self.observe(response)
        }
        fn on_child_event_handled(&mut self, r: LayoutRect) {
            self.inner.on_child_event_handled(r);
            (self.observer)(&self.inner);
        }
        fn tick(&mut self, dt: f32) -> bool {
            let mut changed = std::mem::take(&mut self.dirty);
            if self.watch.as_ref().is_some_and(Watch::take) {
                (self.observer)(&self.inner);
                changed = true;
            }
            let animating = self.inner.tick(dt);
            if animating {
                (self.observer)(&self.inner);
            }
            changed || animating
        }
    }
}
