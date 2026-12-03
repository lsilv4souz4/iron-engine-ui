//! Tests for the chart: edge cases, caps, locale rules and raster caches.

use super::entry_style_tests::{frame, line};
use super::*;

/// The raster key names the theme by its revision, so every
/// colour a kind draws with is covered (it hashed four hand-picked roles).
/// An unchanged clone keeps the plot; a changed theme redraws it.
#[test]
fn the_plot_is_kept_for_a_clone_of_the_theme_and_redrawn_for_a_change() {
    let c = line().without_entry_animation();
    let theme = ThemeManager::default();
    frame(&c, &theme);
    let n = c.rasters_built();
    frame(&c, &theme.clone());
    assert_eq!(c.rasters_built(), n, "a clone is the same theme");
    let mut dark = theme.clone();
    dark.set_dark_mode(true);
    frame(&c, &dark);
    assert_eq!(c.rasters_built(), n + 1);
}

/// An event that changes nothing the paint reads marks
/// nothing. Every event marked the paint, so a pointer moving over the same
/// point, an ignored key or a zoom that could not change repainted a
/// settled chart.
#[test]
fn an_event_that_changes_nothing_marks_no_paint() {
    use iron_engine_core::core::widget::Widget;
    use iron_engine_core::js::events::{DomEvent, DomEventKind};
    let mut c = line().without_entry_animation();
    let r = super::entry_style_tests::rect();
    frame(&c, &ThemeManager::default());
    let over = DomEvent::new(DomEventKind::PointerMove {
        x: r.x + r.width * 0.5,
        y: r.y + r.height * 0.5,
    });
    c.handle_event(&over, r);
    c.retained.flags().clear(Dirty::PAINT);
    c.handle_event(&over, r);
    assert!(
        !c.retained.flags().is_dirty(Dirty::PAINT),
        "a move over the same point"
    );
    let ignored = DomEvent::new(DomEventKind::KeyDown {
        key_code: 0x41,
        shift: false,
        ctrl: false,
        alt: false,
    });
    c.handle_event(&ignored, r);
    assert!(!c.retained.flags().is_dirty(Dirty::PAINT), "an ignored key");
    assert!(!c.pan_by(0.1, 0.0), "no window to pan");
    assert!(!c.reset_zoom(), "no zoom to reset");
    assert!(
        !c.retained.flags().is_dirty(Dirty::PAINT),
        "zoom calls that changed nothing"
    );
    assert!(c.zoom_in());
    assert!(
        c.retained.flags().is_dirty(Dirty::PAINT),
        "a zoom that changed the window"
    );
}

/// Zooming out with the whole data in view panicked in
/// `f64::clamp` (min 0.4 > max 0.39999999999999997, by rounding).
#[test]
fn zooming_out_at_the_full_view_changes_nothing() {
    let mut c = Md3Chart::line(vec![Series::new("s", vec![(0.1, 1.0), (0.7, 2.0)])]);
    assert!(!c.zoom_out());
    assert_eq!(c.view(), None);
}

/// A NaN x made the active point's zoom anchor NaN; the clamp
/// panicked (and the window would have been NaN).
#[test]
fn a_nan_point_is_no_zoom_anchor() {
    let mut c = Md3Chart::line(vec![Series::new(
        "s",
        vec![(0.0, 1.0), (f64::NAN, 2.0), (2.0, 3.0)],
    )]);
    c.set_active(Some((0, 1)));
    c.zoom_in();
    if let Some(v) = c.view() {
        assert!(v.x0.is_finite() && v.x1.is_finite(), "{v:?}");
    }
}

/// An extent too wide for f64 (its width is infinite) panicked
/// on any zoom; such data has no window inside it.
#[test]
fn data_too_wide_for_f64_is_not_zoomed() {
    let mut c = Md3Chart::line(vec![Series::new(
        "s",
        vec![(-1.7e308, 0.0), (1.7e308, 1.0)],
    )]);
    assert!(!c.zoom_in());
    assert_eq!(c.view(), None);
}

/// New data outside the zoom window left the plot blank:
/// the window was kept as it was. It is now fitted to the new data.
#[test]
fn new_data_refits_the_zoom_window() {
    let pts: Vec<(f64, f64)> = (0..1000).map(|i| (i as f64, i as f64)).collect();
    let mut c = Md3Chart::line(vec![Series::new("s", pts)]);
    for _ in 0..10 {
        c.zoom_by(1.25, Some((950.0, 0.0)));
    }
    assert!(c.view().is_some_and(|v| v.x0 > 800.0));
    c.set_series(vec![Series::from_values("s", &[1.0, 2.0, 3.0])]);
    let full = c.full_view();
    if let Some(v) = c.view() {
        assert!(v.x0 >= full.x0 && v.x1 <= full.x1, "{v:?} outside {full:?}");
    }
}

fn plot_rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 400.0, 300.0)
}

/// A bar point whose x is not its index was drawn in the
/// category of its x and found (hit test, tooltip) in the category of its
/// index. Point `i` is category `i` everywhere now.
#[test]
fn a_bar_is_found_where_it_is_drawn() -> Result<(), &'static str> {
    let c = Md3Chart::bar(
        vec!["a".into(), "b".into(), "c".into()],
        vec![Series::new("s", vec![(2.0, 5.0)])],
    );
    let r = plot_rect();
    let g = c.geometry(r);
    let (x, y) = c
        .point_position(&g, 0, 0)
        .ok_or("the point has a position")?;
    let first = g.plot.x + g.plot.width / 6.0;
    assert!(
        (x - first).abs() < 2.0,
        "the bar is drawn at category 0 ({x} vs {first})"
    );
    assert_eq!(c.hit(r, x, y), Some((0, 0)));
    Ok(())
}

/// The hit test searched an unsorted line as if it were in x
/// order: over the point at x = 2 it activated the point at x = 0.
#[test]
fn a_line_out_of_x_order_is_hit_at_the_point_under_the_pointer() -> Result<(), &'static str> {
    let c = Md3Chart::line(vec![Series::new(
        "s",
        vec![(5.0, 0.0), (0.0, 10.0), (10.0, 5.0), (2.0, 7.0)],
    )])
    .without_entry_animation();
    let r = plot_rect();
    let g = c.geometry(r);
    let (x, y) = c
        .point_position(&g, 0, 3)
        .ok_or("the point has a position")?;
    assert_eq!(c.hit(r, x, y), Some((0, 3)));
    Ok(())
}

/// A negative slice is not drawn; the summary gave it "-50 %".
#[test]
fn a_negative_slice_has_no_share() {
    let c = Md3Chart::pie(vec!["a".into(), "b".into()], &[10.0, -5.0]);
    let s = c.summary();
    assert!(!s.contains('-'), "{s}");
    assert!(s.contains("100%"), "{s}");
}

/// A y that is not a number is a gap in a smooth line and in
/// an area; it went through the curve and the fill as a NaN vertex.
#[test]
fn a_nan_value_is_a_gap_in_lines_and_areas() -> Result<(), &'static str> {
    for c in [
        Md3Chart::line(vec![Series::from_values(
            "s",
            &[1.0, 2.0, f64::NAN, 4.0, 5.0, 3.0],
        )])
        .with_curve(Curve::Smooth),
        Md3Chart::area(vec![Series::from_values(
            "s",
            &[1.0, 2.0, f64::NAN, 4.0, 5.0, 3.0],
        )]),
    ] {
        let c = c.without_entry_animation();
        frame(&c, &ThemeManager::default());
        let stats = c.last_raster().ok_or("the plot was drawn")?;
        if c.kind() == ChartKind::Line {
            // Two smooth runs, [1, 2] and [4, 5, 3]: 3 segments of 8 steps
            // less the joins. Before, the NaN ate the curve around it (13).
            assert!(stats.segments >= 20, "{stats:?}");
        } else {
            assert!(stats.segments > 0, "{stats:?}");
        }
    }
    Ok(())
}

/// Series that do not share x were written by index, under
/// the first series' x ("0,1,5": the 5 is at x = 2).
#[test]
fn the_csv_aligns_series_by_x() {
    let c = Md3Chart::line(vec![
        Series::new("a", vec![(0.0, 1.0), (1.0, 2.0)]),
        Series::new("b", vec![(2.0, 5.0)]),
    ]);
    let csv = c.export_csv();
    let rows: Vec<&str> = csv.lines().collect();
    assert_eq!(rows, ["x,a,b", "0,1,", "1,2,", "2,,5"], "{csv}");
}

/// The hit test finds a slice by binary search in the running
/// sums; every slice under the pointer is the one drawn there, empty and
/// negative slices included (they are skipped).
#[test]
fn every_slice_is_hit_at_its_middle() -> Result<(), &'static str> {
    let values = [3.0, 0.0, 5.0, -2.0, 1.0, f64::NAN, 4.0];
    let labels = (0..values.len()).map(|i| format!("f{i}")).collect();
    let c = Md3Chart::donut(labels, &values);
    let r = LayoutRect::new(0.0, 0.0, 400.0, 400.0);
    let g = c.geometry(r);
    for (i, v) in values.iter().enumerate() {
        let drawn = v.is_finite() && *v > 0.0;
        match c.point_position(&g, 0, i) {
            Some((x, y)) if drawn => assert_eq!(c.hit(r, x, y), Some((0, i)), "slice {i}"),
            Some(_) | None => assert!(!drawn, "slice {i} has a position"),
        }
    }
    Ok(())
}

/// A pie smaller than its 4 dp margin has a radius of zero (it
/// went negative) and nothing to hit.
#[test]
fn a_pie_smaller_than_its_margin_has_no_slice() {
    let c = Md3Chart::pie(vec!["a".into()], &[1.0]);
    let (_, _, r, inner) = c.radial(LayoutRect::new(0.0, 0.0, 6.0, 6.0));
    assert_eq!((r, inner), (0.0, 0.0));
}

/// A layout pass with the same metrics keeps the geometry;
/// every pass threw it away, and the next paint computed it again.
#[test]
fn a_layout_with_the_same_metrics_keeps_the_geometry() {
    use iron_engine_core::core::widget::Widget;
    let mut c = line().without_entry_animation();
    let theme = ThemeManager::default();
    let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
    let ctx = iron_engine_core::css::values::CssContext::default();
    c.layout(&mut engine, &ctx);
    frame(&c, &theme);
    let n = c.geometry_count();
    c.layout(&mut engine, &ctx);
    frame(&c, &theme);
    assert_eq!(c.geometry_count(), n);
}

/// During the spring's overshoot the line is drawn at its
/// data (it went 20 % past them), so the overshoot frames reuse the frame
/// drawn at 1 instead of drawing it again.
#[test]
fn the_draw_entry_does_not_overshoot_the_data() {
    let mut c = line();
    let theme = ThemeManager::default();
    c.entry.position = 1.0;
    frame(&c, &theme);
    let n = c.rasters_built();
    for p in [1.1, 1.2, 1.05] {
        c.entry.position = p;
        frame(&c, &theme);
    }
    assert_eq!(
        c.rasters_built(),
        n,
        "the overshoot frames are the frame at 1"
    );
}

/// The legend is a list a reader can walk, one item per series; it
/// was only drawn.
#[test]
fn the_legend_is_a_list_of_the_series() {
    use iron_engine_core::core::accessibility::AccessibilityRole;
    use iron_engine_core::core::widget::Widget;
    let c = line().without_entry_animation();
    let nodes = c.virtual_accessibility_nodes(plot_rect());
    let items: Vec<_> = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::ListItem)
        .filter_map(|n| n.label.clone())
        .collect();
    assert_eq!(items, ["Revenue", "Cost"]);
    assert!(nodes.iter().any(|n| n.role == AccessibilityRole::List));
}

/// A row of the hidden table has a row index and no column; it
/// claimed the cell of its row header.
#[test]
fn a_table_row_claims_no_cell() {
    use iron_engine_core::core::accessibility::AccessibilityRole;
    use iron_engine_core::core::widget::Widget;
    let c = line().without_entry_animation();
    let nodes = c.virtual_accessibility_nodes(plot_rect());
    let rows: Vec<_> = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::Row)
        .collect();
    assert!(!rows.is_empty());
    assert!(
        rows.iter()
            .all(|n| n.column_index.is_none() && n.row_index.is_some()),
        "a row claims a column"
    );
}

/// The summary reads out at most 12 slices (5,000 slices made one
/// description of every slice) and is built once per revision.
#[test]
fn a_summary_of_many_slices_is_capped() {
    let values: Vec<f64> = (0..5000).map(|i| (i % 7) as f64 + 1.0).collect();
    let labels = (0..5000).map(|i| format!("l{i}")).collect();
    let c = Md3Chart::pie(labels, &values);
    let s = c.summary();
    assert!(s.contains("and 4988 more"), "{s}");
    assert!(s.len() < 600, "{} bytes", s.len());
}

/// The zoom window is part of the description (a reader heard
/// nothing of it).
#[test]
fn the_zoom_window_is_described() {
    use iron_engine_core::core::widget::Widget;
    let pts: Vec<(f64, f64)> = (0..100).map(|i| (i as f64, i as f64)).collect();
    let mut c = Md3Chart::line(vec![Series::new("s", pts)]);
    assert!(c.zoom_in());
    let d = c
        .accessibility_node(plot_rect())
        .and_then(|n| n.description)
        .unwrap_or_default();
    assert!(d.contains("Zoom:"), "{d}");
}

/// The active point is written to the app's signal when the
/// pointer, the keyboard or new data change it.
#[test]
fn the_active_point_is_published_to_a_signal() {
    use iron_engine_core::core::graph::Signal;
    use iron_engine_core::core::widget::Widget;
    use iron_engine_core::js::events::{DomEvent, DomEventKind};
    let active = Signal::new(None);
    let mut c = line().without_entry_animation().with_active_signal(active);
    let r = plot_rect();
    c.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    assert_eq!(active.get(), c.active());
    assert!(active.get().is_some());
    c.set_series(vec![Series::from_values("s", &[])]);
    assert_eq!(active.get(), None, "the point is gone with the data");
}

/// Drawing by 1 dp cell looks like a circle per point: on a dense
/// scatter the two images differ by little on average (a point moves at
/// most half a dp; equal circles on top of each other compound their
/// opacity the same way).
#[test]
fn drawing_by_cell_looks_like_a_circle_per_point() -> Result<(), &'static str> {
    use crate::scale::LinearScale;
    let pts: Vec<(f64, f64)> = (0..30_000)
        .map(|i| {
            let t = i as f64;
            (
                (t * 0.618).fract() * 10.0,
                ((t * 0.414).fract() * 5.0).powi(2) / 5.0,
            )
        })
        .collect();
    let c = Md3Chart::scatter(vec![Series::new("s", pts.clone())]);
    let plot = LayoutRect::new(0.0, 0.0, 80.0, 40.0);
    let g = c.geometry(plot);
    let view = g.view;
    let xs = LinearScale::new((view.x0, view.x1), (0.0, 80.0));
    let ys = LinearScale::new((view.y0, view.y1), (40.0, 0.0));
    let geo = ChartGeometry {
        plot,
        y_ticks: Vec::new(),
        x_ticks: Vec::new(),
        legend: Vec::new(),
        legend_more: None,
        title: None,
        view,
    };
    let color = CanvasColor::from_argb(0xff3366cc);
    let mut cells = Canvas2D::new(80.0, 40.0, 2.0);
    let drawn = super::render::draw_density(&mut cells, &pts, &geo, (&xs, &ys), 1.0, color, 0.85)
        .ok_or("dense enough to draw by cell")?;
    assert_eq!(drawn, pts.len());
    let mut each = Canvas2D::new(80.0, 40.0, 2.0);
    for (x, y) in &pts {
        each.fill_circle(xs.map(*x), ys.map(*y), 3.5, color.with_alpha(0.85));
    }
    let (a, b) = (cells.pixels(), each.pixels());
    let diff: u64 = a
        .iter()
        .zip(b)
        .map(|(p, q)| u64::from(p.abs_diff(*q)))
        .sum();
    let mean = diff as f64 / a.len() as f64;
    eprintln!("mean channel difference {mean:.2} of 255");
    assert!(mean < 4.0, "{mean:.2}");
    Ok(())
}

/// A chart laid out right to left after `layout`.
fn laid_out_rtl(mut c: Md3Chart) -> Md3Chart {
    use iron_engine_core::core::theme::TextDirection;
    use iron_engine_core::core::widget::Widget;
    let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
    let ctx =
        iron_engine_core::css::values::CssContext::default().with_direction(TextDirection::Rtl);
    c.layout(&mut engine, &ctx);
    c
}

/// Right to left, the first category is on the right, the value
/// labels are on the right of the plot, the legend starts at the right and
/// the left arrow moves to the next point. Nothing was mirrored.
#[test]
fn a_chart_is_mirrored_right_to_left() -> Result<(), &'static str> {
    use iron_engine_core::core::keyboard::vk;
    use iron_engine_core::core::widget::Widget;
    use iron_engine_core::js::events::{DomEvent, DomEventKind};
    let make = || {
        Md3Chart::bar(
            vec!["a".into(), "b".into(), "c".into()],
            vec![
                Series::from_values("s1", &[1.0, 2.0, 3.0]),
                Series::from_values("s2", &[3.0, 2.0, 1.0]),
            ],
        )
        .without_entry_animation()
    };
    let r = plot_rect();
    let ltr = make();
    let mut rtl = laid_out_rtl(make());
    let (gl, gr) = (ltr.geometry(r), rtl.geometry(r));
    let (al, _) = ltr.point_position(&gl, 0, 0).ok_or("position")?;
    let (ar, _) = rtl.point_position(&gr, 0, 0).ok_or("position")?;
    assert!(
        al < r.width * 0.5 && ar > r.width * 0.5,
        "category a: {al} / {ar}"
    );
    // The value labels' room is on the other side.
    assert!(gr.plot.x < gl.plot.x, "{:?} / {:?}", gr.plot, gl.plot);
    let (ll, lr) = (
        gl.legend.first().ok_or("legend")?.0,
        gr.legend.first().ok_or("legend")?.0,
    );
    assert!(lr.x > ll.x, "first legend item {:?} / {:?}", ll, lr);
    // The hit test finds the bar where it is drawn.
    let (x, y) = rtl.point_position(&gr, 1, 2).ok_or("position")?;
    assert_eq!(rtl.hit(r, x, y), Some((1, 2)));
    // Left goes to the next category.
    rtl.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    let first = rtl.active().ok_or("focus activates a point")?;
    let left = DomEvent::new(DomEventKind::KeyDown {
        key_code: vk::ArrowLeft,
        shift: false,
        ctrl: false,
        alt: false,
    });
    rtl.handle_event(&left, r);
    let next = rtl.active().ok_or("active")?;
    assert!(next.1 > first.1, "{first:?} -> {next:?}");
    Ok(())
}

/// A line from the right keeps its smooth curve (decreasing x on
/// the screen came out as the straight polyline).
#[test]
fn a_smooth_line_from_the_right_is_still_smooth() {
    let ltr = super::curve::monotone_cubic(&[(0.0, 0.0), (10.0, 5.0), (20.0, 2.0)]);
    let rtl = super::curve::monotone_cubic(&[(20.0, 0.0), (10.0, 5.0), (0.0, 2.0)]);
    assert_eq!(ltr.len(), rtl.len());
    assert!(rtl.len() > 3);
}

/// The texts follow the layout's locale: title, summary, the
/// table's and the legend's names, the pie's series name and the number
/// format. They were pt-BR whatever the locale; what the app set stays.
#[test]
fn the_texts_follow_the_locale() {
    use iron_engine_core::core::accessibility::AccessibilityRole;
    use iron_engine_core::core::widget::Widget;
    use iron_engine_core::locale::Locale;
    let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
    let mut ctx = iron_engine_core::css::values::CssContext::default();
    ctx.locale = Locale::EnUs;
    let mut c = Md3Chart::pie(vec!["a".into(), "b".into()], &[1.5, 2.5]);
    c.layout(&mut engine, &ctx);
    assert_eq!(c.title, "Pie chart");
    assert!(
        c.summary().starts_with("Pie chart with 2 slices, total 4"),
        "{}",
        c.summary()
    );
    assert_eq!(c.series().first().map(|s| s.name.as_str()), Some("Value"));
    let nodes = c.virtual_accessibility_nodes(plot_rect());
    let names: Vec<_> = nodes
        .iter()
        .filter(|n| matches!(n.role, AccessibilityRole::Table | AccessibilityRole::List))
        .filter_map(|n| n.label.clone())
        .collect();
    assert_eq!(names, ["Data: Pie chart", "Legend"]);
    let mut own = Md3Chart::line(vec![Series::from_values("s", &[1.0, 2.0])]).with_title("Sales");
    own.layout(&mut engine, &ctx);
    assert_eq!(own.title, "Sales", "the app title stays");
}

/// A pie of 5,000 slices had a legend of 5,000 entries on one
/// line, past the chart's width. It wraps into at most 3 lines inside the
/// chart, and the rest is one "+N" entry (also in the accessible list).
#[test]
fn a_legend_of_many_slices_wraps_and_sums_up() -> Result<(), &'static str> {
    use iron_engine_core::core::accessibility::AccessibilityRole;
    use iron_engine_core::core::widget::Widget;
    let values: Vec<f64> = (0..5000).map(|i| (i % 7) as f64 + 1.0).collect();
    let labels = (0..5000).map(|i| format!("slice {i}")).collect();
    let c = Md3Chart::pie(labels, &values);
    let r = LayoutRect::new(0.0, 0.0, 400.0, 400.0);
    let g = c.geometry(r);
    let (more, rest) = g.legend_more.ok_or("the rest is summed up")?;
    assert_eq!(g.legend.len() + rest, 5000);
    let lines: std::collections::BTreeSet<u32> = g
        .legend
        .iter()
        .map(|(l, _)| l.y.to_bits())
        .chain([more.y.to_bits()])
        .collect();
    assert!(lines.len() <= 3, "{} lines", lines.len());
    for (l, _) in g.legend.iter().chain([&(more, 0)]) {
        assert!(
            l.x >= r.x && l.x + l.width <= r.x + r.width,
            "{l:?} outside"
        );
    }
    let label = format!("+{rest} more");
    assert!(c
        .virtual_accessibility_nodes(r)
        .iter()
        .any(|n| n.role == AccessibilityRole::ListItem && n.label.as_deref() == Some(&label)));
    Ok(())
}

/// The app writes a point to the signal and the chart follows it
/// on the next tick (only the chart wrote to it); an unchanged signal
/// leaves the tick idle.
#[test]
fn the_chart_follows_a_point_the_app_writes_to_the_signal() {
    use iron_engine_core::core::graph::Signal;
    use iron_engine_core::core::widget::Widget;
    let active = Signal::new(None);
    let mut c = line().without_entry_animation().with_active_signal(active);
    assert!(!c.tick(1.0 / 60.0), "nothing to do at rest");
    active.set(Some((1, 3)));
    assert!(c.tick(1.0 / 60.0), "the tick follows the signal");
    assert_eq!(c.active(), Some((1, 3)));
    assert!(!c.tick(1.0 / 60.0), "and rests again");
    active.set(Some((7, 7)));
    c.tick(1.0 / 60.0);
    // A point that does not exist is discarded, as by `set_active`, and the
    // signal is told.
    assert_eq!(c.active(), None);
    assert_eq!(active.get(), None);
}

/// The opt-in `Wipe` entry reveals a chart that runs from the
/// right from the right (it always went left to right).
#[test]
fn the_wipe_entry_starts_at_the_right_right_to_left() -> Result<(), &'static str> {
    let mut c = laid_out_rtl(line().with_entry_style(EntryStyle::Wipe));
    c.entry.position = 0.5;
    c.entry.velocity = 0.1;
    let out = frame(&c, &ThemeManager::default());
    let plot = c.geometry(super::entry_style_tests::rect()).plot;
    let rect = out
        .iter()
        .find_map(|cmd| match cmd {
            PaintCommand::ExternalTexture { rect, .. } => Some(*rect),
            _ => None,
        })
        .ok_or("the wiped plot")?;
    assert!(
        (rect.x + rect.width - (plot.x + plot.width)).abs() < 0.5 && rect.x > plot.x + 1.0,
        "{rect:?} in {plot:?}"
    );
    Ok(())
}

/// A count of 1 takes the singular: a pie of one slice read
/// "com 1 fatias", a series of one point "e 1 pontos", and a legend with
/// one entry left over "+1 outras".
#[test]
fn a_count_of_one_reads_in_the_singular() {
    use iron_engine_core::locale::Locale;
    let mut fails = Vec::new();
    let cases: [(Locale, &[&str], &str); 2] = [
        (
            Locale::PtBr,
            &["1 fatias", "1 séries", "1 pontos", "+1 outras"],
            "com 2 fatias",
        ),
        (Locale::EnUs, &["1 slices", "1 points"], "with 2 slices"),
    ];
    for (locale, plurals, two_slices) in cases {
        let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
        let mut ctx = iron_engine_core::css::values::CssContext::default();
        ctx.locale = locale;
        let mut pie = Md3Chart::pie(vec!["a".into()], &[2.0]);
        pie.layout(&mut engine, &ctx);
        let mut one = Md3Chart::line(vec![Series::from_values("s", &[2.0])]);
        one.layout(&mut engine, &ctx);
        for text in [pie.summary(), one.summary(), one.legend_more_text(1)] {
            for plural in plurals {
                // "1 fatias" but not "11 fatias".
                let bad = text.match_indices(plural).any(|(at, _)| {
                    !text
                        .get(..at)
                        .and_then(|head| head.chars().last())
                        .is_some_and(|ch| ch.is_ascii_digit())
                });
                if bad {
                    fails.push(format!("{locale:?}: {plural:?} in {text:?}"));
                }
            }
        }
        // Other counts keep the plural.
        let mut two = Md3Chart::pie(vec!["a".into(), "b".into()], &[1.0, 2.0]);
        two.layout(&mut engine, &ctx);
        if !two.summary().contains(two_slices) {
            fails.push(format!("{locale:?}: {:?} lost the plural", two.summary()));
        }
    }
    assert!(fails.is_empty(), "{fails:#?}");
}

/// The plural rule is the locale's: French takes the singular for
/// 0 and 1 (CLDR `i = 0,1`); the others only for 1. Every choice of a
/// singular form went through `n == 1`.
#[test]
fn the_plural_rule_is_the_locales() {
    use iron_engine_core::core::widget::Widget;
    use iron_engine_core::locale::{Locale, UiStrings};
    let fr = UiStrings::of(Locale::FrFr);
    let pt = UiStrings::of(Locale::PtBr);
    assert!(fr.is_singular(0.0) && fr.is_singular(1.0) && fr.is_singular(1.5));
    assert!(!fr.is_singular(2.0));
    assert!(!pt.is_singular(0.0) && pt.is_singular(1.0) && !pt.is_singular(1.5));
    let mut engine = iron_engine_core::layout::engine::LayoutEngine::new();
    let mut ctx = iron_engine_core::css::values::CssContext::default();
    ctx.locale = Locale::FrFr;
    let mut c = Md3Chart::pie(Vec::new(), &[]);
    c.layout(&mut engine, &ctx);
    let summary = c.summary();
    let one = iron_engine_core::locale::fill(
        fr.chart_summary_pie_one,
        &[fr.chart_pie, "0", &c.format_value(0.0)],
    );
    assert!(summary.starts_with(&one), "{summary} / {one}");
}

/// The CSV writes dates in ISO 8601, the same in every locale; the screen
/// keeps the locale's order.
#[test]
fn the_csv_writes_iso_dates() {
    let t = 1_795_356_309.0; // 2026-11-22 14:05 UTC.
    let c = Md3Chart::line(vec![Series::new("s", vec![(t, 1.0)])]).with_x_axis(XAxis::Time);
    let csv = c.export_csv();
    assert!(csv.contains("2026-11-22 14:05,1"), "{csv}");
    assert_eq!(
        c.x_text(t),
        "11/22/2026 14:05",
        "the screen keeps the locale order"
    );
}
