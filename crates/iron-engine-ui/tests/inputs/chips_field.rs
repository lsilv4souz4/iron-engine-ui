//! Multi-value field (`Md3ChipsField`). Enter and the separator create
//! chips; duplicates and the limit are refused; Backspace, Delete and the arrows
//! move focus between chips and text; pasting with separators creates several;
//! the semantic tree has a group, removable list items and a text field.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::services::{install_widget_clipboard, ClipboardService};
use iron_engine_ui::widgets::{Md3ChipsField, TextFieldVariant};

const WIDTH: f32 = 480.0;

fn focus(f: &mut dyn Widget, r: LayoutRect) {
    f.handle_event(&DomEvent::new(DomEventKind::Focus), r);
}

fn typed(f: &mut dyn Widget, r: LayoutRect, text: &str) {
    KeyDsl::send(f, r, &KeyDsl::type_text(text));
}

fn vals(f: &Md3ChipsField) -> Vec<&str> {
    f.values().iter().map(String::as_str).collect()
}

fn chord(f: &mut dyn Widget, r: LayoutRect, chord: &str) -> Result<EventResponse, String> {
    Ok(f.handle_event(&KeyDsl::press(chord)?, r))
}

fn press(f: &mut dyn Widget, r: LayoutRect, code: u32) -> EventResponse {
    f.handle_event(&key(code), r)
}

fn field(values: &[&str]) -> Md3ChipsField {
    Md3ChipsField::new("Etiquetas")
        .with_values(values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>())
}

#[test]
fn enter_and_separator_create_chips() -> Result<(), String> {
    let mut f = Md3ChipsField::new("Etiquetas");
    let r = std_layout(&mut f, WIDTH)?;
    focus(&mut f, r);
    typed(&mut f, r, "  ana  ");
    assert_eq!(press(&mut f, r, ENTER), EventResponse::Consumed);
    assert_eq!(vals(&f), ["ana"]);
    assert_eq!(f.input_text(), "", "the text leaves the input");

    typed(&mut f, r, "bob,");
    assert_eq!(vals(&f), ["ana", "bob"], "the comma creates a chip");
    assert_eq!(f.input_text(), "", "the comma is not typed");

    // Enter on an empty input is not consumed: a form may submit.
    assert_eq!(press(&mut f, r, ENTER), EventResponse::Ignored);
    // Only the default separator is one: ';' is typed text.
    typed(&mut f, r, "carla;");
    assert_eq!(vals(&f), ["ana", "bob"]);
    assert_eq!(f.input_text(), "carla;");
    Ok(())
}

#[test]
fn empty_and_duplicate_values_are_rejected() -> Result<(), String> {
    let mut f = Md3ChipsField::new("Etiquetas");
    let r = std_layout(&mut f, WIDTH)?;
    focus(&mut f, r);
    typed(&mut f, r, "ana");
    press(&mut f, r, ENTER);
    typed(&mut f, r, "ana");
    press(&mut f, r, ENTER);
    assert_eq!(vals(&f), ["ana"], "duplicates are refused");
    assert_eq!(f.input_text(), "ana", "a refused text stays typed");

    typed(&mut f, r, ",");
    assert_eq!(vals(&f), ["ana"], "a refused comma does not add a chip");

    let mut open = Md3ChipsField::new("Etiquetas").with_allow_duplicates(true);
    let r = std_layout(&mut open, WIDTH)?;
    focus(&mut open, r);
    typed(&mut open, r, "ana,ana,");
    assert_eq!(vals(&open), ["ana", "ana"]);
    Ok(())
}

#[test]
fn max_items_refuses_the_extra_value_and_reports_each_change() -> Result<(), String> {
    let changes = Rc::new(Cell::new(0_u32));
    let seen = changes.clone();
    let mut f = Md3ChipsField::new("Etiquetas")
        .with_max_items(2)
        .with_on_change(move |_| seen.set(seen.get() + 1));
    let r = std_layout(&mut f, WIDTH)?;
    focus(&mut f, r);
    typed(&mut f, r, "a,b,c");
    assert_eq!(vals(&f), ["a", "b"]);
    assert_eq!(f.input_text(), "c", "the refused value stays typed");
    assert_eq!(changes.get(), 2, "one call per chip created");
    Ok(())
}

#[test]
fn backspace_and_arrows_move_between_chips_and_text() -> Result<(), String> {
    let mut f = field(&["a", "b", "c"]);
    let r = std_layout(&mut f, WIDTH)?;
    focus(&mut f, r);
    assert_eq!(f.focused_chip(), None, "the text has the keyboard first");

    press(&mut f, r, BACKSPACE);
    assert_eq!(
        f.focused_chip(),
        Some(2),
        "Backspace on empty text focuses the last chip"
    );
    press(&mut f, r, LEFT);
    assert_eq!(f.focused_chip(), Some(1));
    press(&mut f, r, LEFT);
    press(&mut f, r, LEFT);
    assert_eq!(f.focused_chip(), Some(0), "Left stops at the first chip");
    press(&mut f, r, RIGHT);
    press(&mut f, r, RIGHT);
    assert_eq!(f.focused_chip(), Some(2));
    press(&mut f, r, RIGHT);
    assert_eq!(
        f.focused_chip(),
        None,
        "Right from the last chip returns to the text"
    );
    assert_eq!(vals(&f), ["a", "b", "c"], "moving removes nothing");
    Ok(())
}

#[test]
fn backspace_and_delete_on_a_chip_remove_it_and_keep_focus_valid() -> Result<(), String> {
    let mut f = field(&["a", "b", "c"]);
    let r = std_layout(&mut f, WIDTH)?;
    focus(&mut f, r);
    press(&mut f, r, BACKSPACE);
    press(&mut f, r, BACKSPACE);
    assert_eq!(
        vals(&f),
        ["a", "b"],
        "Backspace on the focused chip removes it"
    );
    assert_eq!(
        f.focused_chip(),
        Some(1),
        "focus moves to the previous chip at the end"
    );

    press(&mut f, r, DELETE);
    assert_eq!(vals(&f), ["a"]);
    assert_eq!(f.focused_chip(), Some(0));

    press(&mut f, r, DELETE);
    assert_eq!(vals(&f), Vec::<&str>::new());
    assert_eq!(
        f.focused_chip(),
        None,
        "with no chips left the text has the focus"
    );
    Ok(())
}

#[test]
fn removing_a_middle_chip_focuses_the_one_that_took_its_place() -> Result<(), String> {
    let mut f = field(&["a", "b", "c"]);
    let r = std_layout(&mut f, WIDTH)?;
    focus(&mut f, r);
    press(&mut f, r, BACKSPACE);
    press(&mut f, r, LEFT);
    assert_eq!(f.focused_chip(), Some(1));
    press(&mut f, r, DELETE);
    assert_eq!(vals(&f), ["a", "c"]);
    assert_eq!(f.focused_chip(), Some(1), "the chip after the removed one");
    Ok(())
}

#[test]
fn paste_with_separators_creates_several_chips() -> Result<(), String> {
    let clipboard = ClipboardService::new_isolated();
    install_widget_clipboard(clipboard.clone());
    clipboard
        .set_text("a, b, c")
        .map_err(|e| format!("clipboard: {e:?}"))?;

    let mut f = Md3ChipsField::new("Etiquetas");
    let r = std_layout(&mut f, WIDTH)?;
    focus(&mut f, r);
    chord(&mut f, r, "Ctrl+V")?;
    assert_eq!(vals(&f), ["a", "b", "c"]);
    assert_eq!(f.input_text(), "");

    // A paste without separators is ordinary text in the input.
    clipboard
        .set_text("solo")
        .map_err(|e| format!("clipboard: {e:?}"))?;
    chord(&mut f, r, "Ctrl+V")?;
    assert_eq!(f.input_text(), "solo");
    assert_eq!(vals(&f).len(), 3);
    Ok(())
}

#[test]
fn accessibility_tree_has_group_list_items_and_text() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(field(&["ana", "bob"]));
    let frame = Frame::draw(&mut root, WIDTH, 800.0);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;

    let groups = a11y.by_role(AccessibilityRole::Group);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].label.as_deref(), Some("Etiquetas"));

    let items = a11y.by_role(AccessibilityRole::ListItem);
    let labels: Vec<_> = items.iter().filter_map(|n| n.label.as_deref()).collect();
    assert_eq!(labels, ["ana, removable", "bob, removable"]);
    assert!(items.iter().all(|n| n.is_focusable));
    assert_eq!(items[0].pos_in_set, Some(1));
    assert_eq!(items[1].set_size, Some(2));

    let texts = a11y.by_role(AccessibilityRole::TextField);
    assert_eq!(texts.len(), 1, "the text is the only text field");
    Ok(())
}

#[test]
fn the_list_action_and_the_close_icon_remove_a_chip() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(field(&["ana", "bob", "carla"]));
    let frame = Frame::draw(&mut root, WIDTH, 800.0);
    let ids: Vec<WidgetId> = A11yQuery::of_frame(root.as_ref(), &frame)
        .by_role(AccessibilityRole::ListItem)
        .iter()
        .map(|n| n.id)
        .collect();
    let [first, second, _] = ids.as_slice() else {
        return Err("three list items".into());
    };
    // Activate action of the list item of "ana".
    let rect = frame.boxes.get(first).copied().ok_or("box of ana")?;
    let activate = DomEvent::new(DomEventKind::AccessibilityItem {
        target: *first,
        activate: true,
    });
    root.dispatch_event_to_target(*first, &activate, rect);
    let field_now = root
        .downcast_ref::<Md3ChipsField>()
        .ok_or("the root is the chips field")?;
    assert_eq!(vals(field_now), ["bob", "carla"]);

    // Close icon of "bob" (the second chip): its right 32 dp.
    let frame = Frame::draw(&mut root, WIDTH, 800.0);
    let rect = frame.boxes.get(second).copied().ok_or("box of carla")?;
    let (x, y) = (rect.x + rect.width - 8.0, rect.y + rect.height * 0.5);
    root.dispatch_event_to_target(*second, &DomEvent::click(x, y), rect);
    let field_now = root
        .downcast_ref::<Md3ChipsField>()
        .ok_or("the root is the chips field")?;
    assert_eq!(
        vals(field_now),
        ["carla"],
        "the close icon of bob removes bob"
    );
    Ok(())
}

#[test]
fn keys_reach_the_field_through_the_framework_dispatch() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(field(&["a", "b"]));
    let frame = Frame::draw(&mut root, WIDTH, 800.0);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    let input = a11y
        .by_role(AccessibilityRole::TextField)
        .first()
        .map(|n| (n.id, frame.boxes.get(&n.id).copied().unwrap_or_default()))
        .ok_or("text field")?;
    let (input_id, input_rect) = input;
    root.dispatch_event_to_target(input_id, &DomEvent::new(DomEventKind::Focus), input_rect);
    root.dispatch_event_to_target(input_id, &key(BACKSPACE), input_rect);
    let focused = root
        .downcast_ref::<Md3ChipsField>()
        .ok_or("chips field")?
        .focused_chip();
    assert_eq!(
        focused,
        Some(1),
        "Backspace through the framework focuses the last chip"
    );

    root.dispatch_event_to_target(input_id, &key(LEFT), input_rect);
    let focused = root
        .downcast_ref::<Md3ChipsField>()
        .ok_or("chips field")?
        .focused_chip();
    assert_eq!(focused, Some(0));
    Ok(())
}

#[test]
fn grows_in_height_as_chips_wrap() -> Result<(), String> {
    let mut one = field(&["a"]);
    let short = std_layout(&mut one, 240.0)?;
    let long: Vec<String> = (1..=8).map(|n| format!("etiqueta {n}")).collect();
    let mut many = Md3ChipsField::new("Etiquetas").with_values(long);
    let tall = std_layout(&mut many, 240.0)?;
    assert!(
        tall.height > short.height,
        "wrapped chips grow the field: {} > {}",
        tall.height,
        short.height
    );
    Ok(())
}

#[test]
fn settles_idle_in_every_metric_case() -> Result<(), String> {
    for case in matrix() {
        let mut f = field(&["ana", "bob", "carla", "daniel"]);
        let r = layout(&mut f, 320.0, case.metrics)?;
        assert_idle(&mut f, r).map_err(|e| format!("{case:?}: {e}"))?;
    }
    Ok(())
}

#[test]
fn filled_variant_uses_the_same_contract() -> Result<(), String> {
    let mut f = Md3ChipsField::new("Etiquetas")
        .with_variant(TextFieldVariant::Filled)
        .with_values(vec!["ana".to_owned()]);
    let r = std_layout(&mut f, WIDTH)?;
    assert_idle(&mut f, r)?;
    let (prims, _) = paint(&f, r);
    assert!(
        prims.iter().any(|p| p.bg_color[3] > 0.0),
        "the shape paints a container"
    );
    Ok(())
}

/// Every chip and the typing text get their own box in the body,
/// under the label slot (children were matched to the label and body nodes).
#[test]
fn chips_and_text_get_their_boxes_in_the_body() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(field(&["ana", "bob"]));
    let frame = Frame::draw(&mut root, WIDTH, 800.0);
    let field_box = frame.boxes.get(&root.id()).copied().ok_or("field")?;
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    let text = a11y
        .by_role(AccessibilityRole::TextField)
        .first()
        .map(|n| n.bounds)
        .ok_or("text field")?;
    assert!(text.width > 0.0 && text.height > 0.0, "text box {text:?}");
    let chips: Vec<LayoutRect> = a11y
        .by_role(AccessibilityRole::ListItem)
        .iter()
        .map(|n| n.bounds)
        .collect();
    assert_eq!(chips.len(), 2);
    for r in chips.iter().chain([&text]) {
        assert!(
            r.y >= field_box.y + 16.0,
            "{r:?} rises into the label of {field_box:?}"
        );
        assert!(
            r.y + r.height <= field_box.y + field_box.height + 0.5,
            "{r:?}"
        );
    }
    // Chips of one line share a top and have the chip height (32 dp).
    assert!((chips[0].height - 32.0).abs() < 0.5, "{chips:?}");
    assert_eq!(chips[0].y, chips[1].y, "{chips:?}");
    assert!(chips[0].x + chips[0].width <= chips[1].x, "{chips:?}");
    Ok(())
}
