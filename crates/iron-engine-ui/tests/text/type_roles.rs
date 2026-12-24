//! The weight of each style of the M3 type scale reaches the
//! `wght` axis (text command → shaping → raster), and widgets choose text
//! by role (`TypeRole`) via `UiMetrics::type_style`.
//!
//! Without the embedded fonts (`--no-default-features`) the raster tests
//! return early.

use crate::support;
use support::*;

use iron_engine_ui::prelude::*;
use iron_engine_ui::text::font_system::{builtin_families, EmbeddedFamily};
use iron_engine_ui::text::layout::TextLayout;
use iron_engine_ui::text::GlyphAtlas;
use md3_design::tokens::TypographyScale;

fn geist() -> bool {
    builtin_families().contains(&EmbeddedFamily::Geist)
}

#[test]
fn roles_resolve_size_weight_and_line_height_from_the_type_scale(
) -> Result<(), Box<dyn std::error::Error>> {
    let m = UiMetrics::default();
    let title = m.type_style(TypeRole::TitleMedium);
    assert_eq!(
        (title.size, title.weight, title.line_height),
        (16, 500, 24.0)
    );
    let body = m.type_style(TypeRole::BodyLarge);
    assert_eq!((body.size, body.weight, body.line_height), (16, 400, 24.0));
    let display = m.type_style(TypeRole::DisplayLarge);
    assert_eq!((display.size, display.line_height), (57, 64.0));
    assert!((m.type_style(TypeRole::LabelLarge).tracking_em - 0.1 / 14.0).abs() < 1e-6);

    // Sizes and line heights follow the text scale; weights do not.
    let big = UiMetrics::new(1.5, UiDensity::Compact)?;
    for role in TypeRole::ALL {
        let (a, b) = (m.type_style(role), big.type_style(role));
        assert_eq!(b.size, (a.size as f32 * 1.5).round() as u32, "{role:?}");
        assert!(
            (b.line_height - a.line_height * 1.5).abs() < 1e-3,
            "{role:?}"
        );
        assert_eq!(a.weight, b.weight, "{role:?}");
    }

    // The theme's type scale is what the widgets see.
    let theme = ThemeManager::from_config(
        DesignConfig::default().with_typography(TypographyScale::default().emphasized()),
    )?;
    let emphasized = theme.ui_metrics().type_style(TypeRole::BodyLarge);
    assert_eq!(emphasized.weight, 500);
    Ok(())
}

#[test]
fn draw_commands_carry_the_canonical_style_weight() {
    let m = UiMetrics::default();
    let clip = [0.0, 0.0, 100.0, 100.0];
    let label = TextDrawCommand::styled(
        "OK",
        0.0,
        10.0,
        &m.type_style(TypeRole::LabelLarge),
        [1.0; 4],
        clip,
    );
    assert_eq!((label.size_pt, label.weight), (14, 500));
    // Regular is the same axis value as "no style": stored as 0.
    let body = TextDrawCommand::styled(
        "x",
        0.0,
        0.0,
        &m.type_style(TypeRole::BodyLarge),
        [1.0; 4],
        clip,
    );
    assert_eq!(
        body,
        TextDrawCommand::text("x", 0.0, 0.0, 16, [1.0; 4], clip)
    );
    assert_eq!(
        TextDrawCommand::text("x", 0.0, 0.0, 16, [1.0; 4], clip)
            .with_weight(1200)
            .weight,
        900
    );
    // Icons and symbols never carry a weight.
    assert_eq!(
        TextDrawCommand::icon("M0 0", 0.0, 0.0, 24, [1.0; 4], clip).weight,
        0
    );
}

#[test]
fn style_weight_reaches_the_raster() -> Result<(), String> {
    if !geist() {
        eprintln!("SKIPPED (no Geist font): the weight in the raster needs it");
        return Ok(());
    }
    let settings = FontSettings::default();
    let mut atlas = GlyphAtlas::new(1024);
    atlas.set_font_settings(&settings);
    let m = UiMetrics::default();
    let (title, body) = (
        m.type_style(TypeRole::TitleMedium),
        m.type_style(TypeRole::BodyLarge),
    );
    assert_eq!(title.size, body.size);
    let heavy = atlas.shape_text_weighted("H", title.size, title.weight);
    let regular = atlas.shape_text_weighted("H", body.size, body.weight);
    let (h, r) = (
        heavy.first().ok_or("glyph")?,
        regular.first().ok_or("glyph")?,
    );
    let wh = h.font.axis_value(b"wght").ok_or("wght")?;
    let wr = r.font.axis_value(b"wght").ok_or("wght")?;
    let size = title.size as f32;
    assert!((wh - settings.weight_for(500, size)).abs() < 1.0, "{wh}");
    assert!((wr - settings.weight_at(size)).abs() < 1.0, "{wr}");
    assert!(wh > wr + 90.0, "{wh} vs {wr}");

    let ink = |atlas: &mut GlyphAtlas, glyph| -> Result<f32, String> {
        let cached = atlas
            .get_or_rasterize_shaped_px(glyph, 40.0)
            .ok_or("raster")?;
        let [u0, v0, u1, v1] = cached.uv_bounds;
        let (w, h) = (atlas.width as f32, atlas.height as f32);
        let mut sum = 0.0;
        for y in (v0 * h) as usize..(v1 * h) as usize {
            for x in (u0 * w) as usize..(u1 * w) as usize {
                sum += f32::from(atlas.pixels[y * atlas.width as usize + x]);
            }
        }
        Ok(sum)
    };
    let (ih, ir) = (ink(&mut atlas, h)?, ink(&mut atlas, r)?);
    assert!(ih > ir * 1.05, "ink {ir} vs {ih}");

    // The theme base weight shifts every style by the same offset.
    let light = FontSettings {
        weight: 300,
        ..FontSettings::default()
    };
    assert!((light.weight_for(500, 16.0) - (settings.weight_for(500, 16.0) - 100.0)).abs() < 1e-3);
    Ok(())
}

#[test]
fn weighted_layouts_have_their_own_cache_entries() {
    if !geist() {
        eprintln!("SKIPPED (no Geist font): the weighted layouts need it");
        return;
    }
    TextLayout::set_font_settings(&FontSettings::default());
    let text = "Weight by style";
    let regular = TextLayout::shape(text, 16).width;
    TextLayout::reset_cache_stats();
    let medium = TextLayout::shape_weighted(text, 16, 500).width;
    assert_eq!(TextLayout::cache_stats().misses, 1);
    assert!(medium > regular, "{regular} vs {medium}");
    // 400 shares the unstyled entry; 500 hits its own.
    assert_eq!(TextLayout::shape_weighted(text, 16, 400).width, regular);
    assert_eq!(TextLayout::shape_weighted(text, 16, 500).width, medium);
    assert_eq!(TextLayout::cache_stats().hits, 2);
    // Wraps are keyed on the weight too.
    let wrap = |weight| {
        iron_engine_ui::text::layout::wrap_line_ranges_weighted(text, 16, weight, regular.ceil())
            .len()
    };
    assert_eq!(wrap(0), 1);
    assert_eq!(wrap(700), 2);
    // A settings change clears the weighted entries as well.
    let light = FontSettings {
        weight: 300,
        ..FontSettings::default()
    };
    assert!(TextLayout::set_font_settings(&light));
    assert!(TextLayout::shape_weighted(text, 16, 500).width < medium);
    TextLayout::set_font_settings(&FontSettings::default());
}

fn first<'a>(frame: &'a Frame, text: &str) -> Option<&'a TextDrawCommand> {
    frame.text.iter().find(|c| c.text == text)
}

#[test]
fn template_widgets_draw_their_m3_roles() {
    let theme = ThemeManager::default();
    let mut root: Box<dyn Widget> = Box::new({
        let mut col = FlexContainer::col();
        col.add_child(Md3Button::new("Button", ButtonVariant::Filled));
        col.add_child(Md3TopAppBar::new("Title"));
        col.add_child(Md3Text::new("Body"));
        col.add_child(Md3Text::new("Label").with_role(TypeRole::LabelMedium));
        col.add_child(Md3Tabs::new(
            "abas",
            vec![TabItem::new("Tab")],
            TabsVariant::Primary,
        ));
        col.add_child(Md3TextField::new("Field"));
        col.add_child(Md3ToggleButton::new("Toggle", ToggleButtonVariant::Filled));
        col.add_child(Md3Chip::assist("Suggestion"));
        col.add_child(Md3SearchBar::new("Search"));
        col
    });
    let frame = Frame::draw_with(&mut root, 400.0, 800.0, &theme);
    let check = |frame: &Frame, text: &str, size: u32, weight: u16| {
        let command = first(frame, text);
        assert_eq!(
            command.map(|c| (c.size_pt, c.weight)),
            Some((size, weight)),
            "{text}"
        );
    };
    check(&frame, "Button", 14, 500);
    check(&frame, "Title", 22, 0);
    check(&frame, "Body", 16, 0);
    check(&frame, "Label", 12, 500);
    check(&frame, "Tab", 14, 500);
    check(&frame, "Toggle", 14, 500);
    check(&frame, "Suggestion", 14, 500);
    check(&frame, "Search", 16, 0);
    check(&frame, "Field", 12, 0);
    let mut list: Box<dyn Widget> = Box::new(Md3List::new(
        "list",
        vec![ListItem::new("Row").with_supporting("Support")],
    ));
    let frame = Frame::draw_with(&mut list, 400.0, 200.0, &theme);
    check(&frame, "Row", 16, 0);
    check(&frame, "Support", 14, 0);
    let mut bar: Box<dyn Widget> = Box::new(Md3NavigationBar::new(
        "barra",
        vec![NavDestination::new("Home", md3_icons::Md3IconPaths::HOME)],
    ));
    let frame = Frame::draw_with(&mut bar, 400.0, 200.0, &theme);
    check(&frame, "Home", 12, 500);
    // Menu item in LabelLarge.
    let mut menu = Md3ContextMenu::new(vec![Md3MenuItem::new("abrir", "Open")]);
    menu.show(0., 0.);
    let mut text = vec![];
    let rect = menu.bounds();
    menu.render_text(rect, rect, &theme, &mut text);
    let item = text
        .iter()
        .find(|c| c.text == "Open")
        .map(|c| (c.size_pt, c.weight));
    assert_eq!(item, Some((14, 500)), "menu");
    // Date picker days in BodyLarge.
    let mut picker: Box<dyn Widget> = Box::new(Md3DatePicker::new(2026, 10));
    let frame = Frame::draw_with(&mut picker, 360.0, 600.0, &theme);
    check(&frame, "15", 16, 0);
    // Split button: the label follows the Expressive size (M TitleMedium, L HeadlineSmall).
    let mut split: Box<dyn Widget> =
        Box::new(Md3SplitButton::new("Split", "menu").with_size(IconButtonSize::Medium));
    let frame = Frame::draw_with(&mut split, 400.0, 200.0, &theme);
    check(&frame, "Split", 16, 500);
    let mut split: Box<dyn Widget> =
        Box::new(Md3SplitButton::new("Large", "menu").with_size(IconButtonSize::Large));
    let frame = Frame::draw_with(&mut split, 600.0, 200.0, &theme);
    check(&frame, "Large", 24, 0);

    // At 200 %, the days (BodyLarge) of the date pickers fit in the cells.
    let mut big = ThemeManager::default();
    big.set_text_scale(2.0).ok();
    for mut picker in [
        Box::new(Md3DatePicker::new(2026, 10)) as Box<dyn Widget>,
        Box::new(Md3DateRangePicker::new(2026, 10)),
    ] {
        let frame = Frame::draw_with(&mut picker, 360.0, 2000.0, &big);
        let days: Vec<_> = frame
            .text
            .iter()
            .filter(|c| c.text.parse::<u32>().is_ok())
            .collect();
        assert!(!days.is_empty());
        for c in days {
            assert_eq!(c.size_pt, 32, "{}", c.text);
            let w = TextLayout::shape(&c.text, c.size_pt).width;
            assert!(
                w <= c.clip_bounds[2] + 0.5,
                "{} {w} {:?}",
                c.text,
                c.clip_bounds
            );
            assert!(
                c.size_pt as f32 <= c.clip_bounds[3],
                "{} {:?}",
                c.text,
                c.clip_bounds
            );
        }
    }

    // Text scale reaches the roles.
    let mut theme = ThemeManager::default();
    let metrics = theme.ui_metrics().with_text_scale(2.0).unwrap_or_default();
    theme.set_ui_metrics(metrics);
    let frame = Frame::draw_with(&mut root, 800.0, 800.0, &theme);
    let size = first(&frame, "Button").map(|c| (c.size_pt, c.weight));
    assert_eq!(size, Some((28, 500)));
}
