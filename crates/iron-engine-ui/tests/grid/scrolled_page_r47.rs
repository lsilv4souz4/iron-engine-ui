//! A page with cards and a table, scrolled. In the
//! native window the grid's header was seen drawn over its rows after a
//! wheel; these guards pin what that is not: the paint cache (a frame drawn
//! with it places every text where a frame drawn from scratch does) and the
//! grid's own scroll (a wheel over it keeps the header above the rows). The
//! window defect itself is not reproduced here yet (report, section 35).
#![allow(clippy::expect_used)]

use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::{
    CellValue, Column, ListSelection, Md3DataGrid, Md3ScrollView, VecRowProvider,
};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: u32 = 900;
const H: u32 = 600;
/// Lines above the grid: its header starts near the bottom of the window,
/// as on the gallery page, and comes up as the page scrolls.
const ROWS_ABOVE: usize = 14;

/// The table of the gallery page: three modules, multi-select, 200 pt tall.
fn grid() -> Md3DataGrid {
    let text = |s: &str| CellValue::Text(s.to_string());
    let rows = ["iron-engine-ui", "iron-engine-runtime", "md3-design"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            vec![
                CellValue::Integer(i as i64 + 1),
                text(name),
                text("0.1.0"),
                text("Ativo"),
            ]
        })
        .collect();
    Md3DataGrid::new(
        vec![
            Column::new("id", "ID"),
            Column::new("modulo", "Módulo"),
            Column::new("versao", "Versão"),
            Column::new("status", "Status"),
        ],
        VecRowProvider::new(["id", "modulo", "versao", "status"], rows),
    )
    .with_label("Modules")
    .with_selection(ListSelection::Multi)
    .with_height(200.0)
}

fn page(rows_above: usize) -> Md3ScrollView {
    let grid = grid();
    let mut col = FlexContainer::col();
    col.style = col
        .style
        .with_padding_all(16.0)
        .with_gap(12.0)
        .with_width(CssValue::Percent(100.0));
    for i in 0..rows_above {
        col.add_child(Md3Text::new(format!("Linha de cima {i}")));
    }
    col.add_child(Md3Text::new("Tabela"));
    col.add_child(grid);
    col.add_child(Md3Text::new("Linhas selecionadas: []"));
    for i in 0..ROWS_ABOVE {
        col.add_child(Md3Text::new(format!("Linha de baixo {i}")));
    }
    let mut view = Md3ScrollView::new(col);
    view.style.width = CssValue::Percent(100.0);
    view
}

/// Text of the grid (header and cells) as `(text, x, baseline)`, after the
/// page was scrolled by `wheel` steps of 120 points.
fn grid_text(retained: bool, wheel: &[f32]) -> Vec<(String, i32, i32)> {
    let mut app = WinitApp::new("scrolled page", W, H)
        .with_retained_paint(retained)
        .with_root(page(ROWS_ABOVE));
    let start = Instant::now();
    let mut i = 0_u64;
    let mut frame = |app: &mut WinitApp| {
        i += 1;
        app.drain_pending_tasks();
        app.step_frame_with_now(start + Duration::from_millis(16 * i));
        assert!(app.build_main_scene(W, H));
    };
    for _ in 0..6 {
        frame(&mut app);
    }
    for dy in wheel {
        // Wheel notches 60 ms apart, as a hand gives them: the smooth
        // scroll of one is still running when the next arrives.
        for _ in 0..4 {
            assert!(app.inject_wheel(LogicalPoint::new(450.0, 300.0), 0.0, *dy));
            for _ in 0..4 {
                frame(&mut app);
            }
        }
        for _ in 0..60 {
            frame(&mut app);
        }
    }
    let wanted = [
        "ID",
        "Módulo",
        "Versão",
        "Status",
        "1",
        "2",
        "3",
        "iron-engine-ui",
        "iron-engine-runtime",
        "md3-design",
    ];
    let (_, text, _, _) = app.frame_commands();
    let mut out: Vec<(String, i32, i32)> = text
        .iter()
        .filter(|t| wanted.contains(&t.text.as_ref()))
        .map(|t| {
            (
                t.text.to_string(),
                t.x.round() as i32,
                t.baseline_y.round() as i32,
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_scrolled_page_draws_the_grid_where_a_fresh_frame_does() {
    for wheel in [
        vec![-120.0],
        vec![-120.0, 120.0, -120.0],
        vec![-120.0, -120.0, -120.0],
    ] {
        let fresh = grid_text(false, &wheel);
        let retained = grid_text(true, &wheel);
        assert!(!fresh.is_empty(), "the grid is on screen after {wheel:?}");
        assert_eq!(retained, fresh, "after wheel {wheel:?}");
    }
}

/// The grid scrolled inside itself (a wheel over it: the header and three
/// rows are 12 points taller than the grid). The header stays on top, the
/// rows slide under it, and nothing is drawn twice.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_wheel_over_the_grid_keeps_the_header_above_the_rows() {
    for (retained, scale) in [(false, 1.0), (true, 1.0), (false, 2.0), (true, 2.0)] {
        let mut app = WinitApp::new("grid wheel", W, H)
            .with_retained_paint(retained)
            .with_root(page(2));
        app.set_scale_override(Some(scale));
        let start = Instant::now();
        let mut i = 0_u64;
        let mut frame = |app: &mut WinitApp| {
            i += 1;
            app.drain_pending_tasks();
            app.step_frame_with_now(start + Duration::from_millis(16 * i));
            assert!(app.build_main_scene(W, H));
        };
        for _ in 0..6 {
            frame(&mut app);
        }
        let find = |app: &WinitApp, text: &str| -> Option<(f32, [f32; 4])> {
            let (_, commands, _, _) = app.frame_commands();
            commands
                .iter()
                .find(|t| t.text.as_ref() == text)
                .map(|t| (t.baseline_y, t.clip_bounds))
        };
        let (header_before, _) = find(&app, "Módulo").expect("header drawn");
        // A point inside the grid, between the header and the first row.
        let at = LogicalPoint::new(300.0, header_before + 30.0);
        for dy in [-120.0_f32, 120.0, -120.0] {
            assert!(app.inject_wheel(at, 0.0, dy));
            for _ in 0..40 {
                frame(&mut app);
            }
            let (header, _) = find(&app, "Módulo").expect("header drawn");
            let (first, clip) = find(&app, "iron-engine-ui").expect("row drawn");
            assert_eq!(
                header, header_before,
                "retained {retained}, scale {scale}, wheel {dy}: the header does not move"
            );
            assert!(
                first > header + 30.0 || clip[1] >= header,
                "retained {retained}, scale {scale}, wheel {dy}: row 1 at {first} (clip {clip:?}) over the header at {header}"
            );
        }
    }
}

/// The defect seen in the native window: with reduced motion (Windows with
/// visual effects off) a wheel notch scrolls the page at once, and the host
/// paints ONE frame. The layout is reused (scrolling only shifts the paint),
/// and the grid, which keeps its header's rectangle from the last layout,
/// drew the header where it was before the scroll while the rows moved.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn one_frame_after_a_page_scroll_moves_the_header_with_the_rows() {
    let mut app = WinitApp::new("one frame", W, H)
        .with_retained_paint(true)
        .with_root(page(6));
    app.theme_manager_mut().set_reduced_motion(true);
    let start = Instant::now();
    let mut i = 0_u64;
    let mut frame = |app: &mut WinitApp| {
        i += 1;
        app.drain_pending_tasks();
        app.step_frame_with_now(start + Duration::from_millis(16 * i));
        assert!(app.build_main_scene(W, H));
    };
    for _ in 0..30 {
        frame(&mut app);
    }
    let y = |app: &WinitApp, label: &str| -> f32 {
        let (_, text, _, _) = app.frame_commands();
        text.iter()
            .find(|t| t.text.as_ref() == label)
            .map(|t| t.baseline_y)
            .expect("drawn")
    };
    let (header, row) = (y(&app, "Módulo"), y(&app, "iron-engine-ui"));
    // Over the page, away from the grid.
    assert!(app.inject_wheel(LogicalPoint::new(450.0, 60.0), 0.0, -40.0));
    frame(&mut app);
    let (header_after, row_after) = (y(&app, "Módulo"), y(&app, "iron-engine-ui"));
    assert!(
        row_after < row,
        "the page scrolled: row {row} -> {row_after}"
    );
    assert_eq!(
        header_after - header,
        row_after - row,
        "the header moves with the rows in the same frame"
    );
}

/// The cause of the defect seen in the native window: the gallery
/// shows each page inside an `Md3Transform` (page transitions), inside the
/// page's scroll view. The transform handed its content the boxes shifted by
/// where it was PAINTED in the previous frame; after a scroll, a frame whose
/// layout runs (here a label changes in the same frame) gave the grid the
/// boxes of before the scroll, and the grid drew its header there while the
/// rows moved.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_scroll_and_a_layout_in_one_frame_move_the_header_inside_a_transform() {
    scroll_and_layout_in_one_frame(|col| {
        Box::new(Md3Transform::new(
            iron_engine_ui::render::Affine2::IDENTITY,
            col,
        ))
    });
}

/// The same with `Md3Animated`, which hands its content the boxes the same
/// way.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_scroll_and_a_layout_in_one_frame_move_the_header_inside_an_animated_box() {
    scroll_and_layout_in_one_frame(|col| Box::new(Md3Animated::new(MotionProps::new(), col)));
}

fn scroll_and_layout_in_one_frame(wrap: impl FnOnce(FlexContainer) -> Box<dyn Widget>) {
    let label = Signal::new("Pronto".to_string());
    let mut col = FlexContainer::col();
    col.style = col
        .style
        .with_padding_all(16.0)
        .with_gap(12.0)
        .with_width(CssValue::Percent(100.0));
    for i in 0..6 {
        col.add_child(Md3Text::new(format!("Linha de cima {i}")));
    }
    col.add_child(Md3Text::new(Prop::derived(move || label.get())));
    col.add_child(grid());
    for i in 0..20 {
        col.add_child(Md3Text::new(format!("Linha de baixo {i}")));
    }
    let mut holder = FlexContainer::col();
    holder.style.width = CssValue::Percent(100.0);
    holder.add_child_box(wrap(col));
    let mut view = Md3ScrollView::new(holder);
    view.style.width = CssValue::Percent(100.0);
    let mut app = WinitApp::new("transform", W, H)
        .with_retained_paint(true)
        .with_root(view);
    app.theme_manager_mut().set_reduced_motion(true);
    let start = Instant::now();
    let mut i = 0_u64;
    let mut frame = |app: &mut WinitApp| {
        i += 1;
        app.drain_pending_tasks();
        app.step_frame_with_now(start + Duration::from_millis(16 * i));
        assert!(app.build_main_scene(W, H));
    };
    for _ in 0..30 {
        frame(&mut app);
    }
    let y = |app: &WinitApp, text: &str| -> f32 {
        let (_, commands, _, _) = app.frame_commands();
        commands
            .iter()
            .find(|t| t.text.as_ref() == text)
            .map(|t| t.baseline_y)
            .expect("drawn")
    };
    let (header, row) = (y(&app, "Módulo"), y(&app, "iron-engine-ui"));
    // The host's own settled-frame check sees this defect without
    // knowing the table: the frame of the wheel, drawn again from scratch,
    // must be the same picture.
    app.set_settle_check(true);
    assert!(app.inject_wheel(LogicalPoint::new(450.0, 60.0), 0.0, -40.0));
    label.set("Salvo".to_string());
    frame(&mut app);
    let (header_after, row_after) = (y(&app, "Módulo"), y(&app, "iron-engine-ui"));
    frame(&mut app);
    let unsettled: Vec<String> = iron_engine_runtime::observe::faults()
        .into_iter()
        .filter(|f| f.kind == "frame_not_settled")
        .map(|f| f.message)
        .collect();
    assert_eq!(unsettled, Vec::<String>::new());
    assert!(
        row_after < row,
        "the page scrolled: row {row} -> {row_after}"
    );
    assert_eq!(
        header_after - header,
        row_after - row,
        "the header moves with the rows in the same frame"
    );
}
