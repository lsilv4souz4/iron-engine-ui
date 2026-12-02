//! The app sets the look of the floating surfaces once in the theme
//! (`PopupSurface`), and menus, tooltips and the open list of a select follow
//! it. Without the option, or under high contrast, each keeps its Material
//! colour.

use crate::support::*;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3ContextMenu, Md3MenuItem, Md3Select, Md3Tooltip};
use md3_design::color::{Argb, ContrastLevel};
use md3_design::{DesignConfig, PopupSurface, SystemUiPreferences};

const GRAPHITE: Argb = Argb::from_rgb(30, 31, 34);
const METAL: Argb = Argb::from_rgb(90, 92, 98);

fn look() -> PopupSurface {
    PopupSurface::new(GRAPHITE).with_border(METAL, 1.5)
}

fn themed() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_popup_surface(Some(look()));
    theme
}

/// The primitives filled with the popup background, with its border.
fn popup_surfaces(prims: &[GpuPrimitiveInstance]) -> usize {
    let fill = GRAPHITE.to_linear_f32_rgba();
    prims
        .iter()
        .filter(|p| p.bg_color == fill && p.notch_data[2] == 1.5 && p.border_color[3] > 0.0)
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
fn r82_theme_keeps_the_option_and_drops_it_under_high_contrast() {
    let mut theme = ThemeManager::default();
    assert_eq!(theme.popup_surface(), None);
    theme.set_popup_surface(Some(look()));
    assert_eq!(theme.popup_surface(), Some(look()));

    // The same through the configuration.
    let config = DesignConfig::material3().with_popup_surface(look());
    let mut by_config = ThemeManager::default();
    assert!(by_config.set_config(config).is_ok());
    assert_eq!(by_config.popup_surface(), Some(look()));

    // High contrast chosen by the app, or forced by the system: ignored.
    let config = DesignConfig::material3()
        .with_popup_surface(look())
        .with_contrast(ContrastLevel::High);
    let mut high = ThemeManager::default();
    assert!(high.set_config(config).is_ok());
    assert_eq!(high.popup_surface(), None);

    let mut forced = themed();
    forced.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        ..SystemUiPreferences::default()
    });
    assert_eq!(forced.popup_surface(), None);
    assert_eq!(popup_surfaces(&menu_prims(&forced)), 0);
}

#[test]
fn r82_menu_follows_the_popup_surface() {
    assert_eq!(popup_surfaces(&menu_prims(&ThemeManager::default())), 0);
    assert_eq!(
        popup_surfaces(&menu_prims(&themed())),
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
    assert_eq!(popup_surfaces(&prims), 0);
    let inverse = default.scheme().inverse_on_surface.to_linear_f32_rgba();
    assert!(text.iter().all(|c| c.color == inverse));

    let theme = themed();
    let (prims, text) = paint(&theme);
    assert_eq!(popup_surfaces(&prims), 1);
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
    assert_eq!(popup_surfaces(&paint_with(&closed, r, &theme).0), 0);

    let mut open = select();
    open.set_open(true);
    let r = std_layout(&mut open, 320.0)?;
    assert_eq!(popup_surfaces(&paint_with(&open, r, &theme).0), 1);
    assert_eq!(
        popup_surfaces(&paint_with(&open, r, &ThemeManager::default()).0),
        0
    );
    Ok(())
}
