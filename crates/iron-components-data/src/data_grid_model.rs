//! # Data grid model, levels 2 to 4
//!
//! Pure logic, without widgets, used by [`Md3DataGrid`](crate::data_grid::Md3DataGrid):
//!
//! - column state ([`ColumnState`]: order, widths, pinning, hidden,
//!   sorting and filters) and the dedicated text codec that saves and restores it
//!   losslessly ([`ColumnState::encode`] and [`ColumnState::decode`]);
//! - per-column filters ([`ColumnFilter`]): text (contains or equals), number
//!   range, set of values and date range;
//! - resolution of the column widths in pixels.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use md3_design::motion::CalendarDate;

use iron_engine_core::locale::{fill, CalendarLocale, DateFormat, Locale, UiStrings};

use crate::data_grid::{number_edit_text, parse_number, CellValue, SortDirection, SortKey};

// ------------------------------------------------------------------ pinning

/// Band of a column: scrolls in the middle or is pinned to one of the sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColumnPin {
    #[default]
    /// Scrolls with the rest of the grid.
    None,
    /// Pinned to the left.
    Left,
    /// Pinned to the right.
    Right,
}

impl ColumnPin {
    fn code(self) -> &'static str {
        match self {
            ColumnPin::None => "n",
            ColumnPin::Left => "l",
            ColumnPin::Right => "r",
        }
    }
    fn from_code(code: &str) -> Option<Self> {
        match code {
            "n" => Some(ColumnPin::None),
            "l" => Some(ColumnPin::Left),
            "r" => Some(ColumnPin::Right),
            _ => None,
        }
    }
}

// ------------------------------------------------------------------ filtros

/// Comparison of the text filter (case-insensitive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMatch {
    /// The text contains the searched value.
    Contains,
    /// The text equals the searched value.
    Equals,
}

/// Kind of filter offered by a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    /// Text (see [`TextMatch`]).
    Text,
    /// Number, between two bounds.
    Number,
    /// One of the distinct values of the column.
    Values,
    /// Date, between two dates.
    Date,
}

/// Filter of a column. Filters of different columns are combined with AND.
#[derive(Debug, Clone, PartialEq)]
pub enum ColumnFilter {
    /// The cell's formatted text contains (or equals) `value`.
    Text {
        /// Comparison mode.
        mode: TextMatch,
        /// Searched text.
        value: String,
    },
    /// Numeric value between `min` and `max` (inclusive; `None` is unbounded).
    NumberRange {
        /// Lower bound, inclusive.
        min: Option<f64>,
        /// Upper bound, inclusive.
        max: Option<f64>,
    },
    /// The cell's formatted text is one of the values.
    Values(BTreeSet<String>),
    /// Date between `from` and `to` (inclusive; `None` is unbounded).
    DateRange {
        /// Start, inclusive.
        from: Option<CalendarDate>,
        /// End, inclusive.
        to: Option<CalendarDate>,
    },
}

fn date_key(d: &CalendarDate) -> (i32, u8, u8) {
    (d.year, d.month, d.day)
}

fn lower(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

impl ColumnFilter {
    /// `false` for a filter that restricts nothing (empty text, range without
    /// bounds); the grid discards such filters.
    pub fn is_active(&self) -> bool {
        match self {
            ColumnFilter::Text { value, .. } => !value.is_empty(),
            ColumnFilter::NumberRange { min, max } => min.is_some() || max.is_some(),
            ColumnFilter::Values(_) => true,
            ColumnFilter::DateRange { from, to } => from.is_some() || to.is_some(),
        }
    }

    /// Prepares the filter to test many rows (text already lowercased).
    pub(crate) fn prepared(&self) -> PreparedFilter {
        match self {
            ColumnFilter::Text { mode, value } => PreparedFilter::Text(*mode, lower(value)),
            other => PreparedFilter::Other(other.clone()),
        }
    }

    /// The cell with value `value` and formatted text `text` passes the filter.
    pub fn matches(&self, value: &CellValue, text: &str) -> bool {
        self.prepared().matches(value, text)
    }
}

/// Filter with the search text normalized once.
pub(crate) enum PreparedFilter {
    Text(TextMatch, String),
    Other(ColumnFilter),
}

impl PreparedFilter {
    /// Needs the cell's formatted text.
    pub(crate) fn needs_text(&self) -> bool {
        matches!(
            self,
            PreparedFilter::Text(..) | PreparedFilter::Other(ColumnFilter::Values(_))
        )
    }

    pub(crate) fn matches(&self, value: &CellValue, text: &str) -> bool {
        match self {
            PreparedFilter::Text(mode, needle) => {
                let hay = lower(text);
                match mode {
                    TextMatch::Contains => hay.contains(needle.as_str()),
                    TextMatch::Equals => hay == *needle,
                }
            }
            PreparedFilter::Other(ColumnFilter::NumberRange { min, max }) => {
                let v = match value {
                    CellValue::Number(v) => *v,
                    CellValue::Integer(v) => *v as f64,
                    _ => return false,
                };
                min.is_none_or(|m| v >= m) && max.is_none_or(|m| v <= m)
            }
            PreparedFilter::Other(ColumnFilter::Values(set)) => set.contains(text),
            PreparedFilter::Other(ColumnFilter::DateRange { from, to }) => {
                let CellValue::Date(d) = value else {
                    return false;
                };
                let k = date_key(d);
                from.as_ref().is_none_or(|f| k >= date_key(f))
                    && to.as_ref().is_none_or(|t| k <= date_key(t))
            }
            PreparedFilter::Other(ColumnFilter::Text { .. }) => true,
        }
    }
}

// ----------------------------------------------------------- state/codec

/// State of a column inside [`ColumnState`].
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnStateEntry {
    /// Id of the column.
    pub id: String,
    /// Width chosen by the user (resize), in dp.
    pub width: Option<f32>,
    /// Band pinning of the column.
    pub pin: ColumnPin,
    /// Whether the column is hidden.
    pub hidden: bool,
}

/// State of the columns of a grid: display order, widths, pinning,
/// hidden columns, sorting, filters and grouping. It goes out and comes back through the dedicated
/// text codec ([`ColumnState::encode`] and [`ColumnState::decode`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ColumnState {
    /// In display order.
    pub columns: Vec<ColumnStateEntry>,
    /// Sorting, in priority order.
    pub sort: Vec<SortKey>,
    /// Active filters, by column id.
    pub filters: Vec<(String, ColumnFilter)>,
    /// Grouping columns, from outer to inner.
    pub group_by: Vec<String>,
}

/// Error of the [`ColumnState`] codec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnStateCodecError {
    /// Line where the error occurred, starting at 1.
    pub line: usize,
    /// Description of the error, in pt-BR.
    pub message: String,
}

/// `ColumnStateCodecError` messages in pt-BR (as they are stored in `message`).
fn codec_messages(strings: &UiStrings) -> [&'static str; 12] {
    [
        strings.codec_unknown_header,
        strings.codec_missing_field,
        strings.codec_invalid_escape,
        strings.codec_invalid_number,
        strings.codec_invalid_date,
        strings.codec_invalid_width,
        strings.codec_invalid_pin,
        strings.codec_invalid_hidden,
        strings.codec_invalid_direction,
        strings.codec_invalid_comparison,
        strings.codec_unknown_filter,
        strings.codec_unknown_line,
    ]
}

impl ColumnStateCodecError {
    /// Error in the requested language. Known pt-BR messages are replaced by the
    /// language's key; unknown messages pass through unchanged.
    pub fn to_string_in(&self, locale: Locale) -> String {
        let source = codec_messages(UiStrings::of(Locale::default()));
        let target = codec_messages(UiStrings::of(locale));
        let message = source
            .iter()
            .position(|known| *known == self.message)
            .and_then(|i| target.get(i).copied())
            .unwrap_or(self.message.as_str());
        fill(
            UiStrings::of(locale).codec_line_template,
            &[self.line.to_string().as_str(), message],
        )
    }
}

impl std::fmt::Display for ColumnStateCodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for ColumnStateCodecError {}

/// Header (with the version) of the [`ColumnState::encode`] format.
pub const COLUMN_STATE_HEADER: &str = "iron-grid-columns 1";

/// Escapes a codec field: no spaces, tabs or line breaks; the empty
/// field becomes `\e`.
fn escape(text: &str) -> String {
    if text.is_empty() {
        return "\\e".into();
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ' ' => out.push_str("\\s"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(field: &str) -> Option<String> {
    if field == "\\e" {
        return Some(String::new());
    }
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        out.push(match chars.next()? {
            '\\' => '\\',
            's' => ' ',
            't' => '\t',
            'n' => '\n',
            'r' => '\r',
            _ => return None,
        });
    }
    Some(out)
}

fn opt_f64(v: Option<f64>) -> String {
    v.map_or_else(|| "-".into(), |v| format!("{v}"))
}

fn opt_date(d: Option<CalendarDate>) -> String {
    d.map_or_else(
        || "-".into(),
        |d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day),
    )
}

fn parse_date_iso(text: &str) -> Option<CalendarDate> {
    let mut parts = text.splitn(3, '-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    let date = CalendarDate::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    (1..=12).contains(&date.month).then_some(date)
}

impl ColumnState {
    /// Line-based text: the header with the version, then one line per
    /// column (`col`), sort key (`sort`), filter (`filter`) and
    /// grouping column (`group`). Numbers come out in the shortest form that
    /// round-trips to the same value; texts are escaped.
    pub fn encode(&self) -> String {
        let mut out = String::from(COLUMN_STATE_HEADER);
        out.push('\n');
        for c in &self.columns {
            let width = c.width.map_or_else(|| "-".into(), |w| format!("{w}"));
            let _ = writeln!(
                out,
                "col {} {} {} {}",
                escape(&c.id),
                width,
                c.pin.code(),
                u8::from(c.hidden)
            );
        }
        for k in &self.sort {
            let dir = match k.direction {
                SortDirection::Ascending => "a",
                SortDirection::Descending => "d",
            };
            let _ = writeln!(out, "sort {} {dir}", escape(&k.column));
        }
        for (id, f) in &self.filters {
            let id = escape(id);
            let _ = match f {
                ColumnFilter::Text { mode, value } => writeln!(
                    out,
                    "filter {id} text {} {}",
                    match mode {
                        TextMatch::Contains => "contains",
                        TextMatch::Equals => "equals",
                    },
                    escape(value)
                ),
                ColumnFilter::NumberRange { min, max } => {
                    writeln!(
                        out,
                        "filter {id} number {} {}",
                        opt_f64(*min),
                        opt_f64(*max)
                    )
                }
                ColumnFilter::Values(set) => {
                    let _ = write!(out, "filter {id} values");
                    for v in set {
                        let _ = write!(out, " {}", escape(v));
                    }
                    writeln!(out)
                }
                ColumnFilter::DateRange { from, to } => {
                    writeln!(
                        out,
                        "filter {id} date {} {}",
                        opt_date(*from),
                        opt_date(*to)
                    )
                }
            };
        }
        for id in &self.group_by {
            let _ = writeln!(out, "group {}", escape(id));
        }
        out
    }

    /// Reads the text of [`ColumnState::encode`]. Empty lines are ignored;
    /// anything else outside the format is an error (with the line number).
    pub fn decode(text: &str) -> Result<Self, ColumnStateCodecError> {
        Self::decode_with(text, None)
    }

    /// Reads like [`ColumnState::decode`], but a piece this version
    /// does not know is skipped instead of refusing the whole text: a line
    /// kind, a filter kind, or a pin, direction or comparison value. Each
    /// skipped line comes back in the list, so the app can tell the user.
    ///
    /// Damage is still an error (missing field, bad escape, number, date,
    /// width or hidden flag), and so is a header of another version: a
    /// corrupt or newer text is never half applied. Use
    /// [`ColumnState::header_version`] to tell a newer version apart.
    pub fn decode_lenient(text: &str) -> Result<(Self, Vec<SkippedLine>), ColumnStateCodecError> {
        let mut skipped = Vec::new();
        let state = Self::decode_with(text, Some(&mut skipped))?;
        Ok((state, skipped))
    }

    /// The version in the header of a saved text, when the first line
    /// is a column state header. A version above the one in
    /// [`COLUMN_STATE_HEADER`] means the text came from a newer app.
    pub fn header_version(text: &str) -> Option<u32> {
        let (name, _) = COLUMN_STATE_HEADER.rsplit_once(' ')?;
        let header = text.lines().next()?.trim_end();
        header.strip_prefix(name)?.strip_prefix(' ')?.parse().ok()
    }

    fn decode_with(
        text: &str,
        mut skipped: Option<&mut Vec<SkippedLine>>,
    ) -> Result<Self, ColumnStateCodecError> {
        let mut lines = text.lines().enumerate();
        // Messages in the default locale (`message`); `to_string_in` translates them.
        let p = UiStrings::of(Locale::default());
        match lines.next() {
            Some((_, h)) if h.trim_end() == COLUMN_STATE_HEADER => {}
            _ => {
                return Err(ColumnStateCodecError {
                    line: 1,
                    message: p.codec_unknown_header.to_string(),
                })
            }
        }
        let mut state = ColumnState::default();
        for (n, line) in lines {
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            match parse_state_line(line, p) {
                Ok(StateLine::Column(entry)) => state.columns.push(entry),
                Ok(StateLine::Sort(key)) => state.sort.push(key),
                Ok(StateLine::Filter(id, filter)) => state.filters.push((id, filter)),
                Ok(StateLine::Group(id)) => state.group_by.push(id),
                Err(LineProblem::Unknown(_)) if skipped.is_some() => {
                    if let Some(list) = skipped.as_deref_mut() {
                        list.push(SkippedLine {
                            line: n + 1,
                            text: line.to_string(),
                        });
                    }
                }
                Err(LineProblem::Unknown(message) | LineProblem::Corrupt(message)) => {
                    return Err(ColumnStateCodecError {
                        line: n + 1,
                        message: message.to_string(),
                    })
                }
            }
        }
        Ok(state)
    }
}

/// A line [`ColumnState::decode_lenient`] skipped because this version
/// does not know its kind or one of its values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedLine {
    /// Line in the saved text, starting at 1.
    pub line: usize,
    /// The line as it was saved.
    pub text: String,
}

/// One parsed line of the column state text.
enum StateLine {
    Column(ColumnStateEntry),
    Sort(SortKey),
    Filter(String, ColumnFilter),
    Group(String),
}

/// Why a line was not read. `Unknown` is a kind or value this version does
/// not have (a newer app may write it); `Corrupt` is a known piece that is
/// broken.
enum LineProblem {
    Unknown(&'static str),
    Corrupt(&'static str),
}

fn parse_state_line(line: &str, p: &UiStrings) -> Result<StateLine, LineProblem> {
    use LineProblem::{Corrupt, Unknown};
    let fields: Vec<&str> = line.split(' ').collect();
    let field = |i: usize| -> Result<&str, LineProblem> {
        fields.get(i).copied().ok_or(Corrupt(p.codec_missing_field))
    };
    let text = |i: usize| -> Result<String, LineProblem> {
        unescape(field(i)?).ok_or(Corrupt(p.codec_invalid_escape))
    };
    let num = |i: usize| -> Result<Option<f64>, LineProblem> {
        match field(i)? {
            "-" => Ok(None),
            v => v
                .parse()
                .map(Some)
                .map_err(|_| Corrupt(p.codec_invalid_number)),
        }
    };
    let date = |i: usize| -> Result<Option<CalendarDate>, LineProblem> {
        match field(i)? {
            "-" => Ok(None),
            v => parse_date_iso(v)
                .map(Some)
                .ok_or(Corrupt(p.codec_invalid_date)),
        }
    };
    match field(0)? {
        "col" => {
            let width = match field(2)? {
                "-" => None,
                v => {
                    let w: f32 = v.parse().map_err(|_| Corrupt(p.codec_invalid_width))?;
                    // NaN and infinity parse as numbers; they are not widths.
                    if !w.is_finite() {
                        return Err(Corrupt(p.codec_invalid_width));
                    }
                    Some(w)
                }
            };
            // Every field is checked before the verdict, so a line with an
            // unknown pin and a broken field is corrupt, not unknown.
            let id = text(1)?;
            let pin = field(3)?;
            let hidden = match field(4)? {
                "0" => false,
                "1" => true,
                _ => return Err(Corrupt(p.codec_invalid_hidden)),
            };
            Ok(StateLine::Column(ColumnStateEntry {
                id,
                width,
                pin: ColumnPin::from_code(pin).ok_or(Unknown(p.codec_invalid_pin))?,
                hidden,
            }))
        }
        "sort" => {
            let column = text(1)?;
            Ok(StateLine::Sort(SortKey {
                column,
                direction: match field(2)? {
                    "a" => SortDirection::Ascending,
                    "d" => SortDirection::Descending,
                    _ => return Err(Unknown(p.codec_invalid_direction)),
                },
            }))
        }
        "filter" => {
            let id = text(1)?;
            let filter = match field(2)? {
                "text" => {
                    let value = text(4)?;
                    ColumnFilter::Text {
                        mode: match field(3)? {
                            "contains" => TextMatch::Contains,
                            "equals" => TextMatch::Equals,
                            _ => return Err(Unknown(p.codec_invalid_comparison)),
                        },
                        value,
                    }
                }
                "number" => ColumnFilter::NumberRange {
                    min: num(3)?,
                    max: num(4)?,
                },
                "values" => {
                    ColumnFilter::Values((3..fields.len()).map(text).collect::<Result<_, _>>()?)
                }
                "date" => ColumnFilter::DateRange {
                    from: date(3)?,
                    to: date(4)?,
                },
                _ => return Err(Unknown(p.codec_unknown_filter)),
            };
            Ok(StateLine::Filter(id, filter))
        }
        "group" => Ok(StateLine::Group(text(1)?)),
        _ => Err(Unknown(p.codec_unknown_line)),
    }
}

// ----------------------------------------------------------------- larguras

/// Width request of a visible column for [`resolve_widths`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum WidthRequest {
    /// Known width (fixed, automatic or chosen by the user).
    Exact(f32),
    /// Fraction of the remaining space.
    Flex(f32),
}

/// Widths in dp: exact ones stay; flexible ones divide what remains of
/// `available`, never below the minimum (so the sum may exceed the width
/// and the middle band scrolls). All respect `[min, max]`.
pub(crate) fn resolve_widths(requests: &[(WidthRequest, f32, f32)], available: f32) -> Vec<f32> {
    let fixed: f32 = requests
        .iter()
        .map(|(r, min, max)| match r {
            WidthRequest::Exact(w) => w.clamp(*min, max.max(*min)),
            WidthRequest::Flex(_) => 0.0,
        })
        .sum();
    let grow: f32 = requests
        .iter()
        .map(|(r, ..)| match r {
            WidthRequest::Flex(f) => f.max(0.0),
            WidthRequest::Exact(_) => 0.0,
        })
        .sum();
    let free = (available - fixed).max(0.0);
    requests
        .iter()
        .map(|(r, min, max)| {
            let w = match r {
                WidthRequest::Exact(w) => *w,
                WidthRequest::Flex(f) if grow > 0.0 => free * f.max(0.0) / grow,
                WidthRequest::Flex(_) => 0.0,
            };
            w.clamp(*min, max.max(*min)).floor()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An accumulator made for one aggregate gives the same answer as
    /// the general one, without tracking minimum and maximum for a sum,
    /// average or count (the grouping of 20 000 rows spent most of its
    /// time there).
    #[test]
    fn an_accumulator_for_one_aggregate_matches_the_general_one() {
        let values = [
            CellValue::Integer(3),
            CellValue::Empty,
            CellValue::Number(2.5),
            CellValue::Text("b".into()),
            CellValue::Integer(-7),
            CellValue::Text("a".into()),
        ];
        for agg in [
            Aggregate::Sum,
            Aggregate::Avg,
            Aggregate::Count,
            Aggregate::Min,
            Aggregate::Max,
        ] {
            let mut general = Accumulator::default();
            let mut only = Accumulator::for_aggregate(agg);
            for v in &values {
                general.add(v);
                only.add(v);
            }
            assert_eq!(only.result(agg), general.result(agg), "{agg:?}");
        }
        assert!(!Accumulator::for_aggregate(Aggregate::Sum).tracks_extremes());
        assert!(Accumulator::for_aggregate(Aggregate::Min).tracks_extremes());
        assert!(Accumulator::default().tracks_extremes());
    }

    #[test]
    fn escape_round_trip() {
        for s in ["", "a b", "x\\y", "tab\tnl\nret\r", "\\e", "ação"] {
            assert_eq!(unescape(&escape(s)).as_deref(), Some(s));
        }
    }

    #[test]
    fn widths_share_the_rest_and_respect_minimums() {
        let w = resolve_widths(
            &[
                (WidthRequest::Exact(100.0), 40.0, 400.0),
                (WidthRequest::Flex(1.0), 80.0, 1000.0),
                (WidthRequest::Flex(3.0), 80.0, 1000.0),
            ],
            500.0,
        );
        assert_eq!(w, vec![100.0, 100.0, 300.0]);
        let narrow = resolve_widths(&[(WidthRequest::Flex(1.0), 80.0, 1000.0)], 10.0);
        assert_eq!(narrow, vec![80.0]);
    }

    #[test]
    fn column_state_round_trips_column_removed_from_model() {
        // "gone" no longer exists in the model, but the saved state keeps it:
        // the codec does not check ids, so nothing is lost on leaving and coming back.
        let state = ColumnState {
            columns: vec![
                ColumnStateEntry {
                    id: "name".into(),
                    width: Some(120.5),
                    pin: ColumnPin::Left,
                    hidden: false,
                },
                ColumnStateEntry {
                    id: "gone".into(),
                    width: None,
                    pin: ColumnPin::None,
                    hidden: true,
                },
            ],
            sort: vec![SortKey {
                column: "gone".into(),
                direction: SortDirection::Descending,
            }],
            filters: vec![(
                "gone".into(),
                ColumnFilter::Text {
                    mode: TextMatch::Contains,
                    value: "x y".into(),
                },
            )],
            group_by: vec!["gone".into()],
        };
        assert_eq!(ColumnState::decode(&state.encode()), Ok(state));
    }

    #[test]
    fn column_state_missing_id_gets_no_entry() {
        // State saved before the column "new" existed: it does not appear in
        // columns, sorting, filters or grouping, and whoever builds the grid
        // applies the default (order at the end, automatic width, not pinned).
        let text = "iron-grid-columns 1\ncol name 120 l 0\nsort name a\n";
        let decoded = ColumnState::decode(text);
        assert!(decoded.is_ok());
        let Ok(decoded) = decoded else {
            return;
        };
        assert!(!decoded.columns.iter().any(|c| c.id == "new"));
        assert!(!decoded.sort.iter().any(|k| k.column == "new"));
        assert!(!decoded.filters.iter().any(|(id, _)| id == "new"));
        assert!(!decoded.group_by.iter().any(|id| id == "new"));
        assert_eq!(decoded.columns.len(), 1);
    }
}

// ------------------------------------------------------------- editing

/// Editor of an editable column. The kind decides how the typed (or
/// pasted) text becomes a value.
#[derive(Debug, Clone, PartialEq)]
pub enum CellEditor {
    /// Free text (`Md3TextField`).
    Text,
    /// Decimal number (`Md3NumberField`, in the locale's format).
    Number,
    /// Integer number (`Md3NumberField` without decimal places).
    Integer,
    /// One of the options (`Md3Select`).
    Select(Vec<String>),
    /// Short date of the locale (text field with the locale's mask).
    Date,
    /// Yes or no: Enter, F2 or click toggle it, without an editor.
    Checkbox,
}

/// Why a cell's edit text is not a value of its column. The grid shows and
/// announces [`to_string_in`](Self::to_string_in) in its layout language.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CellValueParseError {
    /// No column has this id.
    UnknownColumn {
        /// The id asked for.
        column: String,
    },
    /// Not a decimal number in the locale's format.
    InvalidNumber,
    /// Not an integer.
    InvalidInteger,
    /// Not one of the options of a select column.
    OutsideList,
    /// Not a short date of the locale.
    InvalidDate,
    /// Not a yes or no of a checkbox column.
    NotYesOrNo,
}

impl CellValueParseError {
    /// Message in the requested language (`cell_*` and
    /// `grid_unknown_column_template` keys of `UiStrings`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        let strings = UiStrings::of(locale);
        match self {
            Self::UnknownColumn { column } => {
                fill(strings.grid_unknown_column_template, &[column.as_str()])
            }
            Self::InvalidNumber => strings.cell_invalid_number.to_string(),
            Self::InvalidInteger => strings.cell_invalid_integer.to_string(),
            Self::OutsideList => strings.cell_value_outside_list.to_string(),
            Self::InvalidDate => strings.cell_invalid_date.to_string(),
            Self::NotYesOrNo => strings.cell_bool_hint.to_string(),
        }
    }
}

impl std::fmt::Display for CellValueParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for CellValueParseError {}

/// Value of `text` for editor `editor` (empty text becomes `Empty`).
pub fn parse_cell_text(
    editor: &CellEditor,
    text: &str,
    locale: Locale,
    calendar: &CalendarLocale,
) -> Result<CellValue, CellValueParseError> {
    let t = text.trim();
    if t.is_empty() && !matches!(editor, CellEditor::Text) {
        return Ok(CellValue::Empty);
    }
    match editor {
        CellEditor::Text => Ok(if text.is_empty() {
            CellValue::Empty
        } else {
            CellValue::Text(text.to_string())
        }),
        CellEditor::Number => parse_number(t, locale)
            .map(CellValue::Number)
            .ok_or(CellValueParseError::InvalidNumber),
        CellEditor::Integer => parse_number(t, locale)
            .filter(|v| v.fract() == 0.0 && v.abs() < 9.0e15)
            .map(|v| CellValue::Integer(v as i64))
            .ok_or(CellValueParseError::InvalidInteger),
        CellEditor::Select(options) => {
            let lower = |s: &str| s.chars().flat_map(char::to_lowercase).collect::<String>();
            let wanted = lower(t);
            options
                .iter()
                .find(|o| lower(o) == wanted)
                .map(|o| CellValue::Text(o.clone()))
                .ok_or(CellValueParseError::OutsideList)
        }
        CellEditor::Date => DateFormat::short(calendar)
            .parse(t)
            .map(CellValue::Date)
            .ok_or(CellValueParseError::InvalidDate),
        CellEditor::Checkbox => match lower_ascii(t).as_str() {
            "sim" | "s" | "yes" | "y" | "true" | "verdadeiro" | "1" | "x" => {
                Ok(CellValue::Bool(true))
            }
            "não" | "nao" | "n" | "no" | "false" | "falso" | "0" => Ok(CellValue::Bool(false)),
            _ => Err(CellValueParseError::NotYesOrNo),
        },
    }
}

fn lower_ascii(t: &str) -> String {
    t.chars().flat_map(char::to_lowercase).collect()
}

/// Editing text of a value: what the editor shows, what copy and
/// export write, and what [`parse_cell_text`] reads back losslessly
/// (numbers in the shortest form, no thousands separator; short dates of the locale).
pub fn cell_edit_text(value: &CellValue, locale: Locale, calendar: &CalendarLocale) -> String {
    match value {
        CellValue::Empty => String::new(),
        CellValue::Text(t) => t.clone(),
        CellValue::Number(v) => number_edit_text(*v, locale),
        CellValue::Integer(v) => v.to_string(),
        CellValue::Bool(b) => {
            let s = UiStrings::of(locale);
            (if *b { s.grid_bool_yes } else { s.grid_bool_no }).to_string()
        }
        CellValue::Date(d) => DateFormat::short(calendar).format(*d),
    }
}

/// Editor that reads back the text of a value of this type.
pub(crate) fn editor_for_value(value: &CellValue) -> CellEditor {
    match value {
        CellValue::Number(_) => CellEditor::Number,
        CellValue::Integer(_) => CellEditor::Integer,
        CellValue::Bool(_) => CellEditor::Checkbox,
        CellValue::Date(_) => CellEditor::Date,
        CellValue::Text(_) | CellValue::Empty => CellEditor::Text,
    }
}

/// A changed cell (provider row, column, before and after).
#[derive(Debug, Clone, PartialEq)]
pub struct CellEdit {
    /// Provider row.
    pub row: usize,
    /// Id of the column.
    pub column: String,
    /// Value before the edit.
    pub old: CellValue,
    /// Value after the edit.
    pub new: CellValue,
}

/// History of edits in batches (an edit, a paste, a fill
/// are one batch each). A new batch clears redo.
#[derive(Debug, Clone, Default)]
pub struct EditHistory {
    undo: Vec<Vec<CellEdit>>,
    redo: Vec<Vec<CellEdit>>,
    limit: usize,
}

impl EditHistory {
    /// Keeps at most `limit` batches (the oldest leave first).
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
        }
    }
    /// Records a batch of edits (empty batches are ignored). A new batch clears redo. Past the limit, the oldest batch leaves.
    pub fn push(&mut self, batch: Vec<CellEdit>) {
        if batch.is_empty() {
            return;
        }
        self.redo.clear();
        self.undo.push(batch);
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
    }
    /// Whether there is a batch to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    /// Whether there is a batch to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    /// Batches that can be undone.
    pub fn len(&self) -> usize {
        self.undo.len()
    }
    /// Whether there are no batches to undo.
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }
    pub(crate) fn take_undo(&mut self) -> Option<Vec<CellEdit>> {
        let batch = self.undo.pop()?;
        self.redo.push(batch.clone());
        Some(batch)
    }
    pub(crate) fn take_redo(&mut self) -> Option<Vec<CellEdit>> {
        let batch = self.redo.pop()?;
        self.undo.push(batch.clone());
        Some(batch)
    }
}

// ----------------------------------------------------------- CSV e TSV

/// Fields separated by `delimiter`, one line per record, with the rules
/// of RFC 4180: the field is quoted when it has the separator, quotes,
/// a line break or spaces at the ends; inner quotes are doubled. Lines
/// end in CRLF.
pub fn to_delimited(rows: &[Vec<String>], delimiter: char) -> String {
    let mut out = String::new();
    for row in rows {
        for (i, field) in row.iter().enumerate() {
            if i > 0 {
                out.push(delimiter);
            }
            let quote = field.contains(delimiter)
                || field.contains('"')
                || field.contains('\n')
                || field.contains('\r')
                || field.starts_with(' ')
                || field.ends_with(' ');
            if quote {
                out.push('"');
                out.push_str(&field.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(field);
            }
        }
        out.push_str("\r\n");
    }
    out
}

/// Reads the text of [`to_delimited`] (and what spreadsheets copy): quotes,
/// doubled quotes, line breaks inside quotes, CRLF or LF, leading BOM and an
/// optional final line break.
pub fn parse_delimited(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut any = false;
    while let Some(ch) = chars.next() {
        any = true;
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() => quoted = true,
            c if c == delimiter => row.push(std::mem::take(&mut field)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                any = false;
            }
            c => field.push(c),
        }
    }
    if any {
        row.push(field);
        rows.push(row);
    }
    rows
}

// ------------------------------------------------- aggregations

/// Aggregation of a column, per group and in the footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aggregate {
    /// Sum of the numeric values.
    Sum,
    /// Average of the numeric values.
    Avg,
    /// Number of values, including empty ones.
    Count,
    /// Smallest value.
    Min,
    /// Largest value.
    Max,
}

impl Aggregate {
    /// Name of the aggregation in the default locale.
    pub fn label(self) -> &'static str {
        self.label_in(UiStrings::of(Locale::PtBr))
    }

    /// Name of the aggregation in the locale's texts (accessible footer label).
    pub fn label_in(self, strings: &UiStrings) -> &'static str {
        match self {
            Aggregate::Sum => strings.aggregate_sum,
            Aggregate::Avg => strings.aggregate_avg,
            Aggregate::Count => strings.aggregate_count,
            Aggregate::Min => strings.min_label,
            Aggregate::Max => strings.max_label,
        }
    }
}

/// Accumulates the values of a column for [`Aggregate`].
#[derive(Debug, Clone)]
pub struct Accumulator {
    count: usize,
    numeric: usize,
    integers: bool,
    sum: f64,
    min: Option<CellValue>,
    max: Option<CellValue>,
    /// Keeps the minimum and maximum (two comparisons and maybe a clone per
    /// value); off for an accumulator made for a sum, average or count.
    extremes: bool,
}

impl Default for Accumulator {
    fn default() -> Self {
        Self {
            count: 0,
            numeric: 0,
            integers: true,
            sum: 0.0,
            min: None,
            max: None,
            extremes: true,
        }
    }
}

impl Accumulator {
    /// An accumulator that only keeps what `aggregate` needs: the minimum
    /// and maximum only for [`Aggregate::Min`] and [`Aggregate::Max`]. Its
    /// [`result`](Self::result) for `aggregate` equals the general one.
    pub fn for_aggregate(aggregate: Aggregate) -> Self {
        Self {
            extremes: matches!(aggregate, Aggregate::Min | Aggregate::Max),
            ..Self::default()
        }
    }
    /// Whether the minimum and maximum are kept.
    pub fn tracks_extremes(&self) -> bool {
        self.extremes
    }
    /// Adds a value: every value counts toward the count; numeric values go into the sum, and non-empty ones go into the minimum and maximum.
    pub fn add(&mut self, value: &CellValue) {
        self.count += 1;
        if *value == CellValue::Empty {
            return;
        }
        if let Some(v) = value.as_f64() {
            self.numeric += 1;
            self.sum += v;
            self.integers &= matches!(value, CellValue::Integer(_));
        }
        if !self.extremes {
            return;
        }
        if self
            .min
            .as_ref()
            .is_none_or(|m| value.compare(m) == std::cmp::Ordering::Less)
        {
            self.min = Some(value.clone());
        }
        if self
            .max
            .as_ref()
            .is_none_or(|m| value.compare(m) == std::cmp::Ordering::Greater)
        {
            self.max = Some(value.clone());
        }
    }
    /// Result: sum and average of the numbers (the sum of integers is an integer);
    /// row count; minimum and maximum by natural order.
    pub fn result(&self, aggregate: Aggregate) -> CellValue {
        match aggregate {
            Aggregate::Count => CellValue::Integer(self.count as i64),
            Aggregate::Sum if self.numeric == 0 => CellValue::Empty,
            Aggregate::Sum if self.integers && self.sum.abs() < 9.0e15 => {
                CellValue::Integer(self.sum as i64)
            }
            Aggregate::Sum => CellValue::Number(self.sum),
            Aggregate::Avg if self.numeric == 0 => CellValue::Empty,
            Aggregate::Avg => CellValue::Number(self.sum / self.numeric as f64),
            Aggregate::Min => self.min.clone().unwrap_or_default(),
            Aggregate::Max => self.max.clone().unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod r80_lenient_tests {
    use super::*;

    const SAVED: &str = "iron-grid-columns 1\n\
        col nome 120 l 0\n\
        col idade - n 1\n\
        sort nome a\n\
        filter nome text contains ana\n\
        group nome\n";

    /// Whatever the strict reader accepts, the lenient one reads the same
    /// way and skips nothing.
    #[test]
    fn lenient_equals_strict_on_text_of_this_version() -> Result<(), ColumnStateCodecError> {
        let strict = ColumnState::decode(SAVED)?;
        let (lenient, skipped) = ColumnState::decode_lenient(SAVED)?;
        assert_eq!(lenient, strict);
        assert!(skipped.is_empty());
        assert_eq!(lenient.encode(), strict.encode());
        Ok(())
    }

    /// A line kind, a filter kind and an enum value that this version does
    /// not know are skipped and listed; everything else is kept.
    #[test]
    fn unknown_pieces_are_skipped_and_listed() -> Result<(), ColumnStateCodecError> {
        let text = "iron-grid-columns 1\n\
            col nome 120 l 0\n\
            density compact\n\
            col idade - x 1\n\
            sort nome a\n\
            sort idade z\n\
            filter nome regex ^a\n\
            filter nome text startswith a\n\
            filter nome text contains ana\n\
            group nome\n";
        // The strict reader refuses the whole text.
        assert!(ColumnState::decode(text).is_err());
        let (state, skipped) = ColumnState::decode_lenient(text)?;
        assert_eq!(
            state.columns,
            vec![ColumnStateEntry {
                id: "nome".into(),
                width: Some(120.0),
                pin: ColumnPin::Left,
                hidden: false,
            }]
        );
        assert_eq!(state.sort.len(), 1);
        assert_eq!(state.filters.len(), 1);
        assert_eq!(state.group_by, vec!["nome".to_string()]);
        let lines: Vec<usize> = skipped.iter().map(|s| s.line).collect();
        assert_eq!(lines, vec![3, 4, 6, 7, 8]);
        assert_eq!(
            skipped.first().map(|s| s.text.as_str()),
            Some("density compact")
        );
        Ok(())
    }

    /// Damage is not "unknown": a known line with a broken field is an
    /// error in both readers, so a corrupt text is never half applied.
    #[test]
    fn corrupt_lines_stay_an_error() {
        for text in [
            "iron-grid-columns 1\ncol nome abc l 0\n",
            "iron-grid-columns 1\ncol nome\n",
            "iron-grid-columns 1\ncol nome 120 l 2\n",
            "iron-grid-columns 1\nfilter n number 1 x\n",
            "iron-grid-columns 1\nfilter n date 2026-13-01 -\n",
            "iron-grid-columns 1\ngroup a\\q\n",
            "other header\n",
        ] {
            assert!(ColumnState::decode(text).is_err(), "{text:?}");
            assert!(ColumnState::decode_lenient(text).is_err(), "{text:?}");
        }
    }

    /// A newer version is refused by both readers ("update the app"), and
    /// the app can tell that case apart.
    #[test]
    fn a_newer_version_is_refused_and_can_be_told_apart() {
        let newer = "iron-grid-columns 2\ncol nome 120 l 0\n";
        assert!(ColumnState::decode(newer).is_err());
        assert!(ColumnState::decode_lenient(newer).is_err());
        assert_eq!(ColumnState::header_version(newer), Some(2));
        assert_eq!(ColumnState::header_version(SAVED), Some(1));
        assert_eq!(ColumnState::header_version("other header"), None);
        assert_eq!(ColumnState::header_version("iron-grid-columns x"), None);
        assert_eq!(ColumnState::header_version(""), None);
    }
}

#[cfg(test)]
mod cell_value_parse_error_tests {
    use super::*;

    #[test]
    fn cell_value_parse_error_names_the_fault_in_the_locale() {
        let locale = Locale::EnUs;
        let calendar = CalendarLocale::for_locale(locale);
        let strings = UiStrings::of(locale);
        let number = parse_cell_text(&CellEditor::Number, "abc", locale, &calendar).err();
        assert_eq!(number, Some(CellValueParseError::InvalidNumber));
        assert_eq!(
            number.map(|e| e.to_string()).as_deref(),
            Some(strings.cell_invalid_number)
        );
        let yes_no = parse_cell_text(&CellEditor::Checkbox, "maybe", locale, &calendar).err();
        assert_eq!(yes_no, Some(CellValueParseError::NotYesOrNo));
        let column = CellValueParseError::UnknownColumn {
            column: "age".into(),
        };
        assert_eq!(column.to_string(), "Unknown column: age");
    }

    /// The error holds the fault, not a message: the same value reads in
    /// whatever language it is shown in, and a pt-BR parse does not leak
    /// pt-BR text into an English report.
    #[test]
    fn cell_value_parse_error_is_translated_where_it_is_shown() {
        let pt = Locale::PtBr;
        let calendar = CalendarLocale::for_locale(pt);
        let error = parse_cell_text(&CellEditor::Integer, "1,5x", pt, &calendar).err();
        assert_eq!(error, Some(CellValueParseError::InvalidInteger));
        let error = CellValueParseError::InvalidInteger;
        for locale in [
            Locale::PtBr,
            Locale::EnUs,
            Locale::EsEs,
            Locale::DeDe,
            Locale::FrFr,
            Locale::JaJp,
        ] {
            assert_eq!(
                error.to_string_in(locale),
                UiStrings::of(locale).cell_invalid_integer
            );
        }
        let column = CellValueParseError::UnknownColumn {
            column: "idade".into(),
        };
        assert_eq!(
            column.to_string_in(pt),
            fill(UiStrings::of(pt).grid_unknown_column_template, &["idade"])
        );
        assert_eq!(error.to_string(), error.to_string_in(Locale::default()));
    }
}
