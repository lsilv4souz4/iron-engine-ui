//! `Md3Image` neither decodes nor premultiplies inside
//! `render`. Painting only requests the load (a job on the compute executor)
//! and adopts the finished result; large raw RGBA is premultiplied off the UI
//! thread; a settled image costs no work at all.
#![cfg(feature = "image-png")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::support;
use crate::support::image::serial;
use support::*;

use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
use iron_engine_ui::image::decode_cache_stats;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::image::last_rgba_premultiply_thread;
use iron_engine_ui::widgets::image_decode_job_stats;

const WIDTH: f32 = 400.0;

fn rgba(w: u32, h: u32, seed: u8) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| [(i as u8).wrapping_add(seed), seed, (i / w) as u8, 128])
        .collect()
}

fn render(img: &Md3Image, r: LayoutRect) -> usize {
    let mut prims = Vec::new();
    img.render(r, r, &ThemeManager::default(), &mut prims);
    prims.len()
}

/// Renders/ticks until the background load is adopted.
fn settle(img: &mut Md3Image, r: LayoutRect) {
    for _ in 0..10_000 {
        img.tick(FRAME);
        render(img, r);
        if !img.is_decoding() && img.texture().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "on wasm32 the load runs in tick, with no decoding state to observe"
)]
fn render_of_a_pending_image_does_no_decode() -> Result<(), String> {
    let _serial = serial();
    let _rt = TestRuntime::new();
    let _host = HeadlessHost::new();
    // Small raw RGBA (below INLINE_DECODE_PIXELS): it used to be
    // premultiplied and uploaded inside the paint.
    let mut img = Md3Image::new(ImageSource::rgba(32, 32, rgba(32, 32, 41))).with_size(32.0, 32.0);
    let r = std_layout(&mut img, WIDTH)?;
    let (jobs, _) = image_decode_job_stats();
    let painted = render(&img, r);
    // The job may end while `render` still runs, which adopts it at once.
    if img.texture().is_none() {
        assert_eq!(painted, 1, "placeholder");
        assert!(img.is_decoding(), "render only requests the load");
    }
    settle(&mut img, r);
    assert!(img.texture().is_some());
    assert_ne!(
        last_rgba_premultiply_thread(),
        Some(std::thread::current().id()),
        "not premultiplied inside render"
    );
    assert_eq!(image_decode_job_stats().0, jobs + 1, "one background job");
    Ok(())
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn large_rgba_is_premultiplied_off_the_ui_thread() -> Result<(), String> {
    let _serial = serial();
    let _rt = TestRuntime::new();
    let _host = HeadlessHost::new();
    let (jobs, _) = image_decode_job_stats();
    let mut img =
        Md3Image::new(ImageSource::rgba(1024, 1024, rgba(1024, 1024, 7))).with_size(64.0, 64.0);
    let r = std_layout(&mut img, WIDTH)?;
    render(&img, r);
    settle(&mut img, r);
    assert!(img.texture().is_some());
    assert_ne!(
        last_rgba_premultiply_thread(),
        Some(std::thread::current().id()),
        "premultiplied on the compute executor"
    );
    assert_eq!(image_decode_job_stats().0, jobs + 1, "one background job");
    Ok(())
}

#[test]
fn a_settled_image_costs_no_work() -> Result<(), String> {
    let _serial = serial();
    let _rt = TestRuntime::new();
    let _host = HeadlessHost::new();
    let mut img =
        Md3Image::new(ImageSource::rgba(300, 300, rgba(300, 300, 9))).with_size(64.0, 64.0);
    let r = std_layout(&mut img, WIDTH)?;
    render(&img, r);
    settle(&mut img, r);
    let texture = img.texture().ok_or("not loaded")?;
    let jobs = image_decode_job_stats();
    let decodes = decode_cache_stats().decodes;
    for _ in 0..10 {
        assert!(!img.tick(FRAME), "idle tick");
        render(&img, r);
    }
    assert_eq!(img.texture(), Some(texture));
    assert_eq!(image_decode_job_stats(), jobs, "no new jobs");
    assert_eq!(decode_cache_stats().decodes, decodes, "no new decodes");
    Ok(())
}
