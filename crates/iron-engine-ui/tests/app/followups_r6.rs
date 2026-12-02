// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
//! Follow-up tests.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::{
    core::widget::RenderOutput,
    layout::LayoutEngine,
    prelude::*,
    text::{layout::TextLayout, GlyphAtlas},
};
use std::collections::HashMap;

#[test]
fn wide_parent_does_not_undermeasure_capped_error_field() {
    let mut field = Md3TextField::new("Email required")
        .with_required(true)
        .with_value("email-invalido");
    field.validate_email();
    let id = field.id();
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(field));
    let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        HashMap::new(),
    );
    render_widget_tree(
        &mut root,
        &mut LayoutEngine::new(),
        &CssContext::new(1000.0, 800.0),
        &ThemeManager::default(),
        1000.0,
        800.0,
        &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
    );
    let r = boxes[&id];
    assert_eq!(r.width, 320.0);
    // Supporting text is body-small (12), like the label: skip the label.
    let lines: Vec<_> = t
        .iter()
        .filter(|c| c.size_pt == 12 && c.text != "Email required")
        .collect();
    assert!(lines.len() > 1, "fixture must reproduce wrapping");
    for line in lines {
        assert!(
            line.baseline_y + 4.0 <= r.y + r.height,
            "support clipped: {r:?}, baseline {}",
            line.baseline_y
        );
        assert!(TextLayout::shape(&line.text, 12).width <= r.width - 32.0);
    }
}

fn alpha(atlas: &GlyphAtlas, glyph: iron_engine_ui::text::CachedGlyph, x: u32, y: u32) -> u8 {
    let px = (glyph.uv_bounds[0] * atlas.width as f32).round() as u32;
    let py = (glyph.uv_bounds[1] * atlas.height as f32).round() as u32;
    atlas.pixels[((py + y) * atlas.width + px + x) as usize]
}

#[test]
fn svg_closed_contours_fill_and_preserve_holes() -> Result<(), String> {
    let mut atlas = GlyphAtlas::new(512);
    for size in [24, 48, 96] {
        let square = atlas
            .get_or_rasterize_icon("M2 2H22V22H2Z", size)
            .ok_or("square")?;
        assert_eq!(
            alpha(&atlas, square, size / 2, size / 2),
            255,
            "interior must be filled"
        );
        let hole = atlas
            .get_or_rasterize_icon("M2 2H22V22H2Z M8 8V16H16V8Z", size)
            .ok_or("hole")?;
        assert_eq!(
            alpha(&atlas, hole, size / 2, size / 2),
            0,
            "opposite winding must cut a hole"
        );
        assert_eq!(alpha(&atlas, hole, size / 6, size / 2), 255);
    }
    Ok(())
}

#[test]
fn svg_arcs_fill_smoothly_and_invalid_paths_are_rejected() -> Result<(), String> {
    let mut atlas = GlyphAtlas::new(512);
    let circle = atlas
        .get_or_rasterize_icon("M12 2 A10 10 0 1 1 12 22 A10 10 0 1 1 12 2Z", 24)
        .ok_or("circle")?;
    assert_eq!(alpha(&atlas, circle, 12, 12), 255);
    assert_eq!(alpha(&atlas, circle, 0, 0), 0);
    let cached = atlas
        .get_or_rasterize_icon("M12 2 A10 10 0 1 1 12 22 A10 10 0 1 1 12 2Z", 24)
        .ok_or("cache")?;
    assert_eq!(circle.uv_bounds, cached.uv_bounds);
    assert!(atlas.get_or_rasterize_icon("M2 2 Lbroken", 24).is_none());
    assert!(atlas
        .get_or_rasterize_icon("M2 2H22V22H2Z", u32::MAX)
        .is_none());
    Ok(())
}

#[test]
fn select_indicator_uses_vector_not_font_fallback() {
    let s = Md3Select::new("Edition", ["2024", "2021"]);
    let r = LayoutRect::new(0.0, 0.0, 320.0, 56.0);
    let mut commands = Vec::new();
    s.render_text(r, r, &ThemeManager::default(), &mut commands);
    assert!(commands
        .iter()
        .any(|c| c.icon_path.is_some() || c.material_symbol.is_some()));
    assert!(!commands
        .iter()
        .any(|c| c.text.contains('▾') || c.text.contains('▴')));
}

#[test]
fn public_text_wraps_ellipsizes_and_releases_signal_subscription() {
    let signal = Signal::new("Texto longo com acentos: ação e café".to_owned());
    let mut text = Md3Text::from_signal(signal)
        .with_font_size(16, 24.0)
        .with_overflow(TextOverflow::Ellipsis);
    assert_eq!(signal.listener_count(), 1);
    let r = LayoutRect::new(0.0, 0.0, 120.0, 24.0);
    let mut commands = Vec::new();
    text.render_text(r, r, &ThemeManager::default(), &mut commands);
    assert!(commands[0].text.ends_with('…'));
    assert!(TextLayout::shape(&commands[0].text, 16).width <= r.width);
    signal.set("New text".into());
    assert!(text.tick(0.0));
    assert!(!text.tick(0.0));
    assert_eq!(
        text.accessibility_node(r).and_then(|n| n.label),
        Some("New text".into())
    );
    drop(text);
    assert_eq!(signal.listener_count(), 0);
    let text = Md3Text::new("line one\nline two").with_align(TextAlign::End);
    commands.clear();
    let r = LayoutRect::new(0.0, 0.0, 200.0, 48.0);
    text.render_text(r, r, &ThemeManager::default(), &mut commands);
    assert_eq!(commands.len(), 2);
    for c in commands {
        assert!((c.x + TextLayout::shape(&c.text, c.size_pt).width - 200.0).abs() < 0.01);
    }
}
