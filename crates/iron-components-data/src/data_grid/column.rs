//! Column definition ([`Column`], [`ColumnWidth`], [`CellAlign`]).

use super::*;

// ---------------------------------------------------------------- columns

/// Width of a column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColumnWidth {
    /// Fixed width in dp.
    Fixed(f32),
    /// Fraction of the remaining space (like `flex-grow`).
    Flex(f32),
    /// By the title width (plus the arrow and margins), at least 96 dp.
    Auto,
}

/// Alignment of a column's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellAlign {
    /// Aligned to the start of the text.
    Start,
    /// Centered.
    Center,
    /// Aligned to the end of the text.
    End,
}

pub(super) type Formatter = Rc<dyn Fn(&CellValue) -> String>;
pub(crate) type CellBuilder = Rc<dyn Fn(usize) -> Box<dyn Widget>>;
pub(super) type Validator = Rc<dyn Fn(&CellValue) -> Result<(), String>>;

/// Default minimum width of a column, in dp.
pub const COLUMN_MIN_DP: f32 = 56.0;
/// Default maximum width of a column, in dp.
pub const COLUMN_MAX_DP: f32 = 1200.0;

/// Typed column of an [`Md3DataGrid`].
#[derive(Clone)]
pub struct Column {
    /// Column identifier: key of the cells in [`RowProvider::cell`] and of sorting and filters.
    pub id: String,
    /// Title shown in the header.
    pub title: String,
    /// Whether the header sorts by this column.
    pub sortable: bool,
    /// Initial width: fixed, flexible or by the title width.
    pub width: ColumnWidth,
    /// `None`: numbers to the right, the rest to the left.
    pub align: Option<CellAlign>,
    /// Resize limits (and of the flexible columns), in dp.
    pub min_width: f32,
    /// Maximum width for resizing and for the flexible columns, in dp.
    pub max_width: f32,
    /// Whether the user can resize the column.
    pub resizable: bool,
    /// Filter offered in the column menu (`None`: no filter).
    pub filter: Option<FilterKind>,
    /// Initial band.
    pub pin: ColumnPin,
    /// Starts hidden.
    pub hidden: bool,
    /// Cell editor; `None`: read-only.
    pub editor: Option<CellEditor>,
    /// Aggregation in the groups and in the pinned footer.
    pub aggregate: Option<Aggregate>,
    pub(super) validator: Option<Validator>,
    pub(super) formatter: Option<Formatter>,
    pub(crate) cell: Option<CellBuilder>,
}

impl std::fmt::Debug for Column {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Column")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("sortable", &self.sortable)
            .field("width", &self.width)
            .field("align", &self.align)
            .field("filter", &self.filter)
            .field("pin", &self.pin)
            .field("formatter", &self.formatter.is_some())
            .field("cell", &self.cell.is_some())
            .finish()
    }
}

impl Column {
    /// Column with `id` (cell key) and `title` (header text). Starts unsorted, with [`ColumnWidth::Flex`] of `1.0`, visible, unpinned, without filter, editor or aggregation.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            sortable: false,
            width: ColumnWidth::Flex(1.0),
            align: None,
            min_width: COLUMN_MIN_DP,
            max_width: COLUMN_MAX_DP,
            resizable: true,
            filter: None,
            pin: ColumnPin::None,
            hidden: false,
            editor: None,
            aggregate: None,
            validator: None,
            formatter: None,
            cell: None,
        }
    }
    /// Aggregation of the column in the group rows and in the footer.
    pub fn with_aggregate(mut self, aggregate: Aggregate) -> Self {
        self.aggregate = Some(aggregate);
        self
    }
    /// Makes the column editable with the editor of the type.
    pub fn with_editor(mut self, editor: CellEditor) -> Self {
        self.editor = Some(editor);
        self
    }
    /// Validation of the new value (editing and pasting): `Err` with the message
    /// keeps the editor open, marks the cell and announces the error.
    pub fn with_validator(
        mut self,
        validator: impl Fn(&CellValue) -> Result<(), String> + 'static,
    ) -> Self {
        self.validator = Some(Rc::new(validator));
        self
    }
    pub(super) fn validate(&self, value: &CellValue) -> Result<(), String> {
        match &self.validator {
            Some(v) => v(value),
            None => Ok(()),
        }
    }
    /// Turns sorting by the header on or off.
    pub fn with_sortable(mut self, sortable: bool) -> Self {
        self.sortable = sortable;
        self
    }
    /// Initial width of the column.
    pub fn with_width(mut self, width: ColumnWidth) -> Self {
        self.width = width;
        self
    }
    /// Explicit alignment of the content, instead of the type's default.
    pub fn with_align(mut self, align: CellAlign) -> Self {
        self.align = Some(align);
        self
    }
    /// Minimum width in dp (resizing and flexible columns).
    pub fn with_min_width(mut self, width: f32) -> Self {
        self.min_width = width.max(1.0);
        self
    }
    /// Maximum width in dp.
    pub fn with_max_width(mut self, width: f32) -> Self {
        self.max_width = width.max(1.0);
        self
    }
    /// Allows (or not) resizing the column by the header.
    pub fn with_resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }
    /// Filter of the column, opened from the column menu.
    pub fn with_filter(mut self, kind: FilterKind) -> Self {
        self.filter = Some(kind);
        self
    }
    /// Initial band (pinned left, pinned right, or in the middle, which scrolls).
    pub fn with_pin(mut self, pin: ColumnPin) -> Self {
        self.pin = pin;
        self
    }
    /// Starts hidden (or visible).
    pub fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }
    /// Text of the cell from the value (the default uses the `NumberFormat` and
    /// `DateFormat` of the grid's locale).
    pub fn with_formatter(mut self, formatter: impl Fn(&CellValue) -> String + 'static) -> Self {
        self.formatter = Some(Rc::new(formatter));
        self
    }
    /// Cell with its own widget, built for the row of the provider `row`
    /// when it enters the window.
    pub fn with_cell(mut self, cell: impl Fn(usize) -> Box<dyn Widget> + 'static) -> Self {
        self.cell = Some(Rc::new(cell));
        self
    }
}
