use iron_engine_core::layout::engine::LayoutBoxes;
use std::ops::Range;
use std::rc::Rc;

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleHasPopup, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::anchored::{AnchorSide, Anchored};
use iron_engine_core::core::keyboard::{vk, TypeAhead};
use iron_engine_core::layout::NodeId;

use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::TextLayout;

use crate::popup_host::{PopupContent, PopupHost};

/// Height of the closed select (its header). Composes with everything
/// else of the select and may gain other values without breaking users
/// (`#[non_exhaustive]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum SelectDensity {
    /// Material 3 field height (56 dp).
    #[default]
    Standard,
    /// 40 dp, the height of the buttons and icon buttons beside it in a
    /// toolbar. The open list keeps its rows.
    Compact,
}

impl SelectDensity {
    /// Base height of the header and its vertical padding, in dp.
    fn header_base(self) -> (f32, f32) {
        match self {
            Self::Standard => (56.0, 18.0),
            Self::Compact => (40.0, 8.0),
        }
    }
}

/// One option of an [`Md3Select`]: the label it shows, and optionally a
/// value for the app, a supporting line, a leading icon and a disabled
/// state.
///
/// A plain string converts into an option with that label:
/// ```
/// use iron_controls::inputs::SelectOption;
///
/// let plain: SelectOption = "Lisbon".into();
/// assert_eq!(plain.value(), "Lisbon");
/// let rich = SelectOption::new("Porto")
///     .with_value("opo")
///     .with_supporting("North")
///     .with_disabled(true);
/// assert_eq!(rich.value(), "opo");
/// assert!(rich.disabled);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectOption {
    /// The text of the row and of the header when selected.
    pub label: String,
    /// The value the app keeps for this option; `None` reads the label.
    pub value: Option<String>,
    /// A second, smaller line under the label.
    pub supporting: Option<String>,
    /// Leading icon: a Material Symbol name, as in [`Md3MenuItem`](crate::menus::menu::Md3MenuItem).
    pub leading_icon: Option<String>,
    /// A disabled option is painted disabled, skipped by the keyboard and
    /// not chosen by a click.
    pub disabled: bool,
}

impl SelectOption {
    /// An enabled option with `label` and nothing else.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }

    /// Sets the value the app keeps for this option.
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Sets the supporting line painted under the label.
    pub fn with_supporting(mut self, text: impl Into<String>) -> Self {
        self.supporting = Some(text.into());
        self
    }

    /// Sets the leading icon (a Material Symbol name, 24 dp).
    pub fn with_leading_icon(mut self, symbol: impl Into<String>) -> Self {
        self.leading_icon = Some(symbol.into());
        self
    }

    /// Sets whether the option is disabled.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The value of the option: [`value`](Self::value) when set, else the label.
    pub fn value(&self) -> &str {
        self.value.as_deref().unwrap_or(&self.label)
    }
}

impl From<&str> for SelectOption {
    fn from(label: &str) -> Self {
        Self::new(label)
    }
}

impl From<String> for SelectOption {
    fn from(label: String) -> Self {
        Self::new(label)
    }
}

impl From<&String> for SelectOption {
    fn from(label: &String) -> Self {
        Self::new(label.clone())
    }
}

/// One entry of the list of an [`Md3Select`]: an option, a section header
/// or a divider.
///
/// Indices of the select (selection, highlight, `on_change`) count the
/// options only: sections and dividers do not take an index.
/// ```
/// use iron_controls::inputs::{Md3Select, SelectItem, SelectOption};
///
/// let s = Md3Select::new(
///     "Format",
///     [
///         SelectItem::section("Video"),
///         "MP4".into(),
///         "WebM".into(),
///         SelectItem::Divider,
///         SelectItem::section("Audio"),
///         SelectOption::new("WAV").into(),
///     ],
/// );
/// assert_eq!(s.options().len(), 3);
/// assert_eq!(s.items().len(), 6);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectItem {
    /// A choosable option.
    Option(SelectOption),
    /// A header over the options that follow it; not focusable.
    Section(String),
    /// A line between two groups of options.
    Divider,
}

impl SelectItem {
    /// A section header with `title`.
    pub fn section(title: impl Into<String>) -> Self {
        Self::Section(title.into())
    }
}

impl From<SelectOption> for SelectItem {
    fn from(option: SelectOption) -> Self {
        Self::Option(option)
    }
}

impl From<&str> for SelectItem {
    fn from(label: &str) -> Self {
        Self::Option(label.into())
    }
}

impl From<String> for SelectItem {
    fn from(label: String) -> Self {
        Self::Option(label.into())
    }
}

impl From<&String> for SelectItem {
    fn from(label: &String) -> Self {
        Self::Option(label.into())
    }
}

/// An entry of the model: options by their index in `options`.
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Option(usize),
    /// A section: its title and its position among the sections.
    Section(String, usize),
    Divider,
}

/// The items of a select, kept as the options and the order of the entries.
#[derive(Debug, Default, PartialEq)]
struct SelectModel {
    options: Vec<SelectOption>,
    entries: Vec<Entry>,
    sections: usize,
}

impl SelectModel {
    fn new<I: Into<SelectItem>>(items: impl IntoIterator<Item = I>) -> Self {
        let mut model = Self::default();
        for item in items {
            match item.into() {
                SelectItem::Option(option) => {
                    model.entries.push(Entry::Option(model.options.len()));
                    model.options.push(option);
                }
                SelectItem::Section(title) => {
                    model.entries.push(Entry::Section(title, model.sections));
                    model.sections += 1;
                }
                SelectItem::Divider => model.entries.push(Entry::Divider),
            }
        }
        model
    }

    fn items(&self) -> Vec<SelectItem> {
        self.entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Option(i) => self.options.get(*i).cloned().map(SelectItem::Option),
                Entry::Section(title, _) => Some(SelectItem::Section(title.clone())),
                Entry::Divider => Some(SelectItem::Divider),
            })
            .collect()
    }

    fn enabled(&self, index: usize) -> bool {
        self.options.get(index).is_some_and(|o| !o.disabled)
    }

    fn label(&self, index: usize) -> &str {
        self.options.get(index).map_or("", |o| o.label.as_str())
    }
}

/// A row the open list shows.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Row {
    /// Option `index`, the `rank`-th option shown, under the section
    /// header at row `section` (none before the first section and while
    /// filtering).
    Option {
        index: usize,
        rank: usize,
        section: Option<usize>,
    },
    /// Section at entry `entry`.
    Section {
        entry: usize,
        ordinal: usize,
    },
    Divider,
    /// The filter matches nothing.
    Empty,
}

/// Marker of an option hidden by the filter in `SelectList::row_of`.
const HIDDEN: usize = usize::MAX;

/// Callback of a selection change: the selected option indices.
type SelectionCallback = Rc<dyn Fn(&[usize])>;

use crate::widget_kit::index_selection::SelectIndexError;

/// Select menu integrated with the Top Layer.
///
/// ComboBox role that, when open, owns and controls a `ListBox` (the APG
/// combobox and listbox pattern): the virtual `ListBoxOption`s sit inside
/// it, inside a `Group` per section; the arrow keys only move the highlight
/// (`highlighted_index`) over the enabled options, Enter/Space or a click
/// confirm (calling `on_change`), and Esc closes without changing the
/// selection.
///
/// The list holds [`SelectItem`]s: options, section headers and dividers.
/// Every index of the select counts the options only. With
/// [`with_multiple`](Self::with_multiple) the options toggle and the list
/// stays open; with [`with_filter`](Self::with_filter) a search field at the
/// top of the list narrows the options; without it, typing jumps to the next
/// option starting with the typed text.
pub struct Md3Select {
    metrics: UiMetrics,
    /// The layout direction of the last layout (in RTL the arrow is
    /// at the left and the texts start at the right).
    rtl: bool,
    // What the select draws is private, read through getters and
    // changed through setters that mark: layout and paint are retained by
    // marks alone.
    disabled: bool,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: crate::widget_kit::autofocus::Autofocus,
    /// Widget identifier.
    pub id: WidgetId,
    label: String,
    /// Anchor of the option list (the list holds the items, the selection,
    /// the highlight and the open state).
    host: PopupHost<SelectAnchor, SelectList>,
    /// Called with the selected indices after a user commit (not on
    /// programmatic changes).
    on_change: Option<SelectionCallback>,
    /// The single selection's source, written back on a user commit.
    selected_bind: Option<Bind<Option<usize>>>,
    /// The multiple selection's source, written back on a user commit.
    indices_bind: Option<Bind<Vec<usize>>>,
    /// Accessible description of the combobox.
    accessible_description: Option<String>,
    /// Accessible name read instead of the visible label (IMM-V6: a mixer
    /// column shows "Insert 1" and is named "Insert 1 of the Music track").
    accessible_label: Option<String>,
    is_focused: bool,
    option_ids: Vec<WidgetId>,
    section_ids: Vec<WidgetId>,
    /// Ids of the list container and the "no results" row.
    listbox_id: WidgetId,
    empty_id: WidgetId,
    strings: &'static UiStrings,
    /// Search text whose matches are marked in the label.
    search: Option<iron_engine_core::core::graph::Signal<String>>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    /// Header height ([`with_density`](Self::with_density)).
    density: SelectDensity,
    /// Explicit changes over the theme's `Select` and `SelectList` slots.
    style: crate::widget_kit::style::StyleOverride,
    /// Change between the styles of two interaction states of the header.
    fade: crate::widget_kit::state_fade::StateFade,
    /// The pointer is over the header.
    hovered: bool,
    retained: Retained,
    /// The interaction events reported to the app (hover and focus) and the
    /// signals they are published to.
    interaction: crate::widget_kit::interaction_events::InteractionEvents,
    /// The error, the required flag and the supporting text.
    status: crate::widget_kit::field_status::FieldStatus,
}

impl std::fmt::Debug for Md3Select {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Select")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("selected_indices", &self.selected_indices())
            .field("highlighted_index", &self.highlighted_index())
            .field("options", &self.options())
            .field("multiple", &self.is_multiple())
            .field("filter", &self.has_filter())
            .field("is_open", &self.is_open())
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Clone for Md3Select {
    fn clone(&self) -> Self {
        let mut host = PopupHost::new(self.host.anchor().clone(), self.host.popup().clone());
        host.set_focused(self.is_focused);
        Self {
            metrics: self.metrics,
            rtl: self.rtl,
            disabled: self.disabled,
            autofocus: self.autofocus,
            id: self.id,
            label: self.label.clone(),
            host,
            on_change: self.on_change.clone(),
            selected_bind: self.selected_bind.clone(),
            indices_bind: self.indices_bind.clone(),
            accessible_description: self.accessible_description.clone(),
            accessible_label: self.accessible_label.clone(),
            is_focused: self.is_focused,
            option_ids: self.option_ids.clone(),
            section_ids: self.section_ids.clone(),
            listbox_id: self.listbox_id,
            empty_id: self.empty_id,
            strings: self.strings,
            search: self.search,
            label_bind: self.label_bind.clone(),
            density: self.density,
            style: self.style,
            fade: self.fade.clone(),
            hovered: self.hovered,
            retained: Retained::new(),
            interaction: self.interaction.clone(),
            status: self.status.clone(),
        }
    }
}

impl PartialEq for Md3Select {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.disabled == other.disabled
            && self.label == other.label
            && self.selected_indices() == other.selected_indices()
            && *self.host.popup().model == *other.host.popup().model
            && self.is_multiple() == other.is_multiple()
            && self.has_filter() == other.has_filter()
            && self.is_open() == other.is_open()
            && self.highlighted_index() == other.highlighted_index()
            && self.is_focused == other.is_focused
            && self.density == other.density
            && self.accessible_label == other.accessible_label
            && self.style == other.style
            && self.status == other.status
    }
}

/// The anchor of the list for the [`PopupHost`]: the select draws its own
/// header, so this one only carries the identity the host reads.
#[derive(Debug, Clone)]
struct SelectAnchor {
    id: WidgetId,
    /// The accessible name, which the host names the select by when an app
    /// rebuilds it open under another id.
    label: String,
}

impl Widget for SelectAnchor {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::ComboBox, rect)
                .with_label(self.label.clone()),
        )
    }
    fn layout(&mut self, engine: &mut LayoutEngine, _ctx: &CssContext) -> NodeId {
        engine.fallback_leaf_node()
    }
    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}

/// The open list: a floating surface on the overlay layer placed by the
/// [`PopupHost`] like a menu. It opens below the header and above it when
/// there is more room there; when neither side holds every row it takes
/// the side with more room and scrolls. With the filter on, a search field
/// stays at its top while the rows scroll under it.
///
/// Each option is measured (its label wrapped) once per change of the
/// items, the width or what sizes a row (metrics, multiple mode): a new
/// filter text only adds up the heights already measured. Painting, hit
/// testing and the accessible options only visit the rows that show in the
/// scrolled window.
#[derive(Debug, Clone)]
struct SelectList {
    open: bool,
    model: Rc<SelectModel>,
    multiple: bool,
    filter: bool,
    /// Text typed in the filter field.
    query: String,
    /// The rows shown for the current filter.
    rows: Rc<Vec<Row>>,
    /// Row of each option (`HIDDEN` when the filter hides it).
    row_of: Rc<Vec<usize>>,
    /// Number of options shown.
    shown: usize,
    /// Selected option indices, sorted and without repeats. An index with no
    /// option yet waits for one (see `Md3Select::set_options`).
    selected: Vec<usize>,
    highlighted: Option<usize>,
    /// The highlight must be brought into view at the next placement.
    follow: bool,
    /// Distance, in dp, the rows are scrolled up.
    scroll: f32,
    /// Placed rectangle of the list (filter field and rows).
    rect: LayoutRect,
    /// Top of each row inside the content, and the content height.
    tops: Vec<f32>,
    content: f32,
    /// Width (bits) and generation the tops were measured for.
    measured: Option<(u32, u64)>,
    /// Changes whenever the rows or what sizes them change.
    generation: u64,
    /// Changes whenever what sizes a row changes (items, metrics, mode);
    /// a new filter text does not change it.
    sizing: u64,
    /// Height of each option row (NaN: not measured yet), valid for the
    /// width (bits) and `sizing` of `heights_key`.
    option_heights: Vec<f32>,
    heights_key: Option<(u32, u64)>,
    /// Options measured (labels wrapped) since the list was made.
    #[cfg(test)]
    wraps: usize,
    /// The result count last announced while filtering.
    announced: Option<usize>,
    metrics: UiMetrics,
    density: SelectDensity,
    rtl: bool,
    strings: &'static UiStrings,
    style: crate::widget_kit::style::StyleOverride,
    /// The option under the pointer, read only by the style of the hovered
    /// state.
    hover: Option<usize>,
    /// Change between the styles of two interaction states of the rows (the
    /// theme's `MenuItem` slot), keyed by option index.
    rows_fade: crate::menus::menu_cascade::RowFade<usize>,
    /// Option confirmed by a click or Enter, read by the owner.
    chosen: Option<usize>,
    /// Characters typed without the filter, to jump to an option.
    type_ahead: TypeAhead,
    surfaces: crate::widget_kit::glass_chrome::SurfaceMarks,
}

impl SelectList {
    fn new(model: SelectModel) -> Self {
        let mut list = Self {
            open: false,
            model: Rc::new(model),
            multiple: false,
            filter: false,
            query: String::new(),
            rows: Rc::default(),
            row_of: Rc::default(),
            shown: 0,
            selected: Vec::new(),
            highlighted: None,
            follow: false,
            scroll: 0.0,
            rect: LayoutRect::default(),
            tops: Vec::new(),
            content: 0.0,
            measured: None,
            generation: 0,
            sizing: 0,
            option_heights: Vec::new(),
            heights_key: None,
            #[cfg(test)]
            wraps: 0,
            announced: None,
            metrics: Default::default(),
            density: SelectDensity::Standard,
            rtl: false,
            strings: UiStrings::of(Locale::default()),
            style: crate::widget_kit::style::StyleOverride::NONE,
            hover: None,
            rows_fade: Default::default(),
            chosen: None,
            type_ahead: TypeAhead::default(),
            surfaces: Default::default(),
        };
        list.rebuild_rows();
        list
    }

    /// The rows for the current items and filter text: every entry without
    /// a query; with one, only the options whose label holds it (no sections
    /// or dividers), or one "no results" row.
    fn rebuild_rows(&mut self) {
        let model = &self.model;
        let mut rows = Vec::with_capacity(model.entries.len());
        let mut row_of = vec![HIDDEN; model.options.len()];
        let mut rank = 0;
        let query = self.query.trim();
        if query.is_empty() {
            // The section the options belong to: from its header to the
            // next header or divider.
            let mut section = None;
            for (entry, item) in model.entries.iter().enumerate() {
                match item {
                    Entry::Option(index) => {
                        if let Some(slot) = row_of.get_mut(*index) {
                            *slot = rows.len();
                        }
                        rows.push(Row::Option {
                            index: *index,
                            rank,
                            section,
                        });
                        rank += 1;
                    }
                    Entry::Section(_, ordinal) => {
                        section = Some(rows.len());
                        rows.push(Row::Section {
                            entry,
                            ordinal: *ordinal,
                        });
                    }
                    Entry::Divider => {
                        section = None;
                        rows.push(Row::Divider);
                    }
                }
            }
        } else {
            for (index, option) in model.options.iter().enumerate() {
                if crate::autocomplete::match_range(&option.label, query).is_some() {
                    if let Some(slot) = row_of.get_mut(index) {
                        *slot = rows.len();
                    }
                    rows.push(Row::Option {
                        index,
                        rank,
                        section: None,
                    });
                    rank += 1;
                }
            }
            if rank == 0 {
                rows.push(Row::Empty);
            }
        }
        self.rows = Rc::new(rows);
        self.row_of = Rc::new(row_of);
        self.shown = rank;
        self.hover = None;
        // New rows, same sizes: the tops are added up again from the
        // measured option heights.
        self.generation = self.generation.wrapping_add(1);
    }

    /// What sizes a row changed: every option must be measured again.
    fn invalidate(&mut self) {
        self.sizing = self.sizing.wrapping_add(1);
        self.generation = self.generation.wrapping_add(1);
    }

    /// Replaces the items: new rows, every option measured again.
    fn set_model(&mut self, model: SelectModel) {
        self.model = Rc::new(model);
        self.rebuild_rows();
        self.invalidate();
    }

    /// The filter text changed: new rows, the highlight on the first
    /// enabled match, the list back at its top.
    fn query_changed(&mut self) {
        self.rebuild_rows();
        self.highlighted = self.first_enabled();
        self.scroll = 0.0;
        self.follow = true;
        self.announce_results();
    }

    /// Announces, politely, how many options the filter shows, when that
    /// count changed since the last announcement of this opening: the
    /// keyboard focus stays on the combobox, so the reader would not hear
    /// the list change otherwise.
    fn announce_results(&mut self) {
        let count = self.shown;
        if self.announced == Some(count) {
            return;
        }
        self.announced = Some(count);
        let text = match count {
            0 => self.strings.autocomplete_no_results.to_owned(),
            1 => self.strings.autocomplete_results_one.to_owned(),
            n => fill(self.strings.autocomplete_results_other, &[&n.to_string()]),
        };
        announce(text, AccessibleLive::Polite);
    }

    fn is_selected(&self, index: usize) -> bool {
        self.selected.binary_search(&index).is_ok()
    }

    /// The selected options that exist, the first one only in single mode.
    fn valid_selection(&self) -> Vec<usize> {
        let len = self.model.options.len();
        let valid = self.selected.iter().copied().filter(|i| *i < len);
        if self.multiple {
            valid.collect()
        } else {
            valid.take(1).collect()
        }
    }

    /// The row option `index` is shown in, if any.
    fn option_row(&self, index: usize) -> Option<usize> {
        self.row_of.get(index).copied().filter(|r| *r != HIDDEN)
    }

    /// The option of row `row` when the keyboard can land on it.
    fn navigable(&self, row: usize) -> Option<usize> {
        match self.rows.get(row) {
            Some(Row::Option { index, .. }) if self.model.enabled(*index) => Some(*index),
            _ => None,
        }
    }

    fn first_enabled(&self) -> Option<usize> {
        (0..self.rows.len()).find_map(|r| self.navigable(r))
    }

    fn last_enabled(&self) -> Option<usize> {
        (0..self.rows.len()).rev().find_map(|r| self.navigable(r))
    }

    /// The first enabled option after row `row`.
    fn next_enabled(&self, row: usize) -> Option<usize> {
        (row + 1..self.rows.len()).find_map(|r| self.navigable(r))
    }

    /// The last enabled option before row `row`.
    fn prev_enabled(&self, row: usize) -> Option<usize> {
        (0..row).rev().find_map(|r| self.navigable(r))
    }

    /// The interaction state of option `index`: selected; the option under
    /// the pointer is hovered; the option the keyboard highlights is hovered
    /// and focused, while the focus shows (a list opened by the pointer
    /// highlights the current option with no key).
    fn row_state(&self, index: usize) -> md3_design::app_style::InteractionState {
        let lit =
            self.highlighted == Some(index) && iron_engine_core::core::interaction::focus_visible();
        md3_design::app_style::InteractionState::REST
            .selected(self.is_selected(index))
            .hovered(lit || self.hover == Some(index))
            .focused(lit)
            .disabled(!self.model.enabled(index))
    }

    /// The option whose style fades: the one under the pointer, else the
    /// highlighted one.
    fn hot_row(&self) -> Option<(usize, md3_design::app_style::InteractionState)> {
        if !self.open {
            return None;
        }
        let index = self
            .hover
            .or(self.highlighted)
            .filter(|i| *i < self.model.options.len())?;
        Some((index, self.row_state(index)))
    }

    /// What the theme or the select's style sets for the interaction state
    /// of option `index`.
    fn row_mix(
        &self,
        theme: &ThemeManager,
        index: usize,
    ) -> crate::widget_kit::state_fade::StateMix {
        let height = self.option_row(index).map_or(0.0, |r| self.row_height(r));
        self.rows_fade.mix(
            theme,
            md3_design::app_style::StyleSlot::MenuItem,
            &self.style,
            height,
            index,
            || self.row_state(index),
        )
    }

    /// Height of the filter field at the top (0 without the filter).
    fn field_height(&self) -> f32 {
        if !self.filter {
            return 0.0;
        }
        let standard = TypeRole::BodyLarge
            .token(self.metrics.typography())
            .line_height;
        self.metrics.row_height(48.0, standard, 12.0)
    }

    /// Width taken by the leading slots of option `option` (checkbox, icon).
    fn lead_width(&self, option: &SelectOption) -> f32 {
        let slots = usize::from(self.multiple) + usize::from(option.leading_icon.is_some());
        slots as f32 * self.metrics.components().select.lead
    }

    /// Width of the text of an option row of `width`.
    fn text_width(&self, option: &SelectOption, width: f32) -> f32 {
        (width - 32.0 - self.lead_width(option)).max(1.0)
    }

    /// Height of row `row` at `width`.
    fn measure_row(&self, row: Row, width: f32) -> f32 {
        let metrics = &self.metrics;
        match row {
            Row::Option { index, .. } => match self.model.options.get(index) {
                Some(option) => option_row_height(
                    metrics,
                    &option.label,
                    option.supporting.is_some(),
                    self.text_width(option, width),
                ),
                None => 0.0,
            },
            Row::Section { .. } => {
                let standard = TypeRole::LabelSmall.token(metrics.typography()).line_height;
                metrics.row_height(32.0, standard, 6.0)
            }
            Row::Divider => metrics.components().select.divider_row,
            Row::Empty => option_row_height(
                metrics,
                self.strings.autocomplete_no_results,
                false,
                (width - 32.0).max(1.0),
            ),
        }
    }

    /// Row tops at `width`, added up again only when the rows, the width or
    /// what sizes them changed; returns the content height. An option is
    /// measured at most once per width and sizing (see `option_heights`).
    fn measure(&mut self, width: f32) -> f32 {
        let key = (width.to_bits(), self.generation);
        if self.measured == Some(key) && self.tops.len() == self.rows.len() {
            return self.content;
        }
        let heights_key = (width.to_bits(), self.sizing);
        let count = self.model.options.len();
        if self.heights_key != Some(heights_key) || self.option_heights.len() != count {
            self.option_heights.clear();
            self.option_heights.resize(count, f32::NAN);
            self.heights_key = Some(heights_key);
        }
        let rows = Rc::clone(&self.rows);
        self.tops.clear();
        self.tops.reserve(rows.len());
        let mut top = 0.0;
        for row in rows.iter() {
            self.tops.push(top);
            top += match *row {
                Row::Option { index, .. } => match self.option_heights.get(index) {
                    Some(h) if !h.is_nan() => *h,
                    _ => {
                        let h = self.measure_row(*row, width);
                        if let Some(slot) = self.option_heights.get_mut(index) {
                            *slot = h;
                        }
                        #[cfg(test)]
                        {
                            self.wraps += 1;
                        }
                        h
                    }
                },
                _ => self.measure_row(*row, width),
            };
        }
        self.content = top;
        self.measured = Some(key);
        top
    }

    fn row_height(&self, row: usize) -> f32 {
        let end = self.tops.get(row + 1).copied().unwrap_or(self.content);
        end - self.tops.get(row).copied().unwrap_or(end)
    }

    /// The tallest height up to `room` that ends on a whole row, so a
    /// scrolling list does not open with its last visible row cut; `room`
    /// itself when not even the first row fits.
    fn whole_rows(&self, room: f32) -> f32 {
        let fitting = self
            .tops
            .iter()
            .skip(1)
            .chain(std::iter::once(&self.content))
            .copied()
            .take_while(|end| *end <= room)
            .last();
        fitting.unwrap_or(room)
    }

    /// The part of the list the rows scroll in (below the filter field).
    fn rows_rect(&self) -> LayoutRect {
        let field = self.field_height().min(self.rect.height);
        LayoutRect::new(
            self.rect.x,
            self.rect.y + field,
            self.rect.width,
            (self.rect.height - field).max(0.0),
        )
    }

    /// Rectangle of the filter field.
    fn field_rect(&self) -> LayoutRect {
        LayoutRect::new(
            self.rect.x,
            self.rect.y,
            self.rect.width,
            self.field_height().min(self.rect.height),
        )
    }

    fn max_scroll(&self) -> f32 {
        (self.content - self.rows_rect().height).max(0.0)
    }

    /// Rectangle of row `row` (outside the rows area when scrolled away).
    fn row_rect(&self, row: usize) -> LayoutRect {
        let area = self.rows_rect();
        LayoutRect::new(
            area.x,
            area.y + self.tops.get(row).copied().unwrap_or(0.0) - self.scroll,
            area.width,
            self.row_height(row),
        )
    }

    /// The rows that show at least in part, found by bisection of the tops.
    fn visible_rows(&self) -> Range<usize> {
        let view = self.rows_rect().height;
        if view <= 0.0 {
            return 0..0;
        }
        let first = self
            .tops
            .partition_point(|t| *t <= self.scroll)
            .saturating_sub(1);
        let end = self
            .tops
            .partition_point(|t| *t < self.scroll + view)
            .min(self.rows.len());
        first..end.max(first)
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.rows_rect().contains_point(x, y) {
            return None;
        }
        self.visible_rows()
            .find(|r| self.row_rect(*r).contains_point(x, y))
    }

    /// The option of the row at (`x`, `y`), enabled or not.
    fn option_at(&self, x: f32, y: f32) -> Option<usize> {
        match self.rows.get(self.row_at(x, y)?) {
            Some(Row::Option { index, .. }) => Some(*index),
            _ => None,
        }
    }

    /// Scrolls the least that brings the highlighted row fully into view.
    fn reveal(&mut self) {
        let Some(row) = self.highlighted.and_then(|i| self.option_row(i)) else {
            return;
        };
        let Some(&top) = self.tops.get(row) else {
            return;
        };
        let bottom = top + self.row_height(row);
        let view = self.rows_rect().height;
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + view {
            self.scroll = bottom - view;
        }
    }

    fn move_highlight(&mut self, index: usize) {
        self.highlighted = Some(index);
        self.follow = true;
    }

    /// Rows a page key moves: what the list shows, at least one.
    fn page(&self) -> usize {
        let average = if self.rows.is_empty() {
            1.0
        } else {
            (self.content / self.rows.len() as f32).max(1.0)
        };
        ((self.rows_rect().height / average) as usize)
            .saturating_sub(1)
            .max(1)
    }

    /// Whether `text` typed into the select does something: it goes to the
    /// filter field, or it is one character the type-ahead searches with.
    fn accepts_text(&self, text: &str) -> bool {
        if self.filter {
            text.chars().any(|c| !c.is_control())
                && !(self.query.is_empty() && text.trim().is_empty())
        } else {
            let mut chars = text.chars();
            matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_whitespace() && !c.is_control())
        }
    }

    /// Text typed while the list is open: appended to the filter, or a
    /// type-ahead jump to the next enabled option starting with the typed
    /// characters (typed within 500 ms of each other).
    fn type_text(&mut self, text: &str) -> bool {
        if !self.accepts_text(text) {
            return false;
        }
        if self.filter {
            self.query.extend(text.chars().filter(|c| !c.is_control()));
            self.query_changed();
            return true;
        }
        let Some(c) = text.chars().next() else {
            return false;
        };
        self.type_ahead
            .push(c, iron_engine_core::time::Instant::now());
        let buffer = self.type_ahead.buffer();
        let repeated = buffer.chars().all(|b| buffer.starts_with(b));
        let count = self.rows.len();
        let current = match self.highlighted.and_then(|i| self.option_row(i)) {
            Some(row) => row,
            // With nothing highlighted the search starts at the first row.
            None if repeated => count.saturating_sub(1),
            None => 0,
        };
        let found = self.type_ahead.find_map(count, current, |row| {
            self.navigable(row).map(|i| self.model.label(i))
        });
        if let Some(index) = found.and_then(|row| self.navigable(row)) {
            self.move_highlight(index);
        }
        true
    }

    /// The keys of the open list.
    fn handle_key(&mut self, key_code: u32, event: &DomEvent) -> EventResponse {
        if self.filter && key_code == vk::Backspace {
            if self.query.pop().is_some() {
                self.query_changed();
            }
            return EventResponse::Consumed;
        }
        let from = self.highlighted.and_then(|i| self.option_row(i));
        let last = self.rows.len().saturating_sub(1);
        let target = match key_code {
            vk::ArrowDown => Some(match from {
                Some(row) => self.next_enabled(row).or(self.highlighted),
                None => self.first_enabled(),
            }),
            vk::ArrowUp => Some(match from {
                Some(row) => self.prev_enabled(row).or(self.highlighted),
                None => self.last_enabled(),
            }),
            vk::Home => Some(self.first_enabled()),
            vk::End => Some(self.last_enabled()),
            vk::PageDown => Some(match from {
                Some(row) => {
                    let to = (row + self.page()).min(last);
                    (row + 1..=to)
                        .rev()
                        .find_map(|r| self.navigable(r))
                        .or_else(|| self.next_enabled(to))
                        .or(self.highlighted)
                }
                None => self.first_enabled(),
            }),
            vk::PageUp => Some(match from {
                Some(row) => {
                    let to = row.saturating_sub(self.page());
                    (to..row)
                        .find_map(|r| self.navigable(r))
                        .or_else(|| self.prev_enabled(to))
                        .or(self.highlighted)
                }
                None => self.last_enabled(),
            }),
            _ => None,
        };
        if let Some(target) = target {
            if let Some(index) = target {
                self.move_highlight(index);
            }
            return EventResponse::Consumed;
        }
        // Space types into the filter field (the text arrives as text
        // input); it does not confirm.
        if self.filter && key_code == vk::Space {
            return EventResponse::Handled;
        }
        if crate::widget_kit::expressive_support::activation_key(event).is_key() {
            // A held Enter or Space opens the list once; its repeats do not
            // commit the highlighted option.
            if !crate::widget_kit::expressive_support::is_activation_repeat(event) {
                match self.highlighted {
                    Some(index) => self.chosen = Some(index),
                    None if !self.filter => self.set_open(false),
                    None => {}
                }
            }
            return EventResponse::Consumed;
        }
        EventResponse::Ignored
    }

    /// The left edge of a box of `width` placed `offset` from the start
    /// edge of `row` (mirrored in RTL).
    fn at(&self, row: LayoutRect, offset: f32, width: f32) -> f32 {
        if self.rtl {
            row.x + row.width - offset - width
        } else {
            row.x + offset
        }
    }

    /// Lines of the label of `option` in a row of `width`, as byte ranges.
    fn label_lines(&self, option: &SelectOption, width: f32) -> Vec<Range<usize>> {
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        iron_engine_core::text::layout::wrap_line_ranges_weighted(
            &option.label,
            style.size,
            style.weight,
            self.text_width(option, width),
        )
        .to_vec()
    }

    /// Top of the first label line of an option row, the label and the
    /// supporting line centered as a block.
    fn label_top(&self, option: &SelectOption, row: LayoutRect, lines: usize) -> f32 {
        let line = self.metrics.type_style(TypeRole::LabelLarge).line_height;
        let supporting = if option.supporting.is_some() {
            self.metrics.type_style(TypeRole::BodySmall).line_height
        } else {
            0.0
        };
        row.y + (row.height - lines.max(1) as f32 * line - supporting) * 0.5
    }

    /// Matches of the filter text in `label`.
    fn marks(&self, label: &str) -> Vec<Range<usize>> {
        if self.query.trim().is_empty() {
            return Vec::new();
        }
        crate::search_highlight::match_ranges(label, &self.query)
    }

    /// Side padding of the filter field, from the theme's field metrics.
    fn field_padding(&self) -> f32 {
        self.metrics.components().field.horizontal_padding
    }

    /// The caret of the filter field, after the typed text.
    fn caret_rect(&self) -> LayoutRect {
        let field = self.field_rect();
        let style = self.metrics.type_style(TypeRole::BodyLarge);
        let width = TextLayout::shape_styled(&self.query, &style).width;
        let offset = self.field_padding() + self.metrics.components().select.lead + width;
        LayoutRect::new(
            self.at(field, offset, 1.0),
            field.y + (field.height - style.line_height) * 0.5,
            1.0,
            style.line_height,
        )
    }

    fn paint_field(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.filter {
            return;
        }
        let s = theme.scheme();
        let field = self.field_rect();
        let line = LayoutRect::new(field.x, field.y + field.height - 1.0, field.width, 1.0);
        out.push(GpuPrimitiveInstance {
            bounds: line.to_array(),
            clip_bounds: clip.to_array(),
            bg_color: s.on_surface_variant.with_alpha(61).to_linear_f32_rgba(),
            ..Default::default()
        });
        out.push(GpuPrimitiveInstance {
            bounds: self.caret_rect().to_array(),
            clip_bounds: clip.intersect(field).to_array(),
            bg_color: s.primary.to_linear_f32_rgba(),
            ..Default::default()
        });
    }

    fn paint_field_text(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.filter {
            return;
        }
        let s = theme.scheme();
        let field = self.field_rect();
        let field_clip = clip.intersect(field);
        let muted = s.on_surface_variant.to_linear_f32_rgba();
        let sizes = self.metrics.components().select;
        let padding = self.field_padding();
        out.push(TextDrawCommand::icon(
            md3_icons::Md3IconPaths::SEARCH,
            self.at(field, padding, sizes.icon),
            field.y + (field.height - sizes.icon) * 0.5,
            sizes.icon as u32,
            muted,
            field_clip.to_array(),
        ));
        let style = self.metrics.type_style(TypeRole::BodyLarge);
        let (text, color) = if self.query.is_empty() {
            (self.strings.select_filter_placeholder, muted)
        } else {
            (self.query.as_str(), s.on_surface.to_linear_f32_rgba())
        };
        let width = TextLayout::shape_styled(text, &style).width;
        let text_clip = field_clip.intersect(LayoutRect::new(
            field.x + padding + sizes.lead,
            field.y,
            (field.width - 2.0 * padding - sizes.lead).max(0.0),
            field.height,
        ));
        out.push(TextDrawCommand::styled(
            text.to_owned(),
            self.at(field, padding + sizes.lead, width),
            field.y + field.height * 0.5 + style.size as f32 * (3.0 / 7.0),
            &style,
            color,
            text_clip.to_array(),
        ));
    }

    /// Texts and icons of the option row `row` showing option `index`.
    #[allow(clippy::too_many_arguments)]
    fn paint_option_text(
        &self,
        index: usize,
        row: LayoutRect,
        list_clip: LayoutRect,
        foreground: md3_design::color::Argb,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let Some(option) = self.model.options.get(index) else {
            return;
        };
        let s = theme.scheme();
        let mix = self.row_mix(theme, index);
        let row_clip = list_clip.intersect(row);
        let (label_color, icon_color) = if option.disabled {
            (foreground.with_alpha(97), s.on_surface.with_alpha(97))
        } else {
            (mix.content(foreground), mix.content(s.on_surface_variant))
        };
        let sizes = self.metrics.components().select;
        let mut offset = 16.0;
        let icon_top = row.y + (row.height - sizes.icon) * 0.5;
        if self.multiple {
            let checked = self.is_selected(index);
            let color = if checked && !option.disabled {
                mix.content(s.primary)
            } else {
                icon_color
            };
            out.push(TextDrawCommand::icon(
                if checked {
                    md3_icons::Md3IconPaths::CHECK_BOX
                } else {
                    md3_icons::Md3IconPaths::CHECK_BOX_OUTLINE_BLANK
                },
                self.at(row, offset, sizes.icon),
                icon_top,
                sizes.icon as u32,
                color.to_linear_f32_rgba(),
                row_clip.to_array(),
            ));
            offset += sizes.lead;
        }
        if let Some(symbol) = &option.leading_icon {
            let b = LayoutRect::new(
                self.at(row, offset, sizes.icon),
                icon_top,
                sizes.icon,
                sizes.icon,
            );
            if let Some(cmd) =
                crate::menus::menu_paint::symbol_command(symbol, b, icon_color, row_clip)
            {
                out.push(cmd);
            }
            offset += sizes.lead;
        }
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        let width = (row.width - offset - 16.0).max(0.0);
        let text_clip = row_clip.intersect(LayoutRect::new(
            self.at(row, offset, width),
            row.y,
            width,
            row.height,
        ));
        let lines = self.label_lines(option, row.width);
        let top = self.label_top(option, row, lines.len());
        let marks = self.marks(&option.label);
        let (_, marked) = crate::search_highlight::mark_colors(theme);
        for (n, range) in lines.iter().enumerate() {
            let line = option.label.get(range.clone()).unwrap_or_default();
            let line_width = TextLayout::shape_styled(line, &style).width;
            let rel = crate::search_highlight::line_marks(&marks, range.clone());
            crate::search_highlight::push_marked_runs(
                out,
                line,
                &rel,
                self.at(row, offset, line_width),
                top + (n as f32 + 0.5) * style.line_height + style.size as f32 * (3.0 / 7.0),
                &style,
                label_color.to_linear_f32_rgba(),
                marked,
                text_clip.to_array(),
            );
        }
        if let Some(text) = &option.supporting {
            let small = self.metrics.type_style(TypeRole::BodySmall);
            let y = top + lines.len().max(1) as f32 * style.line_height;
            let text_width = TextLayout::shape_styled(text, &small).width;
            out.push(TextDrawCommand::styled(
                text.clone(),
                self.at(row, offset, text_width),
                y + 0.5 * small.line_height + small.size as f32 * (3.0 / 7.0),
                &small,
                icon_color.to_linear_f32_rgba(),
                text_clip.to_array(),
            ));
        }
    }

    /// Text of a section header or of the "no results" row.
    fn paint_note(
        &self,
        text: &str,
        role: TypeRole,
        row: LayoutRect,
        list_clip: LayoutRect,
        color: [f32; 4],
        out: &mut Vec<TextDrawCommand>,
    ) {
        let style = self.metrics.type_style(role);
        let width = TextLayout::shape_styled(text, &style).width;
        let clip = list_clip.intersect(row).intersect(LayoutRect::new(
            row.x + 16.0,
            row.y,
            (row.width - 32.0).max(0.0),
            row.height,
        ));
        out.push(TextDrawCommand::styled(
            text.to_owned(),
            self.at(row, 16.0, width),
            row.y + row.height * 0.5 + style.size as f32 * (3.0 / 7.0),
            &style,
            color,
            clip.to_array(),
        ));
    }
}

impl PopupContent for SelectList {
    fn is_open(&self) -> bool {
        self.open
    }
    fn sync_state_style(&mut self, ctx: &iron_engine_core::css::values::CssContext) {
        let style = self.style;
        self.rows_fade
            .sync(md3_design::app_style::StyleSlot::MenuItem, &style, ctx);
    }
    fn state_style_idle(&self) -> bool {
        self.rows_fade.is_idle(|| self.hot_row())
    }
    fn tick_state_style(&mut self, dt: f32) -> bool {
        let hot = self.rows_fade.is_styled().then(|| self.hot_row()).flatten();
        self.rows_fade.tick(|| hot, dt)
    }
    fn set_state_style_reduced_motion(&mut self, reduced: bool) {
        self.rows_fade.set_reduced_motion(reduced);
    }
    fn set_open(&mut self, open: bool) {
        let open = open && !self.model.options.is_empty();
        if open && !self.open {
            self.highlighted = self
                .valid_selection()
                .into_iter()
                .find(|i| self.model.enabled(*i));
            self.follow = true;
            self.scroll = 0.0;
        }
        if !open {
            self.highlighted = None;
            self.follow = false;
            self.hover = None;
            self.announced = None;
            self.type_ahead.clear();
            if !self.query.is_empty() {
                self.query.clear();
                self.rebuild_rows();
            }
        }
        self.open = open;
    }
    fn place(&mut self, anchor: LayoutRect, viewport: LayoutRect) {
        let content = self.measure(anchor.width.max(1.0));
        let field = self.field_height();
        // The room is measured in the area `resolve` will use, inside the
        // window margin.
        let usable = Anchored::usable_viewport(viewport);
        let (view_top, view_bottom) = if usable.height > 0.0 {
            (usable.y, usable.y + usable.height)
        } else {
            (f32::NEG_INFINITY, f32::INFINITY)
        };
        let gap = Anchored::COMBOBOX.offset;
        let below = (view_bottom - (anchor.y + anchor.height + gap)).max(0.0);
        let above = (anchor.y - gap - view_top).max(0.0);
        let total = content + field;
        // Below when everything fits there, else above when it does, else
        // the side with more room, scrolling.
        let (side, height) = if total <= below {
            (AnchorSide::Bottom, total)
        } else if total <= above {
            (AnchorSide::Top, total)
        } else if below >= above {
            (
                AnchorSide::Bottom,
                field + self.whole_rows((below - field).max(0.0)),
            )
        } else {
            (
                AnchorSide::Top,
                field + self.whole_rows((above - field).max(0.0)),
            )
        };
        let placement = Anchored::COMBOBOX
            .with_side(side)
            .with_max_height(Some(height))
            .resolve(anchor, (anchor.width, height), viewport, self.rtl);
        self.rect = placement.rect;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        if self.follow {
            self.reveal();
            self.follow = false;
        }
    }
    fn popup_rects(&self, out: &mut Vec<LayoutRect>) {
        if self.open {
            out.push(self.rect);
        }
    }
    fn render_popup(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let list_clip = clip.intersect(self.rect);
        let rows_clip = clip.intersect(self.rows_rect());
        let r = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::SelectList,
            &self.style,
            self.rect.height,
        );
        self.surfaces.begin(out.len());
        self.surfaces.mark(out.len());
        out.push(crate::widget_kit::style::paint_surface(
            theme, &r, self.rect, list_clip, 1.0,
        ));
        self.paint_field(list_clip, theme, out);
        let styled = self.rows_fade.is_styled();
        let (mark_background, _) = crate::search_highlight::mark_colors(theme);
        let label_style = self.metrics.type_style(TypeRole::LabelLarge);
        for row_index in self.visible_rows() {
            let row = self.row_rect(row_index);
            let index = match self.rows.get(row_index) {
                Some(Row::Option { index, .. }) => *index,
                Some(Row::Divider) => {
                    let line =
                        LayoutRect::new(row.x, row.y + (row.height - 1.0) * 0.5, row.width, 1.0);
                    out.push(GpuPrimitiveInstance {
                        bounds: line.to_array(),
                        clip_bounds: rows_clip.to_array(),
                        bg_color: s.on_surface_variant.with_alpha(61).to_linear_f32_rgba(),
                        ..Default::default()
                    });
                    continue;
                }
                _ => continue,
            };
            // Single selection: the selected row has its container; a
            // multiple select shows its checkboxes instead.
            let container = !self.multiple && self.is_selected(index);
            if styled {
                // A state style of the theme's `MenuItem` slot goes over what
                // each row paints: the selected row its container, the others
                // nothing.
                let mix = self.row_mix(theme, index);
                if mix.is_empty() {
                    if container {
                        out.push(GpuPrimitiveInstance {
                            bounds: row.to_array(),
                            clip_bounds: rows_clip.to_array(),
                            bg_color: s.secondary_container.to_linear_f32_rgba(),
                            ..Default::default()
                        });
                    }
                } else {
                    let own = crate::widget_kit::style::OwnLook::flat(
                        if container {
                            s.secondary_container
                        } else {
                            md3_design::color::Argb::TRANSPARENT
                        },
                        [0.0; 4],
                        md3_design::color::Argb::TRANSPARENT,
                    );
                    out.push(mix.over(own).shape(row, rows_clip));
                }
            } else if container {
                out.push(GpuPrimitiveInstance {
                    bounds: row.to_array(),
                    clip_bounds: rows_clip.to_array(),
                    bg_color: s.secondary_container.to_linear_f32_rgba(),
                    ..Default::default()
                });
            }
            // Filter matches: a box behind each match of the label.
            if let Some(option) = self.model.options.get(index) {
                let marks = self.marks(&option.label);
                if !marks.is_empty() {
                    let offset = 16.0 + self.lead_width(option);
                    let lines = self.label_lines(option, row.width);
                    let top = self.label_top(option, row, lines.len());
                    for (n, range) in lines.iter().enumerate() {
                        let line = option.label.get(range.clone()).unwrap_or_default();
                        let width = TextLayout::shape_styled(line, &label_style).width;
                        let rel = crate::search_highlight::line_marks(&marks, range.clone());
                        crate::search_highlight::push_mark_boxes(
                            out,
                            line,
                            &rel,
                            self.at(row, offset, width),
                            top + n as f32 * label_style.line_height,
                            label_style.line_height,
                            &label_style,
                            rows_clip.intersect(row).to_array(),
                            mark_background,
                        );
                    }
                }
            }
        }
        // Keyboard highlight: on_surface state layer at 10 % (focus).
        if let Some(index) = self.highlighted {
            if let Some(row_index) = self
                .option_row(index)
                .filter(|r| self.visible_rows().contains(r))
            {
                let mix = self.row_mix(theme, index);
                let mut color = mix.layer_color(s.on_surface).to_linear_f32_rgba();
                color[3] *= mix.layer_opacity(theme.state_layers().focus);
                out.push(GpuPrimitiveInstance {
                    bounds: self.row_rect(row_index).to_array(),
                    clip_bounds: rows_clip.to_array(),
                    bg_color: color,
                    ..Default::default()
                });
            }
        }
    }
    fn render_popup_text(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let foreground = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::SelectList,
            &self.style,
            self.rect.height,
        )
        .on_fill;
        let list_clip = clip.intersect(self.rect);
        self.paint_field_text(list_clip, theme, out);
        let rows_clip = clip.intersect(self.rows_rect());
        let muted = theme.scheme().on_surface_variant.to_linear_f32_rgba();
        for row_index in self.visible_rows() {
            let row = self.row_rect(row_index);
            match self.rows.get(row_index) {
                Some(Row::Option { index, .. }) => {
                    self.paint_option_text(*index, row, rows_clip, foreground, theme, out);
                }
                Some(Row::Section { entry, .. }) => {
                    if let Some(Entry::Section(title, _)) = self.model.entries.get(*entry) {
                        self.paint_note(title, TypeRole::LabelSmall, row, rows_clip, muted, out);
                    }
                }
                Some(Row::Empty) => self.paint_note(
                    self.strings.autocomplete_no_results,
                    TypeRole::LabelLarge,
                    row,
                    rows_clip,
                    muted,
                    out,
                ),
                Some(Row::Divider) | None => {}
            }
        }
    }
    fn popup_surfaces(&self, into: &crate::widget_kit::glass_chrome::SurfaceMarks) {
        into.absorb(&self.surfaces);
    }
    fn handle_popup_event(&mut self, event: &DomEvent) -> EventResponse {
        let (x, y) = (event.client_x, event.client_y);
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                self.hover = self.option_at(x, y).filter(|i| self.model.enabled(*i));
            }
            DomEventKind::PointerLeave | DomEventKind::PointerCancel => self.hover = None,
            _ => {}
        }
        match &event.kind {
            DomEventKind::PointerDown { .. } if self.rect.contains_point(x, y) => {
                EventResponse::Consumed
            }
            // The wheel scrolls the rows, a wheel step being the same dp the
            // menu moves.
            DomEventKind::Wheel { delta_y, .. }
                if delta_y.is_finite() && self.rect.contains_point(x, y) =>
            {
                self.scroll = (self.scroll - delta_y).clamp(0.0, self.max_scroll());
                EventResponse::Consumed
            }
            // A click on an enabled option chooses it; on a disabled one, a
            // section, the filter field or the surface it does nothing.
            DomEventKind::Click => match self.option_at(x, y) {
                Some(index) => {
                    if self.model.enabled(index) {
                        self.chosen = Some(index);
                    }
                    EventResponse::Consumed
                }
                None if self.rect.contains_point(x, y) => EventResponse::Consumed,
                None => EventResponse::Ignored,
            },
            DomEventKind::TextInput(text) => {
                if self.type_text(text) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::KeyDown { key_code, .. } if !self.model.options.is_empty() => {
                self.handle_key(*key_code, event)
            }
            _ => EventResponse::Ignored,
        }
    }
    fn set_ui_metrics(&mut self, metrics: UiMetrics) {
        if self.metrics != metrics {
            self.metrics = metrics;
            self.invalidate();
        }
    }
}

/// Height of an option row whose label wraps at `text_width`, with or
/// without a supporting line.
fn option_row_height(metrics: &UiMetrics, label: &str, supporting: bool, text_width: f32) -> f32 {
    let style = metrics.type_style(TypeRole::LabelLarge);
    let lines = iron_engine_core::text::layout::wrap_lines_weighted(
        label,
        style.size,
        style.weight,
        text_width.max(1.0),
    )
    .len()
    .max(1);
    let second = if supporting {
        metrics.type_style(TypeRole::BodySmall).line_height
    } else {
        0.0
    };
    let base = if supporting { 56.0 } else { 40.0 };
    // `row_height` scales the line height it gets by the text scale: give
    // it the role's standard line height, not the resolved one (already
    // scaled), or the row grows twice (IMM-V9).
    let standard_line = TypeRole::LabelLarge.token(metrics.typography()).line_height;
    metrics
        .row_height(base, standard_line, 10.0)
        .max(lines as f32 * style.line_height + second + 2.0 * metrics.padding(10.0))
}

/// Height of the header of the select for the given width and text.
fn header_row_height(metrics: &UiMetrics, text: &str, width: f32, density: SelectDensity) -> f32 {
    let role = TypeRole::BodyLarge;
    let style = metrics.type_style(role);
    let lines = iron_engine_core::text::layout::wrap_lines_weighted(
        text,
        style.size,
        style.weight,
        (width - 56.0).max(1.0),
    )
    .len()
    .max(1);
    let (base, padding) = density.header_base();
    // The standard line height, as in `option_row_height` (IMM-V9: 112 dp
    // for a compact row of one line at 200 %, instead of 64).
    let standard_line = role.token(metrics.typography()).line_height;
    metrics
        .row_height(base, standard_line, padding)
        .max(lines as f32 * style.line_height + 2.0 * metrics.padding(padding))
}

/// What the header shows after "label: ".
#[derive(Debug, Clone, PartialEq, Hash)]
enum HeaderValue {
    /// The selected label or the placeholder; it wraps like the label.
    Text(String),
    /// The labels of a multiple selection joined with ", " when they fit on
    /// one line; else the count summary (`None` with one option, which is
    /// cut with an ellipsis instead).
    Many {
        joined: String,
        summary: Option<String>,
    },
}

/// The header text, "label: value", at a width.
#[derive(Debug, Clone, PartialEq, Hash)]
struct HeaderText {
    prefix: String,
    value: HeaderValue,
}

impl HeaderText {
    fn at(&self, metrics: &UiMetrics, width: f32) -> String {
        match &self.value {
            HeaderValue::Text(text) => format!("{}{text}", self.prefix),
            HeaderValue::Many { joined, summary } => {
                let full = format!("{}{joined}", self.prefix);
                let style = metrics.type_style(TypeRole::BodyLarge);
                let room = (width - 56.0).max(1.0);
                if TextLayout::shape_styled(&full, &style).width <= room {
                    return full;
                }
                match summary {
                    Some(summary) => format!("{}{summary}", self.prefix),
                    None => {
                        let cut = iron_engine_core::text::layout::ellipsize_weighted(
                            &full,
                            style.size,
                            style.weight,
                            room,
                        );
                        if cut.is_empty() {
                            full
                        } else {
                            cut
                        }
                    }
                }
            }
        }
    }
}

impl Md3Select {
    crate::interaction_event_builders!(field interaction, hover_focus);

    /// Creates a select with the given label and items: strings,
    /// [`SelectOption`]s or [`SelectItem`]s (options, sections, dividers).
    /// ```
    /// use iron_controls::inputs::Md3Select;
    ///
    /// let s = Md3Select::new("City", ["Lisbon", "Porto"]);
    /// assert_eq!(s.options()[1].label, "Porto");
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new<I: Into<SelectItem>>(
        label: impl Into<String>,
        items: impl IntoIterator<Item = I>,
    ) -> Self {
        let id = WidgetId::next();
        Self {
            metrics: Default::default(),
            rtl: false,
            disabled: false,
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
            id,
            label: label.into(),
            host: PopupHost::new(
                SelectAnchor {
                    id,
                    label: String::new(),
                },
                SelectList::new(SelectModel::new(items)),
            ),
            on_change: None,
            selected_bind: None,
            indices_bind: None,
            accessible_description: None,
            accessible_label: None,
            is_focused: false,
            option_ids: Vec::new(),
            section_ids: Vec::new(),
            listbox_id: WidgetId::next(),
            empty_id: WidgetId::next(),
            strings: UiStrings::of(Locale::default()),
            search: None,
            label_bind: None,
            density: SelectDensity::Standard,
            style: crate::widget_kit::style::StyleOverride::NONE,
            fade: Default::default(),
            hovered: false,
            interaction: crate::widget_kit::interaction_events::InteractionEvents::NONE,
            retained: Retained::new(),
            status: crate::widget_kit::field_status::FieldStatus::new(),
        }
    }

    crate::field_status_builders!(field status, retained retained);
    crate::autofocus!(builders field autofocus);

    /// The interaction state of the header the style by state answers to:
    /// hovered, focused, disabled and error.
    fn interaction_state(&self) -> md3_design::app_style::InteractionState {
        let live = !self.disabled;
        self.status.state(
            md3_design::app_style::InteractionState::REST
                .hovered(live && self.hovered)
                .focused(live && self.is_focused)
                .disabled(self.disabled),
        )
    }

    /// The header box: `rect` without the line of the error or supporting
    /// text under it.
    fn body_rect(&self, rect: LayoutRect) -> LayoutRect {
        if self.status.is_empty() {
            return rect;
        }
        let row = self.status.row_height(self.metrics, rect.width);
        LayoutRect::new(rect.x, rect.y, rect.width, (rect.height - row).max(0.0))
    }

    /// What the theme or the instance sets for the header's interaction
    /// state; empty when nothing is set.
    fn state_mix(
        &self,
        theme: &ThemeManager,
        height: f32,
    ) -> crate::widget_kit::state_fade::StateMix {
        self.fade
            .mix(theme, self.style_slot(), &self.style, height, || {
                self.interaction_state()
            })
    }

    /// Height of the closed select: [`SelectDensity::Compact`] is 40 dp,
    /// to sit in a toolbar with buttons of that height.
    /// ```
    /// use iron_controls::inputs::{Md3Select, SelectDensity};
    ///
    /// let ratio = Md3Select::new("Ratio", ["16:9", "9:16"]).with_density(SelectDensity::Compact);
    /// assert_eq!(ratio.density(), SelectDensity::Compact);
    /// ```
    pub fn with_density(mut self, density: SelectDensity) -> Self {
        self.set_density(density);
        self
    }

    /// Changes the density and marks the select for layout, but only if
    /// it changed.
    pub fn set_density(&mut self, density: SelectDensity) {
        if self.density != density {
            self.density = density;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Height of the closed select.
    pub fn density(&self) -> SelectDensity {
        self.density
    }

    with_id_builder!();

    /// Marks the matches of `query` in the label (the settings page
    /// search). The select paints every frame, so a new query needs no mark.
    pub fn with_search_highlight(
        mut self,
        query: iron_engine_core::core::graph::Signal<String>,
    ) -> Self {
        self.search = Some(query);
        self
    }

    fn header_rect(&self, rect: LayoutRect) -> LayoutRect {
        LayoutRect::new(rect.x, rect.y, rect.width, self.header_height(rect.width))
    }

    /// Clip of the header text (the row minus the arrow).
    fn header_clip(&self, header: LayoutRect, clip: LayoutRect) -> LayoutRect {
        let width = (header.width - 56.0).max(0.0);
        header.intersect(clip).intersect(LayoutRect::new(
            self.mirror(header, header.x + 16.0, width),
            header.y,
            width,
            header.height,
        ))
    }

    /// The left edge of a box of `width` placed at `x` (left to
    /// right) in `rect`, mirrored in RTL; `x` itself in LTR.
    fn mirror(&self, rect: LayoutRect, x: f32, width: f32) -> f32 {
        if self.rtl {
            rect.x + rect.width - (x - rect.x) - width
        } else {
            x
        }
    }

    /// The x of a line of `text` 16 dp from the start edge of `row`
    /// (the right one in RTL).
    fn line_x(&self, row: LayoutRect, text: &str, style: &TypeStyle) -> f32 {
        if self.rtl {
            let width = TextLayout::shape_styled(text, style).width;
            self.mirror(row, row.x + 16.0, width)
        } else {
            row.x + 16.0
        }
    }

    /// Search matches in the header text: inside the label only.
    fn header_marks(&self) -> Vec<Range<usize>> {
        let label = self.label.len();
        crate::search_highlight::query_ranges(self.search, &self.label)
            .into_iter()
            .filter(|m| m.end <= label)
            .collect()
    }

    /// Visible lines of the header: (text, byte range, top) for the header
    /// box `header` and a type style.
    fn header_lines(
        &self,
        header: LayoutRect,
        style: &TypeStyle,
    ) -> Vec<(String, Range<usize>, f32)> {
        let text = self.header_text(header.width);
        let ranges = iron_engine_core::text::layout::wrap_line_ranges_weighted(
            &text,
            style.size,
            style.weight,
            (header.width - 56.0).max(1.0),
        );
        let top = header.y + (header.height - ranges.len() as f32 * style.line_height) * 0.5;
        ranges
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    text.get(r.clone()).unwrap_or_default().to_owned(),
                    r.clone(),
                    top + i as f32 * style.line_height,
                )
            })
            .collect()
    }

    /// Sets the callback fired with the selected indices after the user
    /// confirms an option (a click, Enter or Space, or the screen reader's
    /// activate action); programmatic changes do not fire it. A single
    /// select passes the one chosen index; a multiple select
    /// ([`with_multiple`](Self::with_multiple)) passes every selected index,
    /// in order, after each toggle. The same shape as
    /// `Md3List::with_on_change`.
    /// ```
    /// use iron_controls::inputs::Md3Select;
    ///
    /// let s = Md3Select::new("City", ["Lisbon", "Porto"])
    ///     .with_on_change(|selected| println!("{selected:?}"));
    /// # let _ = s;
    /// ```
    pub fn with_on_change(mut self, callback: impl Fn(&[usize]) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Label of the select.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The options, in order: an index of the select is a position in this
    /// slice (sections and dividers are not in it).
    pub fn options(&self) -> &[SelectOption] {
        &self.host.popup().model.options
    }

    /// Every item of the list: options, sections and dividers, in order.
    pub fn items(&self) -> Vec<SelectItem> {
        self.host.popup().model.items()
    }

    /// Index of the selected option, if any (the first selected one of a
    /// multiple select).
    pub fn selected_index(&self) -> Option<usize> {
        self.host.popup().valid_selection().first().copied()
    }

    /// Indices of the selected options, in order (at most one unless
    /// [`with_multiple`](Self::with_multiple) is on).
    pub fn selected_indices(&self) -> Vec<usize> {
        self.host.popup().valid_selection()
    }

    /// The selected option, if any (the first selected one of a multiple
    /// select).
    pub fn selected_option(&self) -> Option<&SelectOption> {
        self.selected_index().and_then(|i| self.options().get(i))
    }

    /// Whether the option list is open.
    pub fn is_open(&self) -> bool {
        self.host.is_open()
    }

    /// Whether the select is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Opens or closes the option list without choosing anything (a
    /// disabled or empty select stays closed).
    pub fn set_open(&mut self, open: bool) {
        if open == self.is_open() {
            return;
        }
        if !open {
            self.close();
        } else if !self.disabled && !self.options().is_empty() {
            self.open();
        }
    }

    /// Option highlighted by the keyboard while the menu is open (not confirmed).
    pub fn highlighted_index(&self) -> Option<usize> {
        self.host.popup().highlighted
    }

    /// Stable ID of the accessible node of option `index`, once it has been materialized.
    pub fn option_id(&self, index: usize) -> Option<WidgetId> {
        self.option_ids.get(index).copied()
    }

    /// Lets the user choose several options
    /// ([`with_selected_indices`](Self::with_selected_indices)): each option
    /// row shows a checkbox, a click or Enter toggles it and the list stays
    /// open until Escape or a click outside. The header shows the selected
    /// labels joined with ", ", or their count when they do not fit.
    /// ```
    /// use iron_controls::inputs::Md3Select;
    ///
    /// let mut tags = Md3Select::new("Tags", ["Music", "Voice", "Effects"]).with_multiple(true);
    /// tags.set_selected_indices(&[2, 0]).ok();
    /// assert_eq!(tags.selected_indices(), vec![0, 2]);
    /// ```
    pub fn with_multiple(mut self, multiple: bool) -> Self {
        self.set_multiple(multiple);
        self
    }

    /// Turns the multiple selection on or off. Off, only the first selected
    /// option stays selected.
    pub fn set_multiple(&mut self, multiple: bool) {
        if self.is_multiple() == multiple {
            return;
        }
        let list = self.host.popup_mut();
        if !multiple {
            let first = list.valid_selection().first().copied();
            list.selected = first.into_iter().collect();
        }
        list.multiple = multiple;
        list.invalidate();
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Whether several options can be selected.
    pub fn is_multiple(&self) -> bool {
        self.host.popup().multiple
    }

    /// Shows a search field at the top of the open list: typed text narrows
    /// the options to those whose label holds it (case-insensitive), marks
    /// the matches, and shows a "no results" row when nothing matches. The
    /// keyboard focus stays on the select: the arrows move the highlight over
    /// the matches and Enter confirms. Without the filter, typing jumps to
    /// the next enabled option whose label starts with the typed text.
    ///
    /// For assistive technology the open select is then an editable
    /// combobox (APG): the typed text is the combobox's value, read where
    /// the focus is, and each change of the number of matches is announced
    /// politely ("3 results", "No results").
    pub fn with_filter(mut self, filter: bool) -> Self {
        self.set_filter(filter);
        self
    }

    /// Turns the filter field on or off.
    pub fn set_filter(&mut self, filter: bool) {
        if self.has_filter() == filter {
            return;
        }
        let list = self.host.popup_mut();
        list.filter = filter;
        if !list.query.is_empty() {
            list.query.clear();
            list.rebuild_rows();
        }
        list.invalidate();
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    /// Whether the open list has a filter field.
    pub fn has_filter(&self) -> bool {
        self.host.popup().filter
    }

    /// The text typed in the filter field (empty while closed).
    pub fn filter_query(&self) -> &str {
        &self.host.popup().query
    }

    fn selected_labels(&self) -> Vec<&str> {
        let list = self.host.popup();
        list.valid_selection()
            .into_iter()
            .map(|i| list.model.label(i))
            .collect()
    }

    /// The value of the header after the label.
    fn header_value(&self) -> HeaderValue {
        if self.is_multiple() {
            let labels = self.selected_labels();
            if labels.is_empty() {
                return HeaderValue::Text(self.strings.select_placeholder.to_owned());
            }
            let count = labels.len();
            HeaderValue::Many {
                joined: labels.join(", "),
                summary: (count > 1)
                    .then(|| fill(self.strings.select_selected_template, &[&count.to_string()])),
            }
        } else {
            HeaderValue::Text(
                self.selected_text()
                    .unwrap_or(self.strings.select_placeholder)
                    .to_owned(),
            )
        }
    }

    fn header_source(&self) -> HeaderText {
        HeaderText {
            prefix: format!("{}: ", self.status.label(&self.label)),
            value: self.header_value(),
        }
    }

    fn header_text(&self, width: f32) -> String {
        self.header_source().at(&self.metrics, width)
    }

    fn header_height(&self, width: f32) -> f32 {
        header_row_height(&self.metrics, &self.header_text(width), width, self.density)
    }

    /// Label of the selected option, if any (the first selected one of a
    /// multiple select).
    pub fn selected_text(&self) -> Option<&str> {
        self.selected_option().map(|o| o.label.as_str())
    }

    with_disabled_builder!(
        /// Sets whether the select is disabled.
        field disabled
    );
    /// Changes the field label.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Changes the field label (builder): a fixed text or a signal the
    /// select follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.set_label(label);
        self.label_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT,
            )
        });
        self
    }

    /// Accessible description, read after the name (for example the
    /// supporting text of a settings row). Not painted.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        let description = description.into();
        self.accessible_description = (!description.is_empty()).then_some(description);
        self
    }

    style_override_builders!();

    /// The slot that paints the body now: the open list is a floating
    /// surface like a menu, so the ring and the text follow it too.
    fn style_slot(&self) -> md3_design::app_style::StyleSlot {
        md3_design::app_style::StyleSlot::Select
    }

    /// Accessible name read instead of the visible label, for the screen
    /// reader, the MCP and the inspector (for example when the visible label
    /// is a short column name). The visible label does not change; an empty
    /// name reads the visible label.
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.set_accessible_label(Some(label.into()));
        self
    }

    /// Replaces the accessible name (`None` reads the visible label again).
    pub fn set_accessible_label(&mut self, label: Option<String>) {
        let label = label.filter(|l| !l.is_empty());
        if self.accessible_label != label {
            self.accessible_label = label;
            // Not drawn: only the accessibility tree reads it.
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// The accessible name: the accessible label when set, else the
    /// visible label.
    pub fn accessible_label(&self) -> &str {
        self.accessible_label.as_deref().unwrap_or(&self.label)
    }

    /// Enables or disables the field.
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Replaces the items (strings, [`SelectOption`]s or [`SelectItem`]s).
    ///
    /// A selected index that pointed at an option the new list no longer
    /// has is cleared. An index that had no option yet (set before the
    /// options arrived, by [`set_selected_index`](Self::set_selected_index)
    /// or a bound signal) is kept and applies as soon as the list has that
    /// option, so the order of the two calls does not matter.
    pub fn set_options<I: Into<SelectItem>>(&mut self, items: impl IntoIterator<Item = I>) {
        let model = SelectModel::new(items);
        let list = self.host.popup_mut();
        let (old, new) = (list.model.options.len(), model.options.len());
        list.selected.retain(|i| *i < new || *i >= old);
        list.set_model(model);
        if list.highlighted.is_some_and(|i| !list.model.enabled(i)) {
            list.highlighted = None;
        }
        if new == 0 {
            PopupContent::set_open(list, false);
        }
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Replaces the items (builder).
    pub fn with_options<I: Into<SelectItem>>(mut self, items: impl IntoIterator<Item = I>) -> Self {
        self.set_options(items);
        self
    }

    /// Selects the option at `index` (`None` clears the selection).
    ///
    /// An index outside a non-empty list is rejected without changing the
    /// current value. While the list has no options yet, a `Some` index is
    /// kept: [`set_options`](Self::set_options) applies it once the list has
    /// that option, so the order of the two calls does not matter.
    /// [`selected_index`](Self::selected_index) stays `None` until then. Any
    /// later call replaces it. A bound selection
    /// ([`with_selected`](Self::with_selected)) is not written: only a user
    /// commit writes it.
    pub fn set_selected_index(&mut self, index: Option<usize>) -> Result<(), SelectIndexError> {
        self.set_selected_indices(index.as_slice())
    }

    /// Selects the options at `indices` (empty clears the selection); a
    /// single select keeps the first. Same rules as
    /// [`set_selected_index`](Self::set_selected_index): one index outside a
    /// non-empty list rejects the whole call.
    pub fn set_selected_indices(&mut self, indices: &[usize]) -> Result<(), SelectIndexError> {
        let len = self.options().len();
        if len > 0 {
            crate::widget_kit::index_selection::check_indices(indices, len)?;
        }
        self.store_selection(indices.to_vec());
        Ok(())
    }

    /// Stores a selection as given (sorted, without repeats); indices with
    /// no option read as unselected until the option exists.
    fn store_selection(&mut self, mut indices: Vec<usize>) {
        indices.sort_unstable();
        indices.dedup();
        if self.host.popup().selected != indices {
            self.host.popup_mut().selected = indices;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Binds the selected index: a fixed index or a signal the select
    /// follows. A user commit writes the chosen index back into a writable
    /// signal (two-way), before `on_change` runs.
    /// ```
    /// use iron_controls::inputs::Md3Select;
    /// use iron_engine_core::core::graph::Signal;
    ///
    /// let city = Signal::new(Some(1));
    /// let s = Md3Select::new("City", ["Lisbon", "Porto"]).with_selected(city);
    /// assert_eq!(s.selected_index(), Some(1));
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected(mut self, selected: impl Into<Prop<Option<usize>>>) -> Self {
        let (initial, bind) = selected.into().into_parts();
        self.store_selection(initial.into_iter().collect());
        self.selected_bind = bind.map(|b| b.marking(self.retained.handle(), Self::SELECTION_DIRTY));
        self
    }

    /// Binds the selected indices of a multiple select: fixed indices or a
    /// signal the select follows. Each user toggle writes the new indices
    /// back into a writable signal (two-way), before `on_change` runs. The
    /// same builder as `Md3List`, `Md3ButtonGroup` and `Md3SegmentedButton`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected_indices(mut self, selected: impl Into<Prop<Vec<usize>>>) -> Self {
        let (initial, bind) = selected.into().into_parts();
        self.store_selection(initial);
        self.indices_bind = bind.map(|b| b.marking(self.retained.handle(), Self::SELECTION_DIRTY));
        self
    }

    /// What a new selection from a bound signal marks: the header text and
    /// a visit of `tick`, which applies it.
    const SELECTION_DIRTY: Dirty = Dirty::LAYOUT
        .union(Dirty::PAINT)
        .union(Dirty::TEXT)
        .union(Dirty::TICK);

    /// Layout style of the widget.
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::row()
            .with_height(CssValue::Auto)
            .with_padding(0.0, 16.0, 0.0, 16.0)
    }

    fn open(&mut self) {
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT | Dirty::TICK);
        self.sync_anchor();
        self.sync_list();
        self.host.open();
    }
    fn close(&mut self) {
        if self.host.is_open() {
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT | Dirty::TICK);
        }
        self.host.close();
    }
    /// Keeps the host's anchor on this select's id (`with_id` may have
    /// changed it).
    fn sync_anchor(&mut self) {
        let anchor = self.host.anchor();
        if anchor.id != self.id || anchor.label != self.accessible_label() {
            let (id, label) = (self.id, self.accessible_label().to_owned());
            let anchor = self.host.anchor_mut();
            anchor.id = id;
            anchor.label = label;
        }
    }
    /// Confirms option `index`: a single select selects it and closes; a
    /// multiple select toggles it and stays open. Then writes a bound
    /// selection and notifies `on_change`. A disabled option is not chosen.
    fn commit(&mut self, index: usize) {
        let list = self.host.popup();
        if !list.model.enabled(index) {
            return;
        }
        let multiple = list.multiple;
        let before = list.valid_selection();
        let list = self.host.popup_mut();
        let len = list.model.options.len();
        if multiple {
            list.selected.retain(|i| *i < len);
            match list.selected.binary_search(&index) {
                Ok(at) => {
                    list.selected.remove(at);
                }
                Err(at) => list.selected.insert(at, index),
            }
        } else {
            list.selected = vec![index];
        }
        let after = list.valid_selection();
        if after != before {
            crate::widget_kit::feedback::selection();
        }
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        if !multiple {
            self.close();
        }
        if let Some(bind) = &self.selected_bind {
            bind.write(after.first().copied());
        }
        if let Some(bind) = &self.indices_bind {
            bind.write(after.clone());
        }
        if let Some(callback) = &self.on_change {
            callback(&after);
        }
    }
    /// Stable IDs per position; only grows/shrinks when the count changes.
    fn sync_option_ids(&mut self) {
        let model = Rc::clone(&self.host.popup().model);
        for (ids, len) in [
            (&mut self.option_ids, model.options.len()),
            (&mut self.section_ids, model.sections),
        ] {
            ids.truncate(len);
            while ids.len() < len {
                ids.push(WidgetId::next());
            }
        }
    }
    /// Pushes what the list reads from the select (metrics, direction,
    /// density, strings, style) when it changed.
    fn sync_list(&mut self) {
        let list = self.host.popup();
        if list.metrics != self.metrics
            || list.rtl != self.rtl
            || list.density != self.density
            || list.style != self.style
            || !std::ptr::eq(list.strings, self.strings)
        {
            let (metrics, rtl, density, style, strings) = (
                self.metrics,
                self.rtl,
                self.density,
                self.style,
                self.strings,
            );
            let list = self.host.popup_mut();
            list.metrics = metrics;
            list.rtl = rtl;
            list.density = density;
            list.style = style;
            list.strings = strings;
            list.invalidate();
        }
    }
    /// Applies a selection a bound signal changed; true when one did.
    fn sync_selection_binds(&mut self) -> bool {
        let mut changed = false;
        if let Some(index) = self.selected_bind.as_ref().and_then(Bind::take) {
            self.store_selection(index.into_iter().collect());
            changed = true;
        }
        if let Some(indices) = self.indices_bind.as_ref().and_then(Bind::take) {
            self.store_selection(indices);
            changed = true;
        }
        changed
    }
    /// What an event may change and the select paints, as one value.
    fn event_state(&self) -> (bool, Vec<usize>, Option<usize>, bool, bool, u32, usize) {
        let list = self.host.popup();
        (
            self.host.is_open(),
            list.selected.clone(),
            list.highlighted,
            self.is_focused,
            self.disabled,
            list.scroll.to_bits(),
            list.query.len(),
        )
    }
    /// The accessible value: the selected labels, or "no selection".
    fn accessible_value(&self) -> String {
        let labels = self.selected_labels();
        if labels.is_empty() {
            self.strings.no_selection.to_owned()
        } else {
            labels.join(", ")
        }
    }
}

impl Widget for Md3Select {
    fn ignores_position(&self) -> bool {
        true
    }
    crate::autofocus!(widget field autofocus);
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && !self.host.reveal_pending()
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
        Bind::wake(self.selected_bind.as_ref(), &wake);
        Bind::wake(self.indices_bind.as_ref(), &wake);
        self.status.set_wake(&wake);
    }
    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.set_label(label);
        }
        let mut changed = self.sync_selection_binds();
        if self.status.sync() {
            self.retained
                .mark(crate::widget_kit::field_status::STATUS_DIRTY);
        }
        // A select disabled by its setter reports no hover and no focus.
        self.interaction.tick(self.disabled);
        let mut fading = self.host.tick_reveal(dt);
        let live = self.fade.is_styled().then(|| self.interaction_state());
        fading |= self.fade.tick(|| live.unwrap_or_default(), dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        changed |= fading;
        changed
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.host.set_reveal_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let rect = self.body_rect(rect);
        crate::widget_kit::style::focus_ring(theme, rect, self.style_slot(), &self.style)
    }

    fn has_open_popup(&self) -> bool {
        self.host.is_open()
    }
    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        !self.disabled && !self.options().is_empty()
    }
    /// While the filter field takes the typed text, its caret: the host
    /// turns the input method (and the on-screen keyboard) on for it.
    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if !self.host.is_open() || !self.has_filter() {
            return None;
        }
        let anchor = self.host.event_anchor(self.body_rect(rect));
        Some(
            self.host
                .with_placed(anchor, self.host.viewport(), SelectList::caret_rect),
        )
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        self.sync_anchor();
        self.status.sync();
        // New metrics, strings or direction are a repaint: the paint is
        // retained.
        if self.metrics != ctx.ui_metrics
            || !std::ptr::eq(self.strings, ctx.strings())
            || self.rtl != ctx.is_rtl()
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.rtl = ctx.is_rtl();
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        self.sync_option_ids();
        self.sync_list();
        let state = self.interaction_state();
        if self
            .fade
            .sync(self.style_slot(), &self.style, ctx, || state)
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        // A rebuild of an open select with the same id opens again. The list
        // is on the overlay: the box is always the header.
        self.host.layout_popup(engine, ctx);
        if self.disabled || self.options().is_empty() {
            self.close();
        }
        let mut style = self.flex_style();
        style.flex_shrink = 0.0;
        style.padding_left = CssValue::Dp(0.0);
        style.padding_right = CssValue::Dp(0.0);
        let metrics = self.metrics;
        let header = self.header_source();
        let density = self.density;
        // Key = everything the closure captures (metrics stay with the engine).
        let support = self.status.support_text().map(str::to_owned);
        let key = iron_engine_core::layout::layout_key(&(&header, density, &support));
        // Header text (label, selection, placeholder) and density are the
        // whole input beside `style` and `ctx`, and they are all in `key`.
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_keyed_height_node(&style, ctx, key, || {
                move |width| {
                    header_row_height(&metrics, &header.at(&metrics, width), width, density)
                        + crate::widget_kit::field_status::support_row_height(
                            metrics,
                            support.as_deref(),
                            None,
                            width,
                        )
                }
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let rect = self.body_rect(rect);
        let s = theme.scheme();
        let mut r =
            crate::widget_kit::style::resolve(theme, self.style_slot(), &self.style, rect.height);
        let mix = self.state_mix(theme, rect.height);
        // An invalid select paints its outline in the error color, as the
        // outlined text field does.
        if self.status.is_invalid() && !self.disabled {
            let width = r.border.map_or(1.0, |b| b.1.max(1.0));
            r.border = Some((s.error, width));
        }
        let focus = self.is_focused.then(|| {
            let indicator = theme.focus_indicator();
            let color = if self.status.is_invalid() {
                s.error
            } else {
                indicator.color(s.primary)
            };
            (color, indicator.width)
        });
        if !mix.is_empty() {
            // A state patch goes over what the header paints for its state:
            // its border replaces the focused outline.
            if focus.is_some() {
                r.border = focus;
            }
            mix.apply(&mut r);
        }
        let mut body =
            crate::widget_kit::style::paint_surface(theme, &r, rect, clip.intersect(rect), 1.0);
        if let Some((color, width)) = focus.filter(|_| mix.is_empty()) {
            body.border_color = color.to_linear_f32_rgba();
            body.notch_data[2] = width;
        }
        out.push(body);
        // Search matches in the label.
        let marks = self.header_marks();
        if !marks.is_empty() {
            let style = self.metrics.type_style(TypeRole::BodyLarge);
            let header = self.header_rect(rect);
            let (background, _) = crate::search_highlight::mark_colors(theme);
            let clip = self.header_clip(header, clip).to_array();
            for (line, range, top) in self.header_lines(header, &style) {
                let rel = crate::search_highlight::line_marks(&marks, range);
                crate::search_highlight::push_mark_boxes(
                    out,
                    &line,
                    &rel,
                    self.line_x(header, &line, &style),
                    top,
                    style.line_height,
                    &style,
                    clip,
                    background,
                );
            }
        }
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.status.is_empty() {
            let body = self.body_rect(rect);
            self.status.paint_row(
                self.metrics,
                rect,
                body.y + body.height,
                clip,
                theme,
                self.disabled,
                self.rtl,
                out,
            );
        }
        let rect = self.body_rect(rect);
        // The text reads over the fill that is painted (the theme or the
        // instance may have changed it).
        let foreground =
            crate::widget_kit::style::resolve(theme, self.style_slot(), &self.style, rect.height)
                .on_fill;
        let color = self
            .state_mix(theme, rect.height)
            .content(if self.disabled {
                foreground.with_alpha(97)
            } else {
                foreground
            })
            .to_linear_f32_rgba();
        let clip = clip.intersect(rect).to_array();
        let arrow = if self.status.is_invalid() && !self.disabled {
            theme.scheme().error.to_linear_f32_rgba()
        } else {
            color
        };
        out.push(TextDrawCommand::icon(
            if self.host.is_open() {
                md3_icons::Md3IconPaths::ARROW_DROP_UP
            } else {
                md3_icons::Md3IconPaths::ARROW_DROP_DOWN
            },
            // At the end edge (the left in RTL).
            self.mirror(rect, rect.x + (rect.width - 36.0).max(0.0), 24.0),
            rect.y + (self.header_height(rect.width) - 24.0) * 0.5,
            24,
            arrow,
            clip,
        ));
        let header = self.header_rect(rect);
        let header_style = self.metrics.type_style(TypeRole::BodyLarge);
        // Header "label: value", with the search matches of the label
        // as runs of their own.
        let marks = self.header_marks();
        let (_, marked) = crate::search_highlight::mark_colors(theme);
        let header_clip = self
            .header_clip(header, LayoutRect::new(clip[0], clip[1], clip[2], clip[3]))
            .to_array();
        for (line, range, top) in self.header_lines(header, &header_style) {
            let rel = crate::search_highlight::line_marks(&marks, range);
            crate::search_highlight::push_marked_runs(
                out,
                &line,
                &rel,
                self.line_x(header, &line, &header_style),
                top + 0.5 * header_style.line_height + header_style.size as f32 * (3.0 / 7.0),
                &header_style,
                color,
                marked,
                header_clip,
            );
        }
    }

    fn requires_ordered_paint(&self) -> bool {
        self.host.visible()
    }
    fn ordered_paint(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.host
            .ordered_popup_paint_themed(clip, theme, primitives, text, overlay, out);
    }
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.host
            .paint_popup(self.body_rect(rect), clip, theme, out);
    }
    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.host
            .paint_popup_text(self.body_rect(rect), clip, theme, out);
    }
    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<iron_engine_core::core::interaction::WidgetHitBox>,
        _boxes: &mut LayoutBoxes,
    ) {
        self.host.popup_hit_boxes(self.body_rect(rect), clip, hits);
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let rect = self.body_rect(rect);
        let before = self.event_state();
        let hot = (self.hovered, self.host.popup().hover);
        // The hover is read only by the style of the hovered state.
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                self.hovered = !self.disabled
                    && self
                        .host
                        .event_anchor(rect)
                        .contains_point(event.client_x, event.client_y);
            }
            DomEventKind::PointerLeave | DomEventKind::PointerCancel => self.hovered = false,
            _ => {}
        }
        let response = self.handle_event_inner(event, rect);
        if hot != (self.hovered, self.host.popup().hover)
            && (self.fade.is_styled() || self.host.popup().rows_fade.is_styled())
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let after = self.event_state();
        if (before.0, &before.1, before.4) != (after.0, &after.1, after.4) {
            // Open state, selection (the header text) and disabled move the box.
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT | Dirty::TICK);
        } else if before != after {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        // The select has no pressed state: a press opens the list.
        self.interaction.observe(
            event,
            crate::widget_kit::interaction_events::InteractionSnapshot::new(
                self.hovered,
                false,
                self.is_focused,
            ),
            self.disabled,
            None,
        );
        response
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let open = self.host.is_open();
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::ComboBox, rect)
            .with_label(self.accessible_label())
            .with_value(self.accessible_value())
            .with_has_popup(AccessibleHasPopup::ListBox)
            .with_expanded(open)
            .with_description(self.accessible_description.clone())
            .with_disabled(self.disabled)
            .with_focusable(self.is_focusable())
            .with_focused(self.is_focused && self.is_focusable());
        // While the filter holds text the combobox is the APG editable
        // combobox: its value is the typed text, so the reader hears it
        // where the focus is, and the result count is announced.
        let list = self.host.popup();
        if open && list.filter && !list.query.is_empty() {
            node.value = Some(list.query.clone());
        }
        node = self.status.annotate(node);
        if open {
            node.active_descendant = self
                .highlighted_index()
                .and_then(|i| self.option_ids.get(i).copied());
            // The combobox controls its list (`aria-controls`).
            node.controls = vec![self.listbox_id];
        }
        Some(node)
    }
    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        if !self.host.is_open() {
            return Vec::new();
        }
        let anchor = self.host.event_anchor(rect);
        // The APG combobox and listbox: a `ListBox` under the combobox, a
        // `Group` per section inside it, and the options inside their group
        // (or the list box). Only the rows the list shows, cut to the list:
        // the others lie outside the window until it scrolls; their
        // position still counts every option shown. The filter text is the
        // combobox's value (see `accessibility_node`), not a node of its own:
        // the keyboard focus never leaves the combobox.
        self.host.with_placed(anchor, self.host.viewport(), |list| {
            let area = list.rows_rect();
            let mut nodes =
                vec![
                    AccessibleNode::new(self.listbox_id, AccessibilityRole::ListBox, area)
                        .with_label(self.accessible_label())
                        .with_multiselectable(list.multiple)
                        .with_disabled(self.disabled),
                ];
            // The group of each section row in `nodes`, emitted with its
            // first visible row (its header, or an option when the header
            // is scrolled away) and grown over its visible rows.
            let mut groups: Vec<(usize, usize)> = Vec::new();
            let mut group =
                |nodes: &mut Vec<AccessibleNode>, section: usize, bounds: LayoutRect| {
                    let at = match groups.iter().find(|(row, _)| *row == section) {
                        Some((_, at)) => *at,
                        None => {
                            let (Some(Row::Section { entry, ordinal }), at) =
                                (list.rows.get(section), nodes.len())
                            else {
                                return None;
                            };
                            let (Some(id), Some(Entry::Section(title, _))) = (
                                self.section_ids.get(*ordinal),
                                list.model.entries.get(*entry),
                            ) else {
                                return None;
                            };
                            nodes.push(
                                AccessibleNode::new(*id, AccessibilityRole::Group, bounds)
                                    .with_label(title.clone())
                                    .with_virtual_parent(self.listbox_id),
                            );
                            groups.push((section, at));
                            at
                        }
                    };
                    let node = nodes.get_mut(at)?;
                    let top = node.bounds.y.min(bounds.y);
                    let bottom = (node.bounds.y + node.bounds.height).max(bounds.y + bounds.height);
                    node.bounds.y = top;
                    node.bounds.height = bottom - top;
                    Some(node.id)
                };
            for row_index in list.visible_rows() {
                let bounds = list.row_rect(row_index).intersect(area);
                match list.rows.get(row_index) {
                    Some(Row::Option {
                        index,
                        rank,
                        section,
                    }) => {
                        let (Some(id), Some(option)) =
                            (self.option_ids.get(*index), list.model.options.get(*index))
                        else {
                            continue;
                        };
                        let parent = section
                            .and_then(|s| group(&mut nodes, s, bounds))
                            .unwrap_or(self.listbox_id);
                        nodes.push(
                            AccessibleNode::new(*id, AccessibilityRole::ListBoxOption, bounds)
                                .with_label(option.label.clone())
                                .with_description(option.supporting.clone())
                                .with_selected(list.is_selected(*index))
                                .with_position(rank + 1, list.shown)
                                .with_disabled(self.disabled || option.disabled)
                                .with_virtual_parent(parent),
                        );
                    }
                    Some(Row::Section { .. }) => {
                        group(&mut nodes, row_index, bounds);
                    }
                    Some(Row::Empty) => nodes.push(
                        AccessibleNode::new(self.empty_id, AccessibilityRole::StaticText, bounds)
                            .with_label(self.strings.autocomplete_no_results)
                            .with_virtual_parent(self.listbox_id),
                    ),
                    Some(Row::Divider) | None => {}
                }
            }
            nodes
        })
    }
}

impl Md3Select {
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.sync_anchor();
        if self.disabled {
            self.close();
            self.is_focused = false;
            return EventResponse::Ignored;
        }
        match event.kind {
            DomEventKind::Focus => {
                self.is_focused = true;
                self.host.set_focused(true);
                return EventResponse::Handled;
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let Some(index) = self.option_ids.iter().position(|id| *id == target) else {
                    return EventResponse::Ignored;
                };
                if activate {
                    self.commit(index);
                } else if self.host.popup().model.enabled(index) {
                    let list = self.host.popup_mut();
                    list.move_highlight(index);
                    let anchor = self.host.event_anchor(rect);
                    self.host.place(anchor);
                }
                return EventResponse::Consumed;
            }
            DomEventKind::Blur => {
                let was = self.host.is_open() || self.is_focused;
                self.is_focused = false;
                self.host.set_focused(false);
                self.close();
                return if was {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                };
            }
            _ => {}
        }
        if self.options().is_empty() {
            return EventResponse::Ignored;
        }
        self.sync_list();
        let anchor = self.host.event_anchor(rect);
        let key = match event.kind {
            DomEventKind::KeyDown { key_code, .. } => Some(key_code),
            _ => None,
        };
        if self.host.is_open() {
            // Header click: closes. The rest (clicks, wheel, keys, text,
            // Escape) is the list's, through the host.
            if matches!(event.kind, DomEventKind::Click)
                && anchor.contains_point(event.client_x, event.client_y)
            {
                self.close();
                return EventResponse::Consumed;
            }
            let response = self.host.route_event(event, rect);
            // Read first: `popup_mut` drops the placement the host just made
            // for the paint that follows.
            if let Some(index) = self.host.popup().chosen {
                self.host.popup_mut().chosen = None;
                self.commit(index);
                if self.host.is_open() {
                    let anchor = self.host.event_anchor(rect);
                    self.host.place(anchor);
                }
                return EventResponse::Consumed;
            }
            return response;
        }
        match &event.kind {
            DomEventKind::Click if anchor.contains_point(event.client_x, event.client_y) => {
                self.open();
                EventResponse::Consumed
            }
            // Typing on the closed select opens it: into the filter field,
            // or to the first option starting with the typed character.
            DomEventKind::TextInput(text) if self.host.popup().accepts_text(text) => {
                self.open();
                self.host.popup_mut().type_text(text);
                let anchor = self.host.event_anchor(rect);
                self.host.place(anchor);
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: vk::ArrowUp | vk::ArrowDown,
                ..
            } => {
                // Closed: opens from the current selection, the highlight on
                // the next (or last) enabled option in that direction.
                let down = key == Some(vk::ArrowDown);
                self.open();
                let list = self.host.popup();
                let from = list
                    .valid_selection()
                    .first()
                    .and_then(|i| list.option_row(*i));
                let target = match from {
                    Some(row) if down => list.next_enabled(row).or(list.highlighted),
                    Some(row) => list.prev_enabled(row).or(list.highlighted),
                    None if down => list.first_enabled(),
                    None => list.last_enabled(),
                };
                if let Some(index) = target {
                    self.host.popup_mut().move_highlight(index);
                }
                let anchor = self.host.event_anchor(rect);
                self.host.place(anchor);
                EventResponse::Consumed
            }
            _ if crate::widget_kit::expressive_support::activation_key(event).is_key() => {
                // A held Enter or Space opens the list once; its repeats do
                // nothing.
                if !crate::widget_kit::expressive_support::is_activation_repeat(event) {
                    self.open();
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn many(count: usize) -> SelectList {
        let mut list = SelectList::new(SelectModel::new((0..count).map(|n| format!("Item {n}"))));
        list.filter = true;
        list
    }

    #[test]
    fn a_filter_keystroke_reuses_the_measured_options() {
        let mut list = many(10_000);
        let full = list.measure(280.0);
        assert_eq!(list.wraps, 10_000, "each option is measured once");
        assert!(list.type_text("12"));
        let filtered = list.measure(280.0);
        assert!(filtered < full, "{filtered} < {full}");
        assert!(list.type_text("3"));
        list.measure(280.0);
        list.handle_key(vk::Backspace, &DomEvent::new(DomEventKind::Focus));
        list.measure(280.0);
        assert_eq!(list.wraps, 10_000, "filtering wraps nothing again");
        // What sizes a row measures again: the width, the metrics, the mode
        // and new items.
        list.measure(200.0);
        let after_width = list.wraps;
        assert!(after_width > 10_000, "a new width measures again");
        list.measure(200.0);
        assert_eq!(list.wraps, after_width);
        list.multiple = true;
        list.invalidate();
        list.measure(200.0);
        assert!(list.wraps > after_width, "the mode measures again");
        let before_items = list.wraps;
        list.query.clear();
        list.set_model(SelectModel::new(["A", "B"]));
        list.measure(200.0);
        assert_eq!(list.wraps, before_items + 2, "new items measure again");
    }

    #[test]
    fn the_index_error_names_the_index_and_the_length() {
        let mut s = Md3Select::new("City", ["Lisbon", "Porto"]).with_multiple(true);
        assert_eq!(
            s.set_selected_indices(&[1, 4, 7]),
            Err(SelectIndexError { index: 4, len: 2 })
        );
        assert_eq!(
            s.set_selected_index(Some(2)),
            Err(SelectIndexError { index: 2, len: 2 })
        );
        assert!(s.selected_indices().is_empty(), "nothing changed");
        assert_eq!(
            SelectIndexError { index: 4, len: 2 }.to_string(),
            "Index 4 is outside the 2 items"
        );
    }
}
