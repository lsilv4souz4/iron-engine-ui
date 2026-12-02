//! A sparkline as an `Md3DataGrid` cell (`Column::with_cell`).
//! The grid hosts the cell widget: the sparkline enters the grid's widget tree,
//! is rasterized by the frame and settles without idle work.
#![cfg(feature = "charts")]

use crate::support;
use crate::support::charts::check;
use support::*;

use iron_engine_ui::charts::{Md3Plot, Md3Sparkline, Sparkline, SPARKLINE_HEIGHT};
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use iron_engine_ui::widgets::{CellValue, Column, ColumnWidth, Md3DataGrid, VecRowProvider};

type R = Result<(), String>;

const W: f32 = 640.0;
const H: f32 = 320.0;

/// Series of values of row `row` (deterministic).
fn series_of(row: usize) -> Vec<f64> {
    (0..12)
        .map(|i| f64::from(((i + row * 3) % 7) as u32) + f64::from(row as u32) * 0.5)
        .collect()
}

fn grid() -> Md3DataGrid {
    let columns = vec![
        Column::new("nome", "Series").with_sortable(true),
        Column::new("tendencia", "Trend")
            .with_width(ColumnWidth::Fixed(180.0))
            .with_cell(|row| {
                Box::new(
                    Md3Sparkline::sparkline(format!("Series {row}"), series_of(row))
                        .with_height(24.0),
                )
            }),
    ];
    let rows = (0..3)
        .map(|i| {
            vec![
                CellValue::Text(format!("Product {i}")),
                CellValue::Number(f64::from(i as u32)),
            ]
        })
        .collect();
    Md3DataGrid::new(columns, VecRowProvider::new(["nome", "tendencia"], rows))
        .with_label("Series")
        .with_height(H)
}

/// Looks for the sparkline among the grid's children (the cell with its own widget).
fn find_sparkline(w: &dyn Widget) -> Option<&Md3Plot<Sparkline>> {
    if let Some(s) = w.as_any().downcast_ref::<Md3Plot<Sparkline>>() {
        return Some(s);
    }
    w.children().iter().find_map(|c| find_sparkline(c.as_ref()))
}

fn sparkline_of(root: &dyn Widget) -> Result<&Md3Plot<Sparkline>, String> {
    find_sparkline(root).ok_or_else(|| "no sparkline among the grid's children".to_string())
}

#[test]
fn sparkline_cell_is_hosted_and_rasterized_by_the_grid() -> R {
    let mut root: Box<dyn Widget> = Box::new(grid());
    let frame = Frame::draw(&mut root, W, H);
    let spark = sparkline_of(root.as_ref())?;
    check(
        spark.summary().starts_with("Sparkline of Series"),
        format!("cell summary: {}", spark.summary()),
    )?;
    // The cell takes the 24 dp box the grid gave it.
    let rect = *frame
        .boxes
        .get(&spark.id())
        .ok_or("the cell sparkline has no box in the frame")?;
    check(
        (rect.height - 24.0).abs() < 1.0,
        format!("cell height: {}", rect.height),
    )?;
    // Cell paint: the sparkline rasterizes and hands over a texture.
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    spark.render(rect, rect, &theme, &mut prims);
    spark.render_text(rect, rect, &theme, &mut text);
    let mut out: Vec<PaintCommand> = Vec::new();
    spark.ordered_paint(rect, rect, &theme, &prims, &text, false, &mut out);
    check(
        out.iter()
            .any(|c| matches!(c, PaintCommand::ExternalTexture { .. })),
        "the cell sparkline did not deliver an ExternalTexture",
    )?;
    check(
        spark.rasters_built() > 0,
        "the cell sparkline was not rasterized",
    )?;
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    check(
        !q.by_role(AccessibilityRole::Grid).is_empty(),
        "the grid has no grid node",
    )?;
    check(
        frame.boxes.len() > 3,
        "frame without layout boxes for the grid",
    )
}

#[test]
fn sparkline_cell_settles_and_idles() -> R {
    let theme = ThemeManager::default();
    let mut root: Box<dyn Widget> = Box::new(grid());
    let mut frames = 0;
    loop {
        Frame::draw(&mut root, W, H);
        if !root.tick(FRAME) {
            break;
        }
        frames += 1;
        check(frames < 600, "the grid with a sparkline does not settle")?;
    }
    let base = sparkline_of(root.as_ref())?.rasters_built();
    for _ in 0..2 {
        Frame::draw(&mut root, W, H);
        check(
            !root.tick(FRAME),
            "the grid with a sparkline is not at rest",
        )?;
    }
    Frame::draw(&mut root, W, H);
    let now = sparkline_of(root.as_ref())?.rasters_built();
    check(now == base, format!("rest rasterized: {base} -> {now}"))?;
    let rect = LayoutRect::new(0.0, 0.0, W, H);
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    root.render(rect, rect, &theme, &mut prims);
    root.render_text(rect, rect, &theme, &mut text);
    check(!prims.is_empty(), "the grid painted no primitives")
}

#[test]
fn sparkline_height_default_is_the_constant() -> R {
    check(
        (SPARKLINE_HEIGHT - 32.0).abs() < f32::EPSILON,
        format!("default sparkline height: {SPARKLINE_HEIGHT}"),
    )
}
