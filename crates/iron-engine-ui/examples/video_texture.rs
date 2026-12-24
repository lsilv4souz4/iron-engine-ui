//! S-04: video frame through an application texture.
//!
//! A [`TextureHandle`] holds the pixels (premultiplied, in sRGB). A background
//! thread rewrites the frame every ~33 ms with `handle.write`; the [`Md3Image`]
//! repaints itself when the generation changes (the texture wakes the host), so the
//! example never requests a redraw.
//!
//! cargo run --release -p iron-engine-ui --example video_texture

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_engine_ui::prelude::*;
use iron_engine_ui::render::TextureHandle;

const W: u32 = 640;
const H: u32 = 360;

/// Moving gradient: the blue channel shifts with `t`. Alpha 255, so the
/// premultiplied value is the value itself.
fn paint_frame(px: &mut [u8], t: u32) {
    let (pixels, _) = px.as_chunks_mut::<4>();
    for (i, p) in pixels.iter_mut().enumerate() {
        let i = i as u32;
        let (x, y) = (i % W, i / W);
        let r = (x * 255 / (W - 1)) as u8;
        let g = (y * 255 / (H - 1)) as u8;
        let b = (t.wrapping_mul(4).wrapping_add(x / 4) % 256) as u8;
        *p = [r, g, b, 255];
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut first = vec![0u8; (W * H * 4) as usize];
    paint_frame(&mut first, 0);
    let frame = TextureHandle::create(W, H, first)?;

    let stop = Arc::new(AtomicBool::new(false));
    let worker = {
        let stop = Arc::clone(&stop);
        // The conductor makes the thread: it is named and counted.
        iron_engine_ui::core::conductor::spawn_dedicated("video-frames", move || {
            let mut t = 0u32;
            while !stop.load(Ordering::Relaxed) {
                t = t.wrapping_add(1);
                if frame.write(|px| paint_frame(px, t)).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(33));
            }
        })?
    };

    let result = WinitApp::new("Video as a texture", 800, 480)
        .with_root(Md3Image::new(ImageSource::Texture(frame)).with_fit(Fit::Contain))
        .run();

    stop.store(true, Ordering::Relaxed);
    let _ = worker.join();
    frame.release();
    result
}
