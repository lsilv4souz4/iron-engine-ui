//! Line, area and bar charts over the 2D canvas. Scales and ticks, 10,000
//! rasterized points (under one frame in release, checked with
//! `IRON_TIME_BUDGETS`), rasterization cache (the pointer does not
//! rasterize), spring entry with rest, theme HCT colors, summary and hidden
//! table navigable by keyboard, tooltip, `charts` feature off by default,
//! rest in the matrix and snapshot.

use crate::support;
use crate::support::charts::bars;
use crate::support::charts::check;
use support::*;

use iron_engine_ui::charts::scale::{format_time, nice_ticks, time_ticks, TimeUnit};
use iron_engine_ui::charts::{ChartKind, Md3Chart, Series, XAxis};
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::{TextDrawCommand, Widget};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use md3_design::color::{Argb, ContrastLevel};

type R = Result<(), String>;

fn line() -> Md3Chart {
    Md3Chart::line(vec![
        Series::from_values("Revenue", &[3.0, 5.0, 4.0, 8.0, 6.0]),
        Series::from_values("Cost", &[2.0, 2.5, 3.0, 3.5, 4.0]),
    ])
    .with_title("Revenue and cost")
    .with_axis_labels("Month", "Value")
}

/// Runs `ordered_paint` like the host and returns the commands.
fn ordered(w: &dyn Widget, rect: LayoutRect, theme: &ThemeManager) -> Vec<PaintCommand> {
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    w.render(rect, rect, theme, &mut prims);
    w.render_text(rect, rect, theme, &mut text);
    let mut out = Vec::new();
    w.ordered_paint(rect, rect, theme, &prims, &text, false, &mut out);
    out
}

fn texture_of(
    cmds: &[PaintCommand],
) -> Option<(iron_engine_ui::render::TextureHandle, LayoutRect)> {
    cmds.iter().find_map(|c| match c {
        PaintCommand::ExternalTexture { texture, rect, .. } => Some((*texture, *rect)),
        _ => None,
    })
}

fn texts(w: &dyn Widget, rect: LayoutRect) -> Vec<TextDrawCommand> {
    paint(w, rect).1
}

#[test]
fn charts_feature_is_off_by_default() -> R {
    let manifest = include_str!("../../Cargo.toml");
    let default = manifest
        .lines()
        .find(|l| l.trim_start().starts_with("default ="))
        .ok_or("default line")?;
    check(!default.contains("charts"), "charts is not in default")?;
    check(
        manifest
            .lines()
            .any(|l| l.trim_start().starts_with("charts =")),
        "feature charts declared",
    )
}

#[test]
fn nice_ticks_and_time_ticks() -> R {
    let t = nice_ticks(0.3, 9.7, 5);
    check(
        t.values == vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0],
        "ticks 0..10",
    )?;
    let day = 86_400.0;
    let (ticks, unit) = time_ticks(0.0, 6.0 * day, 7);
    check(unit == TimeUnit::Day, "day unit")?;
    check(format_time(ticks[1], unit) == "01/02", "label 01/02")
}

#[test]
fn line_geometry_has_round_y_ticks_inside_the_plot() -> R {
    let mut c = line().without_entry_animation();
    let rect = std_layout(&mut c, 600.0)?;
    let geo = c.geometry(rect);
    check(geo.plot.width > 400.0, "wide plot")?;
    check(geo.y_ticks.len() >= 3, "ticks in y")?;
    for (_, y, _) in &geo.y_ticks {
        check(
            *y >= geo.plot.y - 0.5 && *y <= geo.plot.y + geo.plot.height + 0.5,
            "tick inside",
        )?;
    }
    // The largest value (8) stays below the top of the rounded domain (8 or 10).
    let (x, y) = c.point_position(&geo, 0, 3).ok_or("position")?;
    check(
        x > geo.plot.x && x < geo.plot.x + geo.plot.width,
        "x inside",
    )?;
    check(y >= geo.plot.y - 0.5, "y inside")?;
    // Two names in the legend (two series).
    check(geo.legend.len() == 2, "legend")
}

#[test]
fn time_axis_labels_are_dates() -> R {
    let jan = 1_767_225_600.0; // 2026-01-01
    let pts: Vec<(f64, f64)> = (0..8)
        .map(|d| (jan + d as f64 * 86_400.0, d as f64))
        .collect();
    let mut c = Md3Chart::line(vec![Series::new("Days", pts)])
        .with_x_axis(XAxis::Time)
        .without_entry_animation();
    let rect = std_layout(&mut c, 640.0)?;
    let geo = c.geometry(rect);
    check(
        geo.x_ticks
            .iter()
            .any(|(_, l)| l == "01/02" || l == "01/03"),
        format!("dates: {:?}", geo.x_ticks),
    )?;
    check(c.x_text(jan) == "01/01/2026 00:00", "tooltip x")
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
fn ten_thousand_points_rasterize_within_a_frame() -> R {
    let pts: Vec<(f64, f64)> = (0..10_000)
        .map(|i| (i as f64, (i as f64 * 0.01).sin() * 50.0 + (i % 7) as f64))
        .collect();
    let mut c = Md3Chart::line(vec![Series::new("Signal", pts)]).without_entry_animation();
    let rect = std_layout(&mut c, 960.0)?;
    let theme = ThemeManager::default();
    let cmds = ordered(&c, rect, &theme);
    let (texture, plot) = texture_of(&cmds).ok_or("no texture")?;
    let info = c.last_raster().ok_or("no measurement")?;
    check(info.points == 10_000, format!("points {}", info.points))?;
    check(info.segments > 0, "segmentos")?;
    eprintln!(
        "10,000 points in {} µs ({:?} px, {} segments)",
        info.micros, info.size_px, info.segments
    );
    if !cfg!(debug_assertions) && time_budgets() {
        check(
            info.micros < 16_000,
            format!("{} µs ≥ 1 frame", info.micros),
        )?;
    }
    // The texture has content (opaque pixels of the line).
    let frame = texture.frame().ok_or("frame")?;
    check(frame.pixels.chunks(4).any(|p| p[3] > 200), "line drawn")?;
    check(plot == c.geometry(rect).plot, "texture in the plot")
}

#[test]
fn hover_does_not_rasterize_again_but_resize_and_theme_do() -> R {
    let mut c = line().without_entry_animation();
    let rect = std_layout(&mut c, 600.0)?;
    let theme = ThemeManager::default();
    ordered(&c, rect, &theme);
    check(c.raster_count() == 1, "first rasterization")?;
    let geo = c.geometry(rect);
    let (px, py) = c.point_position(&geo, 0, 2).ok_or("position")?;
    let r = c.handle_event(
        &DomEvent::new(DomEventKind::PointerMove { x: px, y: py }),
        rect,
    );
    check(
        r == EventResponse::Consumed,
        "hover changes the active item",
    )?;
    check(
        c.active() == Some((0, 2)),
        format!("active {:?}", c.active()),
    )?;
    ordered(&c, rect, &theme);
    check(c.raster_count() == 1, "hover does not rasterize")?;
    // Same point again: nothing changes, no frame requested.
    let r = c.handle_event(
        &DomEvent::new(DomEventKind::PointerMove { x: px, y: py }),
        rect,
    );
    check(r == EventResponse::Ignored, "no change")?;
    let wider = LayoutRect::new(rect.x, rect.y, rect.width + 40.0, rect.height);
    ordered(&c, wider, &theme);
    check(c.raster_count() == 2, "new size")?;
    let mut dark = ThemeManager::default();
    dark.set_dark_mode(true);
    ordered(&c, wider, &dark);
    check(c.raster_count() == 3, "new theme")
}

#[test]
fn entry_spring_animates_then_rests() -> R {
    let mut c = bars();
    let rect = std_layout(&mut c, 500.0)?;
    check(c.entry_progress() < 0.01, "starts at zero")?;
    check(c.tick(FRAME), "anima")?;
    let frames = settle(&mut c).ok_or("assenta")?;
    check(frames < 120, format!("{frames} frames"))?;
    check((c.entry_progress() - 1.0).abs() < 0.01, "ends at 1")?;
    assert_idle(&mut c, rect)?;
    // Reduced motion: ready at once.
    let mut r = bars();
    r.set_reduced_motion(true);
    check(!r.tick(FRAME), "no frames")?;
    check(r.entry_progress() == 1.0, "progress 1")
}

#[test]
fn bars_grow_from_the_baseline_and_are_hit_tested() -> R {
    let mut c = bars().without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    let geo = c.geometry(rect);
    let (_, y_small) = c.point_position(&geo, 0, 0).ok_or("p00")?;
    let (_, y_big) = c.point_position(&geo, 1, 2).ok_or("p12")?;
    check(y_big < y_small, "30 taller than 10")?;
    let (x, y) = c.point_position(&geo, 1, 1).ok_or("p11")?;
    check(c.hit(rect, x, y + 4.0) == Some((1, 1)), "hits the bar")?;
    // The bar domain includes zero.
    check(geo.view.y0 <= 0.0, "zero in the domain")
}

#[test]
fn area_domain_includes_zero_and_fills_under_the_line() -> R {
    let mut c = Md3Chart::area(vec![Series::from_values("A", &[50.0, 60.0, 55.0])])
        .without_entry_animation();
    let rect = std_layout(&mut c, 400.0)?;
    let geo = c.geometry(rect);
    check(geo.view.y0 <= 0.0, "zero")?;
    let theme = ThemeManager::default();
    let (texture, _) = texture_of(&ordered(&c, rect, &theme)).ok_or("textura")?;
    let frame = texture.frame().ok_or("frame")?;
    // Pixel near the base, in the middle: filled by the area (partial alpha).
    let (x, y) = (frame.width / 2, frame.height - 4);
    let a = frame.pixels[((y * frame.width + x) * 4 + 3) as usize];
    check(a > 40 && a < 200, format!("area alpha {a}"))
}

#[test]
fn series_colors_follow_the_theme_in_hct() -> R {
    let c = line();
    let light = ThemeManager::default();
    let a = c.series_color(&light, 0);
    let b = c.series_color(&light, 1);
    check(a != b, "series with different colors")?;
    check(
        (a.tone() - 40.0).abs() < 1.5,
        format!("light tone {}", a.tone()),
    )?;
    let mut dark = ThemeManager::default();
    dark.set_dark_mode(true);
    check(
        (c.series_color(&dark, 0).tone() - 80.0).abs() < 1.5,
        "dark tone",
    )?;
    let green = ThemeManager::new(
        Argb::from_rgb(0x2e, 0x7d, 0x32),
        false,
        ContrastLevel::Standard,
    );
    check(c.series_color(&green, 0) != a, "seed changes the color")
}

#[test]
fn summary_and_hidden_table_are_exposed() -> R {
    let mut c = line().without_entry_animation();
    let rect = std_layout(&mut c, 600.0)?;
    let q = A11yQuery::of_widget(&c, rect);
    q.assert_tree_valid()?;
    let chart = q.by_label("Revenue and cost").ok_or("chart node")?;
    check(chart.role == AccessibilityRole::Group, "Group")?;
    check(chart.is_focusable, "focusable")?;
    let desc = chart.description.clone().unwrap_or_default();
    check(
        desc.contains("2 series") && desc.contains("10 points"),
        desc.clone(),
    )?;
    check(
        desc.contains("Revenue: from 3 to 8, last value 6"),
        desc.clone(),
    )?;
    let tables = q.by_role(AccessibilityRole::Table);
    check(tables.len() == 1, "one table")?;
    let headers: Vec<_> = q
        .by_role(AccessibilityRole::ColumnHeader)
        .iter()
        .filter_map(|n| n.label.clone())
        .collect();
    check(
        headers == ["Month", "Revenue", "Cost"],
        format!("{headers:?}"),
    )?;
    check(q.by_role(AccessibilityRole::Row).len() == 5, "5 rows")?;
    check(q.by_role(AccessibilityRole::Cell).len() == 10, "10 cells")
}

#[test]
fn keyboard_walks_the_data_and_the_tooltip_follows() -> R {
    let mut c = line().without_entry_animation();
    let rect = std_layout(&mut c, 600.0)?;
    c.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    check(
        c.active() == Some((0, 0)),
        "focus activates the first point",
    )?;
    let send = |c: &mut Md3Chart, chord: &str| -> Result<EventResponse, String> {
        Ok(c.handle_event(&KeyDsl::press(chord)?, rect))
    };
    send(&mut c, "Right")?;
    send(&mut c, "Right")?;
    check(c.active() == Some((0, 2)), "two to the right")?;
    send(&mut c, "Down")?;
    check(c.active() == Some((1, 2)), "another series")?;
    send(&mut c, "End")?;
    check(c.active() == Some((1, 4)), "fim")?;
    send(&mut c, "Home")?;
    check(c.active().map(|a| a.1) == Some(0), "start")?;
    send(&mut c, "PageDown")?;
    check(c.active().map(|a| a.1) == Some(4), "limited jump")?;
    let text = c.active_text().ok_or("active text")?;
    let q = A11yQuery::of_widget(&c, rect);
    q.assert_tree_valid()?;
    let cell = q.active_descendant_of(c.id()).ok_or("active descendant")?;
    check(cell.role == AccessibilityRole::Cell, "cell")?;
    check(cell.selected == Some(true), "selecionada")?;
    check(
        q.by_label("Revenue and cost").and_then(|n| n.value.clone()) == Some(text.clone()),
        "node value",
    )?;
    check(
        texts(&c, rect).iter().any(|t| t.text.as_str() == text),
        "tooltip with the same text",
    )?;
    check(send(&mut c, "Escape")? == EventResponse::Consumed, "Esc")?;
    check(c.active().is_none(), "Esc clears")
}

#[test]
fn large_series_expose_a_window_of_rows() -> R {
    let pts: Vec<f64> = (0..5000).map(|i| i as f64).collect();
    let mut c = Md3Chart::line(vec![Series::from_values("S", &pts)]).without_entry_animation();
    let rect = std_layout(&mut c, 600.0)?;
    c.set_active(Some((0, 2500)));
    let q = A11yQuery::of_widget(&c, rect);
    q.assert_tree_valid()?;
    let rows = q.by_role(AccessibilityRole::Row);
    check(rows.len() <= 21, format!("{} rows", rows.len()))?;
    check(
        rows.iter()
            .any(|r| r.pos_in_set == Some(2501) && r.set_size == Some(5000)),
        "active row with position",
    )?;
    let cell = q.active_descendant_of(c.id()).ok_or("active")?;
    check(
        cell.label.as_deref() == Some("2,500"),
        format!("{:?}", cell.label),
    )
}

#[test]
fn charts_rest_across_the_matrix() -> R {
    for case in matrix() {
        for kind in [ChartKind::Line, ChartKind::Area, ChartKind::Bar] {
            let mut c = match kind {
                ChartKind::Bar => bars(),
                ChartKind::Area => Md3Chart::area(vec![Series::from_values("A", &[1.0, 3.0, 2.0])]),
                _ => line(),
            };
            let r = layout(&mut c, 480.0, case.metrics)?;
            assert_idle(&mut c, r).map_err(|e| format!("{kind:?} {case:?}: {e}"))?;
            let q = A11yQuery::of_widget(&c, r);
            q.assert_tree_valid()?;
        }
    }
    Ok(())
}

#[test]
fn chart_page_snapshot() -> R {
    let mut col = FlexContainer::col();
    col.add_child(line().without_entry_animation());
    col.add_child(bars().without_entry_animation());
    let mut root: Box<dyn Widget> = Box::new(col);
    let frame = snapshot_page("r9_charts", &mut root, 640.0, 640.0)?;
    check(!frame.text.is_empty(), "axis texts")
}
