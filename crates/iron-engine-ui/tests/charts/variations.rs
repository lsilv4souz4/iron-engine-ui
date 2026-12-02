//! Variations of `Md3Chart` (stacked bars, 100 %, horizontal,
//! stacked area, steps, smoothed, bubbles and combined with a secondary
//! axis). Each variation announces its own type, navigates by keyboard,
//! exposes the data table, exports CSV, settles the entry without idle
//! work and handles large series.
#![cfg(feature = "charts")]

use crate::support;
use crate::support::charts::check;
use crate::support::charts::frame;
use crate::support::charts::some;
use support::*;

use iron_engine_ui::charts::{Curve, Md3Chart, Series};
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;

type R = Result<(), String>;

fn cats() -> Vec<String> {
    vec!["North".into(), "South".into(), "East".into()]
}

fn two_bar_series() -> Vec<Series> {
    vec![
        Series::from_values("2025", &[10.0, 20.0, 15.0]),
        Series::from_values("2026", &[12.0, 18.0, 30.0]),
    ]
}

fn three_area_series() -> Vec<Series> {
    vec![
        Series::from_values("Paper", &[4.0, 6.0, 5.0, 7.0]),
        Series::from_values("Glass", &[3.0, 2.0, 4.0, 3.5]),
        Series::from_values("Metal", &[1.0, 2.5, 2.0, 1.5]),
    ]
}

fn two_line_series() -> Vec<Series> {
    vec![
        Series::from_values("Revenue", &[3.0, 5.0, 4.0, 8.0, 6.0]),
        Series::from_values("Cost", &[2.0, 2.5, 3.0, 3.5, 4.0]),
    ]
}

fn bubble_parts() -> (Vec<Series>, Vec<Vec<f64>>) {
    let series = vec![
        Series::new("Sales", vec![(1.0, 10.0), (2.0, 14.0), (3.0, 9.0)]),
        Series::new("Cost", vec![(1.0, 6.0), (2.0, 7.0), (3.0, 11.0)]),
    ];
    let sizes = vec![vec![4.0, 9.0, 2.0], vec![3.0, 1.0, 6.0]];
    (series, sizes)
}

/// All variations: (label, expected summary prefix, chart).
fn variations() -> Vec<(&'static str, &'static str, Md3Chart)> {
    let (bubble_series, sizes) = bubble_parts();
    vec![
        (
            "stacked",
            "Stacked bar chart",
            Md3Chart::stacked_bar(cats(), two_bar_series()),
        ),
        (
            "100%",
            "100% stacked bar chart",
            Md3Chart::percent_bar(cats(), two_bar_series()),
        ),
        (
            "horizontal",
            "Horizontal bar chart",
            Md3Chart::horizontal_bar(cats(), two_bar_series()),
        ),
        (
            "stacked area",
            "Stacked area chart",
            Md3Chart::stacked_area(three_area_series()),
        ),
        (
            "steps",
            "Step line chart",
            Md3Chart::line(two_line_series()).with_curve(Curve::Step),
        ),
        (
            "smoothed",
            "Smooth line chart",
            Md3Chart::line(two_line_series()).with_curve(Curve::Smooth),
        ),
        (
            "bubbles",
            "Bubble chart",
            Md3Chart::bubble(bubble_series, sizes),
        ),
        (
            "combined",
            "Combined bar and line chart",
            Md3Chart::combo(
                cats(),
                two_bar_series(),
                vec![Series::from_values("Target", &[12.0, 16.0, 22.0])],
            )
            .with_secondary_axis(true),
        ),
    ]
}

#[test]
fn stacked_bar_summary_csv_and_table_node() -> R {
    let mut c = Md3Chart::stacked_bar(cats(), two_bar_series()).without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with("Stacked bar chart"),
        format!("summary: {}", c.summary()),
    )?;
    let csv = c.export_csv();
    let header = some(csv.lines().next(), "empty CSV")?;
    check(
        header.contains("2025") && header.contains("2026"),
        format!("CSV header: {header}"),
    )?;
    check(csv.lines().count() >= 4, "CSV with data rows")?;
    let q = A11yQuery::of_widget(&c, rect);
    check(
        !q.by_role(AccessibilityRole::Table).is_empty(),
        "table node in the accessibility tree",
    )
}

#[test]
fn stacked_bar_keyboard_moves_active_and_tooltip_names_point() -> R {
    let mut c = Md3Chart::stacked_bar(cats(), two_bar_series()).without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    c.handle_event(&key(RIGHT), rect);
    c.handle_event(&key(RIGHT), rect);
    check(
        c.active() == Some((0, 1)),
        format!("ArrowRight x2: {:?}", c.active()),
    )?;
    let text = some(c.active_text(), "tooltip missing")?;
    check(!text.is_empty(), "empty tooltip")
}

#[test]
fn stacked_bar_top_of_stack_is_higher_for_later_series() -> R {
    let mut c = Md3Chart::stacked_bar(cats(), two_bar_series()).without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    let geo = c.geometry(rect);
    for i in 0..3 {
        let (_, y0) = some(c.point_position(&geo, 0, i), "position s0")?;
        let (_, y1) = some(c.point_position(&geo, 1, i), "position s1")?;
        check(
            y1 < y0,
            format!("index {i}: top of the stack (y1={y1}) is not above y0={y0}"),
        )?;
    }
    Ok(())
}

#[test]
fn percent_bar_summary_and_tooltip_shows_percent() -> R {
    let mut c = Md3Chart::percent_bar(cats(), two_bar_series()).without_entry_animation();
    std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with("100% stacked bar chart"),
        format!("summary: {}", c.summary()),
    )?;
    c.set_active(Some((1, 2)));
    let text = some(c.active_text(), "tooltip missing")?;
    check(
        text.ends_with(" %)") && text.contains(" ("),
        format!("tooltip without percent: {text}"),
    )
}

#[test]
fn horizontal_bar_summary_and_geometry_order() -> R {
    let series = vec![Series::from_values("Sales", &[10.0, 30.0])];
    let mut c = Md3Chart::horizontal_bar(vec!["Norte".into(), "Sul".into()], series)
        .without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with("Horizontal bar chart"),
        format!("summary: {}", c.summary()),
    )?;
    let geo = c.geometry(rect);
    let (x0, _) = some(c.point_position(&geo, 0, 0), "position 0")?;
    let (x1, _) = some(c.point_position(&geo, 0, 1), "position 1")?;
    check(x1 > x0, format!("x grows with the value: {x0} -> {x1}"))?;
    let (_, ya) = some(c.point_position(&geo, 0, 0), "position a")?;
    let (_, yb) = some(c.point_position(&geo, 0, 1), "position b")?;
    check(
        ya < yb,
        format!("categories from top to bottom: {ya} / {yb}"),
    )
}

#[test]
fn stacked_area_keyboard_and_csv_columns() -> R {
    let mut c = Md3Chart::stacked_area(three_area_series()).without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    c.handle_event(&key(RIGHT), rect);
    c.handle_event(&key(RIGHT), rect);
    c.handle_event(&key(RIGHT), rect);
    check(
        c.active().map(|a| a.1) == Some(2),
        format!("ArrowRight x3 on the area: {:?}", c.active()),
    )?;
    check(
        c.summary().starts_with("Stacked area chart"),
        format!("summary: {}", c.summary()),
    )?;
    let csv = c.export_csv();
    let header = some(csv.lines().next(), "empty CSV")?;
    check(
        ["Paper", "Glass", "Metal"]
            .iter()
            .all(|n| header.contains(n)),
        format!("CSV header: {header}"),
    )
}

#[test]
fn step_line_summary_and_csv_rows() -> R {
    let mut c = Md3Chart::line(two_line_series())
        .with_curve(Curve::Step)
        .without_entry_animation();
    std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with("Step line chart"),
        format!("summary: {}", c.summary()),
    )?;
    let csv = c.export_csv();
    let header = some(csv.lines().next(), "empty CSV")?;
    check(
        header.contains("Revenue") && header.contains("Cost"),
        format!("CSV header: {header}"),
    )?;
    check(
        csv.lines().count() == 6,
        format!("CSV lines: {}", csv.lines().count()),
    )
}

#[test]
fn smooth_line_keyboard_and_tooltip() -> R {
    let mut c = Md3Chart::line(two_line_series())
        .with_curve(Curve::Smooth)
        .without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with("Smooth line chart"),
        format!("summary: {}", c.summary()),
    )?;
    c.handle_event(&key(RIGHT), rect);
    c.handle_event(&key(RIGHT), rect);
    check(
        c.active() == Some((0, 1)),
        format!("ArrowRight x2 on the smooth line: {:?}", c.active()),
    )?;
    check(c.active_text().is_some(), "smooth line tooltip")
}

#[test]
fn bubble_summary_tooltip_and_size_csv_columns() -> R {
    let (series, sizes) = bubble_parts();
    let mut c = Md3Chart::bubble(series, sizes).without_entry_animation();
    std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with("Bubble chart"),
        format!("summary: {}", c.summary()),
    )?;
    c.set_active(Some((0, 1)));
    let text = some(c.active_text(), "tooltip missing")?;
    check(
        text.contains(", Sales (size) = "),
        format!("tooltip without size: {text}"),
    )?;
    let csv = c.export_csv();
    let header = some(csv.lines().next(), "empty CSV")?;
    check(
        header.contains("Sales (size)") && header.contains("Cost (size)"),
        format!("CSV header: {header}"),
    )
}

#[test]
fn combo_summary_secondary_series_reached_by_arrow_down() -> R {
    let mut c = Md3Chart::combo(
        cats(),
        two_bar_series(),
        vec![Series::from_values("Target", &[12.0, 16.0, 22.0])],
    )
    .with_secondary_axis(true)
    .without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    check(
        c.summary().starts_with("Combined bar and line chart"),
        format!("summary: {}", c.summary()),
    )?;
    c.handle_event(&key(RIGHT), rect);
    let before = c.active();
    let mut reached_line = false;
    for _ in 0..4 {
        c.handle_event(&key(DOWN), rect);
        if c.active().is_some_and(|(s, _)| s >= 2) {
            reached_line = true;
            break;
        }
    }
    check(
        c.active() != before && reached_line,
        format!(
            "ArrowDown did not reach the secondary line: {:?}",
            c.active()
        ),
    )
}

#[test]
fn every_variation_settles_exposes_table_and_idles_without_raster() -> R {
    let theme = ThemeManager::default();
    for (name, prefix, mut c) in variations() {
        let rect = std_layout(&mut c, 500.0)?;
        check(
            c.summary().starts_with(prefix),
            format!("{name}: summary {}", c.summary()),
        )?;
        let q = A11yQuery::of_widget(&c, rect);
        check(
            !q.by_role(AccessibilityRole::Table).is_empty(),
            format!("{name}: no table node"),
        )?;
        let mut frames = 0;
        loop {
            frame(&c, rect, &theme);
            if !c.tick(FRAME) {
                break;
            }
            frames += 1;
            check(frames < 600, format!("{name}: entry does not settle"))?;
        }
        frame(&c, rect, &theme);
        let base = c.rasters_built();
        for _ in 0..2 {
            frame(&c, rect, &theme);
            check(!c.tick(FRAME), format!("{name}: still animates at rest"))?;
        }
        frame(&c, rect, &theme);
        check(
            c.rasters_built() == base,
            format!("{name}: frames at rest rasterize"),
        )?;
    }
    Ok(())
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
fn large_series_render_one_settled_frame_within_budget() -> R {
    let theme = ThemeManager::default();
    let big = |name: &str, phase: f64| {
        Series::new(
            name,
            (0..10_000)
                .map(|i| (f64::from(i), (f64::from(i) * 0.01 + phase).sin() + 2.0))
                .collect(),
        )
    };
    let mut area = Md3Chart::stacked_area(vec![big("A", 0.0), big("B", 1.0), big("C", 2.0)])
        .without_entry_animation();
    let rect = std_layout(&mut area, 500.0)?;
    frame(&area, rect, &theme);
    let info = some(area.last_raster(), "area without rasterization")?;
    check(info.points > 0, "area: no point rasterized")?;
    if !cfg!(debug_assertions) && time_budgets() {
        check(
            info.micros < 16_000,
            format!("stacked area: {} µs", info.micros),
        )?;
    }

    let mut smooth = Md3Chart::line(vec![big("Signal", 0.5)])
        .with_curve(Curve::Smooth)
        .without_entry_animation();
    let rect = std_layout(&mut smooth, 500.0)?;
    frame(&smooth, rect, &theme);
    let info = some(smooth.last_raster(), "line without rasterization")?;
    check(info.points > 0, "smooth line: no point rasterized")?;
    if !cfg!(debug_assertions) && time_budgets() {
        check(
            info.micros < 16_000,
            format!("smoothed line: {} µs", info.micros),
        )?;
    }
    Ok(())
}
