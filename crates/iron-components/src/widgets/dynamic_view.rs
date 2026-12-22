//! Keyed composition: retain mounted children until the public dependency key changes.
use crate::prelude::*;
use iron_engine_core::{
    core::dirty::{Dirty, DirtyFlags},
    core::prop::Watch,
    layout::LayoutEngine,
};
use std::rc::Rc;
type ViewBuilder<K> = dyn Fn(&K) -> Vec<Box<dyn Widget>>;
/// Rebuilds in one second above which the observer reports `frequent_rebuild`.
const FREQUENT_REBUILDS: usize = 10;
/// Keyed composition: rebuilds its children (new widget instances) when the
/// key changes, and keeps them while it does not.
///
/// Prefer signals: a value that changes (a text, a count, a selection, a
/// playback time) belongs in a [`Signal`]
/// bound to the widget that shows it, which then updates alone. Use a
/// `DynamicView` only when the *structure* changes (another page, another
/// kind of panel), keyed by that structure:
///
/// ```ignore
/// // Updates only the text, keeps focus, scroll and animations:
/// let title = Signal::new(String::from("Clip 1"));
/// Md3Text::from_signal(title);
/// // Rebuilds the panel only when the mode changes:
/// DynamicView::new(move || mode.get(), |mode| build_panel(*mode)).with_name("panel");
/// ```
///
/// The children are built inside a [`keyed`](iron_engine_core::core::widget::keyed)
/// scope of the view's id: a widget created without `with_id` gets the same
/// [`WidgetId`] on every rebuild (by its order in the build), so the focus,
/// the hover and the animations keyed by id survive the rebuild without the
/// app numbering its widgets. Two views never share ids. Give a widget an
/// explicit `with_id` when its position in the build changes between keys.
///
/// A rebuild with the focused widget inside is reported by the observer
/// (`focused_subtree_rebuilt`, quoting [`with_name`](Self::with_name)), and
/// so is a view rebuilt more than ten times a second (`frequent_rebuild`);
/// debug builds also print them.
///
/// The view is its inner column's node (same id, layout node and
/// paint), so it answers for the retained contract with the column's marks:
/// at rest it is neither laid out nor painted again. A change of a signal the
/// key read marks it, and only a key that really changed rebuilds the
/// children. A key that reads no signal (only plain state, such as a `Cell`)
/// is never told of a change: such a view stays outside the contract and
/// reads its key again on every layout pass. Read every input of the key
/// from signals, or none.
pub struct DynamicView<K> {
    inner: FlexContainer,
    key: Rc<dyn Fn() -> K>,
    build: Rc<ViewBuilder<K>>,
    mounted: Option<K>,
    /// Tracks whatever `key` reads, so a change wakes the host without polling.
    key_watch: Watch,
    /// The key read a signal on its last run (see the type's
    /// documentation); refreshed whenever the watch reports a change.
    reactive: bool,
    /// Host wake, forwarded to children mounted later.
    wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    /// Name in the observer's reports.
    name: Option<String>,
    /// Times (ms) of the rebuilds in the last second, and whether the
    /// current burst was reported.
    recent: Vec<f64>,
    reported: bool,
    /// Layout style of the container.
    pub style: FlexDivStyle,
}
impl<K> std::fmt::Debug for DynamicView<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DynamicView")
            .field("inner", &self.inner)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}
impl<K: PartialEq + 'static> DynamicView<K> {
    /// Key/build run on the UI thread. Build returns only this view's visible children.
    /// Keep the key stable for paint-only changes to preserve focus and child identity;
    /// see the type's documentation for the signal path.
    pub fn new(
        key: impl Fn() -> K + 'static,
        build: impl Fn(&K) -> Vec<Box<dyn Widget>> + 'static,
    ) -> Self {
        let key: Rc<dyn Fn() -> K> = Rc::new(key);
        let mut style = FlexDivStyle::col();
        style.flex_shrink = 0.0;
        let inner = FlexContainer::col();
        let key_watch = Watch::new({
            let key = Rc::clone(&key);
            move || drop(key())
        });
        // A change of what the key read marks the view's tick, so
        // the containers above (which remember an idle subtree until
        // something is marked) visit it and its `tick` compares the key.
        let key_watch = match inner.dirty_flags().cloned() {
            Some(flags) => key_watch.marking(flags, Dirty::TICK),
            None => key_watch,
        };
        Self {
            reactive: key_watch.reads_signals(),
            inner,
            key_watch,
            key,
            build: Rc::new(build),
            mounted: None,
            wake: None,
            name: None,
            recent: Vec::new(),
            reported: false,
            style,
        }
    }
    /// Name of this view in the observer's reports (a rebuild with the focus
    /// inside, rebuilds too frequent), so the app knows which piece to move
    /// to signals.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
    fn label(&self) -> String {
        match &self.name {
            Some(name) => format!("DynamicView {name:?}"),
            None => format!("DynamicView {} (no with_name)", self.inner.id().0),
        }
    }
    /// A rebuild after the first build: says why, for the focus report, and
    /// counts it, for the frequency report.
    fn note_rebuild(&mut self) {
        let label = self.label();
        iron_engine_core::core::interaction::note_rebuild_cause(
            self.inner.id(),
            format!(
                "rebuilt by {label} because its key ({}) changed",
                std::any::type_name::<K>()
            ),
        );
        let now = iron_engine_runtime::observe::now_ms();
        self.recent.retain(|at| now - at < 1000.0);
        self.recent.push(now);
        if self.recent.len() <= FREQUENT_REBUILDS {
            self.reported = self.reported && self.recent.len() > 1;
            return;
        }
        if std::mem::replace(&mut self.reported, true) {
            return;
        }
        let message = format!(
            "{label} rebuilt its children {} times in one second: bind the values that change to signals and key the view only by its structure",
            self.recent.len()
        );
        if cfg!(debug_assertions) {
            eprintln!("[iron] frequent_rebuild: {message}");
        }
        iron_engine_runtime::observe::record_fault("frequent_rebuild", message);
    }
}
impl<K: PartialEq + 'static> Widget for DynamicView<K> {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        if self.key_watch.take() {
            self.reactive = self.key_watch.reads_signals();
        }
        let key = (self.key)();
        if self.mounted.as_ref() != Some(&key) {
            if self.mounted.is_some() {
                self.note_rebuild();
            }
            // The children's ids come from this view's id and their order
            // in the build (`keyed`), not from the global counter: a
            // rebuild gives the same ids whenever it runs, so focus, hover
            // and animations keyed by id survive it.
            let scope = self.inner.id();
            self.inner.children =
                iron_engine_core::core::widget::keyed(scope, || (self.build)(&key));
            if let Some(wake) = &self.wake {
                for child in &mut self.inner.children {
                    child.set_wakeup_notifier(wake.clone());
                }
            }
            self.mounted = Some(key);
            // The new children reuse the old ids (`keyed`), so the
            // inner column's signature does not change: without a mark it
            // would keep the old children's nodes once they are all
            // retained and clean, and never lay the new ones out.
            self.inner.mark_dirty(Dirty::ALL);
        }
        self.inner.style = self.style.clone();
        self.inner.laid_out(e, c)
    }
    fn set_wakeup_notifier(&mut self, wakeup: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.key_watch.set_wake(wakeup.clone());
        self.wake = Some(wakeup.clone());
        self.inner.set_wakeup_notifier(wakeup);
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn tick(&mut self, dt: f32) -> bool {
        // The key is read again only when the Watch signals that
        // something it reads changed; without this, every tick evaluated it.
        let changed = self.key_watch.take() && {
            self.reactive = self.key_watch.reads_signals();
            self.mounted.as_ref() != Some(&(self.key)())
        };
        if changed {
            // The layout pass that rebuilds the children.
            self.inner.mark_dirty(Dirty::LAYOUT);
        }
        let child = iron_engine_core::core::widget::tick_child(&mut self.inner, dt);
        changed || child
    }
    /// The inner column's marks, while the key reads signals (see
    /// the type's documentation).
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        if self.reactive {
            self.inner.dirty_flags()
        } else {
            None
        }
    }
    fn retained_layout(&self) -> bool {
        self.reactive && self.inner.retained_layout()
    }
    /// Clean like the column, with no key change waiting to be compared.
    fn layout_clean(&self) -> bool {
        self.reactive && !self.key_watch.is_pending() && self.inner.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        self.reactive && !self.key_watch.is_pending() && self.inner.tick_idle()
    }
    /// The view paints nothing of its own (`render` is empty).
    fn paints_self(&self) -> bool {
        false
    }
    fn retains_paint(&self) -> bool {
        self.reactive && self.inner.retains_paint()
    }
    fn paint_subtree_cacheable(&self) -> bool {
        self.reactive && self.inner.paint_subtree_cacheable()
    }
}
