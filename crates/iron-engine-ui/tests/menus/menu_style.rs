//! Menus take their surface from the theme and the instance: the bar strip
//! paints the whole slot, `with_style` exists on every menu, the keyboard ring
//! of the menu button is the engine's, and glass reaches the tiered menu and
//! the mega menu without an opaque column covering the panel.

use crate::support;
use support::*;

use iron_engine_core::scene::PaintCommand;
use iron_engine_ui::core::interaction::WidgetHitBox;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::core::widget::{FocusRing, RenderOutput};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3ContextMenu, Md3MegaMenu, Md3MenuBar, Md3MenuButton, Md3TieredMenu, MegaMenuCategory,
    MegaMenuColumn, MenuModel,
};
use md3_design::{
    BorderRole, CornerRole, ElevationLevel, GlassKind, MaterialKind, SlotPatch, StyleOverride,
    StyleSlot, SurfacePatch,
};
use std::collections::HashMap;

fn items() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("a", "Open"),
        Md3MenuItem::new("b", "Share").with_submenu(vec![Md3MenuItem::new("c", "Mail")]),
    ]
}

fn bar() -> Md3MenuBar {
    Md3MenuBar::new(vec![MenuModel::new("&File", items())])
}

fn mega() -> Md3MegaMenu {
    Md3MegaMenu::new(vec![MegaMenuCategory::new(
        "Products",
        vec![
            MegaMenuColumn::new("One", vec![Md3MenuItem::new("a", "Alpha")]),
            MegaMenuColumn::new("Two", vec![Md3MenuItem::new("b", "Beta")]),
            MegaMenuColumn::new("Three", vec![Md3MenuItem::new("c", "Gamma")]),
        ],
    )])
}

fn glass_theme() -> ThemeManager {
    let mut theme = ThemeManager::default();
    let glass = MaterialKind::Glass(GlassKind::Regular);
    theme.set_slot_style(
        StyleSlot::Menu,
        SlotPatch::default().with_surface(SurfacePatch::default().with_material(glass)),
    );
    theme
}

fn scenes(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Vec<PaintCommand> {
    let mut engine = LayoutEngine::new();
    let (mut p, mut t, mut op, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut hits: Vec<WidgetHitBox> = Vec::new();
    let mut boxes = HashMap::new();
    let (mut main, mut overlay) = (Vec::new(), Vec::new());
    {
        let mut output = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
        output.scene = Some(&mut main);
        output.overlay_scene = Some(&mut overlay);
        render_widget_tree(
            root,
            &mut engine,
            &CssContext::new(800.0, 600.0),
            theme,
            800.0,
            600.0,
            &mut output,
        );
    }
    overlay
}

fn materials(commands: &[PaintCommand]) -> usize {
    commands
        .iter()
        .map(|c| match c {
            PaintCommand::Material { .. } => 1,
            PaintCommand::Transform { commands, .. } => materials(commands),
            _ => 0,
        })
        .sum()
}

/// Opaque primitives wider than `min` in the ordered paint.
fn opaque_wide(commands: &[PaintCommand], min: f32) -> usize {
    commands
        .iter()
        .map(|c| match c {
            PaintCommand::Paint { primitives, .. } => primitives
                .iter()
                .filter(|p| p.bg_color[3] > 0.0 && p.bounds[2] > min)
                .count(),
            PaintCommand::Transform { commands, .. } => opaque_wide(commands, min),
            _ => 0,
        })
        .sum()
}

#[test]
fn a_menu_bar_slot_patch_paints_border_corner_and_elevation() {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::MenuBar,
        SlotPatch::default()
            .with_corner(CornerRole::Large)
            .with_surface(
                SurfacePatch::default()
                    .with_border(BorderRole::Outline, 3.0)
                    .with_elevation(ElevationLevel::Level2),
            ),
    );
    let mut root: Box<dyn Widget> = Box::new(bar());
    let frame = Frame::draw_with(&mut root, 600.0, 300.0, &theme);
    let strip = frame.instances[0];
    assert_eq!(strip.corner_radii, [16.0; 4], "corner of the slot");
    assert_eq!(strip.notch_data[2], 3.0, "border of the slot");
    assert!(
        strip.shadow_data[3] > 0.0 || strip.shadow_key[3] > 0.0,
        "elevation"
    );
    let plain = Frame::draw_with(&mut root, 600.0, 300.0, &ThemeManager::default());
    assert_eq!(plain.instances[0].corner_radii, [0.0; 4]);
    assert_eq!(plain.instances[0].notch_data[2], 0.0);
}

#[test]
fn with_style_reaches_every_menu() {
    let small = StyleOverride::NONE.corner(CornerRole::Small);
    let theme = ThemeManager::default();

    let mut context = Md3ContextMenu::new(items()).with_style(small);
    context.show(40.0, 40.0);
    let mut root: Box<dyn Widget> = Box::new(context);
    let frame = Frame::draw_with(&mut root, 600.0, 300.0, &theme);
    assert_eq!(frame.instances[0].corner_radii, [8.0; 4], "context menu");

    let mut root: Box<dyn Widget> = Box::new(bar().with_style(small));
    let frame = Frame::draw_with(&mut root, 600.0, 300.0, &theme);
    assert_eq!(frame.instances[0].corner_radii, [8.0; 4], "menu bar strip");

    let mut root: Box<dyn Widget> = Box::new(mega().with_style(small));
    let frame = Frame::draw_with(&mut root, 600.0, 300.0, &theme);
    assert_eq!(frame.instances[0].corner_radii, [8.0; 4], "mega menu strip");

    let mut root: Box<dyn Widget> = Box::new(Md3TieredMenu::new(items()).with_style(small));
    let frame = Frame::draw_with(&mut root, 600.0, 300.0, &theme);
    assert_eq!(frame.instances[0].corner_radii, [8.0; 4], "tiered list");

    let mut root: Box<dyn Widget> = Box::new(Md3MenuButton::new("Go", items()).with_style(small));
    let frame = Frame::draw_with(&mut root, 600.0, 300.0, &theme);
    assert_eq!(frame.instances[0].corner_radii, [8.0; 4], "menu button");
}

#[test]
fn set_style_marks_the_context_menu() -> Result<(), String> {
    let mut menu = Md3ContextMenu::new(items());
    menu.show(40.0, 40.0);
    std_layout(&mut menu, 600.0)?;
    settle(&mut menu);
    assert!(menu.layout_clean());
    menu.set_style(StyleOverride::NONE.corner(CornerRole::Small));
    assert!(!menu.layout_clean(), "a new style repaints");
    let kept = *menu.style();
    menu.set_style(kept);
    assert_eq!(menu.style(), &kept);
    Ok(())
}

#[test]
fn the_menu_button_ring_is_the_engines_on_the_painted_corners() {
    let theme = ThemeManager::default();
    let rect = LayoutRect::new(0.0, 0.0, 120.0, 40.0);
    let button =
        Md3MenuButton::new("Go", items()).with_style(StyleOverride::NONE.corner(CornerRole::Small));
    // The button is filled in the focus color: its ring goes outside the
    // painted shape, concentric with its corners.
    let want = FocusRing::Shape {
        rect,
        radii: [8.0; 4],
    }
    .outside(&theme);
    assert_eq!(button.focus_ring(rect, &theme), want, "the engine's ring");
    let mut root: Box<dyn Widget> = Box::new(button);
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    let frame = Frame::draw_with(&mut root, 600.0, 300.0, &theme);
    assert!(
        frame
            .instances
            .iter()
            .all(|p| p.border_color[3] == 0.0 || p.notch_data[2] == 0.0),
        "no primitive of its own ring"
    );
}

#[test]
fn a_tiered_popup_is_glass_when_the_menu_is() -> Result<(), String> {
    let mut menu = Md3TieredMenu::popup("Actions", items());
    let rect = std_layout(&mut menu, 600.0)?;
    menu.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    menu.handle_event(&key(KeyCode::Enter.vk()), rect);
    assert!(menu.is_open());
    let mut root: Box<dyn Widget> = Box::new(menu);
    assert_eq!(materials(&scenes(&mut root, &glass_theme())), 1);
    assert_eq!(materials(&scenes(&mut root, &ThemeManager::default())), 0);
    Ok(())
}

#[test]
fn a_tiered_submenu_is_glass_too() -> Result<(), String> {
    let mut menu = Md3TieredMenu::new(items());
    let rect = std_layout(&mut menu, 600.0)?;
    menu.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    menu.handle_event(&key(KeyCode::ArrowDown.vk()), rect);
    menu.handle_event(&key(KeyCode::ArrowRight.vk()), rect);
    assert_eq!(menu.open_depth(), 2);
    let mut root: Box<dyn Widget> = Box::new(menu);
    assert_eq!(materials(&scenes(&mut root, &glass_theme())), 1);
    Ok(())
}

#[test]
fn the_mega_menu_panel_is_not_covered_by_opaque_columns() -> Result<(), String> {
    let mut menu = mega();
    let rect = std_layout(&mut menu, 700.0)?;
    menu.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
    menu.handle_event(&key(KeyCode::ArrowDown.vk()), rect);
    assert_eq!(menu.open_category(), Some(0));
    let mut root: Box<dyn Widget> = Box::new(menu);
    let glass = scenes(&mut root, &glass_theme());
    assert_eq!(materials(&glass), 1, "the panel is glass");
    assert_eq!(
        opaque_wide(&glass, 60.0),
        0,
        "no column fill over the glass"
    );
    let plain = scenes(&mut root, &ThemeManager::default());
    assert_eq!(opaque_wide(&plain, 60.0), 1, "opaque: the panel alone");
    Ok(())
}
