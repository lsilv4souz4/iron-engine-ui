//! Three options of `Md3TextArea` an app composing a message box needs:
//! a maximum width the app chooses (or none), Enter that submits (Shift+Enter
//! breaks the line), and a trailing icon button like the text field's.
//! Without the options the area behaves as before. The single-line field
//! gets the same maximum-width option.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::TextDirection;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{EnterKey, Md3TextArea, Md3TextField};
use md3_icons::Md3IconPaths;

fn press(w: &mut dyn Widget, r: LayoutRect, chord: &str) -> Result<EventResponse, String> {
    Ok(w.handle_event(&KeyDsl::press(chord)?, r))
}

/// Two host frames: the wrap width is known after the first paint.
fn frame(w: &mut dyn Widget, width: f32) -> Result<LayoutRect, String> {
    let r = std_layout(w, width)?;
    let _ = paint(w, r);
    std_layout(w, width)
}

fn submitted(area: Md3TextArea) -> (Md3TextArea, Rc<RefCell<Vec<String>>>) {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = sent.clone();
    (
        area.with_on_submit(move |text| sink.borrow_mut().push(text.to_owned())),
        sent,
    )
}

// ---------------------------------------------------------------- width

#[test]
fn r81_max_width_is_480_by_default_and_follows_the_option() -> Result<(), String> {
    let mut default = Md3TextArea::new("Notas");
    assert_eq!(default.max_width(), Some(480.0));
    assert_eq!(frame(&mut default, 900.0)?.width, 480.0);

    let mut wide = Md3TextArea::new("Notas").with_max_width(Some(720.0));
    assert_eq!(wide.max_width(), Some(720.0));
    assert_eq!(frame(&mut wide, 900.0)?.width, 720.0);
    // Narrower than the limit: the room given.
    assert_eq!(frame(&mut wide, 300.0)?.width, 300.0);

    let mut free = Md3TextArea::new("Notas").with_max_width(None);
    assert_eq!(free.max_width(), None);
    assert_eq!(frame(&mut free, 900.0)?.width, 900.0);
    Ok(())
}

#[test]
fn r81_a_wider_area_wraps_at_its_own_width() -> Result<(), String> {
    let text = "palavra ".repeat(60);
    let mut default = Md3TextArea::new("Notas")
        .with_rows(1, None)
        .with_value(text.trim_end());
    let mut free = Md3TextArea::new("Notas")
        .with_rows(1, None)
        .with_max_width(None)
        .with_value(text.trim_end());
    let narrow = frame(&mut default, 960.0)?;
    let wide = frame(&mut free, 960.0)?;
    assert!(
        free.visual_line_count() < default.visual_line_count(),
        "{} rows at 960 dp, {} at 480 dp",
        free.visual_line_count(),
        default.visual_line_count()
    );
    assert!(wide.height < narrow.height, "fewer rows, lower area");
    Ok(())
}

// ---------------------------------------------------------------- Enter

#[test]
fn r81_enter_breaks_the_line_by_default() -> Result<(), String> {
    let (mut area, sent) = submitted(Md3TextArea::new("Mensagem"));
    assert_eq!(area.enter_key(), EnterKey::NewLine);
    let r = frame(&mut area, 320.0)?;
    focus(&mut area, r);
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("um"));
    press(&mut area, r, "Enter")?;
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("dois"));
    assert_eq!(area.text(), "um\ndois");
    assert!(sent.borrow().is_empty());
    press(&mut area, r, "Ctrl+Enter")?;
    assert_eq!(*sent.borrow(), vec!["um\ndois".to_owned()]);
    Ok(())
}

#[test]
fn r81_enter_submits_and_shift_enter_breaks_the_line() -> Result<(), String> {
    let (area, sent) = submitted(Md3TextArea::new("Mensagem"));
    let mut area = area.with_enter_key(EnterKey::Submit);
    assert_eq!(area.enter_key(), EnterKey::Submit);
    let r = frame(&mut area, 320.0)?;
    focus(&mut area, r);
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("um"));
    assert_eq!(press(&mut area, r, "Shift+Enter")?, EventResponse::Consumed);
    KeyDsl::send(&mut area, r, &KeyDsl::type_text("dois"));
    assert_eq!(area.text(), "um\ndois", "Shift+Enter breaks the line");
    assert!(sent.borrow().is_empty());

    assert_eq!(press(&mut area, r, "Enter")?, EventResponse::Consumed);
    assert_eq!(*sent.borrow(), vec!["um\ndois".to_owned()]);
    assert_eq!(
        area.text(),
        "um\ndois",
        "the app clears the text, not the area"
    );
    // Ctrl+Enter keeps submitting.
    press(&mut area, r, "Ctrl+Enter")?;
    assert_eq!(sent.borrow().len(), 2);
    Ok(())
}

#[test]
fn r81_enter_does_not_submit_a_composition_or_a_read_only_area() -> Result<(), String> {
    let (area, sent) = submitted(Md3TextArea::new("Mensagem"));
    let mut area = area.with_enter_key(EnterKey::Submit);
    let r = frame(&mut area, 320.0)?;
    focus(&mut area, r);
    // An input method is composing: Enter belongs to it.
    area.handle_event(
        &DomEvent::new(DomEventKind::ImePreedit("にほ".to_owned(), None)),
        r,
    );
    press(&mut area, r, "Enter")?;
    assert!(sent.borrow().is_empty(), "Enter during a composition");

    // Read only: Shift+Enter changes nothing; Enter still submits what is
    // there (as Ctrl+Enter always did).
    let (area, sent) = submitted(Md3TextArea::new("Mensagem").with_value("fixo"));
    let mut area = area.with_enter_key(EnterKey::Submit).with_readonly(true);
    let r = frame(&mut area, 320.0)?;
    focus(&mut area, r);
    press(&mut area, r, "Shift+Enter")?;
    assert_eq!(area.text(), "fixo");
    press(&mut area, r, "Enter")?;
    assert_eq!(*sent.borrow(), vec!["fixo".to_owned()]);
    Ok(())
}

// ------------------------------------------------------- trailing icon

fn with_button(area: Md3TextArea) -> (Md3TextArea, Rc<std::cell::Cell<u32>>) {
    let (clicks, sink) = counter();
    (
        area.with_trailing_icon(Md3IconPaths::SEARCH, "Anexar imagem", move || {
            sink.set(sink.get() + 1)
        }),
        clicks,
    )
}

fn icons(w: &dyn Widget, r: LayoutRect) -> Vec<TextDrawCommand> {
    paint(w, r)
        .1
        .into_iter()
        .filter(|c| c.icon_path == Some(Md3IconPaths::SEARCH))
        .collect()
}

#[test]
fn r81_trailing_icon_is_painted_clicked_and_exposed() -> Result<(), String> {
    let plain = Md3TextArea::new("Mensagem");
    assert!(plain.trailing_icon().is_none());
    let (mut area, clicks) = with_button(Md3TextArea::new("Mensagem").with_rows(3, Some(6)));
    assert_eq!(area.trailing_icon(), Some(Md3IconPaths::SEARCH));
    let r = frame(&mut area, 320.0)?;

    // A 48 dp target at the bottom end of the body, with the icon inside.
    let target = area.trailing_rect(r);
    let body = area.body_rect(r);
    assert_eq!((target.width, target.height), (48.0, 48.0));
    assert!((target.x + target.width - (body.x + body.width)).abs() < 0.01);
    assert!((body.y + body.height - (target.y + target.height) - 4.0).abs() < 0.01);
    let drawn = icons(&area, r);
    assert_eq!(drawn.len(), 1, "one icon");
    let icon = drawn.first().ok_or("icon")?;
    assert!(icon.x >= target.x && icon.x + 24.0 <= target.x + target.width);

    // A click runs the callback, focuses the area and leaves the text alone.
    let (x, y) = center(target);
    assert_eq!(click(&mut area, r, x, y), EventResponse::Consumed);
    assert_eq!(clicks.get(), 1);
    assert!(area.is_focused());
    assert_eq!(area.text(), "");

    // Assistive technology: a virtual button with the label; activating it
    // runs the callback.
    let q = A11yQuery::of_widget(&area, r);
    let button = q.by_label("Anexar imagem").ok_or("virtual button")?;
    assert_eq!(button.role, AccessibilityRole::Button);
    q.assert_tree_valid()?;
    area.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target: area.trailing_action_id(),
            activate: true,
        }),
        r,
    );
    assert_eq!(clicks.get(), 2);
    assert!(area.activate_trailing());
    assert_eq!(clicks.get(), 3);

    // Disabled: neither the click nor the activation runs it.
    let (mut off, clicks) = with_button(Md3TextArea::new("Mensagem").with_disabled(true));
    let r = frame(&mut off, 320.0)?;
    let (x, y) = center(off.trailing_rect(r));
    click(&mut off, r, x, y);
    assert!(!off.activate_trailing());
    assert_eq!(clicks.get(), 0);
    Ok(())
}

#[test]
fn r81_text_never_runs_under_the_trailing_icon() -> Result<(), String> {
    let text = "palavra ".repeat(40);
    let mut plain = Md3TextArea::new("Mensagem")
        .with_rows(1, None)
        .with_value(text.trim_end());
    let (mut area, _) = with_button(
        Md3TextArea::new("Mensagem")
            .with_rows(1, None)
            .with_value(text.trim_end()),
    );
    let r_plain = frame(&mut plain, 320.0)?;
    let r = frame(&mut area, 320.0)?;
    // 36 dp narrower: the text wraps sooner and the area gets taller.
    assert_eq!(plain.viewport_rect(r_plain).width, 320.0 - 32.0);
    assert_eq!(area.viewport_rect(r).width, 320.0 - 16.0 - 52.0);
    assert!(area.visual_line_count() > plain.visual_line_count());
    assert!(r.height > r_plain.height);
    let viewport = area.viewport_rect(r);
    assert!(viewport.x + viewport.width <= area.trailing_rect(r).x + 0.01);
    // The button stays at the bottom end while the area grows.
    let target = area.trailing_rect(r);
    let body = area.body_rect(r);
    assert!((body.y + body.height - (target.y + target.height) - 4.0).abs() < 0.01);
    Ok(())
}

#[test]
fn r81_trailing_icon_sits_at_the_left_in_right_to_left() -> Result<(), String> {
    let (mut area, clicks) = with_button(Md3TextArea::new("Mensagem"));
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(320.0, 600.0).with_direction(TextDirection::Rtl);
    let node = area.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, 320.0, 600.0)
        .map_err(|e| e.to_string())?;
    let r = engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or("rect")?;
    let target = area.trailing_rect(r);
    assert!((target.x - r.x).abs() < 0.01, "{target:?}");
    let viewport = area.viewport_rect(r);
    assert!(viewport.x >= target.x + target.width - 0.01);
    assert!((viewport.x + viewport.width - (r.x + r.width - 16.0)).abs() < 0.01);
    let (x, y) = center(target);
    click(&mut area, r, x, y);
    assert_eq!(clicks.get(), 1);
    Ok(())
}

// ------------------------------------------------- single-line field

#[test]
fn r81_text_field_max_width_is_320_by_default_and_follows_the_option() -> Result<(), String> {
    let mut default = Md3TextField::new("Nome");
    assert_eq!(default.max_width(), Some(320.0));
    assert_eq!(std_layout(&mut default, 900.0)?.width, 320.0);

    let mut wide = Md3TextField::new("Nome").with_max_width(Some(560.0));
    assert_eq!(wide.max_width(), Some(560.0));
    assert_eq!(std_layout(&mut wide, 900.0)?.width, 560.0);
    assert_eq!(std_layout(&mut wide, 300.0)?.width, 300.0);

    let mut free = Md3TextField::filled("Nome").with_max_width(None);
    assert_eq!(free.max_width(), None);
    assert_eq!(std_layout(&mut free, 900.0)?.width, 900.0);
    // The trailing action follows the real width.
    let mut free = free.with_trailing_icon(Md3IconPaths::SEARCH, "Buscar", || {});
    let r = std_layout(&mut free, 900.0)?;
    let target = free.trailing_rect(r);
    assert!((target.x + target.width - (r.x + r.width)).abs() < 0.01);

    // Not a positive number: no limit.
    let odd = Md3TextField::new("Nome").with_max_width(Some(f32::NAN));
    assert_eq!(odd.max_width(), None);
    Ok(())
}
