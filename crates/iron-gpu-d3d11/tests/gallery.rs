//! Every page of the gallery, drawn by both renderers and compared.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Test code: an out-of-range index fails the test.
#![allow(clippy::indexing_slicing)]

use std::time::{Duration, Instant};

use iron_gallery_lib::{GalleryApp, ProbeDriver};
use iron_host_winit::WinitApp;

use iron_gpu_d3d11::{Content, Frame, Stats};

mod support;
use support::{difference, Direct, Reference};

const SIZE: [u32; 2] = [1280, 900];

/// Pages in this test process: `part` of `PARTS`, so they run in parallel.
const PARTS: usize = 6;

fn pages(part: usize) {
    let mut reference = Reference::new(SIZE);
    let mut direct = Direct::new(SIZE);
    let mut failures = Vec::new();
    let mut total = Stats::default();
    let [width, height] = SIZE;
    for id in ProbeDriver::page_ids()
        .into_iter()
        .skip(part)
        .step_by(PARTS)
    {
        let root = GalleryApp::new().with_initial_page(id).unwrap();
        let mut host = WinitApp::new("gallery", width, height)
            .with_ordered_scene_cache(true)
            .with_root(root);
        let mut now = Instant::now();
        for _ in 0..12 {
            host.drain_pending_tasks();
            now += Duration::from_millis(50);
            host.step_frame_with_now(now);
            assert!(host.build_main_scene(width, height));
        }
        let commands = host.scene_commands();
        let [r, g, b, _] = host.theme_manager().scheme().surface.to_linear_f32_rgba();
        let clear = [r, g, b, 1.0];
        let expected = reference.draw(commands, clear, 1.0);
        let (pixels, stats) = direct.draw(&Frame {
            content: Content::Commands(commands),
            clear,
            scale: 1.0,
            composed: true,
        });
        let (largest, off) = difference(&expected, &pixels);
        println!("{id}: largest {largest}, off {off}, {stats:?}");
        assert!(
            stats.skipped == 0 && stats.glyphs > 50 && stats.primitives > 10,
            "{id} was not drawn whole: {stats:?}"
        );
        // The two shader compilers round one edge pixel of a progress bar
        // differently; anything more is a defect.
        if off > 2 || largest > 16 {
            failures.push(format!("{id}: {off} pixels, up to {largest}"));
        }
        total.vectors += stats.vectors;
        total.textures += stats.textures;
        total.materials += stats.materials;
        total.groups += stats.groups;
        total.skipped += stats.skipped;
    }
    println!("part {part}: {total:?}");
    assert!(failures.is_empty(), "{failures:#?}");
}

macro_rules! parts {
    ($($name:ident = $part:literal),*) => {
        $(#[test]
        fn $name() {
            pages($part);
        })*
    };
}

parts!(
    pages_0 = 0,
    pages_1 = 1,
    pages_2 = 2,
    pages_3 = 3,
    pages_4 = 4,
    pages_5 = 5
);
