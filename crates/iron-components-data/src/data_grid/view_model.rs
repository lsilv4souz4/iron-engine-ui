//! Derived data of the grid: view, column window and groups.

use super::*;

/// Grid column: the checkbox one or a data column (index into
/// `columns`).
pub(super) type GridCol = Option<usize>;

pub(super) struct GridData {
    pub(super) provider: AliasedProvider,
    pub(super) columns: Rc<Vec<Column>>,
    /// Position in the view → provider row (filtered and sorted).
    pub(super) order: Vec<usize>,
    /// View positions on the current page.
    pub(super) page: Range<usize>,
    pub(super) checkbox: bool,
    pub(super) locale: Locale,
    pub(super) calendar: CalendarLocale,
    /// Fixed texts of the theme's locale (set in layout).
    pub(super) strings: &'static UiStrings,
    pub(super) auto_widths: Vec<f32>,
    /// Visible columns in grid order: left band (with the
    /// checkbox one), middle and right.
    pub(super) grid_cols: Vec<GridCol>,
    /// How many grid columns there are in each band.
    pub(super) bands: [usize; 3],
    /// Resolved width of each data column, in dp.
    pub(super) widths: Vec<f32>,
    /// Horizontal offset of the middle band (shared with the
    /// mounted bands: pixel-exact sync without redoing the layout).
    pub(super) scroll_x: Rc<Cell<f32>>,
    /// Cell being edited (provider row, data column): its text
    /// is not painted underneath the editor.
    pub(super) editing_cell: Option<(usize, usize)>,
    /// With grouping: the flattened view (groups and rows); `None` otherwise.
    pub(super) entries: Option<Vec<ViewEntry>>,
    /// Groups in depth order (as the tree flattens the nodes).
    pub(super) groups: Vec<GroupRow>,
    /// Footer aggregations: (data column, value) over the filtered
    /// rows.
    pub(super) footer: Vec<(usize, CellValue)>,
    /// Window of mounted columns of the middle band (indices within
    /// the band; clamped to the band size on read). `0..usize::MAX`
    /// mounts all of them.
    pub(super) win: Range<usize>,
    /// Width of the middle columns before the window (band indent).
    pub(super) win_left: f32,
    /// Variable row height (estimate) or `None` (fixed).
    pub(super) variable_rows: Option<f32>,
    /// Geometry and content of the card view.
    pub(super) card: CardSpec,
    /// Sizes of the grid and of its cards in the theme last laid out with.
    pub(super) grid_m: md3_design::DataGridMetrics,
    pub(super) card_m: md3_design::GridCardMetrics,
}

/// The grid's provider plus the column-id aliases that reconcile
/// the grid's [`Column::id`]s with the ids the provider answers to.
///
/// A client that builds `Column::new("modulo", "Módulo")` over a
/// `VecRowProvider::new(["Módulo", …], …)` used to get silently empty cells:
/// every `cell(row, "modulo")` missed. When the provider publishes its
/// columns ([`RowProvider::columns`]), each grid column whose id is unknown
/// to the provider is mapped to a provider column by title (ignoring case
/// and Latin accents) or, when the two lists have the same length and no id
/// matches at all, by position. The alias is applied in `cell`,
/// `visit_cells` and `set_cell`; everything else forwards unchanged.
pub(super) struct AliasedProvider {
    inner: Box<dyn RowProvider>,
    /// `(grid column id, provider column id)`, only for the ids that differ.
    aliases: Vec<(String, String)>,
}

impl std::fmt::Debug for AliasedProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AliasedProvider")
            .field("aliases", &self.aliases)
            .finish_non_exhaustive()
    }
}

impl AliasedProvider {
    pub(super) fn new(inner: Box<dyn RowProvider>, columns: &[Column]) -> Self {
        let mut this = Self {
            inner,
            aliases: Vec::new(),
        };
        this.reconcile(columns);
        this
    }

    /// The provider as a trait object (aliases included).
    pub(super) fn as_ref(&self) -> &dyn RowProvider {
        self
    }

    /// The provider as a mutable trait object (aliases included).
    pub(super) fn as_mut(&mut self) -> &mut dyn RowProvider {
        self
    }

    /// Provider column id for a grid column id.
    fn field<'a>(&'a self, id: &'a str) -> &'a str {
        alias_field(&self.aliases, id)
    }

    /// Rebuilds the aliases for `columns` (construction and column swaps).
    pub(super) fn reconcile(&mut self, columns: &[Column]) {
        self.aliases = resolve_aliases(self.inner.as_ref(), columns, true);
    }
}

/// Provider column id for grid column `id` under `aliases`.
fn alias_field<'a>(aliases: &'a [(String, String)], id: &'a str) -> &'a str {
    aliases
        .iter()
        .find(|(grid, _)| grid == id)
        .map_or(id, |(_, provider)| provider.as_str())
}

/// The `(grid id, provider id)` aliases for the `columns` the provider does
/// not know (see [`AliasedProvider`]); `note` prints what was resolved in a
/// debug build.
pub(super) fn resolve_aliases(
    provider: &dyn RowProvider,
    columns: &[Column],
    note: bool,
) -> Vec<(String, String)> {
    let mut aliases = Vec::new();
    let Some(fields) = provider.columns() else {
        return aliases;
    };
    let debug_note = |message: &str| {
        if note {
            debug_note(message);
        }
    };
    let known = |id: &str| fields.iter().any(|f| f == id);
    let any_match = columns.iter().any(|c| known(&c.id));
    let positional = !any_match && columns.len() == fields.len();
    for (index, column) in columns.iter().enumerate() {
        if known(&column.id) {
            continue;
        }
        let by_title = fields
            .iter()
            .find(|f| fold_for_match(f) == fold_for_match(&column.title));
        let target = by_title.or_else(|| positional.then(|| fields.get(index)).flatten());
        match target {
            Some(field) => {
                debug_note(&format!(
                        "column {:?} matches no provider column (provider has {:?}); reading {:?} by {}",
                        column.id,
                        fields,
                        field,
                        if by_title.is_some() { "title" } else { "position" }
                    ));
                aliases.push((column.id.clone(), field.clone()));
            }
            None => debug_note(&format!(
                "column {:?} matches no provider column (provider has {:?}); its cells are empty",
                column.id, fields
            )),
        }
    }
    aliases
}

/// A borrowed provider read through grid column ids (the [`AliasedProvider`]
/// of a provider the grid does not own yet, as in a background job).
pub(super) struct AliasedRef<'a> {
    pub(super) inner: &'a dyn RowProvider,
    pub(super) aliases: &'a [(String, String)],
}

impl RowProvider for AliasedRef<'_> {
    fn len(&self) -> usize {
        self.inner.len()
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        self.inner.cell(row, alias_field(self.aliases, column))
    }
    fn visit_cells(&self, rows: &[usize], column: &str, visit: &mut dyn FnMut(&CellValue)) {
        self.inner
            .visit_cells(rows, alias_field(self.aliases, column), visit);
    }
}

/// Debug-build note about a column id the provider does not know.
fn debug_note(message: &str) {
    if cfg!(debug_assertions) {
        eprintln!("[iron] Md3DataGrid: {message}");
    }
}

/// Lowercase ASCII with the common Latin accents removed, for comparing a
/// column title ("Módulo") with a provider column id ("modulo").
fn fold_for_match(text: &str) -> String {
    text.chars()
        .filter_map(|c| {
            let c = match c {
                'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'í' | 'ì' | 'î' | 'ï' => 'i',
                'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
                'ú' | 'ù' | 'û' | 'ü' => 'u',
                'ç' => 'c',
                'ñ' => 'n',
                '_' | '-' | ' ' => return None,
                c => c,
            };
            Some(c.to_lowercase().next().unwrap_or(c))
        })
        .collect()
}

impl RowProvider for AliasedProvider {
    fn len(&self) -> usize {
        self.inner.len()
    }
    fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
    fn key(&self, row: usize) -> u64 {
        self.inner.key(row)
    }
    fn row_of_key(&self, key: u64) -> Option<usize> {
        self.inner.row_of_key(key)
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        self.inner.cell(row, self.field(column))
    }
    fn columns(&self) -> Option<Vec<String>> {
        self.inner.columns()
    }
    fn visit_cells(&self, rows: &[usize], column: &str, visit: &mut dyn FnMut(&CellValue)) {
        self.inner.visit_cells(rows, self.field(column), visit);
    }
    fn is_loading(&self) -> bool {
        self.inner.is_loading()
    }
    fn set_cell(&mut self, row: usize, column: &str, value: CellValue) -> Result<(), String> {
        let field = self.field(column).to_owned();
        self.inner.set_cell(row, &field, value)
    }
    fn is_editable(&self) -> bool {
        self.inner.is_editable()
    }
    fn row_height_hint(&self, row: usize) -> Option<f32> {
        self.inner.row_height_hint(row)
    }
    fn move_row(&mut self, from: usize, to: usize) -> bool {
        self.inner.move_row(from, to)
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

/// Column window of the middle band (result of
/// [`Md3DataGrid::column_window`]).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ColumnWindow {
    /// First and last (exclusive) mounted column, within the middle band.
    pub(super) first: usize,
    pub(super) last: usize,
    /// Width of the middle columns before `first` (left spacer).
    pub(super) left_spacer: f32,
    /// Columns that appear in the viewport (within the middle band).
    pub(super) visible: Range<usize>,
}

/// A view position: provider row or group (index into `groups`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewEntry {
    Row(usize),
    Group(usize),
}

/// A group: level, label, rows (range in `order`) and aggregations.
#[derive(Debug, Clone)]
pub(super) struct GroupRow {
    pub(super) level: usize,
    pub(super) label: String,
    pub(super) path: String,
    pub(super) rows: Range<usize>,
    pub(super) expanded: bool,
    pub(super) aggregates: Vec<(usize, CellValue)>,
}

impl GroupRow {
    pub(super) fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.path.hash(&mut h);
        h.finish() | (1 << 63)
    }
}

impl GridData {
    /// View positions (all pages).
    pub(super) fn view_len(&self) -> usize {
        self.entries.as_ref().map_or(self.order.len(), Vec::len)
    }

    pub(super) fn entry_abs(&self, i: usize) -> Option<ViewEntry> {
        match &self.entries {
            Some(e) => e.get(i).copied(),
            None => self.order.get(i).map(|r| ViewEntry::Row(*r)),
        }
    }

    pub(super) fn row_at(&self, view: usize) -> Option<usize> {
        match self.entry_abs(self.page.start + view)? {
            ViewEntry::Row(r) => Some(r),
            ViewEntry::Group(_) => None,
        }
    }

    pub(super) fn group_at(&self, view: usize) -> Option<&GroupRow> {
        match self.entry_abs(self.page.start + view)? {
            ViewEntry::Group(g) => self.groups.get(g),
            ViewEntry::Row(_) => None,
        }
    }

    /// Recomputes the flattened view from the groups (expanded or not).
    pub(super) fn flatten_groups(&mut self) {
        if self.groups.is_empty() {
            self.entries = None;
            return;
        }
        let depth = self.groups.iter().map(|g| g.level + 1).max().unwrap_or(1);
        let mut out = Vec::with_capacity(self.groups.len());
        let mut hidden_below: Option<usize> = None;
        for (i, g) in self.groups.iter().enumerate() {
            if hidden_below.is_some_and(|l| g.level > l) {
                continue;
            }
            hidden_below = None;
            out.push(ViewEntry::Group(i));
            if !g.expanded {
                hidden_below = Some(g.level);
            } else if g.level + 1 == depth {
                out.extend(
                    self.order
                        .get(g.rows.start.min(self.order.len())..g.rows.end.min(self.order.len()))
                        .unwrap_or_default()
                        .iter()
                        .map(|r| ViewEntry::Row(*r)),
                );
            }
        }
        self.entries = Some(out);
    }

    /// Text of a view cell (row or group) in column `dc`.
    pub(super) fn view_cell_text(&self, view: usize, dc: usize, first: bool) -> String {
        if let Some(row) = self.row_at(view) {
            return self.cell_text(row, dc);
        }
        let Some(g) = self.group_at(view) else {
            return String::new();
        };
        if first {
            return g.label.clone();
        }
        match (
            g.aggregates.iter().find(|(c, _)| *c == dc),
            self.columns.get(dc),
        ) {
            (Some((_, v)), Some(col)) => self.format(col, v),
            _ => String::new(),
        }
    }

    pub(super) fn format(&self, column: &Column, value: &CellValue) -> String {
        format_cell(column, value, self.locale, &self.calendar)
    }

    pub(super) fn cell_text(&self, row: usize, c: usize) -> String {
        match self.columns.get(c) {
            Some(column) => self.format(column, &self.provider.cell(row, &column.id)),
            None => String::new(),
        }
    }

    pub(super) fn align(&self, c: usize, row: Option<usize>) -> CellAlign {
        let Some(column) = self.columns.get(c) else {
            return CellAlign::Start;
        };
        column.align.unwrap_or_else(|| {
            let numeric = row.is_some_and(|r| self.provider.cell(r, &column.id).is_numeric());
            if numeric {
                CellAlign::End
            } else {
                CellAlign::Start
            }
        })
    }

    pub(super) fn col_width(&self, gc: GridCol) -> f32 {
        match gc {
            None => self.grid_m.checkbox_column,
            Some(dc) => self.widths.get(dc).copied().unwrap_or(COLUMN_MIN_DP),
        }
    }

    pub(super) fn band_range(&self, band: usize) -> Range<usize> {
        let [l, m, _] = self.bands;
        match band {
            0 => 0..l,
            1 => l..l + m,
            _ => l + m..self.grid_cols.len(),
        }
    }

    /// Grid columns mounted in band `band` (the middle one only the
    /// window; the pinned ones always whole).
    pub(super) fn mounted_range(&self, band: usize) -> Range<usize> {
        let range = self.band_range(band);
        if band != 1 {
            return range;
        }
        let m = range.len();
        let first = self.win.start.min(m);
        let last = self.win.end.min(m).max(first);
        range.start + first..range.start + last
    }

    /// Position of the mounted child of grid column `gc` in its
    /// band (`None` if outside the window).
    pub(super) fn win_of(&self, gc: usize) -> Option<usize> {
        let band = self.band_of(gc);
        let range = self.mounted_range(band);
        range.contains(&gc).then(|| gc - range.start)
    }

    /// Grid column of the mounted child `child` in band `band`.
    pub(super) fn col_of(&self, band: usize, child: usize) -> Option<usize> {
        let range = self.mounted_range(band);
        let gc = range.start + child;
        range.contains(&gc).then_some(gc)
    }

    pub(super) fn band_width(&self, band: usize) -> f32 {
        self.band_range(band)
            .filter_map(|i| self.grid_cols.get(i))
            .map(|gc| self.col_width(*gc))
            .sum()
    }

    /// Band (0, 1 or 2) of grid column `gc_index`.
    pub(super) fn band_of(&self, gc_index: usize) -> usize {
        let [l, m, _] = self.bands;
        if gc_index < l {
            0
        } else if gc_index < l + m {
            1
        } else {
            2
        }
    }

    /// With variable height the body row grows with its content, from
    /// the provider's hint or the estimate; fixed, it takes the row height.
    pub(super) fn size_body_line(&self, mut line: FlexContainer, index: usize) -> FlexContainer {
        if let Some(estimate) = self.variable_rows {
            let h = self
                .row_at(index)
                .and_then(|r| self.provider.row_height_hint(r))
                .map_or(estimate, |h| finite_dp(h, estimate));
            line.style.height = CssValue::Auto;
            line.style.min_height = CssValue::Dp(h);
        }
        line
    }

    /// A row in three bands: left and right fixed, middle scrolling.
    pub(super) fn banded(
        &self,
        height: CssValue,
        make: &mut dyn FnMut(&GridData, GridCol) -> Box<dyn Widget>,
    ) -> FlexContainer {
        let mut line = FlexContainer::row();
        line.style.width = CssValue::Percent(100.0);
        line.style.height = height;
        line.style.flex_shrink = 0.0;
        let band = |w: f32| {
            let mut b = FlexContainer::row();
            b.style.width = CssValue::Dp(w);
            b.style.height = CssValue::Percent(100.0);
            b.style.flex_shrink = 0.0;
            b
        };
        let mut parts: Vec<FlexContainer> = (0..3).map(|i| band(self.band_width(i))).collect();
        for (i, part) in parts.iter_mut().enumerate() {
            for gc in self.mounted_range(i).filter_map(|g| self.grid_cols.get(g)) {
                part.add_child_box(make(self, *gc));
            }
        }
        // The window starts after `win_left` dp of unmounted
        // columns; the band keeps the full width (content = sum of widths).
        if self.win_left > 0.0 {
            if let Some(mid) = parts.get_mut(1) {
                mid.style.padding_left = CssValue::Dp(self.win_left);
            }
        }
        let right = parts.pop().unwrap_or_else(FlexContainer::row);
        let mid = parts.pop().unwrap_or_else(FlexContainer::row);
        let left = parts.pop().unwrap_or_else(FlexContainer::row);
        line.with_child(left)
            .with_child(ScrollBand::new(mid, self.scroll_x.clone()))
            .with_child(right)
    }
}
