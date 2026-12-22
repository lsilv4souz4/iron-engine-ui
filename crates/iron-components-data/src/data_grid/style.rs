//! Styling and formatting of cells and rows.

use super::*;

/// Flex style of `column` (`Auto` uses `auto`). No column is narrower than its
/// minimum: where they do not all fit, the fixed ones give the room (a
/// flexible column got what was left, which on a phone was nothing).
pub(crate) fn column_style(column: Option<&Column>, auto: f32) -> FlexDivStyle {
    {
        let min = column.map_or(0.0, |c| c.min_width.max(0.0));
        let mut s = FlexDivStyle::row();
        s.height = CssValue::Percent(100.0);
        s.flex_shrink = 1.0;
        s.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        s.min_width = CssValue::Dp(min);
        match column.map(|c| c.width) {
            Some(ColumnWidth::Fixed(w)) => {
                s.width = CssValue::Dp(w.max(0.0));
                s.min_width = CssValue::Dp(min.min(w.max(0.0)));
            }
            Some(ColumnWidth::Flex(f)) => {
                s.width = CssValue::Dp(0.0);
                s.flex_grow = f.max(0.0);
            }
            Some(ColumnWidth::Auto) | None => {
                s.width = CssValue::Dp(auto);
                s.min_width = CssValue::Dp(min.min(auto));
            }
        }
        s
    }
}

/// Text of a cell using the column's formatter, or the locale default.
pub(crate) fn format_cell(
    column: &Column,
    value: &CellValue,
    locale: Locale,
    calendar: &CalendarLocale,
) -> String {
    if let Some(f) = &column.formatter {
        return f(value);
    }
    match value {
        CellValue::Empty => String::new(),
        CellValue::Text(t) => t.clone(),
        CellValue::Number(v) => NumberFormat::for_locale(locale).format(*v),
        CellValue::Integer(v) => NumberFormat::for_locale(locale)
            .with_fraction_digits(0, 0)
            .format(*v as f64),
        CellValue::Bool(b) => {
            let s = UiStrings::of(locale);
            (if *b { s.grid_bool_yes } else { s.grid_bool_no }).to_string()
        }
        CellValue::Date(d) => DateFormat::short(calendar).format(*d),
    }
}

/// Sort arrow (pointing up at 0) rotated by `angle` radians.
pub(crate) fn arrow_path(angle: f32) -> String {
    use std::fmt::Write;
    let (sin, cos) = angle.sin_cos();
    let mut path = String::with_capacity(128);
    for (i, (x, y)) in ARROW_POINTS.iter().enumerate() {
        let (dx, dy) = (x - 12.0, y - 12.0);
        let rx = 12.0 + dx * cos - dy * sin;
        let ry = 12.0 + dx * sin + dy * cos;
        let _ = write!(path, "{}{rx:.2} {ry:.2}", if i == 0 { 'M' } else { 'L' });
    }
    path.push('Z');
    path
}

/// Finite, positive height in dp, or `fallback`.
pub(crate) fn finite_dp(h: f32, fallback: f32) -> f32 {
    if h.is_finite() && h > 0.0 {
        h
    } else {
        fallback
    }
}

pub(crate) fn fixed_cell_style(width: f32) -> FlexDivStyle {
    let mut s = FlexDivStyle::row();
    s.width = CssValue::Dp(width.max(0.0));
    s.height = CssValue::Percent(100.0);
    s.min_width = CssValue::Dp(0.0);
    s.flex_shrink = 0.0;
    s.align_items = Some(iron_engine_core::layout::AlignItems::Center);
    s
}

/// Rewrites in place the widths of a row in bands
/// built by [`GridData::banded`]. `false` when the row's shape does not
/// match the current columns (the caller rebuilds it). A row without
/// children (out of range) has nothing to adjust.
pub(super) fn restyle_line(line: &mut dyn Widget, data: &GridData) -> bool {
    if line.children().is_empty() {
        return true;
    }
    let bands = line.children_mut();
    if bands.len() != 3 {
        return false;
    }
    for (i, band) in bands.iter_mut().enumerate() {
        let band: &mut dyn Widget = if i == 1 {
            if !band.is::<ScrollBand>() {
                return false;
            }
            match band.children_mut().first_mut() {
                Some(inner) => inner.as_mut(),
                None => return false,
            }
        } else {
            band.as_mut()
        };
        // The middle band holds only the column window plus its
        // left spacer (padding); pinned bands hold every column.
        let range = data.mounted_range(i);
        if band.children().len() != range.len() {
            return false;
        }
        if !set_width(band, data.band_width(i)) {
            return false;
        }
        if i == 1 && !set_left_spacer(band, data.win_left) {
            return false;
        }
        for (child, cell) in band.children_mut().iter_mut().enumerate() {
            let Some(gc) = data.col_of(i, child).and_then(|g| data.grid_cols.get(g)) else {
                return false;
            };
            if !set_width(cell.as_mut(), data.col_width(*gc)) {
                return false;
            }
        }
    }
    true
}

/// Swaps the indent (left spacer) of the middle band.
pub(super) fn set_left_spacer(widget: &mut dyn Widget, left: f32) -> bool {
    let Some(f) = widget.downcast_mut::<FlexContainer>() else {
        return false;
    };
    let target = if left > 0.0 {
        CssValue::Dp(left)
    } else {
        FlexDivStyle::row().padding_left
    };
    if f.style.padding_left != target {
        f.style.padding_left = target;
        f.mark_dirty(Dirty::LAYOUT);
    }
    true
}

/// Swaps the fixed width of a cell or band (only if it changed, to avoid dirtying
/// what did not change). `false` for a widget that the grid does not build.
pub(super) fn set_width(widget: &mut dyn Widget, width: f32) -> bool {
    let target = CssValue::Dp(width.max(0.0));
    let same = if let Some(f) = widget.downcast_ref::<FlexContainer>() {
        f.style.width == target
    } else if let Some(c) = widget.downcast_ref::<GridTextCell>() {
        c.style.width == target
    } else {
        return false;
    };
    if same {
        return true;
    }
    if let Some(f) = widget.downcast_mut::<FlexContainer>() {
        f.style.width = target;
    } else if let Some(c) = widget.downcast_mut::<GridTextCell>() {
        c.style.width = target;
        c.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }
    true
}

/// Editable text of a number: the shortest form that round-trips to the same
/// value, with the locale's decimal separator and no thousands separator.
pub(crate) fn number_edit_text(v: f64, locale: Locale) -> String {
    let text = format!("{v}");
    let decimal = locale.number_symbols().decimal;
    if decimal == '.' {
        text
    } else {
        text.replace('.', &decimal.to_string())
    }
}

/// Reads a number in the locale's format (with or without thousands separator) or machine format.
pub(crate) fn parse_number(text: &str, locale: Locale) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let symbols = locale.number_symbols();
    let plain: String = t
        .chars()
        .filter(|c| Some(*c) != symbols.group && !c.is_whitespace())
        .map(|c| if c == symbols.decimal { '.' } else { c })
        .collect();
    plain
        .replace('−', "-")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .or_else(|| NumberFormat::for_locale(locale).parse(t))
}

pub(crate) fn angle_of(direction: SortDirection) -> f32 {
    match direction {
        SortDirection::Ascending => 0.0,
        SortDirection::Descending => std::f32::consts::PI,
    }
}
