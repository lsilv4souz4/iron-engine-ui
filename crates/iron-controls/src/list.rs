//! # Material 3 Lists
//!
//! `Md3List` draws one-, two- or three-line items (56/72/88 dp) with
//! leading (24 dp icon or 40 dp avatar) and trailing (icon or
//! supporting text) slots, 16 dp of horizontal padding and 16 dp between the
//! slots and the text. Title in Body Large on `on_surface`, supporting text in Body
//! Medium and overline in Label Small on `on_surface_variant`. With selection, the
//! selected item uses `secondary_container` (Expressive style).
//!
//! One focus stop: the up/down arrows, Home and End move; Enter or
//! Space activate. `List`/`ListItem` roles without selection and
//! `ListBox`/`ListBoxOption` with selection.

use crate::widget_kit::index_selection::{self, SelectIndexError};
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::{Argb, DynamicScheme};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::search_highlight::{self, DrawnLine};
use crate::widget_kit::expressive_support::{
    disabled_content_with, is_activation_key, is_activation_repeat, key_code, shape, state_layer,
    styled_text_width, with_opacity, InteractionFlags,
};
use crate::widget_kit::ripple::RippleTarget;
use crate::widget_kit::state_fade::StateMix;
use iron_engine_core::core::keyboard::{KeyCode, RovingFocus, TypeAhead};
use md3_design::app_style::{InteractionState, StyleSlot};

/// Local override of the central disabled-container opacity: the
/// avatar of a disabled item keeps `on_surface` at 12 % whatever
/// `ThemeManager::state_layers` says. Remove it to follow the theme.
const DISABLED_AVATAR_OPACITY: f32 = 0.12;

/// Height of a one-line list item, in dp, in the built-in look. The
/// component itself uses the theme's `list_item` group.
pub const LIST_ONE_LINE_DP: f32 = 56.0;
/// Height of a two-line list item, in dp, in the built-in look.
pub const LIST_TWO_LINE_DP: f32 = 72.0;
/// Height of a three-line list item, in dp, in the built-in look.
pub const LIST_THREE_LINE_DP: f32 = 88.0;
const ICON: u32 = 24;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
/// Leading slot of a list item.
pub enum ListLeading {
    #[default]
    /// No leading element.
    None,
    /// Icon in the leading slot.
    Icon(&'static str),
    /// 40 dp round avatar with a short text (initials).
    Avatar(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
/// Trailing slot of a list item.
pub enum ListTrailing {
    #[default]
    /// No trailing element.
    None,
    /// Icon in the trailing slot.
    Icon(&'static str),
    /// Supporting text such as "100+" or a time.
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// A single list item.
pub struct ListItem {
    /// Primary text.
    pub headline: String,
    /// Secondary text, if any.
    pub supporting: Option<String>,
    /// Small text above the headline, if any.
    pub overline: Option<String>,
    /// Leading slot content.
    pub leading: ListLeading,
    /// Trailing slot content.
    pub trailing: ListTrailing,
    /// Whether the item is disabled.
    pub disabled: bool,
    three_line: bool,
}

impl ListItem {
    /// Creates an item with the given headline.
    pub fn new(headline: impl Into<String>) -> Self {
        Self {
            headline: headline.into(),
            supporting: None,
            overline: None,
            leading: ListLeading::None,
            trailing: ListTrailing::None,
            disabled: false,
            three_line: false,
        }
    }

    /// Sets the supporting text.
    pub fn with_supporting(mut self, text: impl Into<String>) -> Self {
        self.supporting = Some(text.into());
        self
    }

    /// Supporting text wrapped on two lines (three-line item).
    pub fn with_supporting_two_lines(mut self, text: impl Into<String>) -> Self {
        self.supporting = Some(text.into());
        self.three_line = true;
        self
    }

    /// Sets the overline text.
    pub fn with_overline(mut self, text: impl Into<String>) -> Self {
        self.overline = Some(text.into());
        self
    }

    /// Sets the leading slot.
    pub fn with_leading(mut self, leading: ListLeading) -> Self {
        self.leading = leading;
        self
    }

    /// Sets the trailing slot.
    pub fn with_trailing(mut self, trailing: ListTrailing) -> Self {
        self.trailing = trailing;
        self
    }

    with_disabled_builder!(
        /// Sets whether the item is disabled.
        field disabled
    );

    /// 1, 2 or 3 lines.
    pub fn line_count(&self) -> usize {
        if self.three_line || (self.overline.is_some() && self.supporting.is_some()) {
            3
        } else if self.supporting.is_some() || self.overline.is_some() {
            2
        } else {
            1
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Selection mode of a list.
pub enum ListSelection {
    #[default]
    /// No selection.
    None,
    /// Single selection.
    Single,
    /// Multiple selection.
    Multi,
}

/// Dividers painted between list items (M3 lists: 1 dp `outline_variant`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListDividers {
    /// No dividers (default).
    #[default]
    None,
    /// Full-width dividers spanning the whole item.
    Full,
    /// Dividers inset to start where each item's text starts (after the
    /// leading slot), on the leading side in both LTR and RTL.
    Inset,
}

type IndexCallback = Rc<dyn Fn(usize)>;
type SelectionCallback = Rc<dyn Fn(&[usize])>;

/// List of items painted by one widget.
pub struct Md3List {
    /// Widget identifier.
    pub id: WidgetId,
    /// Accessible name of the list.
    pub name: String,
    /// Selection mode.
    pub selection: ListSelection,
    dividers: ListDividers,
    rtl: bool,
    items: Vec<ListItem>,
    selected: Vec<bool>,
    item_ids: Vec<WidgetId>,
    focus_index: usize,
    focused: bool,
    hovered: Option<usize>,
    pressed: Option<usize>,
    /// The row the last pointer press began on (`Some(None)`: a
    /// press off any enabled row), until the click that ends it.
    press_row: Option<Option<usize>>,
    on_click: Option<IndexCallback>,
    on_change: Option<SelectionCallback>,
    /// The selection's source, written back on a user change.
    selected_bind: Option<iron_engine_core::core::prop::Bind<Vec<usize>>>,
    metrics: UiMetrics,
    type_ahead: TypeAhead,
    retained: Retained,
    /// Search text whose matches are marked in the rows.
    search: Option<iron_engine_core::core::graph::Signal<String>>,
    /// Explicit changes over the theme's `ListRow` slot, state patches
    /// included.
    style: crate::widget_kit::style::StyleOverride,
    /// Style by state of the rows, keyed by row index.
    rows: crate::menus::menu_cascade::RowFade<usize>,
    /// MD3 press ripple, on the row that was pressed.
    ripple: crate::widget_kit::ripple::ItemRipple<usize>,
}

impl std::fmt::Debug for Md3List {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3List")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("items", &self.items.len())
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

impl Md3List {
    /// A list of any length backed by `provider`, mounting only the
    /// visible rows ([`VirtualList`](super::virtual_list::VirtualList)) at the
    /// Material row height (`ComponentMetrics::virtual_list_row`, 56 dp).
    /// Same keyboard model as `Md3List` (roving focus, active descendant,
    /// `pos_in_set`/`set_size` on every row); set the name with `with_label`.
    pub fn virtualized(
        provider: impl super::virtual_list::VirtualItemProvider + 'static,
    ) -> super::virtual_list::VirtualList {
        super::virtual_list::VirtualList::new(
            provider,
            super::virtual_list::ItemExtent::Fixed(
                md3_design::ComponentMetrics::MATERIAL3.virtual_list_row,
            ),
        )
    }

    /// Creates a list with the given name and items.
    /// ```
    /// use iron_controls::list::{ListItem, ListSelection, Md3List};
    ///
    /// let items = vec![
    ///     ListItem::new("Inbox"),
    ///     ListItem::new("Sent").with_supporting("3 messages"),
    /// ];
    /// let list = Md3List::new("Folders", items)
    ///     .with_selection(ListSelection::Single)
    ///     .with_selected_indices(vec![1]);
    /// assert_eq!(list.selected_indices(), vec![1]);
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>, items: Vec<ListItem>) -> Self {
        let n = items.len();
        let focus_index = items.iter().position(|i| !i.disabled).unwrap_or(0);
        Self {
            id: WidgetId::next(),
            name: name.into(),
            selection: ListSelection::None,
            dividers: ListDividers::None,
            rtl: false,
            selected: vec![false; n],
            item_ids: (0..n).map(|_| WidgetId::next()).collect(),
            items,
            focus_index,
            focused: false,
            hovered: None,
            pressed: None,
            press_row: None,
            on_click: None,
            on_change: None,
            selected_bind: None,
            metrics: UiMetrics::default(),
            type_ahead: TypeAhead::default(),
            retained: Retained::new(),
            search: None,
            style: crate::widget_kit::style::StyleOverride::NONE,
            rows: Default::default(),
            ripple: Default::default(),
        }
    }

    with_id_builder!();
    crate::style_override_builders!();

    /// The interaction state row `i` is painted in: a selected row is
    /// `selected`; a disabled row is only `disabled`.
    fn row_state(&self, i: usize) -> InteractionState {
        let disabled = self.items.get(i).is_some_and(|item| item.disabled);
        InteractionFlags {
            hovered: self.hovered == Some(i),
            pressed: self.pressed == Some(i),
            focused: self.focused && self.focus_index == i,
        }
        .interaction(
            disabled,
            InteractionState::REST.selected(self.is_selected(i)),
        )
    }

    /// The hot row for the style by state: the one under the pointer, else
    /// the one with keyboard focus.
    fn hot_row(&self) -> Option<(usize, InteractionState)> {
        let i = self
            .pressed
            .or(self.hovered)
            .or(self.focused.then_some(self.focus_index))?;
        Some((i, self.row_state(i)))
    }

    /// What the state of row `i` changes, on a row `height` dp tall.
    fn row_mix(&self, theme: &ThemeManager, i: usize, height: f32) -> StateMix {
        self.rows
            .mix(theme, StyleSlot::ListRow, &self.style, height, i, || {
                self.row_state(i)
            })
    }

    /// Marks the matches of `query` in the rows' headline and
    /// supporting text (the settings page search). The list paints every
    /// frame, so a new query needs no mark.
    pub fn with_search_highlight(
        mut self,
        query: iron_engine_core::core::graph::Signal<String>,
    ) -> Self {
        self.search = Some(query);
        self
    }

    /// The text lines of `item` in row `r` as drawn (overline, headline,
    /// supporting lines, centred), each with the search matches of its
    /// source text.
    fn item_lines(
        &self,
        item: &ListItem,
        r: LayoutRect,
        clip: LayoutRect,
        headline_color: Argb,
        support_color: Argb,
    ) -> Vec<(DrawnLine, Vec<std::ops::Range<usize>>)> {
        use iron_engine_core::text::layout::{ellipsize_weighted, wrap_line_ranges_weighted};
        let m = self.metrics;
        let small = m.type_style(TypeRole::LabelSmall);
        let headline = m.type_style(TypeRole::BodyLarge);
        let body = m.type_style(TypeRole::BodyMedium);
        let x = self.text_start(item, r);
        let pad = self.metrics.components().list_item.padding;
        let width = (r.x + r.width - pad - self.trailing_width(item) - x).max(1.0);
        let c = clip.intersect(r).to_array();
        let line = |text: String, range, style: TypeStyle, color: Argb| DrawnLine {
            text,
            range,
            x,
            baseline: 0.0,
            style,
            color: color.to_linear_f32_rgba(),
            clip: c,
        };
        let mut lines: Vec<(DrawnLine, Vec<std::ops::Range<usize>>)> = Vec::new();
        if let Some(o) = &item.overline {
            let drawn = ellipsize_weighted(o, small.size, small.weight, width);
            lines.push((line(drawn, 0..0, small, support_color), Vec::new()));
        }
        let drawn = ellipsize_weighted(&item.headline, headline.size, headline.weight, width);
        let visible = search_highlight::visible_len(&item.headline, &drawn);
        lines.push((
            line(drawn, 0..visible, headline, headline_color),
            search_highlight::query_ranges(self.search, &item.headline),
        ));
        if let Some(sup) = &item.supporting {
            let marks = search_highlight::query_ranges(self.search, sup);
            let max = if item.three_line { 2 } else { 1 };
            let wrapped = wrap_line_ranges_weighted(sup, body.size, body.weight, width);
            let count = wrapped.len();
            for (k, range) in wrapped.iter().take(max).enumerate() {
                let l = sup.get(range.clone()).unwrap_or_default();
                let drawn = if k + 1 == max && count > max {
                    ellipsize_weighted(&format!("{l}…"), body.size, body.weight, width)
                } else {
                    l.to_owned()
                };
                let visible = search_highlight::visible_len(l, &drawn);
                lines.push((
                    line(
                        drawn,
                        range.start..range.start + visible,
                        body,
                        support_color,
                    ),
                    marks.clone(),
                ));
            }
        }
        let total: f32 = lines.iter().map(|l| l.0.style.line_height).sum();
        let mut y = if item.line_count() == 3 {
            r.y + 12.0
        } else {
            r.y + (r.height - total) * 0.5
        };
        for (line, _) in &mut lines {
            line.baseline = line.style.centered_baseline(y, line.style.line_height);
            y += line.style.line_height;
        }
        lines
    }

    /// Sets the selection mode.
    pub fn with_selection(mut self, selection: ListSelection) -> Self {
        self.selection = selection;
        self
    }

    /// Paints 1 dp `outline_variant` dividers between items (none after the
    /// last). Default [`ListDividers::None`]. Dividers are decorative: the
    /// accessibility tree is unchanged.
    /// ```
    /// use iron_controls::list::{ListDividers, ListItem, Md3List};
    ///
    /// let list = Md3List::new("Folders", vec![ListItem::new("A"), ListItem::new("B")])
    ///     .with_dividers(ListDividers::Inset);
    /// assert_eq!(list.dividers(), ListDividers::Inset);
    /// ```
    pub fn with_dividers(mut self, dividers: ListDividers) -> Self {
        self.dividers = dividers;
        self
    }

    /// Changes the dividers after construction (repaints the list).
    pub fn set_dividers(&mut self, dividers: ListDividers) {
        if self.dividers != dividers {
            self.dividers = dividers;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Current divider mode.
    pub fn dividers(&self) -> ListDividers {
        self.dividers
    }

    /// Divider rectangles (1 dp tall, at the bottom edge of every item but
    /// the last) within `rect`. Empty with [`ListDividers::None`]. With
    /// [`ListDividers::Inset`] the gap sits on the leading side (left in
    /// LTR, right in RTL).
    pub fn divider_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let all = LayoutRect::new(rect.x, f32::MIN * 0.5, rect.width, f32::MAX);
        self.dividers_of(self.rows_in(rect, all)).collect()
    }

    /// The divider under each of `rows` that has one: all but the last of the
    /// list.
    fn dividers_of<'a>(
        &'a self,
        rows: impl Iterator<Item = (usize, &'a ListItem, LayoutRect)> + 'a,
    ) -> impl Iterator<Item = LayoutRect> + 'a {
        let last = match self.dividers {
            ListDividers::None => 0,
            _ => self.items.len().saturating_sub(1),
        };
        rows.take_while(move |(i, ..)| *i < last)
            .map(|(_, item, r)| {
                let inset = match self.dividers {
                    ListDividers::Inset => self.text_start(item, r) - r.x,
                    _ => 0.0,
                };
                let x = if self.rtl { r.x } else { r.x + inset };
                let width = (r.width - inset).max(0.0);
                LayoutRect::new(x, r.y + r.height - 1.0, width, 1.0)
            })
    }

    /// The selected indices: fixed indices or a signal the list follows
    /// (the same builder as `Md3Select`, `Md3List`, `Md3ButtonGroup` and
    /// `Md3SegmentedButton`). Each user change writes the new indices back
    /// into a writable signal (two-way), before `on_change` runs.
    /// Indices beyond what the [`selection`](Self::selection) mode allows
    /// are dropped.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected_indices(
        mut self,
        selected: impl Into<iron_engine_core::core::prop::Prop<Vec<usize>>>,
    ) -> Self {
        let (initial, bind) = selected.into().into_parts();
        self.apply_bound_indices(&initial);
        self.selected_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                Dirty::PAINT | Dirty::TEXT | Dirty::TICK,
            )
        });
        self
    }

    /// Sets the callback fired with the clicked index.
    pub fn with_on_click(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_click = Some(Rc::new(callback));
        self
    }

    /// Sets the callback fired with the selected indices.
    pub fn with_on_change(mut self, callback: impl Fn(&[usize]) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Programmatic selection (empty clears it); single selection keeps
    /// the first index and `ListSelection::None` selects nothing. Does not
    /// invoke callbacks nor write a bound signal.
    ///
    /// One index with no item refuses the whole call and leaves the
    /// selection as it was, the same rule as `Md3Select`, `Md3ButtonGroup`
    /// and `Md3SegmentedButton`.
    /// ```
    /// use iron_controls::inputs::SelectIndexError;
    /// use iron_controls::list::{ListItem, ListSelection, Md3List};
    ///
    /// let mut list = Md3List::new("Fruits", vec![ListItem::new("Apple"), ListItem::new("Pear")])
    ///     .with_selection(ListSelection::Multi);
    /// assert_eq!(
    ///     list.set_selected_indices(&[1, 9]),
    ///     Err(SelectIndexError { index: 9, len: 2 })
    /// );
    /// assert!(list.selected_indices().is_empty());
    /// ```
    pub fn set_selected_indices(&mut self, indices: &[usize]) -> Result<(), SelectIndexError> {
        let limit = self.selection_limit();
        index_selection::select_flags(&mut self.selected, indices, limit)?;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        Ok(())
    }

    /// Applies indices a bound signal brought; indices with no item are
    /// skipped.
    fn apply_bound_indices(&mut self, indices: &[usize]) {
        let limit = self.selection_limit();
        index_selection::apply_flags(&mut self.selected, indices, limit);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// How many items the selection mode keeps.
    fn selection_limit(&self) -> usize {
        match self.selection {
            ListSelection::None => 0,
            ListSelection::Single => 1,
            ListSelection::Multi => usize::MAX,
        }
    }

    /// Whether item `i` is selected (out of range counts as not selected).
    fn is_selected(&self, i: usize) -> bool {
        self.selected.get(i).copied().unwrap_or(false)
    }

    /// Currently selected indices.
    pub fn selected_indices(&self) -> Vec<usize> {
        self.selected
            .iter()
            .enumerate()
            .filter(|(_, s)| **s)
            .map(|(i, _)| i)
            .collect()
    }

    /// Items of the list.
    pub fn items(&self) -> &[ListItem] {
        &self.items
    }

    /// Widget identifiers of the items.
    pub fn item_ids(&self) -> &[WidgetId] {
        &self.item_ids
    }

    /// Index of the item with focus.
    pub fn focus_index(&self) -> usize {
        self.focus_index
    }

    /// Row height for an item, grown with the text scale.
    pub fn item_height(&self, item: &ListItem) -> f32 {
        let m = self.metrics;
        let lm = m.components().list_item;
        let (base, text) = match item.line_count() {
            1 => (lm.one_line, m.text_height(24.0) + 16.0),
            2 => (
                lm.two_line,
                m.text_height(24.0) + m.text_height(20.0) + 16.0,
            ),
            _ => (
                lm.three_line,
                m.text_height(24.0) + m.text_height(20.0) * 2.0 + 24.0,
            ),
        };
        base.max(text)
    }

    /// Rectangles of each item within `rect`.
    pub fn item_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let mut y = rect.y;
        self.items
            .iter()
            .map(|item| {
                let h = self.item_height(item);
                let r = LayoutRect::new(rect.x, y, rect.width, h);
                y += h;
                r
            })
            .collect()
    }

    /// The rows with some part in the height of `clip`, with their index and
    /// rectangle: the only ones a frame draws. The retained paint is made again
    /// when the clip changes, so scrolling brings the others. Every row with
    /// `set_paint_culling(false)`.
    fn rows_in(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
    ) -> impl Iterator<Item = (usize, &ListItem, LayoutRect)> {
        let every = !iron_engine_core::core::widget::paint_culling();
        let mut y = rect.y;
        self.items
            .iter()
            .enumerate()
            .map(move |(i, item)| {
                let row = LayoutRect::new(rect.x, y, rect.width, self.item_height(item));
                y += row.height;
                (i, item, row)
            })
            .skip_while(move |(_, _, row)| !every && row.y + row.height <= clip.y)
            .take_while(move |(_, _, row)| every || row.y < clip.y + clip.height)
    }

    fn index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        self.item_rects(rect)
            .iter()
            .position(|r| r.contains_point(x, y))
    }

    fn colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        i: usize,
    ) -> (Argb, Argb, Argb) {
        if self.items.get(i).is_some_and(|item| item.disabled) {
            let c = disabled_content_with(s.on_surface, levels);
            return (Argb::TRANSPARENT, c, c);
        }
        if self.is_selected(i) {
            (
                s.secondary_container,
                s.on_secondary_container,
                s.on_secondary_container,
            )
        } else {
            (Argb::TRANSPARENT, s.on_surface, s.on_surface_variant)
        }
    }

    /// Arrows, Home and End through the shared [`RovingFocus`]:
    /// vertical, wrapping, skipping disabled items.
    fn roving_key(&mut self, key: KeyCode) -> bool {
        let items = &self.items;
        let mut roving = RovingFocus::vertical(items.len()).with_index(self.focus_index);
        match roving.handle_key(key, |i| items.get(i).is_some_and(|item| item.disabled)) {
            Some(index) => {
                self.focus_index = index;
                true
            }
            None => false,
        }
    }

    /// Type-ahead (APG listbox): characters typed within 500 ms build a prefix;
    /// repeating one letter cycles through the items that start with it.
    fn type_ahead(&mut self, text: &str) -> EventResponse {
        let mut chars = text.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return EventResponse::Ignored;
        };
        if c.is_whitespace() || c.is_control() {
            return EventResponse::Ignored;
        }
        self.type_ahead
            .push(c, iron_engine_core::time::Instant::now());
        let items = &self.items;
        match self.type_ahead.find(
            items.len(),
            self.focus_index,
            |i| items.get(i).map_or("", |item| item.headline.as_str()),
            |i| items.get(i).is_some_and(|item| item.disabled),
        ) {
            Some(i) => {
                self.focus_index = i;
                EventResponse::Consumed
            }
            None => EventResponse::Handled,
        }
    }

    fn activate(&mut self, index: usize) -> EventResponse {
        if self.items.get(index).is_none_or(|i| i.disabled) {
            return EventResponse::Ignored;
        }
        crate::widget_kit::feedback::tap();
        self.focus_index = index;
        let changed = match self.selection {
            ListSelection::None => false,
            ListSelection::Single if self.is_selected(index) => false,
            ListSelection::Single => {
                self.selected.iter_mut().for_each(|s| *s = false);
                if let Some(s) = self.selected.get_mut(index) {
                    *s = true;
                }
                true
            }
            ListSelection::Multi => {
                if let Some(s) = self.selected.get_mut(index) {
                    *s = !*s;
                }
                true
            }
        };
        if let Some(cb) = &self.on_click {
            cb(index);
        }
        if changed {
            let selected = self.selected_indices();
            if let Some(bind) = &self.selected_bind {
                bind.write(selected.clone());
            }
            if let Some(cb) = &self.on_change {
                cb(&selected);
            }
        }
        EventResponse::Consumed
    }

    fn text_start(&self, item: &ListItem, r: LayoutRect) -> f32 {
        let lm = self.metrics.components().list_item;
        r.x + lm.padding
            + match item.leading {
                ListLeading::None => 0.0,
                ListLeading::Icon(_) => ICON as f32 + lm.slot_gap,
                ListLeading::Avatar(_) => lm.avatar + lm.slot_gap,
            }
    }

    fn trailing_width(&self, item: &ListItem) -> f32 {
        let gap = self.metrics.components().list_item.slot_gap;
        match &item.trailing {
            ListTrailing::None => 0.0,
            ListTrailing::Icon(_) => ICON as f32 + gap,
            ListTrailing::Text(t) => {
                styled_text_width(t, &self.metrics.type_style(TypeRole::LabelSmall)) + gap
            }
        }
    }

    fn leading_rect(&self, item: &ListItem, r: LayoutRect) -> Option<LayoutRect> {
        let size = match item.leading {
            ListLeading::None => return None,
            ListLeading::Icon(_) => ICON as f32,
            ListLeading::Avatar(_) => self.metrics.components().list_item.avatar,
        };
        // Three-line items align the slot to the top, the others center it.
        let y = if item.line_count() == 3 {
            r.y + 12.0
        } else {
            r.y + (r.height - size) * 0.5
        };
        Some(LayoutRect::new(
            r.x + self.metrics.components().list_item.padding,
            y,
            size,
            size,
        ))
    }
}

impl Widget for Md3List {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained);

    // The paint is retained (it was repainted every frame). Of the
    // public fields, `name` is only read by the accessibility tree and
    // `selection` only by the selection logic and the accessibility tree;
    // what is drawn (the items and their state) is private and marked.
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.rtl = ctx.is_rtl();
        if let Some(reduced) = engine.reduced_motion {
            self.rows.set_reduced_motion(reduced);
            self.ripple.set_reduced_motion(reduced);
        }
        if self.rows.sync(StyleSlot::ListRow, &self.style, ctx) | self.ripple.sync(ctx, &self.style)
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let height: f32 = self.items.iter().map(|i| self.item_height(i)).sum();
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.flex_shrink = 0.0;
        // The items never change after construction and the height (all the
        // layout reads) is part of `style`.
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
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
        let s = theme.scheme();
        for (i, item, r) in self.rows_in(rect, clip) {
            let (container, content, _) = self.colors(s, &theme.state_layers(), i);
            let opacity = InteractionFlags {
                hovered: self.hovered == Some(i),
                pressed: self.pressed == Some(i),
                focused: self.focused && self.focus_index == i,
            }
            .opacity_with(item.disabled, &theme.state_layers());
            // The selected row has the corner the focus ring uses (`Medium`).
            let radius = if self.is_selected(i) {
                crate::widget_kit::style::corners(
                    theme,
                    md3_design::tokens::CornerRole::Medium,
                    r.height,
                )[0]
            } else {
                0.0
            };
            let mix = self.row_mix(theme, i, r.height);
            // The press wave rides in the row's primitive, or is one of its
            // own on a row that paints nothing else.
            let rippling = self.ripple.item() == Some(i);
            if mix.is_empty() {
                if container.a() > 0 || opacity > 0.0 {
                    let mut p = shape(r, clip, [radius; 4], container, Argb::TRANSPARENT, 0.0);
                    p.state_color = state_layer(content, opacity);
                    let wave = self.ripple.paint(theme, i, &mut p, r, content);
                    out.push(p);
                    out.extend(wave);
                } else if rippling {
                    out.extend(self.ripple.overlay(theme, i, r, [radius; 4], clip, content));
                }
            } else {
                // The row's own container with what the state changes.
                let mut look = theme.slot(StyleSlot::ListRow, r.height);
                look.fill = container;
                look.border = None;
                let own = look.radii;
                mix.apply(&mut look);
                let radii = if look.radii == own {
                    [radius; 4]
                } else {
                    look.radii.to_array()
                };
                let (border, width) = look.border.unwrap_or((Argb::TRANSPARENT, 0.0));
                let opacity = mix.layer_opacity(opacity);
                let tint = mix.layer_color(mix.content(content));
                if look.fill.a() > 0 || opacity > 0.0 || (border.a() > 0 && width > 0.0) {
                    let mut p = shape(r, clip, radii, look.fill, border, width);
                    p.state_color = state_layer(tint, opacity);
                    let wave = self.ripple.paint(theme, i, &mut p, r, tint);
                    out.push(p);
                    out.extend(wave);
                } else if rippling {
                    out.extend(self.ripple.overlay(theme, i, r, radii, clip, tint));
                }
            }
            if let (ListLeading::Avatar(_), Some(a)) = (&item.leading, self.leading_rect(item, r)) {
                let fill = if item.disabled {
                    with_opacity(s.on_surface, DISABLED_AVATAR_OPACITY)
                } else {
                    s.primary_container
                };
                out.push(shape(
                    a,
                    clip,
                    [self.metrics.components().list_item.avatar * 0.5; 4],
                    fill,
                    Argb::TRANSPARENT,
                    0.0,
                ));
            }
        }
        // Boxes behind the search matches.
        if self.search.is_some() {
            let (background, _) = search_highlight::mark_colors(theme);
            for (i, item, r) in self.rows_in(rect, clip) {
                let (_, headline_color, support_color) = self.colors(s, &theme.state_layers(), i);
                let mix = self.row_mix(theme, i, r.height);
                let (headline_color, support_color) =
                    (mix.content(headline_color), mix.content(support_color));
                for (line, marks) in self.item_lines(item, r, clip, headline_color, support_color) {
                    line.push_boxes(out, &marks, background);
                }
            }
        }
        for d in self.dividers_of(self.rows_in(rect, clip)) {
            // style-variant: a list divider is a hairline in the outline-variant role
            out.push(shape(
                d,
                clip,
                [0.0; 4],
                s.outline_variant,
                Argb::TRANSPARENT,
                0.0,
            ));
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
        let m = self.metrics;
        // M3 lists: overline and trailing text label-small, headline
        // body-large, supporting text body-medium (`item_lines`), avatar
        // letter title-medium.
        let small = m.type_style(TypeRole::LabelSmall);
        let avatar = m.type_style(TypeRole::TitleMedium);
        for (i, item, r) in self.rows_in(rect, clip) {
            let (_, headline_color, support_color) = self.colors(s, &theme.state_layers(), i);
            let mix = self.row_mix(theme, i, r.height);
            let (headline_color, support_color) =
                (mix.content(headline_color), mix.content(support_color));
            let c = clip.intersect(r);
            if let Some(a) = self.leading_rect(item, r) {
                match &item.leading {
                    ListLeading::Icon(icon) => out.push(TextDrawCommand::icon(
                        icon,
                        a.x,
                        a.y,
                        ICON,
                        support_color.to_linear_f32_rgba(),
                        c.to_array(),
                    )),
                    ListLeading::Avatar(text) => {
                        let color = if item.disabled {
                            support_color
                        } else {
                            s.on_primary_container
                        };
                        let w = styled_text_width(text, &avatar);
                        out.push(TextDrawCommand::styled(
                            text.clone(),
                            a.x + (a.width - w) * 0.5,
                            avatar.centered_baseline(a.y, a.height),
                            &avatar,
                            color.to_linear_f32_rgba(),
                            c.to_array(),
                        ));
                    }
                    ListLeading::None => {}
                }
            }
            // Overline, headline and supporting lines; Search matches
            // of the headline and supporting text as runs of their own.
            let (_, marked) = search_highlight::mark_colors(theme);
            for (line, marks) in self.item_lines(item, r, clip, headline_color, support_color) {
                line.push_text(out, &marks, marked);
            }
            let right = r.x + r.width - self.metrics.components().list_item.padding;
            match &item.trailing {
                ListTrailing::Icon(icon) => out.push(TextDrawCommand::icon(
                    icon,
                    right - ICON as f32,
                    r.y + (r.height - ICON as f32) * 0.5,
                    ICON,
                    support_color.to_linear_f32_rgba(),
                    c.to_array(),
                )),
                ListTrailing::Text(t) => {
                    let w = styled_text_width(t, &small);
                    out.push(TextDrawCommand::styled(
                        t.clone(),
                        right - w,
                        small.centered_baseline(r.y, r.height),
                        &small,
                        support_color.to_linear_f32_rgba(),
                        c.to_array(),
                    ));
                }
                ListTrailing::None => {}
            }
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let hit = self
            .index_at(rect, event.client_x, event.client_y)
            .filter(|i| self.items.get(*i).is_some_and(|item| !item.disabled));
        // A click activates the row the press began on, and only when
        // it is released there (a press on A dragged to B activates nothing).
        // A click with no press before it (synthetic) takes the row under it.
        let clicked = match event.kind {
            DomEventKind::PointerDown { .. } => {
                self.press_row = Some(hit);
                None
            }
            DomEventKind::Click => match self.press_row.take() {
                Some(pressed) => pressed.filter(|row| hit == Some(*row)),
                None => hit,
            },
            DomEventKind::PointerCancel | DomEventKind::Blur => {
                self.press_row = None;
                None
            }
            _ => None,
        };
        let item = match self.ripple.target(event, false) {
            RippleTarget::None => None,
            RippleTarget::Pointed => hit,
            RippleTarget::Focused => Some(self.focus_index)
                .filter(|i| self.items.get(*i).is_some_and(|item| !item.disabled)),
        }
        .and_then(|i| Some((i, *self.item_rects(rect).get(i)?)));
        if self.ripple.track(event, item) {
            self.retained.mark(Dirty::PAINT);
        }
        // Every handled event changes what the list paints (focus, hover,
        // press, selection); the layout never changes after construction.
        let response = match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, hit);
                if previous != hit {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered.take().is_some() {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if hit.is_some() => {
                self.pressed = hit;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                self.pressed = None;
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::Click => match clicked {
                Some(i) => self.activate(i),
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                match self.item_ids.iter().position(|id| *id == target) {
                    Some(i) if activate => self.activate(i),
                    Some(i) if self.items.get(i).is_some_and(|item| !item.disabled) => {
                        self.focus_index = i;
                        EventResponse::Handled
                    }
                    _ => EventResponse::Ignored,
                }
            }
            _ if is_activation_key(event) => self.activate(self.focus_index),
            // A held Enter or Space activates once.
            _ if is_activation_repeat(event) => EventResponse::Consumed,
            _ if self.items.is_empty() => EventResponse::Ignored,
            DomEventKind::TextInput(ref text) if self.focused => self.type_ahead(text),
            _ => match key_code(event).and_then(KeyCode::from_vk) {
                Some(key) if self.roving_key(key) => EventResponse::Consumed,
                _ => EventResponse::Ignored,
            },
        };
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        response
    }

    fn is_focusable(&self) -> bool {
        self.items.iter().any(|i| !i.disabled)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The focused item's state layer uses the same 12 dp radius as `render`
        // when the item is selected, and is square otherwise.
        match self.item_rects(rect).get(self.focus_index) {
            Some(&r) => {
                let selected = self
                    .selected
                    .get(self.focus_index)
                    .copied()
                    .unwrap_or(false);
                iron_engine_core::core::widget::FocusRing::role(
                    theme,
                    r,
                    if selected {
                        md3_design::tokens::CornerRole::Medium
                    } else {
                        md3_design::tokens::CornerRole::None
                    },
                    md3_design::shape::CornerSides::All,
                )
            }
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.selected_bind.as_ref(), &wake);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let bound = self
            .selected_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take);
        if let Some(indices) = &bound {
            self.apply_bound_indices(indices);
        }
        let hot = self.rows.is_styled().then(|| self.hot_row()).flatten();
        let fading = self.rows.tick(|| hot, dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let wave = self.ripple.tick(dt);
        if wave.repaint {
            self.retained.mark(Dirty::PAINT);
        }
        bound.is_some() || fading || wave.more
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.rows.set_reduced_motion(reduced);
        self.ripple.set_reduced_motion(reduced);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let role = match self.selection {
            ListSelection::None => AccessibilityRole::List,
            _ => AccessibilityRole::ListBox,
        };
        let mut node = AccessibleNode::new(self.id, role, rect)
            .with_label(self.name.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused)
            .with_multiselectable(self.selection == ListSelection::Multi);
        node.active_descendant = self.item_ids.get(self.focus_index).copied();
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let role = match self.selection {
            ListSelection::None => AccessibilityRole::ListItem,
            _ => AccessibilityRole::ListBoxOption,
        };
        self.item_rects(rect)
            .into_iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let item = self.items.get(i)?;
                let id = self.item_ids.get(i).copied()?;
                let mut node = AccessibleNode::new(id, role, r)
                    .with_position(i + 1, self.items.len())
                    .with_label(item.headline.clone())
                    .with_description(item.supporting.clone())
                    .with_focusable(!item.disabled)
                    .with_disabled(item.disabled)
                    // With a click handler the item takes the
                    // reader's activate action.
                    .with_activatable(self.on_click.is_some());
                if self.selection != ListSelection::None {
                    node = node.with_selected(self.is_selected(i));
                }
                Some(node)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg_attr(feature = "inspector", track_caller)]
    fn list(dividers: ListDividers) -> Md3List {
        Md3List::new(
            "L",
            vec![
                ListItem::new("A").with_leading(ListLeading::Icon("star")),
                ListItem::new("B"),
                ListItem::new("C"),
            ],
        )
        .with_dividers(dividers)
    }

    fn rect() -> LayoutRect {
        LayoutRect::new(0.0, 0.0, 300.0, 400.0)
    }

    fn divider_count(l: &Md3List) -> usize {
        let theme = ThemeManager::default();
        let want = theme.scheme().outline_variant.to_linear_f32_rgba();
        let mut out = Vec::new();
        l.render(rect(), rect(), &theme, &mut out);
        out.iter()
            .filter(|p| p.bg_color == want && (p.bounds[3] - 1.0).abs() < 1e-3)
            .count()
    }

    #[test]
    fn dividers_default_none_paints_nothing() {
        let l = Md3List::new("L", vec![ListItem::new("A"), ListItem::new("B")]);
        assert_eq!(l.dividers(), ListDividers::None);
        assert_eq!(divider_count(&l), 0);
        assert!(l.divider_rects(rect()).is_empty());
    }

    #[test]
    fn full_dividers_between_items() {
        let l = list(ListDividers::Full);
        assert_eq!(divider_count(&l), 2);
        let d = l.divider_rects(rect());
        assert_eq!(d.len(), 2);
        assert!(
            (d[0].y - (md3_design::ComponentMetrics::MATERIAL3.list_item.one_line - 1.0)).abs()
                < 1e-3
        );
        assert!((d[0].width - 300.0).abs() < 1e-3);
    }

    #[test]
    fn inset_dividers_align_to_text_start_and_mirror_in_rtl() {
        let mut l = list(ListDividers::Inset);
        let d = l.divider_rects(rect());
        // Item 0 has an icon: text starts at 16 + 24 + 16.
        assert!((d[0].x - 56.0).abs() < 1e-3);
        assert!((d[1].x - md3_design::ComponentMetrics::MATERIAL3.list_item.padding).abs() < 1e-3);
        l.rtl = true;
        let d = l.divider_rects(rect());
        assert!(d[0].x.abs() < 1e-3);
        assert!((d[0].width - 244.0).abs() < 1e-3);
    }

    #[test]
    fn set_dividers_changes_mode() {
        let mut l = list(ListDividers::None);
        l.set_dividers(ListDividers::Full);
        assert_eq!(divider_count(&l), 2);
    }

    #[test]
    fn bound_indices_follow_the_signal_and_a_user_change_writes_them() {
        let chosen = iron_engine_core::core::graph::Signal::new(vec![1_usize]);
        let mut l = list(ListDividers::None)
            .with_selection(ListSelection::Multi)
            .with_selected_indices(chosen);
        assert_eq!(l.selected_indices(), vec![1], "the initial value");
        chosen.set(vec![0, 2]);
        l.tick(0.016);
        assert_eq!(
            l.selected_indices(),
            vec![0, 2],
            "the signal moves the list"
        );
        l.activate(1);
        assert_eq!(l.selected_indices(), vec![0, 1, 2]);
        assert_eq!(chosen.get(), vec![0, 1, 2], "two-way");
        // A programmatic change does not write the signal.
        assert_eq!(l.set_selected_indices(&[2]), Ok(()));
        assert_eq!(chosen.get(), vec![0, 1, 2]);
    }

    /// Each step of a scroll draws the rows in the view and no other, and the
    /// screen reader still finds all of them.
    #[test]
    fn a_long_list_draws_only_the_rows_in_the_view() {
        let rows = (0..200).map(|i| ListItem::new(format!("Row {i}")));
        let list = Md3List::new("L", rows.collect()).with_dividers(ListDividers::Full);
        let theme = ThemeManager::default();
        let height = 200.0 * md3_design::ComponentMetrics::MATERIAL3.list_item.one_line;
        let view = LayoutRect::new(0.0, 0.0, 300.0, 560.0);
        let mut seen = std::collections::BTreeSet::new();
        let mut scroll = 0.0;
        while scroll <= height - view.height {
            let rect = LayoutRect::new(0.0, -scroll, 300.0, height);
            let (mut text, mut shapes) = (Vec::new(), Vec::new());
            list.render_text(rect, view, &theme, &mut text);
            list.render(rect, view, &theme, &mut shapes);
            assert!(text.len() <= 11 && shapes.len() <= 11, "{}", text.len());
            assert!(text.iter().all(|t| t.clip_bounds[3] > 0.0));
            seen.extend(text.iter().map(|t| t.text.to_string()));
            scroll += 100.0;
        }
        assert_eq!(seen.len(), 200);
        let whole = LayoutRect::new(0.0, 0.0, 300.0, height);
        assert_eq!(list.virtual_accessibility_nodes(whole).len(), 200);
        let dividers = list.divider_rects(LayoutRect::new(0.0, 0.0, 300.0, 100.0));
        assert_eq!(dividers.len(), 199, "asked for, they are all there");
        // Asked for what it builds, not what shows, the list draws every row.
        iron_engine_core::core::widget::set_paint_culling(false);
        let mut text = Vec::new();
        list.render_text(whole, view, &theme, &mut text);
        iron_engine_core::core::widget::set_paint_culling(true);
        assert_eq!(text.len(), 200);
    }

    #[test]
    fn dividers_do_not_change_accessibility() {
        let a = list(ListDividers::None).virtual_accessibility_nodes(rect());
        let b = list(ListDividers::Full).virtual_accessibility_nodes(rect());
        assert_eq!(a.len(), b.len());
    }
}
