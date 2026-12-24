//! Navigation bar, rail and drawer, search bar and search
//! view, bottom and side sheets, FAB menu and floating toolbar. Each component is
//! verified for layout/touch target, states by pointer and keyboard,
//! disabled ignoring input, callbacks once, accessibility node and
//! rest (including with reduced motion).

use crate::support::widgets::close;
use crate::support::widgets::key;
use crate::support::A11yQuery;
use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibilityTreeBuild,
};
use iron_engine_ui::core::interaction::WidgetHitBox;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::MIN_TOUCH_TARGET_DP;
use md3_icons::Md3IconPaths;

const ENTER: u32 = 13;
const ESCAPE: u32 = 27;
const SPACE: u32 = 32;
const END: u32 = 35;
const HOME: u32 = 36;
const LEFT: u32 = 37;
const UP: u32 = 38;
const RIGHT: u32 = 39;
const DOWN: u32 = 40;
const BACKSPACE: u32 = 8;
const FRAME: f32 = 1.0 / 60.0;
const WINDOW: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 800.0,
    height: 800.0,
};

fn center(r: LayoutRect) -> (f32, f32) {
    (r.x + r.width * 0.5, r.y + r.height * 0.5)
}

fn click(w: &mut dyn Widget, rect: LayoutRect, x: f32, y: f32) -> EventResponse {
    w.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    w.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
    w.handle_event(&DomEvent::click(x, y), rect)
}

fn click_center(w: &mut dyn Widget, rect: LayoutRect, target: LayoutRect) -> EventResponse {
    let (x, y) = center(target);
    click(w, rect, x, y)
}

fn layout_with(
    w: &mut dyn Widget,
    width: f32,
    reduced: Option<bool>,
) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    engine.reduced_motion = reduced;
    let ctx = CssContext::new(width, 800.0);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, width, 800.0)
        .map_err(|e| e.to_string())?;
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or_else(|| "missing layout".to_string())
}

fn std_layout(w: &mut dyn Widget, width: f32) -> Result<LayoutRect, String> {
    layout_with(w, width, None)
}

/// Ticks at 60 Hz until idle; returns the number of frames or None.
fn settle(w: &mut dyn Widget) -> Option<usize> {
    (0..1200).find(|_| !w.tick(FRAME))
}

fn paint(w: &dyn Widget, rect: LayoutRect) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render(rect, rect, &theme, &mut prims);
    w.render_text(rect, rect, &theme, &mut text);
    (prims, text)
}

fn paint_overlay(
    w: &dyn Widget,
    rect: LayoutRect,
    viewport: LayoutRect,
) -> (Vec<GpuPrimitiveInstance>, Vec<TextDrawCommand>) {
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render_overlay(rect, viewport, &theme, &mut prims);
    w.render_overlay_text(rect, viewport, &theme, &mut text);
    (prims, text)
}

/// Registers the overlay geometry as the host does and returns the hit boxes.
fn overlay_hits(w: &dyn Widget, rect: LayoutRect) -> Vec<WidgetHitBox> {
    let mut hits = Vec::new();
    w.collect_overlay_hit_boxes(rect, WINDOW, &mut hits, &mut LayoutBoxes::default());
    hits
}

fn counter() -> (Rc<Cell<u32>>, Rc<Cell<u32>>) {
    let c = Rc::new(Cell::new(0));
    (c.clone(), c)
}

fn destinations() -> Vec<NavDestination> {
    vec![
        NavDestination::new("Home", Md3IconPaths::HOME),
        NavDestination::new("Favorites", Md3IconPaths::FAVORITE)
            .with_selected_icon(Md3IconPaths::FAVORITE),
        NavDestination::new("Settings", Md3IconPaths::SETTINGS).with_disabled(true),
        NavDestination::new("Profile", Md3IconPaths::PERSON).with_badge(BadgeContent::Count(3)),
    ]
}

// ------------------------------------------------------------ metric tokens

#[test]
fn lote_3_dimensions_are_design_tokens() {
    let m = iron_engine_ui::design::ComponentMetrics::MATERIAL3;
    assert_eq!(m.navigation.bar_height, 64.0);
    assert_eq!(m.navigation.bar_indicator_width, 56.0);
    assert_eq!(m.navigation.drawer_width, 360.0);
    assert_eq!(m.sheet.drag_handle_width, 32.0);
    assert_eq!(m.sheet.bottom_corner_radius, 28.0);
    assert_eq!(m.search.bar_height, 56.0);
    assert_eq!(m.fab_menu.item_height, 56.0);
    assert_eq!(m.toolbar.height, 64.0);
    let entries = m.entries();
    for name in [
        "nav-bar-height",
        "sheet-peek-height",
        "search-docked-max-height",
        "fab-menu-close-size",
        "toolbar-height",
    ] {
        assert!(entries.iter().any(|(n, _)| *n == name), "missing {name}");
    }
}

// ------------------------------------------------------------ navigation bar

#[test]
fn navigation_bar_layout_selection_keyboard_and_badge() -> Result<(), String> {
    let (changes, c) = counter();
    let last = Rc::new(Cell::new(0usize));
    let l = last.clone();
    let mut bar = Md3NavigationBar::new("Main", destinations()).with_on_selected(move |i| {
        c.set(c.get() + 1);
        l.set(i);
    });
    let rect = std_layout(&mut bar, 400.0)?;
    assert_eq!(rect.height, 64.0);
    assert!(rect.height >= MIN_TOUCH_TARGET_DP);
    let rects = bar.item_rects(rect);
    assert_eq!(rects.len(), 4);
    assert!(rects
        .iter()
        .all(|r| r.width >= MIN_TOUCH_TARGET_DP && r.height >= MIN_TOUCH_TARGET_DP));
    let ind = bar.indicator_rect(rect, 0).ok_or("indicator")?;
    assert_eq!((ind.width, ind.height), (56.0, 32.0));
    // Pointer: click selects once; selecting again does nothing.
    click_center(&mut bar, rect, rects[1]);
    assert_eq!((changes.get(), last.get(), bar.selected()), (1, 1, 1));
    click_center(&mut bar, rect, rects[1]);
    assert_eq!(changes.get(), 1);
    // Disabled destination ignores clicks.
    click_center(&mut bar, rect, rects[2]);
    assert_eq!((changes.get(), bar.selected()), (1, 1));
    // Keyboard: arrows move focus only (skipping the disabled one), Enter selects.
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    bar.handle_event(&key(RIGHT), rect);
    assert_eq!(bar.focus_index(), 3);
    assert_eq!(bar.selected(), 1);
    bar.handle_event(&key(ENTER), rect);
    assert_eq!((changes.get(), bar.selected()), (2, 3));
    bar.handle_event(&key(HOME), rect);
    assert_eq!(bar.focus_index(), 0);
    bar.handle_event(&key(END), rect);
    assert_eq!(bar.focus_index(), 3);
    bar.handle_event(&key(LEFT), rect);
    assert_eq!(bar.focus_index(), 1, "disabled destination is skipped");
    bar.handle_event(&key(SPACE), rect);
    assert_eq!((changes.get(), bar.selected()), (3, 1));
    // Programmatic selection is silent.
    bar.select(0);
    assert_eq!(changes.get(), 3);
    // Painting: indicator, badge dot and count text.
    assert!(settle(&mut bar).is_some());
    let (prims, text) = paint(&bar, rect);
    assert!(prims.len() >= 2, "container and indicator");
    let (pills, counts) = paint_overlay(&bar, rect, rect);
    assert!(!pills.is_empty(), "badges over the icons");
    assert!(counts.iter().any(|t| t.text == "3"), "badge count painted");
    assert!(text.iter().any(|t| t.text == "Home"));
    bar.set_badge(3, Some(BadgeContent::Count(1200)));
    let (_, counts) = paint_overlay(&bar, rect, rect);
    assert!(counts.iter().any(|t| t.text == "999+"));
    // Accessibility.
    let node = bar.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Navigation);
    assert_eq!(node.label.as_deref(), Some("Main"));
    let items = bar.virtual_accessibility_nodes(rect);
    assert_eq!(items.len(), 4);
    assert_eq!(items[0].selected, Some(true));
    assert_eq!(items[1].selected, Some(false));
    assert!(items[2].is_disabled);
    assert_eq!(items[3].description.as_deref(), Some("999+"));
    // Activation through the accessibility tree.
    let target = bar.destination_ids()[1];
    bar.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target,
            activate: true,
        }),
        rect,
    );
    assert_eq!((changes.get(), bar.selected()), (4, 1));
    Ok(())
}

#[test]
fn navigation_bar_styles_tall_disabled_and_idle() -> Result<(), String> {
    let mut tall = Md3NavigationBar::new("Tall", destinations()).with_tall(true);
    assert_eq!(std_layout(&mut tall, 400.0)?.height, 80.0);
    let mut side = Md3NavigationBar::new("Side", destinations())
        .with_bar_style(NavigationBarStyle::IconStart)
        .with_selected(1);
    let rect = std_layout(&mut side, 600.0)?;
    let ind = side.indicator_rect(rect, 1).ok_or("indicator")?;
    assert_eq!(ind.height, 40.0);
    assert!(ind.width > 56.0, "pill grows with the label");
    let (_, text) = paint(&side, rect);
    let label = text.iter().find(|t| t.text == "Favorites").ok_or("label")?;
    let icon = text
        .iter()
        .find(|t| t.icon_path == Some(Md3IconPaths::FAVORITE))
        .ok_or("icon")?;
    assert!(label.x > icon.x, "label sits beside the icon");
    // Disabled bar ignores all input and is not focusable.
    let (n, c) = counter();
    let mut off = Md3NavigationBar::new("Disabled", destinations())
        .with_disabled(true)
        .with_on_selected(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut off, 400.0)?;
    let rects = off.item_rects(rect);
    assert_eq!(
        click_center(&mut off, rect, rects[1]),
        EventResponse::Ignored
    );
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert_eq!(n.get(), 0);
    assert!(!off.is_focusable());
    // Idle: a settled bar does not request frames; animation settles.
    let mut bar = Md3NavigationBar::new("Idle", destinations());
    let rect = std_layout(&mut bar, 400.0)?;
    assert!(!bar.tick(FRAME), "idle at rest");
    bar.select(1);
    assert!(bar.tick(FRAME), "indicator moves");
    assert!(settle(&mut bar).is_some());
    assert!(close(bar.indicator_progress(1), 1.0));
    assert!(close(bar.indicator_progress(0), 0.0));
    let _ = rect;
    // Reduced motion: no animation frames at all.
    let mut calm = Md3NavigationBar::new("Calm", destinations());
    std_layout_reduced(&mut calm, 400.0)?;
    calm.select(1);
    assert!(!calm.tick(FRAME));
    assert!(close(calm.indicator_progress(1), 1.0));
    Ok(())
}

fn std_layout_reduced(w: &mut dyn Widget, width: f32) -> Result<LayoutRect, String> {
    layout_with(w, width, Some(true))
}

// ----------------------------------------------------------- navigation rail

#[test]
fn navigation_rail_collapsed_expanded_and_menu_button() -> Result<(), String> {
    let toggles = Rc::new(RefCell::new(Vec::new()));
    let log = toggles.clone();
    let (selections, c) = counter();
    let mut rail = Md3NavigationRail::new("Rail", destinations())
        .with_menu_button(true)
        .with_on_expanded_change(move |e| log.borrow_mut().push(e))
        .with_on_selected(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut rail, 800.0)?;
    assert_eq!(rect.width, 96.0, "collapsed rail width");
    let rects = rail.item_rects(rect);
    assert!(rects.iter().all(|r| r.height >= MIN_TOUCH_TARGET_DP));
    let menu = rail.menu_button_rect(rect).ok_or("menu")?;
    assert!(menu.width >= MIN_TOUCH_TARGET_DP);
    // Selection.
    click_center(&mut rail, rect, rects[1]);
    assert_eq!((selections.get(), rail.selected()), (1, 1));
    // The menu button toggles; callback once per toggle.
    click_center(&mut rail, rect, menu);
    assert_eq!(*toggles.borrow(), vec![true]);
    assert!(rail.is_expanded());
    assert!(settle(&mut rail).is_some());
    let rect = std_layout(&mut rail, 800.0)?;
    assert!(rect.width >= 220.0 && rect.width <= 360.0, "{}", rect.width);
    assert!(close(rail.expansion(), 1.0));
    // Expanded labels sit beside the icons, destinations are 56 dp tall.
    let rects = rail.item_rects(rect);
    assert!(close(rects[0].height, 56.0));
    let (_, text) = paint(&rail, rect);
    let label = text.iter().find(|t| t.text == "Home").ok_or("label")?;
    let icon = text
        .iter()
        .find(|t| t.icon_path == Some(Md3IconPaths::HOME))
        .ok_or("icon")?;
    assert!(label.x > icon.x + 20.0);
    // Keyboard: Up from the first destination reaches the menu button.
    rail.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    rail.handle_event(&key(HOME), rect);
    assert_eq!(rail.focus_index(), 0);
    rail.handle_event(&key(UP), rect);
    let node = rail.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.active_descendant, Some(rail.menu_button_id()));
    rail.handle_event(&key(ENTER), rect);
    assert_eq!(*toggles.borrow(), vec![true, false]);
    rail.handle_event(&key(DOWN), rect);
    rail.handle_event(&key(DOWN), rect);
    assert_eq!(rail.focus_index(), 1);
    // Programmatic changes are silent.
    rail.set_expanded(true);
    assert_eq!(toggles.borrow().len(), 2);
    assert!(settle(&mut rail).is_some());
    // Accessibility.
    let node = rail.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Navigation);
    assert_eq!(node.expanded, Some(true));
    let virtual_nodes = rail.virtual_accessibility_nodes(rect);
    assert_eq!(virtual_nodes.len(), 5, "menu button + 4 destinations");
    assert_eq!(virtual_nodes[0].expanded, Some(true));
    Ok(())
}

#[test]
fn navigation_rail_disabled_reduced_motion_and_idle() -> Result<(), String> {
    let mut rail = Md3NavigationRail::new("Rail", destinations()).with_expanded_width(1000.0);
    std_layout_reduced(&mut rail, 800.0)?;
    rail.set_expanded(true);
    assert!(!rail.tick(FRAME), "reduced motion snaps");
    assert_eq!(rail.expansion(), 1.0);
    assert_eq!(
        rail.expanded_target_width(),
        360.0,
        "clamped to the maximum"
    );
    let narrow = Md3NavigationRail::new("T", destinations()).with_expanded_width(10.0);
    assert_eq!(narrow.expanded_target_width(), 220.0);
    let mut idle = Md3NavigationRail::new("Idle", destinations());
    let rect = std_layout(&mut idle, 800.0)?;
    assert!(!idle.tick(FRAME));
    let (n, c) = counter();
    let mut off = Md3NavigationRail::new("Off", destinations())
        .with_disabled(true)
        .with_menu_button(true)
        .with_on_selected(move |_| c.set(c.get() + 1));
    let rects = off.item_rects(rect);
    assert_eq!(
        click_center(&mut off, rect, rects[0]),
        EventResponse::Ignored
    );
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert_eq!(n.get(), 0);
    assert!(!off.is_focusable());
    Ok(())
}

// ---------------------------------------------------------- navigation drawer

fn drawer_entries() -> Vec<DrawerEntry> {
    vec![
        DrawerEntry::Header("Boxes".into()),
        DrawerEntry::Destination(NavDestination::new("Inbox", Md3IconPaths::HOME)),
        DrawerEntry::Destination(
            NavDestination::new("Sent", Md3IconPaths::ARROW_FORWARD)
                .with_badge(BadgeContent::Count(12)),
        ),
        DrawerEntry::Divider,
        DrawerEntry::Header("Labels".into()),
        DrawerEntry::Destination(NavDestination::new("Folders", Md3IconPaths::FOLDER)),
    ]
}

#[test]
fn standard_drawer_geometry_selection_and_keyboard() -> Result<(), String> {
    let (changes, c) = counter();
    let mut drawer = Md3NavigationDrawer::standard("Drawer", drawer_entries())
        .with_on_selected(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut drawer, 900.0)?;
    assert_eq!(rect.width, 360.0);
    let rects = drawer.item_rects(rect);
    assert_eq!(rects.len(), 3, "headers and dividers are not destinations");
    assert!(rects.iter().all(|r| r.height >= 56.0));
    let (prims, text) = paint(&drawer, rect);
    assert!(prims.len() >= 3);
    assert!(text.iter().any(|t| t.text == "Boxes"), "section header");
    let (_, counts) = paint_overlay(&drawer, rect, rect);
    assert!(counts.iter().any(|t| t.text == "12"), "badge count");
    // Selected indicator is 336 wide (360 - 2 * 12) and 56 tall once settled.
    assert!(settle(&mut drawer).is_some());
    let (prims, _) = paint(&drawer, rect);
    assert!(prims
        .iter()
        .any(|p| close(p.bounds[2], 336.0) && close(p.bounds[3], 56.0)));
    click_center(&mut drawer, rect, rects[2]);
    assert_eq!((changes.get(), drawer.selected()), (1, 2));
    drawer.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    drawer.handle_event(&key(UP), rect);
    drawer.handle_event(&key(ENTER), rect);
    assert_eq!((changes.get(), drawer.selected()), (2, 1));
    assert!(drawer.is_open(), "standard drawer is always open");
    let node = drawer.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Navigation);
    assert_eq!(drawer.virtual_accessibility_nodes(rect).len(), 3);
    assert!(drawer.keyboard_focus_scope().is_none());
    let mut off = Md3NavigationDrawer::standard("Off", drawer_entries()).with_disabled(true);
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert!(!off.is_focusable());
    Ok(())
}

#[test]
fn modal_drawer_scrim_focus_scope_escape_and_selection() -> Result<(), String> {
    let controller = DrawerController::new();
    let (changes, c) = counter();
    let mut drawer = Md3NavigationDrawer::modal("Drawer", drawer_entries(), controller.clone())
        .with_on_selected(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut drawer, 800.0)?;
    assert_eq!(
        (rect.width, rect.height),
        (1.0, 1.0),
        "absolute 1 dp anchor, no flow space"
    );
    assert!(drawer.keyboard_focus_scope().is_none());
    assert!(drawer.accessibility_node(rect).is_none());
    assert!(overlay_hits(&drawer, rect).is_empty());
    assert!(paint_overlay(&drawer, rect, WINDOW).0.is_empty());
    assert!(!drawer.tick(FRAME), "closed drawer is idle");
    // Open: scrim, panel, focus scope and a window-wide hit box.
    controller.open();
    assert!(drawer.tick(FRAME));
    assert!(settle(&mut drawer).is_some());
    let hits = overlay_hits(&drawer, rect);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].is_focusable && hits[0].rect == WINDOW);
    let scope = drawer.keyboard_focus_scope().ok_or("scope")?;
    assert_eq!(scope.owner, drawer.id);
    let (prims, text) = paint_overlay(&drawer, rect, WINDOW);
    assert!(close(prims[0].bg_color[3], 0.32), "scrim 32%");
    assert!(prims
        .iter()
        .any(|p| close(p.bounds[2], 360.0) && close(p.bounds[3], 800.0)));
    assert!(text.iter().any(|t| t.text == "Inbox"));
    let panel = drawer.modal_panel_rect(WINDOW);
    let rects = drawer.item_rects(panel);
    let node = drawer.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.expanded, Some(true));
    // Choosing a destination selects once and closes.
    click_center(&mut drawer, rect, rects[2]);
    assert_eq!((changes.get(), drawer.selected()), (1, 2));
    assert!(!controller.is_open());
    assert!(settle(&mut drawer).is_some());
    assert!(paint_overlay(&drawer, rect, WINDOW).0.is_empty());
    // Escape and a click on the scrim close without selecting.
    controller.open();
    settle(&mut drawer);
    paint_overlay(&drawer, rect, WINDOW);
    assert_eq!(
        drawer.handle_event(&key(ESCAPE), rect),
        EventResponse::Consumed
    );
    assert!(!controller.is_open());
    controller.open();
    settle(&mut drawer);
    paint_overlay(&drawer, rect, WINDOW);
    click(&mut drawer, rect, 700.0, 400.0);
    assert!(!controller.is_open(), "scrim click dismisses");
    assert_eq!(changes.get(), 1);
    controller.open();
    assert!(drawer.dismiss_active_modal());
    assert!(!drawer.dismiss_active_modal());
    // Reduced motion: opens with a short fade, settled within 0.15 s.
    let controller = DrawerController::new();
    let mut calm = Md3NavigationDrawer::modal("Calm", drawer_entries(), controller.clone());
    layout_with(&mut calm, 800.0, Some(true))?;
    controller.open();
    calm.tick(FRAME);
    calm.tick(0.2);
    assert!(!calm.tick(FRAME));
    assert_eq!(calm.reveal_progress(), 1.0);
    Ok(())
}

// ------------------------------------------------------------- bottom sheet

fn bottom_sheet(
    modal: bool,
    controller: SheetController,
    states: Rc<RefCell<Vec<SheetState>>>,
) -> Md3BottomSheet {
    let base = Md3Button::new("Open", ButtonVariant::Filled);
    let content = Md3Text::new("Sheet content");
    let sheet = if modal {
        Md3BottomSheet::modal(base, content, controller)
    } else {
        Md3BottomSheet::standard(base, content, controller)
    };
    sheet
        .with_title("Options")
        .with_on_state_change(move |s| states.borrow_mut().push(s))
}

fn sheet_layout(w: &mut dyn Widget, reduced: Option<bool>) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    engine.reduced_motion = reduced;
    let ctx = CssContext::new(800.0, 800.0);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, 800.0, 800.0)
        .map_err(|e| e.to_string())?;
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or_else(|| "missing layout".to_string())
}

#[test]
fn bottom_sheet_detents_drag_and_state_callbacks() -> Result<(), String> {
    let controller = SheetController::new();
    let states = Rc::new(RefCell::new(Vec::new()));
    let mut sheet = bottom_sheet(true, controller.clone(), states.clone());
    let rect = sheet_layout(&mut sheet, None)?;
    assert_eq!(sheet.detent_height(SheetState::Hidden, WINDOW), 0.0);
    assert_eq!(sheet.detent_height(SheetState::Peek, WINDOW), 56.0);
    assert_eq!(sheet.detent_height(SheetState::Partial, WINDOW), 400.0);
    assert_eq!(sheet.detent_height(SheetState::Expanded, WINDOW), 728.0);
    // Hidden: nothing painted, no hit boxes, no scope, no a11y node.
    assert!(paint_overlay(&sheet, rect, WINDOW).0.is_empty());
    assert!(overlay_hits(&sheet, rect).is_empty());
    assert!(sheet.keyboard_focus_scope().is_none());
    assert!(sheet.accessibility_node(rect).is_none());
    assert!(!sheet.tick(FRAME));
    // Open to the partial detent.
    controller.show();
    assert!(sheet.tick(FRAME));
    assert!(settle(&mut sheet).is_some());
    assert!(close(sheet.current_height(), 400.0));
    let panel = sheet.panel_rect(WINDOW);
    assert!(close(panel.height, 400.0) && close(panel.y, 400.0));
    assert_eq!(panel.width, 640.0, "max width");
    let (prims, _) = paint_overlay(&sheet, rect, WINDOW);
    assert!(close(prims[0].bg_color[3], 0.32), "full scrim at partial");
    let panel_prim = prims
        .iter()
        .find(|p| close(p.bounds[3], 400.0))
        .ok_or("panel")?;
    assert_eq!(panel_prim.corner_radii, [28.0, 28.0, 0.0, 0.0]);
    let handle = prims
        .iter()
        .find(|p| close(p.bounds[2], 32.0) && close(p.bounds[3], 4.0))
        .ok_or("drag handle")?;
    assert!(handle.bg_color[3] < 1.0, "handle uses 40% opacity");
    let handle_rect = sheet.handle_rect(WINDOW);
    assert!(handle_rect.height >= MIN_TOUCH_TARGET_DP);
    // Focus scope and hit boxes (modal): scrim + panel.
    assert!(sheet.keyboard_focus_scope().is_some());
    let hits = overlay_hits(&sheet, rect);
    assert!(hits.iter().any(|h| h.rect == WINDOW));
    assert!(hits.iter().any(|h| h.is_focusable));
    // Drag the handle up: the panel follows the pointer, release snaps.
    let (hx, hy) = center(handle_rect);
    sheet.handle_event(&DomEvent::pointer_down(hx, hy, 0), rect);
    assert!(sheet.is_dragging());
    assert_eq!(sheet.active_capture_widget(), Some(sheet.id()));
    sheet.handle_event(&DomEvent::pointer_move(hx, hy - 150.0), rect);
    assert!(close(sheet.current_height(), 550.0));
    assert!(sheet.tick(FRAME), "dragging keeps frames flowing");
    sheet.handle_event(&DomEvent::pointer_move(hx, hy - 300.0), rect);
    sheet.handle_event(&DomEvent::pointer_up(hx, hy - 300.0, 0), rect);
    assert!(!sheet.is_dragging());
    assert_eq!(*states.borrow(), vec![SheetState::Expanded]);
    assert!(settle(&mut sheet).is_some());
    assert!(close(sheet.current_height(), 728.0));
    // The click that follows a drag is swallowed.
    sheet.handle_event(&DomEvent::click(hx, 70.0), rect);
    assert_eq!(states.borrow().len(), 1);
    // Drag down past the partial detent to hide (modal).
    let handle_rect = sheet.handle_rect(WINDOW);
    let (hx, hy) = center(handle_rect);
    sheet.handle_event(&DomEvent::pointer_down(hx, hy, 0), rect);
    sheet.handle_event(&DomEvent::pointer_move(hx, hy + 400.0), rect);
    sheet.handle_event(&DomEvent::pointer_move(hx, hy + 740.0), rect);
    sheet.handle_event(&DomEvent::pointer_up(hx, hy + 740.0, 0), rect);
    assert_eq!(states.borrow().last(), Some(&SheetState::Hidden));
    assert!(settle(&mut sheet).is_some());
    assert!(!controller.is_open());
    assert!(paint_overlay(&sheet, rect, WINDOW).0.is_empty());
    Ok(())
}

#[test]
fn bottom_sheet_keyboard_escape_scrim_and_a11y() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Partial);
    let states = Rc::new(RefCell::new(Vec::new()));
    let mut sheet = bottom_sheet(true, controller.clone(), states.clone());
    let rect = sheet_layout(&mut sheet, None)?;
    assert!(settle(&mut sheet).is_some());
    paint_overlay(&sheet, rect, WINDOW);
    // Accessibility: dialog, handle button with expanded.
    let node = sheet.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Dialog);
    assert_eq!(node.label.as_deref(), Some("Options"));
    let nodes = sheet.virtual_accessibility_nodes(rect);
    assert_eq!(nodes[0].role, AccessibilityRole::Button);
    assert_eq!(nodes[0].expanded, Some(false));
    // Keyboard: Up expands, Down returns, Enter toggles; callbacks once each.
    sheet.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    sheet.handle_event(&key(UP), rect);
    assert_eq!(controller.state(), SheetState::Expanded);
    sheet.handle_event(&key(UP), rect);
    assert_eq!(states.borrow().len(), 1, "already at the top: no callback");
    sheet.handle_event(&key(DOWN), rect);
    assert_eq!(controller.state(), SheetState::Partial);
    sheet.handle_event(&key(ENTER), rect);
    assert_eq!(controller.state(), SheetState::Expanded);
    assert_eq!(states.borrow().len(), 3);
    // Programmatic changes are silent.
    controller.set_state(SheetState::Partial);
    assert_eq!(states.borrow().len(), 3);
    // Escape and the host dismissal hook close a modal sheet.
    assert_eq!(
        sheet.handle_event(&key(ESCAPE), rect),
        EventResponse::Consumed
    );
    assert_eq!(controller.state(), SheetState::Hidden);
    assert_eq!(states.borrow().last(), Some(&SheetState::Hidden));
    controller.show();
    assert!(sheet.dismiss_active_modal());
    assert_eq!(controller.state(), SheetState::Hidden);
    // Scrim click closes; clicking the panel does not.
    controller.show();
    settle(&mut sheet);
    paint_overlay(&sheet, rect, WINDOW);
    click(&mut sheet, rect, 400.0, 600.0);
    assert!(controller.is_open(), "panel click keeps it open");
    click(&mut sheet, rect, 400.0, 50.0);
    assert!(!controller.is_open(), "scrim click closes");
    Ok(())
}

#[test]
fn standard_bottom_sheet_is_non_modal_and_reduced_motion_is_immediate() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Peek);
    let states = Rc::new(RefCell::new(Vec::new()));
    let mut sheet = bottom_sheet(false, controller.clone(), states.clone());
    let rect = sheet_layout(&mut sheet, Some(true))?;
    assert!(!sheet.tick(FRAME));
    assert!(close(sheet.current_height(), 56.0), "peek shows the handle");
    assert!(sheet.keyboard_focus_scope().is_none(), "no focus trap");
    let (prims, _) = paint_overlay(&sheet, rect, WINDOW);
    assert!(
        prims.iter().all(|p| p.bounds != WINDOW.to_array()),
        "no scrim"
    );
    let hits = overlay_hits(&sheet, rect);
    assert!(
        hits.iter().all(|h| h.rect != WINDOW),
        "base stays interactive"
    );
    let tree = AccessibilityTree::build_from_tree(&sheet, &Default::default());
    assert_eq!(
        A11yQuery::from_tree(tree)
            .by_role(AccessibilityRole::Group)
            .len(),
        1,
        "the panel is a group, not a dialog"
    );
    // Escape does not dismiss a standard sheet; a click outside is ignored.
    assert_eq!(
        sheet.handle_event(&key(ESCAPE), rect),
        EventResponse::Ignored
    );
    assert!(!sheet.dismiss_active_modal());
    assert_eq!(
        sheet.handle_event(&DomEvent::click(10.0, 10.0), rect),
        EventResponse::Ignored
    );
    // Expanding with reduced motion lands in one frame.
    controller.expand();
    assert!(!sheet.tick(FRAME) || !sheet.tick(FRAME));
    assert!(close(sheet.current_height(), 728.0));
    assert!(!sheet.tick(FRAME));
    // Standard sheets stop at the peek detent when stepping down.
    sheet.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    sheet.handle_event(&key(DOWN), rect);
    sheet.handle_event(&key(DOWN), rect);
    sheet.handle_event(&key(DOWN), rect);
    assert_eq!(controller.state(), SheetState::Peek);
    Ok(())
}

// --------------------------------------------------------------- side sheet

fn side_sheet(
    modal: bool,
    controller: SheetController,
    states: Rc<RefCell<Vec<SheetState>>>,
) -> Md3SideSheet {
    let base = Md3Button::new("Filters", ButtonVariant::Outlined);
    let content = Md3Text::new("Filter options");
    let sheet = if modal {
        Md3SideSheet::modal(base, content, controller)
    } else {
        Md3SideSheet::standard(base, content, controller)
    };
    sheet
        .with_title("Filters")
        .with_on_state_change(move |s| states.borrow_mut().push(s))
}

#[test]
fn modal_side_sheet_width_close_button_escape_and_focus() -> Result<(), String> {
    let controller = SheetController::new();
    let states = Rc::new(RefCell::new(Vec::new()));
    let mut sheet = side_sheet(true, controller.clone(), states.clone());
    let rect = sheet_layout(&mut sheet, None)?;
    assert!(paint_overlay(&sheet, rect, WINDOW).0.is_empty());
    assert!(sheet.keyboard_focus_scope().is_none());
    controller.show();
    assert!(sheet.tick(FRAME));
    assert!(settle(&mut sheet).is_some());
    assert!(close(sheet.reveal_progress(), 1.0));
    let panel = sheet.panel_rect(WINDOW);
    assert_eq!((panel.width, panel.height), (400.0, 800.0));
    assert_eq!(panel.x + panel.width, 800.0, "docked to the end edge");
    let narrow = side_sheet(true, SheetController::new(), Rc::default()).with_width(100.0);
    assert_eq!(narrow.panel_rect(WINDOW).width, 256.0, "minimum width");
    let (prims, text) = paint_overlay(&sheet, rect, WINDOW);
    assert!(close(prims[0].bg_color[3], 0.32));
    let body = prims
        .iter()
        .find(|p| close(p.bounds[2], 400.0))
        .ok_or("panel")?;
    assert_eq!(body.corner_radii, [16.0, 0.0, 0.0, 16.0], "inner corners");
    assert!(text.iter().any(|t| t.text == "Filters"), "title");
    assert!(text
        .iter()
        .any(|t| t.icon_path == Some(Md3IconPaths::CLOSE)));
    assert!(sheet.keyboard_focus_scope().is_some());
    assert_eq!(
        sheet.accessibility_node(rect).map(|n| n.role),
        Some(AccessibilityRole::Dialog)
    );
    let close_rect = sheet.close_button_rect(WINDOW);
    assert!(close_rect.width >= MIN_TOUCH_TARGET_DP);
    let nodes = sheet.virtual_accessibility_nodes(rect);
    assert_eq!(nodes[0].label.as_deref(), Some("Close"));
    // Close button: pointer, once.
    click_center(&mut sheet, rect, close_rect);
    assert_eq!(*states.borrow(), vec![SheetState::Hidden]);
    assert!(!controller.is_open());
    assert!(settle(&mut sheet).is_some());
    assert!(paint_overlay(&sheet, rect, WINDOW).0.is_empty());
    // Escape and scrim.
    controller.show();
    settle(&mut sheet);
    paint_overlay(&sheet, rect, WINDOW);
    assert_eq!(
        sheet.handle_event(&key(ESCAPE), rect),
        EventResponse::Consumed
    );
    assert!(!controller.is_open());
    controller.show();
    settle(&mut sheet);
    paint_overlay(&sheet, rect, WINDOW);
    click(&mut sheet, rect, 100.0, 300.0);
    assert!(!controller.is_open(), "scrim click closes");
    assert_eq!(states.borrow().len(), 3);
    // Keyboard activation of the focused close button.
    controller.show();
    settle(&mut sheet);
    paint_overlay(&sheet, rect, WINDOW);
    sheet.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    sheet.handle_event(&key(ENTER), rect);
    assert!(!controller.is_open());
    assert_eq!(states.borrow().len(), 4);
    Ok(())
}

#[test]
fn standard_side_sheet_is_non_modal_and_idle() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Expanded);
    let mut sheet = side_sheet(false, controller.clone(), Rc::default()).with_width(300.0);
    let rect = sheet_layout(&mut sheet, None)?;
    assert!(!sheet.tick(FRAME), "open and settled: idle");
    assert_eq!(sheet.panel_rect(WINDOW).width, 300.0);
    assert!(sheet.keyboard_focus_scope().is_none());
    let (prims, _) = paint_overlay(&sheet, rect, WINDOW);
    assert!(prims.iter().all(|p| p.bounds != WINDOW.to_array()));
    let tree = AccessibilityTree::build_from_tree(&sheet, &Default::default());
    assert_eq!(
        A11yQuery::from_tree(tree)
            .by_role(AccessibilityRole::Group)
            .len(),
        1,
        "the panel is a group, not a dialog"
    );
    assert_eq!(
        sheet.handle_event(&DomEvent::click(10.0, 10.0), rect),
        EventResponse::Ignored,
        "outside clicks reach the base"
    );
    controller.hide();
    assert!(settle(&mut sheet).is_some());
    let mut calm = side_sheet(false, SheetController::new(), Rc::default());
    let controller = calm.controller().clone();
    sheet_layout(&mut calm, Some(true))?;
    controller.show();
    calm.tick(FRAME);
    assert!(!calm.tick(FRAME));
    assert_eq!(calm.reveal_progress(), 1.0);
    Ok(())
}

// ---------------------------------------------------------------- search bar

fn suggestions() -> Vec<ListItem> {
    vec![
        ListItem::new("Apples").with_leading(ListLeading::Icon(Md3IconPaths::SEARCH)),
        ListItem::new("Bananas").with_supporting("Fruits"),
        ListItem::new("Carrots"),
    ]
}

/// The bar kept its 360 dp minimum in a narrower parent and the trailing action
/// was out of the screen.
#[test]
fn search_bar_fits_a_parent_narrower_than_its_minimum() -> Result<(), String> {
    let mut bar = Md3SearchBar::new("Search fruits");
    assert_eq!(std_layout(&mut bar, 264.0)?.width, 264.0);
    assert_eq!(std_layout(&mut bar, 500.0)?.width, 500.0);
    Ok(())
}

#[test]
fn search_bar_collapsed_layout_expand_and_clear() -> Result<(), String> {
    let queries = Rc::new(RefCell::new(Vec::new()));
    let log = queries.clone();
    let (toggles, t) = counter();
    let actions = Rc::new(RefCell::new(Vec::new()));
    let a = actions.clone();
    let mut bar = Md3SearchBar::new("Search fruits")
        .with_suggestions(suggestions())
        .with_actions(vec![SearchAction::icon(Md3IconPaths::MORE_VERT, "More")])
        .with_on_query_change(move |q| log.borrow_mut().push(q.to_string()))
        .with_on_expanded_change(move |_| t.set(t.get() + 1))
        .with_on_action(move |i| a.borrow_mut().push(i));
    let rect = std_layout(&mut bar, 600.0)?;
    assert_eq!(rect.height, 56.0);
    assert!(rect.width >= 360.0 && rect.width <= 720.0);
    let (prims, text) = paint(&bar, rect);
    assert_eq!(prims[0].corner_radii, [28.0; 4], "pill");
    assert!(text.iter().any(|t| t.text == "Search fruits"));
    assert!(text
        .iter()
        .any(|t| t.icon_path == Some(Md3IconPaths::SEARCH)));
    // The trailing action is its own 48 dp target and does not expand the view.
    let nodes = bar.virtual_accessibility_nodes(rect);
    assert_eq!(nodes[0].label.as_deref(), Some("More"));
    assert!(nodes[0].bounds.width >= MIN_TOUCH_TARGET_DP);
    click_center(&mut bar, rect, nodes[0].bounds);
    assert_eq!(*actions.borrow(), vec![0]);
    assert!(!bar.is_expanded());
    // Clicking the field expands it once.
    click(&mut bar, rect, rect.x + 120.0, rect.y + 28.0);
    assert!(bar.is_expanded());
    assert_eq!(toggles.get(), 1);
    assert!(bar.keyboard_focus_scope().is_some());
    assert!(overlay_hits(&bar, rect)[0].is_focusable);
    // Typing edits and reports once per edit.
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    bar.handle_event(&DomEvent::new(DomEventKind::TextInput("ba".into())), rect);
    bar.handle_event(&DomEvent::new(DomEventKind::TextInput("n".into())), rect);
    assert_eq!(bar.query(), "ban");
    assert_eq!(*queries.borrow(), vec!["ba".to_string(), "ban".to_string()]);
    bar.handle_event(&key(BACKSPACE), rect);
    assert_eq!(bar.query(), "ba");
    bar.handle_event(&key(LEFT), rect);
    bar.handle_event(&DomEvent::new(DomEventKind::TextInput("x".into())), rect);
    assert_eq!(bar.query(), "bxa");
    assert_eq!(queries.borrow().len(), 4);
    // Clear button empties the field.
    let (_, text) = paint_overlay(&bar, rect, WINDOW);
    assert!(text
        .iter()
        .any(|t| t.icon_path == Some(Md3IconPaths::CLOSE)));
    let nodes = bar.virtual_accessibility_nodes(rect);
    let clear = nodes
        .iter()
        .find(|n| n.label.as_deref() == Some("Clear"))
        .ok_or("clear")?;
    click_center(&mut bar, rect, clear.bounds);
    assert_eq!(bar.query(), "");
    assert_eq!(queries.borrow().last().map(String::as_str), Some(""));
    // Programmatic setters are silent.
    bar.set_query("kiwi");
    bar.set_suggestions(vec![ListItem::new("Kiwi")]);
    assert_eq!(queries.borrow().len(), 5);
    assert_eq!(bar.suggestion_count(), 1);
    // Escape collapses once.
    assert_eq!(
        bar.handle_event(&key(ESCAPE), rect),
        EventResponse::Consumed
    );
    assert!(!bar.is_expanded());
    assert_eq!(toggles.get(), 2);
    Ok(())
}

#[test]
fn search_view_docked_geometry_suggestions_keyboard_and_pick() -> Result<(), String> {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let log = picked.clone();
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let sub = submitted.clone();
    let mut bar = Md3SearchBar::new("Search")
        .with_suggestions(suggestions())
        .with_on_suggestion(move |i| log.borrow_mut().push(i))
        .with_on_submit(move |q| sub.borrow_mut().push(q.to_string()));
    let rect = std_layout(&mut bar, 600.0)?;
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    bar.handle_event(&key(ENTER), rect);
    assert!(bar.is_expanded());
    overlay_hits(&bar, rect);
    let view = bar.view_rect(rect, WINDOW);
    assert_eq!((view.x, view.y, view.width), (rect.x, rect.y, rect.width));
    // Header 56 + divider 1 + 3 rows (56 + 72 + 56 = 184) < 240.
    assert!(close(view.height, 56.0 + 1.0 + 184.0));
    assert!(settle(&mut bar).is_some());
    let (prims, text) = paint_overlay(&bar, rect, WINDOW);
    assert_eq!(prims[0].corner_radii, [28.0; 4]);
    for name in ["Apples", "Bananas", "Carrots"] {
        assert!(text.iter().any(|t| t.text == name), "{name}");
    }
    // Keyboard: Down enters the list, Up on the first row returns to the field.
    bar.handle_event(&key(DOWN), rect);
    assert_eq!(bar.focused_suggestion(), Some(0));
    bar.handle_event(&key(UP), rect);
    assert_eq!(bar.focused_suggestion(), None);
    bar.handle_event(&key(DOWN), rect);
    bar.handle_event(&key(DOWN), rect);
    assert_eq!(bar.focused_suggestion(), Some(1));
    let node = bar.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::ComboBox);
    assert_eq!(node.expanded, Some(true));
    assert_eq!(node.active_descendant, Some(bar.suggestion_ids()[1]));
    // Enter picks: fills the field, reports once, collapses.
    bar.handle_event(&key(ENTER), rect);
    assert_eq!(*picked.borrow(), vec![1]);
    assert_eq!(bar.query(), "Bananas");
    assert!(!bar.is_expanded());
    assert!(submitted.borrow().is_empty());
    // Enter in the field submits the query once and collapses.
    bar.handle_event(&key(ENTER), rect);
    assert!(bar.is_expanded());
    bar.handle_event(&key(ENTER), rect);
    assert_eq!(*submitted.borrow(), vec!["Bananas".to_string()]);
    assert!(!bar.is_expanded());
    // Pointer pick on a suggestion row.
    bar.set_expanded(true);
    overlay_hits(&bar, rect);
    let rows: Vec<_> = bar
        .virtual_accessibility_nodes(rect)
        .into_iter()
        .filter(|n| n.role == AccessibilityRole::ListItem)
        .collect();
    assert_eq!(rows.len(), 3);
    click_center(&mut bar, rect, rows[2].bounds);
    assert_eq!(*picked.borrow(), vec![1, 2]);
    assert!(!bar.is_expanded());
    // Light dismiss.
    bar.set_expanded(true);
    overlay_hits(&bar, rect);
    click(&mut bar, rect, 700.0, 700.0);
    assert!(!bar.is_expanded());
    assert!(settle(&mut bar).is_some());
    Ok(())
}

#[test]
fn search_view_full_screen_disabled_and_idle() -> Result<(), String> {
    let mut bar = Md3SearchBar::new("Search")
        .with_variant(SearchViewVariant::FullScreen)
        .with_suggestions(suggestions());
    let rect = std_layout(&mut bar, 600.0)?;
    assert!(!bar.tick(FRAME), "collapsed bar is idle");
    bar.set_expanded(true);
    overlay_hits(&bar, rect);
    assert_eq!(bar.view_rect(rect, WINDOW), WINDOW);
    let (_, text) = paint_overlay(&bar, rect, WINDOW);
    assert!(text
        .iter()
        .any(|t| t.icon_path == Some(Md3IconPaths::ARROW_BACK)));
    let back = bar
        .virtual_accessibility_nodes(rect)
        .into_iter()
        .find(|n| n.label.as_deref() == Some("Back"))
        .ok_or("back")?;
    assert!(back.bounds.width >= MIN_TOUCH_TARGET_DP);
    assert_eq!(bar.list_area(rect, WINDOW).y, 72.0 + 1.0);
    click_center(&mut bar, rect, back.bounds);
    assert!(!bar.is_expanded());
    assert!(settle(&mut bar).is_some());
    let (n, c) = counter();
    let mut off = Md3SearchBar::new("Off")
        .with_disabled(true)
        .with_on_expanded_change(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut off, 600.0)?;
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    click(&mut off, rect, rect.x + 100.0, rect.y + 20.0);
    assert_eq!(n.get(), 0);
    assert!(!off.is_focusable());
    // Reduced motion: opens with a short fade, settled within 0.15 s.
    let mut calm = Md3SearchBar::new("Calm");
    let rect = layout_with(&mut calm, 600.0, Some(true))?;
    click(&mut calm, rect, rect.x + 100.0, rect.y + 20.0);
    calm.tick(FRAME);
    calm.tick(0.2);
    assert!(!calm.tick(FRAME));
    assert_eq!(calm.reveal_progress(), 1.0);
    Ok(())
}

// ------------------------------------------------------------------ FAB menu

fn fab_items() -> Vec<FabMenuItem> {
    vec![
        FabMenuItem::new("Document", Md3IconPaths::EDIT),
        FabMenuItem::new("Folder", Md3IconPaths::FOLDER).with_disabled(true),
        FabMenuItem::new("Photo", Md3IconPaths::PERSON),
    ]
}

#[test]
fn fab_menu_opens_selects_once_and_closes() -> Result<(), String> {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let log = picked.clone();
    let (toggles, t) = counter();
    let mut fab = Md3FabMenu::new("Create", Md3IconPaths::ADD, fab_items())
        .with_on_select(move |i| log.borrow_mut().push(i))
        .with_on_expanded_change(move |_| t.set(t.get() + 1));
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(800.0, 800.0);
    let node = fab.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, 800.0, 800.0)
        .map_err(|e| e.to_string())?;
    let layout = engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or("layout")?;
    assert_eq!((layout.width, layout.height), (56.0, 56.0));
    // Place the FAB near the bottom end of the window.
    let rect = LayoutRect::new(720.0, 720.0, 56.0, 56.0);
    assert!(!fab.tick(FRAME), "closed: idle");
    let (_, text) = paint(&fab, rect);
    assert!(text.iter().any(|t| t.icon_path == Some(Md3IconPaths::ADD)));
    assert!(overlay_hits(&fab, rect).is_empty());
    assert_eq!(click_center(&mut fab, rect, rect), EventResponse::Consumed);
    assert!(fab.is_expanded());
    assert_eq!(toggles.get(), 1);
    assert!(fab.keyboard_focus_scope().is_some());
    assert!(overlay_hits(&fab, rect)[0].is_focusable);
    assert!(settle(&mut fab).is_some());
    // Items are 56 dp pills above the FAB, aligned to its end edge.
    let items = fab.item_rects(rect, WINDOW);
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|r| r.height == 56.0));
    assert!(items.iter().all(|r| close(r.x + r.width, 776.0)));
    assert!(items[2].y + items[2].height <= rect.y - 8.0 + 0.01);
    assert!(close(items[1].y - (items[0].y + items[0].height), 4.0));
    let (prims, text) = paint_overlay(&fab, rect, WINDOW);
    assert!(prims.len() >= 3);
    assert!(text.iter().any(|t| t.text == "Document"));
    let (_, text) = paint(&fab, rect);
    assert!(text
        .iter()
        .any(|t| t.icon_path == Some(Md3IconPaths::CLOSE)));
    // Disabled items do nothing.
    click_center(&mut fab, rect, items[1]);
    assert!(picked.borrow().is_empty());
    assert!(fab.is_expanded());
    // Picking closes once.
    click_center(&mut fab, rect, items[2]);
    assert_eq!(*picked.borrow(), vec![2]);
    assert!(!fab.is_expanded());
    assert_eq!(toggles.get(), 2);
    assert!(settle(&mut fab).is_some());
    Ok(())
}

#[test]
fn fab_menu_keyboard_escape_light_dismiss_a11y_and_reduced_motion() -> Result<(), String> {
    let picked = Rc::new(RefCell::new(Vec::new()));
    let log = picked.clone();
    let mut fab = Md3FabMenu::new("Create", Md3IconPaths::ADD, fab_items())
        .with_on_select(move |i| log.borrow_mut().push(i));
    let rect = LayoutRect::new(720.0, 720.0, 56.0, 56.0);
    fab.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    fab.handle_event(&key(ENTER), rect);
    assert!(fab.is_expanded());
    overlay_hits(&fab, rect);
    // Down goes to the item nearest the FAB; Up skips the disabled one.
    fab.handle_event(&key(DOWN), rect);
    assert_eq!(fab.highlighted(), Some(0));
    fab.handle_event(&key(END), rect);
    assert_eq!(fab.highlighted(), Some(2));
    fab.handle_event(&key(UP), rect);
    assert_eq!(fab.highlighted(), Some(0), "disabled item skipped");
    let node = fab.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Button);
    assert_eq!(node.expanded, Some(true));
    assert_eq!(node.active_descendant, Some(fab.item_ids()[0]));
    // APG menu button: the items nest in the `Menu` the FAB controls.
    let nodes = fab.virtual_accessibility_nodes(rect);
    assert_eq!(nodes.len(), 4);
    assert_eq!(nodes[0].role, AccessibilityRole::Menu);
    assert_eq!(node.controls, vec![nodes[0].id]);
    let items = &nodes[1..];
    assert!(items.iter().all(|n| n.role == AccessibilityRole::MenuItem));
    assert!(items.iter().all(|n| n.virtual_parent == Some(nodes[0].id)));
    assert!(items[1].is_disabled);
    crate::support::A11yQuery::of_widget(&fab, rect).assert_tree_valid()?;
    fab.handle_event(&key(SPACE), rect);
    assert_eq!(*picked.borrow(), vec![0]);
    assert!(!fab.is_expanded());
    // Escape and outside clicks close.
    fab.handle_event(&key(ENTER), rect);
    assert_eq!(
        fab.handle_event(&key(ESCAPE), rect),
        EventResponse::Consumed
    );
    assert!(!fab.is_expanded());
    fab.set_expanded(true);
    overlay_hits(&fab, rect);
    click(&mut fab, rect, 100.0, 100.0);
    assert!(!fab.is_expanded());
    assert_eq!(picked.borrow().len(), 1);
    fab.set_expanded(true);
    assert!(fab.dismiss_active_modal());
    assert!(!fab.dismiss_active_modal());
    // Disabled FAB ignores input.
    let mut off = Md3FabMenu::new("Create", Md3IconPaths::ADD, fab_items()).with_disabled(true);
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert!(!off.is_focusable());
    // Reduced motion: opens with a short fade, settled within 0.15 s.
    let mut calm = Md3FabMenu::new("Create", Md3IconPaths::ADD, fab_items());
    layout_with(&mut calm, 800.0, Some(true))?;
    calm.set_expanded(true);
    calm.tick(FRAME);
    calm.tick(0.2);
    assert!(!calm.tick(FRAME));
    assert_eq!(calm.reveal_progress(), 1.0);
    Ok(())
}

// ------------------------------------------------------------ floating toolbar

fn toolbar_actions() -> Vec<ToolbarAction> {
    vec![
        ToolbarAction::new("Edit", Md3IconPaths::EDIT),
        ToolbarAction::new("Favorite", Md3IconPaths::FAVORITE).toggleable(false),
        ToolbarAction::new("Delete", Md3IconPaths::DELETE).with_disabled(true),
        ToolbarAction::new("Share", Md3IconPaths::SHARE),
    ]
}

#[test]
fn floating_toolbar_layout_actions_toggles_and_fab() -> Result<(), String> {
    let actions = Rc::new(RefCell::new(Vec::new()));
    let a = actions.clone();
    let toggles = Rc::new(RefCell::new(Vec::new()));
    let tg = toggles.clone();
    let (fab_clicks, f) = counter();
    let mut bar = Md3FloatingToolbar::new("Editing", toolbar_actions())
        .with_fab(Md3IconPaths::ADD, "New")
        .with_on_action(move |i| a.borrow_mut().push(i))
        .with_on_toggle(move |i, on| tg.borrow_mut().push((i, on)))
        .with_on_fab(move || f.set(f.get() + 1));
    let rect = std_layout(&mut bar, 800.0)?;
    assert_eq!(rect.height, 64.0);
    let container = bar.container_rect(rect);
    // 4 actions of 48 dp, 4 dp apart, 8 dp padding on both ends.
    assert!(close(container.width, 8.0 * 2.0 + 4.0 * 48.0 + 3.0 * 4.0));
    assert_eq!(container.height, 64.0);
    let rects = bar.action_rects(rect);
    assert!(rects.iter().all(|r| r.width == 48.0 && r.height == 48.0));
    assert!(close(rects[1].x - (rects[0].x + 48.0), 4.0));
    let fab = bar.fab_rect(rect).ok_or("fab")?;
    assert_eq!((fab.width, fab.height), (56.0, 56.0));
    assert!(fab.x >= container.x + container.width);
    // Plain action, toggle, disabled action and FAB.
    click_center(&mut bar, rect, rects[0]);
    click_center(&mut bar, rect, rects[1]);
    click_center(&mut bar, rect, rects[1]);
    click_center(&mut bar, rect, rects[2]);
    click_center(&mut bar, rect, fab);
    assert_eq!(*actions.borrow(), vec![0]);
    assert_eq!(*toggles.borrow(), vec![(1, true), (1, false)]);
    assert_eq!(fab_clicks.get(), 1);
    // Keyboard: arrows skip the disabled action; Enter activates.
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    bar.handle_event(&key(HOME), rect);
    assert_eq!(bar.focus_index(), 0);
    bar.handle_event(&key(RIGHT), rect);
    bar.handle_event(&key(RIGHT), rect);
    assert_eq!(bar.focus_index(), 3);
    bar.handle_event(&key(RIGHT), rect);
    assert_eq!(bar.focus_index(), 4, "the FAB is part of the tab stop");
    bar.handle_event(&key(SPACE), rect);
    assert_eq!(fab_clicks.get(), 2);
    bar.handle_event(&key(LEFT), rect);
    bar.handle_event(&key(ENTER), rect);
    assert_eq!(actions.borrow().len(), 2);
    // Programmatic toggle is silent.
    bar.set_selected(1, true);
    assert_eq!(toggles.borrow().len(), 2);
    // Standard colors: selected toggle uses secondary_container.
    let (prims, text) = paint(&bar, rect);
    let theme = ThemeManager::default();
    let container_color = theme.scheme().secondary_container.to_linear_f32_rgba();
    assert!(prims.iter().any(|p| p.bg_color == container_color));
    assert!(text.iter().any(|t| t.icon_path == Some(Md3IconPaths::ADD)));
    // Accessibility.
    let node = bar.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Toolbar);
    let nodes = bar.virtual_accessibility_nodes(rect);
    assert_eq!(nodes.len(), 5);
    assert_eq!(
        nodes[1]
            .toggled
            .map(|t| t == iron_engine_ui::core::accessibility::AccessibleToggled::True),
        Some(true)
    );
    assert!(nodes[2].is_disabled);
    assert_eq!(nodes[4].label.as_deref(), Some("New"));
    Ok(())
}

#[test]
fn floating_toolbar_vertical_vibrant_collapse_and_disabled() -> Result<(), String> {
    let mut bar = Md3FloatingToolbar::new("Vertical", toolbar_actions())
        .with_orientation(ToolbarOrientation::Vertical)
        .with_variant(ToolbarVariant::Vibrant)
        .with_fab(Md3IconPaths::ADD, "New");
    let rect = std_layout(&mut bar, 800.0)?;
    assert!(rect.width >= 64.0 && rect.height > rect.width);
    let rects = bar.action_rects(rect);
    assert!(rects[1].y > rects[0].y && close(rects[1].x, rects[0].x));
    let (prims, _) = paint(&bar, rect);
    let vibrant = ThemeManager::default()
        .scheme()
        .primary_container
        .to_linear_f32_rgba();
    assert!(prims.iter().any(|p| p.bg_color == vibrant));
    // Vertical keyboard axis.
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    bar.handle_event(&key(DOWN), rect);
    assert_eq!(bar.focus_index(), 1);
    assert_eq!(bar.handle_event(&key(RIGHT), rect), EventResponse::Ignored);
    // Collapsing animates the size down to the FAB alone, then rests.
    let before = bar.size();
    bar.set_expanded(false);
    assert!(bar.tick(FRAME));
    assert!(settle(&mut bar).is_some());
    let after = bar.size();
    assert!(after.1 < before.1);
    assert!(close(bar.expansion(), 0.0));
    assert!(close(after.1, 56.0), "only the FAB remains: {after:?}");
    bar.set_expanded(true);
    assert!(settle(&mut bar).is_some());
    assert!(close(bar.expansion(), 1.0));
    // Disabled toolbar ignores input.
    let (n, c) = counter();
    let mut off = Md3FloatingToolbar::new("Off", toolbar_actions())
        .with_disabled(true)
        .with_on_action(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut off, 800.0)?;
    let rects = off.action_rects(rect);
    assert_eq!(
        click_center(&mut off, rect, rects[0]),
        EventResponse::Ignored
    );
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert_eq!(n.get(), 0);
    assert!(!off.is_focusable());
    // Reduced motion collapses without frames.
    let mut calm =
        Md3FloatingToolbar::new("Calm", toolbar_actions()).with_fab(Md3IconPaths::ADD, "New");
    layout_with(&mut calm, 800.0, Some(true))?;
    calm.set_expanded(false);
    assert!(!calm.tick(FRAME));
    assert_eq!(calm.expansion(), 0.0);
    let mut idle = Md3FloatingToolbar::new("Idle", toolbar_actions());
    std_layout(&mut idle, 800.0)?;
    assert!(!idle.tick(FRAME));
    Ok(())
}

// ------------------------------------------------------ pipeline integration

fn render_hits(root: &mut Box<dyn Widget>) -> (Vec<WidgetHitBox>, LayoutBoxes) {
    use iron_engine_ui::core::widget::RenderOutput;
    let theme = ThemeManager::default();
    let mut engine = LayoutEngine::new();
    let mut hits: Vec<WidgetHitBox> = Vec::new();
    let mut boxes = LayoutBoxes::default();
    let (mut a, mut b, mut c, mut d) = (vec![], vec![], vec![], vec![]);
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(800.0, 800.0),
        &theme,
        800.0,
        800.0,
        &mut RenderOutput::new(&mut a, &mut b, &mut c, &mut d, &mut hits, &mut boxes),
    );
    (hits, boxes)
}

#[test]
fn modal_sheet_content_receives_input_through_the_real_pipeline() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Partial);
    let button = Md3Button::new("Confirm", ButtonVariant::Filled);
    let button_id = button.id;
    let mut root: Box<dyn Widget> = Box::new(Md3BottomSheet::modal(
        Md3Button::new("Base", ButtonVariant::Outlined),
        button,
        controller.clone(),
    ));
    let (hits, _) = render_hits(&mut root);
    let scrim = hits.iter().position(|h| h.rect == WINDOW);
    let content = hits.iter().position(|h| h.id == button_id);
    let (Some(scrim), Some(content)) = (scrim, content) else {
        return Err(format!("scrim and content hit boxes expected: {hits:?}"));
    };
    assert!(
        (hits[content].z_layer, content) > (hits[scrim].z_layer, scrim),
        "content sits above the scrim"
    );
    let scope = root.keyboard_focus_scope();
    assert!(scope.is_some_and(|s| s.members.contains(&button_id)));
    controller.hide();
    root.tick(FRAME);
    assert!(root.keyboard_focus_scope().is_none());
    Ok(())
}

#[test]
fn navigation_search_and_toolbar_survive_a_full_render_pass() {
    let controller = DrawerController::new();
    let mut column = FlexContainer::col();
    column.style.width = CssValue::Percent(100.0);
    column.add_child(Md3NavigationBar::new("Bar", destinations()));
    column.add_child(Md3SearchBar::new("Search").with_suggestions(suggestions()));
    column.add_child(
        Md3FloatingToolbar::new("Actions", toolbar_actions()).with_fab(Md3IconPaths::ADD, "New"),
    );
    column.add_child(Md3FabMenu::new("Create", Md3IconPaths::ADD, fab_items()));
    column.add_child(Md3NavigationDrawer::modal(
        "Drawer",
        drawer_entries(),
        controller.clone(),
    ));
    let mut root: Box<dyn Widget> = Box::new(column);
    let (hits, boxes) = render_hits(&mut root);
    assert!(hits.iter().all(|h| h.rect.width >= 0.0));
    assert!(boxes.len() >= 5);
    controller.open();
    root.tick(FRAME);
    let (hits, _) = render_hits(&mut root);
    assert!(
        hits.iter().any(|h| h.is_focusable && h.rect.width >= 799.0),
        "{:?}",
        hits.iter().filter(|h| h.is_focusable).collect::<Vec<_>>()
    );
    assert!(root.keyboard_focus_scope().is_some());
    assert!(root.dismiss_active_modal());
    assert!(root.keyboard_focus_scope().is_none());
}

// ------------------------------------------------------------ date range picker

fn day_rect(picker: &Md3DateRangePicker, rect: LayoutRect, label: &str) -> Option<LayoutRect> {
    picker
        .virtual_accessibility_nodes(rect)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(label))
        .map(|n| n.bounds)
}

#[test]
fn date_range_picker_layout_selection_steps_and_callbacks() -> Result<(), String> {
    use iron_engine_ui::widgets::pickers::CalendarLocale;
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let mut picker = Md3DateRangePicker::new(2026, 10)
        .with_locale(CalendarLocale::pt_br())
        .with_today(md3_design::motion::CalendarDate::new(2026, 10, 21))
        .with_on_range_change(move |s, e| {
            sink.borrow_mut()
                .push(((s.day, s.month), e.map(|d| (d.day, d.month))));
        });
    let rect = std_layout(&mut picker, 800.0)?;
    // The days are read with the long date, as in Md3DatePicker.
    let pt = CalendarLocale::pt_br();
    let long = |day: u8| {
        DateFormat::long(&pt).format(md3_design::motion::CalendarDate::new(2026, 10, day))
    };
    assert_eq!(rect.width, 360.0, "capped at the 360 dp container");
    // Header = LabelLarge (20) + HeadlineSmall (32) + 2 × 8 dp.
    assert!(close(rect.height, 68.0 + 56.0 + 40.0 + 6.0 * 48.0 + 12.0));
    let a = day_rect(&picker, rect, &long(5)).ok_or("day 5")?;
    assert!(a.height >= MIN_TOUCH_TARGET_DP && a.width >= MIN_TOUCH_TARGET_DP);
    // First click: start only.
    click_center(&mut picker, rect, a);
    assert_eq!(*log.borrow(), vec![((5, 10), None)]);
    // Second click: end; the days between become selected cells.
    let b = day_rect(&picker, rect, &long(12)).ok_or("day 12")?;
    click_center(&mut picker, rect, b);
    assert_eq!(log.borrow().len(), 2);
    assert_eq!(log.borrow()[1], ((5, 10), Some((12, 10))));
    let nodes = picker.virtual_accessibility_nodes(rect);
    let selected = nodes.iter().filter(|n| n.selected == Some(true)).count();
    assert_eq!(selected, 8, "5..=12 inclusive");
    // Third click restarts; an earlier day also restarts.
    click_center(&mut picker, rect, a);
    assert_eq!(log.borrow().last(), Some(&((5, 10), None)));
    let before = day_rect(&picker, rect, &long(2)).ok_or("day 2")?;
    click_center(&mut picker, rect, before);
    assert_eq!(log.borrow().last(), Some(&((2, 10), None)));
    // The same day makes a one-day range.
    click_center(&mut picker, rect, before);
    assert_eq!(log.borrow().last(), Some(&((2, 10), Some((2, 10)))));
    // Painting: endpoints are circles of 40 dp, the band uses secondary_container.
    picker.set_range(
        Some(md3_design::motion::CalendarDate::new(2026, 10, 5)),
        Some(md3_design::motion::CalendarDate::new(2026, 10, 12)),
    );
    let (prims, text) = paint(&picker, rect);
    let band = ThemeManager::default()
        .scheme()
        .secondary_container
        .to_linear_f32_rgba();
    assert!(prims.iter().any(|p| p.bg_color == band));
    assert!(prims
        .iter()
        .any(|p| close(p.bounds[2], 40.0) && p.corner_radii == [20.0; 4]));
    assert!(text.iter().any(|t| t.text == "05/10/2026 – 12/10/2026"));
    assert!(text.iter().any(|t| t.text == "Outubro 2026"));
    // Programmatic changes are silent.
    assert_eq!(log.borrow().len(), 5);
    assert!(!picker.tick(FRAME));
    // Accessibility.
    let node = picker.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Group);
    assert!(nodes.iter().any(|n| n.role == AccessibilityRole::GridCell));
    let buttons = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::Button)
        .count();
    assert_eq!(buttons, 2);
    Ok(())
}

#[test]
fn date_range_picker_month_navigation_keyboard_and_disabled() -> Result<(), String> {
    let months = Rc::new(RefCell::new(Vec::new()));
    let m = months.clone();
    let (picks, c) = counter();
    let mut picker = Md3DateRangePicker::new(2026, 12)
        .with_on_month_change(move |y, mo| m.borrow_mut().push((y, mo)))
        .with_on_range_change(move |_, _| c.set(c.get() + 1));
    let rect = std_layout(&mut picker, 800.0)?;
    // Month buttons wrap the year; both are 48 dp targets.
    let next = picker.next_rect(rect);
    assert!(next.width >= MIN_TOUCH_TARGET_DP && next.height >= MIN_TOUCH_TARGET_DP);
    click_center(&mut picker, rect, next);
    assert_eq!(picker.displayed_month(), (2027, 1));
    let previous = picker.previous_rect(rect);
    click_center(&mut picker, rect, previous);
    assert_eq!(picker.displayed_month(), (2026, 12));
    assert_eq!(*months.borrow(), vec![(2027, 1), (2026, 12)]);
    picker.set_month(2026, 2);
    assert_eq!(months.borrow().len(), 2, "programmatic month is silent");
    // Keyboard: arrows cross month boundaries; Enter picks the focused day.
    picker.set_month(2026, 12);
    picker.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    assert_eq!(picker.focused_date().day, 1);
    picker.handle_event(&key(LEFT), rect);
    assert_eq!(
        (picker.focused_date().month, picker.focused_date().day),
        (11, 30)
    );
    assert_eq!(picker.displayed_month(), (2026, 11));
    picker.handle_event(&key(DOWN), rect);
    assert_eq!(
        (picker.focused_date().month, picker.focused_date().day),
        (12, 7)
    );
    picker.handle_event(&key(UP), rect);
    picker.handle_event(&key(ENTER), rect);
    assert_eq!(picks.get(), 1);
    assert_eq!(picker.start().map(|d| (d.month, d.day)), Some((11, 30)));
    picker.handle_event(&key(34), rect);
    assert_eq!(picker.displayed_month(), (2026, 12));
    picker.handle_event(&key(HOME), rect);
    picker.handle_event(&key(SPACE), rect);
    assert_eq!(picks.get(), 2);
    assert!(picker.end().is_some() || picker.start().is_some());
    // Disabled picker ignores everything.
    let (n, c) = counter();
    let mut off = Md3DateRangePicker::new(2026, 10)
        .with_disabled(true)
        .with_on_range_change(move |_, _| c.set(c.get() + 1));
    let rect = std_layout(&mut off, 800.0)?;
    let october_5 = DateFormat::long(&CalendarLocale::default())
        .format(md3_design::motion::CalendarDate::new(2026, 10, 5));
    let day = day_rect(&off, rect, &october_5).ok_or("day")?;
    assert_eq!(click_center(&mut off, rect, day), EventResponse::Ignored);
    assert_eq!(off.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert_eq!(n.get(), 0);
    assert!(!off.is_focusable());
    Ok(())
}

/// An app wraps the sheet content in its own
/// widget that reads the window at every layout (to keep a field above the
/// keyboard). The modal sheet keeps its scrim and a tap outside still closes.
struct ReadsWindow {
    id: WidgetId,
    inner: Box<dyn Widget>,
    seen: Cell<f32>,
}

impl std::fmt::Debug for ReadsWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadsWindow").finish_non_exhaustive()
    }
}

impl Widget for ReadsWindow {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        self.seen.set(ctx.viewport_height);
        self.inner.laid_out(engine, ctx)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        std::slice::from_ref(&self.inner)
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        std::slice::from_mut(&mut self.inner)
    }
}

#[test]
fn a_wrapped_content_keeps_the_scrim_and_the_tap_outside() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Partial);
    let content = ReadsWindow {
        id: WidgetId::next(),
        inner: Box::new(Md3Text::new("Sheet content")),
        seen: Cell::new(0.0),
    };
    let mut sheet = Md3BottomSheet::modal(
        Md3Button::new("Open", ButtonVariant::Filled),
        content,
        controller.clone(),
    );
    let rect = sheet_layout(&mut sheet, None)?;
    settle(&mut sheet);
    let rect = sheet_layout(&mut sheet, None).unwrap_or(rect);
    settle(&mut sheet);
    let (prims, _) = paint_overlay(&sheet, rect, WINDOW);
    assert!(!prims.is_empty(), "the open sheet paints");
    assert!(
        close(prims[0].bg_color[3], 0.32),
        "scrim 32%: {:?}",
        prims[0].bg_color
    );
    click(&mut sheet, rect, 400.0, 50.0);
    assert!(!controller.is_open(), "a tap on the scrim closes");
    Ok(())
}
