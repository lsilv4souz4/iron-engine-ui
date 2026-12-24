//! # Virtual list and grid
//!
//! Public consumers of the [`VirtualList`]:
//!
//! - [`Md3VirtualList`]: the same look and keyboard as `Md3List` (active
//!   descendant, Home/End, PageUp/PageDown, type-ahead search, none,
//!   single or multiple selection with Shift+arrows and Ctrl+A) over an item provider,
//!   with fixed or estimated row height ([`ItemHeight`]).
//! - [`Md3VirtualGrid`]: items in columns (catalogs), responsive number of columns
//!   from the minimum item width, 2D keyboard (arrows, Home/End on the
//!   row, Ctrl+Home/Ctrl+End, PageUp/PageDown) and `Grid`/`GridCell` roles.
//!
//! Both mount only the visible window of the `VirtualList` (plus the overscan); the
//! screen reader sees virtual nodes with set position.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained, RetainedContainer};
use iron_engine_core::core::keyboard::{KeyCode, TypeAhead};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use iron_controls::list::ListSelection;
use iron_controls::virtual_list::{ItemExtent, VirtualItemProvider, VirtualList};
use iron_controls::widget_kit::expressive_support::{
    state_layer, styled_label_command, styled_text_width,
};
use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, StyleOverride, VariantMode};
use md3_design::app_style::{InteractionState, StyleSlot};
use md3_design::color::Argb;

/// What one item of a composite (a row, a cell, a page button) paints by
/// itself, with no item style.
pub(crate) struct ItemRest {
    /// Corner radii in dp.
    pub(crate) radii: [f32; 4],
    /// Fill color (zero alpha when the item paints none).
    pub(crate) fill: Argb,
    /// State-layer color and opacity.
    pub(crate) layer: (Argb, f32),
    /// The fill carries the selection: a resting fill of the instance style
    /// does not replace it.
    pub(crate) selected: bool,
}

/// Whether an item has anything to take from its item style: a state style
/// (`mix`) or a resting field of the instance style (`local`). When `false`
/// the item paints what it paints by itself.
#[inline]
pub(crate) fn item_is_styled(mix: &StateMix, local: &StyleOverride) -> bool {
    !mix.is_empty() || !local.rest_is_empty()
}

/// The look of one item `height` dp tall: `rest` with the resting fields of
/// the instance style `local` and the state style `mix` on top. `content`
/// is the color of the text the item paints.
pub(crate) fn item_look(
    theme: &ThemeManager,
    slot: StyleSlot,
    local: &StyleOverride,
    mix: &StateMix,
    height: f32,
    rest: &ItemRest,
    content: Argb,
) -> OwnLook {
    OwnLook {
        fill: rest.fill,
        border: None,
        elevation: md3_design::tokens::Elevation::Level0,
        radii: rest.radii,
        content,
    }
    .styled(
        theme,
        slot,
        local,
        VariantMode::of(false, rest.selected),
        height,
        mix,
    )
}

/// The background of one item of a composite under its item style: see
/// [`item_look`]. Call it when [`item_is_styled`].
pub(crate) fn styled_item(
    theme: &ThemeManager,
    slot: StyleSlot,
    local: &StyleOverride,
    mix: &StateMix,
    bounds: LayoutRect,
    clip: LayoutRect,
    rest: ItemRest,
) -> GpuPrimitiveInstance {
    let own = item_look(theme, slot, local, mix, bounds.height, &rest, rest.layer.0);
    let mut look = theme.slot(slot, bounds.height);
    look.fill = own.fill;
    look.border = own.border;
    look.elevation = own.elevation;
    let [top_left, top_right, bottom_right, bottom_left] = own.radii;
    look.radii = md3_design::tokens::CornerRadius4 {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    };
    look.radii_pressed = None;
    let mut item = iron_controls::widget_kit::style::paint_surface(theme, &look, bounds, clip, 1.0);
    item.state_color = state_layer(
        mix.layer_color(rest.layer.0),
        mix.layer_opacity(rest.layer.1),
    );
    item
}

/// The interaction state of one item over `base` (selected and the like):
/// a disabled item is only disabled; hover and focus do not reach it.
pub(crate) fn item_state(
    base: InteractionState,
    disabled: bool,
    hovered: bool,
    focused: bool,
) -> InteractionState {
    if disabled {
        return base.disabled(true);
    }
    base.hovered(hovered).focused(focused)
}

/// Declares, inside an `impl`, the per-instance style of the items of a
/// composite kept in `$field` (getter `$field`, builder `$with`, setter
/// `$set`). The component keeps a `retained` field.
macro_rules! item_style_builders {
    ($field:ident, $with:ident, $set:ident, $items:literal) => {
        #[doc = concat!("Per-instance style of ", $items, ".")]
        pub fn $field(&self) -> &iron_controls::widget_kit::style::StyleOverride {
            &self.$field
        }
        #[doc = concat!(
                    "Per-instance style of ", $items, ": what `style` sets at rest (fill, ",
                    "border, corners, elevation) replaces what each one paints by itself, and ",
                    "its state patches (hovered, focused, selected, ...) go over the theme's, ",
                    "for this component only."
                )]
        #[must_use]
        pub fn $with(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
            self.$field = style;
            self
        }
        #[doc = concat!(
                    "Changes the per-instance style of ", $items,
                    " and repaints, only if it changed."
                )]
        pub fn $set(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
            if self.$field != style {
                self.$field = style;
                self.retained.mark(
                    iron_engine_core::core::dirty::Dirty::LAYOUT
                        | iron_engine_core::core::dirty::Dirty::PAINT,
                );
            }
        }
    };
}
pub(crate) use item_style_builders;

/// Row height of a virtual list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ItemHeight {
    /// Every row has this height (dp); the window comes from a division.
    Fixed(f32),
    /// Estimate (dp) corrected by the measurement of the mounted items.
    Estimated(f32),
}

impl Default for ItemHeight {
    fn default() -> Self {
        Self::Fixed(md3_design::ComponentMetrics::MATERIAL3.virtual_list_row)
    }
}

/// Selection shared between the wrapper and the inner list.
#[derive(Debug, Default)]
struct Selection {
    mode: ListSelection,
    /// Selected indices, or (when `all` is set) the indices excluded from
    /// "everything".
    set: BTreeSet<usize>,
    /// Ctrl+A stores `Some(len)` (O(1)) instead of
    /// materializing `0..len`.
    all: Option<usize>,
    anchor: Option<usize>,
}

impl Selection {
    fn contains(&self, index: usize) -> bool {
        match self.all {
            Some(len) => index < len && !self.set.contains(&index),
            None => self.set.contains(&index),
        }
    }

    fn indices(&self) -> Vec<usize> {
        match self.all {
            Some(len) => (0..len).filter(|i| !self.set.contains(i)).collect(),
            None => self.set.iter().copied().collect(),
        }
    }

    /// Replaces the selection with an explicit set.
    fn replace(&mut self, set: BTreeSet<usize>) {
        self.all = None;
        self.set = set;
    }

    /// Drops what is no longer in a list of `len` items, so a
    /// removed item does not come back selected when the list grows again.
    /// Returns whether the selected items changed.
    fn prune(&mut self, len: usize) -> bool {
        let before = (self.set.len(), self.all);
        if self.set.last().is_some_and(|&last| last >= len) {
            // Keeps the indices below `len`; the upper part is dropped.
            let _ = self.set.split_off(&len);
        }
        if let Some(all) = self.all {
            self.all = Some(all.min(len));
        }
        if self.anchor.is_some_and(|a| a >= len) {
            self.anchor = None;
        }
        (self.set.len(), self.all) != before
    }

    /// Activation of an item: replaces (single) or toggles (multiple).
    fn activate(&mut self, index: usize) -> bool {
        match self.mode {
            ListSelection::None => return false,
            ListSelection::Single => {
                if self.all.is_none() && self.set.len() == 1 && self.set.contains(&index) {
                    return false;
                }
                self.replace(std::iter::once(index).collect());
            }
            ListSelection::Multi => {
                // Toggling is the same operation on the selected set and on
                // the exclusion set of "everything".
                if !self.set.remove(&index) {
                    self.set.insert(index);
                }
            }
        }
        self.anchor = Some(index);
        true
    }
}

type SharedSelection = Rc<RefCell<Selection>>;
type OnChange = Rc<RefCell<Option<Rc<dyn Fn(&SelectedItems)>>>>;

/// The selection handed to `with_on_change`. "Select all" is
/// one number, so a change of 10 million items is delivered without building
/// the list of indices; [`SelectedItems::indices`] builds it only when asked.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SelectedItems {
    all: Option<usize>,
    set: BTreeSet<usize>,
}

impl SelectedItems {
    /// Number of selected items.
    pub fn len(&self) -> usize {
        match self.all {
            Some(total) => {
                let excluded = self.set.iter().filter(|&&i| i < total).count();
                total.saturating_sub(excluded)
            }
            None => self.set.len(),
        }
    }

    /// Whether nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether every item of the list is selected (select all, no exclusions).
    pub fn is_all(&self) -> bool {
        self.all.is_some() && self.set.is_empty()
    }

    /// Whether the item at `index` is selected.
    pub fn contains(&self, index: usize) -> bool {
        match self.all {
            Some(total) => index < total && !self.set.contains(&index),
            None => self.set.contains(&index),
        }
    }

    /// The selected indices in ascending order. Builds the list: O(selected).
    pub fn indices(&self) -> Vec<usize> {
        match self.all {
            Some(total) => (0..total).filter(|i| !self.set.contains(i)).collect(),
            None => self.set.iter().copied().collect(),
        }
    }
}

fn notify(selection: &SharedSelection, on_change: &OnChange) {
    let callback = on_change.borrow().clone();
    if let Some(cb) = callback {
        let snapshot = {
            let sel = selection.borrow();
            SelectedItems {
                all: sel.all,
                set: sel.set.clone(),
            }
        };
        cb(&snapshot);
    }
}

/// Provider that only swaps the height estimate (`ItemHeight::Estimated`).
struct Estimated {
    inner: Box<dyn VirtualItemProvider>,
    height: f32,
}

impl VirtualItemProvider for Estimated {
    fn len(&self) -> usize {
        self.inner.len()
    }
    fn key(&self, index: usize) -> u64 {
        self.inner.key(index)
    }
    fn estimate_height(&self, _: usize) -> f32 {
        self.height
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        self.inner.build(index)
    }
    fn release(&mut self, key: u64, widget: Box<dyn Widget>) {
        self.inner.release(key, widget);
    }
    fn accessibility_summary(&self, index: usize) -> String {
        self.inner.accessibility_summary(index)
    }
    fn is_disabled(&self, index: usize) -> bool {
        self.inner.is_disabled(index)
    }
    fn is_activatable(&self, index: usize) -> bool {
        self.inner.is_activatable(index)
    }
    fn change_signal(&self) -> Option<iron_engine_core::core::graph::Signal<u64>> {
        self.inner.change_signal()
    }
    fn take_changes(
        &mut self,
    ) -> Option<iron_engine_core::core::graph::Changes<iron_engine_core::core::graph::ListPatch>>
    {
        self.inner.take_changes()
    }
}

/// Text label provider (`from_labels`): each item is a Material list
/// row (`BodyLarge` text, 16 dp margin).
struct Labels {
    len: usize,
    label: Rc<dyn Fn(usize) -> String>,
    tile: bool,
}

impl VirtualItemProvider for Labels {
    fn len(&self) -> usize {
        self.len
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        Box::new(ItemLabel::new((self.label)(index), self.tile))
    }
    fn accessibility_summary(&self, index: usize) -> String {
        (self.label)(index)
    }
}

/// Label of a virtual item: list row or catalog tile. It is not a
/// click target (the container decides the item by position).
#[derive(Debug)]
pub struct ItemLabel {
    id: WidgetId,
    text: String,
    tile: bool,
    metrics: UiMetrics,
    retained: Retained,
}

impl ItemLabel {
    /// Creates a display text; `tile` indicates whether it is rendered as a block.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(text: impl Into<String>, tile: bool) -> Self {
        Self {
            id: WidgetId::next(),
            text: text.into(),
            tile,
            metrics: UiMetrics::default(),
            retained: Retained::new(),
        }
    }
    /// Text of the item.
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl Widget for ItemLabel {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0));
        // `recall` compares `ctx`, so the metrics kept below are current.
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        self.metrics = ctx.ui_metrics;
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if self.tile {
            let tile = LayoutRect::new(
                rect.x + 4.0,
                rect.y + 4.0,
                (rect.width - 8.0).max(0.0),
                (rect.height - 8.0).max(0.0),
            );
            out.push(GpuPrimitiveInstance {
                bounds: tile.to_array(),
                clip_bounds: clip.intersect(tile).to_array(),
                corner_radii: iron_controls::widget_kit::style::corners(
                    theme,
                    md3_design::tokens::CornerRole::Medium,
                    0.0,
                ),
                bg_color: theme.scheme().surface_container_high.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let style = self.metrics.type_style(if self.tile {
            TypeRole::LabelLarge
        } else {
            TypeRole::BodyLarge
        });
        let x = if self.tile {
            rect.x + ((rect.width - styled_text_width(&self.text, &style)) * 0.5).max(8.0)
        } else {
            rect.x + 16.0
        };
        out.push(styled_label_command(
            &self.text,
            x,
            rect,
            &style,
            s.on_surface,
            clip,
        ));
    }
}

/// Empty provider (only to swap the inner list during construction).
struct NoItems;

impl VirtualItemProvider for NoItems {
    fn len(&self) -> usize {
        0
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn build(&mut self, _: usize) -> Box<dyn Widget> {
        Box::new(FlexContainer::col())
    }
    fn accessibility_summary(&self, _: usize) -> String {
        String::new()
    }
}

fn list_of(content: &[Box<dyn Widget>]) -> Option<&VirtualList> {
    content.first()?.as_any().downcast_ref::<VirtualList>()
}

fn list_of_mut(content: &mut [Box<dyn Widget>]) -> Option<&mut VirtualList> {
    content
        .first_mut()?
        .as_any_mut()
        .downcast_mut::<VirtualList>()
}

fn wrapper_layout(
    retained: &mut RetainedContainer,
    content: &mut [Box<dyn Widget>],
    style: &FlexDivStyle,
    engine: &mut LayoutEngine,
    ctx: &CssContext,
) -> iron_engine_core::layout::NodeId {
    let mut style = style.clone();
    style.min_height = CssValue::Dp(0.0);
    let key = RetainedContainer::children_key(content);
    if retained.clean(content) {
        if let Some(node) = retained.recall(engine, ctx, &style, key) {
            return node;
        }
    }
    let start = engine.slot_cursor();
    let children: Vec<iron_engine_core::layout::NodeId> = content
        .iter_mut()
        .map(|c| c.laid_out(engine, ctx))
        .collect();
    let parent = engine
        .create_flex_node(&style, ctx)
        .unwrap_or_else(|_| engine.fallback_leaf_node());
    let _ = engine.set_children(parent, &children);
    retained.record(engine, start, parent, ctx, &style, key)
}

// ---------------------------------------------------------------- Md3VirtualList

/// Material 3 virtual list (see the module).
pub struct Md3VirtualList {
    id: WidgetId,
    content: Vec<Box<dyn Widget>>,
    /// Layout style of the list container.
    pub style: FlexDivStyle,
    selection: SharedSelection,
    on_change: OnChange,
    type_ahead: TypeAhead,
    hovered: Option<usize>,
    /// The inner list has the focus (read by the style of the focused row).
    list_focused: bool,
    /// Style of the rows set on this list.
    item_style: StyleOverride,
    /// Style change of the hovered row.
    rows_fade: ItemFade<usize>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3VirtualList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3VirtualList")
            .field("id", &self.id)
            .field("list", &list_of(&self.content))
            .finish_non_exhaustive()
    }
}

impl Md3VirtualList {
    /// List over `provider`, with `ListBox`/`ListBoxOption` roles.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(provider: impl VirtualItemProvider + 'static, height: ItemHeight) -> Self {
        Self::from_box(Box::new(provider), height)
    }

    with_id_builder!();

    /// Creates the list from a boxed provider and the item height.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_box(provider: Box<dyn VirtualItemProvider>, height: ItemHeight) -> Self {
        let selection: SharedSelection = Rc::new(RefCell::new(Selection::default()));
        let on_change: OnChange = Rc::new(RefCell::new(None));
        let (provider, extent): (Box<dyn VirtualItemProvider>, _) = match height {
            ItemHeight::Fixed(h) => (provider, ItemExtent::Fixed(h)),
            ItemHeight::Estimated(h) => (
                Box::new(Estimated {
                    inner: provider,
                    height: h,
                }),
                ItemExtent::Variable,
            ),
        };
        let sel = selection.clone();
        let sel_activate = selection.clone();
        let change = on_change.clone();
        let list = VirtualList::from_box(provider, extent)
            .with_roles(AccessibilityRole::ListBox, AccessibilityRole::ListBoxOption)
            .with_selection_source(move |i| sel.borrow().contains(i))
            .with_on_activate(move |i| {
                let changed = iron_engine_core::core::reentrancy::with_mut(
                    &sel_activate,
                    "virtual_widgets.activate",
                    |s| s.activate(i),
                )
                .unwrap_or(false);
                if changed {
                    notify(&sel_activate, &change);
                }
            });
        Self {
            id: WidgetId::next(),
            content: vec![Box::new(list)],
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            selection,
            on_change,
            type_ahead: TypeAhead::default(),
            hovered: None,
            list_focused: false,
            item_style: StyleOverride::NONE,
            rows_fade: ItemFade::default(),
            retained: RetainedContainer::new(),
        }
    }

    item_style_builders!(item_style, with_item_style, set_item_style, "the rows");

    /// The interaction state the style of row `i` follows.
    fn row_state(&self, i: usize) -> InteractionState {
        item_state(
            InteractionState::REST.selected(self.selection.borrow().contains(i)),
            self.list().is_some_and(|list| list.item_disabled(i)),
            self.hovered == Some(i),
            self.current_row() == Some(i),
        )
    }

    /// The row the keyboard is on while the focus shows.
    fn current_row(&self) -> Option<usize> {
        if !self.list_focused || !iron_engine_core::core::interaction::focus_visible() {
            return None;
        }
        self.list().map(VirtualList::focus_index)
    }

    /// Schedules a tick when the rows have state patches, so the style
    /// follows a change of hover or selection.
    fn note_state_change(&mut self) {
        if self.rows_fade.is_styled() {
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// List of `len` text labels (`label(i)`), 56 dp rows.
    pub fn from_labels(len: usize, label: impl Fn(usize) -> String + 'static) -> Self {
        Self::new(
            Labels {
                len,
                label: Rc::new(label),
                tile: false,
            },
            ItemHeight::default(),
        )
    }

    fn map_list(mut self, f: impl FnOnce(VirtualList) -> VirtualList) -> Self {
        if let Some(slot) = list_of_mut(&mut self.content) {
            let list = std::mem::replace(slot, VirtualList::new(NoItems, ItemExtent::Fixed(0.0)));
            *slot = f(list);
        }
        self
    }

    /// Sets the accessible label of the list (builder): a fixed text or a
    /// signal the list follows.
    pub fn with_label(self, label: impl Into<Prop<String>>) -> Self {
        let label = label.into();
        self.map_list(|l| l.with_label(label))
    }

    /// Fixed viewport height (default: 100% of the parent).
    pub fn with_height(mut self, height: f32) -> Self {
        self.style.height = CssValue::Dp(height);
        self
    }

    /// Sets the selection mode (builder).
    pub fn with_selection(self, mode: ListSelection) -> Self {
        self.selection.borrow_mut().mode = mode;
        self.map_list(|l| l.with_multiselectable(mode == ListSelection::Multi))
    }

    /// Called with the selected indices whenever the selection changes.
    pub fn with_on_change(self, callback: impl Fn(&SelectedItems) + 'static) -> Self {
        *self.on_change.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Sets how many extra items are mounted beyond the visible area (builder).
    pub fn with_overscan(self, overscan: usize) -> Self {
        self.map_list(|l| l.with_overscan(overscan))
    }

    /// The inner list (mounted window, focus, scroll).
    pub fn list(&self) -> Option<&VirtualList> {
        list_of(&self.content)
    }

    /// Mutable access to the inner virtual list, if any.
    pub fn list_mut(&mut self) -> Option<&mut VirtualList> {
        list_of_mut(&mut self.content)
    }

    /// Id of the widget that receives focus (the inner list).
    pub fn list_id(&self) -> WidgetId {
        self.content.first().map_or(self.id, |c| c.id())
    }

    /// Indices of the selected items (only those that are still in the list).
    pub fn selected_indices(&self) -> Vec<usize> {
        let len = self.list().map_or(0, VirtualList::len);
        self.selection
            .borrow()
            .indices()
            .into_iter()
            .filter(|&i| i < len)
            .collect()
    }

    /// Sets the selection from the given indices.
    pub fn set_selected(&mut self, indices: &[usize]) {
        {
            let mut sel = self.selection.borrow_mut();
            sel.replace(indices.iter().copied().collect());
            if sel.mode == ListSelection::Single {
                let last = sel.set.iter().next_back().copied();
                sel.replace(last.into_iter().collect());
            }
        }
        if let Some(list) = self.list_mut() {
            list.mark_paint();
        }
    }

    fn select_range(&mut self, to: usize) {
        let changed = {
            let mut sel = self.selection.borrow_mut();
            if sel.mode != ListSelection::Multi {
                return;
            }
            let anchor = *sel.anchor.get_or_insert(to);
            let (a, b) = (anchor.min(to), anchor.max(to));
            let range: BTreeSet<usize> = (a..=b).collect();
            let changed = sel.all.is_some() || range != sel.set;
            sel.replace(range);
            changed
        };
        if changed {
            notify(&self.selection, &self.on_change);
        }
    }

    fn select_all(&mut self) {
        let len = self.list().map_or(0, VirtualList::len);
        {
            let mut sel = self.selection.borrow_mut();
            if sel.mode != ListSelection::Multi {
                return;
            }
            sel.set.clear();
            sel.all = Some(len);
        }
        notify(&self.selection, &self.on_change);
    }

    fn handle_list_event(&mut self, event: &DomEvent, rect: LayoutRect) -> Option<EventResponse> {
        match event.kind {
            DomEventKind::Focus => self.list_focused = true,
            DomEventKind::Blur => self.list_focused = false,
            _ => {}
        }
        match &event.kind {
            DomEventKind::TextInput(text) => {
                let mut chars = text.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    return None;
                };
                if c.is_whitespace() || c.is_control() {
                    return None;
                }
                self.type_ahead
                    .push(c, iron_engine_core::time::Instant::now());
                let list = self.list()?;
                let found = self
                    .type_ahead
                    .find_map(list.len(), list.focus_index(), |i| {
                        (!list.item_disabled(i)).then(|| list.item_summary(i))
                    });
                if let (Some(index), Some(list)) = (found, self.list_mut()) {
                    list.focus_item(index);
                }
                Some(EventResponse::Consumed)
            }
            DomEventKind::KeyDown {
                key_code,
                shift,
                ctrl,
                ..
            } => {
                let key = KeyCode::from_vk(*key_code)?;
                let multi = self.selection.borrow().mode == ListSelection::Multi;
                if multi && *ctrl && key == KeyCode::A {
                    self.select_all();
                    if let Some(list) = self.list_mut() {
                        list.mark_paint();
                    }
                    return Some(EventResponse::Consumed);
                }
                let moves = matches!(
                    key,
                    KeyCode::ArrowUp
                        | KeyCode::ArrowDown
                        | KeyCode::Home
                        | KeyCode::End
                        | KeyCode::PageUp
                        | KeyCode::PageDown
                );
                if multi && *shift && moves {
                    let from = self.list()?.focus_index();
                    {
                        let mut sel = self.selection.borrow_mut();
                        sel.anchor.get_or_insert(from);
                    }
                    let response = self.content.first_mut()?.handle_event(event, rect);
                    let to = self.list()?.focus_index();
                    self.select_range(to);
                    if let Some(list) = self.list_mut() {
                        list.mark_paint();
                    }
                    return Some(response);
                }
                None
            }
            DomEventKind::PointerMove { .. } => {
                let list = self.list()?;
                let vp = list.viewport();
                let hovered = vp
                    .contains_point(event.client_x, event.client_y)
                    .then(|| list.index_at_screen_y(event.client_y));
                if hovered != self.hovered {
                    self.hovered = hovered;
                    self.note_state_change();
                    if let Some(list) = self.list_mut() {
                        list.mark_paint();
                    }
                    return Some(EventResponse::Handled);
                }
                None
            }
            DomEventKind::PointerLeave if self.hovered.is_some() => {
                self.hovered = None;
                self.note_state_change();
                Some(EventResponse::Handled)
            }
            _ => None,
        }
    }
}

impl Widget for Md3VirtualList {
    iron_engine_core::retained_container!(retained, content);

    /// Selection and hover highlights follow the inner list's scroll, which
    /// does not mark this wrapper: paint it every frame (a few rectangles).
    fn retains_paint(&self) -> bool {
        false
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // The list may have shrunk since the last layout; the
        // selected items that left it leave the selection, and the app hears it.
        let len = self.list().map_or(0, VirtualList::len);
        let pruned = self.selection.borrow_mut().prune(len);
        if pruned {
            notify(&self.selection, &self.on_change);
        }
        if self
            .rows_fade
            .sync(StyleSlot::DataRow, &self.item_style, ctx)
        {
            self.retained.mark(Dirty::PAINT);
        }
        wrapper_layout(
            &mut self.retained,
            &mut self.content,
            &self.style,
            engine,
            ctx,
        )
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.rows_fade.set_reduced_motion(reduced);
        for child in self.children_mut() {
            child.set_reduced_motion(reduced);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in self.children_mut() {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        let hot = if self.rows_fade.is_styled() {
            self.hovered
                .or_else(|| self.current_row())
                .map(|i| (i, self.row_state(i)))
        } else {
            None
        };
        let fading = self.rows_fade.tick(|| hot, dt);
        if fading {
            self.retained.mark(Dirty::PAINT);
        }
        active || fading
    }
    fn render(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let Some(list) = self.list() else {
            return;
        };
        let s = theme.scheme();
        let item_hover = theme.state_layers().hover;
        let view = list.viewport().intersect(clip);
        let sel = self.selection.borrow();
        for i in list.mounted_range() {
            let selected = sel.contains(i);
            let hovered = self.hovered == Some(i);
            let row = list.item_rect(i);
            let mix = self.rows_fade.mix(
                theme,
                StyleSlot::DataRow,
                &self.item_style,
                row.height,
                i,
                || self.row_state(i),
            );
            if crate::virtual_widgets::item_is_styled(&mix, &self.item_style) {
                out.push(styled_item(
                    theme,
                    StyleSlot::DataRow,
                    &self.item_style,
                    &mix,
                    row,
                    view.intersect(row),
                    ItemRest {
                        selected,
                        radii: [0.0; 4],
                        fill: if selected {
                            s.secondary_container
                        } else {
                            s.secondary_container.with_alpha(0)
                        },
                        layer: (s.on_surface, if hovered { item_hover } else { 0.0 }),
                    },
                ));
                continue;
            }
            if !selected && !hovered {
                continue;
            }
            out.push(GpuPrimitiveInstance {
                bounds: row.to_array(),
                clip_bounds: view.intersect(row).to_array(),
                bg_color: if selected {
                    s.secondary_container.to_linear_f32_rgba()
                } else {
                    [0.0; 4]
                },
                state_color: if hovered {
                    state_layer(s.on_surface, item_hover)
                } else {
                    [0.0; 4]
                },
                ..Default::default()
            });
        }
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if target == self.list_id() {
            if let Some(response) = self.handle_list_event(event, rect) {
                return response;
            }
        }
        self.content
            .first_mut()
            .map_or(EventResponse::Ignored, |child| {
                child.dispatch_event_to_target(target, event, rect)
            })
    }
}

// ---------------------------------------------------------------- Md3VirtualGrid

/// Groups the items into rows of `cols` for the inner list.
struct GridRows {
    items: Rc<RefCell<Box<dyn VirtualItemProvider>>>,
    cols: Rc<Cell<usize>>,
    /// Item keys of each mounted line (by line key), to hand the item
    /// widgets back to the provider's `release` when the line leaves.
    mounted: HashMap<u64, Vec<u64>>,
}

impl VirtualItemProvider for GridRows {
    fn len(&self) -> usize {
        self.items.borrow().len().div_ceil(self.cols.get().max(1))
    }
    fn key(&self, row: usize) -> u64 {
        let cols = self.cols.get().max(1);
        self.items
            .borrow()
            .key(row * cols)
            .wrapping_mul(1_000_003)
            .wrapping_add(cols as u64)
    }
    fn build(&mut self, row: usize) -> Box<dyn Widget> {
        let cols = self.cols.get().max(1);
        let line_key = self.key(row);
        let mut keys = Vec::with_capacity(cols);
        let mut items = self.items.borrow_mut();
        let len = items.len();
        let mut line = FlexContainer::row();
        line.style.width = CssValue::Percent(100.0);
        line.style.height = CssValue::Percent(100.0);
        for i in row * cols..(row + 1) * cols {
            let mut cell = FlexContainer::col();
            cell.style.flex_shrink = 0.0;
            cell.style.width = CssValue::Percent(100.0 / cols as f32);
            cell.style.height = CssValue::Percent(100.0);
            if i < len {
                keys.push(items.key(i));
                cell = cell.with_child_box(items.build(i));
            }
            line = line.with_child(cell);
        }
        self.mounted.insert(line_key, keys);
        Box::new(line)
    }
    fn release(&mut self, key: u64, mut widget: Box<dyn Widget>) {
        let Some(keys) = self.mounted.remove(&key) else {
            return;
        };
        let Some(line) = widget.as_any_mut().downcast_mut::<FlexContainer>() else {
            return;
        };
        let mut items = self.items.borrow_mut();
        for (cell, item_key) in line.children.iter_mut().zip(keys) {
            let inner = cell
                .as_any_mut()
                .downcast_mut::<FlexContainer>()
                .and_then(|c| c.children.pop());
            if let Some(inner) = inner {
                items.release(item_key, inner);
            }
        }
    }
    fn accessibility_summary(&self, row: usize) -> String {
        format!("{}", row + 1)
    }
}

/// Virtual grid of items in columns (see the module).
pub struct Md3VirtualGrid {
    id: WidgetId,
    content: Vec<Box<dyn Widget>>,
    /// Layout style of the list container.
    pub style: FlexDivStyle,
    items: Rc<RefCell<Box<dyn VirtualItemProvider>>>,
    cols: Rc<Cell<usize>>,
    min_item_width: f32,
    focus: usize,
    focused: bool,
    selection: SharedSelection,
    on_change: OnChange,
    on_activate: Option<Rc<dyn Fn(usize)>>,
    cell_ids: HashMap<u64, WidgetId>,
    label: String,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    hovered: Option<usize>,
    /// State style of the cells set on this grid.
    item_style: StyleOverride,
    /// Style change of the hovered or keyboard-current cell.
    items_fade: ItemFade<usize>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3VirtualGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3VirtualGrid")
            .field("id", &self.id)
            .field("cols", &self.cols.get())
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

impl Md3VirtualGrid {
    /// Grid over `items`; each row is `item_height` dp and each item at least
    /// `min_item_width` dp wide.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(
        items: impl VirtualItemProvider + 'static,
        item_height: f32,
        min_item_width: f32,
    ) -> Self {
        let items: Rc<RefCell<Box<dyn VirtualItemProvider>>> =
            Rc::new(RefCell::new(Box::new(items)));
        let cols = Rc::new(Cell::new(1));
        let list = VirtualList::new(
            GridRows {
                items: items.clone(),
                cols: cols.clone(),
                mounted: HashMap::new(),
            },
            ItemExtent::Fixed(item_height),
        )
        .with_focusable(false)
        .with_roles(AccessibilityRole::Grid, AccessibilityRole::Row);
        Self {
            id: WidgetId::next(),
            content: vec![Box::new(list)],
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            items,
            cols,
            min_item_width: min_item_width.max(1.0),
            focus: 0,
            focused: false,
            selection: Rc::new(RefCell::new(Selection::default())),
            on_change: Rc::new(RefCell::new(None)),
            on_activate: None,
            cell_ids: HashMap::new(),
            label: String::new(),
            label_bind: None,
            hovered: None,
            item_style: StyleOverride::NONE,
            items_fade: ItemFade::default(),
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();
    item_style_builders!(item_style, with_item_style, set_item_style, "the cells");

    /// The interaction state the style of item `i` follows.
    fn item_state(&self, i: usize) -> InteractionState {
        InteractionState::REST
            .selected(self.selection.borrow().contains(i))
            .hovered(self.hovered == Some(i))
            .focused(
                self.focused
                    && self.focus == i
                    && iron_engine_core::core::interaction::focus_visible(),
            )
    }

    /// The item the style change follows: the hovered one, else the
    /// keyboard-current one while the focus shows.
    fn hot_item(&self) -> Option<(usize, InteractionState)> {
        let i = self.hovered.or_else(|| {
            (self.focused && iron_engine_core::core::interaction::focus_visible())
                .then_some(self.focus)
        })?;
        Some((i, self.item_state(i)))
    }

    /// Catalog of `len` text tiles.
    pub fn from_labels(
        len: usize,
        item_height: f32,
        min_item_width: f32,
        label: impl Fn(usize) -> String + 'static,
    ) -> Self {
        Self::new(
            Labels {
                len,
                label: Rc::new(label),
                tile: true,
            },
            item_height,
            min_item_width,
        )
    }

    /// Sets the accessible label of the grid (builder): a fixed text or a
    /// signal the grid follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = label;
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// Rows mounted beyond the viewport on each side (default 3).
    pub fn with_overscan(mut self, overscan: usize) -> Self {
        if let Some(slot) = list_of_mut(&mut self.content) {
            let list = std::mem::replace(slot, VirtualList::new(NoItems, ItemExtent::Fixed(0.0)));
            *slot = list.with_overscan(overscan);
        }
        self
    }

    /// Sets the list height, in dp (builder).
    pub fn with_height(mut self, height: f32) -> Self {
        self.style.height = CssValue::Dp(height);
        self
    }

    /// Sets the selection mode (builder).
    pub fn with_selection(self, mode: ListSelection) -> Self {
        self.selection.borrow_mut().mode = mode;
        self
    }

    /// Sets the callback called with the selected indices (builder).
    pub fn with_on_change(self, callback: impl Fn(&SelectedItems) + 'static) -> Self {
        *self.on_change.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Enter, Space or click on an item.
    pub fn with_on_activate(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_activate = Some(Rc::new(callback));
        self
    }

    /// Number of items.
    pub fn len(&self) -> usize {
        self.items.borrow().len()
    }

    /// Whether the list has no items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Current columns (from the viewport width).
    pub fn columns(&self) -> usize {
        self.cols.get().max(1)
    }

    /// Index of the item with keyboard focus.
    pub fn focus_index(&self) -> usize {
        self.focus
    }

    /// Accessibility ids the grid keeps (one per item that was published).
    /// For tests: bounds the growth of the id map while scrolling.
    #[doc(hidden)]
    pub fn published_id_count(&self) -> usize {
        self.cell_ids.len()
    }

    /// Indices of the selected items.
    pub fn selected_indices(&self) -> Vec<usize> {
        self.selection.borrow().indices()
    }

    /// Inner virtual list, if any.
    pub fn list(&self) -> Option<&VirtualList> {
        list_of(&self.content)
    }

    /// Items mounted right now (mounted rows × columns).
    pub fn mounted_items(&self) -> std::ops::Range<usize> {
        let cols = self.columns();
        let len = self.len();
        self.list().map_or(0..0, |l| {
            let rows = l.mounted_range();
            (rows.start * cols).min(len)..(rows.end * cols).min(len)
        })
    }

    /// Moves focus to item `index` and brings it into view.
    pub fn focus_item(&mut self, index: usize) {
        let len = self.len();
        if len == 0 {
            return;
        }
        self.focus = index.min(len - 1);
        let key = self.items.borrow().key(self.focus);
        self.cell_ids.entry(key).or_insert_with(WidgetId::next);
        let row = self.focus / self.columns();
        if let Some(list) = list_of_mut(&mut self.content) {
            list.focus_item(row);
            list.mark_paint();
        }
    }

    fn activate(&mut self, index: usize) {
        if self.items.borrow().is_disabled(index) {
            return;
        }
        let changed = self.selection.borrow_mut().activate(index);
        if changed {
            notify(&self.selection, &self.on_change);
        }
        if let Some(cb) = self.on_activate.clone() {
            cb(index);
        }
    }

    fn rows_per_page(&self) -> usize {
        self.list().map_or(1, |l| {
            let h = l.item_rect(0).height.max(1.0);
            ((l.viewport().height / h).floor() as usize).max(1)
        })
    }

    fn handle_key(&mut self, key: KeyCode, ctrl: bool) -> EventResponse {
        let len = self.len();
        if len == 0 {
            return EventResponse::Ignored;
        }
        let cols = self.columns();
        let f = self.focus;
        let row_start = f - f % cols;
        let target = match key {
            KeyCode::ArrowLeft => f.saturating_sub(1),
            KeyCode::ArrowRight => (f + 1).min(len - 1),
            KeyCode::ArrowUp => f.checked_sub(cols).unwrap_or(f),
            KeyCode::ArrowDown => {
                if f + cols < len {
                    f + cols
                } else {
                    f
                }
            }
            KeyCode::Home if ctrl => 0,
            KeyCode::End if ctrl => len - 1,
            KeyCode::Home => row_start,
            KeyCode::End => (row_start + cols - 1).min(len - 1),
            KeyCode::PageUp => {
                let step = self.rows_per_page() * cols;
                if f >= step {
                    f - step
                } else {
                    f % cols
                }
            }
            KeyCode::PageDown => {
                let step = self.rows_per_page() * cols;
                let mut t = f + step;
                while t >= len && t >= cols {
                    t -= cols;
                }
                t.min(len - 1)
            }
            KeyCode::Enter | KeyCode::Space => {
                self.activate(f);
                if let Some(list) = list_of_mut(&mut self.content) {
                    list.mark_paint();
                }
                return EventResponse::Consumed;
            }
            _ => return EventResponse::Ignored,
        };
        self.focus_item(target);
        EventResponse::Consumed
    }

    fn item_rect(&self, list: &VirtualList, index: usize) -> LayoutRect {
        let cols = self.columns();
        let row = list.item_rect(index / cols);
        let w = row.width / cols as f32;
        LayoutRect::new(row.x + w * (index % cols) as f32, row.y, w, row.height)
    }

    fn index_at(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.list()?;
        let vp = list.viewport();
        if !vp.contains_point(x, y) {
            return None;
        }
        let cols = self.columns();
        let row = list.index_at_screen_y(y);
        let col = (((x - vp.x) / (vp.width / cols as f32)).floor().max(0.0) as usize).min(cols - 1);
        let index = row * cols + col;
        (index < self.len()).then_some(index)
    }

    fn cell_node(&self, list: &VirtualList, index: usize) -> Option<AccessibleNode> {
        let items = self.items.borrow();
        let id = *self.cell_ids.get(&items.key(index))?;
        let cols = self.columns();
        let disabled = items.is_disabled(index);
        Some(
            AccessibleNode::new(id, AccessibilityRole::GridCell, self.item_rect(list, index))
                .within(list.viewport())
                .with_label(items.accessibility_summary(index))
                .with_cell(index / cols, index % cols)
                .with_position(index + 1, items.len())
                .with_selected(self.selection.borrow().contains(index))
                .with_disabled(disabled),
        )
    }
}

impl Widget for Md3VirtualGrid {
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::Own
    }

    iron_engine_core::retained_container!(retained, content);

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.label = label;
        }
        let mut active = false;
        for child in self.children_mut() {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        let hot = if self.items_fade.is_styled() {
            self.hot_item()
        } else {
            None
        };
        let fading = self.items_fade.tick(|| hot, dt);
        if fading {
            self.retained.mark(Dirty::PAINT);
        }
        active || fading
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.items_fade.set_reduced_motion(reduced);
        for child in self.children_mut() {
            child.set_reduced_motion(reduced);
        }
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
        for child in self.children_mut() {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    /// Selection, focus and hover highlights follow the inner list's scroll,
    /// which does not mark this wrapper: paint it every frame.
    fn retains_paint(&self) -> bool {
        false
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        !self.is_empty()
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        if self
            .items_fade
            .sync(StyleSlot::DataRow, &self.item_style, ctx)
        {
            self.retained.mark(Dirty::PAINT);
        }
        wrapper_layout(
            &mut self.retained,
            &mut self.content,
            &self.style,
            engine,
            ctx,
        )
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }
    /// The cells are virtual nodes of the grid itself.
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        Vec::new()
    }
    fn visit_semantic_children<'a>(
        &'a self,
        _visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let width = self
            .content
            .first()
            .and_then(|child| boxes.get(&child.id()))
            .map_or(0.0, |r| r.width);
        let mut again = false;
        if width > 0.0 {
            let cols = ((width / self.min_item_width).floor() as usize).max(1);
            if cols != self.cols.get() {
                self.cols.set(cols);
                let focus = self.focus;
                if let Some(list) = list_of_mut(&mut self.content) {
                    list.invalidate();
                    list.focus_item(focus / cols);
                }
                again = true;
            }
        }
        again
            | self
                .content
                .first_mut()
                .is_some_and(|child| child.prepare_layout(boxes))
    }
    fn render(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let Some(list) = self.list() else {
            return;
        };
        let s = theme.scheme();
        let item_hover = theme.state_layers().hover;
        let view = list.viewport().intersect(clip);
        let sel = self.selection.borrow();
        for i in self.mounted_items() {
            let selected = sel.contains(i);
            let hovered = self.hovered == Some(i);
            let cell = self.item_rect(list, i);
            let mix = self.items_fade.mix(
                theme,
                StyleSlot::DataRow,
                &self.item_style,
                cell.height,
                i,
                || self.item_state(i),
            );
            if crate::virtual_widgets::item_is_styled(&mix, &self.item_style) {
                out.push(styled_item(
                    theme,
                    StyleSlot::DataRow,
                    &self.item_style,
                    &mix,
                    cell,
                    view.intersect(cell),
                    ItemRest {
                        selected,
                        radii: iron_controls::widget_kit::style::corners(
                            theme,
                            md3_design::tokens::CornerRole::Medium,
                            0.0,
                        ),
                        fill: if selected {
                            s.secondary_container
                        } else {
                            s.secondary_container.with_alpha(0)
                        },
                        layer: (s.on_surface, if hovered { item_hover } else { 0.0 }),
                    },
                ));
                continue;
            }
            if !selected && !hovered {
                continue;
            }
            out.push(GpuPrimitiveInstance {
                bounds: cell.to_array(),
                clip_bounds: view.intersect(cell).to_array(),
                corner_radii: iron_controls::widget_kit::style::corners(
                    theme,
                    md3_design::tokens::CornerRole::Medium,
                    0.0,
                ),
                bg_color: if selected {
                    s.secondary_container.to_linear_f32_rgba()
                } else {
                    [0.0; 4]
                },
                state_color: if hovered {
                    state_layer(s.on_surface, item_hover)
                } else {
                    [0.0; 4]
                },
                ..Default::default()
            });
        }
    }
    /// Orders its own chrome above its content.
    fn is_stacking_context(&self) -> bool {
        true
    }
    /// The focus ring covers the items but stays in the base layer: a
    /// sibling painted later (a panel over the list) covers it.
    fn render_raised(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let Some(list) = self.list() else {
            return;
        };
        // Focus-visible.
        if self.focused
            && self.mounted_items().contains(&self.focus)
            && iron_engine_core::core::interaction::focus_visible()
        {
            let ring = self.item_rect(list, self.focus);
            out.push(
                iron_controls::widget_kit::expressive_support::focus_ring_instance(
                    ring,
                    clip.intersect(list.viewport()),
                    md3_design::tokens::CornerRole::Medium,
                    theme,
                ),
            );
        }
    }
    fn handle_event(&mut self, event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        // Focus, keys and clicks move the state the cell style follows.
        if self.items_fade.is_styled() && !matches!(event.kind, DomEventKind::PointerMove { .. }) {
            self.retained.mark(Dirty::PAINT);
        }
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                let focus = self.focus;
                self.focus_item(focus);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            DomEventKind::KeyDown { key_code, ctrl, .. } => match KeyCode::from_vk(key_code) {
                Some(key) => self.handle_key(key, ctrl),
                None => EventResponse::Ignored,
            },
            DomEventKind::Click => match self.index_at(event.client_x, event.client_y) {
                Some(index) => {
                    self.focus_item(index);
                    self.activate(index);
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            DomEventKind::PointerMove { .. } => {
                let hovered = self.index_at(event.client_x, event.client_y);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    if self.items_fade.is_styled() {
                        self.retained.mark(Dirty::PAINT);
                    }
                    return EventResponse::Handled;
                }
                EventResponse::Ignored
            }
            DomEventKind::PointerLeave if self.hovered.is_some() => {
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let Some(key) = self
                    .cell_ids
                    .iter()
                    .find_map(|(k, id)| (*id == target).then_some(*k))
                else {
                    return EventResponse::Ignored;
                };
                let found = {
                    let items = self.items.borrow();
                    self.mounted_items()
                        .chain(std::iter::once(self.focus))
                        .find(|i| *i < items.len() && items.key(*i) == key)
                };
                let Some(index) = found else {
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
        let pointer = matches!(
            event.kind,
            DomEventKind::Click | DomEventKind::PointerMove { .. } | DomEventKind::PointerLeave
        );
        if target == self.id || (pointer && target != self.id && self.owns(target)) {
            return self.handle_event(event, rect);
        }
        self.content
            .first_mut()
            .map_or(EventResponse::Ignored, |child| {
                child.dispatch_event_to_target(target, event, rect)
            })
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        if let Some(child) = self.content.first_mut() {
            child.update_layout_boxes(boxes);
        }
        self.ensure_cell_ids();
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Grid, rect)
            .with_label(&self.label)
            .with_focusable(self.is_focusable())
            .with_focused(self.focused)
            .with_multiselectable(self.selection.borrow().mode == ListSelection::Multi);
        if self.focused && self.focus < self.len() {
            node.active_descendant = self
                .cell_ids
                .get(&self.items.borrow().key(self.focus))
                .copied();
        }
        Some(node)
    }
    fn virtual_accessibility_nodes(&self, _: LayoutRect) -> Vec<AccessibleNode> {
        let Some(list) = self.list() else {
            return Vec::new();
        };
        // Only the cells on screen (the overscan rows stay out of the tree).
        let view = list.viewport();
        let visible = |i: &usize| !self.item_rect(list, *i).intersect(view).is_empty();
        let mut nodes: Vec<AccessibleNode> = self
            .mounted_items()
            .filter(visible)
            .filter_map(|i| self.cell_node(list, i))
            .collect();
        if self.focus < self.len()
            && !(self.mounted_items().contains(&self.focus) && visible(&self.focus))
        {
            nodes.extend(self.cell_node(list, self.focus));
        }
        nodes
    }
}

impl Md3VirtualGrid {
    /// Whether `target` is the inner list or one of its rows/cells (pointer
    /// events land on the deepest hit box).
    fn owns(&self, target: WidgetId) -> bool {
        self.content.first().is_some_and(|child| {
            iron_engine_core::core::widget::find_widget(child.as_ref(), target).is_some()
        })
    }

    /// Virtual ids of mounted items not yet published get a stable id
    /// (called in the frame, before accessibility). Ids of
    /// items that left the window are dropped, so the map follows the
    /// mounted items and the focused one, not the scroll history.
    fn ensure_cell_ids(&mut self) {
        let items = self.items.borrow();
        let mut keep: Vec<u64> = self.mounted_items().map(|i| items.key(i)).collect();
        if self.focus < items.len() {
            keep.push(items.key(self.focus));
        }
        for key in &keep {
            self.cell_ids.entry(*key).or_insert_with(WidgetId::next);
        }
        if self.cell_ids.len() > keep.len() {
            let keep: HashSet<u64> = keep.into_iter().collect();
            self.cell_ids.retain(|key, _| keep.contains(key));
        }
    }
}
