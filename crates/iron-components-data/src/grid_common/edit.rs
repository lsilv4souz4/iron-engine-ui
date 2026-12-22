//! The cell editor both grids open: the widget per [`CellEditor`], where it
//! sits over the cell, how its text is read and validated, and what the
//! keys do while it is open.

use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::values::CssValue;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{CalendarLocale, Locale, NumberFormat};

use iron_controls::inputs::{Md3Select, Md3TextField};
use iron_controls::number_field::Md3NumberField;

use crate::data_grid::{CellValue, Column};
use crate::data_grid_model::{cell_edit_text, parse_cell_text, CellEditor};

/// The editor widget of `column` for `value`, and the id of the widget that
/// takes the keyboard. `editor` is never [`CellEditor::Checkbox`] (that one
/// toggles without an editor).
pub(crate) fn build_cell_editor(
    column: &Column,
    editor: &CellEditor,
    value: &CellValue,
    locale: Locale,
    calendar: &CalendarLocale,
) -> (Box<dyn Widget>, WidgetId) {
    let text = cell_edit_text(value, locale, calendar);
    match editor {
        CellEditor::Number | CellEditor::Integer => {
            let digits = if *editor == CellEditor::Integer { 0 } else { 6 };
            let mut f = Md3NumberField::new(column.title.clone(), value.as_f64().unwrap_or(0.0))
                .with_format(
                    NumberFormat::for_locale(locale)
                        .with_grouping(None)
                        .with_fraction_digits(0, digits),
                );
            f.as_cell_editor(&text);
            let id = f.id();
            (Box::new(f), id)
        }
        CellEditor::Select(options) => {
            let mut s = Md3Select::new(column.title.clone(), options.clone());
            let _ = s.set_selected_index(options.iter().position(|o| *o == text));
            let id = s.id;
            (Box::new(s), id)
        }
        _ => {
            let mut f = Md3TextField::new(column.title.clone()).with_value(text);
            f.set_inline(true);
            let id = f.id;
            (Box::new(f), id)
        }
    }
}

/// The absolutely placed holder of the editor over `cell`, in a grid whose
/// own box is `grid`.
#[cfg_attr(feature = "inspector", track_caller)]
pub(crate) fn editor_holder(
    widget: Box<dyn Widget>,
    cell: LayoutRect,
    grid: LayoutRect,
) -> FlexContainer {
    let mut holder = FlexContainer::row().with_child_box(widget);
    holder.style.position = iron_engine_core::css::LayoutPosition::Absolute;
    holder.style.inset_left = CssValue::Dp(cell.x - grid.x);
    holder.style.inset_top = CssValue::Dp(cell.y - grid.y);
    holder.style.width = CssValue::Dp(cell.width.max(48.0));
    holder.style.height = CssValue::Dp(cell.height.max(24.0));
    holder.style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
    holder.style.padding_left = CssValue::Dp(8.0);
    holder.style.padding_right = CssValue::Dp(8.0);
    holder
}

/// Moves the holder of [`editor_holder`] over `cell` (after a scroll).
pub(crate) fn place_editor_holder(holder: &mut dyn Widget, cell: LayoutRect, grid: LayoutRect) {
    if let Some(holder) = holder.as_any_mut().downcast_mut::<FlexContainer>() {
        holder.style.inset_left = CssValue::Dp(cell.x - grid.x);
        holder.style.inset_top = CssValue::Dp(cell.y - grid.y);
        holder.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
    }
}

/// The editor widget inside a holder.
pub(crate) fn holder_editor(holder: &dyn Widget) -> Option<&dyn Widget> {
    Some(holder.children().first()?.as_ref())
}

/// The text the editor holds now.
pub(crate) fn editor_text(editor: &dyn Widget) -> String {
    if let Some(f) = editor.as_any().downcast_ref::<Md3TextField>() {
        return f.value().to_owned();
    }
    if let Some(f) = editor.as_any().downcast_ref::<Md3NumberField>() {
        return f.text().to_string();
    }
    if let Some(s) = editor.as_any().downcast_ref::<Md3Select>() {
        return s.selected_text().unwrap_or_default().to_string();
    }
    String::new()
}

/// Whether the editor is a select with its menu open (Enter and Escape are
/// the menu's then).
pub(crate) fn editor_select_open(editor: &dyn Widget) -> bool {
    editor
        .as_any()
        .downcast_ref::<Md3Select>()
        .is_some_and(Md3Select::is_open)
}

/// Marks the rejected value on a text editor of the holder.
pub(crate) fn show_editor_error(holder: &mut dyn Widget, message: &str) {
    if let Some(f) = holder
        .children_mut()
        .first_mut()
        .and_then(|w| w.as_any_mut().downcast_mut::<Md3TextField>())
    {
        f.set_error(Some(message.to_owned()));
    }
}

/// Reads the editor text as a value of `editor` and runs the column's
/// validator. The error is the message to show and announce.
pub(crate) fn parse_edit(
    column: &Column,
    editor: &CellEditor,
    text: &str,
    locale: Locale,
    calendar: &CalendarLocale,
) -> Result<CellValue, String> {
    parse_cell_text(editor, text, locale, calendar)
        .map_err(|e| e.to_string_in(locale))
        .and_then(|v| column.validate(&v).map(|_| v))
}

/// What a key does while a cell editor is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditKey {
    /// Escape: close without writing.
    Cancel,
    /// Enter: validate and write.
    Commit,
    /// Tab (`back`: Shift+Tab): write and edit the next editable cell.
    Move {
        /// Shift+Tab goes back.
        back: bool,
    },
    /// The open select menu takes the key; its answer is the grid's.
    Menu,
    /// The editor takes the key; the grid consumes it even if ignored.
    Field,
}

/// The rule of the keys with the editor open, the same in both grids.
pub(crate) fn edit_key(event: &DomEvent, select_open: bool) -> EditKey {
    let shift = matches!(event.kind, DomEventKind::KeyDown { shift: true, .. });
    match KeyCode::from_event(event) {
        Some(KeyCode::Escape | KeyCode::Enter) if select_open => EditKey::Menu,
        Some(KeyCode::Escape) => EditKey::Cancel,
        Some(KeyCode::Enter) => EditKey::Commit,
        Some(KeyCode::Tab) => EditKey::Move { back: shift },
        _ => EditKey::Field,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, shift: bool) -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: code.vk(),
            shift,
            ctrl: false,
            alt: false,
        })
    }

    #[test]
    fn keys_follow_one_rule() {
        assert_eq!(
            edit_key(&key(KeyCode::Escape, false), false),
            EditKey::Cancel
        );
        assert_eq!(
            edit_key(&key(KeyCode::Enter, false), false),
            EditKey::Commit
        );
        assert_eq!(
            edit_key(&key(KeyCode::Tab, true), false),
            EditKey::Move { back: true }
        );
        assert_eq!(edit_key(&key(KeyCode::Enter, false), true), EditKey::Menu);
        assert_eq!(edit_key(&key(KeyCode::Escape, false), true), EditKey::Menu);
        assert_eq!(edit_key(&key(KeyCode::A, false), false), EditKey::Field);
    }

    #[test]
    fn parse_edit_runs_the_validator() {
        let column = Column::new("cost", "Cost").with_validator(|v| match v {
            CellValue::Number(n) if *n < 0.0 => Err("negative".to_owned()),
            _ => Ok(()),
        });
        let calendar = CalendarLocale::for_locale(Locale::EnUs);
        assert_eq!(
            parse_edit(
                &column,
                &CellEditor::Number,
                "12.5",
                Locale::EnUs,
                &calendar
            ),
            Ok(CellValue::Number(12.5))
        );
        assert_eq!(
            parse_edit(&column, &CellEditor::Number, "-1", Locale::EnUs, &calendar),
            Err("negative".to_owned())
        );
        assert!(parse_edit(&column, &CellEditor::Number, "abc", Locale::EnUs, &calendar).is_err());
    }
}
