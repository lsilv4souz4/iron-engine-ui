//! `TextFieldVariant::Plain`: no outline, no fill and no indicator; the
//! label is the hint of the empty field; the focus ring stays.

use iron_controls::inputs::{Md3TextField, TextFieldVariant};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FocusRing, TextDrawCommand, Widget};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::paint_all;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 240.0, 56.0)
}

/// A primitive that frames or fills the field: as wide as the body.
fn frames(instances: &[GpuPrimitiveInstance]) -> usize {
    instances
        .iter()
        .filter(|i| i.bounds[2] >= rect().width - 0.5 || i.border_width() > 0.0)
        .count()
}

fn texts(field: &Md3TextField) -> Vec<String> {
    let mut out: Vec<TextDrawCommand> = Vec::new();
    field.render_text(rect(), rect(), &ThemeManager::default(), &mut out);
    out.iter().map(|c| c.text.to_string()).collect()
}

#[test]
fn outlined_and_filled_still_paint_a_frame() {
    for variant in [TextFieldVariant::Outlined, TextFieldVariant::Filled] {
        let field = Md3TextField::new("Name").with_variant(variant);
        let scene = paint_all(&field, rect(), &ThemeManager::default());
        assert!(frames(&scene) > 0, "{variant:?} paints its shape");
    }
}

#[test]
fn plain_paints_no_outline_nor_fill_with_and_without_focus() {
    let theme = ThemeManager::default();
    let mut field = Md3TextField::new("Name").with_variant(TextFieldVariant::Plain);
    assert_eq!(frames(&paint_all(&field, rect(), &theme)), 0);
    let mut shape = Vec::new();
    field.paint_shape(rect(), None, rect(), &theme, &mut shape);
    assert!(shape.is_empty(), "paint_shape pushes nothing");
    field.set_focused(true);
    for _ in 0..40 {
        field.tick(0.05);
    }
    assert_eq!(frames(&paint_all(&field, rect(), &theme)), 0);
    shape.clear();
    field.paint_shape(rect(), None, rect(), &theme, &mut shape);
    assert!(shape.is_empty(), "no indicator when focused either");
}

#[test]
fn plain_keeps_the_theme_focus_ring() {
    let theme = ThemeManager::default();
    let field = Md3TextField::new("Name").with_variant(TextFieldVariant::Plain);
    assert!(matches!(
        field.focus_ring(rect(), &theme),
        FocusRing::Shape { .. }
    ));
    // The outlined field paints its own; Plain relies on the central one.
    let outlined = Md3TextField::new("Name");
    assert_eq!(outlined.focus_ring(rect(), &theme), FocusRing::Own);
}

#[test]
fn plain_label_is_the_hint_while_empty() {
    let mut field = Md3TextField::new("Ask anything").with_variant(TextFieldVariant::Plain);
    assert_eq!(texts(&field), ["Ask anything"]);
    field.set_focused(true);
    for _ in 0..40 {
        field.tick(0.05);
    }
    assert_eq!(texts(&field), ["Ask anything"], "the hint does not float");
    let typed = Md3TextField::new("Ask anything")
        .with_variant(TextFieldVariant::Plain)
        .with_value("hi");
    assert_eq!(texts(&typed), ["hi"]);
}

#[test]
fn plain_placeholder_wins_over_the_label_as_hint() {
    let field = Md3TextField::new("Ask")
        .with_placeholder("Type here")
        .with_variant(TextFieldVariant::Plain);
    assert_eq!(texts(&field), ["Type here"]);
}
