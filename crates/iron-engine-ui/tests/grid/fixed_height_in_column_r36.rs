//! A small `Md3DataGrid` with a fixed height, placed in an ordinary
//! column inside an `Md3ScrollView` (as a gallery page with cards and a table
//! does), must lay out its header and rows and paint their text. Before the
//! fix the rows and cells had 0×0 rectangles and nothing was drawn.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    CellValue, Column, ListSelection, Md3DataGrid, Md3ScrollView, StateObserver, VecRowProvider,
};

const MODULES: [&str; 3] = ["iron-engine-ui", "iron-engine-runtime", "md3-design"];

fn grid() -> Md3DataGrid {
    let text = |s: &str| CellValue::Text(s.to_string());
    let rows = MODULES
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
        VecRowProvider::new(["ID", "Módulo", "Versão", "Status"], rows),
    )
    .with_label("Modules")
    .with_selection(ListSelection::Multi)
    .with_height(200.0)
}

/// Column with a title, the grid and a trailing text, inside a scroll view.
fn page_with(grid: Box<dyn Widget>) -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style = col
        .style
        .with_padding_all(16.0)
        .with_gap(12.0)
        .with_width(CssValue::Percent(100.0));
    col.add_child(Md3Text::new("Tabela"));
    col.add_child_box(grid);
    col.add_child(Md3Text::new("Linhas selecionadas: []"));
    let mut view = Md3ScrollView::new(col);
    view.style.width = CssValue::Percent(100.0);
    Box::new(view)
}

fn check(root: &mut Box<dyn Widget>) -> Result<(), String> {
    // The provider answers after the first frame: draw, let the widgets
    // tick, and draw again, as a host does.
    let _ = Frame::draw(root, 900.0, 600.0);
    let _ = settle(root.as_mut());
    let frame = Frame::draw(root, 900.0, 600.0);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let grid = q
        .by_role(AccessibilityRole::Grid)
        .into_iter()
        .next()
        .ok_or("no grid in the tree")?;
    assert!(
        (grid.bounds.height - 200.0).abs() < 1.0,
        "grid height {}",
        grid.bounds.height
    );
    for header in q.by_role(AccessibilityRole::ColumnHeader) {
        assert!(
            header.bounds.height > 0.0 && header.bounds.y >= grid.bounds.y,
            "header {:?} has no height or sits outside the grid {:?}",
            header,
            grid.bounds
        );
    }
    let rows = q.by_role(AccessibilityRole::Row);
    assert_eq!(rows.len(), MODULES.len(), "rows: {rows:?}");
    for row in &rows {
        assert!(
            row.bounds.height > 0.0 && row.bounds.width > 0.0,
            "row without a rectangle: {row:?}"
        );
        assert!(
            row.bounds.y >= grid.bounds.y
                && row.bounds.y + row.bounds.height <= grid.bounds.y + grid.bounds.height + 0.5,
            "row outside the grid: {:?} vs {:?}",
            row.bounds,
            grid.bounds
        );
    }
    let cells = q.by_role(AccessibilityRole::GridCell);
    assert!(
        cells.iter().all(|c| c.bounds.height > 0.0),
        "cells without height: {cells:?}"
    );
    let painted: Vec<String> = frame.text.iter().map(|t| t.text.to_string()).collect();
    for expected in ["ID", "Módulo", "Versão", "Status"].iter().chain(&MODULES) {
        assert!(
            painted.iter().any(|t| t == expected),
            "text {expected:?} not painted; painted: {painted:?}"
        );
    }
    Ok(())
}

/// The gallery shows every page inside an animated container (page
/// transitions). `Md3Animated` and `Md3Transform` handed their content only
/// the boxes of the *semantic* tree; the grid's header row and body are
/// layout children that are not semantic nodes (rows and cells are virtual),
/// so the grid never learned where its header and body were: 0×0 rows and
/// cells, no header text.
#[test]
fn fixed_height_grid_inside_an_animated_container_keeps_header_and_rows() -> Result<(), String> {
    let animated = Md3Animated::new(MotionProps::new(), grid());
    let mut root = page_with(Box::new(animated));
    check(&mut root)
}

#[test]
fn fixed_height_grid_inside_a_transform_keeps_header_and_rows() -> Result<(), String> {
    let transformed = Md3Transform::new(iron_engine_ui::render::Affine2::IDENTITY, grid());
    let mut root = page_with(Box::new(transformed));
    check(&mut root)
}

#[test]
fn fixed_height_grid_keeps_header_and_rows_with_a_retained_engine() -> Result<(), String> {
    let animated = Md3Animated::new(MotionProps::new(), StateObserver::new(grid(), |_| {}));
    let mut root = page_with(Box::new(animated));
    let mut engine = LayoutEngine::new();
    for _ in 0..4 {
        let _ = draw_retained(&mut root, &mut engine);
        let _ = settle(root.as_mut());
    }
    let frame = draw_retained(&mut root, &mut engine);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let headers = q.by_role(AccessibilityRole::ColumnHeader);
    assert!(
        !headers.is_empty() && headers.iter().all(|h| h.bounds.height > 0.0),
        "{headers:?}"
    );
    let rows = q.by_role(AccessibilityRole::Row);
    assert_eq!(rows.len(), MODULES.len(), "rows: {rows:?}");
    assert!(rows.iter().all(|r| r.bounds.height > 0.0), "{rows:?}");
    Ok(())
}

/// Like a host: one `LayoutEngine` kept across frames (retained layout).
fn draw_retained(root: &mut Box<dyn Widget>, engine: &mut LayoutEngine) -> Frame {
    let mut frame = Frame::default();
    let theme = ThemeManager::default();
    render_widget_tree(
        root,
        engine,
        &CssContext::new(900.0, 600.0).with_ui_metrics(theme.ui_metrics()),
        &theme,
        900.0,
        600.0,
        &mut RenderOutput::new(
            &mut frame.instances,
            &mut frame.text,
            &mut frame.overlay_instances,
            &mut frame.overlay_text,
            &mut frame.hits,
            &mut frame.boxes,
        ),
    );
    frame
}

#[test]
fn fixed_height_grid_in_a_column_lays_out_rows() -> Result<(), String> {
    let mut root = page_with(Box::new(grid()));
    check(&mut root)
}

#[test]
fn fixed_height_grid_under_a_state_observer_lays_out_rows() -> Result<(), String> {
    let mut root = page_with(Box::new(StateObserver::new(grid(), |_| {})));
    check(&mut root)
}

/// The cause behind the empty table: the demo's column ids ("modulo") did
/// not match the provider's column names ("Módulo"), and every cell read
/// missed silently. The grid now reconciles by title (ignoring case and
/// accents), then by position; a column with no match stays empty.
#[test]
fn mismatched_column_ids_are_reconciled_by_title_then_position() {
    let g = grid();
    assert_eq!(
        g.cell_value(0, "modulo"),
        CellValue::Text("iron-engine-ui".into()),
        "by title: \"Módulo\" ~ \"modulo\""
    );
    assert_eq!(g.cell_value(2, "versao"), CellValue::Text("0.1.0".into()));
    assert_eq!(g.cell_value(0, "id"), CellValue::Integer(1));

    // No title matches, same count: by position.
    let text = |s: &str| CellValue::Text(s.to_string());
    let positional = Md3DataGrid::new(
        vec![Column::new("a", "Primeira"), Column::new("b", "Segunda")],
        VecRowProvider::new(["x", "y"], vec![vec![text("1"), text("2")]]),
    );
    assert_eq!(positional.cell_value(0, "a"), text("1"));
    assert_eq!(positional.cell_value(0, "b"), text("2"));

    // Ids that match are never remapped, even with other mismatches around.
    let partial = Md3DataGrid::new(
        vec![Column::new("x", "Primeira"), Column::new("b", "Segunda")],
        VecRowProvider::new(["x", "y"], vec![vec![text("1"), text("2")]]),
    );
    assert_eq!(partial.cell_value(0, "x"), text("1"));
    assert_eq!(
        partial.cell_value(0, "b"),
        CellValue::Empty,
        "no title, no position"
    );
}

#[test]
fn fixed_height_grid_alone_lays_out_rows() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(grid());
    check(&mut root)
}
