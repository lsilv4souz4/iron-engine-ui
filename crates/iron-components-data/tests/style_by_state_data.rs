//! Style by interaction state on the data components of this crate: the
//! rows of the data grid, the treegrid, the tree view and the virtual list
//! and grid, the cards of the data grid, the buttons of the paginator and
//! the docking tabs.
//!
//! Their items are not under the point the shared contract hovers
//! (`iron-controls/tests/support/state_contract.rs`), and several are
//! painted by child widgets, so each case here lays out and paints the whole
//! tree, finds an item with the pointer and proves on it what the contract
//! proves on a single control.

#![cfg(feature = "components-data")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_engine_core::layout::engine::LayoutBoxes;

use iron_components_data::data_grid::{
    CellValue, Column, DataGridView, Md3DataGrid, VecRowProvider,
};
use iron_components_data::paginator::Md3Paginator;
use iron_components_data::tree_grid::Md3TreeGrid;
use iron_components_data::tree_view::{Md3TreeView, TreeNode, VecTreeProvider};
use iron_components_data::virtual_widgets::{Md3VirtualGrid, Md3VirtualList};
use iron_controls::list::ListSelection;
use iron_controls::widget_kit::pagination::Pagination;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    render_widget_tree, tick_child, RenderOutput, Widget, WidgetId,
};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::app_style::{
    FillRole, StateKind, StatePatch, StyleOverride, StyleSlot, SurfaceGroup, SurfacePatch,
};
use md3_design::color::Argb;

const SIZE: (f32, f32) = (800.0, 600.0);
/// A color no component paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);

/// A component and the widget its pointer events are sent to (`None`: the
/// component itself).
type Built = (Box<dyn Widget>, Option<WidgetId>);

/// A component in an 800 x 600 frame, driven as the host drives it: the
/// scheduler decides whether `tick` runs, and every frame lays out and
/// paints the whole tree.
struct Rig {
    root: Box<dyn Widget>,
    target: Option<WidgetId>,
    engine: LayoutEngine,
    rect: LayoutRect,
}

impl Rig {
    fn new((root, target): Built, theme: &ThemeManager) -> Self {
        let mut rig = Self {
            root,
            target,
            engine: LayoutEngine::new(),
            rect: LayoutRect::default(),
        };
        // The first frames mount the virtual rows and settle the layout.
        for _ in 0..3 {
            rig.frame(theme);
            rig.settle();
        }
        rig
    }

    /// One frame: layout and paint of the whole tree.
    fn frame(&mut self, theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
        let (mut main, mut boxes) = (Vec::new(), LayoutBoxes::default());
        render_widget_tree(
            &mut self.root,
            &mut self.engine,
            &CssContext::new(SIZE.0, SIZE.1),
            theme,
            SIZE.0,
            SIZE.1,
            &mut RenderOutput::new(
                &mut main,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut boxes,
            ),
        );
        self.rect = *boxes.get(&self.root.id()).expect("the component has a box");
        main
    }

    fn send(&mut self, event: DomEvent) {
        match self.target {
            Some(target) => {
                self.root
                    .dispatch_event_to_target(target, &event, self.rect);
            }
            None => {
                self.root.handle_event(&event, self.rect);
            }
        }
    }

    fn move_to(&mut self, (x, y): (f32, f32)) {
        self.send(DomEvent::pointer_move(x, y));
    }

    fn leave(&mut self) {
        self.move_to((-50.0, -50.0));
    }

    /// One step of the animation scheduler: an idle component is skipped.
    fn tick(&mut self) {
        tick_child(self.root.as_mut(), 0.016);
    }

    fn settle(&mut self) {
        for _ in 0..240 {
            self.tick();
        }
    }
}

fn shows(frame: &[GpuPrimitiveInstance]) -> bool {
    let probe = PROBE.to_linear_f32_rgba();
    frame.iter().any(|p| p.bg_color == probe)
}

/// Points over the component, row by row from the top; `from_right` starts
/// each row at the right edge.
fn points(rect: LayoutRect, from_right: bool) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut y = rect.y + 6.0;
    while y < rect.y + rect.height {
        for step in 0..12 {
            let dx = 20.0 + step as f32 * 36.0;
            if dx >= rect.width {
                break;
            }
            out.push(if from_right {
                (rect.x + rect.width - dx, y)
            } else {
                (rect.x + dx, y)
            });
        }
        y += 14.0;
    }
    out
}

/// The contract of a component whose items take the state style of `slot`:
///
/// 1. With no state patch for `slot` it paints the same, at rest and with
///    the pointer anywhere over it, as under a theme that styles another
///    slot.
/// 2. A hover patch of the theme for `slot` shows on no item at rest, fades
///    in on the item under the pointer (the first frame differs from rest
///    and does not show the patch color yet), settles on the patch and goes
///    away when the pointer leaves.
/// 3. The same patch set on the instance (`local`) shows on the hovered item.
fn items_keep_the_state_contract(
    name: &str,
    slot: StyleSlot,
    from_right: bool,
    make: &dyn Fn(StyleOverride) -> Built,
) {
    let plain = ThemeManager::default();
    let mut other = ThemeManager::default();
    other.set_slot_state(
        StyleSlot::Card,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Error),
    );
    let mut a = Rig::new(make(StyleOverride::NONE), &plain);
    let mut b = Rig::new(make(StyleOverride::NONE), &other);
    assert_eq!(a.frame(&plain), b.frame(&other), "{name}: at rest");
    let all = points(a.rect, from_right);
    // Every fourth point keeps the walk short and still crosses every item.
    for point in all.iter().step_by(4) {
        a.move_to(*point);
        b.move_to(*point);
        a.tick();
        b.tick();
        assert_eq!(
            a.frame(&plain),
            b.frame(&other),
            "{name}: pointer at {point:?}"
        );
    }

    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, StateKind::Hovered, StatePatch::NONE.fill_color(PROBE));
    let mut rig = Rig::new(make(StyleOverride::NONE), &theme);
    let rest = rig.frame(&theme);
    assert!(!shows(&rest), "{name}: the probe shows at rest");
    let found = points(rig.rect, from_right).into_iter().find(|point| {
        rig.move_to(*point);
        rig.settle();
        shows(&rig.frame(&theme))
    });
    let point = found.unwrap_or_else(|| panic!("{name}: the hover patch shows on no item"));
    rig.leave();
    rig.settle();
    assert_eq!(rig.frame(&theme), rest, "{name}: back at rest");
    rig.move_to(point);
    rig.tick();
    let first = rig.frame(&theme);
    assert!(
        !shows(&first),
        "{name}: no fade, the patch shows on the first frame"
    );
    assert_ne!(first, rest, "{name}: the hover changed nothing");
    rig.settle();
    assert!(shows(&rig.frame(&theme)), "{name}: the patch never settles");
    rig.leave();
    rig.settle();
    assert_eq!(rig.frame(&theme), rest, "{name}: back at rest again");

    // The instance's own patch, under a theme with none.
    let local = StyleOverride::NONE.hovered(StatePatch::NONE.fill_color(PROBE));
    let mut rig = Rig::new(make(local), &plain);
    assert!(
        !shows(&rig.frame(&plain)),
        "{name}: the instance patch shows at rest"
    );
    rig.move_to(point);
    rig.settle();
    assert!(
        shows(&rig.frame(&plain)),
        "{name}: the instance patch does not show on the hovered item"
    );

    // A resting fill of the instance style shows on the items at rest.
    let mut rig = Rig::new(make(StyleOverride::NONE.fill_color(PROBE)), &plain);
    assert!(
        shows(&rig.frame(&plain)),
        "{name}: the resting fill of the instance does not show"
    );

    // A theme that patches whole groups and sets no state style changes
    // nothing in items that read only the state styles of their slot. Cards
    // and docking tabs resolve their resting look from their slot, so the
    // group patch is theirs to follow.
    if !matches!(slot, StyleSlot::DataGridCard | StyleSlot::DockTab) {
        let mut grouped = ThemeManager::default();
        for group in [
            SurfaceGroup::Control,
            SurfaceGroup::Container,
            SurfaceGroup::Field,
        ] {
            grouped.set_surface_group(group, SurfacePatch::default().with_fill(FillRole::Error));
        }
        let mut a = Rig::new(make(StyleOverride::NONE), &plain);
        let mut b = Rig::new(make(StyleOverride::NONE), &grouped);
        assert_eq!(
            a.frame(&plain),
            b.frame(&grouped),
            "{name}: group patch at rest"
        );
        a.move_to(point);
        b.move_to(point);
        a.settle();
        b.settle();
        assert_eq!(
            a.frame(&plain),
            b.frame(&grouped),
            "{name}: group patch, hovered"
        );
    }
}

/// A patch of `kind` for `slot` shows at rest on a component that has an
/// item in that state, and not on one that has none.
fn a_settled_state_shows(
    name: &str,
    slot: StyleSlot,
    kind: StateKind,
    with: Built,
    without: Built,
) {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, kind, StatePatch::NONE.fill_color(PROBE));
    let mut with = Rig::new(with, &theme);
    assert!(
        shows(&with.frame(&theme)),
        "{name}: the {kind:?} patch does not show"
    );
    let mut without = Rig::new(without, &theme);
    assert!(
        !shows(&without.frame(&theme)),
        "{name}: the {kind:?} patch shows with no item in that state"
    );
}

fn grid() -> Md3DataGrid {
    let data = (0..20)
        .map(|i| {
            vec![
                CellValue::Text(format!("Customer {i:03}")),
                CellValue::Integer(i),
            ]
        })
        .collect();
    let provider = VecRowProvider::new(["name", "id"], data);
    let columns = vec![Column::new("name", "Name"), Column::new("id", "Code")];
    Md3DataGrid::new(columns, provider).with_label("Customers")
}

fn tree_nodes() -> Vec<TreeNode> {
    (0..12)
        .map(|i| TreeNode::new(format!("Node {i}")))
        .collect()
}

fn tree_view() -> Md3TreeView {
    Md3TreeView::new(VecTreeProvider::new(tree_nodes()))
}

fn tree_grid() -> Md3TreeGrid {
    Md3TreeGrid::new(
        vec![Column::new("name", "Name")],
        "name",
        VecTreeProvider::new(tree_nodes()),
    )
}

fn virtual_list() -> Md3VirtualList {
    Md3VirtualList::from_labels(40, |i| format!("Item {i}"))
}

fn list_built(list: Md3VirtualList) -> Built {
    let target = list.list_id();
    (Box::new(list), Some(target))
}

fn virtual_grid() -> Md3VirtualGrid {
    Md3VirtualGrid::from_labels(40, 56.0, 160.0, |i| format!("Tile {i}"))
}

fn paginator(page: usize) -> Md3Paginator {
    let mut pagination = Pagination::new(10, 95);
    pagination.set_page(page);
    Md3Paginator::new(pagination)
}

#[test]
fn data_grid_rows_keep_the_state_contract() {
    items_keep_the_state_contract("data grid rows", StyleSlot::DataRow, false, &|style| {
        (Box::new(grid().with_item_style(style)), None)
    });
}

#[test]
fn data_grid_cards_keep_the_state_contract() {
    items_keep_the_state_contract(
        "data grid cards",
        StyleSlot::DataGridCard,
        false,
        &|style| {
            (
                Box::new(grid().with_view(DataGridView::Cards).with_card_style(style)),
                None,
            )
        },
    );
}

#[test]
fn a_selected_data_grid_row_takes_the_selected_patch() {
    let selected = || -> Built {
        let theme = ThemeManager::default();
        let mut rig = Rig::new(
            (Box::new(grid().with_selection(ListSelection::Single)), None),
            &theme,
        );
        // A click on the first body row selects it.
        let (x, y) = (rig.rect.x + 200.0, rig.rect.y + 80.0);
        rig.send(DomEvent::pointer_down(x, y, 0));
        rig.send(DomEvent::pointer_up(x, y, 0));
        rig.send(DomEvent::click(x, y));
        rig.leave();
        let any = rig
            .root
            .as_any()
            .downcast_ref::<Md3DataGrid>()
            .is_some_and(|g| !g.selected_keys().is_empty());
        assert!(any, "the click selected no row");
        (rig.root, None)
    };
    a_settled_state_shows(
        "data grid rows",
        StyleSlot::DataRow,
        StateKind::Selected,
        selected(),
        (Box::new(grid().with_selection(ListSelection::Single)), None),
    );
}

#[test]
fn tree_grid_rows_keep_the_state_contract() {
    items_keep_the_state_contract("tree grid rows", StyleSlot::DataRow, false, &|style| {
        (Box::new(tree_grid().with_item_style(style)), None)
    });
}

#[test]
fn tree_view_rows_keep_the_state_contract() {
    items_keep_the_state_contract("tree view rows", StyleSlot::DataRow, false, &|style| {
        (Box::new(tree_view().with_item_style(style)), None)
    });
}

#[test]
fn virtual_list_rows_keep_the_state_contract() {
    items_keep_the_state_contract("virtual list rows", StyleSlot::DataRow, false, &|style| {
        list_built(virtual_list().with_item_style(style))
    });
}

#[test]
fn a_selected_virtual_list_row_takes_the_selected_patch() {
    let mut selected = virtual_list().with_selection(ListSelection::Single);
    selected.set_selected(&[1]);
    a_settled_state_shows(
        "virtual list rows",
        StyleSlot::DataRow,
        StateKind::Selected,
        list_built(selected),
        list_built(virtual_list().with_selection(ListSelection::Single)),
    );
}

/// Labels with every odd item disabled.
struct HalfDisabled;

impl iron_controls::virtual_list::VirtualItemProvider for HalfDisabled {
    fn len(&self) -> usize {
        40
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn build(&mut self, _index: usize) -> Box<dyn Widget> {
        Box::new(iron_engine_core::core::widget::FlexContainer::row())
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Item {index}")
    }
    fn is_disabled(&self, index: usize) -> bool {
        index % 2 == 1
    }
}

#[test]
fn the_keyboard_row_of_a_virtual_list_takes_the_focused_patch() {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::DataRow,
        StateKind::Focused,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut rig = Rig::new(list_built(virtual_list()), &theme);
    assert!(!shows(&rig.frame(&theme)), "the patch shows with no focus");
    rig.send(DomEvent::new(
        iron_engine_core::js::events::DomEventKind::Focus,
    ));
    rig.settle();
    let frame = rig.frame(&theme);
    let probe = PROBE.to_linear_f32_rgba();
    assert_eq!(
        frame.iter().filter(|p| p.bg_color == probe).count(),
        1,
        "the focused patch shows on the keyboard row only"
    );
    rig.send(DomEvent::new(
        iron_engine_core::js::events::DomEventKind::Blur,
    ));
    rig.settle();
    assert!(!shows(&rig.frame(&theme)), "the patch stays after the blur");
}

#[test]
fn a_disabled_virtual_list_row_takes_the_disabled_patch_and_no_hover() {
    let list = || {
        let list = Md3VirtualList::new(HalfDisabled, Default::default());
        let target = list.list_id();
        (Box::new(list) as Box<dyn Widget>, Some(target))
    };
    let probe = PROBE.to_linear_f32_rgba();
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::DataRow,
        StateKind::Disabled,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut rig = Rig::new(list(), &theme);
    let frame = rig.frame(&theme);
    let disabled = frame.iter().filter(|p| p.bg_color == probe).count();
    assert!(
        disabled >= 2,
        "the disabled rows take the patch: {disabled}"
    );
    let enabled_rows = Rig::new(list_built(virtual_list()), &theme).frame(&theme);
    assert!(!shows(&enabled_rows), "an enabled row takes the patch");

    // A hover patch does not reach a disabled row (the second one).
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::DataRow,
        StateKind::Hovered,
        StatePatch::NONE.fill_color(PROBE),
    );
    let mut rig = Rig::new(list(), &theme);
    let (x, y) = (rig.rect.x + 40.0, rig.rect.y);
    rig.move_to((x, y + 56.0 + 20.0));
    rig.settle();
    assert!(!shows(&rig.frame(&theme)), "a disabled row takes the hover");
    rig.move_to((x, y + 20.0));
    rig.settle();
    assert!(shows(&rig.frame(&theme)), "an enabled row takes no hover");
}

#[test]
fn virtual_grid_cells_keep_the_state_contract() {
    items_keep_the_state_contract("virtual grid cells", StyleSlot::DataRow, false, &|style| {
        (Box::new(virtual_grid().with_item_style(style)), None)
    });
}

#[test]
fn paginator_buttons_keep_the_state_contract() {
    items_keep_the_state_contract("paginator buttons", StyleSlot::PageButton, true, &|style| {
        (Box::new(paginator(3).with_item_style(style)), None)
    });
}

#[test]
fn a_disabled_paginator_arrow_takes_the_disabled_patch() {
    // On the first page "first" and "previous" are disabled; in the middle
    // every button is enabled.
    a_settled_state_shows(
        "paginator buttons",
        StyleSlot::PageButton,
        StateKind::Disabled,
        (Box::new(paginator(0)), None),
        (Box::new(paginator(3)), None),
    );
}

/// The strongest state layer the pointer brings out anywhere over the
/// component: the layers of the rest frame are not counted.
fn hover_layer(built: Built, theme: &ThemeManager, from_right: bool) -> f32 {
    let mut rig = Rig::new(built, theme);
    let rest: Vec<f32> = rig.frame(theme).iter().map(|p| p.state_color[3]).collect();
    let mut strongest = 0.0_f32;
    for point in points(rig.rect, from_right) {
        rig.move_to(point);
        rig.tick();
        for p in rig.frame(theme) {
            let alpha = p.state_color[3];
            if alpha > strongest && !rest.contains(&alpha) {
                strongest = alpha;
            }
        }
    }
    strongest
}

/// The hover layer of the rows, cells, cards and page buttons is the hover
/// opacity of the theme: it follows a theme that changes it and goes away
/// with the state layer turned off.
#[test]
fn the_hover_layer_of_the_items_follows_the_opacities_of_the_theme() {
    let plain = ThemeManager::default();
    let mut strong = ThemeManager::default();
    strong.set_state_layers(md3_design::tokens::StateLayerOpacity {
        hover: 0.30,
        ..md3_design::tokens::StateLayerOpacity::DEFAULT
    });
    let mut off = ThemeManager::default();
    off.set_state_layer(false);
    let cases: [(&str, bool, &dyn Fn() -> Built); 6] = [
        ("data grid rows", false, &|| (Box::new(grid()), None)),
        ("data grid cards", false, &|| {
            (Box::new(grid().with_view(DataGridView::Cards)), None)
        }),
        ("tree grid rows", false, &|| (Box::new(tree_grid()), None)),
        ("virtual list rows", false, &|| list_built(virtual_list())),
        ("virtual grid cells", false, &|| {
            (Box::new(virtual_grid()), None)
        }),
        ("paginator buttons", true, &|| {
            (Box::new(paginator(3)), None)
        }),
    ];
    for (name, from_right, make) in cases {
        let default = hover_layer(make(), &plain, from_right);
        assert!(
            (default - 0.08).abs() < 3e-3,
            "{name}: 8 % by default, {default}"
        );
        let themed = hover_layer(make(), &strong, from_right);
        assert!(
            (themed - 0.30).abs() < 3e-3,
            "{name}: the theme's 30 %, {themed}"
        );
        let none = hover_layer(make(), &off, from_right);
        assert_eq!(none, 0.0, "{name}: no layer with the state layer off");
    }
}

#[cfg(feature = "docking-ui")]
mod docking {
    use super::*;
    use iron_components_data::docking_ui::DockTabGroup;
    use iron_engine_core::docking::{NodeIndex, PanelId};

    fn tabs(names: &[&str]) -> DockTabGroup {
        DockTabGroup::new(
            NodeIndex(1),
            names.iter().map(|name| PanelId::new(*name)).collect(),
        )
    }

    #[test]
    fn dock_tabs_keep_the_state_contract() {
        items_keep_the_state_contract("dock tabs", StyleSlot::DockTab, false, &|style| {
            (
                Box::new(tabs(&["editor", "output", "log"]).with_item_style(style)),
                None,
            )
        });
    }

    #[test]
    fn the_active_dock_tab_takes_the_selected_patch() {
        let mut none = tabs(&["editor", "output"]);
        none.active_tab = None;
        a_settled_state_shows(
            "dock tabs",
            StyleSlot::DockTab,
            StateKind::Selected,
            (Box::new(tabs(&["editor", "output"])), None),
            (Box::new(none), None),
        );
    }
}
