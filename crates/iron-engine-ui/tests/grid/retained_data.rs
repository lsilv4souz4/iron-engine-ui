//! Lists, trees, grids and paginator settle
//! clean and, once settled, an extra frame calls `layout` on nobody.

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ColumnWidth, ItemHeight, ItemLabel, ListItem, Md3DataGrid, Md3List,
    Md3Paginator, Md3TreeGrid, Md3TreeView, Md3VirtualGrid, Md3VirtualList, Pagination, TreeNode,
    VecRowProvider, VecTreeProvider, VirtualItemProvider,
};

const W: f32 = 600.0;
const H: f32 = 400.0;

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("retained data", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        for _ in 0..80 {
            host.frame();
            if !host.step() {
                break;
            }
        }
        host.frame();
        host.step();
        host.frame();
        host
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    fn settle(&mut self) {
        for _ in 0..80 {
            self.frame();
            if !self.step() {
                break;
            }
        }
        self.frame();
        self.step();
        self.frame();
    }
    fn root<T: Widget + 'static>(&mut self) -> Result<&mut T, String> {
        self.app
            .root_widget_mut()
            .and_then(|r| r.as_any_mut().downcast_mut::<T>())
            .ok_or_else(|| "unexpected root".to_string())
    }
    fn view<T: Widget + 'static>(&self) -> Result<&T, String> {
        self.app
            .root_widget()
            .and_then(|r| r.as_any().downcast_ref::<T>())
            .ok_or_else(|| "unexpected root".to_string())
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn assert_settled(&mut self, what: &str) {
        let clean = self.app.root_widget().map(|r| r.layout_clean());
        assert_eq!(clean, Some(true), "{what} never settles clean");
        let before = self.counters();
        for _ in 0..30 {
            assert!(!self.step(), "{what} keeps animating");
        }
        assert_eq!(
            self.counters().since(before).performed(),
            WorkCounters::default(),
            "idle steps of a settled {what}"
        );
        let before = self.counters();
        self.frame();
        let spent = self.counters().since(before);
        assert_eq!(spent.layout.nodes_created, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_changed, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.nodes_laid_out, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout.measure_evals, 0, "{what}: {:?}", spent.layout);
        assert_eq!(spent.layout_calls, 0, "{what}: layout calls {spent:?}");
    }
}

struct Tiles(usize);

impl VirtualItemProvider for Tiles {
    fn len(&self) -> usize {
        self.0
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        Box::new(ItemLabel::new(format!("Item {index}"), true))
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Item {index}")
    }
}

fn tree() -> VecTreeProvider {
    let roots = (0..6)
        .map(|i| {
            TreeNode::new(format!("Pasta {i}"))
                .with_cell("size", CellValue::Integer(i))
                .with_children(
                    (0..3)
                        .map(|j| {
                            TreeNode::new(format!("Arquivo {i}.{j}"))
                                .with_cell("size", CellValue::Integer(j))
                        })
                        .collect(),
                )
        })
        .collect();
    VecTreeProvider::new(roots)
}

#[test]
fn a_settled_virtual_list_of_labels_is_clean_and_idle() {
    let list = Md3VirtualList::from_labels(1_000, |i| format!("Linha {i}"))
        .with_label("Linhas")
        .with_height(H);
    Host::new(list).assert_settled("virtual list");
}

#[test]
fn a_settled_virtual_list_with_estimated_rows_is_clean_and_idle() {
    let list = Md3VirtualList::new(Tiles(500), ItemHeight::Estimated(48.0)).with_height(H);
    Host::new(list).assert_settled("estimated virtual list");
}

#[test]
fn a_settled_virtual_grid_is_clean_and_idle() {
    let grid = Md3VirtualGrid::new(Tiles(1_000), 96.0, 120.0)
        .with_label("Catalog")
        .with_height(H);
    Host::new(grid).assert_settled("virtual grid");
}

#[test]
fn a_settled_data_grid_is_clean_and_idle() {
    let data = (0..500)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Cliente {i}")),
            ]
        })
        .collect();
    let grid = Md3DataGrid::new(
        vec![
            Column::new("id", "Código")
                .with_sortable(true)
                .with_width(ColumnWidth::Fixed(110.0)),
            Column::new("nome", "Nome").with_width(ColumnWidth::Flex(1.0)),
        ],
        VecRowProvider::new(["id", "nome"], data),
    )
    .with_label("Clientes")
    .with_height(H);
    Host::new(grid).assert_settled("data grid");
}

#[test]
fn a_settled_tree_view_is_clean_and_idle() {
    let view = Md3TreeView::new(tree())
        .with_label("Arquivos")
        .with_height(H);
    Host::new(view).assert_settled("tree view");
}

#[test]
fn a_settled_tree_grid_is_clean_and_idle() {
    let grid = Md3TreeGrid::new(
        vec![
            Column::new("name", "Nome").with_width(ColumnWidth::Flex(1.0)),
            Column::new("size", "Tamanho").with_width(ColumnWidth::Fixed(120.0)),
        ],
        "name",
        tree(),
    )
    .with_label("Arquivos")
    .with_height(H);
    Host::new(grid).assert_settled("tree grid");
}

#[test]
fn a_settled_list_is_clean_and_idle() {
    let list = Md3List::new(
        "Contatos",
        vec![
            ListItem::new("Ana").with_supporting("ana@exemplo.com"),
            ListItem::new("Bia"),
            ListItem::new("Caio").with_disabled(true),
        ],
    );
    Host::new(list).assert_settled("list");
}

#[test]
fn a_settled_paginator_is_clean_and_idle() {
    let paginator = Md3Paginator::new(Pagination::new(25, 1_000)).with_page_sizes([10, 25, 50]);
    Host::new(paginator).assert_settled("paginator");
}

#[test]
fn a_scrolled_virtual_list_recycles_rows_and_settles_again() -> Result<(), String> {
    let list = Md3VirtualList::from_labels(1_000, |i| format!("Linha {i}"))
        .with_label("Linhas")
        .with_height(H);
    let mut host = Host::new(list);
    host.assert_settled("virtual list");
    let before = host
        .view::<Md3VirtualList>()?
        .list()
        .map(|l| l.mounted_range());
    if let Some(l) = host.root::<Md3VirtualList>()?.list_mut() {
        l.scroll_to(56.0 * 500.0);
    }
    let start = host.counters();
    host.settle();
    assert!(
        host.counters().since(start).layout_calls > 0,
        "new rows were laid out"
    );
    let after = host
        .view::<Md3VirtualList>()?
        .list()
        .map(|l| l.mounted_range());
    assert_ne!(before, after, "scrolling mounts other rows");
    assert!(after.clone().is_some_and(|r| r.contains(&500)), "{after:?}");
    host.assert_settled("scrolled virtual list");
    Ok(())
}

#[test]
fn an_expanded_tree_view_relays_out_and_settles_again() -> Result<(), String> {
    let view = Md3TreeView::new(tree())
        .with_label("Arquivos")
        .with_height(H);
    let mut host = Host::new(view);
    host.assert_settled("tree view");
    assert_eq!(host.view::<Md3TreeView>()?.visible_len(), 6);
    assert!(host.root::<Md3TreeView>()?.expand(0, true));
    let start = host.counters();
    host.settle();
    assert!(host.counters().since(start).layout_calls > 0);
    assert_eq!(host.view::<Md3TreeView>()?.visible_len(), 9);
    host.assert_settled("expanded tree view");
    Ok(())
}

#[test]
fn an_expanded_tree_grid_relays_out_and_settles_again() -> Result<(), String> {
    let grid = Md3TreeGrid::new(
        vec![
            Column::new("name", "Nome").with_width(ColumnWidth::Flex(1.0)),
            Column::new("size", "Tamanho").with_width(ColumnWidth::Fixed(120.0)),
        ],
        "name",
        tree(),
    )
    .with_height(H);
    let mut host = Host::new(grid);
    host.assert_settled("tree grid");
    assert!(host.root::<Md3TreeGrid>()?.expand(1, true));
    let start = host.counters();
    host.settle();
    assert!(host.counters().since(start).layout_calls > 0);
    assert_eq!(host.view::<Md3TreeGrid>()?.visible_len(), 9);
    host.assert_settled("expanded tree grid");
    Ok(())
}
