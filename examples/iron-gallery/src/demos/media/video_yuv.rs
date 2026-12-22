//! "YUV video and chroma siting" page. A synthetic 16 × 8 I420 frame with
//! color edges (a U step horizontally and a V step vertically) is converted
//! on the GPU by `YuvConverter` with the chosen `ChromaSiting`, read back and
//! shown enlarged (each pixel becomes a block), so the edge can be seen
//! moving 1/4 of a chroma pixel between Center, Left and TopLeft.
//!
//! Desktop only: the conversion uses the UI device (`WinitApp::gpu_context`)
//! and a synchronous readback. In the browser the page shows a notice.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::{Page, PagePlatform};
use crate::template::section;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::TextureHandle;
use iron_engine_ui::video_yuv::{yuv_to_rgb, ChromaSiting, Matrix};
use iron_engine_ui::widgets::{Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment};

pub const PAGE: Page = Page::new(
    "video_yuv",
    video_yuv_demo,
    GallerySection::Components,
    "Rendering",
    "YUV video and chroma",
    "Synthetic YUV 4:2:0 frame converted on the GPU, with chroma siting and an enlarged color edge.",
    "let mut conv = YuvConverter::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);\nconv.set_chroma_siting(ChromaSiting::Left); // default for H.264/HEVC\nconv.upload(&gpu.device, &gpu.queue, &frame)?;\nconv.draw(&mut encoder, &target_view);",
)
.with_platform(PagePlatform::Desktop);

/// Size of the synthetic frame (luma) and the zoom of each pixel.
pub const WIDTH: u32 = 16;
pub const HEIGHT: u32 = 8;
pub const ZOOM: u32 = 24;

/// Sitings offered by the selector, in segment order.
pub const SITINGS: [ChromaSiting; 3] = [
    ChromaSiting::Center,
    ChromaSiting::Left,
    ChromaSiting::TopLeft,
];

/// I420 planes of the frame: luma 128; U steps at chroma column 4 (luma 8);
/// V steps at chroma row 2 (luma 4).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn synthetic_i420() -> Vec<u8> {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let mut data = vec![128u8; w * h];
    for _row in 0..h / 2 {
        for col in 0..w / 2 {
            data.push(if col < 4 { 60 } else { 230 });
        }
    }
    for row in 0..h / 2 {
        for _col in 0..w / 2 {
            data.push(if row < 2 { 100 } else { 220 });
        }
    }
    data
}

/// Each pixel of `pixels` (RGBA, `WIDTH × HEIGHT`) becomes a `ZOOM × ZOOM` block.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn magnify(pixels: &[u8]) -> Vec<u8> {
    let (w, h) = (WIDTH * ZOOM, HEIGHT * ZOOM);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (((y / ZOOM) * WIDTH + x / ZOOM) * 4) as usize;
            match pixels.get(i..i + 4) {
                Some(px) => out.extend_from_slice(px),
                None => out.extend_from_slice(&[0, 0, 0, 255]),
            }
        }
    }
    out
}

/// Row 0, columns 6..=9 (around the horizontal edge), as text.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn edge_text(siting: ChromaSiting, pixels: &[u8]) -> String {
    let cols: Vec<String> = (6..=9u32)
        .map(|c| {
            let i = (c * 4) as usize;
            match pixels.get(i..i + 3) {
                Some(p) => format!("x{c}: ({}, {}, {})", p[0], p[1], p[2]),
                None => format!("x{c}: —"),
            }
        })
        .collect();
    if is_pt() {
        format!("{siting:?} · linha 0 · {}", cols.join(" · "))
    } else {
        format!("{siting:?} · row 0 · {}", cols.join(" · "))
    }
}

/// CPU reference color of a pixel with the given U and V (BT.601, full range).
pub fn reference(u: u8, v: u8) -> [u8; 3] {
    yuv_to_rgb(128, u, v, Matrix::Bt601, true)
}

#[cfg(not(target_arch = "wasm32"))]
mod gpu {
    use super::*;
    use iron_engine_ui::video_yuv::{Layout, PlaneFrame, YuvConverter};
    use std::time::Duration;

    /// Converts the synthetic frame on the GPU with `siting` and returns RGBA `WIDTH × HEIGHT`.
    pub fn convert(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        siting: ChromaSiting,
    ) -> Result<Vec<u8>, String> {
        let data = synthetic_i420();
        let frame = PlaneFrame {
            data: &data,
            layout: Layout::I420,
            stride: WIDTH as usize,
            slice_height: HEIGHT as usize,
            left: 0,
            top: 0,
            width: WIDTH as usize,
            height: HEIGHT as usize,
            matrix: Matrix::Bt601,
            full_range: true,
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let size = wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gallery YUV"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let mut converter = YuvConverter::new(device, format);
        converter.set_chroma_siting(siting);
        converter
            .upload(device, queue, &frame)
            .map_err(|e| format!("{e:?}"))?;
        let pitch = 256u32;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gallery YUV readback"),
            size: u64::from(pitch * HEIGHT),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        converter.draw(&mut encoder, &view);
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: Some(HEIGHT),
                },
            },
            size,
        );
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(5)),
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let bytes = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?
            .to_vec();
        buffer.unmap();
        let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
        for row in 0..HEIGHT as usize {
            let start = row * pitch as usize;
            match bytes.get(start..start + WIDTH as usize * 4) {
                Some(line) => pixels.extend_from_slice(line),
                None => return Err("short read".into()),
            }
        }
        Ok(pixels)
    }
}

#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

/// Attempts while the GPU does not exist yet (100 ms each; then it gives up).
#[cfg(not(target_arch = "wasm32"))]
const MAX_RETRIES: usize = 50;

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// Retries scheduled while the GPU does not exist yet (dropping cancels).
    static RETRIES: std::cell::RefCell<Vec<iron_engine_ui::core::conductor::TaskHandle>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Asks the host (UI device) for the conversion and updates the texture and the text.
fn request(siting: ChromaSiting, texture: TextureHandle, status: Option<Signal<String>>) {
    let say = move |text: String| {
        if let Some(s) = status {
            s.set(text);
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let Some(main) = iron_engine_ui::core::conductor::current_main_handle() else {
            say(tr("No host: the conversion runs only in the gallery window.").into());
            return;
        };
        let _ = main.post(iron_engine_ui::window::app::host_job(move |app| {
            let Some(gpu) = app.gpu_context() else {
                // The page can be mounted before the first frame: try again.
                // No text here: hosts without a GPU (tests) show the same frame.
                if RETRIES.with(|r| r.borrow().len()) >= MAX_RETRIES {
                    return;
                }
                let handle = app.main_handle();
                let retry = handle.run_after(Duration::from_millis(100), move |_| {
                    request(siting, texture, status)
                });
                RETRIES.with(|r| r.borrow_mut().extend(retry.ok()));
                return;
            };
            match gpu::convert(&gpu.device, &gpu.queue, siting) {
                Ok(pixels) => {
                    let _ = texture.update(WIDTH * ZOOM, HEIGHT * ZOOM, magnify(&pixels));
                    say(edge_text(siting, &pixels));
                }
                Err(error) => say(if is_pt() {
                    format!("Conversão falhou: {error}")
                } else {
                    format!("Conversion failed: {error}")
                }),
            }
        }));
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (siting, texture);
        say(
            tr("In the browser, the YUV conversion on the GPU is not available on this page.")
                .into(),
        );
    }
}

/// The three modes side by side, at half size.
fn comparison() -> FlexContainer {
    let mut row = crate::demos::common::wrap_row(0.0);
    for siting in SITINGS {
        let blank = vec![0u8; (WIDTH * ZOOM * HEIGHT * ZOOM * 4) as usize];
        let Ok(texture) = TextureHandle::create(WIDTH * ZOOM, HEIGHT * ZOOM, blank) else {
            continue;
        };
        let mut cell = FlexContainer::col();
        cell.add_child(Md3Text::new(format!("{siting:?}")));
        cell.add_child(
            Md3Image::new(ImageSource::Texture(texture))
                .with_size((WIDTH * ZOOM / 2) as f32, (HEIGHT * ZOOM / 2) as f32)
                .with_alt(if is_pt() {
                    format!("Quadro convertido com {siting:?}")
                } else {
                    format!("Frame converted with {siting:?}")
                }),
        );
        row.add_child(cell);
        request(siting, texture, None);
    }
    row
}

/// "YUV video and chroma" page.
pub fn video_yuv_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Md3Text::new(
        tr("I420 frame of 16 × 8: constant luma, U changes at column 8 and V changes at row 4. \
         Each pixel shows as a 24 dp block. Center (MPEG-1/JPEG) puts the chroma sample \
         between two columns; Left (default: MPEG-2, H.264, HEVC) on the even column; TopLeft also on the \
         even row. The color edge moves 1/4 of a chroma pixel between them."),
    ));
    let status = Signal::new(String::from(tr("Choose a chroma siting.")));
    let blank = vec![0u8; (WIDTH * ZOOM * HEIGHT * ZOOM * 4) as usize];
    let texture = TextureHandle::create(WIDTH * ZOOM, HEIGHT * ZOOM, blank).ok();
    let selector = Md3SegmentedButton::new(
        tr("Chroma siting"),
        vec![
            SegmentedButtonSegment::new("Center"),
            SegmentedButtonSegment::new("Left"),
            SegmentedButtonSegment::new("TopLeft"),
        ],
        SegmentedButtonMode::Single,
    );
    if let (Ok(selector), Some(texture)) = (selector, texture) {
        let on_change = move |selected: &[usize]| {
            if let Some(siting) = selected.first().and_then(|i| SITINGS.get(*i)) {
                request(*siting, texture, Some(status));
            }
        };
        col.add_child(section(
            tr("Chroma siting (ChromaSiting)"),
            "",
            selector
                .with_selected_indices(vec![1])
                .with_on_change(on_change),
        ));
        col.add_child(section(
            tr("Frame converted on the GPU (enlarged)"),
            "",
            crate::demos::common::wide(
                Md3Image::new(ImageSource::Texture(texture))
                    .with_size((WIDTH * ZOOM) as f32, (HEIGHT * ZOOM) as f32)
                    .with_alt(tr("Converted synthetic YUV frame")),
            ),
        ));
        request(ChromaSiting::Left, texture, Some(status));
        col.add_child(section(
            tr("The three side by side"),
            tr("Center, Left and TopLeft of the same frame, at half size."),
            comparison(),
        ));
    }
    col.add_child(Md3Text::from_signal(status));
    let low = reference(60, 100);
    let high = reference(230, 100);
    col.add_child(Md3Text::new(if is_pt() {
        format!(
            "Referência na CPU: U=60 → {low:?}, U=230 → {high:?}. Com Left a coluna 8 já é a cor \
             nova inteira; com Center ela fica a 3/4 do caminho."
        )
    } else {
        format!(
            "CPU reference: U=60 → {low:?}, U=230 → {high:?}. With Left, column 8 is already the \
             whole new color; with Center it is 3/4 of the way."
        )
    }));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn page_lays_out_and_paints_in_a_host() -> Result<(), String> {
        let root = crate::GalleryApp::new().with_initial_page("video_yuv")?;
        let mut app = WinitApp::new("yuv", 1280, 800).with_root(root);
        let mut now = Instant::now();
        for _ in 0..5 {
            now += Duration::from_millis(16);
            app.step_frame_with_now(now);
            assert!(app.build_main_scene(1280, 800));
        }
        Ok(())
    }

    #[test]
    fn synthetic_frame_has_the_i420_size_and_edges() {
        let data = synthetic_i420();
        let (w, h) = (WIDTH as usize, HEIGHT as usize);
        assert_eq!(data.len(), w * h * 3 / 2);
        let u = &data[w * h..w * h + w * h / 4];
        assert_eq!((u[3], u[4]), (60, 230));
        let v = &data[w * h + w * h / 4..];
        assert_eq!((v[w / 2], v[w]), (100, 220));
    }

    #[test]
    fn magnify_turns_each_pixel_into_a_block() {
        let mut px = vec![0u8; (WIDTH * HEIGHT * 4) as usize];
        px[4..8].copy_from_slice(&[9, 8, 7, 255]);
        let big = magnify(&px);
        assert_eq!(big.len(), (WIDTH * ZOOM * HEIGHT * ZOOM * 4) as usize);
        let at = |x: u32, y: u32| {
            let i = ((y * WIDTH * ZOOM + x) * 4) as usize;
            [big[i], big[i + 1], big[i + 2]]
        };
        assert_eq!(at(ZOOM, 0), [9, 8, 7]);
        assert_eq!(at(2 * ZOOM - 1, ZOOM - 1), [9, 8, 7]);
        assert_eq!(at(0, 0), [0, 0, 0]);
    }
}
