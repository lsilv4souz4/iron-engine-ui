//! CSS Grid styles: track sizes, track lists and item placement.

use crate::length::Length;

/// The minimum of a track's size (`minmax(<min>, …)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MinTrack {
    /// A fixed size in points.
    Points(f32),
    /// A percentage of the grid container's inner size.
    Percent(f32),
    /// The items' minimum contributions.
    Auto,
    /// The items' min-content contributions.
    MinContent,
    /// The items' max-content contributions.
    MaxContent,
}

/// The maximum of a track's size (`minmax(…, <max>)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaxTrack {
    /// A fixed size in points.
    Points(f32),
    /// A percentage of the grid container's inner size.
    Percent(f32),
    /// A share of the free space (`fr`).
    Fr(f32),
    /// The items' max-content contributions (and stretched by alignment).
    Auto,
    /// The items' min-content contributions.
    MinContent,
    /// The items' max-content contributions.
    MaxContent,
    /// `fit-content(<limit>)`: max-content, but no more than the limit.
    FitContent(Length),
}

/// The size of one track: `minmax(min, max)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackSize {
    /// Minimum sizing function.
    pub min: MinTrack,
    /// Maximum sizing function.
    pub max: MaxTrack,
}

impl TrackSize {
    /// A fixed size in points.
    pub const fn points(value: f32) -> Self {
        Self {
            min: MinTrack::Points(value),
            max: MaxTrack::Points(value),
        }
    }

    /// A percentage of the container's inner size.
    pub const fn percent(value: f32) -> Self {
        Self {
            min: MinTrack::Percent(value),
            max: MaxTrack::Percent(value),
        }
    }

    /// `<n>fr`, which is `minmax(auto, <n>fr)`.
    pub const fn fr(value: f32) -> Self {
        Self {
            min: MinTrack::Auto,
            max: MaxTrack::Fr(value),
        }
    }

    /// `auto`.
    pub const fn auto() -> Self {
        Self {
            min: MinTrack::Auto,
            max: MaxTrack::Auto,
        }
    }

    /// `min-content`.
    pub const fn min_content() -> Self {
        Self {
            min: MinTrack::MinContent,
            max: MaxTrack::MinContent,
        }
    }

    /// `max-content`.
    pub const fn max_content() -> Self {
        Self {
            min: MinTrack::MaxContent,
            max: MaxTrack::MaxContent,
        }
    }

    /// `minmax(min, max)`.
    pub const fn minmax(min: MinTrack, max: MaxTrack) -> Self {
        Self { min, max }
    }

    /// `fit-content(limit)`, which is `minmax(auto, fit-content(limit))`.
    pub const fn fit_content(limit: Length) -> Self {
        Self {
            min: MinTrack::Auto,
            max: MaxTrack::FitContent(limit),
        }
    }
}

impl Default for TrackSize {
    fn default() -> Self {
        Self::auto()
    }
}

/// How many times a `repeat()` repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repetition {
    /// A fixed count.
    Count(u16),
    /// As many as fit; empty repeated tracks stay.
    AutoFill,
    /// As many as fit; empty repeated tracks collapse.
    AutoFit,
}

/// A grid line or grid area name (`[sidebar]`, `grid-area: sidebar`).
///
/// Kept as a 64-bit hash of the text, so styles stay `Copy`; two different
/// names in one grid sharing a hash is vanishingly unlikely.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct GridName(u64);

impl GridName {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    /// The name `text`.
    pub const fn new(text: &str) -> Self {
        Self(Self::OFFSET).with_suffix(text)
    }

    /// This name followed by `suffix` (`"a"` and `"-start"` give `"a-start"`).
    pub const fn with_suffix(self, suffix: &str) -> Self {
        // FNV-1a hashes text in one pass, so a suffix continues the hash.
        let mut bytes = suffix.as_bytes();
        let mut hash = self.0;
        while let [first, rest @ ..] = bytes {
            hash ^= *first as u64;
            hash = hash.wrapping_mul(Self::PRIME);
            bytes = rest;
        }
        Self(hash)
    }
}

impl From<&str> for GridName {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl std::fmt::Debug for GridName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GridName({:#018x})", self.0)
    }
}

/// One entry of a track list.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackListItem {
    /// A single track.
    Track(TrackSize),
    /// Names of the line at this point of the list (`[a b]`).
    Names(Vec<GridName>),
    /// `repeat(count, …)`: tracks and line names, repeated. A repeat inside
    /// a repeat is ignored, as CSS does not allow one.
    Repeat(Repetition, Vec<TrackListItem>),
    /// `subgrid` (CSS Grid level 2). The axis takes the tracks of the
    /// parent grid that this item spans, with the parent's gap; the inner
    /// lists name the subgrid's lines in order (`[a] [b c] []`), on top of
    /// nothing else. Any other entry on the same axis is ignored. Without
    /// a grid parent the axis lays out as if it had no explicit tracks.
    Subgrid(Vec<Vec<GridName>>),
}

/// The direction auto-placed items fill the grid in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GridAutoFlow {
    /// Row by row (`grid-auto-flow: row`).
    #[default]
    Row,
    /// Column by column.
    Column,
    /// Row by row, filling earlier holes (`row dense`).
    RowDense,
    /// Column by column, filling earlier holes (`column dense`).
    ColumnDense,
}

impl GridAutoFlow {
    /// `true` for the column flows.
    pub fn is_column(self) -> bool {
        matches!(self, Self::Column | Self::ColumnDense)
    }

    /// `true` for the dense flows.
    pub fn is_dense(self) -> bool {
        matches!(self, Self::RowDense | Self::ColumnDense)
    }
}

/// A grid container's track definitions (CSS `grid-template-*`,
/// `grid-auto-*`, `grid-auto-flow`). Kept on the node apart from
/// [`crate::Style`], which stays `Copy`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridTemplate {
    /// Explicit columns.
    pub columns: Vec<TrackListItem>,
    /// Explicit rows.
    pub rows: Vec<TrackListItem>,
    /// Sizes of implicit columns, cycled.
    pub auto_columns: Vec<TrackSize>,
    /// Sizes of implicit rows, cycled.
    pub auto_rows: Vec<TrackSize>,
    /// Auto-placement direction.
    pub auto_flow: GridAutoFlow,
    /// Named areas (`grid-template-areas`); see [`GridTemplate::parse_areas`].
    /// Each area names its edge lines `<name>-start` and `<name>-end`, and
    /// the explicit grid grows to hold every area.
    pub areas: Vec<GridArea>,
}

impl GridTemplate {
    /// The columns are a subgrid of the parent's.
    pub fn is_subgrid_columns(&self) -> bool {
        self.columns
            .iter()
            .any(|item| matches!(item, TrackListItem::Subgrid(_)))
    }

    /// The rows are a subgrid of the parent's.
    pub fn is_subgrid_rows(&self) -> bool {
        self.rows
            .iter()
            .any(|item| matches!(item, TrackListItem::Subgrid(_)))
    }

    /// The line names a subgrid axis declares, in order.
    pub fn subgrid_names(list: &[TrackListItem]) -> &[Vec<GridName>] {
        list.iter()
            .find_map(|item| match item {
                TrackListItem::Subgrid(names) => Some(names.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }
}

/// A named area, in line indices (0 is the first explicit line), the end
/// excluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridArea {
    /// The area's name.
    pub name: GridName,
    /// First row line and the line after the last row.
    pub rows: (u16, u16),
    /// First column line and the line after the last column.
    pub columns: (u16, u16),
}

/// Why `grid-template-areas` text is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GridAreasError {
    /// A row has a different number of cells than the first one.
    UnevenRow {
        /// The row, counted from 0.
        row: usize,
        /// Cells in that row.
        cells: usize,
        /// Cells in the first row.
        expected: usize,
    },
    /// A name's cells do not form one filled rectangle.
    NotRectangle {
        /// The name.
        name: String,
    },
    /// More rows or columns than a grid can have.
    TooLarge,
}

impl std::fmt::Display for GridAreasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnevenRow {
                row,
                cells,
                expected,
            } => write!(
                f,
                "grid areas: row {row} has {cells} cells, the first row has {expected}"
            ),
            Self::NotRectangle { name } => {
                write!(f, "grid areas: the cells of `{name}` are not one rectangle")
            }
            Self::TooLarge => write!(f, "grid areas: too many rows or columns"),
        }
    }
}

impl std::error::Error for GridAreasError {}

impl GridTemplate {
    /// Areas from `grid-template-areas` rows: one string per row, cells
    /// separated by spaces, `.` (or a run of dots) for an unnamed cell.
    /// `["header header", "nav main"]` gives `header` over two columns.
    pub fn parse_areas(rows: &[&str]) -> Result<Vec<GridArea>, GridAreasError> {
        let cells: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.split_whitespace().collect())
            .collect();
        let width = cells.first().map_or(0, Vec::len);
        for (row, line) in cells.iter().enumerate() {
            if line.len() != width {
                return Err(GridAreasError::UnevenRow {
                    row,
                    cells: line.len(),
                    expected: width,
                });
            }
        }
        // Name, first and last row, first and last column, cell count.
        let mut found: Vec<(&str, usize, usize, usize, usize, usize)> = Vec::new();
        for (r, line) in cells.iter().enumerate() {
            for (c, cell) in line.iter().enumerate() {
                if cell.chars().all(|ch| ch == '.') {
                    continue;
                }
                match found.iter_mut().find(|e| e.0 == *cell) {
                    Some(e) => {
                        e.1 = e.1.min(r);
                        e.2 = e.2.max(r);
                        e.3 = e.3.min(c);
                        e.4 = e.4.max(c);
                        e.5 += 1;
                    }
                    None => found.push((cell, r, r, c, c, 1)),
                }
            }
        }
        let line = |v: usize| u16::try_from(v).map_err(|_| GridAreasError::TooLarge);
        let mut areas = Vec::with_capacity(found.len());
        for (name, r0, r1, c0, c1, count) in found {
            if (r1 - r0 + 1) * (c1 - c0 + 1) != count {
                return Err(GridAreasError::NotRectangle {
                    name: name.to_string(),
                });
            }
            areas.push(GridArea {
                name: GridName::new(name),
                rows: (line(r0)?, line(r1 + 1)?),
                columns: (line(c0)?, line(c1 + 1)?),
            });
        }
        Ok(areas)
    }
}

/// One edge of an item's grid area (`grid-row-start` and the like).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GridLine {
    /// Auto-placed.
    #[default]
    Auto,
    /// A line number: 1 is the first explicit line, -1 the last.
    Line(i16),
    /// Spans this many tracks from the other edge.
    Span(u16),
    /// A name alone: the edge of the area so named (`<name>-start` or
    /// `<name>-end`), else the first line with that name.
    Name(GridName),
    /// The nth line with this name; negative counts from the end. Past the
    /// named lines, every implicit line counts as having the name.
    NamedLine(GridName, i16),
    /// Spans to the nth line with this name, away from the other edge.
    NamedSpan(GridName, u16),
}

/// An item's placement on one axis: start and end lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GridPlacement {
    /// `grid-*-start`.
    pub start: GridLine,
    /// `grid-*-end`.
    pub end: GridLine,
}

impl GridPlacement {
    /// The area `name` (`grid-row: name` or `grid-column: name`).
    pub const fn area(name: GridName) -> Self {
        Self {
            start: GridLine::Name(name),
            end: GridLine::Name(name),
        }
    }

    /// Starts at `line` and spans `span` tracks.
    pub const fn span_from(line: i16, span: u16) -> Self {
        Self {
            start: GridLine::Line(line),
            end: GridLine::Span(span),
        }
    }
}
