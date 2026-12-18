//! Style by interaction state on the navigation components, the toolbars, the
//! FAB menu and the search bar: the same contract the controls keep
//! (`iron-controls/tests/style_by_state.rs`), with the pointer placed on the
//! item under test when it is not at the corner of the widget's box.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::{
    BreadcrumbItem, DrawerEntry, FabMenuItem, Md3Breadcrumb, Md3FabMenu, Md3FloatingToolbar,
    Md3NavigationBar, Md3NavigationDrawer, Md3NavigationRail, Md3SearchBar, Md3Tabs, Md3Toolbar,
    NavDestination, TabItem, TabsVariant, ToolbarAction, ToolbarItem, ToolbarSlot,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::app_style::{FillRole, StateKind, StatePatch, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use state_contract::{keeps_the_state_contract, linear, Make, Stage};

const ICON: &str = "M0 0h24v24H0z";

/// A color no component paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);

fn destinations() -> Vec<NavDestination> {
    ["Home", "Search", "Library"]
        .into_iter()
        .map(|label| NavDestination::new(label, ICON))
        .collect()
}

fn tabs() -> Md3Tabs {
    Md3Tabs::new(
        "Sections",
        vec![
            TabItem::new("One"),
            TabItem::new("Two"),
            TabItem::new("Three"),
        ],
        TabsVariant::Primary,
    )
}

fn breadcrumb() -> Md3Breadcrumb {
    Md3Breadcrumb::new(vec![
        BreadcrumbItem::new("Home"),
        BreadcrumbItem::new("Projects"),
        BreadcrumbItem::new("Detail"),
    ])
}

fn toolbar() -> Md3Toolbar {
    Md3Toolbar::new("Tools")
        .with_item(ToolbarSlot::Start, ToolbarItem::icon("undo", "Undo"))
        .with_item(
            ToolbarSlot::Start,
            ToolbarItem::toggle("bold", "Bold", true),
        )
        .with_item(ToolbarSlot::Start, ToolbarItem::button("Share"))
}

fn floating() -> Md3FloatingToolbar {
    Md3FloatingToolbar::new(
        "Actions",
        vec![
            ToolbarAction::new("Undo", ICON),
            ToolbarAction::new("Bold", ICON).toggleable(true),
        ],
    )
    .with_fab(ICON, "Add")
}

fn fab_menu() -> Md3FabMenu {
    Md3FabMenu::new(
        "Create",
        ICON,
        vec![
            FabMenuItem::new("Note", ICON),
            FabMenuItem::new("Photo", ICON),
        ],
    )
}

fn center(r: LayoutRect) -> (f32, f32) {
    (r.x + r.width * 0.5, r.y + r.height * 0.5)
}

fn of<T: 'static>(stage: &Stage) -> &T {
    stage
        .root
        .as_any()
        .downcast_ref::<T>()
        .expect("the widget under test")
}

fn main_pass(stage: &Stage, theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
    stage.paint_all(theme)
}

/// The overlay pass of a widget anchored at its box, in the test window.
fn overlay_pass(stage: &Stage, theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
    let (width, height) = iron_engine_core::testing::FRAME_SIZE;
    let mut out = Vec::new();
    stage.root.render_overlay(
        stage.rect,
        LayoutRect::new(0.0, 0.0, width, height),
        theme,
        &mut out,
    );
    out
}

type Paint = dyn Fn(&Stage, &ThemeManager) -> Vec<GpuPrimitiveInstance>;

/// The shared contract (`keeps_the_state_contract`) with the pointer at the
/// point `at` gives and the primitives read with `paint`:
///
/// 1. With no state patch for `slot` the component paints the same, at rest,
///    hovered and pressed, as under a theme that styles another slot.
/// 2. A hover patch of the theme for `slot` fades in (the first frame does
///    not show the patch color yet), settles on the patch and goes away when
///    the pointer leaves.
fn keeps_the_contract_at(
    name: &str,
    slot: StyleSlot,
    make: &dyn Fn() -> Box<dyn Widget>,
    at: &dyn Fn(&Stage) -> (f32, f32),
    paint: &Paint,
) {
    let plain = ThemeManager::default();
    let mut other = ThemeManager::default();
    other.set_slot_state(
        StyleSlot::Card,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Error),
    );
    let mut a = Stage::boxed(make(), &plain);
    let mut b = Stage::boxed(make(), &other);
    for step in 0..3 {
        for stage in [&mut a, &mut b] {
            let (x, y) = at(stage);
            match step {
                0 => {}
                1 => stage.send(DomEvent::pointer_move(x, y)),
                _ => stage.send(DomEvent::pointer_down(x, y, 0)),
            }
            stage.root.tick(0.016);
        }
        assert_eq!(paint(&a, &plain), paint(&b, &other), "{name}: step {step}");
    }

    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, StateKind::Hovered, StatePatch::NONE.fill_color(PROBE));
    let shows = |stage: &Stage| {
        paint(stage, &theme)
            .iter()
            .any(|p| p.bg_color == linear(PROBE))
    };
    let mut stage = Stage::boxed(make(), &theme);
    let rest = paint(&stage, &theme);
    assert!(!shows(&stage), "{name}: the probe shows at rest");
    let (x, y) = at(&stage);
    stage.send(DomEvent::pointer_move(x, y));
    stage.root.tick(0.016);
    assert!(
        !shows(&stage),
        "{name}: no fade, the patch shows on the first frame"
    );
    assert_ne!(
        paint(&stage, &theme),
        rest,
        "{name}: the hover changed nothing"
    );
    stage.settle();
    assert!(shows(&stage), "{name}: the hover patch does not show");
    // The patch is on the hovered item only: one primitive carries it.
    let painted = paint(&stage, &theme);
    let hits: Vec<_> = painted
        .iter()
        .filter(|p| p.bg_color == linear(PROBE))
        .collect();
    assert_eq!(hits.len(), 1, "{name}: the patch shows on one item");
    let b = hits.first().expect("one item with the patch").bounds;
    assert!(
        x >= b[0] && x <= b[0] + b[2] && y >= b[1] && y <= b[1] + b[3],
        "{name}: the patch is not under the pointer: {b:?} vs ({x}, {y})"
    );
    stage.leave();
    stage.settle();
    assert_eq!(paint(&stage, &theme), rest, "{name}: back at rest");
}

#[test]
fn controls_at_the_corner_of_their_box_keep_the_state_contract() {
    let cases: Vec<(&str, StyleSlot, Make)> = vec![
        (
            "search bar",
            StyleSlot::SearchBar,
            Box::new(|| Box::new(Md3SearchBar::new("Search"))),
        ),
        (
            "fab menu button",
            StyleSlot::Fab,
            Box::new(|| Box::new(fab_menu())),
        ),
        (
            "navigation bar, selected destination",
            StyleSlot::NavigationItem,
            Box::new(|| Box::new(Md3NavigationBar::new("Main", destinations()))),
        ),
        (
            "navigation bar, unselected destination",
            StyleSlot::NavigationItem,
            Box::new(|| Box::new(Md3NavigationBar::new("Main", destinations()).with_selected(2))),
        ),
        (
            "tabs, selected tab",
            StyleSlot::Tab,
            Box::new(|| Box::new(tabs())),
        ),
        (
            "tabs, unselected tab",
            StyleSlot::Tab,
            Box::new(|| Box::new(tabs().with_selected(1))),
        ),
    ];
    for (name, slot, make) in &cases {
        keeps_the_state_contract(name, *slot, make.as_ref());
    }
}

#[test]
fn navigation_rail_destinations_keep_the_state_contract() {
    for (name, index) in [("selected", 0), ("unselected", 1)] {
        keeps_the_contract_at(
            &format!("navigation rail, {name} destination"),
            StyleSlot::NavigationItem,
            &|| Box::new(Md3NavigationRail::new("Main", destinations())),
            &|stage| center(of::<Md3NavigationRail>(stage).item_rects(stage.rect)[index]),
            &main_pass,
        );
    }
}

#[test]
fn navigation_drawer_destinations_keep_the_state_contract() {
    let make = || -> Box<dyn Widget> {
        Box::new(Md3NavigationDrawer::standard(
            "Main",
            destinations()
                .into_iter()
                .map(DrawerEntry::Destination)
                .collect(),
        ))
    };
    for (name, index) in [("selected", 0), ("unselected", 2)] {
        keeps_the_contract_at(
            &format!("navigation drawer, {name} destination"),
            StyleSlot::NavigationItem,
            &make,
            &|stage| center(of::<Md3NavigationDrawer>(stage).item_rects(stage.rect)[index]),
            &main_pass,
        );
    }
}

#[test]
fn breadcrumb_stops_keep_the_state_contract() {
    // The first link, and the current page (the last stop, the selected one).
    for (name, x) in [("link", 12.0), ("current page", -1.0)] {
        keeps_the_contract_at(
            &format!("breadcrumb, {name}"),
            StyleSlot::Breadcrumb,
            &|| Box::new(breadcrumb()),
            &|stage| {
                if x >= 0.0 {
                    return (stage.rect.x + x, stage.rect.y + stage.rect.height * 0.5);
                }
                // The current page is the last stop painted: found by its
                // accessibility node.
                let nodes = stage.root.virtual_accessibility_nodes(stage.rect);
                let last = nodes.last().expect("the trail has stops");
                center(last.bounds)
            },
            &main_pass,
        );
    }
}

#[test]
fn toolbar_items_keep_the_state_contract() {
    for (name, index) in [("icon", 0), ("toggle on", 1), ("text button", 2)] {
        keeps_the_contract_at(
            &format!("toolbar, {name}"),
            StyleSlot::ToolbarItem,
            &|| Box::new(toolbar()),
            &|stage| center(of::<Md3Toolbar>(stage).arrange(stage.rect).rects[index]),
            &main_pass,
        );
    }
}

#[test]
fn floating_toolbar_actions_and_fab_keep_the_state_contract() {
    for (name, index) in [("action", 0), ("toggle on", 1)] {
        keeps_the_contract_at(
            &format!("floating toolbar, {name}"),
            StyleSlot::ToolbarItem,
            &|| Box::new(floating()),
            &|stage| center(of::<Md3FloatingToolbar>(stage).action_rects(stage.rect)[index]),
            &main_pass,
        );
    }
    keeps_the_contract_at(
        "floating toolbar, fab",
        StyleSlot::Fab,
        &|| Box::new(floating()),
        &|stage| {
            center(
                of::<Md3FloatingToolbar>(stage)
                    .fab_rect(stage.rect)
                    .expect("the toolbar has a fab"),
            )
        },
        &main_pass,
    );
}

#[test]
fn fab_menu_items_keep_the_state_contract() {
    keeps_the_contract_at(
        "fab menu item",
        StyleSlot::ToolbarItem,
        &|| Box::new(fab_menu().with_expanded(true)),
        &|stage| {
            let (width, height) = iron_engine_core::testing::FRAME_SIZE;
            let viewport = LayoutRect::new(0.0, 0.0, width, height);
            center(of::<Md3FabMenu>(stage).item_rects(stage.rect, viewport)[1])
        },
        &overlay_pass,
    );
}

#[test]
fn an_instance_style_fades_in_on_the_hovered_tab_only() {
    let theme = ThemeManager::default();
    let style = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let mut stage = Stage::new(tabs().with_style(style), &theme);
    let probes = |stage: &Stage| {
        stage
            .paint_all(&theme)
            .iter()
            .filter(|p| p.bg_color == linear(PROBE))
            .count()
    };
    assert_eq!(probes(&stage), 0);
    let second = of::<Md3Tabs>(&stage).tab_rects(stage.rect)[1];
    let (x, y) = center(second);
    stage.send(DomEvent::pointer_move(x, y));
    stage.settle();
    assert_eq!(probes(&stage), 1);
    let painted = stage.paint_all(&theme);
    let hit = painted
        .iter()
        .find(|p| p.bg_color == linear(PROBE))
        .expect("the hovered tab");
    assert_eq!(hit.bounds, second.to_array());
}

#[test]
fn a_selected_patch_colors_the_content_of_the_active_destination_only() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::NavigationItem,
        StateKind::Selected,
        StatePatch::NONE.content(PROBE),
    );
    let plain = ThemeManager::default();
    let text = |theme: &ThemeManager| {
        let stage = Stage::new(
            Md3NavigationBar::new("Main", destinations()).with_selected(1),
            theme,
        );
        let mut out = Vec::new();
        stage
            .root
            .render_text(stage.rect, stage.rect, theme, &mut out);
        out
    };
    let (styled, base) = (text(&theme), text(&plain));
    assert_eq!(styled.len(), base.len());
    let changed: Vec<usize> = (0..styled.len())
        .filter(|i| styled[*i].color != base[*i].color)
        .collect();
    // Icon and label of the second destination (two commands per destination).
    assert_eq!(changed, vec![2, 3]);
    for i in changed {
        assert_eq!(styled[i].color, PROBE.to_linear_f32_rgba());
    }
}

fn probes(prims: &[GpuPrimitiveInstance]) -> usize {
    prims.iter().filter(|p| p.bg_color == linear(PROBE)).count()
}

/// The FAB of the menu takes the instance style (`with_style`), the menu
/// items take theirs (`with_item_style`), and neither reaches the other.
#[test]
fn the_fab_menu_styles_its_fab_and_its_items_apart() {
    let theme = ThemeManager::default();
    let hover = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let (width, height) = iron_engine_core::testing::FRAME_SIZE;
    let viewport = LayoutRect::new(0.0, 0.0, width, height);

    let mut stage = Stage::new(fab_menu().with_style(hover), &theme);
    assert_eq!(probes(&main_pass(&stage, &theme)), 0, "fab at rest");
    stage.hover();
    stage.settle();
    assert_eq!(probes(&main_pass(&stage, &theme)), 1, "hovered fab");

    let rest = StyleOverride::NONE.fill_color(PROBE);
    let stage = Stage::new(fab_menu().with_style(rest), &theme);
    assert_eq!(probes(&main_pass(&stage, &theme)), 1, "resting fab fill");

    let mut stage = Stage::new(
        fab_menu().with_expanded(true).with_item_style(hover),
        &theme,
    );
    let (x, y) = center(of::<Md3FabMenu>(&stage).item_rects(stage.rect, viewport)[1]);
    stage.send(DomEvent::pointer_move(x, y));
    stage.settle();
    assert_eq!(probes(&overlay_pass(&stage, &theme)), 1, "hovered item");
    assert_eq!(
        probes(&main_pass(&stage, &theme)),
        0,
        "the fab keeps its look"
    );
}

/// The state patches of the floating toolbar's item style reach the action
/// under the pointer and the FAB.
#[test]
fn the_item_style_of_a_floating_toolbar_reaches_its_actions_and_its_fab() {
    let theme = ThemeManager::default();
    let hover = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let mut stage = Stage::new(floating().with_item_style(hover), &theme);
    assert_eq!(probes(&main_pass(&stage, &theme)), 0, "at rest");
    let (x, y) = center(of::<Md3FloatingToolbar>(&stage).action_rects(stage.rect)[0]);
    stage.send(DomEvent::pointer_move(x, y));
    stage.settle();
    assert_eq!(probes(&main_pass(&stage, &theme)), 1, "hovered action");
    let (x, y) = center(
        of::<Md3FloatingToolbar>(&stage)
            .fab_rect(stage.rect)
            .expect("the toolbar has a fab"),
    );
    stage.send(DomEvent::pointer_move(x, y));
    stage.settle();
    assert_eq!(probes(&main_pass(&stage, &theme)), 1, "hovered fab");
}
