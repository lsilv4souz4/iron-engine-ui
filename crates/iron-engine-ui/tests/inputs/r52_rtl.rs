//! The text field, the select and the text mirror in a right-to-left
//! layout, and their left-to-right drawing is the one they had before.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::support::*;
use iron_engine_ui::core::theme::TextDirection;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

const W: f32 = 360.0;

fn layout_dir(w: &mut dyn Widget, direction: TextDirection) -> LayoutRect {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(W, 600.0).with_direction(direction);
    let node = w.layout(&mut engine, &ctx);
    engine.compute_layout(node, W, 600.0).expect("layout");
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .expect("rect")
}

fn focus(w: &mut dyn Widget, rect: LayoutRect) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
}

fn x_of(text: &[TextDrawCommand], pick: impl Fn(&TextDrawCommand) -> bool) -> f32 {
    text.iter().find(|c| pick(c)).map(|c| c.x).expect("drawn")
}

fn field() -> Md3TextField {
    Md3TextField::new("R52 Nome")
        .with_leading_icon(Md3IconPaths::SEARCH)
        .with_trailing_action(TrailingAction::Clear)
        .with_value("abc".to_string())
}

/// The scenes whose left-to-right drawing must not change.
fn ltr_scenes() -> Vec<Box<dyn Widget>> {
    let mut focused = field()
        .with_prefix("R$")
        .with_suffix("kg")
        .with_max_length(12)
        .with_supporting_text("R52 apoio");
    let probe = LayoutRect::new(0.0, 0.0, W, 120.0);
    focus(&mut focused, probe);
    focused.set_selection_anchor(Some(1));
    let mut filled = Md3TextField::filled("R52 Cidade").with_placeholder("R52 digite");
    focus(&mut filled, probe);
    let mut select = Md3Select::new("R52 Cor", ["Azul", "Verde"]);
    // Opened before the choice: no keyboard highlight, as the scene was
    // recorded.
    select.set_open(true);
    assert!(select.set_selected_index(Some(1)).is_ok());
    vec![
        Box::new(field()),
        Box::new(focused),
        Box::new(filled),
        Box::new(Md3TextField::new("R52 Vazio").with_placeholder("R52 dica")),
        Box::new(select),
        Box::new(Md3Text::new("R52 texto").with_italic(true)),
        Box::new(Md3Text::new("R52 texto").with_align(TextAlign::End)),
    ]
}

/// FNV-1a of the draw commands of every scene, laid out left to right.
fn ltr_digest() -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for mut scene in ltr_scenes() {
        let rect = layout_dir(scene.as_mut(), TextDirection::Ltr);
        let (prims, text) = paint(scene.as_ref(), rect);
        // An effect added later and left empty draws nothing.
        let bytes = format!("{rect:?}{prims:?}{text:?}").replace(", ink: None", "");
        for byte in bytes.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// Recorded with the code before the mirroring (every scene of `ltr_scenes`).
/// Recorded again when the outlined field's label took
/// `on-surface-variant` instead of the outline colour (the only change).
/// Recorded again when the open select's list moved to the overlay layer
/// (the scene's select now draws only its header).
const LTR_DIGEST: u64 = 0x15c1_0313_56f4_5c0c;

#[test]
#[ignore = "prints the digest of the LTR scenes (to record LTR_DIGEST)"]
fn print_ltr_digest() {
    println!("LTR_DIGEST = {:#x}", ltr_digest());
}

#[test]
// The digest was recorded with the embedded fonts: without them the text
// measures differently (the facade without default features).
#[cfg_attr(
    not(all(feature = "font-geist", feature = "font-roboto")),
    ignore = "the digest is of the embedded fonts"
)]
fn the_ltr_drawing_is_the_one_from_before_the_mirror() {
    assert_eq!(ltr_digest(), LTR_DIGEST, "LTR draw commands changed");
}

/// Where the text field draws its leading icon, value and trailing action.
fn field_xs(direction: TextDirection) -> (f32, f32, f32, LayoutRect) {
    let mut f = field();
    let rect = layout_dir(&mut f, direction);
    let (_, text) = paint(&f, rect);
    let icon = x_of(&text, |c| c.icon_path == Some(Md3IconPaths::SEARCH));
    let value = x_of(&text, |c| c.text.as_str() == "abc");
    let clear = x_of(&text, |c| c.icon_path == Some(Md3IconPaths::CLOSE));
    (icon, value, clear, rect)
}

#[test]
fn the_text_field_mirrors_its_icons_and_value_in_rtl() {
    let (icon, value, clear, _) = field_xs(TextDirection::Ltr);
    assert!(icon < value && value < clear, "LTR: {icon} {value} {clear}");
    let (icon, value, clear, rect) = field_xs(TextDirection::Rtl);
    assert!(
        icon > value,
        "RTL: the leading icon ({icon}) is right of the text ({value})"
    );
    assert!(
        clear < value,
        "RTL: the trailing action ({clear}) is left of the text"
    );
    assert!(icon > rect.width * 0.5 && clear < rect.width * 0.5);
}

#[test]
fn rtl_hit_testing_ime_and_paint_agree() {
    let mut f = field();
    let rect = layout_dir(&mut f, TextDirection::Rtl);
    focus(&mut f, rect);
    f.set_cursor_pos(3);
    let (prims, text) = paint(&f, rect);
    // The caret (2 dp wide) is where the IME area is, at the value's end.
    let ime = f.ime_caret_area(rect).expect("focused");
    assert!(
        prims
            .iter()
            .any(|p| p.bounds[2] == 2.0 && (p.bounds[0] - ime.x).abs() < 0.01),
        "the caret is drawn at the IME area {ime:?}"
    );
    let value = text
        .iter()
        .find(|c| c.text.as_str() == "abc")
        .expect("value");
    assert!(ime.x > value.x, "the caret after the value");
    // A press just left of the value puts the caret at its start.
    let center = f.body_rect(rect).y + f.body_rect(rect).height * 0.5;
    f.handle_event(&DomEvent::pointer_down(value.x + 1.0, center, 0), rect);
    assert_eq!(f.cursor_pos(), 0, "a press at the value's left edge");
    // The trailing action, at the left, takes a click and clears.
    let trailing = f.trailing_rect(rect);
    assert!(trailing.x < rect.width * 0.5, "{trailing:?}");
    let (x, y) = (
        trailing.x + trailing.width * 0.5,
        trailing.y + trailing.height * 0.5,
    );
    f.handle_event(&DomEvent::click(x, y), rect);
    assert!(f.value().is_empty(), "the clear action at the left cleared");
}

#[test]
fn the_select_arrow_and_texts_mirror_in_rtl() {
    let xs = |direction| {
        let mut s = Md3Select::new("R52 Cor", ["Azul", "Verde"]);
        let rect = layout_dir(&mut s, direction);
        let (_, text) = paint(&s, rect);
        let arrow = x_of(&text, |c| {
            c.icon_path == Some(Md3IconPaths::ARROW_DROP_DOWN)
        });
        let header = x_of(&text, |c| c.text.as_str().starts_with("R52 Cor"));
        (arrow, header)
    };
    let (arrow, header) = xs(TextDirection::Ltr);
    assert!(arrow > header, "LTR: the arrow at the right");
    let (arrow, header) = xs(TextDirection::Rtl);
    assert!(
        arrow < header,
        "RTL: the arrow ({arrow}) left of the header ({header})"
    );
}

/// The x of the first text an `Md3Text` draws, laid out in `direction`.
fn text_x(mut text: Md3Text, direction: TextDirection) -> f32 {
    text.style.width = CssValue::Dp(W);
    let rect = layout_dir(&mut text, direction);
    let (_, drawn) = paint(&text, rect);
    drawn.first().map(|c| c.x).expect("drawn")
}

#[test]
fn the_css_text_path_follows_the_layout_direction_like_the_plain_one() {
    let plain = text_x(Md3Text::new("abc"), TextDirection::Rtl);
    let italic = text_x(Md3Text::new("abc").with_italic(true), TextDirection::Rtl);
    assert!(plain > W * 0.5, "the plain path starts at the right in RTL");
    assert!(italic > W * 0.5, "the CSS Text path too: {italic}");
    let end = text_x(
        Md3Text::new("abc")
            .with_italic(true)
            .with_align(TextAlign::End),
        TextDirection::Rtl,
    );
    assert!(end < W * 0.5, "End is the left edge in RTL: {end}");
    let ltr = text_x(Md3Text::new("abc").with_italic(true), TextDirection::Ltr);
    assert!(ltr < W * 0.5);
}

fn shift(code: u32) -> DomEvent {
    let mut event = key(code);
    event.modifiers.shift = true;
    event
}

#[test]
fn a_text_selection_survives_a_shorter_text() {
    let mut t = Md3Text::new("éa").with_selectable(true);
    let rect = layout_dir(&mut t, TextDirection::Ltr);
    focus(&mut t, rect);
    t.handle_event(&shift(RIGHT), rect);
    assert_eq!(t.selected_range(), Some(0..2), "\"é\" selected");
    t.set_text("x");
    t.handle_event(&shift(RIGHT), rect);
    assert_eq!(t.selected_text().as_deref(), Some("x"));
    t.handle_event(&shift(LEFT), rect);
    assert_eq!(t.selected_range(), None, "back to the anchor");
    // An offset that lands inside a char of the new text.
    t.handle_event(&shift(RIGHT), rect);
    t.set_text("é");
    t.handle_event(&shift(RIGHT), rect);
    assert_eq!(
        t.selected_text().as_deref(),
        Some("é"),
        "not stuck inside the char"
    );
}

#[test]
fn shift_arrows_move_visually_in_a_right_to_left_text() {
    let mut t = Md3Text::new("שלום").with_selectable(true);
    let rect = layout_dir(&mut t, TextDirection::Rtl);
    focus(&mut t, rect);
    t.handle_event(&shift(LEFT), rect);
    assert_eq!(t.selected_text().as_deref(), Some("ש"), "Left goes forward");
    t.handle_event(&shift(RIGHT), rect);
    assert_eq!(t.selected_range(), None, "Right goes back");
}
