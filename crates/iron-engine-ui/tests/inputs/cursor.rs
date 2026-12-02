//! The mouse cursor follows the widget under the pointer.
//!
//! Defaults (the user's decision): the hand on links and clickable chips,
//! the arrow on buttons, the text cursor on text fields, the resize arrows
//! on split dividers; a disabled widget keeps its parent's cursor unless the
//! app opts in to "not allowed"; containers pass their cursor down like CSS.

use crate::support::*;

use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::cursor::{resolve_cursor, CursorIcon};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Chip, Md3SplitPane, SplitPaneAxis};

const W: f32 = 640.0;
const H: f32 = 480.0;

fn center(frame: &Frame, id: WidgetId) -> Result<LogicalPoint, String> {
    let r = frame
        .boxes
        .get(&id)
        .ok_or_else(|| format!("no box for {id:?}"))?;
    Ok(LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5))
}

/// The cursor the interaction manager resolves with the pointer at `at`.
fn hover(
    im: &mut InteractionManager,
    root: &mut Box<dyn Widget>,
    frame: &Frame,
    at: LogicalPoint,
) -> CursorIcon {
    im.on_cursor_moved(at, &frame.hits, root, &frame.boxes);
    im.cursor_icon()
}

#[test]
fn a_link_shows_the_hand_and_the_text_around_it_the_text_cursor() -> Result<(), String> {
    let rich = Md3RichText::new(RichText::from_blocks([RichBlock::paragraph([
        RichSpan::new("Leia "),
        RichSpan::new("o manual completo").link("https://exemplo.com/"),
        RichSpan::new(" antes de instalar"),
    ])]));
    let id = rich.id();
    let mut column = FlexContainer::col().with_child(rich);
    column.style.width = CssValue::Percent(100.0);
    let mut root: Box<dyn Widget> = Box::new(column);
    let frame = Frame::draw(&mut root, W, H);
    let rect = *frame.boxes.get(&id).ok_or("no box")?;
    // Scan the paragraph: some points are over the link, others over text.
    let (mut link, mut text) = (None, None);
    for row in 0..((rect.height / 2.0) as i32) {
        for col in 0..((rect.width / 2.0) as i32) {
            let p = LogicalPoint::new(rect.x + col as f32 * 2.0, rect.y + row as f32 * 2.0);
            match resolve_cursor(root.as_ref(), id, p, &frame.boxes, None) {
                CursorIcon::Pointer => link = link.or(Some(p)),
                CursorIcon::Text => text = text.or(Some(p)),
                _ => {}
            }
        }
    }
    let link = link.ok_or("no point of the paragraph shows the hand")?;
    assert!(text.is_some(), "selectable text shows the text cursor");
    let mut im = InteractionManager::new();
    assert_eq!(im.cursor_icon(), CursorIcon::Default);
    assert_eq!(hover(&mut im, &mut root, &frame, link), CursorIcon::Pointer);
    // Leaving the window gives the cursor back to the system.
    im.on_cursor_left(&mut root, &frame.boxes);
    assert_eq!(im.cursor_icon(), CursorIcon::Default);
    Ok(())
}

#[test]
fn buttons_show_the_arrow_chips_the_hand_and_fields_the_text_cursor() -> Result<(), String> {
    let button = Md3Button::new("Salvar", ButtonVariant::Filled);
    let chip = Md3Chip::assist("Filtrar");
    let field = Md3TextField::new("Nome");
    let (b, c, f) = (button.id, chip.id, field.id());
    // Even inside a container that shows the hand, the button keeps the
    // arrow (its own default, like a native button).
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_cursor(CursorIcon::Pointer)
            .with_child(button)
            .with_child(chip)
            .with_child(field),
    );
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    assert_eq!(
        hover(&mut im, &mut root, &frame, center(&frame, b)?),
        CursorIcon::Default
    );
    assert_eq!(
        hover(&mut im, &mut root, &frame, center(&frame, c)?),
        CursorIcon::Pointer
    );
    assert_eq!(
        hover(&mut im, &mut root, &frame, center(&frame, f)?),
        CursorIcon::Text
    );
    Ok(())
}

#[test]
fn split_dividers_show_the_resize_arrows_while_hovered_and_dragged() -> Result<(), String> {
    for (axis, arrows) in [
        (SplitPaneAxis::Horizontal, CursorIcon::ColResize),
        (SplitPaneAxis::Vertical, CursorIcon::RowResize),
    ] {
        let panes: Vec<Box<dyn Widget>> =
            vec![Box::new(Md3Text::new("A")), Box::new(Md3Text::new("B"))];
        let split = Md3SplitPane::new("Panels", axis, panes);
        let id = split.id();
        let mut root: Box<dyn Widget> = Box::new(split);
        let frame = Frame::draw(&mut root, W, H);
        let hit = frame
            .hits
            .iter()
            .find(|h| h.id == id)
            .ok_or("the divider has no hit box")?;
        let on_divider = LogicalPoint::new(
            hit.rect.x + hit.rect.width * 0.5,
            hit.rect.y + hit.rect.height * 0.5,
        );
        let mut im = InteractionManager::new();
        assert_eq!(
            hover(&mut im, &mut root, &frame, on_divider),
            arrows,
            "{axis:?}"
        );
        // Over a pane the arrow is back.
        let pane = LogicalPoint::new(8.0, 8.0);
        assert_eq!(hover(&mut im, &mut root, &frame, pane), CursorIcon::Default);
        // Dragging keeps the arrows even when the pointer leaves the divider.
        hover(&mut im, &mut root, &frame, on_divider);
        im.on_pointer_down(on_divider, 0, &frame.hits, &mut root, &frame.boxes);
        let away = LogicalPoint::new(on_divider.x + 30.0, on_divider.y + 30.0);
        assert_eq!(hover(&mut im, &mut root, &frame, away), arrows, "dragging");
        im.on_pointer_up(pane, 0, &frame.hits, &mut root, &frame.boxes);
        assert_eq!(
            im.cursor_icon(),
            CursorIcon::Default,
            "released over a pane"
        );
    }
    Ok(())
}

#[test]
fn a_disabled_clickable_widget_keeps_the_parents_cursor_unless_opted_in() -> Result<(), String> {
    let chip = Md3Chip::assist("Enviar").with_disabled(true);
    let strict = Md3Chip::assist("Apagar")
        .with_disabled(true)
        .with_disabled_cursor(CursorIcon::NotAllowed);
    let (c, s) = (chip.id, strict.id);
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col().with_child(chip).with_child(
            FlexContainer::col()
                .with_cursor(CursorIcon::Help)
                .with_child(strict),
        ),
    );
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    // No hand on a disabled chip: the parent (nothing) shows the arrow.
    assert_eq!(
        hover(&mut im, &mut root, &frame, center(&frame, c)?),
        CursorIcon::Default
    );
    // Per widget opt-in.
    assert_eq!(
        hover(&mut im, &mut root, &frame, center(&frame, s)?),
        CursorIcon::NotAllowed
    );
    // Window-wide opt-in.
    im.set_disabled_cursor(Some(CursorIcon::NotAllowed));
    assert_eq!(
        hover(&mut im, &mut root, &frame, center(&frame, c)?),
        CursorIcon::NotAllowed
    );
    Ok(())
}

#[test]
fn a_container_cursor_reaches_descendants_and_its_empty_area() -> Result<(), String> {
    let label = Md3Text::new("Arraste aqui");
    let field = Md3TextField::new("Busca");
    let (l, f) = (label.id(), field.id());
    let area = FlexContainer::new(FlexDivStyle {
        width: CssValue::Dp(300.0),
        height: CssValue::Dp(300.0),
        ..FlexDivStyle::col()
    })
    .with_cursor(CursorIcon::Grab)
    .with_child(label)
    .with_child(field);
    let area_id = area.id();
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(area));
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    assert_eq!(
        hover(&mut im, &mut root, &frame, center(&frame, l)?),
        CursorIcon::Grab
    );
    // A descendant with its own cursor wins.
    assert_eq!(
        hover(&mut im, &mut root, &frame, center(&frame, f)?),
        CursorIcon::Text
    );
    let r = *frame.boxes.get(&area_id).ok_or("no box")?;
    let empty = LogicalPoint::new(r.x + r.width - 4.0, r.y + r.height - 4.0);
    assert_eq!(hover(&mut im, &mut root, &frame, empty), CursorIcon::Grab);
    // Outside the container: the arrow.
    let outside = LogicalPoint::new(r.x + r.width + 40.0, r.y + 10.0);
    assert_eq!(
        hover(&mut im, &mut root, &frame, outside),
        CursorIcon::Default
    );
    Ok(())
}

#[test]
fn the_host_window_cursor_follows_the_pointer() -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    use iron_engine_ui::time::Instant;
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;
    let chip = Md3Chip::assist("Abrir");
    let field = Md3TextField::new("Nome");
    let (c, f) = (chip.id, field.id());
    let mut app = WinitApp::new("cursor", 400, 300)
        .with_root(FlexContainer::col().with_child(chip).with_child(field));
    let now = Instant::now();
    for i in 1..=2 {
        app.step_frame_with_now(now + Duration::from_millis(16 * i));
        assert!(app.build_main_scene(400, 300));
    }
    let at = |app: &WinitApp, id: WidgetId| -> Result<LogicalPoint, String> {
        let r = app.widget_rect(id).ok_or("no rect")?;
        Ok(LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5))
    };
    assert_eq!(app.cursor_icon(), CursorIcon::Default);
    let p = at(&app, c)?;
    app.pointer_moved(p);
    assert_eq!(app.cursor_icon(), CursorIcon::Pointer);
    let p = at(&app, f)?;
    app.pointer_moved(p);
    assert_eq!(app.cursor_icon(), CursorIcon::Text);
    app.pointer_left();
    assert_eq!(app.cursor_icon(), CursorIcon::Default);
    Ok(())
}
