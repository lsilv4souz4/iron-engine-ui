//! List whose children are keyed per item, so a change mounts or drops
//! only the items that entered or left and keeps every other widget as it is.
use iron_controls::animate::{LayoutTransition, Md3Animated, MotionProps};
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::prop::{Bind, HostWake};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::LayoutEngine;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::rc::Rc;

type KeyFn<T, K> = dyn Fn(&T) -> K;
type BuildFn<T> = dyn Fn(&T) -> Box<dyn Widget>;
type UpdateFn<T> = dyn Fn(&T, &mut dyn Widget);
/// Widgets mounted for one key, oldest first, with the item each was built
/// for and whether it was on its way out.
type Pool<K, T> = HashMap<K, VecDeque<(T, Box<dyn Widget>, bool)>>;

/// A column (or row) of widgets built from a list of items, one widget per
/// item, matched by a stable key (clip id, media id, track id).
///
/// When the items change, the list reconciles by key in the same frame:
/// - an item whose key survives keeps its widget (focus, scroll, ripple and
///   animation state stay), moved to its new position when the order changed;
/// - a new key builds one widget; a key that left drops its widget.
///
/// An item whose key survives but whose value changed is passed to
/// [`with_update`](Self::with_update) when set; without it, that one widget
/// is rebuilt. Prefer signals inside the item widget for content changes.
///
/// The list honors the retained layout contract: with nothing changed it is
/// `layout_clean`, so a static screen keeps skipping the frame. For very long
/// lists, use [`VirtualList`](iron_controls::virtual_list::VirtualList), which also reuses
/// rows by key.
pub struct KeyedList<T, K> {
    inner: FlexContainer,
    items: Option<Bind<Vec<T>>>,
    current: Vec<T>,
    keys: Vec<K>,
    key: Rc<KeyFn<T, K>>,
    build: Rc<BuildFn<T>>,
    update: Option<Rc<UpdateFn<T>>>,
    wake: Option<HostWake>,
    builds: usize,
    /// With a transition, each child is wrapped in an `Md3Animated`.
    transition: Option<LayoutTransition>,
    /// Removed items still playing their exit, mounted after the live children.
    leaving: Vec<(K, T)>,
    /// Top-left corner of the list in the last layout.
    origin: [f32; 2],
    /// Style of the wrapper around each item when there is a transition.
    item_style: FlexDivStyle,
}

impl<T, K> std::fmt::Debug for KeyedList<T, K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyedList")
            .field("len", &self.keys.len())
            .field("builds", &self.builds)
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl<T, K> KeyedList<T, K>
where
    T: Clone + PartialEq + Default + 'static,
    K: Hash + Eq + Clone + 'static,
{
    /// Builds one widget per item now; later changes of `items` (a signal,
    /// computed or derived prop) reconcile by `key`. Duplicate keys are
    /// matched in order.
    pub fn new(
        items: impl Into<Prop<Vec<T>>>,
        key: impl Fn(&T) -> K + 'static,
        build: impl Fn(&T) -> Box<dyn Widget> + 'static,
    ) -> Self {
        let inner = FlexContainer::col();
        let items: Prop<Vec<T>> = items.into();
        let (initial, bind) = items.into_parts();
        let items = match (bind, inner.dirty_flags()) {
            (Some(bind), Some(flags)) => Some(bind.marking(flags.clone(), Dirty::LAYOUT)),
            (bind, _) => bind,
        };
        let mut list = Self {
            inner,
            items,
            current: Vec::new(),
            keys: Vec::new(),
            key: Rc::new(key),
            build: Rc::new(build),
            update: None,
            wake: None,
            builds: 0,
            transition: None,
            leaving: Vec::new(),
            origin: [0.0; 2],
            item_style: FlexDivStyle::col(),
        };
        list.reconcile(initial);
        list
    }

    /// Applies a changed item to the widget kept for its key, instead of
    /// rebuilding that widget. The callback must mark what it changes.
    pub fn with_update(mut self, update: impl Fn(&T, &mut dyn Widget) + 'static) -> Self {
        self.update = Some(Rc::new(update));
        self
    }

    /// Animates the changes of the list: items glide from their old place to
    /// the new one, new items enter and removed ones play their exit while
    /// still mounted, out of the flow. See [`LayoutTransition`].
    pub fn with_layout_transition(mut self, transition: &LayoutTransition) -> Self {
        self.transition = Some(transition.clone());
        let children = std::mem::take(&mut self.inner.children);
        self.inner.children = children.into_iter().map(|child| self.wrap(child)).collect();
        self.inner.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        self
    }

    /// Style of the box that wraps each item when the list has a layout
    /// transition (a column by default), so an item can be absolute with
    /// `inset: 0` or take a percentage height. `flex_shrink` is always 0.
    /// The order against [`with_layout_transition`](Self::with_layout_transition)
    /// does not matter.
    pub fn with_item_style(mut self, style: FlexDivStyle) -> Self {
        self.set_item_style(style);
        self
    }

    /// Same as [`with_item_style`](Self::with_item_style), on a list already
    /// built: the wrappers already mounted take the style too.
    pub fn set_item_style(&mut self, style: FlexDivStyle) {
        self.item_style = style;
        let style = self.wrapper_style();
        for child in &mut self.inner.children {
            if let Some(wrapper) = animated_mut(child) {
                wrapper.set_layout_style(style.clone());
            }
        }
        self.inner.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
    }

    fn wrapper_style(&self) -> FlexDivStyle {
        let mut style = self.item_style.clone();
        style.flex_shrink = 0.0;
        style
    }

    fn wrap(&self, child: Box<dyn Widget>) -> Box<dyn Widget> {
        let Some(transition) = &self.transition else {
            return child;
        };
        let mut wrapper = Md3Animated::boxed(MotionProps::new(), child)
            .with_layout_style(self.wrapper_style())
            .with_layout_transition(transition);
        if let Some(wake) = &self.wake {
            wrapper.set_wakeup_notifier(wake.clone());
        }
        Box::new(wrapper)
    }

    /// Container style (column by default).
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.inner.style = style;
        self
    }

    /// Old name of [`with_layout_style`](Self::with_layout_style).
    #[deprecated(since = "0.2.1", note = "use `with_layout_style`")]
    pub fn with_style(self, style: FlexDivStyle) -> Self {
        self.with_layout_style(style)
    }

    /// Lays the items out in a row.
    pub fn row(self) -> Self {
        self.with_layout_style(FlexDivStyle::row())
    }

    /// Number of mounted items.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// True when no item is mounted.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Keys of the mounted items, in order.
    pub fn keys(&self) -> &[K] {
        &self.keys
    }

    /// Item widgets built so far (initial mount included); a diagnostic for
    /// tests that prove only new items are built.
    pub fn builds(&self) -> usize {
        self.builds
    }

    /// Replaces the items now (a fixed list, or a change outside the prop).
    pub fn set_items(&mut self, items: Vec<T>) {
        self.reconcile(items);
    }

    fn reconcile(&mut self, items: Vec<T>) {
        if items == self.current && self.keys.len() == items.len() {
            return;
        }
        let old_items = std::mem::take(&mut self.current);
        let old_keys = std::mem::take(&mut self.keys);
        let mut old_children = std::mem::take(&mut self.inner.children);
        let was_leaving = old_children.split_off(old_keys.len().min(old_children.len()));
        let mut pool: Pool<K, T> = HashMap::new();
        for ((key, item), child) in old_keys.into_iter().zip(old_items).zip(old_children) {
            pool.entry(key).or_default().push_back((item, child, false));
        }
        for ((key, item), child) in std::mem::take(&mut self.leaving)
            .into_iter()
            .zip(was_leaving)
        {
            pool.entry(key).or_default().push_back((item, child, true));
        }
        let animated = self.transition.is_some();
        if let Some(transition) = &self.transition {
            transition.capture();
        }
        let mut children = Vec::with_capacity(items.len());
        let mut keys = Vec::with_capacity(items.len());
        for item in &items {
            let key = (self.key)(item);
            let kept = pool.get_mut(&key).and_then(VecDeque::pop_front);
            let child = match kept {
                Some((old, mut child, was_out)) if old == *item => {
                    if was_out {
                        animated_mut(&mut child).map(Md3Animated::cancel_exit);
                    }
                    child
                }
                Some((_, mut child, was_out)) if self.update.is_some() => {
                    if was_out {
                        animated_mut(&mut child).map(Md3Animated::cancel_exit);
                    }
                    if let Some(update) = &self.update {
                        let wrapped = animated_mut(&mut child).and_then(Md3Animated::content_mut);
                        match wrapped {
                            Some(content) => update(item, content),
                            None => update(item, child.as_mut()),
                        }
                    }
                    child
                }
                _ => {
                    self.builds += 1;
                    let mut child = (self.build)(item);
                    if let Some(wake) = &self.wake {
                        child.set_wakeup_notifier(wake.clone());
                    }
                    let mut child = self.wrap(child);
                    if let Some(wrapper) = animated_mut(&mut child) {
                        wrapper.animate_enter();
                    }
                    child
                }
            };
            children.push(child);
            keys.push(key);
        }
        if animated {
            let origin = self.origin;
            for (key, entries) in pool {
                for (item, mut child, was_out) in entries {
                    if let Some(wrapper) = animated_mut(&mut child) {
                        if !was_out {
                            wrapper.animate_exit(origin);
                        }
                        if !wrapper.is_exit_finished() {
                            children.push(child);
                            self.leaving.push((key.clone(), item));
                        }
                    }
                }
            }
        }
        self.inner.children = children;
        self.keys = keys;
        self.current = items;
        self.inner.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
    }
}

fn animated_mut(child: &mut Box<dyn Widget>) -> Option<&mut Md3Animated> {
    child.as_mut().as_any_mut().downcast_mut()
}

impl<T, K> Widget for KeyedList<T, K>
where
    T: Clone + PartialEq + Default + 'static,
    K: Hash + Eq + Clone + 'static,
{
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
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::DirtyFlags> {
        self.inner.dirty_flags()
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        !self.items.as_ref().is_some_and(Bind::has_pending) && self.inner.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        self.leaving.is_empty() && self.inner.tick_idle()
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn paint_subtree_cacheable(&self) -> bool {
        true
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        if let Some(items) = self.items.as_ref().and_then(Bind::take) {
            self.reconcile(items);
        }
        self.inner.layout(e, c)
    }
    fn set_wakeup_notifier(&mut self, wakeup: HostWake) {
        Bind::wake(self.items.as_ref(), &wakeup);
        self.wake = Some(wakeup.clone());
        self.inner.set_wakeup_notifier(wakeup);
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        if self.leaving.is_empty() {
            self.inner.visit_semantic_children(visit);
            return;
        }
        // Items on their way out are no longer part of the content.
        for child in self.inner.children().iter().take(self.keys.len()) {
            if visit(child.as_ref()).is_break() {
                break;
            }
        }
    }
    fn prepare_layout(&mut self, boxes: &HashMap<WidgetId, LayoutRect>) -> bool {
        if let Some(rect) = boxes.get(&self.id()) {
            self.origin = [rect.x, rect.y];
        }
        self.inner.prepare_layout(boxes)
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
        let active = self.inner.tick(dt);
        let live = self.keys.len();
        let leaving = self.leaving.len();
        for index in (0..leaving).rev() {
            let done = self
                .inner
                .children
                .get_mut(live + index)
                .and_then(animated_mut)
                .is_some_and(|wrapper| wrapper.is_exit_finished());
            if done && live + index < self.inner.children.len() {
                self.inner.children.remove(live + index);
                self.leaving.remove(index);
                self.inner.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
            }
        }
        active || !self.leaving.is_empty()
    }
}

#[cfg(test)]
mod deprecated_names {
    use super::*;
    use iron_engine_core::css::values::CssValue;

    #[test]
    #[allow(deprecated)]
    fn with_style_is_with_layout_style() {
        let style = FlexDivStyle::row().with_width(CssValue::Px(123.0));
        let list = KeyedList::new(
            vec![1u32],
            |i| *i,
            |_| Box::new(FlexContainer::col()) as Box<dyn Widget>,
        )
        .with_style(style.clone());
        assert_eq!(list.inner.style, style);
    }
}
