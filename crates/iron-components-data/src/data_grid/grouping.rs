//! Groups, totals and CSV export.

use super::*;

impl Md3DataGrid {
    /// Groups by the columns (from the outer to the inner).
    pub fn with_group_by(mut self, ids: &[&str]) -> Self {
        self.set_group_by(ids);
        self
    }

    /// Replaces the grouping columns (`&[]` ungroups). Groups start
    /// collapsed.
    pub fn set_group_by(&mut self, ids: &[&str]) {
        let dcs: Vec<usize> = ids.iter().filter_map(|id| self.dc_of(id)).collect();
        if dcs == self.group_by {
            return;
        }
        self.group_by = dcs;
        self.expanded_groups.clear();
        self.apply_grouping();
        self.after_grouping_changed();
    }

    /// What follows a change of the grouping columns: first page, rows,
    /// columns and the announcement.
    fn after_grouping_changed(&mut self) {
        if let Some(p) = self.paginator_mut() {
            p.set_page(0);
        }
        self.update_page();
        self.sync_body(false);
        self.after_data_change();
        self.relayout_columns();
        self.notify_column_state();
        let text = if self.group_by.is_empty() {
            self.strings.grid_no_grouping.to_string()
        } else {
            fill(
                self.strings.grid_group_count_template,
                &[self.group_count().to_string().as_str()],
            )
        };
        announce(text, AccessibleLive::Polite);
    }

    /// Ids of the grouping columns.
    pub fn group_by(&self) -> Vec<String> {
        self.group_by
            .iter()
            .filter_map(|dc| Some(self.columns.get(*dc)?.id.clone()))
            .collect()
    }

    /// How many groups (all levels).
    pub fn group_count(&self) -> usize {
        self.data.borrow().groups.len()
    }

    /// Duration of the last grouping, in microseconds.
    pub fn last_group_micros(&self) -> u64 {
        self.last_group_micros
    }

    /// Position `view` of the page is a group row: (label, level from
    /// 0, expanded).
    pub fn group_row(&self, view: usize) -> Option<(String, usize, bool)> {
        let data = self.data.borrow();
        let g = data.group_at(view)?;
        Some((g.label.clone(), g.level, g.expanded))
    }

    /// Aggregated value of the column in the footer.
    pub fn footer_value(&self, column: &str) -> Option<CellValue> {
        let dc = self.dc_of(column)?;
        self.ensure_footer();
        let data = self.data.borrow();
        data.footer
            .iter()
            .find(|(c, _)| *c == dc)
            .map(|(_, v)| v.clone())
    }

    /// Aggregated value of a group (position `view` of the page).
    pub fn group_value(&self, view: usize, column: &str) -> Option<CellValue> {
        let dc = self.dc_of(column)?;
        let data = self.data.borrow();
        let g = data.group_at(view)?;
        g.aggregates
            .iter()
            .find(|(c, _)| *c == dc)
            .map(|(_, v)| v.clone())
    }

    /// Expands or collapses the group at position `view`.
    pub fn set_group_expanded(&mut self, view: usize, expanded: bool) -> bool {
        let path = {
            let mut data = self.data.borrow_mut();
            let page_start = data.page.start;
            let Some(ViewEntry::Group(i)) = data.entry_abs(page_start + view) else {
                return false;
            };
            let Some(g) = data.groups.get_mut(i) else {
                return false;
            };
            if g.expanded == expanded {
                return true;
            }
            g.expanded = expanded;
            let path = g.path.clone();
            data.flatten_groups();
            path
        };
        if expanded {
            self.expanded_groups.insert(path);
        } else {
            self.expanded_groups.remove(&path);
        }
        self.update_page();
        self.after_data_change();
        announce(
            if expanded {
                self.strings.grid_group_expanded
            } else {
                self.strings.grid_group_collapsed
            },
            AccessibleLive::Polite,
        );
        true
    }

    /// Expands or collapses all groups.
    pub fn set_all_groups_expanded(&mut self, expanded: bool) {
        {
            let mut data = self.data.borrow_mut();
            for g in &mut data.groups {
                g.expanded = expanded;
            }
            self.expanded_groups = if expanded {
                data.groups.iter().map(|g| g.path.clone()).collect()
            } else {
                std::collections::HashSet::new()
            };
            data.flatten_groups();
        }
        self.update_page();
        self.after_data_change();
    }

    /// Groups the filtered and sorted rows: stable order by the group
    /// keys, depth-first groups with the aggregations, flattened view
    /// like the tree one; and the footer totals.
    pub(super) fn apply_grouping(&mut self) {
        let start = iron_engine_core::time::Instant::now();
        {
            let mut data = self.data.borrow_mut();
            if self.group_by.is_empty() {
                data.groups.clear();
                data.entries = None;
            } else {
                let order = std::mem::take(&mut data.order);
                let grouped = group_rows(&GroupSource {
                    provider: data.provider.as_ref(),
                    columns: &self.columns,
                    group_by: &self.group_by,
                    order: &order,
                    locale: data.locale,
                    calendar: &data.calendar,
                    strings: data.strings,
                    expanded: &self.expanded_groups,
                    parallel: self.parallel_sort,
                });
                data.install_grouping(grouped);
                self.footer_fresh.set(true);
                self.footer_computes.set(self.footer_computes.get() + 1);
            }
        }
        self.last_group_micros = start.elapsed().as_micros() as u64;
        if self.group_by.is_empty() {
            self.compute_footer();
        }
        self.refresh_footer();
    }

    /// Like [`Md3DataGrid::with_group_by`], with the grouping already
    /// computed by [`PreparedGrouping::compute`] (in the background job that
    /// loads the rows, for example): the grid installs it without grouping
    /// again on the UI thread. When the grid no longer matches what was
    /// prepared (other columns or rows, another locale, a sort or filter
    /// already applied), it groups by itself, with the same result.
    pub fn with_prepared_grouping(mut self, prepared: PreparedGrouping) -> Self {
        self.set_prepared_grouping(prepared);
        self
    }

    /// Like [`Md3DataGrid::set_group_by`], with the grouping already
    /// computed (see [`Md3DataGrid::with_prepared_grouping`]).
    pub fn set_prepared_grouping(&mut self, prepared: PreparedGrouping) {
        if !self.prepared_matches(&prepared) {
            let ids: Vec<&str> = prepared.group_by.iter().map(String::as_str).collect();
            self.set_group_by(&ids);
            return;
        }
        let start = iron_engine_core::time::Instant::now();
        self.group_by = prepared.group_dcs;
        self.expanded_groups.clear();
        {
            let mut data = self.data.borrow_mut();
            data.install_grouping(prepared.grouped);
            // Prepared with the default strings; the grid may already show
            // another locale's.
            if !std::ptr::eq(data.strings, UiStrings::of(prepared.locale)) {
                data.relabel_groups(&self.group_by);
            }
        }
        self.footer_fresh.set(true);
        self.footer_computes.set(self.footer_computes.get() + 1);
        self.last_group_micros = start.elapsed().as_micros() as u64;
        self.prepared_installs += 1;
        self.refresh_footer();
        self.after_grouping_changed();
    }

    /// Prepared groupings installed as they were (cost diagnostic: the
    /// others were grouped again by the grid).
    #[doc(hidden)]
    pub fn prepared_grouping_installs(&self) -> u64 {
        self.prepared_installs
    }

    /// Whether `prepared` is what [`Md3DataGrid::apply_grouping`] would
    /// compute now for its grouping columns.
    fn prepared_matches(&self, prepared: &PreparedGrouping) -> bool {
        let dcs: Vec<usize> = prepared
            .group_by
            .iter()
            .filter_map(|id| self.dc_of(id))
            .collect();
        let data = self.data.borrow();
        !dcs.is_empty()
            && dcs == prepared.group_dcs
            && dcs != self.group_by
            && self
                .columns
                .iter()
                .map(ColumnSig::of)
                .eq(prepared.columns.iter().cloned())
            && data.provider.len() == prepared.rows
            && data.order.len() == prepared.rows
            && data.order.iter().enumerate().all(|(i, r)| i == *r)
            && data.locale == prepared.locale
    }

    /// Aggregations of the filtered rows for the footer.
    pub(super) fn compute_footer(&self) {
        let mut data = self.data.borrow_mut();
        let footer: Vec<(usize, CellValue)> = self
            .columns
            .iter()
            .enumerate()
            .filter_map(|(dc, c)| {
                let agg = c.aggregate?;
                let mut acc = Accumulator::for_aggregate(agg);
                data.provider
                    .visit_cells(&data.order, &c.id, &mut |v| acc.add(v));
                Some((dc, acc.result(agg)))
            })
            .collect();
        data.footer = footer;
        drop(data);
        self.footer_fresh.set(true);
        self.footer_computes.set(self.footer_computes.get() + 1);
    }

    /// Computes the footer unless the current one already matches the rows
    /// (rebuilds that only change chrome keep it; a builder chain computes it
    /// once, when first shown or queried).
    pub(super) fn ensure_footer(&self) {
        if !self.footer_fresh.get() {
            self.compute_footer();
        }
    }

    /// Footer aggregations computed so far (cost diagnostic).
    #[doc(hidden)]
    pub fn footer_compute_count(&self) -> u64 {
        self.footer_computes.get()
    }

    pub(super) fn build_footer(&self) -> Box<dyn Widget> {
        self.ensure_footer();
        let data = self.data.borrow();
        let first = data.grid_cols.iter().find_map(|gc| *gc);
        let row = data.banded(CssValue::Dp(self.row_height), &mut |data, gc| {
            let Some(dc) = gc else {
                return Box::new(GridTextCell::new(
                    String::new(),
                    CellAlign::Start,
                    checkbox_style(),
                ));
            };
            let style = fixed_cell_style(data.col_width(gc));
            let value = data.footer.iter().find(|(c, _)| *c == dc).map(|(_, v)| v);
            let text = match (value, data.columns.get(dc)) {
                (Some(v), Some(col)) => data.format(col, v),
                (None, _) if Some(dc) == first => data.strings.grid_total_label.to_string(),
                _ => String::new(),
            };
            let align = if value.is_some() {
                CellAlign::End
            } else {
                CellAlign::Start
            };
            Box::new(GridTextCell::new(text, align, style))
        });
        Box::new(row)
    }

    pub(super) fn refresh_footer(&mut self) {
        self.footer_widget_stale = false;
        let Some(i) = self.footer_index() else {
            return;
        };
        let footer = self.build_footer();
        if let Some(slot) = self.content.get_mut(i) {
            *slot = footer;
        }
    }

    /// Footer text for screen readers.
    pub(super) fn footer_summary(&self) -> String {
        self.ensure_footer();
        let data = self.data.borrow();
        data.footer
            .iter()
            .filter_map(|(dc, v)| {
                let col = data.columns.get(*dc)?;
                let value = data.format(col, v);
                Some(fill(
                    data.strings.grid_footer_summary_template,
                    &[
                        col.aggregate?.label_in(data.strings),
                        col.title.as_str(),
                        value.as_str(),
                    ],
                ))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// CSV field separator in the locale: `;` when the comma is the
    /// decimal separator (as spreadsheets expect), otherwise `,`.
    pub fn csv_delimiter(&self) -> char {
        if self.data.borrow().locale.number_symbols().decimal == ',' {
            ';'
        } else {
            ','
        }
    }

    /// The filtered and sorted rows (all pages, without group
    /// rows), in the visible columns and in the grid order, with the titles in the
    /// first row; values in the edit text (which round-trips losslessly through
    /// [`Md3DataGrid::parse_value`]).
    pub fn export_delimited(&self, delimiter: char) -> String {
        let data = self.data.borrow();
        let cols: Vec<&Column> = data
            .grid_cols
            .iter()
            .filter_map(|gc| data.columns.get((*gc)?))
            .collect();
        let mut lines = Vec::with_capacity(data.order.len() + 1);
        lines.push(cols.iter().map(|c| c.title.clone()).collect::<Vec<_>>());
        for r in &data.order {
            lines.push(
                cols.iter()
                    .map(|c| {
                        cell_edit_text(&data.provider.cell(*r, &c.id), data.locale, &data.calendar)
                    })
                    .collect(),
            );
        }
        to_delimited(&lines, delimiter)
    }

    /// CSV with UTF-8 BOM and the locale separator (see
    /// [`Md3DataGrid::csv_delimiter`]).
    pub fn export_csv(&self) -> String {
        format!("\u{feff}{}", self.export_delimited(self.csv_delimiter()))
    }

    /// Suggested CSV file name: the grid label or `dados.csv`.
    pub(super) fn csv_file_name(&self) -> String {
        if self.label.is_empty() {
            "dados.csv".to_string()
        } else {
            format!("{}.csv", self.label)
        }
    }

    /// Asks for the file through the native save dialog (without blocking the
    /// UI) and writes the CSV. `on_done` runs on the dialog thread with the written
    /// path, `None` if the user canceled, or the error (on the web the dialogs
    /// answer "unsupported").
    pub fn export_csv_to_file<F>(
        &self,
        dialogs: &iron_controls::widget_kit::services::FileDialogService,
        on_done: F,
    ) -> Result<(), String>
    where
        F: FnOnce(Result<Option<std::path::PathBuf>, String>) + Send + 'static,
    {
        let text = self.export_csv();
        let name = self.csv_file_name();
        let options = iron_controls::widget_kit::services::FileDialogOptions::new(
            self.strings.grid_export_dialog_title,
        )
        .with_file_name(name)
        .with_filter(iron_controls::widget_kit::services::FileFilter::new(
            self.strings.grid_csv_filter_name,
            ["csv"],
        ));
        dialogs
            .save_file_async(options, move |result| {
                on_done(match result {
                    Ok(Some(path)) => std::fs::write(&path, text.as_bytes())
                        .map(|_| Some(path))
                        .map_err(|e| e.to_string()),
                    Ok(None) => Ok(None),
                    Err(e) => Err(format!("{e:?}")),
                });
            })
            .map_err(|e| format!("{e:?}"))
    }

    /// Keys of a group row: Enter and Space toggle, Right
    /// expands, Left collapses.
    pub(super) fn group_key(&mut self, key: KeyCode) -> bool {
        let Some(view) = self.focus_row.checked_sub(1) else {
            return false;
        };
        let Some((_, _, expanded)) = self.group_row(view) else {
            return false;
        };
        match key {
            KeyCode::Enter | KeyCode::Space => self.set_group_expanded(view, !expanded),
            KeyCode::ArrowRight if !expanded => self.set_group_expanded(view, true),
            KeyCode::ArrowLeft if expanded => self.set_group_expanded(view, false),
            _ => false,
        }
    }
}

/// What the grouping reads: the rows in view order and how to label them.
pub(super) struct GroupSource<'a> {
    pub(super) provider: &'a dyn RowProvider,
    pub(super) columns: &'a [Column],
    pub(super) group_by: &'a [usize],
    pub(super) order: &'a [usize],
    pub(super) locale: Locale,
    pub(super) calendar: &'a CalendarLocale,
    pub(super) strings: &'static UiStrings,
    pub(super) expanded: &'a std::collections::HashSet<String>,
    pub(super) parallel: bool,
}

/// A computed grouping: rows in group order, groups depth-first and the
/// footer totals.
#[derive(Debug, Clone)]
pub(super) struct Grouped {
    order: Vec<usize>,
    groups: Vec<GroupRow>,
    footer: Vec<(usize, CellValue)>,
}

impl GridData {
    /// Installs a computed grouping and flattens the view.
    pub(super) fn install_grouping(&mut self, grouped: Grouped) {
        self.order = grouped.order;
        self.groups = grouped.groups;
        self.footer = grouped.footer;
        self.flatten_groups();
    }
}

/// Groups `src.order`: stable sort by the group keys, then the groups with
/// their aggregations and the footer in one pass.
pub(super) fn group_rows(src: &GroupSource<'_>) -> Grouped {
    let order = src.order;
    let keys: Vec<SortColumn> = src
        .group_by
        .iter()
        .filter_map(|dc| src.columns.get(*dc))
        .map(|c| SortColumn::read(src.provider, order, &c.id))
        .collect();
    let mut idx: Vec<usize> = (0..order.len()).collect();
    let cmp = |a: &usize, b: &usize| -> Ordering {
        for column in &keys {
            let Some(o) = column.compare(*a, *b) else {
                continue;
            };
            if o != Ordering::Equal {
                return o;
            }
        }
        Ordering::Equal
    };
    sort_permutation(&mut idx, src.parallel, cmp);
    let sorted: Vec<usize> = idx.iter().filter_map(|i| order.get(*i).copied()).collect();
    let keys: Vec<Vec<CellValue>> = keys.into_iter().map(|c| c.permuted(&idx).values).collect();
    let aggregated: Vec<(usize, Aggregate)> = src
        .columns
        .iter()
        .enumerate()
        .filter_map(|(dc, c)| Some((dc, c.aggregate?)))
        .collect();
    let mut groups = Vec::new();
    // The top-level groups cover every row in order, so the footer
    // accumulates in the same pass, value by value in the same sequence as
    // `compute_footer` (identical totals).
    let mut footer: Vec<Accumulator> = aggregated
        .iter()
        .map(|(_, agg)| Accumulator::for_aggregate(*agg))
        .collect();
    build_groups(
        &GroupInput {
            src,
            keys: &keys,
            order: &sorted,
            aggregated: &aggregated,
        },
        0,
        0..sorted.len(),
        "",
        &mut groups,
        Some(&mut footer),
    );
    let footer = aggregated
        .iter()
        .zip(&footer)
        .map(|((dc, agg), acc)| (*dc, acc.result(*agg)))
        .collect();
    Grouped {
        order: sorted,
        groups,
        footer,
    }
}

/// What of a column the grouping depends on (a prepared grouping is
/// installed only over the same columns).
#[derive(Debug, Clone, PartialEq)]
struct ColumnSig {
    id: String,
    title: String,
    aggregate: Option<Aggregate>,
    formatted: bool,
}

impl ColumnSig {
    fn of(column: &Column) -> Self {
        Self {
            id: column.id.clone(),
            title: column.title.clone(),
            aggregate: column.aggregate,
            formatted: column.formatter.is_some(),
        }
    }
}

/// A grouping computed away from the grid, typically in the background job
/// that loads the rows, so that mounting a large grouped grid does not group
/// on the UI thread (see [`Md3DataGrid::with_prepared_grouping`]).
///
/// It is what the grid computes right after [`Md3DataGrid::new`] with the
/// same column definitions and provider: rows in provider order, default
/// locale, groups collapsed. A column formatter must be the same one the
/// grid gets (it writes the group labels). The grid checks the columns, the
/// row count, the row order and the locale before installing it, not the
/// cell values: rows changed between [`PreparedGrouping::compute`] and the
/// install (a reactive list updated meanwhile) must be grouped with
/// [`Md3DataGrid::set_group_by`] instead.
#[derive(Debug, Clone)]
pub struct PreparedGrouping {
    group_by: Vec<String>,
    group_dcs: Vec<usize>,
    columns: Vec<ColumnSig>,
    rows: usize,
    locale: Locale,
    grouped: Grouped,
}

impl PreparedGrouping {
    /// Groups the rows of `provider` by the columns `group_by` (from the
    /// outer to the inner), reading them as a grid with `columns` would.
    /// Runs on any thread: it only reads `provider`.
    pub fn compute(columns: &[Column], provider: &dyn RowProvider, group_by: &[&str]) -> Self {
        let aliases = resolve_aliases(provider, columns, false);
        let reader = AliasedRef {
            inner: provider,
            aliases: &aliases,
        };
        let group_dcs: Vec<usize> = group_by
            .iter()
            .filter_map(|id| columns.iter().position(|c| c.id == *id))
            .collect();
        let rows = provider.len();
        let order: Vec<usize> = (0..rows).collect();
        let locale = Locale::default();
        let calendar = CalendarLocale::for_locale(locale);
        let expanded = std::collections::HashSet::new();
        let grouped = group_rows(&GroupSource {
            provider: &reader,
            columns,
            group_by: &group_dcs,
            order: &order,
            locale,
            calendar: &calendar,
            strings: UiStrings::of(locale),
            expanded: &expanded,
            parallel: false,
        });
        Self {
            group_by: group_by.iter().map(|id| (*id).to_string()).collect(),
            group_dcs,
            columns: columns.iter().map(ColumnSig::of).collect(),
            rows,
            locale,
            grouped,
        }
    }

    /// How many groups (all levels).
    pub fn group_count(&self) -> usize {
        self.grouped.groups.len()
    }
}

/// Label of a group row: column title, key text and row count.
fn group_label(
    column: &Column,
    text: &str,
    count: usize,
    fmt: &NumberFormat,
    strings: &UiStrings,
) -> String {
    let marker = if text.is_empty() {
        strings.grid_empty_cell_marker
    } else {
        text
    };
    fill(
        strings.grid_cell_label_template,
        &[
            column.title.as_str(),
            marker,
            fmt.format(count as f64).as_str(),
        ],
    )
}

impl GridData {
    /// Writes the group labels again with the current interface strings
    /// (they change with the theme's locale at layout); keys, counts and
    /// totals stay, so nothing is grouped again.
    pub(super) fn relabel_groups(&mut self, group_by: &[usize]) {
        let fmt = NumberFormat::for_locale(self.locale).with_fraction_digits(0, 0);
        let strings = self.strings;
        let columns = self.columns.clone();
        for group in &mut self.groups {
            let Some(column) = group_by.get(group.level).and_then(|dc| columns.get(*dc)) else {
                continue;
            };
            let text = group.path.rsplit('\u{1f}').next().unwrap_or_default();
            group.label = group_label(column, text, group.rows.len(), &fmt, strings);
        }
    }
}

struct GroupInput<'a> {
    src: &'a GroupSource<'a>,
    keys: &'a [Vec<CellValue>],
    order: &'a [usize],
    aggregated: &'a [(usize, Aggregate)],
}

/// Groups of `range` at level `level`, depth-first.
fn build_groups(
    input: &GroupInput<'_>,
    level: usize,
    range: Range<usize>,
    parent: &str,
    out: &mut Vec<GroupRow>,
    mut footer: Option<&mut Vec<Accumulator>>,
) {
    let src = input.src;
    let (Some(keys), Some(&dc)) = (input.keys.get(level), src.group_by.get(level)) else {
        return;
    };
    let Some(column) = src.columns.get(dc) else {
        return;
    };
    let fmt = NumberFormat::for_locale(src.locale).with_fraction_digits(0, 0);
    let mut start = range.start;
    while start < range.end {
        let Some(value) = keys.get(start) else {
            break;
        };
        let mut end = start + 1;
        while end < range.end
            && keys
                .get(end)
                .is_some_and(|v| v.compare(value) == Ordering::Equal)
        {
            end += 1;
        }
        let text = format_cell(column, value, src.locale, src.calendar);
        let path = format!("{parent}\u{1f}{text}");
        let label = group_label(column, &text, end - start, &fmt, src.strings);
        let mut aggregates = Vec::with_capacity(input.aggregated.len());
        for (k, (adc, agg)) in input.aggregated.iter().enumerate() {
            let mut acc = Accumulator::for_aggregate(*agg);
            let mut total = footer.as_deref_mut().and_then(|f| f.get_mut(k));
            if let Some(id) = src.columns.get(*adc).map(|c| &c.id) {
                src.provider.visit_cells(
                    input.order.get(start..end).unwrap_or(&[]),
                    id,
                    &mut |v| {
                        acc.add(v);
                        if let Some(total) = total.as_deref_mut() {
                            total.add(v);
                        }
                    },
                );
            }
            aggregates.push((*adc, acc.result(*agg)));
        }
        out.push(GroupRow {
            level,
            label,
            expanded: src.expanded.contains(&path),
            path: path.clone(),
            rows: start..end,
            aggregates,
        });
        build_groups(input, level + 1, start..end, &path, out, None);
        start = end;
    }
}
