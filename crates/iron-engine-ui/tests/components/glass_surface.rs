//! Glass presets and accessibility policy of `Md3Material`.

use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use iron_engine_ui::render::{GLASS_CLEAR_DIM, GLASS_TEXT_CONTRAST};
use md3_design::app_style::{BorderRole, SlotPatch, StyleSlot, SurfacePatch};
use md3_design::color::{Argb, ContrastLevel};

fn theme(dark: bool, contrast: ContrastLevel) -> ThemeManager {
    ThemeManager::new(Argb::from_rgb(103, 80, 164), dark, contrast)
}

/// Commands the surface emits in ordered paint.
fn paint(surface: &Md3Material, theme: &ThemeManager) -> Vec<PaintCommand> {
    let rect = LayoutRect::new(0.0, 0.0, 200.0, 56.0);
    let mut out = Vec::new();
    surface.ordered_paint(rect, rect, theme, &[], &[], false, &mut out);
    out
}

fn style_of(commands: &[PaintCommand]) -> Option<MaterialStyle> {
    commands.iter().find_map(|c| match c {
        PaintCommand::Material { style, .. } => Some(*style),
        _ => None,
    })
}

fn luminance(argb: Argb) -> f32 {
    let c = argb.to_linear_f32_rgba();
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn regular_glass_keeps_the_theme_text_legible_in_light_and_dark() -> Result<(), String> {
    for dark in [false, true] {
        let theme = theme(dark, ContrastLevel::Standard);
        let surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("Bar"));
        let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
        let text = luminance(theme.scheme().on_surface);
        let [low, high] = style.glass.luminance_range;
        assert!(style.glass.adaptive > 0.0 && style.glass.lens > 0.0);
        // The worst backdrop the adaptation allows still meets the ratio.
        let worst = if dark { high } else { low };
        assert!(
            contrast(text, worst) >= GLASS_TEXT_CONTRAST - 0.01,
            "dark={dark}: {}",
            contrast(text, worst)
        );
        let surface_rgb = theme.scheme().surface_container.to_linear_f32_rgba();
        assert_eq!(
            style.fallback,
            [surface_rgb[0], surface_rgb[1], surface_rgb[2]]
        );
    }
    Ok(())
}

#[test]
fn clear_glass_does_not_adapt_and_dims_only_on_request() -> Result<(), String> {
    let theme = theme(false, ContrastLevel::Standard);
    let plain = Md3Material::glass(GlassVariant::Clear, Md3Text::new("Play"));
    let style = style_of(&paint(&plain, &theme)).ok_or("no material")?;
    assert_eq!(style.glass.adaptive, 0.0);
    assert_eq!(style.glass.dim, 0.0);
    assert!(style.radius < MaterialStyle::glass(GlassVariant::Regular, &theme).radius);
    let dimmed = Md3Material::glass(GlassVariant::Clear, Md3Text::new("Play")).with_dimming(true);
    let style = style_of(&paint(&dimmed, &theme)).ok_or("no material")?;
    assert_eq!(style.glass.dim, GLASS_CLEAR_DIM);
    // Dimming is for clear glass only.
    let regular = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x")).with_dimming(true);
    let style = style_of(&paint(&regular, &theme)).ok_or("no material")?;
    assert_eq!(style.glass.dim, 0.0);
    Ok(())
}

#[test]
fn reduced_transparency_makes_glass_opaque_without_optics() -> Result<(), String> {
    let mut theme = theme(false, ContrastLevel::Standard);
    theme.set_reduced_transparency(true);
    let surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("Bar"));
    let commands = paint(&surface, &theme);
    let style = style_of(&commands).ok_or("no material")?;
    assert!(style.reduced_transparency);
    assert!(!style.glass.is_active());
    assert_eq!(commands.len(), 1, "no outline: contrast is the default");
    Ok(())
}

#[test]
fn high_contrast_makes_glass_opaque_with_an_outline() -> Result<(), String> {
    let theme = theme(true, ContrastLevel::High);
    let surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("Bar"));
    let commands = paint(&surface, &theme);
    let style = style_of(&commands).ok_or("no material")?;
    assert!(style.reduced_transparency && !style.glass.is_active());
    assert_eq!(
        commands.len(),
        1,
        "the line is in the material, no extra box"
    );
    assert_eq!(style.border_width, 1.0, "1 dp outline");
    assert_eq!(
        style.border_color,
        theme.scheme().outline.to_linear_f32_rgba()
    );
    // A plain material keeps its old behaviour: no outline.
    let plain = Md3Material::new(MaterialStyle::default(), Md3Text::new("x"));
    let commands = paint(&plain, &theme);
    assert_eq!(commands.len(), 1);
    assert_eq!(style_of(&commands).ok_or("no material")?.border_width, 0.0);
    Ok(())
}

#[test]
fn glass_corners_come_from_the_surface() -> Result<(), String> {
    let theme = theme(false, ContrastLevel::Standard);
    let mut surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"));
    surface.material_mut().corner_radius = 28.0;
    let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
    assert_eq!(style.corner_radius, 28.0);
    assert!(style.valid());
    Ok(())
}

fn press(surface: &mut Md3Material, target: WidgetId, x: f32, y: f32) {
    let rect = LayoutRect::new(0.0, 0.0, 200.0, 56.0);
    surface.dispatch_event_to_target(target, &DomEvent::pointer_down(x, y, 0), rect);
}

#[test]
fn interactive_glass_lights_up_where_pressed_and_fades_to_rest() -> Result<(), String> {
    let theme = theme(false, ContrastLevel::Standard);
    let mut surface =
        Md3Material::glass(GlassVariant::Regular, Md3Text::new("Bar")).with_interactive(true);
    paint(&surface, &theme);
    assert!(
        surface.is_hit_testable(),
        "the glass itself receives the touch"
    );
    let id = surface.id();
    press(&mut surface, id, 50.0, 20.0);
    assert_eq!(surface.glow(), 1.0);
    let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
    assert_eq!(style.glass.glow, 1.0);
    assert_eq!(style.glass.glow_center, [50.0, 20.0]);
    assert!(
        !surface.tick_idle(),
        "the glow asks for frames while it fades"
    );
    let frames = (0..120)
        .position(|_| !surface.tick(1.0 / 60.0))
        .ok_or("the glow did not fade")?;
    assert!(frames <= 30, "fades in about 0.45 s: {frames} frames");
    assert_eq!(surface.glow(), 0.0);
    assert!(surface.tick_idle(), "still, no frame");
    let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
    assert_eq!(style.glass.glow, 0.0);
    Ok(())
}

#[test]
fn a_press_on_a_child_button_also_lights_the_glass() {
    let theme = theme(false, ContrastLevel::Standard);
    let mut surface = Md3Material::glass(
        GlassVariant::Regular,
        Md3Button::new("Ok", ButtonVariant::Filled),
    )
    .with_interactive(true);
    paint(&surface, &theme);
    let button = surface.children().first().map(|c| c.id());
    if let Some(button) = button {
        press(&mut surface, button, 30.0, 30.0);
    }
    assert!(surface.glow() > 0.0);
}

#[test]
fn no_glow_with_reduced_motion_off_glass_or_outside() {
    let theme = theme(false, ContrastLevel::Standard);
    // Reduced motion.
    let mut calm =
        Md3Material::glass(GlassVariant::Regular, Md3Text::new("x")).with_interactive(true);
    calm.set_reduced_motion(true);
    paint(&calm, &theme);
    let id = calm.id();
    press(&mut calm, id, 10.0, 10.0);
    assert_eq!(calm.glow(), 0.0);
    // Not interactive.
    let mut fixed = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"));
    paint(&fixed, &theme);
    let id = fixed.id();
    press(&mut fixed, id, 10.0, 10.0);
    assert_eq!(fixed.glow(), 0.0);
    assert!(!fixed.is_hit_testable());
    // Outside the surface.
    let mut far =
        Md3Material::glass(GlassVariant::Regular, Md3Text::new("x")).with_interactive(true);
    paint(&far, &theme);
    let id = far.id();
    press(&mut far, id, 500.0, 10.0);
    assert_eq!(far.glow(), 0.0);
    // A plain material never glows.
    let mut plain =
        Md3Material::new(MaterialStyle::default(), Md3Text::new("x")).with_interactive(true);
    paint(&plain, &theme);
    let id = plain.id();
    press(&mut plain, id, 10.0, 10.0);
    assert_eq!(plain.glow(), 0.0);
}

fn tuned() -> GlassTuning {
    GlassTuning::NONE.with_blur(3.0).with_adaptive(0.0)
}

#[test]
fn local_tuning_paints_with_its_values_and_keeps_the_rest() -> Result<(), String> {
    let theme = theme(false, ContrastLevel::Standard);
    let preset = MaterialStyle::glass(GlassVariant::Regular, &theme);
    let surface =
        Md3Material::glass(GlassVariant::Regular, Md3Text::new("x")).with_glass_tuning(tuned());
    let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
    assert_eq!(style.radius, 3.0);
    assert_eq!(style.glass.adaptive, 0.0);
    assert_eq!(style.glass.lens, preset.glass.lens);
    assert_eq!(style.glass.luminance_range, preset.glass.luminance_range);
    // Out-of-range values are limited.
    let wild = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"))
        .with_glass_tuning(GlassTuning::NONE.with_lens(99.0).with_tint_opacity(0.4));
    let style = style_of(&paint(&wild, &theme)).ok_or("no material")?;
    assert_eq!(style.glass.lens, 48.0);
    assert_eq!(style.tint[3], 0.4);
    assert!(style.valid());
    Ok(())
}

#[test]
fn reduced_transparency_and_high_contrast_win_over_the_tuning() -> Result<(), String> {
    let mut reduced = theme(false, ContrastLevel::Standard);
    reduced.set_reduced_transparency(true);
    let high = theme(true, ContrastLevel::High);
    for theme in [&reduced, &high] {
        let surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"))
            .with_glass_tuning(tuned().with_lens(20.0).with_specular(1.0));
        let style = style_of(&paint(&surface, theme)).ok_or("no material")?;
        assert!(style.reduced_transparency);
        assert!(!style.glass.is_active());
    }
    Ok(())
}

#[test]
fn interactive_glow_survives_the_tuning() -> Result<(), String> {
    let theme = theme(false, ContrastLevel::Standard);
    let mut surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"))
        .with_glass_tuning(tuned().with_specular(0.95))
        .with_interactive(true);
    paint(&surface, &theme);
    let id = surface.id();
    press(&mut surface, id, 50.0, 20.0);
    let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
    assert!(style.glass.glow > 0.0);
    assert_eq!(style.glass.specular, 0.95);
    assert_eq!(style.radius, 3.0);
    Ok(())
}

#[test]
fn the_theme_tuning_covers_its_variant_and_the_piece_wins() -> Result<(), String> {
    let mut theme = theme(false, ContrastLevel::Standard);
    theme.set_glass_tuning(GlassVariant::Regular, tuned().with_lens(16.0));
    for _ in 0..2 {
        let surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"));
        let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
        assert_eq!(
            (style.radius, style.glass.adaptive, style.glass.lens),
            (3.0, 0.0, 16.0)
        );
    }
    // The other variant is untouched.
    let clear = Md3Material::glass(GlassVariant::Clear, Md3Text::new("x"));
    let style = style_of(&paint(&clear, &theme)).ok_or("no material")?;
    assert_eq!(style.glass.lens, 24.0);
    // The piece over the theme.
    let own = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"))
        .with_glass_tuning(GlassTuning::NONE.with_blur(8.0));
    let style = style_of(&paint(&own, &theme)).ok_or("no material")?;
    assert_eq!(
        (style.radius, style.glass.adaptive, style.glass.lens),
        (8.0, 0.0, 16.0)
    );
    // The config carries the same tuning.
    let config = DesignConfig::default().with_glass_tuning(GlassVariant::Clear, tuned());
    let mut from_config = ThemeManager::default();
    from_config.set_config(config).map_err(|e| e.to_string())?;
    assert_eq!(from_config.glass_tuning(GlassVariant::Clear), tuned());
    Ok(())
}

#[test]
fn clear_dimming_still_darkens_with_a_tuning() -> Result<(), String> {
    let mut theme = theme(false, ContrastLevel::Standard);
    theme.set_glass_tuning(GlassVariant::Clear, GlassTuning::NONE.with_blur(5.0));
    let surface = Md3Material::glass(GlassVariant::Clear, Md3Text::new("x"))
        .with_glass_tuning(GlassTuning::NONE.with_specular(0.5))
        .with_dimming(true);
    let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
    assert_eq!(style.glass.dim, GLASS_CLEAR_DIM);
    assert_eq!(style.radius, 5.0);
    Ok(())
}

fn gold() -> Argb {
    Argb::from_rgb(200, 160, 40)
}

#[test]
fn a_glass_border_has_the_radius_of_the_glass_and_one_dp() -> Result<(), String> {
    let theme = theme(false, ContrastLevel::Standard);
    let mut surface =
        Md3Material::glass(GlassVariant::Regular, Md3Text::new("x")).with_border(1.0, gold());
    surface.material_mut().corner_radius = 22.0;
    let commands = paint(&surface, &theme);
    assert_eq!(commands.len(), 1, "same primitive as the glass, no box");
    let style = style_of(&commands).ok_or("no material")?;
    assert_eq!(style.corner_radius, 22.0, "the border follows the corners");
    assert_eq!(style.border_width, 1.0);
    assert_eq!(style.border_color, gold().to_linear_f32_rgba());
    assert!(style.valid());
    // A role of the theme works too, and without a border nothing is drawn.
    let role = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"))
        .with_border(2.0, BorderRole::Primary);
    let style = style_of(&paint(&role, &theme)).ok_or("no material")?;
    assert_eq!(
        (style.border_width, style.border_color),
        (2.0, theme.scheme().primary.to_linear_f32_rgba())
    );
    let none = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"));
    let style = style_of(&paint(&none, &theme)).ok_or("no material")?;
    assert_eq!(style.border_width, 0.0);
    // The flat fallback draws the same line.
    let flat = style.fallback_instance(
        LayoutRect::new(0.0, 0.0, 10.0, 10.0),
        LayoutRect::new(0.0, 0.0, 10.0, 10.0),
    );
    assert_eq!(flat.border_width(), 0.0);
    Ok(())
}

#[test]
fn the_slot_border_covers_every_surface_of_the_slot_and_the_piece_wins() -> Result<(), String> {
    let mut theme = theme(false, ContrastLevel::Standard);
    theme.set_slot_style(
        StyleSlot::Card,
        SlotPatch::default()
            .with_surface(SurfacePatch::default().with_border(BorderRole::Custom(gold()), 1.0)),
    );
    for _ in 0..2 {
        let surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"))
            .with_style_slot(StyleSlot::Card);
        let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
        assert_eq!(
            (style.border_width, style.border_color),
            (1.0, gold().to_linear_f32_rgba())
        );
    }
    let own = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"))
        .with_style_slot(StyleSlot::Card)
        .with_border(3.0, BorderRole::Tertiary);
    let style = style_of(&paint(&own, &theme)).ok_or("no material")?;
    assert_eq!(
        (style.border_width, style.border_color),
        (3.0, theme.scheme().tertiary.to_linear_f32_rgba())
    );
    // A surface that does not name the slot is untouched.
    let other = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"));
    assert_eq!(
        style_of(&paint(&other, &theme))
            .ok_or("no material")?
            .border_width,
        0.0
    );
    Ok(())
}

#[test]
fn high_contrast_draws_one_line_the_theme_outline() -> Result<(), String> {
    let mut theme = theme(false, ContrastLevel::High);
    theme.set_slot_style(
        StyleSlot::Card,
        SlotPatch::default()
            .with_surface(SurfacePatch::default().with_border(BorderRole::Custom(gold()), 4.0)),
    );
    let surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("x"))
        .with_style_slot(StyleSlot::Card)
        .with_border(3.0, gold());
    let commands = paint(&surface, &theme);
    assert_eq!(commands.len(), 1, "one line only");
    let style = style_of(&commands).ok_or("no material")?;
    assert_eq!(style.border_width, 1.0);
    assert_eq!(
        style.border_color,
        theme.scheme().outline.to_linear_f32_rgba()
    );
    // Reduced transparency keeps the border on opaque glass.
    let mut reduced = self::theme(false, ContrastLevel::Standard);
    reduced.set_reduced_transparency(true);
    let style = style_of(&paint(&surface, &reduced)).ok_or("no material")?;
    assert!(style.reduced_transparency);
    assert_eq!(style.border_width, 3.0);
    Ok(())
}

#[test]
fn the_border_rides_with_the_pointer_glow() -> Result<(), String> {
    let theme = theme(false, ContrastLevel::Standard);
    let mut surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("Bar"))
        .with_interactive(true)
        .with_border(1.0, gold());
    paint(&surface, &theme);
    let id = surface.id();
    press(&mut surface, id, 50.0, 20.0);
    let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
    // The border and the glow are in the same material, which the renderer
    // lights up together.
    assert_eq!(style.glass.glow, 1.0);
    assert_eq!(style.border_width, 1.0);
    Ok(())
}

#[test]
fn a_plain_material_takes_a_border_too() -> Result<(), String> {
    let theme = theme(false, ContrastLevel::Standard);
    let surface =
        Md3Material::new(MaterialStyle::default(), Md3Text::new("x")).with_border(1.0, gold());
    let style = style_of(&paint(&surface, &theme)).ok_or("no material")?;
    assert_eq!(
        (style.border_width, style.border_color),
        (1.0, gold().to_linear_f32_rgba())
    );
    // High contrast keeps a plain material's border as the theme outline.
    let high = self::theme(false, ContrastLevel::High);
    let style = style_of(&paint(&surface, &high)).ok_or("no material")?;
    assert_eq!(
        style.border_color,
        high.scheme().outline.to_linear_f32_rgba()
    );
    Ok(())
}

#[test]
fn the_intensity_of_the_theme_scales_every_glass_and_ends_opaque() -> Result<(), String> {
    let at = |intensity: f32| -> Result<MaterialStyle, String> {
        let mut theme = theme(false, ContrastLevel::Standard);
        theme.set_glass_intensity(intensity);
        let surface = Md3Material::glass(GlassVariant::Regular, Md3Text::new("Bar"))
            .with_glass_tuning(GlassTuning::NONE.with_lens(16.0));
        style_of(&paint(&surface, &theme)).ok_or_else(|| "no material".to_owned())
    };
    let (full, half, none) = (at(1.0)?, at(0.5)?, at(0.0)?);
    assert_eq!(half.radius, full.radius * 0.5);
    assert_eq!((full.glass.lens, half.glass.lens), (16.0, 8.0));
    assert_eq!(half.glass.specular, full.glass.specular * 0.5);
    assert!((1.0 - half.tint[3] - (1.0 - full.tint[3]) * 0.5).abs() < 1e-6);
    assert!(half.saturation < full.saturation && half.saturation > 1.0);
    assert_eq!(half.glass.luminance_range, full.glass.luminance_range);
    assert!(none.reduced_transparency && !half.reduced_transparency);
    assert!(!none.glass.is_active());
    Ok(())
}

#[test]
fn text_and_icons_with_a_vibrant_role_blend_with_what_is_behind() {
    use md3_design::ColorRole;
    let blend = |role| {
        let text = Md3Text::new("Title").with_color_role(role);
        let icon = Md3Icon::from_path("M4 4h16v16H4z").with_color_role(role);
        let of = |w: &dyn Widget| w.paint_effects().map(|e| e.blend);
        assert_eq!(of(&text), of(&icon));
        of(&text)
    };
    for role in [
        ColorRole::VibrantPrimary,
        ColorRole::VibrantSecondary,
        ColorRole::VibrantTertiary,
    ] {
        assert_eq!(
            blend(role),
            Some(iron_engine_core::scene::BlendMode::Vibrant)
        );
    }
    assert_eq!(blend(ColorRole::OnSurface), None);
}
