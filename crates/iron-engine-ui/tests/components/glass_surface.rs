//! Glass presets and accessibility policy of `Md3Material`.

use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use iron_engine_ui::render::{GLASS_CLEAR_DIM, GLASS_TEXT_CONTRAST};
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
    let outline = commands
        .iter()
        .find_map(|c| match c {
            PaintCommand::Paint { primitives, .. } => primitives.first().copied(),
            _ => None,
        })
        .ok_or("no outline")?;
    assert_eq!(outline.border_width(), 1.0, "1 dp outline");
    assert_eq!(
        outline.border_color,
        theme.scheme().outline.to_linear_f32_rgba()
    );
    // A plain material keeps its old behaviour: no outline.
    let plain = Md3Material::new(MaterialStyle::default(), Md3Text::new("x"));
    assert_eq!(paint(&plain, &theme).len(), 1);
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
