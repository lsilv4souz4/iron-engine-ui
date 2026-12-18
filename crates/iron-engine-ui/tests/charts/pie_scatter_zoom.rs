//! Pie and donut, scatter, zoom and pan (mouse and keyboard) and
//! export (CSV always; PNG through the own encoder with `image-png`).

use crate::support;
use crate::support::charts::check;
use support::*;

use iron_engine_ui::charts::{ChartKind, Md3Chart, Series};
use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::js::events::{DomEvent, DomEventKind, EventModifiers};
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;

type R = Result<(), String>;

fn labels() -> Vec<String> {
    ["Docs", "Photos", "Videos", "Others"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

fn pie() -> Md3Chart {
    Md3Chart::pie(labels(), &[50.0, 25.0, 15.0, 10.0])
        .with_title("Disk")
        .without_entry_animation()
}

fn scatter() -> Md3Chart {
    let a: Vec<(f64, f64)> = (0..50).map(|i| (i as f64, (i * 7 % 50) as f64)).collect();
    Md3Chart::scatter(vec![Series::new("A", a)])
        .with_title("Scatter")
        .with_axis_labels("Height", "Weight")
        .without_entry_animation()
}

fn press(c: &mut Md3Chart, rect: LayoutRect, chord: &str) -> Result<EventResponse, String> {
    Ok(c.handle_event(&KeyDsl::press(chord)?, rect))
}

fn oem(code: u32) -> DomEvent {
    key(code)
}

#[test]
fn pie_slices_are_hit_by_angle_and_summarized_in_percent() -> R {
    let mut c = pie();
    let rect = std_layout(&mut c, 400.0)?;
    let geo = c.geometry(rect);
    check(
        (geo.plot.width - geo.plot.height).abs() < 0.5,
        "square plot",
    )?;
    for i in 0..4 {
        let (x, y) = c.point_position(&geo, 0, i).ok_or("slice center")?;
        check(c.hit(rect, x, y) == Some((0, i)), format!("slice {i}"))?;
    }
    let s = c.summary();
    check(s.contains("4 slices") && s.contains("Docs: 50%"), s.clone())?;
    check(geo.legend.len() == 4, "one legend entry per slice")?;
    c.set_active(Some((0, 1)));
    let t = c.active_text().ok_or("text")?;
    check(t.starts_with("Photos: 25 (25"), t)
}

#[test]
fn donut_has_a_hole_and_pixels_take_the_slice_color() -> R {
    let mut c = Md3Chart::donut(labels(), &[50.0, 25.0, 15.0, 10.0]).without_entry_animation();
    let rect = std_layout(&mut c, 400.0)?;
    let geo = c.geometry(rect);
    let center = (
        geo.plot.x + geo.plot.width * 0.5,
        geo.plot.y + geo.plot.height * 0.5,
    );
    check(c.hit(rect, center.0, center.1).is_none(), "hole")?;
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    c.render(rect, rect, &theme, &mut prims);
    c.render_text(rect, rect, &theme, &mut text);
    let mut out = Vec::new();
    c.ordered_paint(rect, rect, &theme, &prims, &text, false, &mut out);
    let texture = out
        .iter()
        .find_map(|cmd| match cmd {
            PaintCommand::ExternalTexture { texture, .. } => Some(*texture),
            _ => None,
        })
        .ok_or("textura")?;
    let frame = texture.frame().ok_or("frame")?;
    let (x, y) = c.point_position(&geo, 0, 0).ok_or("slice 0")?;
    let sx = (frame.width as f32 / geo.plot.width) * (x - geo.plot.x);
    let sy = (frame.height as f32 / geo.plot.height) * (y - geo.plot.y);
    let at = ((sy as u32 * frame.width + sx as u32) * 4) as usize;
    let px = &frame.pixels[at..at + 4];
    let want = c.series_color(&theme, 0);
    check(
        px[3] == 255 && (px[0] as i32 - want.r() as i32).abs() <= 2,
        format!("pixel {px:?} color {want:?}"),
    )?;
    let hole = ((frame.height / 2 * frame.width + frame.width / 2) * 4 + 3) as usize;
    check(frame.pixels[hole] == 0, "transparent hole")
}

#[test]
fn pie_entry_opens_the_angle() -> R {
    let mut c = Md3Chart::pie(labels(), &[1.0, 1.0, 1.0, 1.0]);
    let rect = std_layout(&mut c, 300.0)?;
    check(c.tick(FRAME), "anima")?;
    settle(&mut c).ok_or("assenta")?;
    assert_idle(&mut c, rect)
}

#[test]
fn keyboard_zoom_and_pan_on_scatter() -> R {
    let mut c = scatter();
    let rect = std_layout(&mut c, 500.0)?;
    let full = c.full_view();
    check(!c.is_zoomed(), "no zoom")?;
    c.handle_event(&oem(187), rect); // '+' (OEM plus)
    let v = c.view().ok_or("zoom")?;
    check(v.x1 - v.x0 < full.x1 - full.x0, "smaller x")?;
    check(v.y1 - v.y0 < full.y1 - full.y0, "smaller y (scatter)")?;
    let before = v;
    press(&mut c, rect, "Shift+Right")?;
    let after = c.view().ok_or("still zoomed")?;
    check(after.x0 > before.x0, "pan to the right")?;
    press(&mut c, rect, "Shift+Up")?;
    check(c.view().map(|v| v.y0) > Some(after.y0), "pan up")?;
    c.handle_event(&oem(189), rect); // '-'
    c.handle_event(&oem(189), rect);
    check(!c.is_zoomed(), "back to the full view when zooming out")?;
    c.handle_event(&oem(187), rect);
    check(press(&mut c, rect, "0")? == EventResponse::Consumed, "0")?;
    check(!c.is_zoomed(), "0 resets")?;
    // Zoom at the limit: it does not go past 1000×.
    for _ in 0..80 {
        c.handle_event(&oem(187), rect);
    }
    let v = c.view().ok_or("max zoom")?;
    check(
        (full.x1 - full.x0) / (v.x1 - v.x0) <= 1000.0 + 1e-6,
        "limite",
    )
}

#[test]
fn keyboard_walk_reveals_points_outside_the_zoom() -> R {
    let pts: Vec<f64> = (0..200).map(|i| (i as f64 * 0.1).sin()).collect();
    let mut c = Md3Chart::line(vec![Series::from_values("S", &pts)]).without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    c.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    for _ in 0..6 {
        c.handle_event(&oem(107), rect); // numpad +
    }
    check(c.is_zoomed(), "zoom")?;
    press(&mut c, rect, "End")?;
    let v = c.view().ok_or("zoom kept")?;
    check(v.x0 <= 199.0 && v.x1 >= 199.0, "last point visible")?;
    // Line: zoom does not change y.
    let full = c.full_view();
    check((v.y0, v.y1) == (full.y0, full.y1), "y fixed on the line")
}

#[test]
fn ctrl_wheel_zooms_at_the_cursor_and_drag_pans() -> R {
    let mut c = scatter();
    let rect = std_layout(&mut c, 500.0)?;
    let geo = c.geometry(rect);
    let (cx, cy) = (
        geo.plot.x + geo.plot.width * 0.25,
        geo.plot.y + geo.plot.height * 0.5,
    );
    let before = c.full_view();
    let anchor_x = before.x0 + (before.x1 - before.x0) * 0.25;
    // Wheel without Ctrl: scrolls the page (ignored).
    let plain = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -120.0,
        },
        cx,
        cy,
    );
    check(
        c.handle_event(&plain, rect) == EventResponse::Ignored,
        "wheel without Ctrl",
    )?;
    let mut wheel = plain.clone();
    wheel.modifiers = EventModifiers {
        ctrl: true,
        shift: false,
        alt: false,
    };
    c.handle_event(&wheel, rect);
    let v = c.view().ok_or("zoom by wheel")?;
    let x_at = v.x0 + (v.x1 - v.x0) * 0.25;
    check(
        (x_at - anchor_x).abs() < 0.5,
        format!("anchor {x_at} ≈ {anchor_x}"),
    )?;
    // Dragging left moves the view to the right.
    c.handle_event(&DomEvent::pointer_down(cx, cy, 0), rect);
    c.handle_event(
        &DomEvent::new(DomEventKind::PointerMove {
            x: cx - 60.0,
            y: cy,
        }),
        rect,
    );
    check(c.active_capture_widget() == Some(c.id()), "captura")?;
    c.handle_event(&DomEvent::pointer_up(cx - 60.0, cy, 0), rect);
    let after = c.view().ok_or("still zoomed")?;
    check(after.x0 > v.x0, "pan by dragging")?;
    check(c.active_capture_widget().is_none(), "solta")?;
    c.handle_event(&DomEvent::new(DomEventKind::DoubleClick), rect);
    check(!c.is_zoomed(), "double click resets")
}

#[test]
fn bars_and_pies_do_not_zoom() -> R {
    let mut p = pie();
    let rect = std_layout(&mut p, 300.0)?;
    p.handle_event(&oem(187), rect);
    check(
        !p.is_zoomed() && !ChartKind::Pie.zoomable(),
        "pie without zoom",
    )?;
    check(
        ChartKind::Scatter.zoomable() && ChartKind::Line.zoomable(),
        "zoomable",
    )
}

#[test]
fn scatter_hit_and_table() -> R {
    let mut c = scatter();
    let rect = std_layout(&mut c, 500.0)?;
    let geo = c.geometry(rect);
    let (x, y) = c.point_position(&geo, 0, 10).ok_or("point")?;
    check(
        c.hit(rect, x + 2.0, y - 2.0) == Some((0, 10)),
        "closest point",
    )?;
    c.set_active(Some((0, 10)));
    let t = c.active_text().ok_or("text")?;
    check(t.contains("Height = 10") && t.contains("Weight = 20"), t)?;
    let q = A11yQuery::of_widget(&c, rect);
    q.assert_tree_valid()?;
    check(!q.by_role(AccessibilityRole::Cell).is_empty(), "cells")
}

#[test]
fn csv_export_has_header_rows_and_quoting() -> R {
    let c = Md3Chart::bar(
        vec!["Jan".into(), "Feb, 2nd".into()],
        vec![
            Series::from_values("Sales \"gross\"", &[1.5, 2.0]),
            Series::from_values("Target", &[2.0]),
        ],
    )
    .with_axis_labels("Month", "Value");
    let csv = c.export_csv();
    let lines: Vec<&str> = csv.split("\r\n").collect();
    check(
        lines[0] == "Month,\"Sales \"\"gross\"\"\",Target",
        lines[0].to_owned(),
    )?;
    check(lines[1] == "Jan,1.5,2", lines[1].to_owned())?;
    check(lines[2] == "\"Feb, 2nd\",2,", lines[2].to_owned())?;
    check(lines.len() == 4 && lines[3].is_empty(), "final line ending")
}

#[cfg(feature = "image-png")]
#[test]
fn png_export_decodes_back() -> R {
    let c = pie();
    let png = c
        .export_png(120.0, 120.0, &ThemeManager::default())
        .map_err(|e| e.to_string())?;
    let img =
        iron_engine_ui::image::decode_png(&png, &Default::default()).map_err(|e| e.to_string())?;
    check((img.width, img.height) == (120, 120), "tamanho")?;
    // Center of a full pie: opaque.
    let at = ((60 * 120 + 60) * 4 + 3) as usize;
    check(img.pixels[at] == 255, "opaco")
}

#[test]
fn radial_and_scatter_rest_across_the_matrix() -> R {
    for case in matrix() {
        let mut p = pie();
        let r = layout(&mut p, 360.0, case.metrics)?;
        assert_idle(&mut p, r).map_err(|e| format!("pie {case:?}: {e}"))?;
        let mut s = scatter();
        let r = layout(&mut s, 360.0, case.metrics)?;
        assert_idle(&mut s, r).map_err(|e| format!("scatter {case:?}: {e}"))?;
        A11yQuery::of_widget(&s, r).assert_tree_valid()?;
    }
    Ok(())
}
