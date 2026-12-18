//! The column filter test and the filtered count text.

use iron_engine_core::locale::{fill, Locale, NumberFormat, PluralCategory, UiStrings};

use crate::data_grid::{CellValue, Column};
use crate::data_grid_model::{PreparedFilter, TextMatch};

/// Whether a cell of `column` with `value` passes `filter`. `text` gives the
/// cell's formatted text and is called only when the filter reads it.
///
/// An ASCII text cell under a text filter is compared in place: the text of
/// such a cell is the value itself (no formatter), so no formatted copy and no
/// lowercase copy are made per row. `text` may lend a text it already has
/// (`&str`) instead of making one.
pub(crate) fn cell_passes<T: AsRef<str>>(
    column: &Column,
    value: &CellValue,
    filter: &PreparedFilter,
    text: impl FnOnce() -> T,
) -> bool {
    if let (PreparedFilter::Text(mode, needle), CellValue::Text(cell), None) =
        (filter, value, column.formatter.as_ref())
    {
        if cell.is_ascii() && needle.is_ascii() {
            return ascii_text_matches(*mode, needle, cell);
        }
    }
    if filter.needs_text() {
        filter.matches(value, text().as_ref())
    } else {
        filter.matches(value, "")
    }
}

/// The text filter on ASCII texts, without copies: the same answer as
/// lowercasing both sides, because ASCII lowercasing keeps the length and
/// the needle is already lowercase. `needle` must be ASCII.
fn ascii_text_matches(mode: TextMatch, needle: &str, text: &str) -> bool {
    match mode {
        TextMatch::Equals => text.eq_ignore_ascii_case(needle),
        TextMatch::Contains => {
            let (hay, pat) = (text.as_bytes(), needle.as_bytes());
            pat.is_empty()
                || hay
                    .windows(pat.len())
                    .any(|window| window.eq_ignore_ascii_case(pat))
        }
    }
}

/// "120 de 50.000 linhas" (pt-BR): `shown` rows pass the filters out of `total`.
pub(crate) fn filtered_count_text(
    strings: &UiStrings,
    locale: Locale,
    shown: usize,
    total: usize,
) -> String {
    let fmt = NumberFormat::for_locale(locale).with_fraction_digits(0, 0);
    let noun = match locale.plural(total as f64) {
        PluralCategory::One => strings.row_one,
        _ => strings.row_other,
    };
    let shown_text = fmt.format(shown as f64);
    let total_text = format!("{} {}", strings.of_word, fmt.format(total as f64));
    fill(
        strings.grid_count_filtered_template,
        &[shown_text.as_str(), total_text.as_str(), noun],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_grid_model::ColumnFilter;

    fn text_filter(mode: TextMatch, value: &str) -> PreparedFilter {
        ColumnFilter::Text {
            mode,
            value: value.to_owned(),
        }
        .prepared()
    }

    #[test]
    fn ascii_fast_path_agrees_with_the_formatted_text() {
        let column = Column::new("name", "Name");
        let value = CellValue::Text("Foundation".to_owned());
        for (mode, needle, expected) in [
            (TextMatch::Contains, "UND", true),
            (TextMatch::Contains, "roof", false),
            (TextMatch::Equals, "foundation", true),
            (TextMatch::Equals, "found", false),
        ] {
            let filter = text_filter(mode, needle);
            assert_eq!(
                cell_passes(&column, &value, &filter, || String::from("zzz")),
                expected
            );
            // The general test on the formatted text gives the same answer.
            assert_eq!(filter.matches(&value, "Foundation"), expected);
        }
    }

    #[test]
    fn number_range_does_not_ask_for_the_text() {
        let column = Column::new("cost", "Cost");
        let filter = ColumnFilter::NumberRange {
            min: Some(100.0),
            max: None,
        }
        .prepared();
        assert!(cell_passes(
            &column,
            &CellValue::Integer(700),
            &filter,
            || String::from("zzz")
        ));
        assert!(!cell_passes(
            &column,
            &CellValue::Integer(10),
            &filter,
            || String::from("zzz")
        ));
    }

    #[test]
    fn formatted_text_is_used_for_values_filters() {
        let column = Column::new("cost", "Cost");
        let filter = ColumnFilter::Values(["7,00".to_owned()].into_iter().collect()).prepared();
        assert!(cell_passes(
            &column,
            &CellValue::Number(7.0),
            &filter,
            || { "7,00".to_owned() }
        ));
    }
}
