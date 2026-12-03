//! CSS Grid on the layout engine's grid algorithm.
//!
//! [`GridStyle`] is a [`FlexDivStyle`] (box model, size, padding, gaps,
//! alignment) plus the grid properties: `grid-template-columns/rows`
//! ([`GridTrack`], with `fr`, dp, px, %, `auto`, `min-content`,
//! `max-content`, `minmax()` and `repeat(N | auto-fill | auto-fit, ...)`),
//! `grid-auto-rows/columns`, `grid-auto-flow`, `grid-template-areas`
//! ([`GridStyle::with_areas`]) and `justify-items`. Lengths in
//! dp are resolved with the frame's [`CssContext`] like every other value.
//! Children are placed with [`GridItem`] (`grid-column` / `grid-row`: line,
//! span or named area, plus `justify-self` / `align-self`).
//!
//! ```
//! use iron_engine_core::css::{GridStyle, GridTrack, TrackBreadth, TrackSize};
//! // Responsive catalog: as many 160 dp columns as fit, sharing the rest.
//! let catalog = GridStyle::new()
//!     .with_columns(vec![GridTrack::auto_fill(vec![TrackSize::minmax(
//!         TrackBreadth::Dp(160.0),
//!         TrackBreadth::Fr(1.0),
//!     )])])
//!     .with_gap(12.0);
//! # let _ = catalog;
//! ```

use crate::css::flexbox::FlexDivStyle;
use crate::css::values::{CssContext, CssValue};
use crate::layout::{
    AlignItems, AlignSelf, Display, GridTemplate, JustifyContent, LayoutStyle, Length,
};
use iron_layout::{GridArea, MaxTrack, MinTrack, Repetition, TrackListItem};

pub use iron_layout::{GridAreasError, GridAutoFlow, GridName};

/// `justify-items` takes the same values as `align-items`.
pub type JustifyItems = AlignItems;
/// `justify-self` takes the same values as `align-self`.
pub type JustifySelf = AlignSelf;

/// One end of a track size: a length, a fraction or a content keyword.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackBreadth {
    /// Logical dp (scaled with the window).
    Dp(f32),
    /// Physical px.
    Px(f32),
    /// Percent (0..=100) of the grid container's content box.
    Percent(f32),
    /// Fraction of the free space (`fr`). As a minimum it means `auto`, as in CSS.
    Fr(f32),
    /// `auto`.
    Auto,
    /// `min-content`.
    MinContent,
    /// `max-content`.
    MaxContent,
    /// `fit-content(<limit>)` as a maximum: the items' max-content
    /// size, but no more than the limit (points, a percentage of the
    /// container's inner size). As a minimum
    /// it means `auto`, as in CSS; build the track with
    /// [`TrackSize::fit_content`].
    FitContent(Length),
}

impl TrackBreadth {
    fn length_px(self, ctx: &CssContext) -> Option<f32> {
        match self {
            Self::Dp(v) => CssValue::Dp(v).resolve_px(ctx),
            Self::Px(v) => Some(v),
            _ => None,
        }
    }

    fn to_min(self, ctx: &CssContext) -> MinTrack {
        match self {
            Self::Dp(_) | Self::Px(_) => {
                self.length_px(ctx).map_or(MinTrack::Auto, MinTrack::Points)
            }
            Self::Percent(p) => MinTrack::Percent(p),
            Self::Fr(_) | Self::Auto | Self::FitContent(_) => MinTrack::Auto,
            Self::MinContent => MinTrack::MinContent,
            Self::MaxContent => MinTrack::MaxContent,
        }
    }

    fn to_max(self, ctx: &CssContext) -> MaxTrack {
        match self {
            Self::Dp(_) | Self::Px(_) => {
                self.length_px(ctx).map_or(MaxTrack::Auto, MaxTrack::Points)
            }
            Self::Percent(p) => MaxTrack::Percent(p),
            Self::Fr(f) => MaxTrack::Fr(f),
            Self::Auto => MaxTrack::Auto,
            Self::MinContent => MaxTrack::MinContent,
            Self::MaxContent => MaxTrack::MaxContent,
            Self::FitContent(limit) => MaxTrack::FitContent(limit),
        }
    }
}

/// Size of one track: `minmax(min, max)`; the single forms set both ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackSize {
    /// Minimum breadth.
    pub min: TrackBreadth,
    /// Maximum breadth.
    pub max: TrackBreadth,
}

impl TrackSize {
    /// `<n>dp`.
    pub fn dp(value: f32) -> Self {
        Self::both(TrackBreadth::Dp(value))
    }
    /// `<n>px`.
    pub fn px(value: f32) -> Self {
        Self::both(TrackBreadth::Px(value))
    }
    /// `<n>%`.
    pub fn percent(value: f32) -> Self {
        Self::both(TrackBreadth::Percent(value))
    }
    /// `<n>fr` (as CSS: `minmax(auto, <n>fr)`).
    pub fn fr(value: f32) -> Self {
        Self::minmax(TrackBreadth::Auto, TrackBreadth::Fr(value))
    }
    /// `auto`.
    pub fn auto() -> Self {
        Self::both(TrackBreadth::Auto)
    }
    /// `min-content`.
    pub fn min_content() -> Self {
        Self::both(TrackBreadth::MinContent)
    }
    /// `max-content`.
    pub fn max_content() -> Self {
        Self::both(TrackBreadth::MaxContent)
    }
    /// `minmax(min, max)`.
    pub fn minmax(min: TrackBreadth, max: TrackBreadth) -> Self {
        Self { min, max }
    }
    /// `fit-content(<limit>)`, which is
    /// `minmax(auto, fit-content(<limit>))`: as wide as its content, up to
    /// `limit`.
    pub fn fit_content(limit: Length) -> Self {
        Self::minmax(TrackBreadth::Auto, TrackBreadth::FitContent(limit))
    }
    /// `fit-content(<n>dp)`.
    pub fn fit_content_dp(limit: f32) -> Self {
        Self::fit_content(Length::Points(limit))
    }
    fn both(breadth: TrackBreadth) -> Self {
        Self {
            min: breadth,
            max: breadth,
        }
    }
    fn to_track(self, ctx: &CssContext) -> iron_layout::TrackSize {
        iron_layout::TrackSize::minmax(self.min.to_min(ctx), self.max.to_max(ctx))
    }
}

/// How many times a `repeat()` repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridRepeat {
    /// Exactly `n` times (`n >= 1`).
    Count(u16),
    /// `auto-fill`: as many as fit; empty tracks are kept.
    AutoFill,
    /// `auto-fit`: as many as fit; empty tracks collapse.
    AutoFit,
}

/// One entry of `grid-template-columns` / `grid-template-rows`.
#[derive(Debug, Clone, PartialEq)]
pub enum GridTrack {
    /// A single track.
    Single(TrackSize),
    /// `repeat(count, tracks...)`.
    Repeat(GridRepeat, Vec<TrackSize>),
    /// `subgrid`: the axis takes the parent grid's spanned tracks.
    Subgrid,
}

impl GridTrack {
    /// `repeat(count, tracks)`.
    pub fn repeat(count: u16, tracks: Vec<TrackSize>) -> Self {
        Self::Repeat(GridRepeat::Count(count.max(1)), tracks)
    }
    /// `repeat(auto-fill, tracks)`.
    pub fn auto_fill(tracks: Vec<TrackSize>) -> Self {
        Self::Repeat(GridRepeat::AutoFill, tracks)
    }
    /// `repeat(auto-fit, tracks)`.
    pub fn auto_fit(tracks: Vec<TrackSize>) -> Self {
        Self::Repeat(GridRepeat::AutoFit, tracks)
    }
    /// `subgrid` (the whole axis; line names are not exposed here).
    pub fn subgrid() -> Self {
        Self::Subgrid
    }
    fn to_item(&self, ctx: &CssContext) -> TrackListItem {
        match self {
            Self::Subgrid => TrackListItem::Subgrid(Vec::new()),
            Self::Single(size) => TrackListItem::Track(size.to_track(ctx)),
            Self::Repeat(count, tracks) => {
                let count = match count {
                    GridRepeat::Count(n) => Repetition::Count((*n).max(1)),
                    GridRepeat::AutoFill => Repetition::AutoFill,
                    GridRepeat::AutoFit => Repetition::AutoFit,
                };
                let tracks: Vec<TrackListItem> = if tracks.is_empty() {
                    vec![TrackListItem::Track(TrackSize::auto().to_track(ctx))]
                } else {
                    tracks
                        .iter()
                        .map(|t| TrackListItem::Track(t.to_track(ctx)))
                        .collect()
                };
                TrackListItem::Repeat(count, tracks)
            }
        }
    }
}

impl From<TrackSize> for GridTrack {
    fn from(size: TrackSize) -> Self {
        Self::Single(size)
    }
}

/// Grid container style (`display: grid`).
#[derive(Debug, Clone, PartialEq)]
pub struct GridStyle {
    /// Box model, size, padding, margins, gaps (`row-gap`/`column-gap`),
    /// `align-items`, `justify-content`, `align-content`, flex-grow as a
    /// child. `direction` and `wrap` are ignored by grid.
    pub base: FlexDivStyle,
    /// `grid-template-columns`; empty = implicit columns only.
    pub columns: Vec<GridTrack>,
    /// `grid-template-rows`; empty = implicit rows only.
    pub rows: Vec<GridTrack>,
    /// `grid-auto-columns`; empty = `auto`.
    pub auto_columns: Vec<TrackSize>,
    /// `grid-auto-rows`; empty = `auto`.
    pub auto_rows: Vec<TrackSize>,
    /// `grid-auto-flow`.
    pub auto_flow: GridAutoFlow,
    /// `justify-items`; `None` = `normal` (stretch).
    pub justify_items: Option<JustifyItems>,
    /// `grid-template-areas`, from [`GridStyle::with_areas`]. Each
    /// area names its edge lines `<name>-start` and `<name>-end`, and the
    /// explicit grid grows to hold every area.
    pub areas: Vec<GridArea>,
}

impl Default for GridStyle {
    fn default() -> Self {
        Self::new()
    }
}

impl GridStyle {
    /// Empty grid: one implicit column, auto rows, `align-items: normal`.
    pub fn new() -> Self {
        Self {
            base: FlexDivStyle {
                align_items: None,
                justify_content: None,
                ..FlexDivStyle::default()
            },
            columns: Vec::new(),
            rows: Vec::new(),
            auto_columns: Vec::new(),
            auto_rows: Vec::new(),
            auto_flow: GridAutoFlow::Row,
            justify_items: None,
            areas: Vec::new(),
        }
    }

    /// `repeat(n, 1fr)` columns.
    pub fn columns(n: u16) -> Self {
        Self::new().with_columns(vec![GridTrack::repeat(n, vec![TrackSize::fr(1.0)])])
    }

    /// `repeat(auto-fill, minmax(min_dp, 1fr))`: the responsive catalog.
    pub fn auto_fill(min_dp: f32) -> Self {
        Self::new().with_columns(vec![GridTrack::auto_fill(vec![TrackSize::minmax(
            TrackBreadth::Dp(min_dp),
            TrackBreadth::Fr(1.0),
        )])])
    }

    /// Sets `grid-template-columns`.
    pub fn with_columns(mut self, columns: Vec<GridTrack>) -> Self {
        self.columns = columns;
        self
    }
    /// Sets `grid-template-rows`.
    pub fn with_rows(mut self, rows: Vec<GridTrack>) -> Self {
        self.rows = rows;
        self
    }
    /// Sets `grid-auto-rows`.
    pub fn with_auto_rows(mut self, rows: Vec<TrackSize>) -> Self {
        self.auto_rows = rows;
        self
    }
    /// Sets `grid-auto-columns`.
    pub fn with_auto_columns(mut self, columns: Vec<TrackSize>) -> Self {
        self.auto_columns = columns;
        self
    }
    /// Sets `grid-auto-flow`.
    pub fn with_auto_flow(mut self, flow: GridAutoFlow) -> Self {
        self.auto_flow = flow;
        self
    }
    /// Same row and column gap, in dp.
    pub fn with_gap(mut self, gap_dp: f32) -> Self {
        self.base = self.base.with_gap(gap_dp);
        self
    }
    /// Row gap and column gap, in dp.
    pub fn with_gaps(mut self, row_dp: f32, column_dp: f32) -> Self {
        self.base.gap_row = CssValue::Dp(row_dp);
        self.base.gap_col = CssValue::Dp(column_dp);
        self
    }
    /// `align-items` (block axis of each cell).
    pub fn with_align_items(mut self, align: AlignItems) -> Self {
        self.base.align_items = Some(align);
        self
    }
    /// `justify-items` (inline axis of each cell).
    pub fn with_justify_items(mut self, justify: JustifyItems) -> Self {
        self.justify_items = Some(justify);
        self
    }
    /// `justify-content` (tracks inside the container).
    pub fn with_justify_content(mut self, justify: JustifyContent) -> Self {
        self.base.justify_content = Some(justify);
        self
    }
    /// `grid-template-areas`, one string per row, cells separated
    /// by spaces, `.` for an unnamed cell. Fails when a row has a different
    /// number of cells than the first or a name's cells are not one
    /// rectangle. Place a child in an area with [`GridItem::area`].
    ///
    /// ```
    /// use iron_engine_core::css::{GridItem, GridStyle};
    /// let page = GridStyle::columns(2).with_areas(&["header header", "nav main"])?;
    /// let header = GridItem::area("header");
    /// # let _ = (page, header);
    /// # Ok::<(), iron_engine_core::css::grid::GridAreasError>(())
    /// ```
    pub fn with_areas(mut self, rows: &[&str]) -> Result<Self, GridAreasError> {
        self.areas = GridTemplate::parse_areas(rows)?;
        Ok(self)
    }
    /// Uses `base` for the box model (size, padding, margins, gaps...).
    pub fn with_base(mut self, base: FlexDivStyle) -> Self {
        self.base = base;
        self
    }

    /// Compiles the box model to a layout style with `display: grid`; the
    /// tracks go apart, in [`Self::to_template`].
    pub fn to_layout_style(&self, ctx: &CssContext) -> LayoutStyle {
        let mut style = self.base.to_layout_style(ctx);
        style.display = Display::Grid;
        style.justify_items = self.justify_items.unwrap_or(AlignItems::Stretch);
        style
    }

    /// The grid tracks and auto-placement direction.
    pub fn to_template(&self, ctx: &CssContext) -> GridTemplate {
        GridTemplate {
            columns: self.columns.iter().map(|t| t.to_item(ctx)).collect(),
            rows: self.rows.iter().map(|t| t.to_item(ctx)).collect(),
            auto_columns: self.auto_columns.iter().map(|t| t.to_track(ctx)).collect(),
            auto_rows: self.auto_rows.iter().map(|t| t.to_track(ctx)).collect(),
            auto_flow: self.auto_flow,
            areas: self.areas.clone(),
        }
    }
}

/// One end of `grid-column` / `grid-row`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GridLine {
    /// Auto placement.
    #[default]
    Auto,
    /// Line number (1-based; negative counts from the end; 0 = auto).
    Line(i16),
    /// Span `n` tracks.
    Span(u16),
    /// A name: the matching edge of the area so named
    /// (`<name>-start` or `<name>-end`), else the first line with that name.
    Name(GridName),
}

impl GridLine {
    fn to_line(self) -> iron_layout::GridLine {
        match self {
            Self::Auto | Self::Line(0) => iron_layout::GridLine::Auto,
            Self::Line(n) => iron_layout::GridLine::Line(n),
            Self::Span(n) => iron_layout::GridLine::Span(n.max(1)),
            Self::Name(name) => iron_layout::GridLine::Name(name),
        }
    }
}

/// Placement of a grid child (`grid-column`, `grid-row`, `justify-self`,
/// `align-self`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GridItem {
    /// `grid-column-start`.
    pub column_start: GridLine,
    /// `grid-column-end`.
    pub column_end: GridLine,
    /// `grid-row-start`.
    pub row_start: GridLine,
    /// `grid-row-end`.
    pub row_end: GridLine,
    /// `justify-self`.
    pub justify_self: Option<JustifySelf>,
    /// `align-self`.
    pub align_self: Option<AlignSelf>,
    /// `justify-self: safe …` (falls back to `start` rather than
    /// overflow the area).
    pub safe_justify_self: bool,
    /// `align-self: safe …`.
    pub safe_align_self: bool,
}

impl GridItem {
    /// Auto placement.
    pub fn new() -> Self {
        Self::default()
    }
    /// `grid-column: <start> / span <span>` (1-based start).
    pub fn column(mut self, start: i16, span: u16) -> Self {
        self.column_start = GridLine::Line(start);
        self.column_end = GridLine::Span(span);
        self
    }
    /// `grid-row: <start> / span <span>` (1-based start).
    pub fn row(mut self, start: i16, span: u16) -> Self {
        self.row_start = GridLine::Line(start);
        self.row_end = GridLine::Span(span);
        self
    }
    /// `grid-column: span <n>` with auto start.
    pub fn column_span(mut self, span: u16) -> Self {
        self.column_start = GridLine::Span(span);
        self.column_end = GridLine::Auto;
        self
    }
    /// `grid-row: span <n>` with auto start.
    pub fn row_span(mut self, span: u16) -> Self {
        self.row_start = GridLine::Span(span);
        self.row_end = GridLine::Auto;
        self
    }
    /// `grid-area: <name>`: the four edges of the named area of
    /// [`GridStyle::with_areas`]. An unknown name places the item in the
    /// implicit grid, as CSS does.
    pub fn area(name: &str) -> Self {
        let line = GridLine::Name(GridName::new(name));
        Self {
            column_start: line,
            column_end: line,
            row_start: line,
            row_end: line,
            ..Self::default()
        }
    }
    /// `justify-self: safe …` and `align-self: safe …`.
    pub fn with_safe_self(mut self, justify: bool, align: bool) -> Self {
        self.safe_justify_self = justify;
        self.safe_align_self = align;
        self
    }
    /// `justify-self`.
    pub fn with_justify_self(mut self, justify: JustifySelf) -> Self {
        self.justify_self = Some(justify);
        self
    }
    /// `align-self`.
    pub fn with_align_self(mut self, align: AlignSelf) -> Self {
        self.align_self = Some(align);
        self
    }
    /// Writes the placement into a child's layout style.
    pub fn apply(&self, style: &mut LayoutStyle) {
        style.grid_column = iron_layout::GridPlacement {
            start: self.column_start.to_line(),
            end: self.column_end.to_line(),
        };
        style.grid_row = iron_layout::GridPlacement {
            start: self.row_start.to_line(),
            end: self.row_end.to_line(),
        };
        style.justify_self = self.justify_self.unwrap_or_default();
        style.align_self = self.align_self.unwrap_or_default();
        style.safe.justify_self = self.safe_justify_self;
        style.safe.align_self = self.safe_align_self;
    }
}
