//! The twin windows the retained-contract tests compare, in one place.
//!
//! The same tree runs in two windows: `live` with retained layout and paint,
//! as an app runs, and `fresh` with retained paint off (every frame paints
//! every widget). Every input goes to both; a missed mark shows as a
//! difference.
//!
//! The mark counter (`iron_engine_core::core::dirty::marks`) is shared by every
//! window on the thread, and the fresh window marks something on every frame.
//! A retained container remembers a clean or idle subtree keyed by that
//! counter, until something is marked. So if the fresh window ran between the
//! live window's last frame and an input, its marks would make the live
//! window's containers ask their children again, and an input that marks
//! nothing would still show up: the blind spot the earlier retained-contract
//! tests had. Here the fresh window always goes first and the live window's
//! caches are then warmed (asked, as its own frame asks them), so between
//! that and the live window's next frame only the live window's own input
//! and marks happen, as in an app with one window.
use iron_engine_ui::core::dirty::{Dirty, DirtyFlags};
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

pub const W: u32 = 600;
pub const H: u32 = 400;

/// See the module documentation.
pub struct Twin {
    pub live: WinitApp,
    pub fresh: WinitApp,
    /// The widget under test in each window (`live`, `fresh`).
    pub ids: (WidgetId, WidgetId),
    /// The way into each window's [`TwinRoot`] (`live`, `fresh`).
    roots: (RootHandle, RootHandle),
    now: Instant,
}

/// A change queued for the root's next tick, applied to its first child.
type Change = Box<dyn FnOnce(&mut Box<dyn Widget>)>;
type Pending = Rc<RefCell<Vec<(String, bool, Change)>>>;
type Wake = Rc<RefCell<Option<Arc<dyn Fn() + Send + Sync>>>>;

/// The root of each twin window, a transparent wrapper (the same
/// node, box and children as the tree under test) that applies the changes
/// queued by [`Twin::change_first`] from its tick, and records which of them
/// told the tree nothing.
struct TwinRoot {
    inner: Box<dyn Widget>,
    pending: Pending,
    wake: Wake,
    missed: Rc<RefCell<Vec<String>>>,
}

impl std::fmt::Debug for TwinRoot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TwinRoot")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl TwinRoot {
    fn new(inner: Box<dyn Widget>) -> (Self, RootHandle) {
        let flags = inner.dirty_flags().cloned();
        let root = Self {
            inner,
            pending: Pending::default(),
            wake: Wake::default(),
            missed: Rc::default(),
        };
        let handle = RootHandle {
            pending: root.pending.clone(),
            flags,
            wake: root.wake.clone(),
            missed: root.missed.clone(),
        };
        (root, handle)
    }
}

impl Widget for TwinRoot {
    iron_engine_ui::delegate_widget! {
        inner;
        fn tick_idle(&self) -> bool {
            self.pending.borrow().is_empty() && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let changes: Vec<_> = self.pending.borrow_mut().drain(..).collect();
            for (name, checked, change) in changes {
                let first = self.inner.children_mut().first_mut();
                assert!(first.is_some(), "the root has a first child");
                if let Some(widget) = first {
                    change(widget);
                    let marked = widget
                        .dirty_flags()
                        .is_some_and(|f| f.is_dirty(Dirty::PAINT | Dirty::TEXT | Dirty::LAYOUT));
                    if checked && !marked && widget.layout_clean() {
                        self.missed.borrow_mut().push(name);
                    }
                }
            }
            iron_engine_ui::core::widget::tick_child(self.inner.as_mut(), dt)
        }
        fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
            *self.wake.borrow_mut() = Some(wake.clone());
            self.inner.set_wakeup_notifier(wake);
        }
    }
}

/// One window's way into its [`TwinRoot`].
#[derive(Clone)]
struct RootHandle {
    pending: Pending,
    flags: Option<DirtyFlags>,
    wake: Wake,
    missed: Rc<RefCell<Vec<String>>>,
}

impl RootHandle {
    /// Queues `change` for the root's next tick: asks for a tick visit (a
    /// `TICK` mark on the root, which paints nothing) and wakes the host with
    /// the tree's own notifier, as a signal write does.
    fn push(&self, name: String, checked: bool, change: Change) {
        self.pending.borrow_mut().push((name, checked, change));
        if let Some(flags) = &self.flags {
            flags.mark(Dirty::TICK);
        }
        if let Some(wake) = self.wake.borrow().clone() {
            wake();
        }
    }
}

impl Twin {
    /// Both windows under reduced motion. `build` runs twice: first for the
    /// live window, then for the fresh one (so values it collects are in
    /// that order, as [`Twin::outside`] expects).
    pub fn new<T: Widget + 'static>(build: impl Fn() -> (T, WidgetId)) -> Self {
        Self::with_motion(true, build)
    }
    /// Like [`Twin::new`], with reduced motion on or off.
    pub fn with_motion<T: Widget + 'static>(
        reduced: bool,
        build: impl Fn() -> (T, WidgetId),
    ) -> Self {
        let (live_root, live_id) = build();
        let (fresh_root, fresh_id) = build();
        let (live_root, live_handle) = TwinRoot::new(Box::new(live_root));
        let (fresh_root, fresh_handle) = TwinRoot::new(Box::new(fresh_root));
        let mut live = WinitApp::new("retained live", W, H).with_root(live_root);
        let mut fresh = WinitApp::new("retained fresh", W, H)
            .with_retained_paint(false)
            .with_root(fresh_root);
        live.theme_manager_mut().set_reduced_motion(reduced);
        fresh.theme_manager_mut().set_reduced_motion(reduced);
        let mut twin = Self {
            live,
            fresh,
            ids: (live_id, fresh_id),
            roots: (live_handle, fresh_handle),
            now: Instant::now(),
        };
        twin.frames(60);
        twin.settle();
        twin
    }
    /// One tick visit for both trees, then frames until they rest. The
    /// motion policy pushed by the first frame invalidates every widget's
    /// tick after the tick of that frame, and nothing asks for another visit
    /// at rest: without this the trees are never idle, no container
    /// remembers an idle subtree, and a change that marks nothing would be
    /// found by walking them anyway.
    pub fn settle(&mut self) {
        self.live.advance_animations(Duration::ZERO);
        self.fresh.advance_animations(Duration::ZERO);
        self.frames(10);
    }
    /// The live window's containers remember what they find now (clean,
    /// idle), as its own last frame left them: the fresh window's marks are
    /// not seen by the live window's next frame.
    fn warm(&self) {
        if let Some(root) = self.live.root_widget() {
            let _ = root.layout_clean();
            let _ = root.tick_idle();
        }
    }
    fn frame(app: &mut WinitApp, now: Instant) {
        app.drain_pending_tasks();
        app.step_frame_with_now(now);
        assert!(app.build_main_scene(W, H));
    }
    /// `count` frames of both windows: the live one, then the fresh one, then
    /// the live one's caches are warmed again.
    pub fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.now += Duration::from_millis(16);
            Self::frame(&mut self.live, self.now);
            Self::frame(&mut self.fresh, self.now);
            self.warm();
            self.check_changes();
        }
    }
    /// Center of the widget under test in the live window.
    pub fn center(&self) -> LogicalPoint {
        self.center_of(Some(self.ids.0))
    }
    /// Center of `id` in the live window (the twin's boxes are the same).
    pub fn center_of(&self, id: Option<WidgetId>) -> LogicalPoint {
        let r = id
            .and_then(|id| self.live.widget_rect(id))
            .unwrap_or_default();
        LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5)
    }
    /// The same input to both windows: the fresh one first.
    pub fn both(&mut self, input: impl Fn(&mut WinitApp)) {
        input(&mut self.fresh);
        self.warm();
        input(&mut self.live);
    }
    pub fn click(&mut self, at: LogicalPoint) {
        self.both(|app| {
            app.pointer_moved(at);
            app.pointer_button(true, 0);
            app.pointer_button(false, 0);
        });
    }
    /// A change made outside any event (a signal set by the app, a background
    /// job): `per_window` holds one value per window in build order (live,
    /// then fresh); the fresh window's is changed first.
    pub fn outside<V>(&mut self, per_window: &[V], change: impl Fn(&V)) {
        assert_eq!(per_window.len(), 2, "one value per window");
        if let Some(fresh) = per_window.get(1) {
            change(fresh);
        }
        self.warm();
        if let Some(live) = per_window.first() {
            change(live);
        }
    }
    /// Changes the first child of the root in both windows, on the next
    /// frame, and checks that the change told the tree about itself.
    ///
    /// The change is made by the twin's root (see [`TwinRoot`]) from
    /// its tick, on the UI thread between input and layout, as a handler or
    /// a signal write of the app makes it. The type-erased access to the
    /// widget marks everything; those marks are taken back before
    /// `change` runs, so only the change's own marks remain, and once the
    /// change was applied in both windows (the next [`Twin::frames`]) each
    /// window's widget must have been marked (paint, text or layout) or left
    /// with a layout that is no longer clean. Nothing else repaints it: the
    /// root's wake notifier is not bound again (as `root_widget_mut` does,
    /// which pushes the motion policy and ticks every widget), so a setter
    /// that forgets its mark fails here and in the comparison of the frames.
    #[track_caller]
    pub fn change_first<T: Widget + 'static>(&mut self, change: impl Fn(&mut T) + 'static) {
        self.queue_first(change, true);
    }
    /// [`Twin::change_first`] for a change that is meant to mark nothing:
    /// the widget is still reached the same way (its access marks taken back),
    /// but whether the change marked it is not checked.
    #[track_caller]
    #[allow(
        dead_code,
        reason = "for the rare change that is meant to mark nothing"
    )]
    pub fn change_first_marking_nothing<T: Widget + 'static>(
        &mut self,
        change: impl Fn(&mut T) + 'static,
    ) {
        self.queue_first(change, false);
    }
    /// The older way, kept for a change that only the access marks of
    /// `downcast_mut` can tell the tree about (and the wake notifier bound
    /// again by `root_widget_mut`, which repaints every widget): it hides a
    /// setter that forgot its mark, so it is not for setters.
    #[allow(dead_code, reason = "kept for a change only access marks can report")]
    pub fn change_first_through_access_marks<T: Widget + 'static>(
        &mut self,
        change: impl Fn(&mut T),
    ) {
        let apply = |app: &mut WinitApp| {
            let child = app
                .root_widget_mut()
                .and_then(|root| root.children_mut().first_mut())
                .and_then(|child| child.downcast_mut::<T>());
            assert!(
                child.is_some(),
                "the first child is a {}",
                std::any::type_name::<T>()
            );
            if let Some(child) = child {
                change(child);
            }
        };
        apply(&mut self.fresh);
        self.warm();
        apply(&mut self.live);
    }
    #[track_caller]
    fn queue_first<T: Widget + 'static>(
        &mut self,
        change: impl Fn(&mut T) + 'static,
        checked: bool,
    ) {
        let type_name = std::any::type_name::<T>();
        let name = format!("{type_name} at {}", std::panic::Location::caller());
        let change = Rc::new(change);
        let changes = [self.roots.1.clone(), self.roots.0.clone()];
        for handle in changes {
            let change = change.clone();
            handle.push(
                name.clone(),
                checked,
                Box::new(move |widget: &mut Box<dyn Widget>| {
                    let widget = widget.downcast_mut::<T>();
                    assert!(widget.is_some(), "the first child is a {type_name}");
                    if let Some(widget) = widget {
                        // The type-erased access marks everything:
                        // those marks are taken back, so only the change's
                        // own remain.
                        if let Some(flags) = widget.dirty_flags() {
                            flags.clear(Dirty::ALL);
                        }
                        change(widget);
                    }
                }),
            );
        }
        self.warm();
    }
    /// Once the queued changes were applied in both windows, each one told
    /// the tree about itself (see [`Twin::change_first`]).
    fn check_changes(&self) {
        for (window, handle) in [("live", &self.roots.0), ("fresh", &self.roots.1)] {
            if !handle.pending.borrow().is_empty() {
                continue;
            }
            let missed: Vec<String> = handle.missed.borrow_mut().drain(..).collect();
            assert!(
                missed.is_empty(),
                "{window} window: a change of {missed:?} did not mark the widget \
                 (paint, text or layout) nor left its layout unclean: a missing mark"
            );
        }
    }
    /// The live window draws what the fresh one draws: on the frame of the
    /// input, and again once everything settled.
    pub fn assert_same(&mut self, what: &str) {
        self.frames(1);
        self.compare(&format!("{what} (next frame)"));
        self.frames(60);
        self.compare(&format!("{what} (settled)"));
    }
    pub fn compare(&self, what: &str) {
        let (li, lt, loi, lot) = self.live.frame_commands();
        let (fi, ft, foi, fot) = self.fresh.frame_commands();
        assert_eq!(
            lt, ft,
            "{what}: text differs from a frame painted from scratch"
        );
        assert_eq!(
            li, fi,
            "{what}: shapes differ from a frame painted from scratch"
        );
        assert_eq!(lot, fot, "{what}: overlay text differs");
        assert_eq!(loi, foi, "{what}: overlay shapes differ");
        assert_eq!(
            self.live.scene_commands(),
            self.fresh.scene_commands(),
            "{what}: ordered scene differs"
        );
        assert_eq!(
            self.live.widget_rect(self.ids.0),
            self.fresh.widget_rect(self.ids.1),
            "{what}: the widget's box differs"
        );
    }
    /// The live window's last frame drew a text containing `needle`.
    pub fn live_shows(&self, needle: &str) -> bool {
        let (_, text, _, _) = self.live.frame_commands();
        text.iter().any(|command| command.text.contains(needle))
    }
    /// At rest, ten frames are skipped whole: no layout, no paint walk.
    pub fn assert_rests(&mut self, what: &str) {
        self.frames(60);
        self.settle();
        let clean = self.live.root_widget().map(|r| r.layout_clean());
        assert_eq!(clean, Some(true), "{what}: the tree never settles clean");
        let idle = self.live.root_widget().map(|r| r.tick_idle());
        assert_eq!(idle, Some(true), "{what}: the tree never settles idle");
        let before = self.live.paint_stats();
        self.frames(10);
        let after = self.live.paint_stats().since(before);
        assert_eq!(after.frames_skipped, 10, "{what}: {after:?}");
    }
}
