//! # Virtual list
//!
//! `VirtualList` shows `len()` items from a [`VirtualItemProvider`], mounting
//! only the visible window plus `overscan` items on each side:
//!
//! - the window comes from a binary search over the prefix sums of the heights
//!   ([`ItemExtent::Variable`]) or from a division ([`ItemExtent::Fixed`]);
//! - the list only remounts when the index window changes, and reuses by
//!   key the widget of an item that stays in the window (`build` does not grow
//!   while the window is the same); items that leave go back to the provider through `release`;
//! - scrolling is just `child_paint_offset` (no layout node changes inside the
//!   window);
//! - Positions are `f64` (the prefix sums, the scroll offset, the
//!   row offsets) and only distances to the viewport become `f32`. The
//!   mounted rows are laid out from the top of the window (not from the top
//!   of the content), and `child_paint_offset` is the distance from the
//!   window's top to the view's top, so 10 or 50 million rows of 52 dp
//!   (past the 2^24 dp an `f32` holds exactly) draw, hit and scroll to the
//!   exact dp;
//! - variable heights: the estimate is corrected by the real measurement of the
//!   mounted items, at most 2 corrections per frame;
//! - roving focus (`RovingFocus`), with Arrows, Home/End and PageUp/PageDown;
//!   focus stays on the list and the current item is the `active_descendant`, with a stable
//!   virtual id per key; `virtual_accessibility_nodes` publishes the
//!   mounted items and the focused item even when off screen.
//!
//! The widgets built by the provider stay out of the semantic tree: the
//! screen reader sees the virtual nodes (label from `accessibility_summary`).

use iron_engine_core::layout::engine::LayoutBoxes;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::graph::{Changes, ListPatch, Signal};
use iron_engine_core::core::keyboard::{KeyCode, RovingFocus};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::scroll_controller::{
    chain_wheel, paint_scrollbars, NoSnap, OverscrollEffect, ScrollAlign, ScrollAxis,
    ScrollBehavior, ScrollController, ScrollEdgeEffect, ScrollState, ScrollWake,
    ScrollbarInteraction, ScrollbarStyle, SnapAlign, SnapSource, SnapType, WheelClaim,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::{FlexDivStyle, LayoutPosition};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::motion::MotionScheme;
use std::cell::Cell;
#[path = "virtual_list_heights.rs"]
mod heights;
use heights::HeightIndex;

/// Default overscan: items mounted beyond the viewport on each side.
pub const VIRTUAL_LIST_OVERSCAN: usize = 3;
/// Variable-height corrections applied per frame.
pub const MAX_HEIGHT_CORRECTIONS_PER_FRAME: u32 = 2;

/// Source of the items of a [`VirtualList`].
pub trait VirtualItemProvider {
    /// Total number of available items.
    fn len(&self) -> usize;
    /// Whether there are no items; by default, equivalent to `len() == 0`.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Stable key of the item (identity for reuse and accessibility).
    fn key(&self, index: usize) -> u64;
    /// Estimated height in dp, used before the item is measured.
    fn estimate_height(&self, _index: usize) -> f32 {
        md3_design::ComponentMetrics::MATERIAL3.virtual_list_row
    }
    /// The estimates of items `start..start + out.len()`, written
    /// to `out`. The list asks for a block of items at a time when it
    /// builds its heights; the default asks
    /// [`estimate_height`](Self::estimate_height) for each, called directly
    /// rather than through the list's `dyn` provider, so a provider seldom
    /// needs its own.
    fn estimate_heights(&self, start: usize, out: &mut [f32]) {
        for (k, h) in out.iter_mut().enumerate() {
            *h = self.estimate_height(start + k);
        }
    }
    /// Builds the widget of the item that entered the window.
    fn build(&mut self, index: usize) -> Box<dyn Widget>;
    /// Receives back the widget of an item that left the window.
    fn release(&mut self, _key: u64, _widget: Box<dyn Widget>) {}
    /// Text of the item's semantic node.
    fn accessibility_summary(&self, index: usize) -> String;
    /// Whether the item at the given index is disabled; by default, none is.
    fn is_disabled(&self, _index: usize) -> bool {
        false
    }
    /// Whether activating the item does something, in a list with
    /// `with_on_activate`; by default every item does. An item that answers
    /// `false` keeps the focus and the selection and declares no action to
    /// assistive technology (a role that is an action by itself, such as
    /// `ListBoxOption`, still offers its own).
    fn is_activatable(&self, _index: usize) -> bool {
        true
    }
    /// How far above and below the item, in dp, a finger's press still means
    /// it, when the widget around the list sends such presses to the item. The
    /// list only declares it
    /// ([`with_finger_area`](AccessibleNode::with_finger_area)); by default an
    /// item takes the presses on itself.
    fn finger_reach(&self, _index: usize) -> (f32, f32) {
        (0.0, 0.0)
    }
    /// A signal whose value changes whenever the items change, for a
    /// provider over a reactive collection (see [`ListItemProvider`]). The
    /// list then wakes by itself and asks [`take_changes`](Self::take_changes).
    fn change_signal(&self) -> Option<Signal<u64>> {
        None
    }
    /// What changed since the last call, so the list applies only that
    /// ([`VirtualList::apply_changes`]); `None` when nothing is pending.
    fn take_changes(&mut self) -> Option<Changes<ListPatch>> {
        None
    }
}

/// Item height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ItemExtent {
    /// All items have this height (dp).
    Fixed(f32),
    /// Per-item estimate, corrected by measurement.
    Variable,
}

/// The items of a list as snap points: item `i` snaps at
/// `align.offset(top(i), height(i), view)`, increasing with `i`, so the
/// points around an offset come from a binary search (no list of 100 000
/// offsets is built). Computed in `f64`.
struct ItemSnaps<'a> {
    extent: ItemExtent,
    heights: &'a HeightIndex,
    /// Items that snap (0: none).
    len: usize,
    align: SnapAlign,
    view: f32,
}

impl ItemSnaps<'_> {
    fn point(&self, index: usize) -> f64 {
        let (top, height) = match self.extent {
            ItemExtent::Fixed(h) => (index as f64 * f64::from(finite(h)), finite(h)),
            ItemExtent::Variable => (self.heights.offset(index), self.heights.height(index)),
        };
        let (height, view) = (f64::from(height), f64::from(self.view));
        match self.align {
            SnapAlign::Start => top,
            SnapAlign::Center => top + (height - view) * 0.5,
            SnapAlign::End => top + height - view,
        }
    }
}

impl SnapSource for ItemSnaps<'_> {
    fn around(&self, axis: ScrollAxis, offset: f32) -> (Option<f32>, Option<f32>) {
        let (before, after) = self.around_precise(axis, f64::from(offset));
        (before.map(|p| p as f32), after.map(|p| p as f32))
    }

    fn around_precise(&self, axis: ScrollAxis, offset: f64) -> (Option<f64>, Option<f64>) {
        if axis != ScrollAxis::Vertical || self.len == 0 || !offset.is_finite() {
            return (None, None);
        }
        let (mut lo, mut hi) = (0, self.len);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.point(mid) < offset {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let after = (lo < self.len).then(|| self.point(lo));
        let before = match after {
            Some(p) if p == offset => Some(p),
            _ => lo.checked_sub(1).map(|i| self.point(i)),
        };
        (before, after)
    }
}

/// The snap points of a [`VirtualList`] (`$list`), borrowing only the
/// fields they need so the controller can be borrowed mutably beside them.
macro_rules! item_snaps {
    ($list:ident) => {
        ItemSnaps {
            extent: $list.extent,
            heights: &$list.heights,
            len: if $list.scroll.snap_type() == SnapType::None {
                0
            } else {
                $list.provider.len()
            },
            align: $list.snap_align,
            view: $list.bounds.height,
        }
    };
}

type Activate = dyn Fn(usize);
type SelectedFn = dyn Fn(usize) -> bool;

/// Vertical virtual list (see the module).
pub struct VirtualList {
    id: WidgetId,
    provider: Box<dyn VirtualItemProvider>,
    extent: ItemExtent,
    overscan: usize,
    scroll: ScrollController,
    /// Layout style of the list container.
    pub style: FlexDivStyle,
    /// Known heights (estimated or measured) and their running sums, only
    /// in `Variable` (in blocks, see `virtual_list_heights`).
    heights: HeightIndex,
    /// A column `FlexContainer` with one row (`FlexContainer`) per mounted item.
    content: Vec<Box<dyn Widget>>,
    window: Range<usize>,
    keys: Vec<u64>,
    bounds: LayoutRect,
    focus: usize,
    focused: bool,
    selected: Option<usize>,
    virtual_ids: HashMap<u64, WidgetId>,
    /// Reverse of `virtual_ids` (O(1) screen-reader lookup).
    virtual_keys: HashMap<WidgetId, u64>,
    label: String,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    role: AccessibilityRole,
    item_role: AccessibilityRole,
    builds: u64,
    corrections: u32,
    last_corrections: u32,
    /// The frame's last allowed correction mounted rows that are not
    /// measured yet: the next frame must look at them. A host draws again
    /// only while a tick is active, so `tick` reports it and marks layout.
    corrections_pending: bool,
    /// Scratch of `remount` and `prune_ids`, kept between calls (a
    /// step that crosses a row allocated a map and two vectors, and a set).
    remount_pool: HashMap<u64, Box<dyn Widget>>,
    prune_keep: std::collections::HashSet<u64>,
    on_activate: Option<Rc<Activate>>,
    retained: RetainedContainer,
    focusable: bool,
    /// Selection kept by the owner (multi-selection); overrides `selected`.
    selection_source: Option<Rc<SelectedFn>>,
    multiselectable: bool,
    /// The item edge that lines up when the list snaps.
    snap_align: SnapAlign,
    scrollbar: ScrollbarStyle,
    edges: Option<ScrollEdgeEffect>,
    /// The edge band the theme asks for, dp.
    theme_edges: f32,
    bar: ScrollbarInteraction,
    wake: Option<ScrollWake>,
    /// The theme's motion scheme, read while painting.
    scheme: Cell<MotionScheme>,
    /// Wakes the list when its provider's collection changes.
    changes: Option<Bind<u64>>,
}

impl std::fmt::Debug for VirtualList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VirtualList")
            .field("id", &self.id)
            .field("len", &self.provider.len())
            .field("window", &self.window)
            .field("extent", &self.extent)
            .finish_non_exhaustive()
    }
}

impl VirtualList {
    /// Creates a virtual list from the item provider and the extent of each item.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(provider: impl VirtualItemProvider + 'static, extent: ItemExtent) -> Self {
        Self::from_box(Box::new(provider), extent)
    }

    with_id_builder!();

    /// Same as `new`, but takes the provider already boxed.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_box(provider: Box<dyn VirtualItemProvider>, extent: ItemExtent) -> Self {
        let mut content = FlexContainer::col();
        content.style.flex_shrink = 0.0;
        content.style.width = CssValue::Percent(100.0);
        // The mounted rows sit over the list, out of its flow, so they
        // never size it (see `layout`).
        content.style.position = LayoutPosition::Absolute;
        content.style.inset_top = CssValue::Dp(0.0);
        content.style.inset_left = CssValue::Dp(0.0);
        let mut list = Self {
            id: WidgetId::next(),
            provider,
            extent,
            overscan: VIRTUAL_LIST_OVERSCAN,
            scroll: ScrollController::new().with_overscroll(OverscrollEffect::Spring),
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            heights: HeightIndex::default(),
            content: vec![Box::new(content)],
            window: 0..0,
            keys: Vec::new(),
            bounds: LayoutRect::default(),
            focus: 0,
            focused: false,
            selected: None,
            virtual_ids: HashMap::new(),
            virtual_keys: HashMap::new(),
            label: String::new(),
            label_bind: None,
            role: AccessibilityRole::List,
            item_role: AccessibilityRole::ListItem,
            builds: 0,
            corrections: 0,
            last_corrections: 0,
            corrections_pending: false,
            remount_pool: HashMap::new(),
            prune_keep: std::collections::HashSet::new(),
            on_activate: None,
            retained: RetainedContainer::new(),
            focusable: true,
            selection_source: None,
            multiselectable: false,
            snap_align: SnapAlign::Start,
            scrollbar: ScrollbarStyle::default(),
            edges: None,
            theme_edges: 0.0,
            bar: ScrollbarInteraction::default(),
            wake: None,
            scheme: Cell::new(MotionScheme::Standard),
            changes: None,
        };
        list.reset_heights();
        if let Some(signal) = list.provider.change_signal() {
            list.changes = Some(
                Bind::new(Prop::Signal(signal))
                    .marking(list.retained.handle(), Dirty::LAYOUT | Dirty::PAINT),
            );
        }
        list
    }

    /// Sets how many extra items are mounted beyond the visible area (builder).
    pub fn with_overscan(mut self, overscan: usize) -> Self {
        self.overscan = overscan;
        self
    }

    /// Sets the accessible label of the list (builder): a fixed text or a
    /// signal the list follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = label;
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// Updates the accessibility label; no work if equal.
    pub fn set_label(&mut self, label: &str) {
        if self.label != label {
            self.label = label.to_owned();
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// A new fixed item height (the text scale changed); measures
    /// again and remounts the window only when it really changed.
    pub fn set_fixed_extent(&mut self, height: f32) {
        if self.extent != ItemExtent::Fixed(height) {
            self.extent = ItemExtent::Fixed(height);
            self.invalidate();
        }
    }

    /// Roles of the container and items (default `List`/`ListItem`).
    pub fn with_roles(mut self, role: AccessibilityRole, item_role: AccessibilityRole) -> Self {
        self.role = role;
        self.item_role = item_role;
        self
    }

    /// Fixed viewport height (default: 100% of the parent).
    pub fn with_height(mut self, height: f32) -> Self {
        self.style.height = CssValue::Dp(height);
        self
    }

    /// `false` removes the list from the Tab order (focus stays in a field
    /// that controls the list through the active descendant, as in the palette).
    pub fn with_focusable(mut self, focusable: bool) -> Self {
        self.focusable = focusable;
        self
    }

    /// The owner keeps the selection (for example a multi-selection
    /// set); the item nodes report `selected` from `source` instead of the
    /// last activated item.
    pub fn with_selection_source(mut self, source: impl Fn(usize) -> bool + 'static) -> Self {
        self.selection_source = Some(Rc::new(source));
        self
    }

    /// The container node announces multiple selection.
    pub fn with_multiselectable(mut self, multiselectable: bool) -> Self {
        self.multiselectable = multiselectable;
        self
    }

    /// Restores and records the offset through `state`, which other components
    /// can watch. The restored value is clamped at the next layout.
    pub fn with_state(mut self, state: ScrollState) -> Self {
        state.attach_view(self.retained.handle());
        self.scroll = std::mem::take(&mut self.scroll).with_state(state);
        self
    }

    /// What happens at the edges; [`OverscrollEffect::Spring`] (the
    /// default) stretches and springs back like iOS.
    pub fn with_overscroll(mut self, effect: OverscrollEffect) -> Self {
        self.scroll.set_overscroll(effect);
        self
    }

    /// Snaps to the items (CSS `scroll-snap-type` on the list and
    /// `scroll-snap-align: align` on every item). Only the vertical axis
    /// applies.
    pub fn with_snap(mut self, snap: SnapType, align: SnapAlign) -> Self {
        self.scroll.set_snap_type(snap);
        self.snap_align = align;
        self
    }

    /// Blurs and fades the rows as they go under an edge, where a bar lies
    /// over the list. Give it the height of the bar.
    pub fn with_edge_effect(mut self, effect: ScrollEdgeEffect) -> Self {
        self.edges = Some(effect);
        self
    }
    fn edge_effect(&self) -> Option<ScrollEdgeEffect> {
        ScrollEdgeEffect::resolve(self.edges, self.theme_edges)
    }

    /// The scrollbar's look and behavior (see [`ScrollbarStyle`]).
    pub fn with_scrollbar(mut self, style: ScrollbarStyle) -> Self {
        self.scrollbar = style;
        self
    }

    /// Scrolls to `offset` (dp), smooth or instant (CSSOM
    /// `scrollTo`); with mandatory snapping it ends on an item.
    pub fn scroll_to_with(&mut self, offset: f32, behavior: ScrollBehavior) {
        self.scroll.set_motion_scheme(self.scheme.get());
        let snaps = item_snaps!(self);
        if self.scroll.scroll_to_with(0.0, offset, behavior, &snaps) {
            self.after_scroll();
        }
    }

    /// Brings item `index` into view at `align` (CSSOM
    /// `scrollIntoView`), smooth or instant. Focus does not move.
    pub fn scroll_to_index(&mut self, index: usize, align: ScrollAlign, behavior: ScrollBehavior) {
        if index >= self.len() {
            return;
        }
        self.scroll.set_motion_scheme(self.scheme.get());
        let (top, height) = (self.offset_of_precise(index), self.height_of(index));
        let snaps = item_snaps!(self);
        if self
            .scroll
            .scroll_span_into_view(top, height, align, behavior, &snaps)
        {
            self.after_scroll();
        }
    }

    /// Whether item `index` is selected (by the selection source when
    /// there is one).
    pub fn is_selected(&self, index: usize) -> bool {
        match &self.selection_source {
            Some(source) => source(index),
            None => self.selected == Some(index),
        }
    }

    /// The provider's text for item `index` (type-ahead uses it).
    pub fn item_summary(&self, index: usize) -> String {
        self.provider.accessibility_summary(index)
    }

    /// Whether item `index` is disabled.
    pub fn item_disabled(&self, index: usize) -> bool {
        self.provider.is_disabled(index)
    }

    /// The provider's key for item `index`.
    pub fn item_key(&self, index: usize) -> u64 {
        self.provider.key(index)
    }

    /// The viewport (the list's laid-out box).
    pub fn viewport(&self) -> LayoutRect {
        self.bounds
    }

    /// The item's rectangle on screen (scroll applied).
    pub fn item_rect(&self, index: usize) -> LayoutRect {
        self.row_rect(index)
    }

    /// Paints a change of selection or focus decoration owned by a
    /// wrapper (nothing is mounted).
    pub fn mark_paint(&mut self) {
        self.retained.mark(Dirty::PAINT);
    }

    /// Enter, Space, click or accessibility action on an item.
    pub fn with_on_activate(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_activate = Some(Rc::new(callback));
        self
    }

    /// Number of items in the provider.
    pub fn len(&self) -> usize {
        self.provider.len()
    }

    /// Whether the list has no items.
    pub fn is_empty(&self) -> bool {
        self.provider.is_empty()
    }

    /// Indices mounted right now.
    pub fn mounted_range(&self) -> Range<usize> {
        self.window.clone()
    }

    /// Number of items currently mounted in the widget tree.
    pub fn mounted_count(&self) -> usize {
        self.keys.len()
    }

    /// How many times `build` was called.
    pub fn build_count(&self) -> u64 {
        self.builds
    }

    /// Variable-height corrections applied in the last frame (at most
    /// [`MAX_HEIGHT_CORRECTIONS_PER_FRAME`]).
    pub fn height_corrections(&self) -> u32 {
        self.last_corrections
    }

    /// Index of the item with keyboard focus.
    pub fn focus_index(&self) -> usize {
        self.focus
    }

    /// Index of the selected item, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Scroll controller of the list.
    pub fn controller(&self) -> &ScrollController {
        &self.scroll
    }

    /// Stable virtual id of the item with key `key`, if it was already published.
    pub fn virtual_id(&self, key: u64) -> Option<WidgetId> {
        self.virtual_ids.get(&key).copied()
    }

    /// The provider changed (items inserted, removed or replaced): measures again
    /// and remounts the window.
    ///
    /// Rows whose key survives are kept (no rebuild) and
    /// their measured heights are carried over, so the view does not jump.
    pub fn invalidate(&mut self) {
        self.reset_heights_by_key();
        self.focus = self.focus.min(self.len().saturating_sub(1));
        self.remeasure();
        // Same key may carry new data: release the rows so `remount`
        // rebuilds their content. Ids (by key), measured heights and the
        // scroll offset are kept, so the view neither jumps nor re-announces.
        let keys = std::mem::take(&mut self.keys);
        let rows = self
            .content_mut()
            .map(|c| std::mem::take(&mut c.children))
            .unwrap_or_default();
        for (key, row) in keys.into_iter().zip(rows) {
            self.release_row(key, row);
        }
        self.window = 0..0;
        self.remount();
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// The provider's items were reordered, added or removed, and the
    /// items with the keys in `updated` changed in place. Re-lays the window
    /// keeping the mounted row of every other key (no rebuild) and building
    /// only new or updated items; measured heights follow their keys. For a
    /// provider that reorders its items itself (a sorted or filtered view),
    /// where [`apply_changes`](Self::apply_changes) does not apply.
    pub fn reorder(&mut self, updated: &[u64]) {
        self.reset_heights_by_key();
        if !updated.is_empty() {
            let mut slots: Vec<usize> = self
                .keys
                .iter()
                .enumerate()
                .filter(|(_, k)| updated.contains(k))
                .map(|(i, _)| i)
                .collect();
            slots.sort_unstable_by(|a, b| b.cmp(a));
            for slot in slots {
                let row = self
                    .content_mut()
                    .and_then(|c| (slot < c.children.len()).then(|| c.children.remove(slot)));
                if let Some(row) = row {
                    let key = self.keys.remove(slot);
                    self.release_row(key, row);
                }
            }
        }
        self.focus = self.focus.min(self.len().saturating_sub(1));
        self.remeasure();
        self.window = 0..0;
        self.remount();
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Heights again from the provider; the measured heights of the mounted
    /// rows are carried over by key.
    fn reset_heights_by_key(&mut self) {
        let measured: HashMap<u64, f32> = match self.extent {
            ItemExtent::Variable => self
                .window
                .clone()
                .zip(self.keys.iter())
                .filter(|(i, _)| *i < self.heights.len())
                .map(|(i, k)| (*k, self.heights.height(i)))
                .collect(),
            ItemExtent::Fixed(_) => HashMap::new(),
        };
        self.reset_heights();
        if !measured.is_empty() {
            let len = self.heights.len();
            for i in self.window.start.min(len)..self.window.end.min(len) {
                if let Some(h) = measured.get(&self.provider.key(i)) {
                    self.heights.set(i, *h);
                }
            }
        }
    }

    /// Rebuilds the mounted row of `index` (its item changed in place).
    /// Nothing happens when the item is not mounted: it is built fresh when
    /// it scrolls in. True when a row was rebuilt.
    pub fn refresh_index(&mut self, index: usize) -> bool {
        if !self.window.contains(&index) {
            return false;
        }
        let slot = index - self.window.start;
        let key = self.provider.key(index);
        let fixed = match self.extent {
            ItemExtent::Fixed(h) => Some(finite(h)),
            ItemExtent::Variable => None,
        };
        self.builds += 1;
        let widget = self.provider.build(index);
        let row = self.row(fixed, widget);
        if let Some(wake) = &self.wake {
            let mut row = row;
            row.set_wakeup_notifier(wake.clone());
            return self.replace_row(slot, key, row);
        }
        self.replace_row(slot, key, row)
    }

    fn replace_row(&mut self, slot: usize, key: u64, row: Box<dyn Widget>) -> bool {
        let old = match self.content_mut().and_then(|c| c.children.get_mut(slot)) {
            Some(current) => std::mem::replace(current, row),
            None => return false,
        };
        let old_key = self.keys.get(slot).copied().unwrap_or(key);
        if let Some(k) = self.keys.get_mut(slot) {
            *k = key;
        }
        self.release_row(old_key, old);
        if let Some(content) = self.content_mut() {
            content.mark_dirty(Dirty::LAYOUT);
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        true
    }

    /// Applies the changes of a keyed collection without starting over.
    /// Heights shift from the first changed position only; rows whose key
    /// is still in the window keep their widget; rows of updated items are
    /// rebuilt; only new items are built. `Reset` falls back to
    /// [`invalidate`](Self::invalidate).
    pub fn apply_changes(&mut self, patches: &[ListPatch]) {
        if patches.contains(&ListPatch::Reset) {
            self.invalidate();
            return;
        }
        let mut updated: std::collections::HashSet<u64> = std::collections::HashSet::new();
        let mut first_changed: Option<usize> = None;
        let mut structural = false;
        let variable = matches!(self.extent, ItemExtent::Variable);
        for patch in patches {
            match *patch {
                ListPatch::Insert { index, count } => {
                    structural = true;
                    if variable {
                        let at = index.min(self.heights.len());
                        let new: Vec<f32> = (at..at + count)
                            .map(|i| finite(self.provider.estimate_height(i)))
                            .collect();
                        self.heights.insert(at, new);
                    }
                    first_changed = Some(first_changed.map_or(index, |f| f.min(index)));
                }
                ListPatch::Remove { index, count } => {
                    structural = true;
                    if variable {
                        self.heights.remove(index, index.saturating_add(count));
                    }
                    first_changed = Some(first_changed.map_or(index, |f| f.min(index)));
                }
                ListPatch::Move { from, to } => {
                    structural = true;
                    if variable {
                        self.heights.move_item(from, to);
                    }
                    let low = from.min(to);
                    first_changed = Some(first_changed.map_or(low, |f| f.min(low)));
                }
                ListPatch::Update { key, .. } => {
                    updated.insert(key);
                }
                ListPatch::Reset => {}
            }
        }
        if variable {
            // Keep `heights` the length of the provider whatever happened.
            let len = self.provider.len();
            let known = self.heights.len();
            if known > len {
                self.heights.remove(len, known);
            } else if known < len {
                let new: Vec<f32> = (known..len)
                    .map(|i| finite(self.provider.estimate_height(i)))
                    .collect();
                self.heights.insert(known, new);
            }
        }
        // Rows of items changed in place are released, so `remount` builds
        // them again; every other mounted key keeps its widget.
        if !updated.is_empty() {
            let mut slots: Vec<usize> = self
                .keys
                .iter()
                .enumerate()
                .filter(|(_, k)| updated.contains(k))
                .map(|(i, _)| i)
                .collect();
            slots.sort_unstable_by(|a, b| b.cmp(a));
            for slot in slots {
                let row = self
                    .content_mut()
                    .and_then(|c| (slot < c.children.len()).then(|| c.children.remove(slot)));
                if let Some(row) = row {
                    let key = self.keys.remove(slot);
                    self.release_row(key, row);
                }
            }
        }
        if structural || !updated.is_empty() {
            self.focus = self.focus.min(self.len().saturating_sub(1));
            self.remeasure();
            // Force the window to be laid out again (positions may have
            // shifted), reusing rows by key.
            self.window = 0..0;
            self.remount();
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Applies what the provider's collection changed, if anything.
    fn sync_provider_changes(&mut self) {
        let Some(bind) = &self.changes else {
            return;
        };
        if bind.take().is_none() {
            return;
        }
        match self.provider.take_changes() {
            Some(Changes::Patches(patches)) => self.apply_changes(&patches),
            Some(Changes::Reset) => self.invalidate(),
            None => {}
        }
    }

    fn publish_id(&mut self, key: u64) {
        if let std::collections::hash_map::Entry::Vacant(slot) = self.virtual_ids.entry(key) {
            let id = WidgetId::next();
            slot.insert(id);
            self.virtual_keys.insert(id, key);
        }
    }

    /// Keeps ids only for mounted rows and the focused item (bounded maps).
    fn prune_ids(&mut self) {
        let focus_key = (self.focus < self.len()).then(|| self.provider.key(self.focus));
        if self.virtual_ids.len() <= self.keys.len() + usize::from(focus_key.is_some()) {
            return;
        }
        // A set kept between calls.
        let mut keep = std::mem::take(&mut self.prune_keep);
        keep.clear();
        keep.extend(self.keys.iter().copied().chain(focus_key));
        self.virtual_ids.retain(|k, _| keep.contains(k));
        self.virtual_keys.retain(|_, k| keep.contains(k));
        self.prune_keep = keep;
    }

    fn reset_heights(&mut self) {
        self.heights = match self.extent {
            ItemExtent::Variable => {
                let provider = &self.provider;
                HeightIndex::from_blocks(provider.len(), |start, out| {
                    provider.estimate_heights(start, out);
                    for h in out {
                        *h = finite(*h);
                    }
                })
            }
            ItemExtent::Fixed(_) => HeightIndex::default(),
        };
    }

    /// Top of item `index` in content space, rounded to `f32` (exact up to
    /// 2^24 dp; see [`offset_of_precise`](Self::offset_of_precise)).
    pub fn offset_of(&self, index: usize) -> f32 {
        self.offset_of_precise(index) as f32
    }

    /// Top of item `index` in content space, exactly. 10 million
    /// rows of 52 dp end at 520 million dp, where an `f32` is 32 dp apart.
    pub fn offset_of_precise(&self, index: usize) -> f64 {
        match self.extent {
            ItemExtent::Fixed(h) => index as f64 * f64::from(finite(h)),
            ItemExtent::Variable => self.heights.offset(index),
        }
    }

    fn height_of(&self, index: usize) -> f32 {
        match self.extent {
            ItemExtent::Fixed(h) => finite(h),
            ItemExtent::Variable => self.heights.height(index),
        }
    }

    /// Total height of all items summed, rounded to `f32` (see
    /// [`total_height_precise`](Self::total_height_precise)).
    pub fn total_height(&self) -> f32 {
        self.total_height_precise() as f32
    }

    /// Total height of all items summed, exactly.
    pub fn total_height_precise(&self) -> f64 {
        match self.extent {
            ItemExtent::Fixed(h) => self.len() as f64 * f64::from(finite(h)),
            ItemExtent::Variable => self.heights.total(),
        }
    }

    /// Item that contains content coordinate `y` (binary search). An `f32`
    /// content coordinate past 2^24 dp is already rounded: use
    /// [`index_at_precise`](Self::index_at_precise) or
    /// [`index_at_screen_y`](Self::index_at_screen_y) there.
    pub fn index_at(&self, y: f32) -> usize {
        self.index_at_precise(f64::from(y))
    }

    /// Item that contains content coordinate `y`, given exactly.
    pub fn index_at_precise(&self, y: f64) -> usize {
        let len = self.len();
        if len == 0 {
            return 0;
        }
        let y = y.max(0.0);
        let index = match self.extent {
            ItemExtent::Fixed(h) if h > 0.0 => (y / f64::from(h)) as usize,
            ItemExtent::Fixed(_) => 0,
            ItemExtent::Variable => self.heights.index_at(y),
        };
        index.min(len - 1)
    }

    /// Item drawn at screen coordinate `y` (the space of
    /// [`item_rect`](Self::item_rect) and of pointer events), with the
    /// scroll and any overscroll stretch applied in `f64`. Hit tests use
    /// this instead of adding the offset to `y` in `f32`, which picks the
    /// wrong row past 2^24 dp.
    pub fn index_at_screen_y(&self, y: f32) -> usize {
        let top = self.scroll.visual_offset_precise().1;
        self.index_at_precise(top + f64::from(y - self.bounds.y))
    }

    /// The vertical scroll offset, exactly (the controller's
    /// `offset_y` rounds it to `f32`).
    pub fn scroll_offset(&self) -> f64 {
        self.scroll.offset_precise().1
    }

    /// Top of the mounted window in content space: the mounted rows
    /// are laid out from it, and painted at its distance from the view.
    fn window_origin(&self) -> f64 {
        self.offset_of_precise(self.window.start)
    }

    fn desired_window(&self) -> Range<usize> {
        let len = self.len();
        let view = self.bounds.height;
        if len == 0 || view <= 0.0 {
            return 0..0;
        }
        let top = self.scroll_offset();
        let first = self.index_at_precise(top);
        let last = self.index_at_precise(top + f64::from(view) - 0.01);
        first.saturating_sub(self.overscan)..(last + 1 + self.overscan).min(len)
    }

    fn content_mut(&mut self) -> Option<&mut FlexContainer> {
        self.content
            .first_mut()?
            .as_any_mut()
            .downcast_mut::<FlexContainer>()
    }

    fn row(&self, height: Option<f32>, child: Box<dyn Widget>) -> Box<dyn Widget> {
        let mut row = FlexContainer::col().with_child_box(child);
        row.style.flex_shrink = 0.0;
        row.style.width = CssValue::Percent(100.0);
        if let Some(h) = height {
            row.style.height = CssValue::Dp(h);
            row.style.min_height = CssValue::Dp(h);
            row.style.max_height = CssValue::Dp(h);
        }
        Box::new(row)
    }

    fn release_row(&mut self, key: u64, mut row: Box<dyn Widget>) {
        let inner = row
            .as_any_mut()
            .downcast_mut::<FlexContainer>()
            .and_then(|r| r.children.pop());
        if let Some(widget) = inner {
            self.provider.release(key, widget);
        }
    }

    /// Mounts the desired window, reusing rows by key. `true` when it changed.
    fn remount(&mut self) -> bool {
        let window = self.desired_window();
        if window == self.window && self.keys.len() == window.len() {
            return false;
        }
        // The old rows go to a pool kept between calls, and the
        // vectors of the old window carry the new one (no allocation once
        // they have the window's size).
        let mut keys = std::mem::take(&mut self.keys);
        let mut rows = self
            .content_mut()
            .map(|c| std::mem::take(&mut c.children))
            .unwrap_or_default();
        let mut pool = std::mem::take(&mut self.remount_pool);
        pool.clear();
        pool.extend(keys.drain(..).zip(rows.drain(..)));
        let fixed = match self.extent {
            ItemExtent::Fixed(h) => Some(finite(h)),
            ItemExtent::Variable => None,
        };
        rows.reserve(window.len());
        keys.reserve(window.len());
        for index in window.clone() {
            let key = self.provider.key(index);
            let row = match pool.remove(&key) {
                Some(row) => row,
                None => {
                    self.builds += 1;
                    let widget = self.provider.build(index);
                    self.row(fixed, widget)
                }
            };
            self.publish_id(key);
            rows.push(row);
            keys.push(key);
        }
        for (key, row) in pool.drain() {
            self.release_row(key, row);
        }
        self.remount_pool = pool;
        // The rows are laid out from the window's top (see
        // `window_origin` and `child_paint_offset`), never at a content
        // coordinate an `f32` cannot hold.
        if let Some(content) = self.content_mut() {
            content.children = rows;
            content.mark_dirty(Dirty::LAYOUT);
        }
        self.keys = keys;
        self.window = window;
        self.prune_ids();
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        true
    }

    fn remeasure(&mut self) -> bool {
        let total = self.total_height_precise();
        self.scroll.set_extents_precise(
            (self.bounds.width, self.bounds.height),
            (f64::from(self.bounds.width), total),
        )
    }

    /// Scrolls to `offset` (dp). Within the mounted window this is paint only.
    pub fn scroll_to(&mut self, offset: f32) {
        self.scroll_to_precise(f64::from(offset));
    }

    /// [`scroll_to`](Self::scroll_to) with the offset given exactly
    /// (a place saved with [`scroll_offset`](Self::scroll_offset)).
    pub fn scroll_to_precise(&mut self, offset: f64) {
        if self.scroll.scroll_to_precise(0.0, offset) {
            self.after_scroll();
        }
    }

    /// Scrolls by `delta` dp from the exact offset (an autoscroll
    /// step while dragging). `offset_y() + delta` in `f32` would lose a
    /// small step far down a long list.
    pub fn scroll_by(&mut self, delta: f32) {
        if self.scroll.scroll_by(0.0, delta) {
            self.after_scroll();
        }
    }

    fn after_scroll(&mut self) {
        if !self.remount() {
            self.retained.mark(Dirty::PAINT);
        }
        self.bar.show(&self.scrollbar, self.wake.as_ref());
    }

    /// Thumb drag, track paging and thumb hover. `Some` when the
    /// scrollbar took the event.
    fn scrollbar_pointer(&mut self, target: WidgetId, event: &DomEvent) -> Option<EventResponse> {
        let track = self.bounds;
        let owns = |list: &Self| {
            fn walk(children: &[Box<dyn Widget>], target: WidgetId) -> bool {
                children
                    .iter()
                    .any(|c| c.id() == target || walk(c.children(), target))
            }
            target == list.id || walk(&list.content, target)
        };
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } => {
                if !track.contains_point(x, y)
                    || ScrollbarInteraction::hit(&self.scroll, track, &self.scrollbar, x, y)
                        .is_none()
                    || !owns(self)
                {
                    self.bar.take_click();
                    return None;
                }
                let snaps = item_snaps!(self);
                self.bar
                    .pointer_down(&mut self.scroll, track, &self.scrollbar, x, y, &snaps);
                self.after_scroll();
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerMove { x, y } if self.bar.is_dragging() => {
                if self
                    .bar
                    .pointer_move(&mut self.scroll, track, &self.scrollbar, x, y)
                {
                    self.after_scroll();
                }
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerMove { x, y }
                if (self.scrollbar.near(track, x, y) || self.bar.hovered().is_some())
                    && owns(self) =>
            {
                if self
                    .bar
                    .pointer_move(&mut self.scroll, track, &self.scrollbar, x, y)
                {
                    let shown = self.bar.show(&self.scrollbar, self.wake.as_ref());
                    if shown || self.scrollbar.hover_shows() {
                        self.retained.mark(Dirty::PAINT);
                    }
                }
                None
            }
            DomEventKind::PointerUp { button: 0, .. } if self.bar.is_dragging() => {
                self.bar.pointer_up();
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerCancel if self.bar.is_dragging() => {
                self.bar.pointer_up();
                self.bar.take_click();
                Some(EventResponse::Handled)
            }
            DomEventKind::PointerLeave if self.bar.hovered().is_some() && owns(self) => {
                if self.bar.leave() && self.scrollbar.hover_shows() {
                    self.retained.mark(Dirty::PAINT);
                }
                None
            }
            DomEventKind::Click if owns(self) && self.bar.take_click() => {
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }

    /// Moves focus to `index` and scrolls it into view.
    pub fn focus_item(&mut self, index: usize) {
        if index >= self.len() {
            return;
        }
        self.focus = index;
        let key = self.provider.key(index);
        self.publish_id(key);
        let (top, height) = (self.offset_of_precise(index), self.height_of(index));
        if self.scroll.scroll_span_into_view(
            top,
            height,
            ScrollAlign::Nearest,
            ScrollBehavior::Instant,
            &NoSnap,
        ) {
            self.after_scroll();
        } else {
            self.retained.mark(Dirty::PAINT);
        }
    }

    fn activate(&mut self, index: usize) {
        if self.provider.is_disabled(index) {
            return;
        }
        self.selected = Some(index);
        self.retained.mark(Dirty::PAINT);
        if let Some(cb) = self.on_activate.clone() {
            cb(index);
        }
    }

    fn row_rect(&self, index: usize) -> LayoutRect {
        // Where the row is drawn, overscroll stretch included.
        // The distance to the view is taken in `f64`.
        let from_top = self.offset_of_precise(index) - self.scroll.visual_offset_precise().1;
        LayoutRect::new(
            self.bounds.x,
            self.bounds.y + from_top as f32,
            self.bounds.width,
            self.height_of(index),
        )
    }

    fn item_node(&self, index: usize) -> Option<AccessibleNode> {
        let key = self.provider.key(index);
        let id = self.virtual_ids.get(&key)?;
        let disabled = self.provider.is_disabled(index);
        let row = self.row_rect(index);
        let mut node = AccessibleNode::new(*id, self.item_role, row);
        let (above, below) = self.provider.finger_reach(index);
        if above > 0.0 || below > 0.0 {
            let height = row.height + above + below;
            let finger = LayoutRect::new(row.x, row.y - above, row.width, height);
            node = node.with_finger_area(row, finger);
        }
        Some(
            node.within(self.bounds)
                .with_label(self.provider.accessibility_summary(index))
                .with_position(index + 1, self.len())
                .with_selected(self.is_selected(index))
                .with_disabled(disabled)
                .with_focusable(!disabled)
                // A row of a list with `with_on_activate` takes the
                // activate action (assistive technology, the MCP); the list
                // receives it as `AccessibilityItem`.
                .with_activatable(
                    self.on_activate.is_some() && self.provider.is_activatable(index),
                ),
        )
    }

    fn handle_key(&mut self, key: KeyCode) -> EventResponse {
        let len = self.len();
        if len == 0 {
            return EventResponse::Ignored;
        }
        let provider = &self.provider;
        let disabled = |i: usize| provider.is_disabled(i);
        let page = (self.bounds.height / self.height_of(self.focus).max(1.0)).max(1.0) as isize;
        let target = match key {
            KeyCode::PageDown | KeyCode::PageUp => {
                let delta = if key == KeyCode::PageDown {
                    page
                } else {
                    -page
                };
                let goal = (self.focus as isize + delta).clamp(0, len as isize - 1) as usize;
                let roving = RovingFocus::vertical(len).with_index(goal);
                if disabled(goal) {
                    roving.step(delta.signum(), disabled)
                } else {
                    Some(goal)
                }
            }
            KeyCode::Enter | KeyCode::Space => {
                // A held Enter or Space activates once.
                use crate::widget_kit::expressive_support::{activation_code, ActivationKey};
                if activation_code(key.vk()) == ActivationKey::Press {
                    let focus = self.focus;
                    self.activate(focus);
                }
                return EventResponse::Consumed;
            }
            _ => RovingFocus::vertical(len)
                .with_index(self.focus)
                .handle_key(key, disabled),
        };
        match target {
            Some(index) => {
                self.focus_item(index);
                EventResponse::Consumed
            }
            None => EventResponse::Ignored,
        }
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

impl Widget for VirtualList {
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.content)
    }

    /// Like `retained_container!`, but an auto-hide scrollbar waiting for its
    /// timer must be visited when the timer wakes the host.
    fn tick_idle(&self) -> bool {
        !self.bar.waiting() && !self.corrections_pending && self.retained.idle(&self.content)
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.label = label;
        }
        let mut active = false;
        for child in &mut self.content {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        self.scroll.set_motion_scheme(self.scheme.get());
        let before = self.scroll.visual_offset();
        let snaps = item_snaps!(self);
        let moving = self.scroll.tick(dt, &snaps);
        if before != self.scroll.visual_offset() {
            self.after_scroll();
        }
        let reduced = self.scroll.reduced_motion();
        let opacity = self.bar.opacity();
        let bar = self.bar.tick(dt, &self.scrollbar, reduced);
        if opacity != self.bar.opacity() {
            self.retained.mark(Dirty::PAINT);
        }
        // Corrections left by the per-frame cap ask for a frame.
        let pending = std::mem::take(&mut self.corrections_pending);
        if pending {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        active || moving || bar || pending
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.scroll.set_reduced_motion(reduced);
        for child in &mut self.content {
            child.set_reduced_motion(reduced);
        }
    }

    fn set_wakeup_notifier(&mut self, wakeup: ScrollWake) {
        Bind::wake(self.changes.as_ref(), &wakeup);
        Bind::wake(self.label_bind.as_ref(), &wakeup);
        self.wake = Some(wakeup.clone());
        for child in &mut self.content {
            child.set_wakeup_notifier(wakeup.clone());
        }
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        if self.bar.is_dragging() {
            return Some(self.id);
        }
        self.content.iter().find_map(|c| c.active_capture_widget())
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.sync_provider_changes();
        self.theme_edges = ctx.scroll_edges;
        let mut style = self.style.clone();
        style.min_height = CssValue::Dp(0.0);
        // The rows the list mounts depend on its height, so its height
        // must not depend on them: they are out of its flow (the list is
        // their containing block), and what the list is as tall as on its
        // own is a spacer of every row's height, at most the window's. With
        // a height from its parent (a percentage that resolves, a stretch, a
        // size) nothing changes; with none (in a column that scrolls), the
        // list is a window tall and scrolls inside, and the layout converges
        // in one pass. Before, two such lists on a page grew pass after pass
        // and the frame was rejected.
        if style.position == LayoutPosition::Static {
            style.position = LayoutPosition::Relative;
        }
        // At most a window tall unless the app set a maximum: rows below the
        // window are never seen at once, and a list given no height would
        // otherwise also take a share of its column's free space.
        if style.max_height == CssValue::Auto {
            style.max_height = CssValue::Dp(ctx.viewport_height.max(1.0));
        }
        let own = self.total_height().min(ctx.viewport_height).max(0.0);
        let key = RetainedContainer::children_key(&self.content) ^ u64::from(own.to_bits());
        if self.retained.clean(&self.content) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let child = match self.content.first_mut() {
            Some(content) => content.laid_out(engine, ctx),
            None => engine.fallback_leaf_node(),
        };
        let spacer = engine
            .create_flex_node(&FlexDivStyle::col().with_height(CssValue::Dp(own)), ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let parent = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        // The content first: the geometry walk pairs node children with
        // widget children by index, and the spacer is no widget.
        let _ = engine.set_children(parent, &[child, spacer]);
        self.retained
            .record(engine, start, parent, ctx, &style, key)
    }

    /// The rows are laid out from the window's top, so they move by
    /// the window's distance to the view, taken in `f64` (small, and exact
    /// as an `f32`, however long the list).
    fn child_paint_offset(&self) -> (f32, f32) {
        let (x, y) = self.scroll.visual_offset_precise();
        (-x as f32, (self.window_origin() - y) as f32)
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }

    /// The rows are presentation: assistive technology sees the virtual nodes.
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        Vec::new()
    }

    fn visit_semantic_children<'a>(
        &'a self,
        _visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
    }

    fn is_focusable(&self) -> bool {
        self.focusable && !self.is_empty()
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        theme: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.scheme.set(theme.motion_scheme());
    }

    /// The list orders its focus ring and scrollbar above its rows.
    fn is_stacking_context(&self) -> bool {
        true
    }

    fn requires_ordered_paint(&self) -> bool {
        let mut ordered = self.edge_effect().is_some();
        self.visit_semantic_children(&mut |child| {
            ordered |= child.requires_ordered_paint();
            if ordered {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        });
        ordered
    }

    fn raised_materials(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::scene::PaintCommand>,
    ) {
        if let Some(edges) = self.edge_effect() {
            edges.paint(&self.scroll, rect, clip, theme, out);
        }
    }

    /// Focus ring and scrollbar cover the rows but stay in the base layer:
    /// a sibling painted later (a panel over the list) covers them.
    fn render_raised(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let clip = clip.intersect(rect);
        // Focus-visible.
        if self.focused
            && self.window.contains(&self.focus)
            && iron_engine_core::core::interaction::focus_visible()
        {
            let ring = self.row_rect(self.focus);
            out.push(crate::widget_kit::expressive_support::focus_ring_instance(
                ring,
                clip,
                md3_design::tokens::CornerRole::ExtraSmall,
                theme,
            ));
        }
        paint_scrollbars(
            &self.scroll,
            rect,
            clip,
            theme,
            &self.scrollbar,
            &self.bar,
            out,
        );
    }

    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                // A focus that comes from the keyboard (Tab, a
                // restore after a key) brings the focused row into view. A
                // press sends Focus before its PointerDown and hides the ring
                // (focus-visible off): scrolling back to the old row then made
                // the click that follows hit another row.
                if iron_engine_core::core::interaction::focus_visible() {
                    let focus = self.focus;
                    self.focus_item(focus);
                } else {
                    self.retained.mark(Dirty::PAINT);
                }
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            DomEventKind::KeyDown { key_code, .. } => match KeyCode::from_vk(key_code) {
                Some(key) => self.handle_key(key),
                None => EventResponse::Ignored,
            },
            DomEventKind::Click if self.bounds.contains_point(event.client_x, event.client_y) => {
                let index = self.index_at_screen_y(event.client_y);
                if index < self.len() && !self.provider.is_disabled(index) {
                    self.focus_item(index);
                    self.activate(index);
                    return EventResponse::Consumed;
                }
                EventResponse::Ignored
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let Some(key) = self.virtual_keys.get(&target).copied() else {
                    return EventResponse::Ignored;
                };
                let index = self
                    .window
                    .clone()
                    .chain(std::iter::once(self.focus))
                    .find(|i| self.provider.key(*i) == key);
                let Some(index) = index else {
                    return EventResponse::Ignored;
                };
                self.focus_item(index);
                if activate {
                    self.activate(index);
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        self.scroll.set_motion_scheme(self.scheme.get());
        if let DomEventKind::Wheel { .. } = event.kind {
            // Nested chaining (inner first, then outer, then stretch).
            return chain_wheel(|| {
                let content = &mut self.content;
                let child = WheelClaim::offer_children(self.id, target, || {
                    content
                        .first_mut()
                        .map_or(EventResponse::Ignored, |content| {
                            content.dispatch_event_to_target(target, event, rect)
                        })
                });
                if child != EventResponse::Ignored {
                    return child;
                }
                // Only when the hit-test target is this list or inside it.
                if WheelClaim::new(self.id, &self.content, target, self.bounds, event)
                    .is_some_and(|claim| self.scroll.take_wheel(claim))
                {
                    self.after_scroll();
                    return EventResponse::Consumed;
                }
                EventResponse::Ignored
            });
        }
        if let DomEventKind::ScrollEnd {
            velocity_x,
            velocity_y,
        } = event.kind
        {
            let content = &mut self.content;
            let child = WheelClaim::offer_children(self.id, target, || {
                content
                    .first_mut()
                    .map_or(EventResponse::Ignored, |content| {
                        content.dispatch_event_to_target(target, event, rect)
                    })
            });
            let (vx, vy) =
                WheelClaim::end_velocity(self.id, &self.content, target, (velocity_x, velocity_y));
            let snaps = item_snaps!(self);
            if self.scroll.end_gesture(vx, vy, &snaps) {
                self.after_scroll();
            }
            // A broadcast: the end must reach every scroll view.
            return child;
        }
        if let Some(response) = self.scrollbar_pointer(target, event) {
            return response;
        }
        if target == self.id {
            return self.handle_event(event, rect);
        }
        self.content
            .first_mut()
            .map_or(EventResponse::Ignored, |content| {
                content.dispatch_event_to_target(target, event, rect)
            })
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let bounds = boxes.get(&self.id).copied().unwrap_or_default();
        let mut again = false;
        if bounds.width != self.bounds.width || bounds.height != self.bounds.height {
            self.bounds = bounds;
            self.remeasure();
            again |= self.remount();
        }
        self.bounds = bounds;
        // Variable heights: correct estimates from measured rows (bounded).
        if let ItemExtent::Variable = self.extent {
            if self.corrections < MAX_HEIGHT_CORRECTIONS_PER_FRAME && !again {
                let mut first_changed = None;
                // Anchor = first visible item + offset in it.
                let top = self.scroll_offset();
                let anchor = self.index_at_precise(top);
                let within = top - self.offset_of_precise(anchor);
                // A list scrolled to its end stays at its end when the
                // measured rows change the total (the estimates were short).
                let view = f64::from(self.bounds.height);
                let end_before = (self.total_height_precise() - view).max(0.0);
                let at_end = end_before > 0.0 && top >= end_before - 0.5;
                if let Some(content) = self
                    .content
                    .first()
                    .and_then(|child| child.as_any().downcast_ref::<FlexContainer>())
                {
                    for (offset, row) in content.children.iter().enumerate() {
                        let index = self.window.start + offset;
                        let Some(measured) = boxes.get(&row.id()).map(|r| r.height) else {
                            continue;
                        };
                        let known = self.heights.height(index);
                        if index < self.heights.len() && (measured - known).abs() > 0.5 {
                            self.heights.set(index, measured);
                            first_changed.get_or_insert(index);
                        }
                    }
                }
                if let Some(start) = first_changed {
                    self.corrections += 1;
                    self.remeasure();
                    if at_end {
                        let target = (self.total_height_precise() - view).max(0.0);
                        let now = self.scroll_offset();
                        self.scroll.shift_by(0.0, (target - now) as f32);
                    } else if start < anchor || (start == anchor && within > 0.0) {
                        let target = (self.offset_of_precise(anchor) + within).max(0.0);
                        // An anchor correction: a fling or smooth scroll keeps going.
                        let now = self.scroll_offset();
                        self.scroll.shift_by(0.0, (target - now) as f32);
                    }
                    // The window's top moved (`window_origin`): lay it out again.
                    if let Some(content) = self.content_mut() {
                        content.mark_dirty(Dirty::LAYOUT);
                    }
                    self.retained.mark(Dirty::LAYOUT);
                    self.remount();
                    again = true;
                    if self.corrections >= MAX_HEIGHT_CORRECTIONS_PER_FRAME {
                        // The cap stops this frame; the rows just
                        // mounted are measured on the next one.
                        self.corrections_pending = true;
                        if let Some(wake) = &self.wake {
                            wake();
                        }
                    }
                }
            }
        }
        again
            | self
                .content
                .first_mut()
                .is_some_and(|content| content.prepare_layout(boxes))
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.bounds = boxes.get(&self.id).copied().unwrap_or_default();
        self.last_corrections = std::mem::take(&mut self.corrections);
        if let Some(content) = self.content.first_mut() {
            content.update_layout_boxes(boxes);
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, self.role, rect)
            .with_label(&self.label)
            .with_focusable(self.is_focusable())
            .with_focused(self.focused)
            .with_multiselectable(self.multiselectable);
        if self.focused && self.focus < self.len() {
            node.active_descendant = self.virtual_id(self.provider.key(self.focus));
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, _: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes: Vec<AccessibleNode> = self
            .window
            .clone()
            .filter_map(|i| self.item_node(i))
            .collect();
        if self.focus < self.len() && !self.window.contains(&self.focus) {
            if let Some(node) = self.item_node(self.focus) {
                nodes.push(node);
            }
        }
        nodes
    }
}

type SnapshotBuild<T> = Box<dyn FnMut(&T) -> Box<dyn Widget>>;
type ReactiveBuild<T> =
    Box<dyn FnMut(&iron_engine_core::core::graph::ListSignal<T>, u64) -> Box<dyn Widget>>;

/// How a [`ListItemProvider`] builds the widget of an item.
enum ListBuild<T: 'static> {
    /// From a snapshot of the item: rebuilt when the item changes.
    Snapshot(SnapshotBuild<T>),
    /// From the key: the row reads the item through the list (by key) and
    /// updates itself, so a change of the item rebuilds nothing.
    Reactive(ReactiveBuild<T>),
}

/// [`VirtualItemProvider`] over a [`ListSignal`](iron_engine_core::core::graph::ListSignal).
/// The list view wakes when the collection changes and applies only what
/// changed: one updated item of 10 000 rebuilds one row at most (none with
/// [`reactive`](Self::reactive) rows), an insertion builds only the new row.
pub struct ListItemProvider<T: 'static> {
    list: iron_engine_core::core::graph::ListSignal<T>,
    build: ListBuild<T>,
    summary: Box<dyn Fn(&T) -> String>,
    revision: u64,
}

impl<T: 'static> std::fmt::Debug for ListItemProvider<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListItemProvider")
            .field("list", &self.list)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl<T: 'static> ListItemProvider<T> {
    /// Rows built from a snapshot of each item by `build`; `summary` is the
    /// item's accessible text.
    pub fn new(
        list: iron_engine_core::core::graph::ListSignal<T>,
        build: impl FnMut(&T) -> Box<dyn Widget> + 'static,
        summary: impl Fn(&T) -> String + 'static,
    ) -> Self {
        let revision = list.revision();
        Self {
            list,
            build: ListBuild::Snapshot(Box::new(build)),
            summary: Box::new(summary),
            revision,
        }
    }
    /// Rows that read their item through the list by key (with
    /// `list.with_key(key, ..)` inside a derived prop) and update
    /// themselves: changes of an item rebuild no row.
    pub fn reactive(
        list: iron_engine_core::core::graph::ListSignal<T>,
        build: impl FnMut(&iron_engine_core::core::graph::ListSignal<T>, u64) -> Box<dyn Widget>
            + 'static,
        summary: impl Fn(&T) -> String + 'static,
    ) -> Self {
        let revision = list.revision();
        Self {
            list,
            build: ListBuild::Reactive(Box::new(build)),
            summary: Box::new(summary),
            revision,
        }
    }
}

impl<T: 'static> VirtualItemProvider for ListItemProvider<T> {
    fn len(&self) -> usize {
        iron_engine_core::core::graph::untrack(|| self.list.len())
    }
    fn key(&self, index: usize) -> u64 {
        iron_engine_core::core::graph::untrack(|| self.list.key_at(index)).unwrap_or(index as u64)
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let list = self.list.clone();
        match &mut self.build {
            ListBuild::Snapshot(build) => iron_engine_core::core::graph::untrack(|| {
                list.with_index(index, |item| build(item))
            })
            .unwrap_or_else(|| Box::new(FlexContainer::col())),
            ListBuild::Reactive(build) => {
                let key = iron_engine_core::core::graph::untrack(|| list.key_at(index));
                match key {
                    Some(key) => build(&list, key),
                    None => Box::new(FlexContainer::col()),
                }
            }
        }
    }
    fn accessibility_summary(&self, index: usize) -> String {
        iron_engine_core::core::graph::untrack(|| {
            self.list.with_index(index, |item| (self.summary)(item))
        })
        .unwrap_or_default()
    }
    fn change_signal(&self) -> Option<Signal<u64>> {
        Some(self.list.revision_signal())
    }
    fn take_changes(&mut self) -> Option<Changes<ListPatch>> {
        let (now, changes) = self.list.changes_since(self.revision);
        self.revision = now;
        let changes = match (changes, &self.build) {
            // Reactive rows follow their item: only structure matters.
            (Changes::Patches(patches), ListBuild::Reactive(_)) => Changes::Patches(
                patches
                    .into_iter()
                    .filter(|p| !matches!(p, ListPatch::Update { .. }))
                    .collect(),
            ),
            (changes, _) => changes,
        };
        match &changes {
            Changes::Patches(p) if p.is_empty() => None,
            _ => Some(changes),
        }
    }
}
