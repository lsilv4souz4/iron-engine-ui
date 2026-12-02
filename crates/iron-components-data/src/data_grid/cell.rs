//! Cell value ([`CellValue`]) and its conversions.

use super::*;

// ------------------------------------------------------------------ dados

/// Value of a cell.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum CellValue {
    #[default]
    /// No value: the cell is empty.
    Empty,
    /// Text.
    Text(String),
    /// Floating-point number.
    Number(f64),
    /// Integer number.
    Integer(i64),
    /// Boolean value (checkbox).
    Bool(bool),
    /// Calendar date.
    Date(CalendarDate),
}

impl CellValue {
    /// Natural order: numbers by value, text case-insensitively,
    /// dates by calendar; empty values always last.
    pub fn compare(&self, other: &CellValue) -> Ordering {
        use CellValue::*;
        match (self, other) {
            (Empty, Empty) => Ordering::Equal,
            (Empty, _) => Ordering::Greater,
            (_, Empty) => Ordering::Less,
            (Text(a), Text(b)) => a
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(b.chars().flat_map(char::to_lowercase))
                .then_with(|| a.cmp(b)),
            (Bool(a), Bool(b)) => a.cmp(b),
            (Date(a), Date(b)) => (a.year, a.month, a.day).cmp(&(b.year, b.month, b.day)),
            (a, b) => match (a.as_f64(), b.as_f64()) {
                (Some(x), Some(y)) => x.total_cmp(&y),
                _ => a.rank().cmp(&b.rank()),
            },
        }
    }

    /// Numeric value (`Number` and `Integer`).
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            CellValue::Number(v) => Some(*v),
            CellValue::Integer(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub(super) fn rank(&self) -> u8 {
        match self {
            CellValue::Number(_) | CellValue::Integer(_) => 0,
            CellValue::Text(_) => 1,
            CellValue::Bool(_) => 2,
            CellValue::Date(_) => 3,
            CellValue::Empty => 4,
        }
    }

    pub(super) fn is_numeric(&self) -> bool {
        matches!(self, CellValue::Number(_) | CellValue::Integer(_))
    }
}

impl From<&str> for CellValue {
    fn from(v: &str) -> Self {
        CellValue::Text(v.to_string())
    }
}
impl From<String> for CellValue {
    fn from(v: String) -> Self {
        CellValue::Text(v)
    }
}
impl From<f64> for CellValue {
    fn from(v: f64) -> Self {
        CellValue::Number(v)
    }
}
impl From<i64> for CellValue {
    fn from(v: i64) -> Self {
        CellValue::Integer(v)
    }
}
impl From<bool> for CellValue {
    fn from(v: bool) -> Self {
        CellValue::Bool(v)
    }
}
impl From<CalendarDate> for CellValue {
    fn from(v: CalendarDate) -> Self {
        CellValue::Date(v)
    }
}
