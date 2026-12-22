//! The visual profiles on the data components: the data grid (table with a
//! checkbox column, and cards), the tree view, the tree grid and the
//! paginator take their sizes from the theme, follow a change of profile on
//! a mounted instance (rows and cards already built under the first theme
//! end up with the sizes of the new one) and paint the first picture again
//! when the built-in profile comes back.

#![cfg(feature = "components-data")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_components_data::data_grid::{
    CellValue, Column, DataGridView, Md3DataGrid, VecRowProvider,
};
use iron_components_data::paginator::Md3Paginator;
use iron_components_data::tree_grid::Md3TreeGrid;
use iron_components_data::tree_view::{Md3TreeView, TreeNode, VecTreeProvider};
use iron_controls::list::ListSelection;
use iron_controls::widget_kit::pagination::Pagination;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::core::widget::{render_widget_tree, RenderOutput};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::engine::LayoutEngine;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::{DesignConfig, ProfileKind};
use state_contract::Stage;
#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

type Make = fn() -> Box<dyn Widget>;

fn columns() -> Vec<Column> {
    vec![Column::new("name", "Name"), Column::new("id", "Code")]
}

fn grid() -> Md3DataGrid {
    let data = (0..6)
        .map(|i| {
            vec![
                CellValue::Text(format!("Customer {i:03}")),
                CellValue::Integer(i),
            ]
        })
        .collect();
    Md3DataGrid::new(columns(), VecRowProvider::new(["name", "id"], data))
        .with_label("Customers")
        .with_selection(ListSelection::Multi)
}

fn cards() -> Md3DataGrid {
    grid().with_view(DataGridView::Cards)
}

fn nodes() -> Vec<TreeNode> {
    (0..4)
        .map(|i| {
            TreeNode::new(format!("Node {i}")).with_children(vec![
                TreeNode::new(format!("Leaf {i}.a")),
                TreeNode::new(format!("Leaf {i}.b")),
            ])
        })
        .collect()
}

fn tree_view() -> Md3TreeView {
    Md3TreeView::new(VecTreeProvider::new(nodes()))
        .with_checkboxes(true)
        .with_guide_lines(true)
        .with_expanded(vec![1u64])
}

fn tree_grid() -> Md3TreeGrid {
    Md3TreeGrid::new(
        vec![Column::new("name", "Name")],
        "name",
        VecTreeProvider::new(nodes()),
    )
    .with_expanded(vec![1u64])
}

fn paginator() -> Md3Paginator {
    let mut pagination = Pagination::new(10, 95);
    pagination.set_page(2);
    Md3Paginator::new(pagination)
}

const ALL: [(&str, Make); 5] = [
    ("data grid table", || Box::new(grid())),
    ("data grid cards", || Box::new(cards())),
    ("tree view", || Box::new(tree_view())),
    ("tree grid", || Box::new(tree_grid())),
    ("paginator", || Box::new(paginator())),
];

/// What one settled frame of `root` under `theme` draws.
struct Snap {
    prims: Vec<GpuPrimitiveInstance>,
    /// The box of every widget of the tree (sorted: ids differ between
    /// instances).
    boxes: Vec<[f32; 4]>,
    /// Debug text of every text command (positions and sizes included).
    texts: Vec<String>,
}

fn snapshot(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Snap {
    let (width, height) = (800.0, 600.0);
    let mut engine = LayoutEngine::new();
    let (mut main, mut text, mut overlay, mut overlay_text) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
    for _ in 0..120 {
        root.tick(0.016);
    }
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(width, height),
        theme,
        width,
        height,
        &mut RenderOutput::new(
            &mut main,
            &mut text,
            &mut overlay,
            &mut overlay_text,
            &mut hits,
            &mut boxes,
        ),
    );
    main.extend(overlay);
    text.extend(overlay_text);
    let mut boxes: Vec<[f32; 4]> = boxes.values().map(|r| r.to_array()).collect();
    boxes.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .map(|(x, y)| x.total_cmp(y))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Snap {
        prims: main,
        boxes,
        texts: text.iter().map(|t| format!("{t:?}")).collect(),
    }
}

#[test]
fn a_mounted_data_component_follows_the_profile_and_comes_back() {
    let first = theme_of(ProfileKind::Md3Default);
    for (name, make) in ALL {
        let mut root = make();
        let picture = snapshot(&mut root, &first);
        assert!(!picture.boxes.is_empty(), "{name} has no box");
        for kind in [
            ProfileKind::Md3Glass,
            ProfileKind::Md3Crisp,
            ProfileKind::Md3Minimal,
        ] {
            let theme = theme_of(kind);
            // The instance that lived through the change is laid out as one
            // born with the profile: nothing sized at mount time is kept.
            let mounted = snapshot(&mut root, &theme);
            let born = snapshot(&mut make(), &theme);
            assert_eq!(mounted.boxes, born.boxes, "{name} in {kind:?}: boxes");
            assert_eq!(mounted.texts, born.texts, "{name} in {kind:?}: text");
            assert_eq!(mounted.prims.len(), born.prims.len(), "{name} in {kind:?}");
            for (i, (a, b)) in mounted.prims.iter().zip(&born.prims).enumerate() {
                assert_eq!(a.bounds, b.bounds, "{name} in {kind:?}, primitive {i}");
            }
            if kind == ProfileKind::Md3Crisp {
                // The profiles differ here, so the equalities are not vacuous.
                let bounds =
                    |p: &[GpuPrimitiveInstance]| p.iter().map(|i| i.bounds).collect::<Vec<_>>();
                assert!(
                    mounted.boxes != picture.boxes
                        || mounted.texts != picture.texts
                        || bounds(&mounted.prims) != bounds(&picture.prims),
                    "{name}: Crisp changes nothing"
                );
            }
        }
        let back = snapshot(&mut root, &first);
        assert_eq!(back.boxes, picture.boxes, "{name}: boxes back");
        assert_eq!(back.texts, picture.texts, "{name}: text back");
        assert_eq!(back.prims, picture.prims, "{name}: picture back");
    }
}

#[test]
fn the_card_view_takes_its_sizes_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let g = theme.component_metrics().grid_card;
        let stage = Stage::new(cards(), &theme);
        let grid = stage.root.as_any().downcast_ref::<Md3DataGrid>();
        let grid = grid.expect("a data grid");
        let card = grid.card_rect(0).expect("the first card");
        // A title and one "label: value" line.
        assert_eq!(card.height, 2.0 * g.padding + g.title + g.line, "{kind:?}");
    }
}

#[test]
fn the_tree_rows_are_at_least_the_profile_row_tall() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let row = theme.component_metrics().tree.row;
        let stage = Stage::new(tree_view(), &theme);
        let tree = stage.root.as_any().downcast_ref::<Md3TreeView>();
        let height = tree.expect("a tree view").row_height();
        assert!(height >= row, "{kind:?}: {height} < {row}");
    }
    let default = theme_of(ProfileKind::Md3Default);
    let stage = Stage::new(tree_view(), &default);
    let tree = stage.root.as_any().downcast_ref::<Md3TreeView>();
    assert_eq!(
        tree.expect("a tree view").row_height(),
        default.component_metrics().tree.row
    );
}
