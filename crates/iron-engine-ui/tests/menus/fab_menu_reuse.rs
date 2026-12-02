//! `Md3FabMenu` and `Md3Fab` do not share the FAB
//! painting. The menu's FAB is flat (no shadow), in two primitives (container and
//! state layer) and with a color/radius morph; `Md3Fab` has elevation and a single
//! primitive. This test pins those differences so that a future extraction
//! does not change the visuals unnoticed.
use iron_engine_ui::prelude::*;
use md3_design::color::{Argb, ContrastLevel};

fn theme() -> ThemeManager {
    ThemeManager::new(Argb::from_rgb(103, 80, 164), false, ContrastLevel::Standard)
}

#[test]
fn fab_menu_main_fab_is_flat_container_with_primary_container_fill() {
    let t = theme();
    let r = LayoutRect::new(0.0, 0.0, 56.0, 56.0);
    let menu = Md3FabMenu::new(
        "Create",
        md3_icons::Md3IconPaths::ADD,
        vec![FabMenuItem::new("Document", md3_icons::Md3IconPaths::EDIT)],
    );
    let mut out = Vec::new();
    menu.render(r, r, &t, &mut out);
    assert_eq!(out.len(), 1, "idle FAB paints only the container");
    let p = &out[0];
    assert_eq!(
        p.bg_color,
        t.scheme().primary_container.to_linear_f32_rgba()
    );
    assert_eq!(p.corner_radii, [16.0; 4]);
    assert_eq!(
        p.shadow_data, [0.0; 4],
        "FabMenu FAB has no elevation shadow"
    );
}

#[test]
fn md3_fab_regular_has_elevation_shadow_unlike_fab_menu() {
    let t = theme();
    let r = LayoutRect::new(0.0, 0.0, 56.0, 56.0);
    let fab = Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "New");
    let mut out = Vec::new();
    fab.render(r, r, &t, &mut out);
    assert_eq!(out.len(), 1);
    assert_ne!(out[0].shadow_data, [0.0; 4], "Md3Fab paints elevation");
    assert_eq!(
        out[0].bg_color,
        t.scheme().primary_container.to_linear_f32_rgba()
    );
}
