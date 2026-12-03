//! The plot rasterization as a job of the conductor's compute
//! executor. A chart with a host to wake it hands the drawing to a worker
//! and adopts the pixels on the wake; the pixels are the ones the in-place
//! drawing produces.

use super::entry_style_tests::{frame, line};
use super::*;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

/// The texture of the plot in `commands`, if a texture was drawn.
fn plot_pixels(commands: &[PaintCommand]) -> Option<(u32, u32, Vec<u8>)> {
    commands.iter().find_map(|c| match c {
        PaintCommand::ExternalTexture { texture, .. } => {
            let f = texture.frame()?;
            Some((f.width, f.height, f.pixels.to_vec()))
        }
        _ => None,
    })
}

/// A chart at rest (no entry) with a wake that reports each call.
fn hosted(mut c: Md3Chart) -> (Md3Chart, Receiver<()>) {
    let (tx, rx) = channel::<()>();
    let tx = std::sync::Mutex::new(tx);
    c.set_wakeup_notifier(Arc::new(move || {
        let _ = tx.lock().map(|t| t.send(()));
    }));
    (c, rx)
}

#[test]
fn without_a_host_the_plot_is_drawn_in_place() {
    let c = line().without_entry_animation();
    let theme = ThemeManager::default();
    let out = frame(&c, &theme);
    assert!(!c.is_rasterizing());
    assert_eq!(c.rasters_built(), 1);
    assert!(
        plot_pixels(&out).is_some(),
        "the first frame already has the plot"
    );
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "waits on a worker with a timeout; wasm32 has no threads and no std clock"
)]
fn with_a_host_the_plot_is_rasterized_by_the_conductor_and_adopted_on_the_wake(
) -> Result<(), String> {
    let theme = ThemeManager::default();
    let reference = line().without_entry_animation();
    let expected = plot_pixels(&frame(&reference, &theme)).ok_or("reference plot")?;

    let (mut c, woke) = hosted(line().without_entry_animation());
    let before = crate::rasters_offloaded();
    let first = frame(&c, &theme);
    assert!(
        plot_pixels(&first).is_none(),
        "nothing to show before the job ends"
    );
    assert!(c.is_rasterizing(), "the drawing is on the executor");
    assert_eq!(
        c.rasters_built(),
        0,
        "nothing was rasterized on this thread"
    );
    assert!(crate::rasters_offloaded() > before);

    woke.recv_timeout(Duration::from_secs(20))
        .map_err(|e| format!("the job never woke the chart: {e}"))?;
    assert!(c.tick(1.0 / 60.0), "the wake's tick asks for the repaint");
    assert!(
        !c.tick(1.0 / 60.0),
        "and only once: no frames while waiting"
    );
    let second = frame(&c, &theme);
    let got = plot_pixels(&second).ok_or("the adopted plot")?;
    assert!(!c.is_rasterizing());
    assert_eq!(c.rasters_built(), 1);
    assert!(
        got == expected,
        "the worker draws the same pixels as the in-place drawing"
    );

    // At rest: the same key paints from the kept texture, no new job.
    let offloaded = crate::rasters_offloaded();
    let _ = frame(&c, &theme);
    assert!(!c.is_rasterizing());
    assert_eq!(c.rasters_built(), 1);
    // Other tests may offload in parallel; this chart did not.
    let _ = offloaded;
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "waits on a worker with a timeout; wasm32 has no threads and no std clock"
)]
fn a_data_change_keeps_the_old_plot_on_screen_until_the_new_one_is_ready() -> Result<(), String> {
    let theme = ThemeManager::default();
    let (mut c, woke) = hosted(line().without_entry_animation());
    let _ = frame(&c, &theme);
    woke.recv_timeout(Duration::from_secs(20))
        .map_err(|e| e.to_string())?;
    let _ = c.tick(1.0 / 60.0);
    let old = plot_pixels(&frame(&c, &theme)).ok_or("first plot")?;

    c.set_series(vec![Series::from_values(
        "Revenue",
        &[9.0, 1.0, 9.0, 1.0, 9.0],
    )]);
    let during = plot_pixels(&frame(&c, &theme)).ok_or("the old plot stays")?;
    assert!(
        during == old,
        "the previous surface is shown while the job runs"
    );
    assert!(c.is_rasterizing());

    woke.recv_timeout(Duration::from_secs(20))
        .map_err(|e| e.to_string())?;
    assert!(c.tick(1.0 / 60.0));
    let new = plot_pixels(&frame(&c, &theme)).ok_or("new plot")?;
    assert!(new != old, "the new data is drawn");

    let mut reference = line().without_entry_animation();
    reference.set_series(vec![Series::from_values(
        "Revenue",
        &[9.0, 1.0, 9.0, 1.0, 9.0],
    )]);
    let expected = plot_pixels(&frame(&reference, &theme)).ok_or("reference")?;
    assert!(new == expected);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "waits on a worker with a timeout; wasm32 has no threads and no std clock"
)]
fn the_generic_plot_is_rasterized_by_the_conductor_too() -> Result<(), String> {
    use crate::{Heatmap, Md3Heatmap};
    let theme = ThemeManager::default();
    let make = || {
        Md3Heatmap::new(Heatmap::new(
            vec!["a".into(), "b".into()],
            vec!["x".into(), "y".into()],
            vec![vec![1.0, 2.0], vec![3.0, 4.0]],
        ))
        .without_entry_animation()
    };
    let r = LayoutRect::new(0.0, 0.0, 480.0, 300.0);
    let paint = |p: &Md3Heatmap| {
        let (mut prims, mut text) = (Vec::new(), Vec::new());
        p.render(r, r, &theme, &mut prims);
        p.render_text(r, r, &theme, &mut text);
        let mut out = Vec::new();
        p.ordered_paint(r, r, &theme, &prims, &text, false, &mut out);
        out
    };
    let reference = make();
    let expected = plot_pixels(&paint(&reference)).ok_or("reference plot")?;

    let mut p = make();
    let (tx, woke) = channel::<()>();
    let tx = std::sync::Mutex::new(tx);
    p.set_wakeup_notifier(Arc::new(move || {
        let _ = tx.lock().map(|t| t.send(()));
    }));
    assert!(plot_pixels(&paint(&p)).is_none());
    assert!(p.is_rasterizing());
    woke.recv_timeout(Duration::from_secs(20))
        .map_err(|e| e.to_string())?;
    assert!(p.tick(1.0 / 60.0));
    let got = plot_pixels(&paint(&p)).ok_or("adopted plot")?;
    assert!(got == expected);
    Ok(())
}

/// A switch to the GPU while a CPU rasterization runs drops
/// it; it stayed pending for good and the chart said it was rasterizing.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "a job on a worker; wasm32 has no threads"
)]
fn a_switch_to_the_gpu_drops_a_pending_cpu_job() {
    let theme = ThemeManager::default();
    let (c, _woke) = hosted(line().without_entry_animation());
    let _ = frame(&c, &theme);
    assert!(c.is_rasterizing(), "the drawing is on the executor");
    let c = c.with_canvas_backend(iron_engine_core::scene::CanvasBackend::Gpu);
    let _ = frame(&c, &theme);
    assert!(!c.is_rasterizing(), "the GPU recording replaced the job");
}
