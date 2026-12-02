//! Entry styles (unit tests).

use super::*;

pub(super) const FRAME: f32 = 1.0 / 60.0;

pub(super) fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 480.0, 300.0)
}

/// A frame like the host: render, render_text and ordered_paint.
pub(super) fn frame(c: &Md3Chart, theme: &ThemeManager) -> Vec<PaintCommand> {
    let r = rect();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    c.render(r, r, theme, &mut prims);
    c.render_text(r, r, theme, &mut text);
    let mut out = Vec::new();
    c.ordered_paint(r, r, theme, &prims, &text, false, &mut out);
    out
}

/// Runs the whole entry (plus one frame at rest); returns the
/// rasterizations and the commands of each frame.
pub(super) fn run_entry(c: &mut Md3Chart) -> (u64, Vec<Vec<PaintCommand>>) {
    let theme = ThemeManager::default();
    let mut frames = Vec::new();
    loop {
        frames.push(frame(c, &theme));
        if !c.tick(FRAME) || frames.len() > 600 {
            break;
        }
    }
    frames.push(frame(c, &theme));
    (c.rasters_built(), frames)
}

pub(super) fn line() -> Md3Chart {
    Md3Chart::line(vec![
        Series::from_values("Revenue", &[3.0, 5.0, 4.0, 8.0, 6.0]),
        Series::from_values("Cost", &[2.0, 2.5, 3.0, 3.5, 4.0]),
    ])
}

/// The geometry cache is the chart's only shared `Rc`; after the
/// chart is painted and dropped, nothing else keeps that geometry alive.
#[test]
fn dropping_painted_chart_releases_cached_geometry() {
    let mut c = line();
    let _ = run_entry(&mut c);
    let cached = c.geo_cache.borrow().as_ref().map(|(_, g)| Rc::downgrade(g));
    assert!(cached.is_some(), "painting fills the geometry cache");
    drop(c);
    assert!(
        cached.is_some_and(|w| w.upgrade().is_none()),
        "geometry leaked after the drop"
    );
}

#[test]
fn default_style_is_draw_and_rerasterizes() {
    let mut c = line();
    assert_eq!(c.entry_style(), EntryStyle::Draw);
    let (n, frames) = run_entry(&mut c);
    assert!(frames.len() > 10, "the entry animates");
    assert!(n > 4, "Draw re-rasterizes every frame ({n})");
}

#[test]
fn fade_uses_at_most_two_rasters_and_settles() {
    for mut c in [
        line().with_entry_style(EntryStyle::Fade),
        Md3Chart::pie(vec!["a".into(), "b".into()], &[1.0, 2.0]).with_entry_style(EntryStyle::Fade),
    ] {
        let (n, _) = run_entry(&mut c);
        assert!(n <= 2, "Fade: {n} rasterizations");
        assert!(!c.tick(FRAME), "tick is false once settled");
    }
}

fn pie() -> Md3Chart {
    Md3Chart::pie(vec!["a".into(), "b".into(), "c".into()], &[1.0, 2.0, 3.0])
}

fn transforms(cmds: &[PaintCommand]) -> Vec<&PaintCommand> {
    cmds.iter()
        .filter(|c| matches!(c, PaintCommand::Transform { .. }))
        .collect()
}

#[test]
fn pie_spin_emits_one_transform_with_one_texture() {
    for style in [EntryStyle::Spin, EntryStyle::Grow] {
        for mut c in [
            pie().with_entry_style(style),
            Md3Chart::donut(vec!["a".into(), "b".into()], &[1.0, 2.0]).with_entry_style(style),
        ] {
            let (n, frames) = run_entry(&mut c);
            assert!(n <= 2, "{style:?}: {n} rasterizations");
            // Middle of the entry: one Transform holding a texture, no loose texture.
            let mid = &frames[frames.len() / 3];
            let ts = transforms(mid);
            assert_eq!(ts.len(), 1, "{style:?}: one Transform");
            if let Some(PaintCommand::Transform {
                commands,
                opacity,
                matrix,
                ..
            }) = ts.first()
            {
                assert_eq!(commands.len(), 1);
                assert!(matches!(commands[0], PaintCommand::ExternalTexture { .. }));
                assert!(opacity.is_finite() && *opacity > 0.0 && *opacity <= 1.0);
                assert!(matrix.0.iter().all(|v| v.is_finite()));
            }
            assert!(!mid
                .iter()
                .any(|c| matches!(c, PaintCommand::ExternalTexture { .. })));
            // At rest: a direct texture, no Transform.
            let last = frames.last().map(Vec::as_slice).unwrap_or(&[]);
            assert!(transforms(last).is_empty());
            assert!(!c.tick(FRAME));
        }
    }
}

#[test]
fn spring_overshoot_limits_grow_and_allows_spin() {
    let theme = ThemeManager::default();
    for (style, max_scale_ok) in [(EntryStyle::Grow, 1.0), (EntryStyle::Spin, 1.0)] {
        let mut c = pie().with_entry_style(style);
        c.entry.position = 1.2;
        c.entry.velocity = 0.5;
        let cmds = frame(&c, &theme);
        let ts = transforms(&cmds);
        assert_eq!(ts.len(), 1, "{style:?} at 1.2");
        if let Some(PaintCommand::Transform {
            matrix, opacity, ..
        }) = ts.first()
        {
            assert!(matrix.0.iter().all(|v| v.is_finite()), "no NaN");
            assert!(matrix.max_scale() <= max_scale_ok + 1e-4, "scale ≤ 1");
            assert!(*opacity <= 1.0);
            if style == EntryStyle::Spin {
                // Turns backwards (0.2 · 2π): the matrix is not the identity.
                assert!((matrix.0[1]).abs() > 0.1, "Spin goes past 1");
            }
        }
    }
}

#[test]
fn style_not_applicable_falls_back_to_draw() {
    let mut c = line().with_entry_style(EntryStyle::Spin);
    let (n, _) = run_entry(&mut c);
    assert!(n > 4, "Spin on a line falls back to Draw ({n})");
}

#[test]
fn reduced_motion_skips_entry_in_every_style() {
    for style in [
        EntryStyle::Draw,
        EntryStyle::Wipe,
        EntryStyle::Fade,
        EntryStyle::Grow,
        EntryStyle::Spin,
    ] {
        let mut c = line().with_entry_style(style);
        c.set_reduced_motion(true);
        assert!(!c.tick(FRAME), "{style:?}: no frames");
        assert_eq!(c.entry_progress(), 1.0);
        let theme = ThemeManager::default();
        frame(&c, &theme);
        frame(&c, &theme);
        assert_eq!(c.rasters_built(), 1, "{style:?}: one final raster");
    }
}

fn textures(cmds: &[PaintCommand]) -> Vec<LayoutRect> {
    cmds.iter()
        .filter_map(|c| match c {
            PaintCommand::ExternalTexture { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect()
}

fn area() -> Md3Chart {
    Md3Chart::area(vec![
        Series::from_values("Revenue", &[3.0, 5.0, 4.0, 8.0, 6.0]),
        Series::from_values("Cost", &[2.0, 2.5, 3.0, 3.5, 4.0]),
    ])
}

#[test]
fn wipe_line_and_area_use_one_raster_and_settle() {
    for mut c in [
        line().with_entry_style(EntryStyle::Wipe),
        area().with_entry_style(EntryStyle::Wipe),
    ] {
        let (n, _) = run_entry(&mut c);
        assert!(n <= 2, "Wipe: {n} rasterizations");
        assert!(!c.tick(FRAME), "tick is false once settled");
    }
}

#[test]
fn wipe_overshoot_keeps_uv_and_rect_inside_plot() {
    let theme = ThemeManager::default();
    for mut c in [
        line().with_entry_style(EntryStyle::Wipe),
        area().with_entry_style(EntryStyle::Wipe),
    ] {
        let (_, frames) = run_entry(&mut c);
        let settled_w = frames
            .last()
            .and_then(|f| textures(f).first().map(|r| r.width))
            .unwrap_or(0.0);
        assert!(settled_w > 0.0, "raster final tem largura");
        c.entry.position = 1.2;
        c.entry.velocity = 0.5;
        let cmds = frame(&c, &theme);
        let mut found = 0;
        for cmd in &cmds {
            if let PaintCommand::ExternalTexture {
                rect, uv, opacity, ..
            } = cmd
            {
                found += 1;
                assert!(uv.iter().all(|v| v.is_finite()), "uv finito");
                assert!(uv[2] <= 1.0 && uv[2] >= 0.0, "uv[2] ≤ 1: {}", uv[2]);
                assert!(rect.width.is_finite() && rect.width <= settled_w + 1e-3);
                assert!(opacity.is_finite() && *opacity <= 1.0);
            }
        }
        assert_eq!(found, 1, "one ExternalTexture on the overshoot");
    }
}

fn scatter(n: usize) -> Md3Chart {
    let pts: Vec<(f64, f64)> = (0..n).map(|i| (i as f64, ((i * 7) % 11) as f64)).collect();
    Md3Chart::scatter(vec![Series::new("Points", pts)])
}

/// Circles of this entry: squares with side ≤ 7 dp and rounded corners
/// (the legend is 10 dp and the grid is a strip of 0.5 or 1 dp).
fn circles(cmds: &[PaintCommand]) -> Vec<GpuPrimitiveInstance> {
    cmds.iter()
        .filter_map(|c| match c {
            PaintCommand::Paint { primitives, .. } => Some(primitives),
            _ => None,
        })
        .flatten()
        .filter(|p| {
            let (w, h) = (p.bounds[2], p.bounds[3]);
            (w - h).abs() < 1e-4 && w <= 7.0 + 1e-3 && p.corner_radii[0] > 0.0
        })
        .copied()
        .collect()
}

#[test]
fn scatter_grow_emits_circles_without_texture() {
    let mut c = scatter(10).with_entry_style(EntryStyle::Grow);
    let (n, frames) = run_entry(&mut c);
    assert!(n <= 1, "Grow: {n} rasterizations (only the final one)");
    let mid = &frames[frames.len() / 3];
    assert!(textures(mid).is_empty(), "no texture in the middle");
    let cs = circles(mid);
    assert_eq!(cs.len(), 10, "one circle per point");
    assert!(cs.iter().all(|p| p.bounds.iter().all(|v| v.is_finite())));
    assert!(!c.tick(FRAME));
}

#[test]
fn scatter_grow_overshoot_limits_radius() {
    let theme = ThemeManager::default();
    let mut c = scatter(10).with_entry_style(EntryStyle::Grow);
    c.entry.position = 1.2;
    c.entry.velocity = 0.5;
    let cs = circles(&frame(&c, &theme));
    assert_eq!(cs.len(), 10);
    for p in &cs {
        let r = p.corner_radii[0];
        assert!(r.is_finite() && r > 0.0 && r <= 3.5 + 1e-4, "raio {r}");
    }
}

#[test]
fn scatter_grow_above_2000_points_falls_back_to_fade() {
    let mut c = scatter(2001).with_entry_style(EntryStyle::Grow);
    let (_, frames) = run_entry(&mut c);
    let mid = &frames[frames.len() / 3];
    assert!(!textures(mid).is_empty(), "Fade: texture in the middle");
}
