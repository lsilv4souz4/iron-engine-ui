//! Row source: [`RowProvider`] and the [`VecRowProvider`] adapter.

use super::*;

/// Translates an error message from [`RowProvider::set_cell`] into `locale`.
///
/// The provider's messages are in the source language (the default locale,
/// en-US); the known ones (read-only, nonexistent row and unknown column)
/// become the text of the requested language.
/// Unknown messages (from the provider itself) pass through unchanged.
pub fn localize_provider_error(message: &str, locale: Locale) -> String {
    let pt = UiStrings::of(Locale::default());
    let target = UiStrings::of(locale);
    if message == pt.grid_read_only {
        return target.grid_read_only.to_string();
    }
    if message == pt.grid_row_missing {
        return target.grid_row_missing.to_string();
    }
    if let Some((prefix, suffix)) = pt.grid_unknown_column_template.split_once("{0}") {
        if let Some(column) = message
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
        {
            return fill(target.grid_unknown_column_template, &[column]);
        }
    }
    message.to_string()
}

/// Source of the rows of an [`Md3DataGrid`].
pub trait RowProvider {
    /// Number of rows in the provider.
    fn len(&self) -> usize;
    /// Whether the provider has no rows (`len() == 0`).
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Stable row key (selection and accessibility survive sorting).
    fn key(&self, row: usize) -> u64 {
        row as u64
    }
    /// The row whose [`key`](RowProvider::key) is `key`, for providers
    /// whose keys are real ids. `None`: the id is gone, or the provider has
    /// no ids (the default; its keys are positions). After the whole list
    /// is replaced, an open editor follows its row by this; without it the
    /// edit ends.
    fn row_of_key(&self, key: u64) -> Option<usize> {
        let _ = key;
        None
    }
    /// Value of the cell in the column with id `column`.
    fn cell(&self, row: usize, column: &str) -> CellValue;
    /// The column ids this provider answers to, when it knows them
    /// (`None`: unknown, nothing is checked). The grid compares them with
    /// its [`Column::id`]s at construction and when the columns change: a
    /// column id that matches no provider column is resolved by title or by
    /// position (see [`Md3DataGrid::new`]) instead of silently showing
    /// empty cells, and a debug build prints what was done.
    fn columns(&self) -> Option<Vec<String>> {
        None
    }
    /// Visits the values of column `column` in the rows `rows`, in the given
    /// order. The grid uses this for totals, groups and sorting; the default calls
    /// [`RowProvider::cell`] per row. Providers that store columns
    /// can override it to find the column once and avoid cloning values
    /// (the visited values must be the same as those of `cell`).
    fn visit_cells(&self, rows: &[usize], column: &str, visit: &mut dyn FnMut(&CellValue)) {
        for &row in rows {
            visit(&self.cell(row, column));
        }
    }
    /// Lazy or asynchronous loading in progress: the grid shows
    /// skeleton rows until the owner calls `Md3DataGrid::refresh`.
    fn is_loading(&self) -> bool {
        false
    }
    /// Writes the value of a cell (editing, pasting, undo). The
    /// default is read-only.
    fn set_cell(&mut self, row: usize, column: &str, value: CellValue) -> Result<(), String> {
        let _ = (row, column, value);
        Err(UiStrings::of(Locale::default()).grid_read_only.into())
    }
    /// Accepts [`RowProvider::set_cell`]; without this the grid does not edit.
    fn is_editable(&self) -> bool {
        false
    }
    /// Height of row `row` in dp with [`RowHeight::Variable`]; `None`
    /// uses the estimate (measuring the mounted rows corrects both).
    fn row_height_hint(&self, row: usize) -> Option<f32> {
        let _ = row;
        None
    }
    /// Moves row `from` so that it ends at index `to` (drag and drop
    /// or Ctrl+Up/Down with `with_row_drag`). Return `true` when the rows
    /// changed: the grid then refreshes. The default refuses, and the
    /// `with_row_drag` callback alone tells the owner.
    fn move_row(&mut self, from: usize, to: usize) -> bool {
        let _ = (from, to);
        false
    }
    /// A signal whose value changes whenever the rows change, for a
    /// provider over a reactive collection ([`ListRowProvider`]). The grid
    /// then wakes by itself and asks [`take_changes`](Self::take_changes).
    fn change_signal(&self) -> Option<iron_engine_core::core::graph::Signal<u64>> {
        None
    }
    /// What changed since the last call (`None`: nothing pending). Rows
    /// changed in place are redrawn alone; any other change refreshes the
    /// grid.
    fn take_changes(
        &mut self,
    ) -> Option<iron_engine_core::core::graph::Changes<iron_engine_core::core::graph::ListPatch>>
    {
        None
    }
}

type CellOf<T> = Box<dyn Fn(&T) -> CellValue>;
type CellSetter<T> = Box<dyn Fn(&mut T, &str, CellValue) -> Result<(), String>>;

/// [`RowProvider`] over a [`ListSignal`](iron_engine_core::core::graph::ListSignal):
/// one row per item, one closure per column. The grid follows the list by
/// itself; an item changed in place redraws only its row (with the grid's
/// totals), while inserting, removing or moving items refreshes the grid
/// (filter, sort and pages).
/// ```
/// use iron_components_data::data_grid::{CellValue, Column, ListRowProvider, Md3DataGrid};
/// use iron_engine_core::core::graph::ListSignal;
///
/// #[derive(Clone)]
/// struct Plate { id: u64, code: String }
///
/// let plates = ListSignal::new(
///     vec![Plate { id: 1, code: "ABC1D23".into() }],
///     |p: &Plate| p.id,
/// );
/// let rows = ListRowProvider::new(plates.clone())
///     .column("code", |p: &Plate| CellValue::Text(p.code.clone()));
/// let _grid = Md3DataGrid::new(vec![Column::new("code", "Placa")], rows);
/// plates.update_key(1, |p| p.code = "XYZ9K87".into()); // the grid redraws that row
/// ```
pub struct ListRowProvider<T: 'static> {
    list: iron_engine_core::core::graph::ListSignal<T>,
    columns: Vec<(String, CellOf<T>)>,
    setter: Option<CellSetter<T>>,
    revision: u64,
}

impl<T: 'static> std::fmt::Debug for ListRowProvider<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListRowProvider")
            .field("list", &self.list)
            .field(
                "columns",
                &self
                    .columns
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl<T: 'static> ListRowProvider<T> {
    /// Rows of `list`; add columns with [`column`](Self::column).
    pub fn new(list: iron_engine_core::core::graph::ListSignal<T>) -> Self {
        let revision = list.revision();
        Self {
            list,
            columns: Vec::new(),
            setter: None,
            revision,
        }
    }
    /// The column with id `id`, read from each item by `value`.
    pub fn column(
        mut self,
        id: impl Into<String>,
        value: impl Fn(&T) -> CellValue + 'static,
    ) -> Self {
        self.columns.push((id.into(), Box::new(value)));
        self
    }
    /// Makes the grid editable: `set` writes a cell's value into the item
    /// (the change goes through the list, so every reader sees it).
    pub fn with_setter(
        mut self,
        set: impl Fn(&mut T, &str, CellValue) -> Result<(), String> + 'static,
    ) -> Self {
        self.setter = Some(Box::new(set));
        self
    }
}

impl<T: 'static> RowProvider for ListRowProvider<T> {
    fn len(&self) -> usize {
        iron_engine_core::core::graph::untrack(|| self.list.len())
    }
    fn key(&self, row: usize) -> u64 {
        iron_engine_core::core::graph::untrack(|| self.list.key_at(row)).unwrap_or(row as u64)
    }
    fn row_of_key(&self, key: u64) -> Option<usize> {
        iron_engine_core::core::graph::untrack(|| self.list.index_of(key))
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        let Some((_, value)) = self.columns.iter().find(|(id, _)| id == column) else {
            return CellValue::Empty;
        };
        iron_engine_core::core::graph::untrack(|| self.list.with_index(row, |item| value(item)))
            .unwrap_or(CellValue::Empty)
    }
    fn columns(&self) -> Option<Vec<String>> {
        Some(self.columns.iter().map(|(id, _)| id.clone()).collect())
    }
    fn set_cell(&mut self, row: usize, column: &str, value: CellValue) -> Result<(), String> {
        let Some(set) = &self.setter else {
            return Err(UiStrings::of(Locale::default()).grid_read_only.into());
        };
        let mut result = Err(UiStrings::of(Locale::default())
            .grid_row_missing
            .to_string());
        self.list
            .update(row, |item| result = set(item, column, value));
        result
    }
    fn is_editable(&self) -> bool {
        self.setter.is_some()
    }
    fn move_row(&mut self, from: usize, to: usize) -> bool {
        self.list.move_item(from, to)
    }
    fn change_signal(&self) -> Option<iron_engine_core::core::graph::Signal<u64>> {
        Some(self.list.revision_signal())
    }
    fn take_changes(
        &mut self,
    ) -> Option<iron_engine_core::core::graph::Changes<iron_engine_core::core::graph::ListPatch>>
    {
        let (now, changes) = self.list.changes_since(self.revision);
        self.revision = now;
        match &changes {
            iron_engine_core::core::graph::Changes::Patches(p) if p.is_empty() => None,
            _ => Some(changes),
        }
    }
}

// Send + Sync: a provider is often built on a background thread
// (Md3Deferred::background) and handed to the grid.
type KeyOf = dyn Fn(&[CellValue]) -> u64 + Send + Sync;

/// Key function of a [`VecRowProvider`]: the stable key of a row's cells.
#[derive(Clone)]
struct RowKeyFn(std::sync::Arc<KeyOf>);

impl std::fmt::Debug for RowKeyFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RowKeyFn")
    }
}

/// In-memory adapter: rows of values in column order.
///
/// Without [`with_row_key`](Self::with_row_key) the key of a row is its
/// position, so a mark made on a row cannot follow it through removals or
/// inserts. Give it a key function when rows come and go.
#[derive(Debug, Clone, Default)]
pub struct VecRowProvider {
    pub(super) columns: Vec<String>,
    pub(super) rows: Vec<Vec<CellValue>>,
    pub(super) loading: bool,
    key_fn: Option<RowKeyFn>,
}

impl VecRowProvider {
    /// Provider with the column ids (in the order the cells appear in each row) and the rows.
    pub fn new(
        columns: impl IntoIterator<Item = impl Into<String>>,
        rows: Vec<Vec<CellValue>>,
    ) -> Self {
        Self {
            columns: columns.into_iter().map(Into::into).collect(),
            rows,
            loading: false,
            key_fn: None,
        }
    }
    /// Gives each row a stable key computed from its cells (an id column,
    /// for example). Keys must be unique among the rows. The grid keeps the
    /// selection, the focus and the accessibility ids on a row by this key
    /// when rows are inserted, removed or reordered.
    pub fn with_row_key(
        mut self,
        key: impl Fn(&[CellValue]) -> u64 + Send + Sync + 'static,
    ) -> Self {
        self.key_fn = Some(RowKeyFn(std::sync::Arc::new(key)));
        self
    }
    /// Sets the loading flag (see [`RowProvider::is_loading`]).
    pub fn with_loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }
    /// Changes the loading flag (see [`RowProvider::is_loading`]).
    pub fn set_loading(&mut self, loading: bool) {
        self.loading = loading;
    }
    /// Appends a row to the end of the provider.
    pub fn push(&mut self, row: Vec<CellValue>) {
        self.rows.push(row);
    }
    /// Rows of the provider, in insertion order.
    pub fn rows(&self) -> &[Vec<CellValue>] {
        &self.rows
    }
    /// Mutable access to the rows. The grid only reflects the change after [`Md3DataGrid::refresh`].
    pub fn rows_mut(&mut self) -> &mut Vec<Vec<CellValue>> {
        &mut self.rows
    }
}

impl RowProvider for VecRowProvider {
    fn len(&self) -> usize {
        self.rows.len()
    }
    fn key(&self, row: usize) -> u64 {
        match (&self.key_fn, self.rows.get(row)) {
            (Some(f), Some(cells)) => (f.0)(cells),
            _ => row as u64,
        }
    }
    fn row_of_key(&self, key: u64) -> Option<usize> {
        let f = self.key_fn.as_ref()?;
        self.rows.iter().position(|cells| (f.0)(cells) == key)
    }
    fn columns(&self) -> Option<Vec<String>> {
        Some(self.columns.clone())
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        let Some(c) = self.columns.iter().position(|id| id == column) else {
            return CellValue::Empty;
        };
        self.rows
            .get(row)
            .and_then(|r| r.get(c))
            .cloned()
            .unwrap_or_default()
    }
    fn visit_cells(&self, rows: &[usize], column: &str, visit: &mut dyn FnMut(&CellValue)) {
        let empty = CellValue::Empty;
        let Some(c) = self.columns.iter().position(|id| id == column) else {
            rows.iter().for_each(|_| visit(&empty));
            return;
        };
        for &row in rows {
            visit(self.rows.get(row).and_then(|r| r.get(c)).unwrap_or(&empty));
        }
    }
    fn is_loading(&self) -> bool {
        self.loading
    }
    fn move_row(&mut self, from: usize, to: usize) -> bool {
        let len = self.rows.len();
        if from >= len || to >= len {
            return false;
        }
        if from != to {
            let row = self.rows.remove(from);
            self.rows.insert(to, row);
        }
        true
    }
    fn set_cell(&mut self, row: usize, column: &str, value: CellValue) -> Result<(), String> {
        let c = self
            .columns
            .iter()
            .position(|id| id == column)
            .ok_or_else(|| {
                fill(
                    UiStrings::of(Locale::default()).grid_unknown_column_template,
                    &[column],
                )
            })?;
        let r = self.rows.get_mut(row).ok_or_else(|| {
            UiStrings::of(Locale::default())
                .grid_row_missing
                .to_string()
        })?;
        if r.len() <= c {
            r.resize(c + 1, CellValue::Empty);
        }
        if let Some(slot) = r.get_mut(c) {
            *slot = value;
        }
        Ok(())
    }
    fn is_editable(&self) -> bool {
        true
    }
}
