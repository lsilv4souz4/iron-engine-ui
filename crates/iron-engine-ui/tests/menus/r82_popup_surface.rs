//! The app sets the look of the floating surfaces once in the theme (the
//! `Floating` group of the style sheet), and menus, tooltips and the open list
//! of a select follow it. Without the patch, or under high contrast, each
//! keeps its Material look.

use crate::support::*;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3ContextMenu, Md3MenuItem, Md3Select, Md3Tooltip};
use md3_design::app_style::{BorderRole, FillRole, StyleSlot, SurfaceGroup, SurfacePatch};
use md3_design::color::ContrastLevel;
use md3_design::SystemUiPreferences;

fn look() -> SurfacePatch {
    SurfacePatch::default()
        .with_fill(FillRole::ContainerLowest)
        .with_border(BorderRole::Primary, 1.5)
}

fn themed() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_surface_group(SurfaceGroup::Floating, look());
    theme
}

/// The primitives filled with the patched background, with its border.
fn popup_surfaces(prims: &[GpuPrimitiveInstance], theme: &ThemeManager) -> usize {
    let fill = theme.scheme().surface_container_lowest.to_linear_f32_rgba();
    prims
        .iter()
        .filter(|p| p.bg_color == fill && p.border_width() == 1.5 && p.border_color[3] > 0.0)
        .count()
}

fn menu_prims(theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
    let mut menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("abrir", "Open"),
        Md3MenuItem::new("fechar", "Close"),
    ]);
    menu.show(10.0, 10.0);
    let mut prims = Vec::new();
    menu.render(menu.bounds(), menu.bounds(), theme, &mut prims);
    prims
}

#[test]
fn r82_theme_keeps_the_patch_and_drops_it_under_high_contrast() {
    let default = ThemeManager::default().slot(StyleSlot::Menu, 40.0);
    let patched = themed().slot(StyleSlot::Menu, 40.0);
    assert_ne!(patched.fill, default.fill);
    assert_eq!(patched.border.map(|b| b.1), Some(1.5));

    // High contrast chosen by the app: the patch is ignored.
    let mut high = themed();
    let config = high.config().clone().with_contrast(ContrastLevel::High);
    assert!(high.set_config(config).is_ok());
    assert_eq!(popup_surfaces(&menu_prims(&high), &high), 0);

    // Forced by the system: ignored.
    let mut forced = themed();
    forced.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        ..SystemUiPreferences::default()
    });
    assert_eq!(popup_surfaces(&menu_prims(&forced), &forced), 0);
}

#[test]
fn r82_menu_follows_the_popup_surface() {
    assert_eq!(
        popup_surfaces(
            &menu_prims(&ThemeManager::default()),
            &ThemeManager::default()
        ),
        0
    );
    assert_eq!(
        popup_surfaces(&menu_prims(&themed()), &themed()),
        1,
        "the menu surface"
    );
}

#[test]
fn r82_tooltip_follows_the_popup_surface_and_keeps_its_text_readable() {
    let paint = |theme: &ThemeManager| {
        let mut tip = Md3Tooltip::new("Save the file");
        tip.show_at(40.0, 40.0);
        let (mut prims, mut text) = (Vec::new(), Vec::new());
        tip.render(tip.bounds(), tip.bounds(), theme, &mut prims);
        tip.render_text(tip.bounds(), tip.bounds(), theme, &mut text);
        (prims, text)
    };
    let default = ThemeManager::default();
    let (prims, text) = paint(&default);
    assert_eq!(popup_surfaces(&prims, &default), 0);
    let inverse = default.scheme().inverse_on_surface.to_linear_f32_rgba();
    assert!(text.iter().all(|c| c.color == inverse));

    let theme = themed();
    let (prims, text) = paint(&theme);
    assert_eq!(popup_surfaces(&prims, &theme), 1);
    // No longer on the inverse surface: the text is the regular one.
    let regular = theme.scheme().on_surface.to_linear_f32_rgba();
    assert!(!text.is_empty() && text.iter().all(|c| c.color == regular));
}

#[test]
fn r82_open_select_follows_the_popup_surface() -> Result<(), String> {
    let select = || Md3Select::new("Size", ["Small", "Medium", "Large"]);
    let theme = themed();

    // Closed, it is a field: the popup surface does not touch it.
    let mut closed = select();
    let r = std_layout(&mut closed, 320.0)?;
    assert_eq!(popup_surfaces(&paint_with(&closed, r, &theme).0, &theme), 0);

    let mut open = select();
    open.set_open(true);
    let r = std_layout(&mut open, 320.0)?;
    // The list is the popup surface, on the overlay; the header is a field.
    let list = |theme: &ThemeManager| {
        let mut out = Vec::new();
        let window = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
        open.render_overlay(r, window, theme, &mut out);
        out
    };
    assert_eq!(popup_surfaces(&paint_with(&open, r, &theme).0, &theme), 0);
    assert_eq!(popup_surfaces(&list(&theme), &theme), 1);
    assert_eq!(popup_surfaces(&list(&ThemeManager::default()), &theme), 0);
    Ok(())
}
