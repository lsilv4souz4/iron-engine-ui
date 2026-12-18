//! "Color from image" page. Pick a sample image (or open a PNG/BMP); the
//! gallery shrinks the image to at most 128 px on a side and calls
//! `iron_engine_ui::design::color::quantizer::extract_seed_colors_scored`
//! (Material's `sourceColorFromImage`: Celebi + Score). The candidate colors
//! appear in order; "Apply" uses the chosen one as the seed of the gallery's
//! dynamic theme (`MainContext::set_seed_variant`).
//!
//! Only the public API is used. The extraction runs once per chosen image;
//! at rest the page does not tick.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::core::conductor::current_main_handle;
use iron_engine_ui::core::file_drop::{DroppedFile, FileDropBatch};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::design::color::quantizer::extract_seed_colors_scored;
use iron_engine_ui::design::color::{Argb, Variant};
use iron_engine_ui::design::tokens::shape::ShapeCorner;
use iron_engine_ui::image::{decode, detect_format, encode_bmp, DecodeLimits, ImageFormat};
use iron_engine_ui::prelude::{Owner, Signal, TypeRole};
use iron_engine_ui::services::{FileDialogOptions, FileDialogService, FileFilter};
use iron_engine_ui::widgets::{
    ButtonVariant, DynamicView, FileDropTarget, Fit, ImageSource, Md3Button, Md3FileDropZone,
    Md3Image, Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment, StateObserver,
};

const PHOTO_BMP: &[u8] = include_bytes!("../../../assets/images/photo.bmp");
const BADGE_BMP: &[u8] = include_bytes!("../../../assets/images/badge.bmp");

/// Longest side of the shrunk image that goes to the extraction.
pub const MAX_SIDE: u32 = 128;
/// How many candidate colors the page asks for.
pub const CANDIDATES: usize = 4;
/// Default seed of the gallery (Material `#6750A4`).
const DEFAULT_SEED: Argb = Argb(0xFF67_50A4);
/// Size of the generated images.
const GEN: (u32, u32) = (160, 100);

/// Labels of the sample images, in selector order.
pub const SAMPLES: [&str; 5] = ["Landscape", "Badge", "Sunset", "Forest", "Ocean"];

/// Image ready to show and extract from: RGBA8, not premultiplied.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn decoded(bytes: &[u8]) -> Result<Picture, String> {
    let image = decode(bytes, &DecodeLimits::default()).map_err(|e| format!("{e:?}"))?;
    Ok(Picture {
        width: image.width,
        height: image.height,
        rgba: image.pixels,
    })
}

/// Draws a `GEN` image pixel by pixel.
fn generate(f: impl Fn(f32, f32) -> [u8; 3]) -> Picture {
    let (w, h) = GEN;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = f(x as f32 / w as f32, y as f32 / h as f32);
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
    }
    Picture {
        width: w,
        height: h,
        rgba,
    }
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (a[i] + (b[i] - a[i]) * t).round().clamp(0.0, 255.0) as u8)
}

/// Sample image `index` (see [`SAMPLES`]); the last three are generated.
pub fn sample(index: usize) -> Result<Picture, String> {
    match index {
        0 => decoded(PHOTO_BMP),
        1 => decoded(BADGE_BMP),
        2 => Ok(generate(|x, y| {
            // Orange to purple sky, yellow sun and dark sea.
            let (dx, dy) = (x - 0.62, (y - 0.55) * 0.62);
            if dx * dx + dy * dy < 0.012 {
                [255, 214, 92]
            } else if y > 0.7 {
                mix([60.0, 30.0, 70.0], [20.0, 10.0, 40.0], (y - 0.7) / 0.3)
            } else {
                mix([255.0, 140.0, 60.0], [110.0, 50.0, 140.0], 1.0 - y / 0.7)
            }
        })),
        3 => Ok(generate(|x, y| {
            // Green canopies, brown trunks and dark ground.
            let trunk = ((x * 9.0).fract() - 0.5).abs() < 0.06 && y > 0.45;
            if trunk {
                [96, 62, 36]
            } else if y > 0.85 {
                [44, 58, 30]
            } else {
                let wave = ((x * 23.0).sin() * (y * 17.0).cos() + 1.0) * 0.5;
                mix([30.0, 90.0, 40.0], [90.0, 160.0, 70.0], wave)
            }
        })),
        _ => Ok(generate(|x, y| {
            // Light sky, blue gradient sea and a strip of sand.
            if y < 0.3 {
                mix([200.0, 230.0, 250.0], [120.0, 190.0, 240.0], y / 0.3)
            } else if y > 0.82 - 0.05 * (x * 6.0).sin() {
                [230, 205, 150]
            } else {
                mix([20.0, 120.0, 190.0], [0.0, 50.0, 110.0], (y - 0.3) / 0.5)
            }
        })),
    }
}

/// Shrinks the image to at most [`MAX_SIDE`] px on a side (average per block)
/// and returns the `0xAARRGGBB` pixels the extraction receives. Blocks with
/// any transparent pixel come out with alpha < 255 and the extraction skips
/// them.
pub fn downscale(picture: &Picture) -> Vec<u32> {
    let (w, h) = (picture.width.max(1), picture.height.max(1));
    let factor = w.max(h).div_ceil(MAX_SIDE).max(1);
    let (ow, oh) = (w.div_ceil(factor), h.div_ceil(factor));
    let mut out = Vec::with_capacity((ow * oh) as usize);
    for by in 0..oh {
        for bx in 0..ow {
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for y in by * factor..((by + 1) * factor).min(h) {
                for x in bx * factor..((bx + 1) * factor).min(w) {
                    let i = ((y * w + x) * 4) as usize;
                    if let Some(px) = picture.rgba.get(i..i + 4) {
                        for (s, v) in sum.iter_mut().zip(px) {
                            *s += u32::from(*v);
                        }
                        n += 1;
                    }
                }
            }
            if n > 0 {
                let [r, g, b, a] = sum.map(|s| (s + n / 2) / n);
                out.push(a << 24 | r << 16 | g << 8 | b);
            }
        }
    }
    out
}

/// Candidate colors of the image (the first is the main seed).
#[cfg(test)]
pub fn candidates(picture: &Picture) -> Vec<Argb> {
    extract_seed_colors_scored(&downscale(picture), CANDIDATES)
}

/// Asks the app to change the theme seed (Tonal spot variant).
fn apply(seed: Argb) {
    if let Some(handle) = current_main_handle() {
        let _ = handle.post(move |ctx| {
            ctx.set_seed_variant(seed, Variant::TonalSpot);
        });
    }
}

/// Message of "Open image…" in the web build.
#[cfg(target_arch = "wasm32")]
const WEB_UNSUPPORTED: &str =
    "on the web the picker does not hand over the file contents: drag a PNG or BMP image onto this page";

/// Opened file: name and bytes (or the error).
type Opened = Result<(String, Vec<u8>), String>;

/// File dropped on the page: on the web it comes with the bytes; on desktop the path is read.
fn opened_from_drop(file: &DroppedFile) -> Opened {
    match &file.bytes {
        Some(bytes) => Ok((file.name.clone(), bytes.to_vec())),
        None => std::fs::read(&file.path)
            .map(|bytes| (file.name.clone(), bytes))
            .map_err(|e| e.to_string()),
    }
}

/// Page state: the chosen image and the last one opened from disk.
#[derive(Clone, Copy)]
struct State {
    /// Index into [`SAMPLES`]; `SAMPLES.len()` = opened file.
    choice: Signal<usize>,
    /// The opened file is on show (no sample marked).
    showing_file: Signal<bool>,
    /// Changes with every file that arrives, to rebuild the view.
    opened_rev: Signal<u64>,
    /// Last applied seed (`0xAARRGGBB`), to mark the button.
    applied: Signal<u32>,
}

pub const PAGE: Page = Page::new(
    "color-from-image",
    build_color_from_image_page,
    GallerySection::Foundations,
    "Color and theme",
    "Color from image",
    "Material candidate colors extracted from an image, applicable as the gallery theme.",
    "let pixels = downscale_to_128px(&image); // 0xAARRGGBB\nlet colors = extract_seed_colors_scored(&pixels, 4);\nctx.set_seed_variant(colors[0], Variant::TonalSpot);",
);

pub fn build_color_from_image_page() -> Box<dyn Widget> {
    build_with(FileDialogService::new())
}

/// The page with the given dialog service (mocked in the tests).
pub fn build_with(dialogs: FileDialogService) -> Box<dyn Widget> {
    let owner = Owner::new();
    let state = owner.run(|| State {
        choice: Signal::new(0),
        showing_file: Signal::new(false),
        opened_rev: Signal::new(0),
        applied: Signal::new(0),
    });
    let opened: Rc<RefCell<Option<Opened>>> = Rc::default();
    let inbox: Arc<Mutex<Option<Opened>>> = Arc::default();

    let mut col = page();
    col.add_child(
        Label::new(tr(
            "The image is shrunk to at most 128 px on a side before the extraction (as Android does), and the extraction uses Material's method (Celebi + Score). Tap a color to apply it to the gallery theme.",
        ))
        .with_role(TypeRole::BodyMedium),
    );

    let mut pick = wrap_row(12.0);
    // While a file is on show no sample is marked, so tapping any of them
    // (including the one marked before) goes back to it.
    pick.add_child(DynamicView::new(
        move || state.showing_file.try_get().unwrap_or(false),
        move |&showing: &bool| {
            let choice = iron_engine_ui::prelude::untrack(|| state.choice.try_get()).unwrap_or(0);
            let selected: Vec<usize> = if showing { Vec::new() } else { vec![choice] };
            Md3SegmentedButton::new(
                tr("Sample image"),
                SAMPLES
                    .iter()
                    .map(|label| SegmentedButtonSegment::new(tr(label)))
                    .collect(),
                SegmentedButtonMode::Single,
            )
            .map(|group| {
                Box::new(
                    group
                        .with_selected_indices(selected)
                        .with_on_change(move |indices| {
                            if let Some(index) = indices.first() {
                                state.choice.set(*index);
                                state.showing_file.set(false);
                            }
                        }),
                ) as Box<dyn Widget>
            })
            .into_iter()
            .collect()
        },
    ));
    let dialogs = Rc::new(dialogs);
    let sender = inbox.clone();
    pick.add_child(
        Md3Button::new(tr("Open image…"), ButtonVariant::Filled).with_on_click(move || {
            let remote = current_main_handle()
                .map(|h| (state.opened_rev.remote(&h), state.showing_file.remote(&h)));
            let reply = sender.clone();
            let options = FileDialogOptions::new(tr("Open image"))
                .with_filter(FileFilter::new(tr("PNG or BMP images"), ["*.png", "*.bmp"]));
            // On the web the dialog only hands over the file name, not the
            // bytes (the service contract is about paths): warn instead of opening.
            #[cfg(target_arch = "wasm32")]
            let started: Result<(), String> = {
                let _ = (&dialogs, options, remote, reply);
                Err(tr(WEB_UNSUPPORTED).to_owned())
            };
            #[cfg(not(target_arch = "wasm32"))]
            let started = dialogs.pick_file_async(options, move |result| {
                let message = match result {
                    Ok(Some(path)) => Some(
                        std::fs::read(&path)
                            .map(|bytes| {
                                let name = path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                (name, bytes)
                            })
                            .map_err(|e| e.to_string()),
                    ),
                    Ok(None) => None,
                    Err(error) => Some(Err(error.to_string())),
                };
                let arrived = message.is_some();
                if let (Some(message), Ok(mut slot)) = (message, reply.lock()) {
                    *slot = Some(message);
                }
                if let (true, Some((rev, showing))) = (arrived, remote) {
                    let _ = rev.update(|n| *n += 1);
                    let _ = showing.set(true);
                }
            });
            if let Err(error) = started {
                if let Ok(mut slot) = sender.lock() {
                    *slot = Some(Err(error.to_string()));
                }
            }
            // Mocked dialog (tests) or error: the result has already arrived.
            if sender.lock().is_ok_and(|s| s.is_some()) {
                state.opened_rev.update(|n| *n += 1);
                state.showing_file.set(true);
            }
        }),
    );
    pick.add_child(
        Md3Button::new(tr("Default theme"), ButtonVariant::Outlined).with_on_click(move || {
            state.applied.set(DEFAULT_SEED.0);
            apply(DEFAULT_SEED);
        }),
    );
    let mut drop = FlexContainer::col();
    drop.style.gap_row = CssValue::Dp(8.0);
    drop.add_child(pick);
    // The zone and the page take a dropped image the same way: the first
    // file becomes the shown image.
    let take_drop: Rc<dyn Fn(&FileDropBatch)> = {
        let dropped = inbox.clone();
        Rc::new(move |batch: &FileDropBatch| {
            let Some(file) = batch.files.first() else {
                return;
            };
            if let Ok(mut slot) = dropped.lock() {
                *slot = Some(opened_from_drop(file));
            }
            state.opened_rev.update(|n| *n += 1);
            state.showing_file.set(true);
        })
    };
    drop.add_child(
        Md3FileDropZone::default()
            .with_file_extensions(["png", "bmp"])
            .with_on_drop({
                let take_drop = take_drop.clone();
                move |batch, _info| take_drop(batch)
            }),
    );
    drop.add_child(
        Label::new(tr("Or drag a PNG or BMP image anywhere on the page."))
            .with_role(TypeRole::BodySmall),
    );
    col.add_child(section(tr("Image"), "", drop));

    let view = DynamicView::new(
        move || {
            (
                state.choice.try_get().unwrap_or(0),
                state.showing_file.try_get().unwrap_or(false),
                state.opened_rev.try_get().unwrap_or(0),
                state.applied.try_get().unwrap_or(0),
            )
        },
        move |&(choice, showing, _, _): &(usize, bool, u64, u32)| {
            // A new file arrived: it becomes the shown image until the user
            // picks a sample image.
            if let Some(message) = inbox.lock().ok().and_then(|mut s| s.take()) {
                *opened.borrow_mut() = Some(message);
            }
            let use_file = showing && opened.borrow().is_some();
            vec![preview(
                state,
                if use_file { None } else { Some(choice) },
                &opened,
            )]
        },
    );
    col.add_child(section(tr("Candidate colors"), "", view));

    // Dropping an image anywhere on the page does the same as opening it
    // (the first one, if several arrive).
    let target = FileDropTarget::new(col)
        .with_layout_style(FlexDivStyle::col().with_width(CssValue::Percent(100.0)))
        .with_file_extensions(["png", "bmp"])
        .with_on_drop(move |batch, _info| take_drop(batch));

    Box::new(StateObserver::new(target, move |_| {
        let _owned = &owner;
    }))
}

/// Image, candidate colors and apply buttons.
fn preview(
    state: State,
    sample_index: Option<usize>,
    opened: &RefCell<Option<Opened>>,
) -> Box<dyn Widget> {
    let mut row = wrap_row(24.0);
    let (title, source, picture) = match sample_index {
        Some(index) => {
            let title = tr(SAMPLES.get(index).copied().unwrap_or("Sample")).to_owned();
            match sample(index) {
                Ok(p) => (
                    title,
                    ImageSource::bmp(encode_bmp(p.width, p.height, &p.rgba, false)),
                    Ok(p),
                ),
                Err(e) => (
                    title,
                    ImageSource::bmp(encode_bmp(1, 1, &[0, 0, 0, 255], false)),
                    Err(e),
                ),
            }
        }
        None => match opened.borrow().as_ref() {
            Some(Ok((name, bytes))) => {
                let source = match detect_format(bytes) {
                    Some(ImageFormat::Png) => ImageSource::png(bytes.clone()),
                    _ => ImageSource::bmp(bytes.clone()),
                };
                (name.clone(), source, decoded(bytes))
            }
            Some(Err(e)) => (
                tr("File").to_owned(),
                ImageSource::bmp(encode_bmp(1, 1, &[0, 0, 0, 255], false)),
                Err(e.clone()),
            ),
            None => (
                tr("File").to_owned(),
                ImageSource::bmp(encode_bmp(1, 1, &[0, 0, 0, 255], false)),
                Err(tr("no file").to_owned()),
            ),
        },
    };
    let mut image = FlexContainer::col();
    image.style.gap_row = CssValue::Dp(4.0);
    image.add_child(
        Md3Image::new(source)
            .with_size(240.0, 150.0)
            .with_fit(Fit::Cover)
            .with_shape(ShapeCorner::Medium)
            .with_alt(title.clone()),
    );
    image.add_child(Label::new(title).with_role(TypeRole::BodyMedium));
    row.add_child(image);

    let mut list = FlexContainer::col();
    list.style.gap_row = CssValue::Dp(8.0);
    match picture {
        Ok(picture) => {
            let reduced = downscale(&picture);
            list.add_child(
                Label::new(if is_pt() {
                    format!(
                        "{} × {} px → {} pixels analisados",
                        picture.width,
                        picture.height,
                        reduced.len()
                    )
                } else {
                    format!(
                        "{} × {} px → {} pixels analyzed",
                        picture.width,
                        picture.height,
                        reduced.len()
                    )
                })
                .with_role(TypeRole::BodySmall),
            );
            for (rank, color) in extract_seed_colors_scored(&reduced, CANDIDATES)
                .into_iter()
                .enumerate()
            {
                list.add_child(candidate_row(state, rank, color));
            }
        }
        Err(error) => list.add_child(Label::new(if is_pt() {
            format!("Não foi possível ler a imagem: {error}")
        } else {
            format!("The image could not be read: {error}")
        })),
    }
    row.add_child(list);
    Box::new(row)
}

/// Color swatch, hex and "Apply" button (filled for the color already applied).
fn candidate_row(state: State, rank: usize, color: Argb) -> FlexContainer {
    let mut row = FlexContainer::row();
    row.style = row
        .style
        .with_gap(12.0)
        .with_align_items(iron_engine_ui::layout::AlignItems::Center);
    row.add_child(
        Label::new("■■■■")
            .with_color(color)
            .with_role(TypeRole::HeadlineSmall),
    );
    let name = if rank == 0 {
        if is_pt() {
            format!("{} (principal)", color.to_hex())
        } else {
            format!("{} (main)", color.to_hex())
        }
    } else {
        color.to_hex()
    };
    row.add_child(Label::new(name).with_role(TypeRole::BodyLarge));
    let applied = iron_engine_ui::prelude::untrack(|| state.applied.try_get()).unwrap_or(0);
    let variant = if applied == color.0 {
        ButtonVariant::Filled
    } else {
        ButtonVariant::Tonal
    };
    row.add_child(
        Md3Button::new(
            if is_pt() {
                format!("Aplicar {}", color.to_hex())
            } else {
                format!("Apply {}", color.to_hex())
            },
            variant,
        )
        .with_on_click(move || {
            state.applied.set(color.0);
            apply(color);
        }),
    );
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::services::MockDialogResponse;

    #[test]
    fn every_sample_decodes_and_gives_candidates() -> Result<(), String> {
        for index in 0..SAMPLES.len() {
            let picture = sample(index)?;
            let reduced = downscale(&picture);
            assert!(!reduced.is_empty());
            let colors = candidates(&picture);
            assert!(!colors.is_empty() && colors.len() <= CANDIDATES, "{index}");
        }
        Ok(())
    }

    #[test]
    fn downscale_caps_the_side_and_averages_blocks() {
        let big = Picture {
            width: 512,
            height: 256,
            rgba: [10u8, 20, 30, 255].repeat(512 * 256),
        };
        let px = downscale(&big);
        assert_eq!(px.len(), 128 * 64);
        assert!(px.iter().all(|&p| p == 0xFF0A_141E));
        // Small: no reduction.
        let small = Picture {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
        };
        assert_eq!(downscale(&small), vec![0xFFFF_0000, 0xFF00_00FF]);
    }

    #[test]
    fn generated_samples_lead_with_their_dominant_hue() -> Result<(), String> {
        // Forest is green; ocean is blue (dominant channel of the main seed).
        let channel = |c: Argb| {
            let [r, g, b] = [(c.0 >> 16) & 0xFF, (c.0 >> 8) & 0xFF, c.0 & 0xFF];
            if g >= r && g >= b {
                'g'
            } else if b >= r {
                'b'
            } else {
                'r'
            }
        };
        let forest = candidates(&sample(3)?);
        let ocean = candidates(&sample(4)?);
        assert_eq!(forest.first().map(|c| channel(*c)), Some('g'));
        assert_eq!(ocean.first().map(|c| channel(*c)), Some('b'));
        Ok(())
    }

    #[test]
    fn opened_from_drop_uses_web_bytes_or_reads_the_path() -> Result<(), String> {
        let web = DroppedFile {
            path: "web-drop://1/badge.bmp".into(),
            name: "badge.bmp".into(),
            bytes: Some(Arc::from(BADGE_BMP)),
        };
        assert_eq!(
            opened_from_drop(&web),
            Ok(("badge.bmp".to_owned(), BADGE_BMP.to_vec()))
        );
        let missing = DroppedFile {
            path: std::env::temp_dir().join("iron-color-from-image-missing.bmp"),
            name: "x.bmp".into(),
            bytes: None,
        };
        assert!(opened_from_drop(&missing).is_err());
        Ok(())
    }

    #[test]
    fn dropping_an_image_with_bytes_replaces_the_candidates() -> Result<(), String> {
        use iron_engine_ui::core::coords::LogicalPoint;
        use iron_engine_ui::core::drag_drop::{end_host_drag, set_host_drag_data, start_host_drag};
        use iron_engine_ui::core::file_drop::{stash_web_file, FileDropBatch, FileDropBatcher};
        use iron_engine_ui::core::interaction::InteractionManager;
        let hexes = |frame: &Frame| -> Vec<String> {
            frame
                .text
                .iter()
                .filter(|t| t.text.starts_with("Apply #"))
                .map(|t| t.text.to_string())
                .collect()
        };
        let mut root = build_with(FileDialogService::new_mocked(MockDialogResponse::Canceled));
        let mut frame = Frame::default();
        frame.draw(&mut root);
        let before = hexes(&frame);
        let target =
            crate::demos::common::test_frame::find_id::<Md3FileDropZone>(root.as_ref(), |_| true)
                .ok_or("drop zone")?;
        let zone = frame.boxes.get(&target).copied().ok_or("drop zone box")?;
        let at = LogicalPoint::new(zone.x + 10.0, zone.y + 10.0);
        let path = "web-drop://7/badge.bmp";
        stash_web_file(path, Arc::from(BADGE_BMP));
        // The host's session for the files: over the zone, then the drop.
        let mut manager = InteractionManager::new();
        assert!(start_host_drag(at, FileDropBatch::default().drag_start()));
        manager.drag_over(at, &frame.hits, &mut root, &frame.boxes);
        let mut files = FileDropBatcher::default();
        files.push(path, at);
        assert!(set_host_drag_data(
            files.take().unwrap_or_default().drag_data()
        ));
        manager.drag_drop_at(at, &frame.hits, &mut root, &frame.boxes);
        assert!(end_host_drag());
        let _ = root.tick(1.0 / 60.0);
        let mut frame = Frame::default();
        frame.draw(&mut root);
        let texts: Vec<_> = frame.text.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.contains(&"badge.bmp"), "{texts:?}");
        let after = hexes(&frame);
        assert!(!after.is_empty() && after != before, "{before:?} {after:?}");
        Ok(())
    }

    #[test]
    fn page_shows_candidates_and_an_opened_file_replaces_the_sample() -> Result<(), String> {
        let dir =
            std::env::temp_dir().join(format!("iron-color-from-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("badge.bmp");
        std::fs::write(&path, BADGE_BMP).map_err(|e| e.to_string())?;
        let mut root = build_with(FileDialogService::new_mocked(MockDialogResponse::Selected(
            path.clone(),
        )));
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text.contains("(main)")));
        assert!(frame.text.iter().any(|t| t.text == "Landscape"));
        let id = button_id(root.as_ref(), "Open image…").ok_or("open button")?;
        let mut manager = InteractionManager::new();
        frame.click_id(&mut root, &mut manager, id);
        let mut frame = Frame::default();
        frame.draw(&mut root);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            frame.text.iter().any(|t| t.text == "badge.bmp"),
            "{:?}",
            frame.text.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
        assert!(frame.text.iter().any(|t| t.text.contains("(main)")));
        // Tapping the sample that was marked before the file goes back to it.
        let group =
            crate::demos::common::test_frame::find_id::<Md3SegmentedButton>(root.as_ref(), |_| {
                true
            })
            .ok_or("selector")?;
        frame.click_id(&mut root, &mut manager, group);
        let mut frame = Frame::default();
        frame.draw(&mut root);
        let texts: Vec<_> = frame.text.iter().map(|t| t.text.as_str()).collect();
        assert!(
            !texts.contains(&"badge.bmp")
                && texts.iter().filter(|t| **t == "Landscape").count() >= 2,
            "{texts:?}"
        );
        Ok(())
    }
}
