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
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::layout::LayoutEngine;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

type KeyFn<T, K> = dyn Fn(&T) -> K;
type BuildFn<T> = dyn Fn(&T) -> Box<dyn Widget>;
type UpdateFn<T> = dyn Fn(&T, &mut dyn Widget);

/// A mounted widget whose place in the new list is not known yet.
struct Mounted<T, K> {
    key: K,
    item: T,
    child: Box<dyn Widget>,
    /// It was on its way out.
    out: bool,
}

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
    /// computed or derived prop) reconcile by `key`. Items that share a key
    /// are matched where they are, then in order.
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

    /// A change is most often small: what is before it and after it is
    /// matched by position, in place, and only the rows in between, those
    /// that are not where they were, are looked up by key.
    fn reconcile(&mut self, items: Vec<T>) {
        if items == self.current && self.keys.len() == items.len() {
            return;
        }
        if let Some(transition) = &self.transition {
            transition.capture();
        }
        let mut old_items = std::mem::take(&mut self.current);
        let mut keys = std::mem::take(&mut self.keys);
        let mut children = std::mem::take(&mut self.inner.children);
        let leaving = std::mem::take(&mut self.leaving);
        // Those on their way out come after the last row, so the end of the
        // list is matched by position only without them.
        let settled = leaving.is_empty();
        let key_of = self.key.clone();
        let is_at = |(item, key): &(&T, &K)| key_of(item) == **key;
        let start = items.iter().zip(&keys).take_while(is_at).count();
        let most = items.len().min(keys.len()) - start;
        let end = match settled {
            true => (items.iter().rev().zip(keys.iter().rev()).take(most))
                .take_while(is_at)
                .count(),
            false => 0,
        };
        // The same widgets in the same order: only what the update marked
        // inside them changed, and the others are not asked again.
        let mut same = true;
        for ((child, old), item) in children.iter_mut().zip(&old_items).zip(&items).take(start) {
            same &= self.keep(child, old, item, false);
        }
        let last = children.iter_mut().rev().zip(old_items.iter().rev());
        for ((child, old), item) in last.zip(items.iter().rev()).take(end) {
            same &= self.keep(child, old, item, false);
        }
        if !settled || start + end < items.len().max(keys.len()) {
            let after = (
                keys.split_off(keys.len() - end),
                children.split_off(children.len() - end),
            );
            let moved = children.split_off(start);
            let before: Vec<_> = match settled {
                true => Vec::new(),
                false => moved.iter().map(|child| child.id()).collect(),
            };
            let live = (keys.split_off(start).into_iter()).zip(old_items.drain(start..));
            let known = live.map(|known| (known, false));
            let old = known
                .chain(leaving.into_iter().map(|known| (known, true)))
                .zip(moved)
                .map(|(((key, item), out), child)| {
                    Some(Mounted {
                        key,
                        item,
                        child,
                        out,
                    })
                })
                .collect();
            let new = items.get(start..items.len() - end).unwrap_or_default();
            let gone = self.place(new, old, &mut keys, &mut children);
            keys.extend(after.0);
            children.extend(after.1);
            children.extend(gone);
            let ids = children.iter().skip(start).map(|child| child.id());
            same &= !settled && ids.eq(before);
        }
        self.inner.children = children;
        self.keys = keys;
        self.current = items;
        if !same {
            self.inner.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Adds the widgets of `items` to `children`: those of `old` with the
    /// same key, or new ones. With a transition, answers what is left of
    /// `old`, on its way out, to go after the last row.
    fn place(
        &mut self,
        items: &[T],
        mut old: Vec<Option<Mounted<T, K>>>,
        keys: &mut Vec<K>,
        children: &mut Vec<Box<dyn Widget>>,
    ) -> Vec<Box<dyn Widget>> {
        let new: Vec<K> = items.iter().map(|item| (self.key)(item)).collect();
        // Rows that changed places leave those in between where they were.
        let mut found: Vec<Option<usize>> = match new.len() == old.len() {
            true => (new.iter().zip(&old).enumerate())
                .map(|(i, (key, old))| {
                    let old = old.as_ref().filter(|old| !old.out)?;
                    (old.key == *key).then_some(i)
                })
                .collect(),
            false => vec![None; new.len()],
        };
        // The first of each key not matched yet, and for each the one after it.
        let mut first: HashMap<&K, usize> = HashMap::with_capacity(old.len());
        let mut next = vec![None; old.len()];
        for (i, entry) in old.iter().enumerate().rev() {
            let Some(entry) = entry else { continue };
            if found.get(i) != Some(&Some(i)) {
                if let Some(next) = next.get_mut(i) {
                    *next = first.insert(&entry.key, i);
                }
            }
        }
        for (key, found) in new.iter().zip(&mut found) {
            if found.is_none() {
                *found = first.remove(key);
                let after = found.and_then(|i| next.get(i).copied().flatten());
                if let Some(after) = after {
                    first.insert(key, after);
                }
            }
        }
        for (item, found) in items.iter().zip(found) {
            let mounted = found.and_then(|i| old.get_mut(i)).and_then(Option::take);
            children.push(match mounted {
                Some(mut mounted) => {
                    self.keep(&mut mounted.child, &mounted.item, item, mounted.out);
                    mounted.child
                }
                None => self.build(item),
            });
        }
        keys.extend(new);
        let mut out = Vec::new();
        if self.transition.is_none() {
            return out;
        }
        for mut gone in old.into_iter().flatten() {
            if let Some(wrapper) = animated_mut(&mut gone.child) {
                if !gone.out {
                    wrapper.animate_exit(self.origin);
                }
                if !wrapper.is_exit_finished() {
                    out.push(gone.child);
                    self.leaving.push((gone.key, gone.item));
                }
            }
        }
        out
    }

    /// Brings the widget of an item that stays up to date with it. False when
    /// another widget had to be built in its place.
    fn keep(&mut self, child: &mut Box<dyn Widget>, old: &T, item: &T, out: bool) -> bool {
        let changed = old != item;
        if changed && self.update.is_none() {
            *child = self.build(item);
            return false;
        }
        if out {
            animated_mut(child).map(Md3Animated::cancel_exit);
        }
        if let Some(update) = self.update.as_ref().filter(|_| changed) {
            match animated_mut(child).and_then(Md3Animated::content_mut) {
                Some(content) => update(item, content),
                None => update(item, child.as_mut()),
            }
        }
        true
    }

    fn build(&mut self, item: &T) -> Box<dyn Widget> {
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
    /// Where the list is matters only to its layout transition.
    fn ignores_position(&self) -> bool {
        self.transition.is_none() && self.inner.ignores_position()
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
        self.inner.laid_out(e, c)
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
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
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

#[cfg(test)]
// Test code: an out-of-range index fails the test, it is not a user-facing crash.
#[allow(clippy::indexing_slicing)]
mod by_position {
    use super::*;

    type Item = (u32, u32);

    fn list(updates: bool, animated: bool) -> KeyedList<Item, u32> {
        let mut list = KeyedList::new(
            Vec::new(),
            |item: &Item| item.0,
            |_| Box::new(FlexContainer::col()) as Box<dyn Widget>,
        );
        if updates {
            list = list.with_update(|_, _| {});
        }
        if animated {
            list = list.with_layout_transition(&LayoutTransition::new());
        }
        list
    }

    /// One change of `items`, drawn by `draw`.
    fn edit(items: &mut Vec<Item>, fresh: &mut u32, draw: &mut dyn FnMut(usize) -> usize) {
        let len = items.len();
        *fresh += 1;
        match draw(9) {
            0 if len > 0 => drop(items.remove(draw(len))),
            1 => items.insert(draw(len + 1), (*fresh, 0)),
            2 if len > 0 => {
                let (a, b) = (draw(len), draw(len));
                items.swap(a, b);
            }
            3 if len > 0 => {
                let moved = items.remove(draw(len));
                items.insert(draw(len), moved);
            }
            4 if len > 0 => items[draw(len)].1 += 1,
            5 => items.reverse(),
            6 if len > 0 => items[draw(len)] = (*fresh, 0),
            7 => {
                items.truncate(draw(len + 1));
                items.extend((0..draw(12) as u32).map(|i| (*fresh * 1000 + i, 0)));
            }
            _ => (0..3).for_each(|_| {
                if items.len() > 1 {
                    let (a, b) = (draw(items.len()), draw(items.len()));
                    items.swap(a, b);
                    items[a].1 += 1;
                }
            }),
        }
    }

    fn drawn(seed: u64) -> impl FnMut(usize) -> usize {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        move |limit| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % limit.max(1) as u64) as usize
        }
    }

    /// Whatever changed, each row ends with the widget its key had, in the
    /// order of the items, and only new keys (and, with nothing to update
    /// them, changed values) are built.
    #[test]
    fn every_change_keeps_the_widget_of_each_key() {
        for seed in 1..=40 {
            for (updates, animated) in [(true, false), (false, false), (true, true), (false, true)]
            {
                let mut list = list(updates, animated);
                let mut draw = drawn(seed);
                let mut items: Vec<Item> = (0..20).map(|i| (i, 0)).collect();
                let mut fresh = 100;
                let mut had: HashMap<u32, (u32, WidgetId)> = HashMap::new();
                let mut builds = 0;
                for step in 0..60 {
                    let at = format!("seed {seed} step {step} {updates} {animated}");
                    let before: Vec<_> = list.children().iter().map(|c| c.id()).collect();
                    let flags = list.dirty_flags().cloned().unwrap_or_default();
                    flags.clear(Dirty::ALL);
                    list.set_items(items.clone());
                    let ids: Vec<_> = list.children().iter().map(|c| c.id()).collect();
                    assert_eq!(flags.is_dirty(Dirty::LAYOUT), ids != before, "{at}");
                    assert_eq!(ids.len(), items.len() + list.leaving.len(), "{at}");
                    let keys: Vec<_> = items.iter().map(|item| item.0).collect();
                    assert_eq!(list.keys(), keys, "{at}");
                    for (item, id) in items.iter().zip(&ids) {
                        match had.get(&item.0) {
                            Some((value, old)) if updates || *value == item.1 => {
                                assert_eq!(id, old, "{at}");
                            }
                            _ => {
                                assert!(!before.contains(id), "{at}");
                                builds += 1;
                            }
                        }
                    }
                    assert_eq!(list.builds(), builds, "{at}");
                    // One on its way out is still there to come back.
                    had = (items.iter().copied())
                        .chain(list.leaving.iter().map(|(_, item)| *item))
                        .zip(&ids)
                        .map(|(item, id)| (item.0, (item.1, *id)))
                        .collect();
                    assert_eq!(had.len(), ids.len(), "{at}: one widget each");
                    edit(&mut items, &mut fresh, &mut draw);
                }
            }
        }
    }

    /// Items that share a key each keep a widget of that key while there are
    /// enough of them.
    #[test]
    fn items_that_share_a_key_share_its_widgets() {
        for seed in 1..=40 {
            let mut list = list(true, false);
            let mut draw = drawn(seed);
            let mut had: HashMap<u32, Vec<WidgetId>> = HashMap::new();
            for step in 0..60 {
                let items: Vec<Item> = (0..draw(12)).map(|_| (draw(4) as u32, 0)).collect();
                let before = list.builds();
                list.set_items(items.clone());
                let mut now: HashMap<u32, Vec<WidgetId>> = HashMap::new();
                for (item, child) in items.iter().zip(list.children()) {
                    now.entry(item.0).or_default().push(child.id());
                }
                let mut built = 0;
                for (key, ids) in &now {
                    let old = had.get(key).map(Vec::as_slice).unwrap_or_default();
                    let kept = ids.iter().filter(|id| old.contains(id)).count();
                    assert_eq!(kept, old.len().min(ids.len()), "seed {seed} step {step}");
                    built += ids.len() - kept;
                }
                assert_eq!(list.builds() - before, built, "seed {seed} step {step}");
                had = now;
            }
        }
    }
}
