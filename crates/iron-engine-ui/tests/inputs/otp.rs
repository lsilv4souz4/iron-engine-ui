//! OTP field (`Md3OtpField`). Typing, pasting, editing keys,
//! mask, per-box accessibility and rest in the metrics matrix.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::services::{install_widget_clipboard, ClipboardService};
use iron_engine_ui::widgets::Md3OtpField;

fn type_str(w: &mut dyn Widget, r: LayoutRect, text: &str) {
    KeyDsl::send(w, r, &KeyDsl::type_text(text));
}

/// Shared record of the values a callback received.
type Log = Rc<RefCell<Vec<String>>>;

fn recorder() -> (Log, Log) {
    (
        Rc::new(RefCell::new(Vec::new())),
        Rc::new(RefCell::new(Vec::new())),
    )
}

/// 6-box field with `on_change` and `on_complete` writing into lists.
fn six_with_logs() -> (Md3OtpField, Log, Log) {
    let (changes, completes) = recorder();
    let (c, d) = (changes.clone(), completes.clone());
    let field = Md3OtpField::new(6)
        .with_on_change(move |v| c.borrow_mut().push(v.to_owned()))
        .with_on_complete(move |v| d.borrow_mut().push(v.to_owned()));
    (field, changes, completes)
}

#[test]
fn paste_fills_all_cells_and_completes_once() -> Result<(), String> {
    let clipboard = ClipboardService::new_isolated();
    install_widget_clipboard(clipboard.clone());
    assert!(clipboard.set_text("123456").is_ok());

    let (mut f, changes, completes) = six_with_logs();
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    f.handle_event(&KeyDsl::press("Ctrl+V")?, r);
    assert_eq!(f.value(), "123456");
    assert!(f.is_complete());
    assert_eq!(f.focus_index(), 5, "focus rests on the last cell");
    assert_eq!(*completes.borrow(), vec!["123456".to_owned()]);
    assert_eq!(changes.borrow().len(), 1);

    // Pasting the same code again is not a change: no second on_complete.
    f.handle_event(&KeyDsl::press("Ctrl+V")?, r);
    assert_eq!(completes.borrow().len(), 1);
    assert_eq!(changes.borrow().len(), 1);
    assert_eq!(f.value(), "123456");

    // Text delivered at once (not as a key chord) follows the same path.
    let (mut g, _, done) = six_with_logs();
    let r = std_layout(&mut g, 400.0)?;
    focus(&mut g, r);
    KeyDsl::send(
        &mut g,
        r,
        &[DomEvent::new(DomEventKind::TextInput("123456".into()))],
    );
    assert_eq!(g.value(), "123456");
    assert_eq!(*done.borrow(), vec!["123456".to_owned()]);
    Ok(())
}

#[test]
fn paste_drops_non_digits_and_extra_characters() -> Result<(), String> {
    let (mut f, _, completes) = six_with_logs();
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    KeyDsl::send(
        &mut f,
        r,
        &[DomEvent::new(DomEventKind::TextInput(
            "12-34 5x6789".into(),
        ))],
    );
    assert_eq!(f.value(), "123456");
    assert_eq!(completes.borrow().len(), 1);
    Ok(())
}

#[test]
fn letters_are_rejected_unless_allowed() -> Result<(), String> {
    let mut f = Md3OtpField::new(4);
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    assert_eq!(
        f.handle_event(&DomEvent::new(DomEventKind::TextInput("a".into())), r),
        EventResponse::Ignored
    );
    assert_eq!(f.value(), "");
    assert_eq!(f.focus_index(), 0);

    let mut alnum = Md3OtpField::new(4).with_integer_only(false);
    let r = std_layout(&mut alnum, 400.0)?;
    focus(&mut alnum, r);
    type_str(&mut alnum, r, "a1b-");
    assert_eq!(alnum.value(), "a1b");
    Ok(())
}

#[test]
fn typing_advances_and_completes_once_per_change() -> Result<(), String> {
    let (mut f, _, completes) = six_with_logs();
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    type_str(&mut f, r, "12345");
    assert_eq!(f.focus_index(), 5);
    assert!(completes.borrow().is_empty(), "not complete yet");
    type_str(&mut f, r, "6");
    assert_eq!(f.focus_index(), 5, "does not wrap past the last cell");
    assert_eq!(*completes.borrow(), vec!["123456".to_owned()]);

    // Backspace in the last cell, then retyping: a change, so one more call.
    f.handle_event(&key(BACKSPACE), r);
    assert_eq!(f.value(), "12345");
    type_str(&mut f, r, "9");
    assert_eq!(f.value(), "123459");
    assert_eq!(completes.borrow().len(), 2);
    Ok(())
}

#[test]
fn backspace_clears_current_or_moves_back() -> Result<(), String> {
    let mut f = Md3OtpField::new(4);
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    type_str(&mut f, r, "12");
    assert_eq!(f.focus_index(), 2);
    // Empty current cell: moves back and clears the previous digit.
    f.handle_event(&key(BACKSPACE), r);
    assert_eq!((f.focus_index(), f.value().as_str()), (1, "1"));
    // Filled cell: clears only the current one.
    type_str(&mut f, r, "7");
    f.handle_event(&key(LEFT), r);
    f.handle_event(&key(BACKSPACE), r);
    assert_eq!(f.value(), "1");
    assert_eq!(f.focus_index(), 1, "a filled cell is cleared in place");
    // At the first cell, Backspace on an empty cell does nothing.
    f.clear();
    f.handle_event(&key(BACKSPACE), r);
    assert_eq!((f.focus_index(), f.value().as_str()), (0, ""));
    Ok(())
}

#[test]
fn delete_clears_current_and_stays() -> Result<(), String> {
    let mut f = Md3OtpField::new(3);
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    type_str(&mut f, r, "12");
    f.handle_event(&key(LEFT), r);
    f.handle_event(&key(DELETE), r);
    assert_eq!(f.value(), "1", "cell 1 cleared, cell 0 kept");
    assert_eq!(f.focus_index(), 1, "delete stays on the cell");
    Ok(())
}

#[test]
fn arrows_home_and_end_move_focus() -> Result<(), String> {
    let mut f = Md3OtpField::new(5);
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    f.handle_event(&key(RIGHT), r);
    assert_eq!(f.focus_index(), 1);
    f.handle_event(&key(END), r);
    assert_eq!(f.focus_index(), 4);
    f.handle_event(&key(RIGHT), r);
    assert_eq!(f.focus_index(), 4, "right stops at the last cell");
    f.handle_event(&key(LEFT), r);
    assert_eq!(f.focus_index(), 3);
    f.handle_event(&key(HOME), r);
    assert_eq!(f.focus_index(), 0);
    f.handle_event(&key(LEFT), r);
    assert_eq!(f.focus_index(), 0, "left stops at the first cell");
    // Idle field ignores the keys.
    let mut idle = Md3OtpField::new(5);
    let r = std_layout(&mut idle, 400.0)?;
    assert_eq!(idle.handle_event(&key(RIGHT), r), EventResponse::Ignored);
    assert_eq!(idle.focus_index(), 0);
    Ok(())
}

#[test]
fn click_focuses_the_cell_under_the_pointer() -> Result<(), String> {
    let mut f = Md3OtpField::new(4);
    let r = std_layout(&mut f, 400.0)?;
    let (x, y) = center(f.cell_rect(r, 2));
    assert_eq!(click(&mut f, r, x, y), EventResponse::Consumed);
    assert_eq!(f.focus_index(), 2);
    type_str(&mut f, r, "8");
    assert_eq!(f.value(), "8");
    Ok(())
}

#[test]
fn mask_shows_bullets_and_keeps_the_digits() -> Result<(), String> {
    let mut f = Md3OtpField::new(4).with_mask(true);
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    type_str(&mut f, r, "42");
    assert_eq!(f.value(), "42");
    let (_, text) = paint(&f, r);
    let shown: Vec<&str> = text.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(shown, vec!["•", "•"]);
    let q = A11yQuery::of_widget(&f, r);
    assert_eq!(
        q.by_label("Digit 1 of 4")
            .and_then(|n| n.value.clone())
            .as_deref(),
        Some("•")
    );
    assert_eq!(
        q.by_label("Digit 3 of 4")
            .and_then(|n| n.value.clone())
            .as_deref(),
        Some("")
    );
    Ok(())
}

#[test]
fn accessibility_labels_values_and_active_descendant() -> Result<(), String> {
    let mut f = Md3OtpField::new(4);
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    type_str(&mut f, r, "73");
    let q = A11yQuery::of_widget(&f, r);
    q.assert_tree_valid()?;
    let cells = q.by_role(AccessibilityRole::TextField);
    assert_eq!(cells.len(), 4);
    for (i, node) in cells.iter().enumerate() {
        assert_eq!(
            node.label.as_deref(),
            Some(format!("Digit {} of 4", i + 1).as_str())
        );
        assert!(node.is_focusable);
    }
    assert_eq!(cells[0].value.as_deref(), Some("7"));
    assert_eq!(cells[1].value.as_deref(), Some("3"));
    assert_eq!(cells[2].value.as_deref(), Some(""));
    let owner = q.by_role(AccessibilityRole::Group);
    assert_eq!(owner.len(), 1);
    let owner_id = f.id();
    let active = q
        .active_descendant_of(owner_id)
        .ok_or("no active descendant")?;
    assert_eq!(active.id, f.cell_id(2).ok_or("cell 2")?);
    assert_eq!(active.label.as_deref(), Some("Digit 3 of 4"));
    Ok(())
}

#[test]
fn accessibility_activation_moves_focus_to_the_cell() -> Result<(), String> {
    let mut f = Md3OtpField::new(4);
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    let target = f.cell_id(3).ok_or("cell 3")?;
    let event = DomEvent::new(DomEventKind::AccessibilityItem {
        target,
        activate: true,
    });
    assert_eq!(f.handle_event(&event, r), EventResponse::Consumed);
    assert_eq!(f.focus_index(), 3);
    Ok(())
}

#[test]
fn clear_empties_without_callbacks() -> Result<(), String> {
    let (mut f, changes, completes) = six_with_logs();
    let r = std_layout(&mut f, 400.0)?;
    focus(&mut f, r);
    type_str(&mut f, r, "123456");
    let calls = changes.borrow().len();
    f.clear();
    assert_eq!(f.value(), "");
    assert_eq!(f.focus_index(), 0);
    assert_eq!(changes.borrow().len(), calls);
    assert_eq!(completes.borrow().len(), 1);
    Ok(())
}

#[test]
fn matrix_states_stay_idle_and_valid() -> Result<(), String> {
    let states = || {
        vec![
            ("empty", Md3OtpField::new(6)),
            ("parcial", {
                let mut f = Md3OtpField::new(6);
                let r = std_layout(&mut f, 400.0).unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
                focus(&mut f, r);
                type_str(&mut f, r, "123");
                f
            }),
            ("mascarado", Md3OtpField::new(4).with_mask(true)),
            ("letras", Md3OtpField::new(4).with_integer_only(false)),
        ]
    };
    for case in matrix() {
        for focused in [false, true] {
            for (name, mut field) in states() {
                let what = format!("{name} focado={focused} {case:?}");
                let r = layout(&mut field, 480.0, case.metrics)?;
                if focused {
                    focus(&mut field, r);
                }
                let q = A11yQuery::of_widget(&field, r);
                q.assert_tree_valid().map_err(|e| format!("{what}: {e}"))?;
                assert_idle(&mut field, r).map_err(|e| format!("{what}: {e}"))?;
            }
        }
    }
    Ok(())
}
