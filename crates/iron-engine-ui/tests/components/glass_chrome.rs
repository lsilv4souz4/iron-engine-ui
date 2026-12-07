//! Glass on the navigation layer: with
//! the theme option on, bars, sheets, menus and floating buttons paint the
//! regular glass instead of their opaque container; off (the default),
//! nothing changes.

use iron_engine_ui::core::interaction::WidgetHitBox;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use iron_engine_ui::widgets::{
    Md3BottomSheet, Md3ContextMenu, Md3FloatingToolbar, Md3NavigationBar, Md3TopAppBar,
    NavDestination, SheetController, ToolbarAction,
};
use md3_design::{GlassKind, MaterialKind, SlotPatch, StyleSlot, SurfaceGroup, SurfacePatch};
use std::collections::HashMap;

/// Main and overlay ordered scenes of one frame.
fn scenes(
    root: &mut Box<dyn Widget>,
    theme: &ThemeManager,
) -> (Vec<PaintCommand>, Vec<PaintCommand>) {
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
    (main, overlay)
}

/// Every material in `commands`, inside groups too.
fn materials(commands: &[PaintCommand]) -> Vec<(LayoutRect, MaterialStyle)> {
    let mut found = Vec::new();
    for c in commands {
        match c {
            PaintCommand::Material { rect, style, .. } => found.push((*rect, *style)),
            PaintCommand::Transform { commands, .. } => found.extend(materials(commands)),
            _ => {}
        }
    }
    found
}

fn theme(glass: bool) -> ThemeManager {
    let mut theme = ThemeManager::default();
    if glass {
        let glass = MaterialKind::Glass(GlassKind::Regular);
        theme.set_surface_group(
            SurfaceGroup::Navigation,
            SurfacePatch::default().with_material(glass),
        );
        theme.set_slot_style(
            StyleSlot::Menu,
            SlotPatch::default().with_surface(SurfacePatch::default().with_material(glass)),
        );
        theme.set_slot_style(
            StyleSlot::FloatingToolbar,
            SlotPatch::default().with_surface(SurfacePatch::default().with_material(glass)),
        );
    }
    theme
}

fn chrome() -> Box<dyn Widget> {
    let nav = Md3NavigationBar::new(
        "Navigation",
        vec![
            NavDestination::new("Home", "home"),
            NavDestination::new("Search", "search"),
        ],
    );
    let toolbar = Md3FloatingToolbar::new(
        "Tools",
        vec![
            ToolbarAction::new("Copy", "content_copy"),
            ToolbarAction::new("Paste", "content_paste"),
        ],
    );
    Box::new(
        FlexContainer::new(FlexDivStyle::col())
            .with_child(Md3TopAppBar::new("Title"))
            .with_child(Md3Text::new("content"))
            .with_child(toolbar)
            .with_child(Md3Fab::regular("add", "New"))
            .with_child(nav),
    )
}

#[test]
fn off_by_default_nothing_turns_to_glass() {
    let theme = ThemeManager::default();
    assert!(theme.glass_slots().is_empty());
    let mut root = chrome();
    let (main, overlay) = scenes(&mut root, &theme);
    assert!(materials(&main).is_empty() && materials(&overlay).is_empty());
    assert!(
        !root.requires_ordered_paint(),
        "without glass, the common paint path"
    );
}

#[test]
fn on_the_bars_toolbar_and_fab_paint_glass() {
    let mut root = chrome();
    let (main, _) = scenes(&mut root, &theme(true));
    let found = materials(&main);
    // Top bar, floating toolbar, FAB and navigation bar.
    assert_eq!(found.len(), 4, "{found:?}");
    for (_, style) in &found {
        assert!(style.glass.adaptive > 0.0, "normal variant");
    }
    assert!(
        found.iter().any(|(_, s)| s.corner_radius == 16.0),
        "the FAB keeps its corners"
    );
    assert!(root.requires_ordered_paint());
}

#[test]
fn reduced_transparency_and_high_contrast_keep_opaque_surfaces() {
    let mut reduced = theme(true);
    reduced.set_reduced_transparency(true);
    let mut contrast = theme(true);
    contrast.set_contrast(md3_design::color::ContrastLevel::High);
    for t in [reduced, contrast] {
        assert!(t.glass_slots().is_empty());
        let mut root = chrome();
        let (main, _) = scenes(&mut root, &t);
        assert!(materials(&main).is_empty());
    }
}

#[test]
fn the_bottom_sheet_panel_is_glass_with_its_bottom_kept_square() {
    let controller = SheetController::new();
    controller.show();
    let sheet = Md3BottomSheet::modal(
        Md3Text::new("background"),
        Md3Text::new("folha"),
        controller,
    );
    let mut root: Box<dyn Widget> = Box::new(sheet);
    // The first frame lays the sheet out; the second paints the open panel.
    scenes(&mut root, &theme(true));
    let (_, overlay) = scenes(&mut root, &theme(true));
    let found = materials(&overlay);
    assert_eq!(found.len(), 1, "{found:?}");
    if let Some((rect, style)) = found.first() {
        // Rounded top only: the material is pushed below the panel.
        assert!(rect.y + rect.height > 600.0, "{rect:?}");
        assert!(style.corner_radius > 0.0);
    }
    let (_, plain) = scenes(&mut root, &theme(false));
    assert!(materials(&plain).is_empty());
}

#[test]
fn an_open_context_menu_is_glass() {
    let mut menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("a", "Open"),
        Md3MenuItem::new("b", "Save"),
    ]);
    menu.show(100.0, 100.0);
    let mut root: Box<dyn Widget> = Box::new(menu);
    let (main, _) = scenes(&mut root, &theme(true));
    assert_eq!(materials(&main).len(), 1);
    let (plain, _) = scenes(&mut root, &theme(false));
    assert!(materials(&plain).is_empty());
}

#[test]
fn a_menu_button_popup_is_glass_and_painted_once() {
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};
    use iron_engine_ui::widgets::Md3MenuButton;
    let mut button = Md3MenuButton::new("Actions", vec![Md3MenuItem::new("a", "Open")]);
    let mut click = DomEvent::new(DomEventKind::Click);
    click.client_x = 10.0;
    click.client_y = 10.0;
    button.handle_event(&click, LayoutRect::new(0.0, 0.0, 120.0, 40.0));
    assert!(button.is_open());
    let mut root: Box<dyn Widget> = Box::new(button);
    for _ in 0..3 {
        scenes(&mut root, &theme(false));
    }
    // The popup was once appended twice: each menu surface must appear once.
    let (_, plain) = scenes(&mut root, &theme(false));
    let surface = ThemeManager::default()
        .scheme()
        .surface_container
        .to_linear_f32_rgba();
    let surfaces = count_surfaces(&plain, surface);
    assert_eq!(surfaces, 1, "the menu surface is painted once");
    let (_, glass) = scenes(&mut root, &theme(true));
    assert_eq!(materials(&glass).len(), 1);
}

fn count_surfaces(commands: &[PaintCommand], surface: [f32; 4]) -> usize {
    commands
        .iter()
        .map(|c| match c {
            PaintCommand::Paint { primitives, .. } => primitives
                .iter()
                .filter(|p| p.bg_color == surface && p.shadow_data[3] > 0.0)
                .count(),
            PaintCommand::Transform { commands, .. } => count_surfaces(commands, surface),
            _ => 0,
        })
        .sum()
}

/// Every text and icon path in `commands`, inside groups too.
fn texts(commands: &[PaintCommand]) -> Vec<String> {
    let mut found = Vec::new();
    for c in commands {
        match c {
            PaintCommand::Paint { text, .. } | PaintCommand::ScopedPaint { text, .. } => {
                found.extend(text.iter().map(|t| {
                    t.icon_path
                        .map_or_else(|| t.text.as_str().to_owned(), str::to_owned)
                }));
            }
            PaintCommand::Transform { commands, .. } => found.extend(texts(commands)),
            _ => {}
        }
    }
    found
}

#[test]
fn the_side_sheet_keeps_its_title_and_close_icon_in_the_ordered_scene() {
    use iron_engine_ui::widgets::Md3SideSheet;
    for modal in [false, true] {
        let controller = SheetController::new();
        controller.show();
        let (base, content) = (Md3Text::new("background"), Md3Text::new("content"));
        let sheet = if modal {
            Md3SideSheet::modal(base, content, controller)
        } else {
            Md3SideSheet::standard(base, content, controller)
        };
        let mut root: Box<dyn Widget> = Box::new(sheet.with_title("Details"));
        scenes(&mut root, &theme(false));
        let (_, overlay) = scenes(&mut root, &theme(false));
        let found = texts(&overlay);
        assert!(
            found.iter().any(|t| t == "Details"),
            "modal {modal}: {found:?}"
        );
        assert!(
            found.iter().any(|t| t == "content"),
            "modal {modal}: {found:?}"
        );
        assert!(
            found.iter().any(|t| t == md3_icons::Md3IconPaths::CLOSE),
            "modal {modal}: {found:?}"
        );
    }
}
