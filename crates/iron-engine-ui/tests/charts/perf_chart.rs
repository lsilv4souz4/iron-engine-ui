//! `Md3Chart` does not rasterize the plot on every entry frame
//! nor at rest, and the geometry is computed once per frame.
#![cfg(feature = "charts")]

use crate::support;
use crate::support::charts::bars;
use crate::support::charts::check;
use crate::support::charts::frame;
use crate::support::charts::has_texture;
use support::*;

use iron_engine_ui::charts::{Md3Chart, Series};
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::*;

type R = Result<(), String>;

fn line() -> Md3Chart {
    Md3Chart::line(vec![
        Series::from_values("Revenue", &[3.0, 5.0, 4.0, 8.0, 6.0]),
        Series::from_values("Cost", &[2.0, 2.5, 3.0, 3.5, 4.0]),
    ])
}

fn entry_rasters(mut c: Md3Chart, width: f32) -> Result<u64, String> {
    let rect = std_layout(&mut c, width)?;
    let theme = ThemeManager::default();
    let mut frames = 0;
    loop {
        let cmds = frame(&c, rect, &theme);
        if frames > 2 {
            check(has_texture(&cmds), "plot painted during the entry")?;
        }
        if !c.tick(FRAME) {
            break;
        }
        frames += 1;
        check(frames < 600, "entry does not settle")?;
    }
    check(frames > 5, format!("the entry animates ({frames} frames)"))?;
    let cmds = frame(&c, rect, &theme);
    check(has_texture(&cmds), "plot painted at rest")?;
    Ok(c.raster_count())
}

#[test]
fn entry_animation_rasterizes_at_most_twice() -> R {
    let n = entry_rasters(bars(), 500.0)?;
    check(n <= 2, format!("bars: {n} rasterizations during the entry"))
}

/// Line, scatter and pie keep the old entry (per-frame rasterization:
/// stroke, radius and angle are not transformations of the final image), but
/// at rest the rasterization is cached.
#[test]
fn other_kinds_cache_the_settled_raster() -> R {
    let theme = ThemeManager::default();
    for (name, c, w) in [
        ("line", line(), 500.0),
        (
            "scatter",
            Md3Chart::scatter(vec![Series::new("P", vec![(1.0, 2.0), (2.0, 3.0)])]),
            500.0,
        ),
        (
            "pizza",
            Md3Chart::pie(vec!["a".into(), "b".into()], &[1.0, 2.0]),
            300.0,
        ),
    ] {
        let mut c = c;
        let rect = std_layout(&mut c, w)?;
        entry_rasters_settle(&mut c, rect, &theme)?;
        let base = c.raster_count();
        for _ in 0..20 {
            check(!c.tick(FRAME), format!("{name}: rest without frames"))?;
            frame(&c, rect, &theme);
        }
        check(c.raster_count() == base, format!("{name}: rest rasterizes"))?;
    }
    Ok(())
}

fn entry_rasters_settle(c: &mut Md3Chart, rect: LayoutRect, theme: &ThemeManager) -> R {
    let mut frames = 0;
    loop {
        frame(c, rect, theme);
        if !c.tick(FRAME) {
            break;
        }
        frames += 1;
        check(frames < 600, "entry does not settle")?;
    }
    frame(c, rect, theme);
    Ok(())
}

#[test]
fn settled_chart_idle_frames_do_no_raster_work() -> R {
    let mut c = bars().without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    let theme = ThemeManager::default();
    frame(&c, rect, &theme);
    let base = c.raster_count();
    let geo = c.geometry_count();
    for _ in 0..30 {
        check(!c.tick(FRAME), "rest without frames")?;
        frame(&c, rect, &theme);
    }
    check(c.raster_count() == base, "rest does not rasterize")?;
    check(
        c.geometry_count() == geo,
        format!("rest recomputes geometry: {}", c.geometry_count() - geo),
    )
}

#[test]
fn geometry_is_computed_once_per_frame() -> R {
    let mut c = line().without_entry_animation();
    let rect = std_layout(&mut c, 500.0)?;
    let theme = ThemeManager::default();
    let g0 = c.geometry_count();
    frame(&c, rect, &theme);
    check(
        c.geometry_count() - g0 <= 1,
        format!("{} geometries in one frame", c.geometry_count() - g0),
    )?;
    // New size: recomputes once.
    let wider = LayoutRect::new(rect.x, rect.y, rect.width + 40.0, rect.height);
    let g1 = c.geometry_count();
    frame(&c, wider, &theme);
    check(
        c.geometry_count() - g1 == 1,
        format!("new size: {} geometries", c.geometry_count() - g1),
    )?;
    // Zoom changes the window: rasterizes once, then stays cached.
    let r = c.raster_count();
    check(c.zoom_in(), "zoom")?;
    frame(&c, wider, &theme);
    check(c.raster_count() == r + 1, "zoom rasterizes once")?;
    frame(&c, wider, &theme);
    check(c.raster_count() == r + 1, "zoom at rest does not rasterize")
}
