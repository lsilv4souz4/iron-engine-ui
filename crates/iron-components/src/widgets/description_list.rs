//! # Description list
//!
//! `Md3DescriptionList` shows "name: value" pairs: details screens, file
//! properties, order summaries. The name is a `LabelLarge` text in
//! `on_surface_variant`; the value is a selectable `BodyMedium` text that
//! wraps, or any widget.
//!
//! Layout: two columns (name of a fixed width, value taking the rest). When
//! the list itself is narrower than 600 dp (the M3 compact width class) every
//! pair stacks, name above value, and the grid collapses to one column.
//! [`with_columns`](Md3DescriptionList::with_columns) lays `n` pairs per row;
//! [`with_dividers`](Md3DescriptionList::with_dividers) paints a 1 dp
//! `outline_variant` line under every row but the last. Everything mirrors
//! under right-to-left layout.
//!
//! Names and text values are [`Prop`]s: bind them to a signal and the text
//! changes in place, without rebuilding the list (only that text is marked).
//! The set of entries is fixed when the list is built.
//!
//! Accessibility: a `List` node; every pair is a `ListItem` with its position
//! in the set, named by the term. The value (a static text, or the widget's
//! own node) is the item's only exposed child; the term's text is left out
//! of the tree. So the screen reader reads the term once, as the item's
//! name, then the value once, and a name bound to a signal renames the item.
//!
//! Structure: one private pair container per entry, mounted once in the first
//! layout pass; configure the list through the builders before mounting.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;

use iron_engine_core::layout::{FlexWrap, NodeId};
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::tokens::WindowSizeClass;
use md3_design::DescriptionListMetrics;

use super::expressive_support::shape;
use super::text::Md3Text;

/// Value of an entry before the list is mounted.
enum PendingValue {
    Text(Prop<String>),
    Widget(Box<dyn Widget>),
}

struct PendingEntry {
    name: Prop<String>,
    value: PendingValue,
}

/// "Name: value" pairs in two aligned columns, stacked on compact widths.
///
/// ```ignore
/// let size = Signal::new("1.2 MB".to_string());
/// let details = Md3DescriptionList::new()
///     .with_entry("Name", "report.pdf")
///     .with_entry("Size", size)
///     .with_entry_widget("Status", Md3Chip::new("Synced"))
///     .with_columns(2)
///     .with_dividers(true);
/// ```
pub struct Md3DescriptionList {
    id: WidgetId,
    entries: Vec<PendingEntry>,
    columns: usize,
    dividers: bool,
    /// Width given by the app; `None` follows the theme.
    name_width: Option<CssValue>,
    /// Stacked layout (compact width), shared with the mounted pairs.
    compact: Rc<Cell<bool>>,
    /// Width of the last layout pass, in dp.
    width: Option<f32>,
    assembled: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3DescriptionList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DescriptionList")
            .field("len", &self.len())
            .field("columns", &self.columns)
            .field("dividers", &self.dividers)
            .field("compact", &self.compact.get())
            .finish_non_exhaustive()
    }
}

impl Default for Md3DescriptionList {
    fn default() -> Self {
        Self::new()
    }
}

impl Md3DescriptionList {
    /// Creates an empty list: one pair per row, no dividers, names as wide as the theme says (160 dp by default).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new() -> Self {
        Self {
            id: WidgetId::next(),
            entries: Vec::new(),
            columns: 1,
            dividers: false,
            name_width: None,
            compact: Rc::new(Cell::new(false)),
            width: None,
            assembled: false,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// Adds a pair whose value is a selectable text. Name and value are fixed
    /// texts or signals; a signal change updates the text in place.
    pub fn with_entry(
        mut self,
        name: impl Into<Prop<String>>,
        value: impl Into<Prop<String>>,
    ) -> Self {
        self.entries.push(PendingEntry {
            name: name.into(),
            value: PendingValue::Text(value.into()),
        });
        self
    }

    /// Adds a pair whose value is any widget (a chip, a link, a progress bar).
    pub fn with_entry_widget(
        mut self,
        name: impl Into<Prop<String>>,
        value: impl Widget + 'static,
    ) -> Self {
        self.entries.push(PendingEntry {
            name: name.into(),
            value: PendingValue::Widget(Box::new(value)),
        });
        self
    }

    /// Lays `columns` pairs per row, a grid of pairs (default 1, minimum 1).
    /// Compact widths always use one column.
    pub fn with_columns(mut self, columns: usize) -> Self {
        self.columns = columns.max(1);
        self
    }

    /// Paints a 1 dp `outline_variant` divider under every row but the last.
    pub fn with_dividers(mut self, dividers: bool) -> Self {
        self.dividers = dividers;
        self
    }

    /// Width of the name column in the two-column layout (default: the theme, 160 dp in Material 3).
    pub fn with_name_width(mut self, width: CssValue) -> Self {
        self.name_width = Some(width);
        self
    }

    /// Number of pairs.
    pub fn len(&self) -> usize {
        self.entries.len() + self.children.len()
    }

    /// True when the list has no pair.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Pairs per row requested with [`with_columns`](Self::with_columns).
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// Whether rows are separated by dividers.
    pub fn dividers(&self) -> bool {
        self.dividers
    }

    /// True while the list is laid out stacked (narrower than 600 dp).
    pub fn is_stacked(&self) -> bool {
        self.compact.get()
    }

    /// Mounts one pair per entry, once, in the first layout pass.
    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let count = self.entries.len();
        let entries = std::mem::take(&mut self.entries);
        let (columns, dividers) = (self.columns, self.dividers);
        let (name_width, compact) = (&self.name_width, &self.compact);
        let children = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                Box::new(DescriptionPair::new(
                    entry,
                    PairPlace {
                        index,
                        count,
                        columns,
                        name_width: name_width.clone(),
                        dividers,
                        compact: compact.clone(),
                    },
                )) as Box<dyn Widget>
            })
            .collect();
        self.children = children;
    }

    /// Switches between the two-column and the stacked layout.
    fn set_compact(&mut self, compact: bool) -> bool {
        if self.compact.get() == compact {
            return false;
        }
        self.compact.set(compact);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        for child in &self.children {
            child.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
        }
        true
    }

    fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle {
            wrap: FlexWrap::Wrap,
            ..FlexDivStyle::row().with_width(CssValue::Percent(100.0))
        }
    }
}

/// True below the M3 compact width (600 dp).
fn is_compact_width(width: f32) -> bool {
    WindowSizeClass::from_width(width) == WindowSizeClass::Compact
}

impl Widget for Md3DescriptionList {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.assemble();
        if self.width.is_none() {
            // First pass: guess from the window; `prepare_layout` corrects
            // it with the real width before anything is painted.
            self.set_compact(is_compact_width(ctx.viewport_width));
        }
        let style = self.flex_style();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let child_node = child.laid_out(engine, ctx);
            self.child_node_ids.push(child_node);
        }
        let parent_node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.retained
            .record(engine, start, parent_node, ctx, &style, key)
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut changed = false;
        if let Some(rect) = boxes.get(&self.id) {
            self.width = Some(rect.width);
            changed |= self.set_compact(is_compact_width(rect.width));
        }
        for child in &mut self.children {
            changed |= child.prepare_layout(boxes);
        }
        changed
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(AccessibleNode::new(self.id, AccessibilityRole::List, rect))
    }
}

/// Where a pair sits in the list, fixed when the list is mounted.
struct PairPlace {
    index: usize,
    count: usize,
    columns: usize,
    name_width: Option<CssValue>,
    dividers: bool,
    compact: Rc<Cell<bool>>,
}

impl PairPlace {
    fn columns(&self) -> usize {
        if self.compact.get() {
            1
        } else {
            self.columns.max(1)
        }
    }

    fn in_last_row(&self) -> bool {
        let columns = self.columns();
        self.index / columns == self.count.saturating_sub(1) / columns
    }
}

/// One "name: value" pair: `[name, value]` children, side by side or stacked.
struct DescriptionPair {
    id: WidgetId,
    name: Prop<String>,
    place: PairPlace,
    /// (compact, rtl, theme name width) the children were last styled for.
    styled: Option<(bool, bool, f32)>,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for DescriptionPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DescriptionPair")
            .field("name", &self.name)
            .field("index", &self.place.index)
            .finish_non_exhaustive()
    }
}

impl DescriptionPair {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(entry: PendingEntry, place: PairPlace) -> Self {
        let name: Box<dyn Widget> = Box::new(
            Md3Text::new(entry.name.clone())
                .with_role(TypeRole::LabelLarge)
                .with_color_role(md3_design::ColorRole::OnSurfaceVariant)
                // The pair's list item is named by the term: the text itself
                // stays out of the tree so the term is read once.
                .with_accessibility_hidden(true),
        );
        let value: Box<dyn Widget> = match entry.value {
            PendingValue::Text(text) => Box::new(
                Md3Text::new(text)
                    .with_role(TypeRole::BodyMedium)
                    .with_selectable(true),
            ),
            PendingValue::Widget(widget) => {
                let mut cell = FlexContainer::col();
                cell.add_child_box(widget);
                Box::new(cell)
            }
        };
        Self {
            id: WidgetId::next(),
            name: entry.name,
            place,
            styled: None,
            children: vec![name, value],
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    /// Restyles the name and value cells for the current layout mode.
    fn style_children(&mut self, compact: bool, theme: &DescriptionListMetrics) {
        let name_width = match &self.place.name_width {
            Some(width) => width.clone(),
            None => CssValue::Dp(theme.name_width),
        };
        if let Some(name) = self.children.first_mut() {
            restyle(name.as_mut(), |style| {
                style.flex_shrink = 0.0;
                style.width = if compact {
                    CssValue::Auto
                } else {
                    name_width.clone()
                };
            });
        }
        if let Some(value) = self.children.get_mut(1) {
            restyle(value.as_mut(), |style| {
                style.flex_grow = if compact { 0.0 } else { 1.0 };
                style.flex_shrink = 1.0;
                style.min_width = CssValue::Dp(0.0);
                style.width = CssValue::Auto;
            });
        }
    }

    fn flex_style(&self, compact: bool, theme: &DescriptionListMetrics) -> FlexDivStyle {
        let columns = self.place.columns();
        let base = if compact {
            FlexDivStyle::col().with_gap(theme.stacked_gap)
        } else {
            FlexDivStyle::row().with_gap(theme.name_value_gap)
        };
        let mut style = FlexDivStyle {
            flex_shrink: 0.0,
            align_items: Some(iron_engine_core::layout::AlignItems::FlexStart),
            ..base.with_width(CssValue::Percent(100.0 / columns as f32))
        };
        style.padding_top = CssValue::Dp(theme.pair_padding);
        style.padding_bottom = CssValue::Dp(theme.pair_padding);
        // Space before the next pair on the same row (its inline end side).
        if self.place.index % columns + 1 < columns {
            style.padding_inline = [None, Some(CssValue::Dp(theme.column_gap))];
        }
        if compact {
            style.align_items = Some(iron_engine_core::layout::AlignItems::Stretch);
        }
        style
    }

    /// Divider under the pair, unless the pair is on the last row.
    fn divider_rect(&self, rect: LayoutRect) -> Option<LayoutRect> {
        (self.place.dividers && !self.place.in_last_row())
            .then(|| LayoutRect::new(rect.x, rect.y + rect.height - 1.0, rect.width, 1.0))
    }
}

/// Changes the layout style of a name or value cell built by the pair.
fn restyle(widget: &mut dyn Widget, apply: impl Fn(&mut FlexDivStyle)) {
    let any = widget.as_any_mut();
    if let Some(text) = any.downcast_mut::<Md3Text>() {
        apply(&mut text.style);
    } else if let Some(cell) = any.downcast_mut::<FlexContainer>() {
        apply(&mut cell.style);
    }
}

impl Widget for DescriptionPair {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn paints_self(&self) -> bool {
        self.place.dividers
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let compact = self.place.compact.get();
        let rtl = ctx.is_rtl();
        let theme = ctx.ui_metrics.components().description_list;
        if self.styled != Some((compact, rtl, theme.name_width)) {
            self.styled = Some((compact, rtl, theme.name_width));
            self.style_children(compact, &theme);
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let style = self.flex_style(compact, &theme);
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let child_node = child.laid_out(engine, ctx);
            self.child_node_ids.push(child_node);
        }
        let parent_node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.retained
            .record(engine, start, parent_node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(line) = self.divider_rect(rect) {
            out.push(shape(
                line,
                clip,
                [0.0; 4],
                theme.scheme().outline_variant,
                Argb::TRANSPARENT,
                0.0,
            ));
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        // Named by the term only: the value (text or widget) is the item's
        // exposed child and reads itself, and the term's own text is left
        // out of the tree, so each is announced once.
        let name = self.name.try_get().unwrap_or_default();
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::ListItem, rect)
                .with_label(name)
                .with_position(self.place.index + 1, self.place.count),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::accessibility::AccessibilityTreeBuild;
    use iron_engine_core::core::graph::Signal;
    use iron_engine_core::core::theme::TextDirection;

    fn texts(widget: &dyn Widget, out: &mut Vec<String>) {
        if let Some(text) = widget.as_any().downcast_ref::<Md3Text>() {
            out.push(text.text().to_string());
        }
        for child in widget.children() {
            texts(child.as_ref(), out);
        }
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn sample() -> Md3DescriptionList {
        Md3DescriptionList::new()
            .with_entry("Name", "report.pdf")
            .with_entry("Size", "1.2 MB")
            .with_entry("Type", "PDF")
    }

    /// Lays the list out at `width` (fixed point over `prepare_layout`, as the
    /// host does) and returns the boxes by widget id.
    fn lay_out(list: &mut Md3DescriptionList, width: f32, rtl: bool) -> LayoutBoxes {
        lay_out_in(list, &mut LayoutEngine::default(), width, rtl)
    }

    fn lay_out_in(
        list: &mut Md3DescriptionList,
        engine: &mut LayoutEngine,
        width: f32,
        rtl: bool,
    ) -> LayoutBoxes {
        let mut ctx = CssContext::new(width, 800.0);
        if rtl {
            ctx.direction = TextDirection::Rtl;
        }
        let mut boxes = LayoutBoxes::default();
        for _ in 0..4 {
            engine.begin_pass(Some(ctx.ui_metrics));
            let node = list.laid_out(engine, &ctx);
            let _ = engine.compute_layout(node, width, 800.0);
            boxes.clear();
            collect(list, node, engine, 0.0, 0.0, &mut boxes);
            if !list.prepare_layout(&boxes) {
                break;
            }
        }
        boxes
    }

    fn collect(
        widget: &dyn Widget,
        node: NodeId,
        engine: &LayoutEngine,
        x: f32,
        y: f32,
        boxes: &mut LayoutBoxes,
    ) {
        let rect = engine
            .get_layout_rect(node, iron_engine_core::layout::Point { x, y })
            .unwrap_or_default();
        boxes.insert(widget.id(), rect);
        for (index, child) in widget.children().iter().enumerate() {
            if let Some(child_node) = engine.child_at(node, index) {
                collect(child.as_ref(), child_node, engine, rect.x, rect.y, boxes);
            }
        }
    }

    fn pair_cells(list: &Md3DescriptionList, index: usize) -> (WidgetId, WidgetId) {
        let pair = &list.children[index];
        (pair.children()[0].id(), pair.children()[1].id())
    }

    #[test]
    fn mounts_one_pair_per_entry_with_name_and_selectable_value() {
        let mut list = sample().with_entry_widget("Status", FlexContainer::row());
        list.assemble();
        assert_eq!(list.len(), 4);
        assert!(list.children.iter().all(|pair| pair.children().len() == 2));
        let mut found = Vec::new();
        texts(&list, &mut found);
        assert_eq!(
            found,
            [
                "Name",
                "report.pdf",
                "Size",
                "1.2 MB",
                "Type",
                "PDF",
                "Status"
            ]
        );
        let value = list.children[0].children()[1].as_ref();
        assert!(value.is_focusable(), "text values are selectable");
    }

    #[test]
    fn wide_list_puts_name_and_value_side_by_side() {
        let mut list = sample();
        let boxes = lay_out(&mut list, 800.0, false);
        assert!(!list.is_stacked());
        let (name, value) = pair_cells(&list, 0);
        let (name, value) = (boxes[&name], boxes[&value]);
        assert!(
            (name.width
                - md3_design::ComponentMetrics::MATERIAL3
                    .description_list
                    .name_width)
                .abs()
                < 0.5,
            "{name:?}"
        );
        assert!(value.x >= name.x + name.width, "{name:?} {value:?}");
        assert!((value.y - name.y).abs() < 0.5);
    }

    #[test]
    fn compact_list_stacks_the_name_above_the_value() {
        let mut list = sample();
        let boxes = lay_out(&mut list, 400.0, false);
        assert!(list.is_stacked());
        let (name, value) = pair_cells(&list, 0);
        let (name, value) = (boxes[&name], boxes[&value]);
        assert!(value.y >= name.y + name.height, "{name:?} {value:?}");
        assert!((value.x - name.x).abs() < 0.5);
    }

    #[test]
    fn rtl_mirrors_the_columns() {
        let mut list = sample();
        let boxes = lay_out(&mut list, 800.0, true);
        let (name, value) = pair_cells(&list, 0);
        let (name, value) = (boxes[&name], boxes[&value]);
        assert!(name.x > value.x, "name on the right: {name:?} {value:?}");
        assert!((name.x + name.width - 800.0).abs() < 0.5, "{name:?}");
    }

    #[test]
    fn columns_lay_pairs_in_a_grid_and_collapse_when_compact() {
        let mut list = sample().with_columns(2);
        let boxes = lay_out(&mut list, 800.0, false);
        let (a, b, c) = (
            boxes[&list.children[0].id()],
            boxes[&list.children[1].id()],
            boxes[&list.children[2].id()],
        );
        assert!((a.y - b.y).abs() < 0.5 && b.x > a.x, "{a:?} {b:?}");
        assert!(c.y >= a.y + a.height - 0.5, "third pair on the next row");
        let boxes = lay_out(&mut list, 500.0, false);
        let (a, b) = (boxes[&list.children[0].id()], boxes[&list.children[1].id()]);
        assert!(b.y >= a.y + a.height - 0.5, "one column when compact");
    }

    #[test]
    fn dividers_go_under_every_row_but_the_last() {
        let theme = ThemeManager::default();
        let want = theme.scheme().outline_variant.to_linear_f32_rgba();
        let count = |list: &Md3DescriptionList| {
            let rect = LayoutRect::new(0.0, 0.0, 300.0, 40.0);
            let mut out = Vec::new();
            for pair in &list.children {
                pair.render(rect, rect, &theme, &mut out);
            }
            out.iter().filter(|p| p.bg_color == want).count()
        };
        let mut list = sample().with_dividers(true).with_columns(2);
        list.assemble();
        // Wide grid: rows [Name, Size] and [Type]; the first row has two.
        assert_eq!(count(&list), 2);
        list.set_compact(true);
        // Stacked: three rows, two dividers.
        assert_eq!(count(&list), 2);
        let mut plain = sample();
        plain.assemble();
        assert_eq!(count(&plain), 0);
    }

    #[test]
    fn value_is_labelled_by_its_name_and_follows_the_signal() {
        let size = Signal::new("Size".to_string());
        let mut list = Md3DescriptionList::new()
            .with_entry("Name", "report.pdf")
            .with_entry(size, "1.2 MB")
            .with_entry_widget("Status", FlexContainer::row());
        list.assemble();
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 40.0);
        let role = list.accessibility_node(rect).map(|n| n.role);
        assert_eq!(role, Some(AccessibilityRole::List));
        let node = list.children[1].accessibility_node(rect);
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::ListItem)
        );
        assert_eq!(
            node.as_ref().and_then(|n| n.label.clone()),
            Some("Size".to_string())
        );
        assert_eq!(
            node.and_then(|n| n.pos_in_set.zip(n.set_size)),
            Some((2, 3))
        );
        size.set("File size".to_string());
        assert_eq!(
            list.children[1]
                .accessibility_node(rect)
                .and_then(|n| n.label),
            Some("File size".to_string())
        );
        assert_eq!(
            list.children[2]
                .accessibility_node(rect)
                .and_then(|n| n.label),
            Some("Status".to_string())
        );
    }

    /// Every exposed (not hidden) node whose label mentions `needle`.
    fn exposed_with(
        tree: &iron_engine_core::core::accessibility::AccessibilityTree,
        needle: &str,
    ) -> Vec<(AccessibilityRole, String)> {
        let mut found: Vec<_> = tree
            .nodes
            .values()
            .filter(|n| !n.hidden)
            .filter_map(|n| {
                let label = n.label.clone()?;
                label.contains(needle).then_some((n.role, label))
            })
            .collect();
        found.sort_by(|a, b| a.1.cmp(&b.1));
        found
    }

    #[test]
    fn screen_reader_reads_each_name_and_value_once() {
        use iron_engine_core::core::accessibility::AccessibilityTree;
        let mut list = Md3DescriptionList::new()
            .with_entry("Name", "report.pdf")
            .with_entry_widget("Status", Md3Text::new("Synced"));
        let boxes = lay_out(&mut list, 800.0, false);
        let tree = AccessibilityTree::build_from_tree(&list, &boxes);
        // The pair is one list item named by the term; the value is its only
        // exposed child, so the term is not read a second time.
        assert_eq!(
            exposed_with(&tree, "Name"),
            [(AccessibilityRole::ListItem, "Name".to_string())]
        );
        assert_eq!(
            exposed_with(&tree, "report.pdf"),
            [(AccessibilityRole::StaticText, "report.pdf".to_string())]
        );
        assert_eq!(
            exposed_with(&tree, "Status"),
            [(AccessibilityRole::ListItem, "Status".to_string())]
        );
        assert_eq!(
            exposed_with(&tree, "Synced"),
            [(AccessibilityRole::StaticText, "Synced".to_string())]
        );
        // The value node sits under its pair.
        let pair = list.children[0].id();
        let value = list.children[0].children()[1].id();
        assert!(tree
            .children
            .get(&pair)
            .is_some_and(|kids| kids.contains(&value)));
    }

    #[test]
    fn a_signal_change_updates_the_text_without_rebuilding() {
        let size = Signal::new("1.2 MB".to_string());
        let mut list = Md3DescriptionList::new().with_entry("Size", size);
        let mut engine = LayoutEngine::default();
        lay_out_in(&mut list, &mut engine, 800.0, false);
        let ids: Vec<WidgetId> = list.children[0].children().iter().map(|c| c.id()).collect();
        assert!(list.layout_clean());
        size.set("3.4 MB".to_string());
        lay_out_in(&mut list, &mut engine, 800.0, false);
        let after: Vec<WidgetId> = list.children[0].children().iter().map(|c| c.id()).collect();
        assert_eq!(ids, after, "same widgets");
        let mut found = Vec::new();
        texts(&list, &mut found);
        assert_eq!(found, ["Size", "3.4 MB"]);
    }

    #[test]
    fn idle_list_does_no_work() {
        let mut list = sample().with_dividers(true);
        lay_out(&mut list, 800.0, false);
        assert!(list.layout_clean());
        assert!(!list.tick(1.0 / 60.0));
    }
}
