//! Engine work counters and the idle contract.
//! A settled tree must not report active ticks; an animating one must.
use iron_engine_ui::core::diagnostics::{process_cpu_time, UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

fn animated_root() -> (Md3MotionView, MotionController) {
    let motion = MotionController::default();
    (
        Md3MotionView::new(MotionKind::Spring, motion.clone()),
        motion,
    )
}

#[test]
fn active_ticks_count_only_while_something_animates() {
    let diagnostics = UiDiagnostics::new(64);
    let (view, motion) = animated_root();
    let mut app = WinitApp::new("Idle", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(view);
    let start = Instant::now();
    // Settle whatever the initial state requires.
    let mut now = start;
    for _ in 0..600 {
        now += Duration::from_millis(16);
        if !app.step_frame_with_now(now).1 {
            break;
        }
    }
    let settled = diagnostics.frame_counters();
    for _ in 0..120 {
        now += Duration::from_millis(16);
        assert!(
            !app.step_frame_with_now(now).1,
            "settled tree kept animating"
        );
    }
    assert_eq!(
        diagnostics.frame_counters().since(settled).work.performed(),
        WorkCounters::default(),
        "a settled tree must not tick, lay out or rebuild semantics"
    );

    motion.set_target(1.0);
    let before = diagnostics.frame_counters();
    now += Duration::from_millis(16);
    app.step_frame_with_now(now);
    now += Duration::from_millis(16);
    assert!(
        app.step_frame_with_now(now).1,
        "retargeted spring must animate"
    );
    assert!(diagnostics.frame_counters().since(before).work.active_ticks >= 1);
}

#[test]
fn request_exit_is_recorded_without_a_window() {
    let mut app = WinitApp::new("Exit", 320, 240);
    assert!(!app.exit_requested());
    app.request_exit();
    assert!(app.exit_requested());
}

#[test]
fn process_cpu_time_is_reported_where_the_platform_exposes_it() {
    let sample = process_cpu_time();
    use iron_engine_ui::platform::OsFamily;
    // Linux: /proc/self/stat; macOS: getrusage.
    if matches!(
        iron_engine_ui::platform::detect_family(),
        OsFamily::Windows | OsFamily::Linux | OsFamily::MacOs
    ) {
        assert!(sample.is_some());
    } else {
        assert!(sample.is_none());
    }
}

// ------------------------------------------------------------------ Data widgets in the host
//
// Data widgets in the host: settled, they neither tick nor do layout work
// in the idle steps. Each one is assembled by the `revision_10_perf_*` tests.

const HOST_W: u32 = 800;
const HOST_H: u32 = 600;

fn new_host(root: impl Widget + 'static) -> (WinitApp, UiDiagnostics) {
    let diagnostics = UiDiagnostics::new(64);
    let app = WinitApp::new("Rest", HOST_W, HOST_H)
        .with_diagnostics(diagnostics.clone())
        .with_root(root);
    (app, diagnostics)
}

/// Frames and steps until there is no animation (cap of 600 iterations).
fn settle_host(app: &mut WinitApp, now: &mut Instant) {
    for _ in 0..600 {
        assert!(app.build_main_scene(HOST_W, HOST_H), "layout rejected");
        *now += Duration::from_millis(16);
        if !app.step_frame_with_now(*now).1 {
            break;
        }
    }
    assert!(app.build_main_scene(HOST_W, HOST_H), "layout rejected");
}

/// Idle steps after settling: nothing animates and no work is done.
fn assert_idle_steps(
    app: &mut WinitApp,
    diagnostics: &UiDiagnostics,
    now: &mut Instant,
    what: &str,
) {
    let settled = diagnostics.frame_counters();
    for _ in 0..120 {
        *now += Duration::from_millis(16);
        assert!(
            !app.step_frame_with_now(*now).1,
            "{what}: settled tree kept animating"
        );
    }
    assert_eq!(
        diagnostics.frame_counters().since(settled).work.performed(),
        WorkCounters::default(),
        "{what}: a settled tree must not tick, lay out or rebuild semantics"
    );
}

fn assert_settled_host_is_idle(root: impl Widget + 'static, what: &str) {
    let (mut app, diagnostics) = new_host(root);
    let mut now = Instant::now();
    settle_host(&mut app, &mut now);
    assert_idle_steps(&mut app, &diagnostics, &mut now, what);
}

#[test]
fn a_settled_data_grid_is_idle() {
    use iron_engine_ui::widgets::{CellValue, Column, ColumnWidth, Md3DataGrid, VecRowProvider};
    let data = (0..5_000)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Customer {i}")),
                CellValue::Number((i % 1000) as f64 / 4.0),
            ]
        })
        .collect();
    let provider = VecRowProvider::new(["id", "nome", "valor"], data);
    let columns = vec![
        Column::new("id", "Code").with_width(ColumnWidth::Fixed(110.0)),
        Column::new("nome", "Name").with_width(ColumnWidth::Flex(1.0)),
        Column::new("valor", "Value").with_width(ColumnWidth::Fixed(140.0)),
    ];
    let grid = Md3DataGrid::new(columns, provider)
        .with_label("Customers")
        .with_height(400.0);
    assert_settled_host_is_idle(grid, "data grid");
}

#[test]
fn a_settled_tree_view_is_idle() {
    use iron_engine_ui::widgets::tree_view::{Md3TreeView, NodeId, TreeNode, VecTreeProvider};
    let nodes: Vec<TreeNode> = (0..50)
        .map(|r| {
            TreeNode::new(format!("Folder {r}")).with_children(
                (0..200)
                    .map(|f| TreeNode::new(format!("arquivo-{r}-{f}")))
                    .collect(),
            )
        })
        .collect();
    let expanded: Vec<NodeId> = (0..50 as NodeId).collect();
    let tree = Md3TreeView::new(VecTreeProvider::new(nodes))
        .with_expanded(expanded)
        .with_height(400.0);
    assert_settled_host_is_idle(tree, "tree view");
}

#[test]
fn a_settled_tree_grid_is_idle() {
    use iron_engine_ui::widgets::data_grid::{CellValue, Column};
    use iron_engine_ui::widgets::tree_grid::Md3TreeGrid;
    use iron_engine_ui::widgets::tree_view::{TreeNode, VecTreeProvider};
    let item =
        |name: &str, cost: i64| TreeNode::new(name).with_cell("custo", CellValue::Integer(cost));
    let nodes = (0..50)
        .map(|r| {
            item(&format!("Work {r}"), 1_000 + r).with_children(
                (0..100)
                    .map(|f| item(&format!("Step {r}-{f}"), f))
                    .collect(),
            )
        })
        .collect();
    let columns = vec![
        Column::new("nome", "Item").with_sortable(true),
        Column::new("custo", "Cost").with_sortable(true),
    ];
    let grid = Md3TreeGrid::new(columns, "nome", VecTreeProvider::new(nodes));
    assert_settled_host_is_idle(grid, "tree grid");
}

#[cfg(feature = "charts")]
#[test]
fn a_settled_chart_is_idle() {
    use iron_engine_ui::charts::{Md3Chart, Series};
    let chart = Md3Chart::bar(
        vec!["Jan".into(), "Feb".into(), "Mar".into()],
        vec![
            Series::from_values("2025", &[10.0, 20.0, 15.0]),
            Series::from_values("2026", &[12.0, 18.0, 30.0]),
        ],
    )
    .with_title("Sales");
    let (mut app, diagnostics) = new_host(chart);
    let mut now = Instant::now();
    // The plot is drawn by a worker (the entry ends, the final drawing
    // starts) and adopted on its wake. That wake is work with a cause, not
    // idle work: wait for it before measuring. (On a loaded machine it used
    // to land inside the idle steps: one host tick.)
    let mut drawing = true;
    for _ in 0..10_000 {
        settle_host(&mut app, &mut now);
        drawing = app
            .root_widget()
            .and_then(|r| r.as_any().downcast_ref::<Md3Chart>())
            .is_some_and(Md3Chart::is_rasterizing);
        if !drawing {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!drawing, "the plot is still being drawn");
    assert_idle_steps(&mut app, &diagnostics, &mut now, "chart");
}

#[cfg(feature = "image-png")]
#[test]
fn a_settled_image_is_idle() {
    use iron_engine_ui::widgets::Md3Image;
    let seed = 9u8;
    let pixels: Vec<u8> = (0..300 * 300)
        .flat_map(|i: u32| [(i as u8).wrapping_add(seed), seed, (i / 300) as u8, 128])
        .collect();
    let image = Md3Image::new(ImageSource::rgba(300, 300, pixels)).with_size(64.0, 64.0);
    let (mut app, diagnostics) = new_host(image);
    let mut now = Instant::now();
    // The load runs on the compute executor: wait for adoption before measuring.
    for _ in 0..10_000 {
        assert!(app.build_main_scene(HOST_W, HOST_H), "layout rejected");
        now += Duration::from_millis(16);
        app.step_frame_with_now(now);
        let loaded = app
            .root_widget()
            .and_then(|r| r.as_any().downcast_ref::<Md3Image>())
            .is_some_and(|img| !img.is_decoding() && img.texture().is_some());
        if loaded {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    settle_host(&mut app, &mut now);
    assert_idle_steps(&mut app, &diagnostics, &mut now, "image");
}

#[test]
fn a_settled_virtual_list_is_idle() {
    use iron_engine_ui::widgets::Md3VirtualList;
    let list = Md3VirtualList::from_labels(10_000, |i| format!("Item {i}")).with_height(400.0);
    assert_settled_host_is_idle(list, "virtual list");
}
