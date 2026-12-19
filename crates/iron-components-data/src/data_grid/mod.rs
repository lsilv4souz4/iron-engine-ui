//! # Data grid
//!
//! `Md3DataGrid`:
//!
//! - typed columns ([`Column`]): sortable, fixed, flexible or
//!   automatic width (with minimum and maximum), alignment, formatter and cell with
//!   its own widget;
//! - data through [`RowProvider`] (size, stable key, cell value and the
//!   lazy-loading signal), with the in-memory adapter
//!   [`VecRowProvider`];
//! - multi-column sorting (click on the header; Shift+click adds a key),
//!   stable, over a permutation: the data does not move and no row is
//!   mounted beyond the visible window;
//! - optional [`Md3Paginator`] over [`Pagination`];
//! - selection by row (single) or with a checkbox column (multiple, with a
//!   tri-state "select all" on the page);
//! - empty and loading states (`Md3Skeleton` rows);
//! - virtualized body over `VirtualList` (fixed row height) and
//!   pinned header.
//!
//! Level 2:
//!
//! - resize columns by dragging the header edge or with
//!   Shift+Left/Right on the focused header, between `min_width` and
//!   `max_width`;
//! - reorder by dragging the header or with Ctrl+Shift+Left/Right;
//! - columns pinned to the left and right: each row (header, quick filter
//!   and body) has three bands, and only the middle one scrolls horizontally,
//!   pixel-synchronized (one shared paint offset);
//!   Shift+wheel, the horizontal wheel and the scrollbar move the band;
//! - per-column filter ([`ColumnFilter`]: text, number range, set
//!   of values, date range) in an `Md3Popover` opened from the column menu
//!   (`Md3MenuButton`: filter, pin, hide, clear filter, show
//!   all), and the optional quick-filter row;
//! - [`ColumnState`] (widths, order, pinning, hidden columns, sorting and
//!   filters) goes out and back through the in-house text codec.
//!
//! The filter combines with sorting and pagination; the filtered count is
//! announced.
//!
//! Material 3 look: rows as list items with a state layer,
//! header in `surface_container_low`, sort arrow that rotates with a
//! spring, thin dividers and no vertical border (only that of the pinned bands).
//!
//! APG grid keyboard: a single tab stop; arrows move cell by
//! cell (the header is row 0), Home/End within the row, Ctrl+Home and
//! Ctrl+End, PageUp/PageDown, Space selects the row (on the checkbox column
//! header, all), Enter on the header sorts, Alt+Down opens the
//! column menu, Ctrl+A selects the page. Roles `Grid`, `Row`,
//! `ColumnHeader` and `GridCell` with row and column indices (the column is the
//! position among the visible ones, in display order, counting the pinned ones),
//! `aria-sort` and the row count in the description (and announced when it
//! changes).

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use md3_design::motion::{CalendarDate, SpringPreset};

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleLive, AccessibleNode, AccessibleSort, AccessibleToggled,
};
use iron_engine_core::core::anchored::{AnchorAlign, AnchorSide};
use iron_engine_core::core::dirty::{Dirty, Retained, RetainedContainer};
use iron_engine_core::core::drag_drop::{drag_target, drag_threshold_dp, release_unrouted_drag};
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{
    fill, CalendarLocale, DateFormat, Locale, NumberFormat, PluralCategory, UiStrings,
};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::data_grid_model::{
    cell_edit_text, editor_for_value, parse_cell_text, parse_delimited, resolve_widths,
    to_delimited, Accumulator, Aggregate, CellEdit, CellEditor, CellValueParseError, ColumnFilter,
    ColumnPin, ColumnState, ColumnStateEntry, EditHistory, FilterKind, PreparedFilter, TextMatch,
    WidthRequest,
};
use crate::paginator::Md3Paginator;
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::inputs::{Md3Select, Md3TextField};
use iron_controls::list::ListSelection;
use iron_controls::menus::menu::Md3MenuItem;
use iron_controls::menus::menu_button::Md3MenuButton;
use iron_controls::popover::{Md3Popover, PopoverController, PopoverTrigger};
use iron_controls::selection::{CheckState, Md3Checkbox};
use iron_controls::skeleton::Md3Skeleton;
use iron_controls::text::Md3Text;
use iron_controls::virtual_list::{ItemExtent, VirtualItemProvider, VirtualList};
use iron_controls::widget_kit::expressive_support::{
    state_layer, styled_label_command, styled_text_width, ExpressiveSpring,
};
use iron_controls::widget_kit::pagination::Pagination;

pub(crate) mod accessibility;
mod cards;
mod cell;
mod cells;
mod clipboard;
mod column;
mod columns;
mod editing;
use editing::KeyedHistory;
mod export_xlsx;
mod filters;
mod grouping;
mod keyboard;
mod layout;
mod provider;
mod row_drag;
mod sort;
mod style;
mod view_model;
mod widget;
mod xlsx;

pub use crate::grid_common::{GridExportError, GridExportFormat};
use cards::*;
pub use cards::{DataGridView, CARD_GAP_DP, CARD_MIN_DP};
pub use cell::*;
pub use cells::*;
pub use column::*;
use filters::*;
pub use grouping::PreparedGrouping;
pub use provider::*;
pub use row_drag::GridRowDrag;
pub use sort::*;
pub(crate) use style::*;
use view_model::*;
pub use xlsx::{column_name, excel_serial, XlsxSheet};

/// Width of the checkbox column.
pub const CHECKBOX_COLUMN_DP: f32 = 56.0;
const CHECK_DP: f32 = 18.0;
pub(crate) const ARROW_DP: f32 = 18.0;
pub(crate) const CELL_PAD: f32 = 16.0;
/// Space of the menu button at the end of each header (with the menu on).
const MENU_DP: f32 = 40.0;
/// Half width of the header edge strip that resizes.
const RESIZE_GRIP: f32 = 5.0;
/// Step of keyboard resizing.
const KEY_RESIZE_STEP: f32 = 16.0;
/// Thickness of the horizontal scrollbar.
const HSCROLL_DP: f32 = 8.0;
const FILTER_ICON_DP: f32 = 16.0;
const CHECK_PATH: &str = "M9 16.17L4.83 12L3.41 13.41L9 19L21 7L19.59 5.59Z";
const CHEVRON_DP: f32 = 18.0;
const CHEVRON_RIGHT_PATH: &str = "M10 6L8.59 7.41L13.17 12L8.59 16.59L10 18L16 12Z";
const CHEVRON_DOWN_PATH: &str = "M16.59 8.59L12 13.17L7.41 8.59L6 10L12 16L18 10Z";
/// Indent per group level.
const GROUP_INDENT_DP: f32 = 20.0;
const FILTER_PATH: &str = "M10 18h4v-2h-4v2zM3 6v2h18V6H3zm3 7h12v-2H6v2z";
const ARROW_POINTS: [(f32, f32); 9] = [
    (4.0, 12.0),
    (5.41, 13.41),
    (11.0, 7.83),
    (11.0, 20.0),
    (13.0, 20.0),
    (13.0, 7.83),
    (18.58, 13.42),
    (20.0, 12.0),
    (12.0, 4.0),
];

/// Default overscan of the column window (columns on each side).
pub const COLUMN_OVERSCAN: usize = 2;

/// Height of the grid body rows (and of the treegrid).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RowHeight {
    /// All rows with this height in dp (the default uses the metrics one).
    Fixed(f32),
    /// Height per row: [`RowProvider::row_height_hint`] or `estimate`,
    /// corrected by the measurement of the mounted rows.
    Variable {
        /// Estimate of each row's height, in dp, until the mounted rows are measured.
        estimate: f32,
    },
}

// ------------------------------------------------------------ menu, filtro

/// Requests from the inner widgets (menus, filters) to the grid, handled
/// after the event dispatch.
#[derive(Debug, Clone, PartialEq)]
enum GridCommand {
    /// Item `id` of the data column menu.
    Menu(usize, String),
    /// Text of the column's quick-filter row.
    QuickFilter(usize, String),
    ApplyFilter,
    ClearFilterDraft,
    /// Search within the set filter (Enter in the search field).
    FilterSearch(String),
    /// Bar button: switches the view.
    View(DataGridView),
    /// Sort menu of the cards: data column.
    SortBy(usize),
}

/// Failure reported by [`Md3DataGrid::with_on_error`]. The grid announces
/// it in its layout language; [`to_string_in`](Self::to_string_in) gives the
/// full message in any language and [`source`](std::error::Error::source)
/// the underlying error.
///
/// Clones share the clipboard error. Two errors are equal when the variant
/// and the underlying error's text match.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum GridError {
    /// Reading or writing the clipboard failed.
    Clipboard(std::sync::Arc<iron_controls::widget_kit::services::ServiceError>),
    /// The CSV or XLSX export from the grid's menu failed: refused before
    /// the save dialog opened, or later on the dialog thread (writing the
    /// chosen file, a dialog that fails late), reported on the next tick.
    /// A canceled dialog is not an error.
    Export(GridExportError),
    /// A cell could not be written (edit, paste, fill, undo or redo).
    Write(GridWriteError),
}

impl GridError {
    /// Message in the requested language: the underlying error's
    /// `to_string_in`.
    pub fn to_string_in(&self, locale: Locale) -> String {
        match self {
            Self::Clipboard(e) => e.to_string_in(locale),
            Self::Export(e) => e.to_string_in(locale),
            Self::Write(e) => e.to_string_in(locale),
        }
    }
}

impl std::fmt::Display for GridError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for GridError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Clipboard(e) => Some(e.as_ref()),
            Self::Export(e) => Some(e),
            Self::Write(e) => Some(e),
        }
    }
}

impl PartialEq for GridError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Clipboard(a), Self::Clipboard(b)) => a.to_string() == b.to_string(),
            (Self::Export(a), Self::Export(b)) => a == b,
            (Self::Write(a), Self::Write(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for GridError {}

/// Why a cell edit was not written ([`GridError::Write`]); the cell keeps
/// the value it had.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GridWriteError {
    /// The row of a stored edit (undo, redo) no longer exists.
    RowMissing,
    /// The provider refused the value ([`RowProvider::set_cell`]). The
    /// message is the provider's; the known ones of [`VecRowProvider`]
    /// are translated ([`localize_provider_error`]), any other is shown as
    /// written.
    Refused(String),
}

impl GridWriteError {
    /// Message in the requested language (`grid_row_missing` and the
    /// provider keys of `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        match self {
            Self::RowMissing => UiStrings::of(locale).grid_row_missing.to_string(),
            Self::Refused(message) => localize_provider_error(message, locale),
        }
    }
}

impl std::fmt::Display for GridWriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for GridWriteError {}

/// Maximum wait of the deferred Ctrl+V for the `paste` event, in seconds.
pub const PASTE_WAIT_SECS: f32 = 0.5;

/// What the save-dialog thread sends back to the UI thread after a menu
/// export (a canceled dialog sends nothing).
enum ExportOutcome {
    /// The file was written.
    Saved(std::path::PathBuf),
    /// Writing the file, or a dialog that failed late.
    Failed(GridExportError),
}

/// Export outcomes sent from the save-dialog thread to the UI thread.
type ExportInbox = std::sync::Arc<std::sync::Mutex<Vec<ExportOutcome>>>;

/// Callback of [`Md3DataGrid::with_on_error`].
pub type GridErrorCallback = Rc<dyn Fn(&GridError)>;

/// How many values the set filter shows at once. The rest
/// stay in the draft; the count appears and the search reaches them.
const FILTER_VALUES_SHOWN: usize = 200;

type CommandQueue = Rc<RefCell<Vec<GridCommand>>>;

/// Filter draft being edited in the popover.
#[derive(Debug, Default)]
struct FilterDraft {
    column: usize,
    mode: Option<TextMatch>,
    text: String,
    min: String,
    max: String,
    values: Vec<(String, bool)>,
    /// State of the "set of values" checkboxes (in the order of `values`).
    checks: Vec<iron_engine_core::core::graph::Signal<CheckState>>,
    /// Indices into `values` of the checkboxes shown (in the order of `checks`).
    shown: Vec<usize>,
    /// Search within the set filter.
    search: String,
    from: String,
    to: String,
}

impl FilterDraft {
    /// State of each value: the shown checkboxes rule; those hidden by the
    /// search keep their last state.
    fn current_on(&self) -> Vec<bool> {
        let mut on: Vec<bool> = self.values.iter().map(|(_, on)| *on).collect();
        for (check, &index) in self.checks.iter().zip(&self.shown) {
            if let (Some(slot), Some(state)) = (on.get_mut(index), check.try_get()) {
                *slot = state == CheckState::Checked;
            }
        }
        on
    }

    /// Indices of the values that match the search (case-insensitive).
    fn matching(&self) -> Vec<usize> {
        let needle = self.search.trim().to_lowercase();
        self.values
            .iter()
            .enumerate()
            .filter(|(_, (v, _))| needle.is_empty() || v.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }
}

/// Drag in progress on the header or on the scrollbar.
#[derive(Debug, Clone, Copy, PartialEq)]
enum HeaderDrag {
    /// Edge of data column `dc`: initial width and initial x.
    Resize {
        dc: usize,
        start_x: f32,
        start_w: f32,
    },
    /// Press on the header that has not yet passed the slop.
    Pending { dc: usize, start_x: f32 },
    /// Reordering: the dragged column and the current x.
    Reorder { dc: usize, x: f32 },
    /// Horizontal scrollbar.
    Scroll { start_x: f32, start_scroll: f32 },
    /// Press on page row `view` that has not yet passed the slop.
    RowPending { view: usize, start: (f32, f32) },
    /// Dragging page row `view`; the pointer is at `y`.
    RowMove { view: usize, y: f32 },
}

/// Items of a column's menu.
fn column_menu_items(
    column: &Column,
    pin: ColumnPin,
    filtered: bool,
    grouped: bool,
    s: &UiStrings,
) -> Vec<Md3MenuItem> {
    let mut items = Vec::new();
    if column.filter.is_some() {
        items.push(Md3MenuItem::new("filter", s.grid_filter_menu_item));
        if filtered {
            items.push(Md3MenuItem::new("clear-filter", s.grid_clear_filter_item));
        }
    }
    if pin != ColumnPin::Left {
        items.push(Md3MenuItem::new("pin-left", s.grid_pin_left));
    }
    if pin != ColumnPin::Right {
        items.push(Md3MenuItem::new("pin-right", s.grid_pin_right));
    }
    if pin != ColumnPin::None {
        items.push(Md3MenuItem::new("unpin", s.grid_unpin));
    }
    if grouped {
        items.push(Md3MenuItem::new("ungroup", s.grid_ungroup));
    } else {
        items.push(Md3MenuItem::new("group", s.grid_group_column));
    }
    items.push(Md3MenuItem::new("hide", s.grid_hide_column));
    items.push(Md3MenuItem::new("show-all", s.grid_show_all_columns));
    items.push(Md3MenuItem::new("export", s.grid_export_csv_item));
    items.push(Md3MenuItem::new("export-xlsx", s.grid_export_xlsx_item));
    items
}

// ------------------------------------------------------------------- grade

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BodyState {
    Rows,
    Empty,
    Loading,
}

type SelectionCallback = Rc<dyn Fn(&[u64])>;
type SortCallback = Rc<dyn Fn(&[SortKey])>;
type RowCallback = Rc<dyn Fn(usize)>;
/// `(from, to)` provider rows after a row move.
type RowMoveCallback = Rc<dyn Fn(usize, usize)>;
type ColumnStateCallback = Rc<dyn Fn(&ColumnState)>;
type CellEditCallback = Rc<dyn Fn(&[CellEdit])>;

/// Material 3 data grid (see the module).
pub struct Md3DataGrid {
    id: WidgetId,
    /// Style of the grid container (height, margins, etc.).
    pub style: FlexDivStyle,
    /// `[header, quick filter?, body, pager?]`.
    content: Vec<Box<dyn Widget>>,
    /// The grid's own node only stacks `content` (its style, the CSS
    /// context and the child ids are the whole key), so it is retained.
    retained: RetainedContainer,
    /// The body list while the body shows the empty or loading state.
    parked: Option<Box<dyn Widget>>,
    body_state: BodyState,
    data: Rc<RefCell<GridData>>,
    columns: Rc<Vec<Column>>,
    sort: Vec<(usize, SortDirection)>,
    arrows: Vec<ExpressiveSpring>,
    mode: ListSelection,
    selected: BTreeSet<u64>,
    page_selected: usize,
    paginated: Option<(usize, Vec<usize>)>,
    paginator_changes: u64,
    focus_row: usize,
    focus_col: usize,
    focused: bool,
    hovered: Option<usize>,
    /// State style of the rows set on this grid.
    item_style: iron_controls::widget_kit::style::StyleOverride,
    /// State style of the cards (card view) set on this grid.
    card_style: iron_controls::widget_kit::style::StyleOverride,
    /// Style change of the hovered or keyboard-current row or card.
    items_fade: iron_controls::widget_kit::state_fade::ItemFade<usize>,
    /// Ids of the headers per data column; the last one is the checkbox's.
    header_ids: Vec<WidgetId>,
    row_ids: HashMap<u64, WidgetId>,
    /// By (row key, data column or `usize::MAX` for the checkbox).
    cell_ids: HashMap<(u64, usize), WidgetId>,
    /// Inverse of `cell_ids`, for activation by screen reader in O(1).
    id_cells: HashMap<WidgetId, (u64, usize)>,
    /// Rectangles of the grid columns in the header (the middle ones already with the
    /// scroll; they may leave the band).
    col_rects: Vec<LayoutRect>,
    header_rect: LayoutRect,
    /// Middle band on screen: x and width.
    mid_band: (f32, f32),
    label: String,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    /// Text without occupancy; `None` uses the theme locale's text.
    empty_text: Option<String>,
    /// Builds the empty state shown when there are no rows, in
    /// place of the text (`with_empty_state`).
    empty_state: Option<std::rc::Rc<dyn Fn() -> iron_controls::empty_state::Md3EmptyState>>,
    /// Fixed texts of the theme locale (set in layout).
    strings: &'static UiStrings,
    /// The layout locale of `strings`, for the messages of the
    /// errors handed to `on_error` (`to_string_in`).
    ui_locale: Locale,
    loading: bool,
    loading_rows: usize,
    metrics: UiMetrics,
    row_height: f32,
    header_height: f32,
    last_sort_micros: u64,
    /// Opt-in: sorts and groups with `par_sort_by` above
    /// [`PARALLEL_SORT_THRESHOLD`] rows (see `set_parallel_sort`).
    parallel_sort: bool,
    on_selection: Option<SelectionCallback>,
    on_sort: Option<SortCallback>,
    on_row_activate: Option<RowCallback>,
    /// Row drag enabled; told after every move.
    row_drag: Option<RowMoveCallback>,
    on_column_state: Option<ColumnStateCallback>,
    // Level 2
    /// Display order of the data columns (all, including hidden).
    display: Vec<usize>,
    pins: Vec<ColumnPin>,
    hidden: Vec<bool>,
    user_widths: Vec<Option<f32>>,
    filters: Vec<Option<ColumnFilter>>,
    viewport_w: f32,
    column_menu: bool,
    quick_filter: bool,
    commands: CommandQueue,
    drag: Option<HeaderDrag>,
    suppress_click: bool,
    /// Column whose filter popover is open.
    filter_open: Option<usize>,
    filter_ctrl: PopoverController,
    filter_draft: Rc<RefCell<FilterDraft>>,
    /// Mounted menu buttons: (data column, id).
    menu_ids: Vec<(usize, WidgetId)>,
    widget_rects: HashMap<WidgetId, LayoutRect>,
    // Level 3
    editing: Option<EditSession>,
    history: KeyedHistory,
    /// Clipboard and export failures.
    on_error: Option<GridErrorCallback>,
    /// Ctrl+V waits for the text of the `paste` event (default on the web).
    deferred_paste: bool,
    /// Pending Ctrl+V: clipboard text at the moment of the key and time
    /// waited, in seconds.
    paste_wait: Option<(String, f32)>,
    /// Export outcomes the save-dialog thread sends back (the file written,
    /// or writing it failed); `tick` announces and reports them on the UI
    /// thread.
    export_outcomes: ExportInbox,
    /// Host wake, so a failure on the dialog thread is seen without polling.
    export_wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
    /// The wheel scrolled with the editor open; reposition it on the next tick.
    editor_follow: bool,
    /// Anchor of the range selection: (view row, 1 onward; column).
    anchor: Option<(usize, usize)>,
    /// The focused view row (1 onward) and the key of the row there when
    /// focus last moved or the data last settled; `refresh` follows that
    /// row by key when the provider's rows come and go.
    focus_key: Option<(usize, u64)>,
    /// Body selection drag in progress.
    selecting: bool,
    last_paste_micros: u64,
    grid_rect: LayoutRect,
    on_cell_edit: Option<CellEditCallback>,
    // Level 4
    group_by: Vec<usize>,
    expanded_groups: std::collections::HashSet<String>,
    last_group_micros: u64,
    /// Prepared groupings installed without grouping again.
    prepared_installs: u64,
    footer_rect: LayoutRect,
    footer_id: WidgetId,
    /// The footer aggregates match the current rows and values.
    footer_fresh: Cell<bool>,
    footer_computes: Cell<u64>,
    /// The footer row widget still shows a placeholder (built at layout).
    footer_widget_stale: bool,
    // Work counters (diagnostics).
    header_builds: u64,
    selection_recounts: u64,
    filter_scanned: u64,
    /// Rows (from the provider, in order) that passed the stored `filters`,
    /// with the provider size: a filter that only narrows reuses it.
    filter_cache: Option<FilterCache>,
    /// Columns mounted beyond the viewport on each side.
    column_overscan: usize,
    /// Horizontal scroll at the last window swap (hysteresis).
    win_scroll: f32,
    /// Requested height mode (`None` = the metrics' fixed default).
    row_height_mode: Option<RowHeight>,
    // Card view
    /// Requested view.
    view: DataGridView,
    /// The mounted content is the cards one.
    built_cards: bool,
    view_toggle: bool,
    responsive_cards: bool,
    /// Last window class seen in layout was `Compact`.
    compact: bool,
    card_title: Option<usize>,
    card_focus: usize,
    toolbar_id: Option<WidgetId>,
    toggle_ids: Option<(WidgetId, WidgetId)>,
    /// Wakes the grid when a reactive provider's rows change.
    list_changes: Option<iron_engine_core::core::prop::Bind<u64>>,
    /// Whole refreshes, for tests.
    refreshes: u64,
}

/// Result of the last filter.
#[derive(Debug, Clone)]
struct FilterCache {
    filters: Vec<Option<ColumnFilter>>,
    len: usize,
    rows: Vec<usize>,
}

/// `new` can only reject rows that `old` accepted: each column keeps the
/// filter, gains one, or extends the text of a "contains".
fn filters_narrow(old: &[Option<ColumnFilter>], new: &[Option<ColumnFilter>]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|(o, n)| match (o, n) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(o), Some(n)) if o == n => true,
            (Some(o), Some(n)) => matches!(
                (o.prepared(), n.prepared()),
                (
                    PreparedFilter::Text(TextMatch::Contains, a),
                    PreparedFilter::Text(TextMatch::Contains, b),
                ) if b.contains(a.as_str())
            ),
        })
}

/// Edit in progress.
#[derive(Debug, Clone)]
struct EditSession {
    /// Provider row and data column.
    row: usize,
    dc: usize,
    /// The row's key when the edit began, to find it again after the
    /// whole list is replaced ([`RowProvider::row_of_key`]).
    key: u64,
    /// The provider's row count when the edit began. A provider without
    /// ids ([`RowProvider::row_of_key`] is `None`) cannot say where the row
    /// went; a changed count means the row cannot be trusted any more.
    rows: usize,
    editor: CellEditor,
    /// Widget that receives the keyboard (the field or the picker).
    field: WidgetId,
    error: Option<String>,
}

/// Result of a paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PasteReport {
    /// Cells written (equal or changed).
    pub cells: usize,
    /// Values rejected (invalid text or validation).
    pub errors: usize,
    /// Cells skipped (read-only columns).
    pub skipped: usize,
}

impl std::fmt::Debug for Md3DataGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DataGrid")
            .field("id", &self.id)
            .field("columns", &self.columns.len())
            .field("rows", &self.row_count())
            .field("sort", &self.sort)
            .finish_non_exhaustive()
    }
}

impl Md3DataGrid {
    /// Grid with the `columns` and the row `provider`.
    /// ```
    /// use iron_components_data::data_grid::{CellValue, Column, VecRowProvider};
    /// use iron_components_data::data_grid::Md3DataGrid;
    ///
    /// let columns = vec![Column::new("name", "Name"), Column::new("age", "Age")];
    /// let rows = VecRowProvider::new(
    ///     ["name", "age"],
    ///     vec![vec![CellValue::Text("Ana".into()), CellValue::Number(31.0)]],
    /// );
    /// assert_eq!(rows.rows().len(), 1);
    /// let grid = Md3DataGrid::new(columns, rows);
    /// assert_eq!(grid.cell_value(0, "name"), CellValue::Text("Ana".into()));
    /// ```
    pub fn new(columns: Vec<Column>, provider: impl RowProvider + 'static) -> Self {
        Self::from_box(columns, Box::new(provider))
    }

    with_id_builder!();
    crate::virtual_widgets::item_style_builders!(
        item_style,
        with_item_style,
        set_item_style,
        "the rows"
    );
    crate::virtual_widgets::item_style_builders!(
        card_style,
        with_card_style,
        set_card_style,
        "the cards of the card view"
    );

    /// The slot and the instance style of the items in the current view:
    /// cards or rows.
    fn item_slot(
        &self,
    ) -> (
        md3_design::app_style::StyleSlot,
        &iron_controls::widget_kit::style::StyleOverride,
    ) {
        if self.built_cards {
            (
                md3_design::app_style::StyleSlot::DataGridCard,
                &self.card_style,
            )
        } else {
            (md3_design::app_style::StyleSlot::DataRow, &self.item_style)
        }
    }

    /// The row or card (view index) the keyboard is on while the focus shows.
    fn current_item(&self) -> Option<usize> {
        if !self.focused || !iron_engine_core::core::interaction::focus_visible() {
            return None;
        }
        if self.built_cards {
            Some(self.card_focus)
        } else {
            self.focus_row.checked_sub(1)
        }
    }

    /// The interaction state the style of the row or card `view` follows.
    fn item_state(&self, view: usize) -> md3_design::app_style::InteractionState {
        md3_design::app_style::InteractionState::REST
            .selected(self.is_row_selected(view))
            .hovered(self.hovered == Some(view))
            .focused(self.current_item() == Some(view))
    }

    /// The row or card the style change follows: the hovered one, else the
    /// keyboard-current one.
    fn hot_item(&self) -> Option<(usize, md3_design::app_style::InteractionState)> {
        let view = self.hovered.or_else(|| self.current_item())?;
        Some((view, self.item_state(view)))
    }

    /// The state style of the row or card `view`, `height` dp tall.
    fn item_mix(
        &self,
        theme: &ThemeManager,
        view: usize,
        height: f32,
    ) -> iron_controls::widget_kit::state_fade::StateMix {
        let (slot, local) = self.item_slot();
        self.items_fade
            .mix(theme, slot, local, height, view, || self.item_state(view))
    }

    /// Schedules a tick when the rows or cards have state patches, so their
    /// style follows a change of hover, focus or selection.
    fn note_item_state(&mut self) {
        if self.items_fade.is_styled() {
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Like [`Md3DataGrid::new`], with the provider already boxed.
    pub fn from_box(columns: Vec<Column>, provider: Box<dyn RowProvider>) -> Self {
        let change_signal = provider.change_signal();
        let metrics = UiMetrics::default();
        let columns = Rc::new(columns);
        let len = provider.len();
        let n = columns.len();
        let data = GridData {
            provider: AliasedProvider::new(provider, &columns),
            columns: columns.clone(),
            order: (0..len).collect(),
            page: 0..len,
            checkbox: false,
            locale: Locale::default(),
            calendar: CalendarLocale::for_locale(Locale::default()),
            strings: UiStrings::of(Locale::default()),
            auto_widths: Vec::new(),
            grid_cols: Vec::new(),
            bands: [0; 3],
            widths: vec![COLUMN_MIN_DP; n],
            scroll_x: Rc::new(Cell::new(0.0)),
            editing_cell: None,
            entries: None,
            groups: Vec::new(),
            footer: Vec::new(),
            win: 0..usize::MAX,
            win_left: 0.0,
            variable_rows: None,
            card: CardSpec::default(),
        };
        let arrows = columns
            .iter()
            .map(|_| ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, 0.01))
            .collect();
        let header_ids = (0..=n).map(|_| WidgetId::next()).collect();
        let mut grid = Self {
            id: WidgetId::next(),
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
            content: Vec::new(),
            retained: RetainedContainer::new(),
            parked: None,
            body_state: BodyState::Rows,
            data: Rc::new(RefCell::new(data)),
            sort: Vec::new(),
            arrows,
            mode: ListSelection::None,
            selected: BTreeSet::new(),
            page_selected: 0,
            paginated: None,
            paginator_changes: 0,
            focus_row: 1,
            focus_col: 0,
            focused: false,
            hovered: None,
            item_style: iron_controls::widget_kit::style::StyleOverride::NONE,
            card_style: iron_controls::widget_kit::style::StyleOverride::NONE,
            items_fade: iron_controls::widget_kit::state_fade::ItemFade::default(),
            header_ids,
            row_ids: HashMap::new(),
            cell_ids: HashMap::new(),
            id_cells: HashMap::new(),
            col_rects: Vec::new(),
            header_rect: LayoutRect::default(),
            mid_band: (0.0, 0.0),
            label: String::new(),
            label_bind: None,
            empty_text: None,
            empty_state: None,
            strings: UiStrings::of(Locale::default()),
            ui_locale: Locale::default(),
            loading: false,
            loading_rows: 5,
            metrics,
            row_height: metrics.row_height(52.0, 20.0, 16.0),
            header_height: metrics.row_height(56.0, 20.0, 18.0),
            last_sort_micros: 0,
            parallel_sort: false,
            on_selection: None,
            on_sort: None,
            on_row_activate: None,
            row_drag: None,
            on_column_state: None,
            display: (0..n).collect(),
            pins: columns.iter().map(|c| c.pin).collect(),
            hidden: columns.iter().map(|c| c.hidden).collect(),
            user_widths: vec![None; n],
            filters: vec![None; n],
            viewport_w: 0.0,
            column_menu: false,
            quick_filter: false,
            commands: Rc::new(RefCell::new(Vec::new())),
            drag: None,
            suppress_click: false,
            filter_open: None,
            filter_ctrl: PopoverController::new(),
            filter_draft: Rc::new(RefCell::new(FilterDraft::default())),
            menu_ids: Vec::new(),
            widget_rects: HashMap::new(),
            editing: None,
            history: KeyedHistory::new(200),
            anchor: None,
            focus_key: None,
            selecting: false,
            last_paste_micros: 0,
            grid_rect: LayoutRect::default(),
            on_cell_edit: None,
            group_by: Vec::new(),
            expanded_groups: std::collections::HashSet::new(),
            last_group_micros: 0,
            prepared_installs: 0,
            on_error: None,
            deferred_paste: cfg!(target_arch = "wasm32"),
            paste_wait: None,
            export_outcomes: ExportInbox::default(),
            export_wake: None,
            editor_follow: false,
            footer_rect: LayoutRect::default(),
            footer_id: WidgetId::next(),
            footer_fresh: Cell::new(false),
            footer_computes: Cell::new(0),
            footer_widget_stale: false,
            header_builds: 0,
            selection_recounts: 0,
            filter_scanned: 0,
            filter_cache: None,
            column_overscan: COLUMN_OVERSCAN,
            win_scroll: 0.0,
            row_height_mode: None,
            view: DataGridView::Table,
            built_cards: false,
            view_toggle: false,
            responsive_cards: false,
            compact: false,
            card_title: None,
            card_focus: 0,
            toolbar_id: None,
            toggle_ids: None,
            columns,
            list_changes: None,
            refreshes: 0,
        };
        if let Some(signal) = change_signal {
            grid.list_changes = Some(
                iron_engine_core::core::prop::Bind::new(
                    iron_engine_core::core::prop::Prop::Signal(signal),
                )
                .marking(grid.retained.handle(), Dirty::LAYOUT | Dirty::PAINT),
            );
        }
        grid.rebuild();
        grid
    }

    /// Applies what a reactive provider ([`ListRowProvider`])
    /// changed, without filtering and sorting every row again.
    ///
    /// * Rows changed in place, with no sorting or filter: those rows are
    ///   redrawn alone (totals and groups follow).
    /// * Anything else (sorting or a filter active, rows inserted, removed or
    ///   moved): the changed rows are filtered and placed in the order, the
    ///   others shift; mounted rows of unchanged keys are kept. With a
    ///   column of custom cells (built from the provider position), a change
    ///   of positions rebuilds the mounted rows.
    /// * A `Reset` (the provider fell behind) refreshes the grid.
    pub(super) fn sync_list_changes(&mut self) {
        use iron_engine_core::core::graph::{Changes, ListPatch};
        let Some(bind) = &self.list_changes else {
            return;
        };
        if bind.take().is_none() {
            return;
        }
        let changes = self.data.borrow_mut().provider.take_changes();
        let patches = match changes {
            None => return,
            Some(Changes::Patches(p)) => p,
            Some(_) => {
                // The whole list was replaced. The editor follows its
                // row by id when the provider has ids; otherwise it ends.
                self.find_edit_row_by_key();
                self.refresh();
                self.place_edit_row();
                return;
            }
        };
        self.filter_cache = None;
        let in_place = patches
            .iter()
            .all(|x| matches!(x, ListPatch::Update { .. }));
        let ordered = !self.sort.is_empty() || self.filters.iter().any(Option::is_some);
        if !in_place || ordered {
            let before = self.visible_row_count();
            self.shift_edit_row(&patches);
            let Some(changed) = self.patch_order(&patches) else {
                self.refresh();
                return;
            };
            self.update_page();
            self.sync_body(false);
            self.compute_footer();
            self.refresh_footer();
            self.focus_row = self.focus_row.min(self.page_range().len());
            let custom_cells = self.columns.iter().any(|c| c.cell.is_some());
            if !self.group_by.is_empty() || self.built_cards || (custom_cells && !in_place) {
                self.invalidate_rows();
            } else if let Some(body) = self.body_mut() {
                body.reorder(&changed);
            }
            if self.visible_row_count() != before {
                self.announce_count();
            }
            self.place_edit_row();
            return;
        }
        if self.group_by.is_empty() {
            self.compute_footer();
            self.refresh_footer();
            if self.built_cards {
                self.invalidate_rows();
            } else if let Some(body) = self.body_mut() {
                body.apply_changes(&patches);
            }
        } else {
            self.apply_grouping();
            self.update_page();
            self.invalidate_rows();
        }
    }

    /// Rows the body has built so far (the window's rows and every
    /// row rebuilt since), for tests and diagnostics.
    pub fn row_build_count(&self) -> u64 {
        self.content
            .iter()
            .find_map(|c| c.as_any().downcast_ref::<VirtualList>())
            .map_or(0, VirtualList::build_count)
    }

    /// Times the grid was refreshed whole (filter, sort, pages).
    pub fn refresh_count(&self) -> u64 {
        self.refreshes
    }

    // ------------------------------------------------------------ builders

    /// Accessible name of the grid, announced by screen readers: a fixed
    /// text or a signal the grid follows.
    pub fn with_label(
        mut self,
        label: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = label;
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// Fixed height of the grid (default: 100% of the parent).
    pub fn with_height(mut self, height: f32) -> Self {
        self.style.height = CssValue::Dp(height);
        self
    }

    /// Height of the body rows. The default is fixed by the theme's
    /// density; `Fixed(h)` fixes `h` dp; `Variable { estimate }` measures each
    /// mounted row (hint [`RowProvider::row_height_hint`] or `estimate`).
    pub fn with_row_height(mut self, height: RowHeight) -> Self {
        self.row_height_mode = Some(height);
        self.apply_row_height();
        if self.built_cards {
            return self;
        }
        let body = self.build_body();
        let bi = self.body_index();
        match self.parked.as_mut() {
            Some(parked) => *parked = body,
            None => {
                if let Some(slot) = self.content.get_mut(bi) {
                    *slot = body;
                }
            }
        }
        self.refresh_footer();
        self
    }

    /// Height mode of the rows.
    pub fn row_height_mode(&self) -> RowHeight {
        self.row_height_mode
            .unwrap_or(RowHeight::Fixed(self.row_height))
    }

    /// Height of the rows: the requested mode or the metrics default.
    /// In a touch window (size class Compact) a row
    /// is at least a touch target tall, whatever height the app asked for;
    /// with a pointer the requested height stays.
    fn apply_row_height(&mut self) {
        let base = self.metrics.row_height(52.0, 20.0, 16.0);
        let floor = if self.compact {
            self.metrics.components().touch_target
        } else {
            0.0
        };
        let (h, variable) = match self.row_height_mode {
            None => (base.max(floor), None),
            Some(RowHeight::Fixed(h)) => (finite_dp(h, base).max(floor), None),
            Some(RowHeight::Variable { estimate }) => {
                let e = finite_dp(estimate, base).max(floor);
                (e, Some(e))
            }
        };
        self.row_height = h;
        self.data.borrow_mut().variable_rows = variable;
    }

    /// `Single`: Space or click selects the row; `Multi`: checkbox column
    /// with "select all" on the page.
    pub fn with_selection(mut self, mode: ListSelection) -> Self {
        self.mode = mode;
        self.data.borrow_mut().checkbox = mode == ListSelection::Multi;
        self.rebuild();
        self
    }

    /// Pagination with `page_size` rows per page and the offered sizes.
    pub fn with_pagination(
        mut self,
        page_size: usize,
        sizes: impl IntoIterator<Item = usize>,
    ) -> Self {
        self.paginated = Some((page_size.max(1), sizes.into_iter().collect()));
        self.rebuild();
        self
    }

    /// Locale for number and date formatting (and the calendar).
    pub fn with_locale(mut self, locale: Locale) -> Self {
        {
            let mut data = self.data.borrow_mut();
            data.locale = locale;
            data.calendar = CalendarLocale::for_locale(locale);
        }
        self.rebuild();
        self
    }

    /// Shows `build()` (an [`Md3EmptyState`](iron_controls::empty_state::Md3EmptyState),
    /// usually the inline variant) when there are no rows, instead of the
    /// plain text. Called again each time the grid empties.
    pub fn with_empty_state(
        mut self,
        build: impl Fn() -> iron_controls::empty_state::Md3EmptyState + 'static,
    ) -> Self {
        self.empty_state = Some(std::rc::Rc::new(build));
        self.sync_body(true);
        self
    }

    /// Text shown when there are no rows.
    pub fn with_empty_text(mut self, text: impl Into<String>) -> Self {
        self.empty_text = Some(text.into());
        self.sync_body(true);
        self
    }

    /// Shows skeleton rows (besides `RowProvider::is_loading`).
    pub fn with_loading(mut self, loading: bool) -> Self {
        self.set_loading(loading);
        self
    }

    /// Sets the sorting by the given keys, in priority order.
    pub fn with_sort(mut self, keys: Vec<SortKey>) -> Self {
        self.set_sort(keys);
        self
    }

    /// Called when the selection changes, with the keys of the selected rows.
    pub fn with_on_selection_change(mut self, callback: impl Fn(&[u64]) + 'static) -> Self {
        self.on_selection = Some(Rc::new(callback));
        self
    }

    /// Alias of [`with_on_selection_change`](Self::with_on_selection_change) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(&[u64]) + 'static) -> Self {
        self.with_on_selection_change(callback)
    }

    /// Called when the sorting changes, with the new keys.
    pub fn with_on_sort(mut self, callback: impl Fn(&[SortKey]) + 'static) -> Self {
        self.on_sort = Some(Rc::new(callback));
        self
    }

    /// Enter on a data cell (receives the provider row).
    pub fn with_on_row_activate(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_row_activate = Some(Rc::new(callback));
        self
    }

    /// Receives clipboard and export failures (besides the announcement
    /// to screen readers).
    pub fn with_on_error(mut self, callback: impl Fn(&GridError) + 'static) -> Self {
        self.on_error = Some(Rc::new(callback));
        self
    }

    /// Ctrl+V waits for the text of the browser's `paste` event before
    /// pasting (up to [`PASTE_WAIT_SECS`]). On by default on wasm32.
    pub fn with_deferred_paste(mut self, deferred: bool) -> Self {
        self.deferred_paste = deferred;
        self
    }

    /// Ctrl+V awaiting the `paste` event.
    pub fn is_paste_pending(&self) -> bool {
        self.paste_wait.is_some()
    }

    /// The `on_done` of the menu's exports: the outcome on the dialog thread
    /// goes to the inbox and wakes the host; `tick` announces a written file
    /// and reports a failure. A canceled dialog sends nothing.
    pub(super) fn export_reporter(
        &self,
    ) -> impl FnOnce(Result<Option<std::path::PathBuf>, GridExportError>) + Send + 'static {
        let inbox = std::sync::Arc::clone(&self.export_outcomes);
        let wake = self.export_wake.clone();
        move |outcome| {
            let outcome = match outcome {
                Ok(Some(path)) => ExportOutcome::Saved(path),
                Ok(None) => return,
                Err(error) => ExportOutcome::Failed(error),
            };
            if let Ok(mut outcomes) = inbox.lock() {
                outcomes.push(outcome);
            }
            if let Some(wake) = wake {
                wake();
            }
        }
    }

    /// Announces the files the dialog thread wrote and reports its
    /// failures; true when any outcome arrived.
    pub(super) fn drain_export_outcomes(&mut self) -> bool {
        let outcomes = match self.export_outcomes.lock() {
            Ok(mut outcomes) => std::mem::take(&mut *outcomes),
            Err(_) => return false,
        };
        let any = !outcomes.is_empty();
        for outcome in outcomes {
            match outcome {
                ExportOutcome::Saved(path) => {
                    let name = path
                        .file_name()
                        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy());
                    announce(
                        fill(self.strings.grid_export_saved_template, &[&name]),
                        AccessibleLive::Polite,
                    );
                }
                ExportOutcome::Failed(error) => self.report_error(GridError::Export(error)),
            }
        }
        any
    }

    fn has_export_outcomes(&self) -> bool {
        self.export_outcomes
            .lock()
            .is_ok_and(|outcomes| !outcomes.is_empty())
    }

    fn report_error(&self, error: GridError) {
        let text = match &error {
            GridError::Clipboard(_) => self.strings.grid_clipboard_failed.to_string(),
            GridError::Export(_) => self.strings.grid_export_failed.to_string(),
            GridError::Write(e) => e.to_string_in(self.ui_locale),
        };
        announce(text, AccessibleLive::Assertive);
        if let Some(cb) = &self.on_error {
            cb(&error);
        }
    }

    /// Ctrl+V: pastes now, or waits for the browser's `paste`.
    fn paste_from_clipboard(&mut self) {
        let text = iron_controls::widget_kit::services::widget_clipboard().get_text();
        if self.deferred_paste {
            self.paste_wait = Some((text.unwrap_or_default(), 0.0));
            self.retained.mark(Dirty::TICK);
            return;
        }
        match text {
            Ok(text) => {
                self.paste_text(&text);
            }
            Err(e) => self.report_error(GridError::Clipboard(std::sync::Arc::new(e))),
        }
    }

    /// Advances the Ctrl+V wait; pastes when the text changes or the deadline expires.
    fn tick_paste(&mut self, dt: f32) -> bool {
        let Some((before, waited)) = self.paste_wait.take() else {
            return false;
        };
        let now = iron_controls::widget_kit::services::widget_clipboard()
            .get_text()
            .unwrap_or_default();
        let waited = waited + dt.max(0.0);
        if now != before || waited >= PASTE_WAIT_SECS {
            self.paste_text(&now);
            return true;
        }
        self.paste_wait = Some((before, waited));
        true
    }

    /// Menu button on each header: filter, pin, hide, clear
    /// filter and show all.
    pub fn with_column_menu(mut self, menu: bool) -> Self {
        self.column_menu = menu;
        self.rebuild();
        self
    }

    /// Quick-filter row under the header: a "contains" field per column
    /// with a filter.
    pub fn with_quick_filter(mut self, quick: bool) -> Self {
        self.quick_filter = quick;
        self.rebuild();
        self
    }

    /// Restores a column state (see [`Md3DataGrid::set_column_state`]).
    pub fn with_column_state(mut self, state: &ColumnState) -> Self {
        self.set_column_state(state);
        self
    }

    /// Called when the user changes the columns (width, order, pinning,
    /// visibility, sorting or filters), with the new state.
    pub fn with_on_column_state(mut self, callback: impl Fn(&ColumnState) + 'static) -> Self {
        self.on_column_state = Some(Rc::new(callback));
        self
    }

    // ------------------------------------------------------------- leitura

    /// Rows of the provider.
    pub fn row_count(&self) -> usize {
        self.data.borrow().provider.len()
    }

    /// Rows that pass the filters (all pages).
    pub fn visible_row_count(&self) -> usize {
        self.data.borrow().order.len()
    }

    /// View positions shown (the current page).
    pub fn page_range(&self) -> Range<usize> {
        self.data.borrow().page.clone()
    }

    /// Provider row at position `view` of the page.
    pub fn row_at(&self, view: usize) -> Option<usize> {
        self.data.borrow().row_at(view)
    }

    /// Formatted text of the cell (provider row, data column).
    pub fn cell_text(&self, row: usize, column: usize) -> String {
        self.data.borrow().cell_text(row, column)
    }

    /// Current sorting, in priority order.
    pub fn sort_keys(&self) -> Vec<SortKey> {
        self.sort
            .iter()
            .filter_map(|(c, d)| {
                Some(SortKey {
                    column: self.columns.get(*c)?.id.clone(),
                    direction: *d,
                })
            })
            .collect()
    }

    /// Keys of the selected rows.
    pub fn selected_keys(&self) -> Vec<u64> {
        self.selected.iter().copied().collect()
    }

    /// Focused cell: (row, column); row 0 is the header and column
    /// 0 is the checkbox one when there is multiple selection. The column is the position
    /// among the visible ones, in grid order.
    pub fn focus_cell(&self) -> (usize, usize) {
        (self.focus_row, self.focus_col)
    }

    /// Virtual list of the body, if mounted (in the card view, the
    /// list of card strips).
    pub fn body(&self) -> Option<&VirtualList> {
        self.content
            .get(self.body_index())?
            .as_any()
            .downcast_ref::<VirtualList>()
    }

    fn body_mut(&mut self) -> Option<&mut VirtualList> {
        let i = self.body_index();
        self.content
            .get_mut(i)?
            .as_any_mut()
            .downcast_mut::<VirtualList>()
    }

    /// Pager of the grid, if there is pagination.
    pub fn paginator(&self) -> Option<&Md3Paginator> {
        self.content
            .get(self.paginator_index()?)?
            .as_any()
            .downcast_ref::<Md3Paginator>()
    }

    /// Pager of the grid, for modification, if there is pagination.
    pub fn paginator_mut(&mut self) -> Option<&mut Md3Paginator> {
        let i = self.paginator_index()?;
        self.content
            .get_mut(i)?
            .as_any_mut()
            .downcast_mut::<Md3Paginator>()
    }

    /// Duration of the last sort (with the filter), in microseconds.
    pub fn last_sort_micros(&self) -> u64 {
        self.last_sort_micros
    }

    /// Turns parallel sorting on (or off); opt-in and off by default.
    /// It only takes effect with more than [`PARALLEL_SORT_THRESHOLD`] rows (20,000).
    /// The resulting order is identical to the sequential one (the sort is stable),
    /// uses `iron_engine_runtime::conductor::compute::par_sort_by` and **blocks the calling
    /// thread** (the UI one) while all cores help; that is why it is
    /// off by default.
    pub fn set_parallel_sort(&mut self, enabled: bool) {
        self.parallel_sort = enabled;
    }

    /// Whether parallel sorting is on (see [`Md3DataGrid::set_parallel_sort`]).
    pub fn parallel_sort(&self) -> bool {
        self.parallel_sort
    }

    /// Shows the empty state, loading state or the rows.
    pub fn is_loading(&self) -> bool {
        self.body_state == BodyState::Loading
    }

    /// Whether the body shows the empty state.
    pub fn is_showing_empty(&self) -> bool {
        self.body_state == BodyState::Empty
    }

    /// State of the page's "select all".
    pub fn select_all_state(&self) -> AccessibleToggled {
        let page = self.page_range().len();
        if self.page_selected == 0 {
            AccessibleToggled::False
        } else if self.page_selected >= page {
            AccessibleToggled::True
        } else {
            AccessibleToggled::Mixed
        }
    }

    /// Ids of the visible columns, in grid order (pinned left, middle,
    /// pinned right).
    pub fn visible_column_ids(&self) -> Vec<String> {
        let data = self.data.borrow();
        data.grid_cols
            .iter()
            .filter_map(|gc| Some(self.columns.get((*gc)?)?.id.clone()))
            .collect()
    }

    /// Current width of the column, in dp.
    pub fn column_width(&self, id: &str) -> Option<f32> {
        let dc = self.dc_of(id)?;
        self.data.borrow().widths.get(dc).copied()
    }

    /// Rectangle of the column header on screen (the middle band's includes
    /// the scroll and may leave the band).
    pub fn column_rect(&self, id: &str) -> Option<LayoutRect> {
        let dc = self.dc_of(id)?;
        let gc = self.gc_of(dc)?;
        self.col_rects.get(gc).copied()
    }

    /// Middle band on screen (x and width) in the last layout.
    pub fn middle_band(&self) -> (f32, f32) {
        self.mid_band
    }

    /// Pinning of the column with id `id`; `None` if the column does not exist.
    pub fn column_pin(&self, id: &str) -> Option<ColumnPin> {
        self.pins.get(self.dc_of(id)?).copied()
    }

    /// Whether the column with id `id` is hidden (`false` if it does not exist).
    pub fn is_column_hidden(&self, id: &str) -> bool {
        self.dc_of(id)
            .and_then(|dc| self.hidden.get(dc).copied())
            .unwrap_or(false)
    }

    /// Active filter of the column with id `id`, if any.
    pub fn filter(&self, id: &str) -> Option<&ColumnFilter> {
        self.filters.get(self.dc_of(id)?)?.as_ref()
    }

    /// Horizontal offset of the middle band, in dp.
    pub fn scroll_x(&self) -> f32 {
        self.data.borrow().scroll_x.get()
    }

    /// Largest possible horizontal offset in the last layout.
    pub fn max_scroll_x(&self) -> f32 {
        (self.data.borrow().band_width(1) - self.mid_band.1).max(0.0)
    }

    /// The filter popover is open (and the column).
    pub fn filter_popover_column(&self) -> Option<String> {
        self.filter_open
            .filter(|_| self.filter_ctrl.is_open())
            .and_then(|dc| Some(self.columns.get(dc)?.id.clone()))
    }

    fn checkbox(&self) -> bool {
        self.mode == ListSelection::Multi
    }

    fn total_cols(&self) -> usize {
        self.data.borrow().grid_cols.len()
    }

    /// Data column of a grid column (`None` for the checkbox one).
    fn data_col(&self, col: usize) -> Option<usize> {
        self.data.borrow().grid_cols.get(col).copied().flatten()
    }

    fn dc_of(&self, id: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.id == id)
    }

    /// Grid position of data column `dc` (if visible).
    fn gc_of(&self, dc: usize) -> Option<usize> {
        self.data
            .borrow()
            .grid_cols
            .iter()
            .position(|gc| *gc == Some(dc))
    }

    /// Stable key of a grid column (for the virtual ids).
    fn col_key(&self, col: usize) -> usize {
        self.data_col(col).unwrap_or(usize::MAX)
    }

    fn header_id(&self, col: usize) -> Option<WidgetId> {
        let n = self.columns.len();
        self.header_ids
            .get(self.data_col(col).unwrap_or(n))
            .copied()
    }

    /// Children before the view content (the switch bar, if any).
    fn lead(&self) -> usize {
        usize::from(self.toolbar_id.is_some())
    }

    fn body_index(&self) -> usize {
        if self.built_cards {
            return self.lead();
        }
        self.lead() + 1 + usize::from(self.quick_filter)
    }

    fn paginator_index(&self) -> Option<usize> {
        self.paginated
            .as_ref()
            .map(|_| self.body_index() + 1 + usize::from(self.has_footer()))
    }

    /// Some column aggregates: there is a pinned footer.
    fn has_footer(&self) -> bool {
        !self.built_cards && self.columns.iter().any(|c| c.aggregate.is_some())
    }

    fn footer_index(&self) -> Option<usize> {
        self.has_footer().then(|| self.body_index() + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A write failure on the save-dialog thread reaches `with_on_error`
    /// on the UI thread, at the next tick, and wakes the host.
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "needs threads; wasm32 tests have none"
    )]
    fn an_export_failure_on_the_dialog_thread_reaches_on_error() {
        use iron_engine_core::core::widget::Widget;
        let provider = VecRowProvider::new(["k"], vec![vec![CellValue::Integer(1)]]);
        let errors = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&errors);
        let mut grid = Md3DataGrid::new(vec![Column::new("k", "K")], provider)
            .with_on_error(move |e| sink.borrow_mut().push(e.clone()));
        let woken = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = std::sync::Arc::clone(&woken);
        grid.set_wakeup_notifier(std::sync::Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let reporter = grid.export_reporter();
        let failure = GridExportError::Io {
            format: crate::grid_common::GridExportFormat::Csv,
            path: "denied.csv".into(),
            source: std::sync::Arc::new(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
        };
        let sent = failure.clone();
        let joined = std::thread::spawn(move || reporter(Err(sent))).join();
        assert!(joined.is_ok());
        assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            !grid.tick_idle(),
            "a waiting failure keeps the grid ticking"
        );
        grid.tick(0.016);
        assert_eq!(&*errors.borrow(), &[GridError::Export(failure)]);
        assert!(grid.tick_idle() || !grid.has_export_outcomes());
        // A canceled dialog is not an error, and says nothing.
        let _ = iron_engine_core::core::accessibility::take_announcements();
        let reporter = grid.export_reporter();
        reporter(Ok(None));
        grid.tick(0.016);
        assert_eq!(errors.borrow().len(), 1);
        assert!(iron_engine_core::core::accessibility::take_announcements().is_empty());
        // A written file is announced by its name.
        let reporter = grid.export_reporter();
        let joined = std::thread::spawn(move || {
            reporter(Ok(Some(
                std::path::PathBuf::from("reports").join("sales.csv"),
            )))
        })
        .join();
        assert!(joined.is_ok());
        grid.tick(0.016);
        let said = iron_engine_core::core::accessibility::take_announcements();
        assert!(
            said.iter()
                .any(|a| a.text.contains("sales.csv") && !a.text.contains("reports")),
            "{said:?}"
        );
        assert_eq!(errors.borrow().len(), 1, "a written file is not an error");
    }

    /// `GridError` is a whole error: `Display`, `source()` and
    /// `to_string_in`, with the nested error translated in the same
    /// language and named, not flattened to text.
    #[test]
    fn grid_error_names_its_source_and_translates_it() {
        use iron_controls::widget_kit::services::ServiceError;
        use std::error::Error as _;
        let locales = [
            Locale::PtBr,
            Locale::EnUs,
            Locale::EsEs,
            Locale::DeDe,
            Locale::FrFr,
            Locale::JaJp,
        ];
        let clipboard = GridError::Clipboard(std::sync::Arc::new(ServiceError::Clipboard(
            "denied".into(),
        )));
        let dialog = GridExportError::Dialog {
            format: crate::grid_common::GridExportFormat::Xlsx,
            source: std::sync::Arc::new(ServiceError::Unsupported("save".into())),
        };
        let export = GridError::Export(dialog.clone());
        let missing = GridError::Write(GridWriteError::RowMissing);
        let refused = GridError::Write(GridWriteError::Refused("locked".into()));
        for error in [&clipboard, &export, &missing, &refused] {
            assert_eq!(error.to_string(), error.to_string_in(Locale::default()));
        }
        assert_eq!(
            clipboard.source().map(ToString::to_string),
            Some(ServiceError::Clipboard("denied".into()).to_string())
        );
        assert!(export.source().is_some());
        assert!(missing.source().is_some());
        for locale in locales {
            let strings = UiStrings::of(locale);
            let service = ServiceError::Unsupported("save".into()).to_string_in(locale);
            assert_eq!(
                export.to_string_in(locale),
                fill(
                    strings.grid_export_dialog_template,
                    &["XLSX", service.as_str()]
                )
            );
            assert_eq!(dialog.to_string_in(locale), export.to_string_in(locale));
            assert_eq!(missing.to_string_in(locale), strings.grid_row_missing);
            assert_eq!(refused.to_string_in(locale), "locked");
        }
        let io = GridExportError::Io {
            format: crate::grid_common::GridExportFormat::Csv,
            path: "out.csv".into(),
            source: std::sync::Arc::new(std::io::Error::other("disk full")),
        };
        assert_eq!(
            io.to_string_in(Locale::PtBr),
            fill(
                UiStrings::of(Locale::PtBr).grid_export_write_template,
                &["CSV", "out.csv", "disk full"]
            )
        );
        assert_ne!(io.to_string_in(Locale::PtBr), io.to_string_in(Locale::EnUs));
        // A provider message the grid knows is translated where it is shown.
        let read_only =
            GridWriteError::Refused(UiStrings::of(Locale::default()).grid_read_only.to_string());
        assert_eq!(
            read_only.to_string_in(Locale::PtBr),
            UiStrings::of(Locale::PtBr).grid_read_only
        );
    }

    /// Visible order of a grid of `rows` rows with many repeated
    /// keys, sorted by `k` ascending and `t` descending.
    fn visible_order(rows: usize, parallel: bool) -> Vec<usize> {
        let data: Vec<Vec<CellValue>> = (0..rows)
            .map(|i| {
                vec![
                    CellValue::Integer((i % 37) as i64),
                    CellValue::Text(format!("t{}", i % 11)),
                ]
            })
            .collect();
        let provider = VecRowProvider::new(["k", "t"], data);
        let columns = vec![Column::new("k", "K"), Column::new("t", "T")];
        let mut grid = Md3DataGrid::new(columns, provider);
        grid.set_parallel_sort(parallel);
        grid.set_sort(vec![
            SortKey {
                column: "k".into(),
                direction: SortDirection::Ascending,
            },
            SortKey {
                column: "t".into(),
                direction: SortDirection::Descending,
            },
        ]);
        let order = grid.data.borrow().order.clone();
        order
    }

    fn tricky_values() -> Vec<CellValue> {
        let mut values: Vec<CellValue> = [
            "a", "A", "b", "B", "ß", "SS", "ss", "İ", "i̇", "é", "E", "É", "", " a", "a ", "Ab",
            "aB", "z", "Ω", "ω",
        ]
        .iter()
        .map(|t| CellValue::Text((*t).to_string()))
        .collect();
        values.extend([
            CellValue::Empty,
            CellValue::Number(0.0),
            CellValue::Number(-0.0),
            CellValue::Number(f64::NAN),
            CellValue::Number(1.0),
            CellValue::Integer(1),
            CellValue::Integer(-3),
            CellValue::Bool(true),
            CellValue::Bool(false),
            CellValue::Date(md3_design::motion::CalendarDate::new(2024, 2, 29)),
        ]);
        values
    }

    #[test]
    fn sort_column_compares_like_cell_values() {
        let values = tricky_values();
        let column = SortColumn::from_values(values.clone());
        for (a, x) in values.iter().enumerate() {
            for (b, y) in values.iter().enumerate() {
                assert_eq!(column.compare(a, b), Some(x.compare(y)), "{x:?} vs {y:?}");
            }
        }
        assert_eq!(column.compare(0, values.len()), None);
        // A permutation keeps each value with its folded key.
        let idx: Vec<usize> = (0..values.len()).rev().collect();
        let permuted = SortColumn::from_values(values.clone()).permuted(&idx);
        let reversed: Vec<CellValue> = values.iter().rev().cloned().collect();
        // Debug text: NaN is not equal to itself.
        assert_eq!(format!("{:?}", permuted.values), format!("{reversed:?}"));
        for a in 0..reversed.len() {
            for b in 0..reversed.len() {
                assert_eq!(
                    permuted.compare(a, b),
                    reversed
                        .get(a)
                        .zip(reversed.get(b))
                        .map(|(x, y)| x.compare(y))
                );
            }
        }
    }

    #[test]
    fn visit_cells_sees_what_cell_returns() {
        let provider = VecRowProvider::new(
            ["a", "b"],
            vec![
                vec![CellValue::Integer(1), CellValue::Text("x".into())],
                vec![CellValue::Integer(2)],
                vec![],
            ],
        );
        let rows = [2usize, 0, 1, 7, 0];
        for column in ["a", "b", "missing"] {
            let mut seen = Vec::new();
            provider.visit_cells(&rows, column, &mut |v| seen.push(v.clone()));
            let expected: Vec<CellValue> = rows.iter().map(|r| provider.cell(*r, column)).collect();
            assert_eq!(seen, expected, "{column}");
        }
    }

    const REGIONS: [&str; 5] = ["norte", "Sul", "sudeste", "Norte", "centro"];

    fn sales(rows: usize) -> VecRowProvider {
        let data = (0..rows)
            .map(|i| {
                vec![
                    CellValue::Integer(i as i64),
                    if i % 17 == 0 {
                        CellValue::Empty
                    } else {
                        CellValue::Text(REGIONS[(i * 7 / 3) % REGIONS.len()].to_string())
                    },
                    CellValue::Number((i as f64) * 0.1 + 1e-9 * (i % 13) as f64),
                    CellValue::Integer(((i * 31) % 97) as i64 - 40),
                ]
            })
            .collect();
        VecRowProvider::new(["id", "regiao", "valor", "qtd"], data)
    }

    fn sales_columns() -> Vec<Column> {
        vec![
            Column::new("id", "Id").with_aggregate(Aggregate::Count),
            Column::new("regiao", "Region").with_sortable(true),
            Column::new("valor", "Value").with_aggregate(Aggregate::Sum),
            Column::new("qtd", "Qty")
                .with_sortable(true)
                .with_aggregate(Aggregate::Min),
        ]
    }

    /// Eager reference: stable sort of the visible order by region with
    /// `CellValue::compare`, then each aggregate value by value in order.
    fn reference(provider: &VecRowProvider, order: &[usize]) -> (Vec<usize>, Vec<CellValue>) {
        let mut sorted = order.to_vec();
        sorted.sort_by(|a, b| {
            provider
                .cell(*a, "regiao")
                .compare(&provider.cell(*b, "regiao"))
        });
        let footer = [
            ("id", Aggregate::Count),
            ("valor", Aggregate::Sum),
            ("qtd", Aggregate::Min),
        ]
        .iter()
        .map(|(id, agg)| {
            let mut acc = Accumulator::default();
            for r in &sorted {
                acc.add(&provider.cell(*r, id));
            }
            acc.result(*agg)
        })
        .collect();
        (sorted, footer)
    }

    #[test]
    fn grouping_and_footer_match_the_eager_reference() {
        let rows = 4_000;
        let provider = sales(rows);
        for sort in [None, Some(SortDirection::Descending)] {
            let mut grid = Md3DataGrid::new(sales_columns(), sales(rows));
            if let Some(direction) = sort {
                grid.set_sort(vec![SortKey {
                    column: "qtd".into(),
                    direction,
                }]);
            }
            let before_group = grid.data.borrow().order.clone();
            grid.set_group_by(&["regiao"]);
            let (expected_order, expected_footer) = reference(&provider, &before_group);
            let data = grid.data.borrow();
            assert_eq!(data.order, expected_order);
            let footer: Vec<CellValue> = data.footer.iter().map(|(_, v)| v.clone()).collect();
            assert_eq!(footer, expected_footer);
            // Every group: its rows and aggregates, value by value.
            let mut covered = 0;
            for group in data.groups.iter().filter(|g| g.level == 0) {
                assert_eq!(group.rows.start, covered);
                covered = group.rows.end;
                let slice = expected_order.get(group.rows.clone()).unwrap_or(&[]);
                let (_, group_totals) = reference(&provider, slice);
                let got: Vec<CellValue> = group.aggregates.iter().map(|(_, v)| v.clone()).collect();
                assert_eq!(got, group_totals);
            }
            assert_eq!(covered, rows);
        }
    }

    #[test]
    fn builder_chain_computes_the_footer_once() {
        let grid = Md3DataGrid::new(sales_columns(), sales(2_000))
            .with_selection(ListSelection::Multi)
            .with_column_menu(true)
            .with_quick_filter(true)
            .with_pagination(50, [25, 50, 100])
            .with_group_by(&["regiao"]);
        assert_eq!(
            grid.footer_compute_count(),
            1,
            "the grouping pass computes it"
        );
        assert!(grid.footer_value("valor").is_some());
        assert_eq!(grid.footer_compute_count(), 1);

        // Ungrouped: nothing until the footer is shown or queried.
        let grid = Md3DataGrid::new(sales_columns(), sales(2_000))
            .with_selection(ListSelection::Multi)
            .with_column_menu(true)
            .with_pagination(50, [25, 50]);
        assert_eq!(grid.footer_compute_count(), 0);
        let provider = sales(2_000);
        let order: Vec<usize> = (0..2_000).collect();
        let mut acc = Accumulator::default();
        for r in &order {
            acc.add(&provider.cell(*r, "valor"));
        }
        assert_eq!(grid.footer_value("valor"), Some(acc.result(Aggregate::Sum)));
        assert_eq!(grid.footer_compute_count(), 1);
    }

    #[test]
    fn parallel_sort_gives_the_same_order_as_sequential() {
        let sequential = visible_order(30_000, false);
        let parallel = visible_order(30_000, true);
        assert_eq!(sequential.len(), 30_000);
        assert_eq!(parallel, sequential);
    }
}
