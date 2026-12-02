//! Treegrid (`Md3TreeGrid`): the tree column expands and collapses
//! like `Md3TreeView`, the others are grid cells. APG treegrid keyboard
//! in cell and row modes, 100,000 virtualized flattened rows,
//! sorting among siblings, lazy loading that wakes without polling,
//! accessibility, matrix and rest.

use crate::support;
use support::*;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleSort, AccessibleToggled};
use iron_engine_ui::core::conductor::{HeadlessHost, MainHandle, TaskHandle, TestRuntime};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::{CellValue, Column, SortDirection};
use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
use iron_engine_ui::widgets::tree_view::{
    ChildReply, ChildState, NodeId, TreeNode, TreeProvider, TreeSelection, VecTreeProvider,
};
use iron_engine_ui::widgets::CheckState;

const W: f32 = 720.0;
const H: f32 = 480.0;

fn grid(root: &dyn Widget) -> Result<&Md3TreeGrid, String> {
    root.downcast_ref::<Md3TreeGrid>()
        .ok_or_else(|| "root is not Md3TreeGrid".to_string())
}

fn press(root: &mut Box<dyn Widget>, code: u32) -> EventResponse {
    root.handle_event(&key(code), LayoutRect::default())
}

fn press_ctrl(root: &mut Box<dyn Widget>, code: u32) -> EventResponse {
    let event = DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: true,
        alt: false,
    });
    root.handle_event(&event, LayoutRect::default())
}

fn focus(root: &mut Box<dyn Widget>) {
    root.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
}

fn columns() -> Vec<Column> {
    vec![
        Column::new("nome", "Item").with_sortable(true),
        Column::new("custo", "Custo").with_sortable(true),
        Column::new("resp", "Responsável"),
    ]
}

/// Breadth-first ids: Obra 0, Projeto 1, Fundação 2, Estrutura 3, Acabamento 4,
/// Arquitetura 5, Elétrica 6, Sapatas 7, Vigas 8.
fn budget() -> VecTreeProvider {
    let item = |name: &str, cost: i64, who: &str| {
        TreeNode::new(name)
            .with_cell("custo", cost)
            .with_cell("resp", who)
    };
    VecTreeProvider::new(vec![
        item("Obra", 1000, "Ana").with_children(vec![
            item("Fundação", 300, "Bruno").with_children(vec![
                item("Sapatas", 200, "Caio"),
                item("Vigas", 100, "Caio"),
            ]),
            item("Estrutura", 500, "Bruno"),
            item("Acabamento", 200, "Duda"),
        ]),
        item("Projeto", 150, "Eva").with_children(vec![
            item("Arquitetura", 100, "Eva"),
            item("Elétrica", 50, "Fábio"),
        ]),
    ])
}

fn names(g: &Md3TreeGrid) -> Vec<String> {
    (0..g.visible_len()).map(|i| g.cell_text(i, 0)).collect()
}

#[test]
fn cell_mode_moves_cell_by_cell_and_expands_on_the_tree_column() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3TreeGrid::new(columns(), "nome", budget()));
    Frame::draw(&mut root, W, H);
    focus(&mut root);
    let cell = |root: &dyn Widget| grid(root).map(|g| g.focus_cell());
    assert_eq!(cell(root.as_ref())?, (1, 0));
    // Right on a collapsed row of the tree column expands it.
    press(&mut root, RIGHT);
    assert!(grid(root.as_ref())?.is_expanded(0));
    assert_eq!(grid(root.as_ref())?.visible_len(), 5);
    assert_eq!(cell(root.as_ref())?, (1, 0));
    // Expanded: Right moves to the next cell.
    press(&mut root, RIGHT);
    assert_eq!(cell(root.as_ref())?, (1, 1));
    press(&mut root, RIGHT);
    press(&mut root, RIGHT);
    assert_eq!(cell(root.as_ref())?, (1, 2), "stops at the last cell");
    press(&mut root, LEFT);
    press(&mut root, LEFT);
    assert_eq!(cell(root.as_ref())?, (1, 0));
    // Left on the tree column collapses.
    press(&mut root, LEFT);
    assert!(!grid(root.as_ref())?.is_expanded(0));
    assert_eq!(grid(root.as_ref())?.visible_len(), 2);
    press(&mut root, LEFT);
    assert_eq!(cell(root.as_ref())?, (1, 0));
    // Left on a child goes to the parent row.
    press(&mut root, RIGHT);
    press(&mut root, DOWN);
    assert_eq!(cell(root.as_ref())?, (2, 0));
    assert_eq!(grid(root.as_ref())?.cell_text(1, 0), "Fundação");
    press(&mut root, LEFT);
    assert_eq!(cell(root.as_ref())?, (1, 0));
    // Up from the first row reaches the header; Enter sorts.
    press(&mut root, UP);
    assert_eq!(cell(root.as_ref())?, (0, 0));
    press(&mut root, ENTER);
    assert_eq!(
        grid(root.as_ref())?.sort(),
        Some(("nome".to_string(), SortDirection::Ascending))
    );
    press(&mut root, END);
    assert_eq!(cell(root.as_ref())?, (0, 2));
    press_ctrl(&mut root, END);
    let g = grid(root.as_ref())?;
    assert_eq!(g.focus_cell(), (g.visible_len(), 2));
    press(&mut root, HOME);
    assert_eq!(cell(root.as_ref())?.1, 0);
    press_ctrl(&mut root, HOME);
    assert_eq!(cell(root.as_ref())?, (1, 0));
    // Space toggles the selection; Enter without handler toggles expansion.
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", budget()).with_selection(TreeSelection::Single),
    );
    Frame::draw(&mut root, W, H);
    focus(&mut root);
    press(&mut root, SPACE);
    assert_eq!(grid(root.as_ref())?.selected(), vec![0]);
    press(&mut root, ENTER);
    assert!(grid(root.as_ref())?.is_expanded(0));
    Ok(())
}

#[test]
fn row_mode_follows_the_tree_keys() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(columns(), "nome", budget()).with_row_navigation(true));
    let frame = Frame::draw(&mut root, W, H);
    focus(&mut root);
    let node = |root: &dyn Widget| grid(root).map(|g| g.focused_node());
    press(&mut root, RIGHT);
    assert!(grid(root.as_ref())?.is_expanded(0), "Direita expande");
    press(&mut root, RIGHT);
    assert_eq!(
        node(root.as_ref())?,
        Some(2),
        "Right goes to the first child"
    );
    press(&mut root, RIGHT);
    press(&mut root, RIGHT);
    assert_eq!(node(root.as_ref())?, Some(7), "Sapatas");
    press(&mut root, RIGHT);
    assert_eq!(node(root.as_ref())?, Some(7), "folha: nada");
    press(&mut root, LEFT);
    assert_eq!(node(root.as_ref())?, Some(2), "Esquerda vai ao pai");
    press(&mut root, LEFT);
    assert!(!grid(root.as_ref())?.is_expanded(2), "Esquerda recolhe");
    press(&mut root, LEFT);
    assert_eq!(node(root.as_ref())?, Some(0));
    press(&mut root, END);
    assert_eq!(node(root.as_ref())?, Some(1), "End: last row");
    press(&mut root, HOME);
    assert_eq!(node(root.as_ref())?, Some(0));
    press(&mut root, UP);
    assert_eq!(
        grid(root.as_ref())?.focus_cell().0,
        1,
        "row mode stays in the body"
    );
    press(&mut root, DOWN);
    assert_eq!(node(root.as_ref())?, Some(2));
    // `*` expands the siblings.
    root.handle_event(
        &DomEvent::new(DomEventKind::TextInput("*".into())),
        LayoutRect::default(),
    );
    let g = grid(root.as_ref())?;
    assert!(g.is_expanded(2));
    // The active descendant is the row.
    drop(frame);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let active = q
        .active_descendant_of(root.id())
        .ok_or("descendente ativo")?;
    assert_eq!(active.role, AccessibilityRole::Row);
    assert_eq!(active.level, Some(2));
    Ok(())
}

#[test]
fn sorting_reorders_within_siblings() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(columns(), "nome", budget()).with_expanded(vec![0, 1, 2]));
    Frame::draw(&mut root, W, H);
    let original = names(grid(root.as_ref())?);
    let g = root
        .downcast_mut::<Md3TreeGrid>()
        .ok_or("root is not Md3TreeGrid")?;
    g.toggle_sort(1);
    assert_eq!(
        names(g),
        [
            "Projeto",
            "Elétrica",
            "Arquitetura",
            "Obra",
            "Acabamento",
            "Fundação",
            "Vigas",
            "Sapatas",
            "Estrutura"
        ]
    );
    // Levels never change: the hierarchy stays.
    assert_eq!(g.visible_level(1), Some(2));
    assert_eq!(g.visible_level(6), Some(3));
    g.toggle_sort(1);
    assert_eq!(
        names(g),
        [
            "Obra",
            "Estrutura",
            "Fundação",
            "Sapatas",
            "Vigas",
            "Acabamento",
            "Projeto",
            "Arquitetura",
            "Elétrica"
        ]
    );
    g.toggle_sort(1);
    assert_eq!(g.sort(), None);
    assert_eq!(names(g), original);
    // The tree column sorts by label.
    g.toggle_sort(0);
    assert_eq!(names(g)[0], "Obra");
    assert_eq!(names(g)[1], "Acabamento");
    // Not sortable: ignored.
    g.toggle_sort(2);
    assert_eq!(
        g.sort(),
        Some(("nome".to_string(), SortDirection::Ascending))
    );
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let header = q.by_label("Item").ok_or("header")?;
    assert_eq!(header.sort, Some(AccessibleSort::Ascending));
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn a_hundred_thousand_flattened_rows_mount_at_most_forty() -> Result<(), String> {
    let roots: Vec<TreeNode> = (0..100)
        .map(|r| {
            TreeNode::new(format!("Centro {r:03}"))
                .with_cell("custo", (r * 7 % 100) as i64)
                .with_children(
                    (0..999)
                        .map(|f| {
                            TreeNode::new(format!("Conta {r:03}-{f:03}"))
                                .with_cell("custo", ((f * 7919) % 1000) as i64)
                                .with_cell("resp", "Ana")
                        })
                        .collect(),
                )
        })
        .collect();
    let expanded: Vec<NodeId> = (0..100).collect();
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", VecTreeProvider::new(roots))
            .with_expanded(expanded)
            .with_height(H),
    );
    assert_eq!(grid(root.as_ref())?.visible_len(), 100_000);
    let frame = Frame::draw(&mut root, W, H);
    let g = grid(root.as_ref())?;
    assert!(g.mounted_count() > 0);
    assert!(
        g.mounted_count() <= 40,
        "{} rows mounted",
        g.mounted_count()
    );
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let nodes = q.tree.node_count();
    // Sort 100 000 rows (within each of the 101 sibling groups).
    let g = root
        .downcast_mut::<Md3TreeGrid>()
        .ok_or("root is not Md3TreeGrid")?;
    let start = std::time::Instant::now();
    g.toggle_sort(1);
    let wall = start.elapsed();
    let sort_micros = g.last_sort_micros();
    assert_eq!(g.visible_len(), 100_000);
    assert_eq!(g.visible_level(0), Some(1));
    press_ctrl(&mut root, END);
    let frame = Frame::draw(&mut root, W, H);
    let g = grid(root.as_ref())?;
    assert!(g.mounted_count() <= 40);
    assert_eq!(g.focus_cell().0, 100_000);
    assert!(frame.boxes.len() <= 200, "{} caixas", frame.boxes.len());
    eprintln!(
        "100 000 flattened rows, {} mounted, {nodes} accessibility nodes, \
         sibling sort {} µs (total with flattening {} ms)",
        g.mounted_count(),
        sort_micros,
        wall.as_millis()
    );
    Ok(())
}

/// Roots 0..3 with children answered after `delay` by a conductor timer.
struct Lazy {
    main: MainHandle,
    delay: Duration,
    timers: Vec<TaskHandle>,
}

impl TreeProvider for Lazy {
    fn root_count(&self) -> usize {
        3
    }
    fn root(&self, index: usize) -> NodeId {
        index as NodeId
    }
    fn children(&self, node: NodeId) -> ChildState {
        if node < 3 {
            ChildState::Unloaded
        } else {
            ChildState::Loaded(Vec::new())
        }
    }
    fn has_children(&self, node: NodeId) -> bool {
        node < 3
    }
    fn request_children(&mut self, node: NodeId, reply: ChildReply) {
        let ids: Vec<NodeId> = (0..4).map(|i| 100 + node * 10 + i).collect();
        if let Ok(timer) = self.main.run_after(self.delay, move |_| reply.send(ids)) {
            self.timers.push(timer);
        }
    }
    fn label(&self, node: NodeId) -> String {
        format!("Node {node}")
    }
    fn cell(&self, node: NodeId, column: &str) -> CellValue {
        match column {
            "custo" => CellValue::Integer(node as i64),
            _ => CellValue::Empty,
        }
    }
}

#[test]
fn lazy_children_wake_the_grid_without_polling() -> Result<(), String> {
    let rt = TestRuntime::new();
    let mut host = HeadlessHost::new();
    let provider = Lazy {
        main: host.handle(),
        delay: Duration::from_millis(500),
        timers: Vec::new(),
    };
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", provider)
            .with_checkboxes(true)
            .with_height(H),
    );
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    root.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    Frame::draw(&mut root, W, H);
    root.set_reduced_motion(true);
    focus(&mut root);
    press(&mut root, SPACE);
    press(&mut root, RIGHT);
    assert!(grid(root.as_ref())?.is_loading(0));
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let busy = q
        .by_role(AccessibilityRole::Row)
        .into_iter()
        .any(|r| r.busy && r.expanded == Some(true));
    assert!(busy, "the loading row is busy");
    // The draw applies the theme's motion preference: reduce it again.
    root.set_reduced_motion(true);
    let _ = root.tick(FRAME);
    let mut frames = 0;
    for _ in 0..30 {
        rt.advance(Duration::from_millis(16));
        let _ = host.drain();
        if root.tick(FRAME) {
            frames += 1;
        }
    }
    assert_eq!(frames, 0, "nenhum quadro esperando a resposta");
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
    rt.advance(Duration::from_millis(100));
    let _ = host.drain();
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "um despertar na chegada");
    assert!(root.tick(FRAME), "o quadro da chegada");
    let g = grid(root.as_ref())?;
    assert!(!g.is_loading(0));
    assert_eq!(g.visible_len(), 7);
    assert_eq!(g.cell_text(1, 1), "100");
    assert_eq!(g.check_state(100), CheckState::Checked, "herda a marca");
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("caixa")?;
    assert_idle(root.as_mut(), rect)?;
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn accessibility_exposes_treegrid_rows_and_cells() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", budget())
            .with_label("Budget")
            .with_checkboxes(true)
            .with_expanded(vec![0]),
    );
    Frame::draw(&mut root, W, H);
    focus(&mut root);
    press(&mut root, DOWN);
    press(&mut root, RIGHT);
    press(&mut root, RIGHT);
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let tg = q.by_role(AccessibilityRole::TreeGrid);
    assert_eq!(tg.len(), 1);
    assert_eq!(tg[0].label.as_deref(), Some("Budget"));
    let rows = q.by_role(AccessibilityRole::Row);
    assert_eq!(
        rows.len(),
        7,
        "Obra, Fundação (expandida pela Direita), 2 netos, 2 filhos, Projeto"
    );
    let obra = rows
        .iter()
        .find(|r| r.label.as_deref().is_some_and(|l| l.starts_with("Obra")))
        .ok_or("Obra")?;
    assert_eq!(obra.level, Some(1));
    assert_eq!(obra.expanded, Some(true));
    assert_eq!((obra.pos_in_set, obra.set_size), (Some(1), Some(2)));
    let estrutura = rows
        .iter()
        .find(|r| {
            r.label
                .as_deref()
                .is_some_and(|l| l.starts_with("Estrutura"))
        })
        .ok_or("Estrutura")?;
    assert_eq!(estrutura.level, Some(2));
    assert_eq!(estrutura.expanded, None, "folha");
    assert_eq!(
        (estrutura.pos_in_set, estrutura.set_size),
        (Some(2), Some(3))
    );
    assert_eq!(q.by_role(AccessibilityRole::ColumnHeader).len(), 3);
    // Cell mode: the active descendant is the focused cell (Fundação, Custo).
    let active = q.active_descendant_of(root.id()).ok_or("ativo")?;
    assert_eq!(active.role, AccessibilityRole::GridCell);
    assert_eq!(active.label.as_deref(), Some("300"));
    assert_eq!(active.column_index, Some(1));
    let tree_cell = q.by_label("Obra").ok_or("cell Obra")?;
    assert_eq!(tree_cell.toggled, Some(AccessibleToggled::False));
    Ok(())
}

#[test]
fn clicks_hit_the_chevron_and_the_header() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3TreeGrid::new(columns(), "nome", budget()).with_selection(TreeSelection::Single),
    );
    Frame::draw(&mut root, W, H);
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("caixa")?;
    let g = grid(root.as_ref())?;
    let row_h = g.row_height();
    let header_h = 56.0;
    let first = rect.y + header_h + row_h * 0.5;
    root.handle_event(&DomEvent::click(rect.x + 20.0, first), rect);
    assert!(grid(root.as_ref())?.is_expanded(0), "chevron expande");
    assert!(
        grid(root.as_ref())?.is_animating(),
        "o chevron gira por mola"
    );
    root.handle_event(&DomEvent::click(rect.x + W * 0.6, first + row_h), rect);
    assert_eq!(grid(root.as_ref())?.selected(), vec![2]);
    root.handle_event(&DomEvent::click(rect.x + W * 0.5, rect.y + 10.0), rect);
    assert_eq!(
        grid(root.as_ref())?.sort(),
        Some(("custo".to_string(), SortDirection::Ascending))
    );
    let frames = settle(root.as_mut()).ok_or("does not settle")?;
    assert!(frames > 2);
    assert_idle(root.as_mut(), rect)?;
    Ok(())
}

#[test]
fn matrix_density_and_text_scale() -> Result<(), String> {
    for case in matrix() {
        let what = format!("{case:?}");
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        let mut root: Box<dyn Widget> = Box::new(
            Md3TreeGrid::new(columns(), "nome", budget())
                .with_checkboxes(true)
                .with_expanded(vec![0]),
        );
        let frame = Frame::draw_with(&mut root, W, H, &theme);
        let g = grid(root.as_ref())?;
        let label = case
            .metrics
            .type_style(iron_engine_ui::core::metrics::TypeRole::BodyMedium)
            .line_height;
        assert!(g.row_height() >= label, "{what}: the label fits");
        let q = A11yQuery::of_frame(root.as_ref(), &frame);
        q.assert_tree_valid().map_err(|e| format!("{what}: {e}"))?;
        assert_eq!(q.by_role(AccessibilityRole::Row).len(), 5, "{what}");
        let rect = frame.boxes.get(&root.id()).copied().ok_or("caixa")?;
        assert_idle(root.as_mut(), rect).map_err(|e| format!("{what}: {e}"))?;
    }
    Ok(())
}

/// The expanded set of the tree grid is a two-way signal, as in the tree view.
#[test]
fn expanded_signal_is_two_way_in_the_tree_grid() -> Result<(), String> {
    use iron_engine_ui::core::graph::Signal;
    let expanded = Signal::new(Vec::<NodeId>::new());
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(columns(), "nome", budget()).with_expanded(expanded));
    Frame::draw(&mut root, W, H);
    focus(&mut root);
    // Right on the collapsed "Obra" row opens it and writes the signal.
    press(&mut root, RIGHT);
    assert_eq!(expanded.get(), vec![0]);
    // The app writes the signal: the grid shows the new expansion.
    expanded.set(vec![0, 1]);
    root.tick(FRAME);
    assert_eq!(grid(root.as_ref())?.visible_len(), 7);
    Ok(())
}

/// A tree-grid cell with no value announces the empty marker.
#[test]
fn empty_tree_cells_have_a_spoken_name() -> Result<(), String> {
    let provider = VecTreeProvider::new(vec![
        TreeNode::new("Obra").with_cell("custo", 10),
        TreeNode::new("Projeto"),
    ]);
    let mut root: Box<dyn Widget> =
        Box::new(Md3TreeGrid::new(columns(), "nome", provider).with_label("Budget"));
    let frame = Frame::draw(&mut root, W, H);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let cells = q.by_role(AccessibilityRole::GridCell);
    assert_eq!(cells.len(), 6, "2 rows × 3 columns");
    assert!(
        cells
            .iter()
            .all(|c| !c.label.as_deref().unwrap_or("").trim().is_empty()),
        "{cells:?}"
    );
    Ok(())
}
