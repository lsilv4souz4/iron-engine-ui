//! `Md3Image` over the external texture. Fit and shape become a
//! `PaintCommand::ExternalTexture`; `alt` gives the `Image` role and the
//! decorative image has no node; the preview responds to the keyboard (+, -, 0,
//! 1, F, arrows, Esc), to the wheel and to clicks; each content is decoded once
//! and shares one texture; off screen nothing is decoded or sent;
//! the matrix settles with no frames at rest.
#![cfg(feature = "image-png")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::support;
use crate::support::image::serial;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::image::{
    decode_cache_stats, encode_bmp, encode_png_rgba, image_widgets, ImageShown,
};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::{PaintCommand, TextureHandle};
use iron_engine_ui::widgets::{fit_rect, shared_image_textures, PreviewMode};
use md3_design::tokens::shape::ShapeCorner;

const WIDTH: f32 = 400.0;

fn rgba(w: u32, h: u32, seed: u8) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| [(i as u8).wrapping_add(seed), seed, (i / w) as u8, 255])
        .collect()
}

fn png(w: u32, h: u32, seed: u8) -> Vec<u8> {
    encode_png_rgba(w, h, &rgba(w, h, seed)).unwrap()
}

/// Waits for a background decode started by a visible paint (PNG/BMP decode
/// on the compute executor) and adopts it.
fn settle(img: &Md3Image, rect: LayoutRect) {
    let theme = ThemeManager::default();
    for _ in 0..5000 {
        if !img.is_decoding() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        img.render(rect, rect, &theme, &mut Vec::new());
    }
}

/// Ordered paint of the widget's base layer (render + ordered_paint), after
/// the background decode the first visible paint started has finished.
fn scene(img: &Md3Image, rect: LayoutRect, clip: LayoutRect) -> Vec<PaintCommand> {
    let theme = ThemeManager::default();
    if !rect.intersect(clip).is_empty() {
        img.render(rect, clip, &theme, &mut Vec::new());
        settle(img, rect);
    }
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    img.render(rect, clip, &theme, &mut prims);
    img.render_text(rect, clip, &theme, &mut text);
    let mut out = Vec::new();
    img.ordered_paint(rect, clip, &theme, &prims, &text, false, &mut out);
    out
}

fn overlay(img: &Md3Image, viewport: LayoutRect) -> Vec<PaintCommand> {
    let theme = ThemeManager::default();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    img.render_overlay(viewport, viewport, &theme, &mut prims);
    img.render_overlay_text(viewport, viewport, &theme, &mut text);
    let mut out = Vec::new();
    img.ordered_paint(viewport, viewport, &theme, &prims, &text, true, &mut out);
    out
}

fn textures(commands: &[PaintCommand]) -> Vec<&PaintCommand> {
    commands
        .iter()
        .filter(|c| matches!(c, PaintCommand::ExternalTexture { .. }))
        .collect()
}

#[test]
fn fit_modes_place_the_image_like_object_fit() {
    let _serial = serial();
    let b = LayoutRect::new(0.0, 0.0, 200.0, 100.0);
    // 100x100 image.
    assert_eq!(
        fit_rect(Fit::Contain, b, 100.0, 100.0),
        LayoutRect::new(50.0, 0.0, 100.0, 100.0)
    );
    assert_eq!(
        fit_rect(Fit::Cover, b, 100.0, 100.0),
        LayoutRect::new(0.0, -50.0, 200.0, 200.0)
    );
    assert_eq!(fit_rect(Fit::Fill, b, 100.0, 100.0), b);
    assert_eq!(
        fit_rect(Fit::None, b, 40.0, 20.0),
        LayoutRect::new(80.0, 40.0, 40.0, 20.0)
    );
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "written for the native load path, where the paint starts the decode; on wasm32 the load runs in tick"
)]
fn paints_an_external_texture_clipped_to_the_shape() -> Result<(), String> {
    let _serial = serial();
    let mut img = Md3Image::new(ImageSource::png(png(40, 20, 1)))
        .with_size(120.0, 120.0)
        .with_fit(Fit::Contain)
        .with_shape(ShapeCorner::Full)
        .with_alt("Paisagem");
    let r = std_layout(&mut img, WIDTH)?;
    assert_eq!((r.width, r.height), (120.0, 120.0));
    let commands = scene(&img, r, r);
    let drawn = textures(&commands);
    assert_eq!(drawn.len(), 1);
    let PaintCommand::ExternalTexture {
        rect, shape, radii, ..
    } = drawn[0]
    else {
        return Err("expected an external texture".into());
    };
    assert_eq!(*shape, r);
    assert_eq!(*radii, [60.0; 4], "Full = half of the box");
    assert_eq!(rect.width, 120.0);
    assert_eq!(rect.height, 60.0, "contain keeps 2:1");
    assert!(img.texture().is_some());
    Ok(())
}

#[test]
fn intrinsic_size_comes_from_the_header() -> Result<(), String> {
    let _serial = serial();
    let mut a = Md3Image::new(ImageSource::png(png(33, 17, 2)));
    let r = std_layout(&mut a, WIDTH)?;
    assert_eq!((r.width, r.height), (33.0, 17.0));
    let mut b = Md3Image::new(ImageSource::bmp(encode_bmp(21, 9, &rgba(21, 9, 0), false)));
    let r = std_layout(&mut b, WIDTH)?;
    assert_eq!((r.width, r.height), (21.0, 9.0));
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "written for the native load path, where the paint starts the decode; on wasm32 the load runs in tick"
)]
fn offscreen_images_neither_decode_nor_upload() -> Result<(), String> {
    let _serial = serial();
    let bytes = png(16, 16, 77);
    let decodes = decode_cache_stats().decodes;
    let mut img = Md3Image::new(ImageSource::png(bytes)).with_alt("x");
    let r = std_layout(&mut img, WIDTH)?;
    let outside = LayoutRect::new(0.0, 1000.0, 400.0, 300.0);
    let commands = scene(&img, r, outside);
    assert!(
        textures(&commands).is_empty(),
        "no texture command offscreen"
    );
    assert!(img.texture().is_none(), "no texture created offscreen");
    assert_eq!(decode_cache_stats().decodes, decodes, "nothing decoded");
    // Scrolled into view: decoded once, drawn.
    let commands = scene(&img, r, r);
    assert_eq!(textures(&commands).len(), 1);
    assert_eq!(decode_cache_stats().decodes, decodes + 1);
    // Out of view again: no command (the renderer never uploads it).
    assert!(textures(&scene(&img, r, outside)).is_empty());
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "written for the native load path, where the paint starts the decode; on wasm32 the load runs in tick"
)]
fn same_content_decodes_once_and_shares_one_texture() -> Result<(), String> {
    let _serial = serial();
    let bytes = png(12, 12, 200);
    let decodes = decode_cache_stats().decodes;
    let live = shared_image_textures();
    let mut a = Md3Image::new(ImageSource::png(bytes.clone()));
    let mut b = Md3Image::new(ImageSource::png(bytes));
    let ra = std_layout(&mut a, WIDTH)?;
    let rb = std_layout(&mut b, WIDTH)?;
    scene(&a, ra, ra);
    scene(&b, rb, rb);
    assert_eq!(decode_cache_stats().decodes, decodes + 1, "one decode");
    assert_eq!(a.texture(), b.texture(), "one texture for both");
    assert_eq!(shared_image_textures(), live + 1);
    let texture = a.texture().unwrap();
    drop(a);
    assert!(texture.is_live(), "still used by b");
    drop(b);
    assert!(!texture.is_live(), "released with the last user");
    assert_eq!(shared_image_textures(), live);
    Ok(())
}

#[test]
fn application_textures_are_drawn_with_their_generation_and_never_released() -> Result<(), String> {
    let _serial = serial();
    let texture = TextureHandle::create(4, 4, vec![255; 64]).map_err(|e| e.to_string())?;
    let mut img = Md3Image::new(ImageSource::Texture(texture)).with_size(64.0, 64.0);
    let r = std_layout(&mut img, WIDTH)?;
    let generation = |c: &[PaintCommand]| match textures(c).first() {
        Some(PaintCommand::ExternalTexture { generation, .. }) => *generation,
        _ => 0,
    };
    let first = generation(&scene(&img, r, r));
    texture.write(|px| px.fill(7)).map_err(|e| e.to_string())?;
    assert_eq!(generation(&scene(&img, r, r)), first + 1);
    drop(img);
    assert!(texture.is_live(), "the widget does not own an app texture");
    texture.release();
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "written for the native load path, where the paint starts the decode; on wasm32 the load runs in tick"
)]
fn bad_data_shows_a_placeholder_and_reports_the_error() -> Result<(), String> {
    let _serial = serial();
    let mut bytes = png(8, 8, 3);
    let n = bytes.len();
    bytes[n - 20] ^= 0xff; // corrupt IDAT → CRC error
    let mut img = Md3Image::new(ImageSource::png(bytes))
        .with_size(50.0, 50.0)
        .with_alt("Broken");
    let r = std_layout(&mut img, WIDTH)?;
    scene(&img, r, r);
    let (prims, _) = paint(&img, r);
    assert_eq!(prims.len(), 1, "placeholder surface");
    assert!(img.error().is_some());
    let q = A11yQuery::of_widget(&img, r);
    let node = q.by_label("Broken").ok_or("no node")?;
    assert!(node
        .description
        .as_deref()
        .is_some_and(|d| d.contains("unavailable")));
    Ok(())
}

#[test]
fn alt_gives_the_image_role_and_decorative_has_no_node() -> Result<(), String> {
    let _serial = serial();
    let mut img = Md3Image::new(ImageSource::rgba(2, 2, rgba(2, 2, 0)))
        .with_size(20.0, 20.0)
        .with_alt("Logotipo");
    let r = std_layout(&mut img, WIDTH)?;
    let q = A11yQuery::of_widget(&img, r);
    let images = q.by_role(AccessibilityRole::Image);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].label.as_deref(), Some("Logotipo"));
    q.assert_tree_valid()?;
    assert!(!img.is_focusable(), "no preview: not a tab stop");

    let mut deco = Md3Image::new(ImageSource::rgba(2, 2, rgba(2, 2, 0)))
        .with_size(20.0, 20.0)
        .decorative()
        .with_preview(true);
    let r = std_layout(&mut deco, WIDTH)?;
    assert!(deco.accessibility_node(r).is_none(), "decorative: no node");
    assert!(!deco.is_focusable(), "decorative: never focused");
    Ok(())
}

fn previewable() -> Result<(Md3Image, LayoutRect), String> {
    let mut img = Md3Image::new(ImageSource::png(png(200, 100, 9)))
        .with_size(100.0, 50.0)
        .with_alt("Foto")
        .with_preview(true);
    let r = std_layout(&mut img, WIDTH)?;
    scene(&img, r, r);
    Ok((img, r))
}

fn press(img: &mut Md3Image, r: LayoutRect, code: u32) -> EventResponse {
    img.handle_event(&key(code), r)
}

#[test]
fn preview_opens_from_the_keyboard_and_every_key_works() -> Result<(), String> {
    let _serial = serial();
    let (mut img, r) = previewable()?;
    assert!(img.is_focusable());
    let node = img.accessibility_node(r).ok_or("no node")?;
    assert_eq!(node.expanded, Some(false));
    // Layout saw an 800x600 window? `std_layout` uses a 400-wide viewport.
    assert_eq!(press(&mut img, r, ENTER), EventResponse::Consumed);
    assert!(img.is_preview_open());
    let viewport = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    overlay(&img, viewport); // the overlay pass records the window size
                             // Fit: 200x100 in (800-96)x(600-96) → 3.52.
    press(&mut img, r, 48); // '0'
    let (fit, mode) = img.preview_zoom();
    assert_eq!(mode, PreviewMode::Fit);
    assert!((fit - 3.52).abs() < 1e-3, "{fit}");
    press(&mut img, r, 43); // '+'
    assert!((img.preview_zoom().0 - fit * 1.25).abs() < 1e-3);
    assert_eq!(img.preview_zoom().1, PreviewMode::Custom);
    press(&mut img, r, 189); // OEM '-'
    assert!((img.preview_zoom().0 - fit).abs() < 1e-3);
    press(&mut img, r, 49); // '1'
    assert_eq!(img.preview_zoom(), (1.0, PreviewMode::Actual));
    press(&mut img, r, 70); // 'F' toggles back to fit
    assert_eq!(img.preview_zoom().1, PreviewMode::Fit);
    press(&mut img, r, LEFT);
    press(&mut img, r, UP);
    assert_eq!(img.preview_pan(), (48.0, 48.0));
    // Zoom limits.
    for _ in 0..60 {
        press(&mut img, r, 43);
    }
    assert_eq!(img.preview_zoom().0, 32.0);
    // The dialog is announced with its zoom.
    let dialog = img.virtual_accessibility_nodes(r);
    assert_eq!(dialog.len(), 1);
    assert_eq!(dialog[0].role, AccessibilityRole::Dialog);
    assert_eq!(dialog[0].value.as_deref(), Some("Zoom 3200%"));
    // Tab stays trapped; Escape closes.
    assert_eq!(press(&mut img, r, TAB), EventResponse::Consumed);
    let scope = img.keyboard_focus_scope().ok_or("no focus trap")?;
    assert_eq!(scope.members, vec![img.id()]);
    assert_eq!(press(&mut img, r, ESCAPE), EventResponse::Consumed);
    assert!(!img.is_preview_open());
    assert!(img.keyboard_focus_scope().is_none());
    // Space opens too.
    press(&mut img, r, SPACE);
    assert!(img.is_preview_open());
    assert!(img.dismiss_active_modal());
    assert!(!img.is_preview_open());
    Ok(())
}

#[test]
fn preview_wheel_zooms_at_the_cursor_drag_pans_and_click_outside_closes() -> Result<(), String> {
    let _serial = serial();
    let (mut img, r) = previewable()?;
    img.handle_event(&DomEvent::new(DomEventKind::Click), r);
    assert!(img.is_preview_open(), "click opens");
    let v = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    overlay(&img, v);
    press(&mut img, r, 49); // 1:1 → 200x100 centered at (400, 300)
                            // Wheel up at (450, 300): zooms in, the point under the cursor stays.
    let wheel = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -200.0,
        },
        450.0,
        300.0,
    );
    img.handle_event(&wheel, r);
    let (zoom, _) = img.preview_zoom();
    assert!(zoom > 1.2, "{zoom}");
    // Image x of the anchor before: 450 - 300 = 150 px → after it is still at 450.
    let left = 400.0 - 100.0 * zoom + img.preview_pan().0;
    assert!((left + 150.0 * zoom - 450.0).abs() < 1e-2);
    // Drag pans.
    let pan = img.preview_pan();
    img.handle_event(
        &DomEvent::new(DomEventKind::PointerDown {
            x: 400.0,
            y: 300.0,
            button: 0,
        }),
        r,
    );
    assert_eq!(img.active_capture_widget(), Some(img.id()));
    img.handle_event(
        &DomEvent::new(DomEventKind::PointerMove { x: 430.0, y: 310.0 }),
        r,
    );
    img.handle_event(
        &DomEvent::new(DomEventKind::PointerUp {
            x: 430.0,
            y: 310.0,
            button: 0,
        }),
        r,
    );
    let moved = img.preview_pan();
    assert!((moved.0 - pan.0 - 30.0).abs() < 1e-3 && (moved.1 - pan.1 - 10.0).abs() < 1e-3);
    assert_eq!(img.active_capture_widget(), None);
    // Hovering the scrim costs no frame.
    assert_eq!(
        img.handle_event(
            &DomEvent::new(DomEventKind::PointerMove { x: 5.0, y: 5.0 }),
            r
        ),
        EventResponse::Ignored
    );
    // A click on the image keeps it open; on the scrim closes it.
    img.handle_event(&DomEvent::with_coords(DomEventKind::Click, 400.0, 300.0), r);
    assert!(img.is_preview_open());
    img.handle_event(&DomEvent::with_coords(DomEventKind::Click, 5.0, 590.0), r);
    assert!(!img.is_preview_open());
    Ok(())
}

#[test]
fn preview_overlay_draws_scrim_image_and_close_button_in_order() -> Result<(), String> {
    let _serial = serial();
    let (mut img, r) = previewable()?;
    press(&mut img, r, ENTER);
    let v = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let commands = overlay(&img, v);
    let kinds: Vec<&str> = commands
        .iter()
        .map(|c| match c {
            PaintCommand::ExternalTexture { .. } => "texture",
            PaintCommand::Paint { .. } => "paint",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["paint", "texture", "paint"], "scrim, image, button");
    // Closed: no overlay at all.
    press(&mut img, r, ESCAPE);
    assert!(textures(&overlay(&img, v)).is_empty());
    Ok(())
}

#[test]
fn matrix_is_idle_open_or_closed() -> Result<(), String> {
    let _serial = serial();
    for case in matrix() {
        for open in [false, true] {
            let mut img = Md3Image::new(ImageSource::png(png(30, 20, 4)))
                .with_fit(Fit::Cover)
                .with_shape(ShapeCorner::Medium)
                .with_alt("Matriz")
                .with_preview(true);
            let r = layout(&mut img, WIDTH, case.metrics)?;
            scene(&img, r, r);
            if open {
                img.open_preview();
            }
            assert_idle(&mut img, r)
                .map_err(|e| format!("{:?} {} open={open}: {e}", case.density, case.text_scale))?;
        }
    }
    Ok(())
}

// ------------------------------------------- async decode

fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..10_000 {
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    false
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "written for the native load path, where the paint starts the decode; on wasm32 the load runs in tick"
)]
fn first_paint_decodes_off_the_ui_thread_and_wakes_once() -> Result<(), String> {
    use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let _serial = serial();
    let _rt = TestRuntime::new();
    let _host = HeadlessHost::new();
    let bytes = png(1024, 1024, 31);
    let decodes = decode_cache_stats().decodes;
    let (jobs, _) = iron_engine_ui::widgets::image_decode_job_stats();
    let wakes = Arc::new(AtomicUsize::new(0));
    let mut a = Md3Image::new(ImageSource::png(bytes.clone())).with_size(64.0, 64.0);
    let mut b = Md3Image::new(ImageSource::png(bytes)).with_size(64.0, 64.0);
    for img in [&mut a, &mut b] {
        let w = wakes.clone();
        img.set_wakeup_notifier(Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }));
    }
    let r = std_layout(&mut a, WIDTH)?;
    let rb = std_layout(&mut b, WIDTH)?;
    let theme = ThemeManager::default();
    let mut prims = Vec::new();
    a.render(r, r, &theme, &mut prims);
    b.render(rb, rb, &theme, &mut Vec::new());
    // The paint returned before the decode: placeholder, no texture yet.
    assert!(
        a.is_decoding() && b.is_decoding(),
        "decode runs in the background"
    );
    assert_eq!(prims.len(), 1, "placeholder surface while decoding");
    assert!(textures(&scene_raw(&a, r)).is_empty());
    assert!(!a.tick(FRAME), "no ticks while waiting");
    assert!(wait_for(|| wakes.load(Ordering::SeqCst) >= 2), "woken");
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "one wake per widget");
    assert!(a.tick(FRAME) && b.tick(FRAME), "the wake adopts the result");
    assert!(!a.tick(FRAME), "then idle again");
    assert!(a.texture().is_some());
    assert_eq!(a.texture(), b.texture(), "one texture");
    assert_eq!(decode_cache_stats().decodes, decodes + 1, "one decode");
    let (jobs_now, _) = iron_engine_ui::widgets::image_decode_job_stats();
    assert_eq!(jobs_now, jobs + 1, "in-flight dedupe: one job");
    assert_eq!(textures(&scene_raw(&a, r)).len(), 1);
    Ok(())
}

/// Paint without waiting for the decode.
fn scene_raw(img: &Md3Image, rect: LayoutRect) -> Vec<PaintCommand> {
    let theme = ThemeManager::default();
    let (mut prims, text) = (Vec::new(), Vec::new());
    img.render(rect, rect, &theme, &mut prims);
    let mut out = Vec::new();
    img.ordered_paint(rect, rect, &theme, &prims, &text, false, &mut out);
    out
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn dropping_the_widget_unregisters_its_wake() -> Result<(), String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    let _serial = serial();
    let wakes = Arc::new(AtomicUsize::new(0));
    let (jobs, cancelled) = iron_engine_ui::widgets::image_decode_job_stats();
    let mut img = Md3Image::new(ImageSource::png(png(512, 512, 99))).with_size(32.0, 32.0);
    let w = wakes.clone();
    img.set_wakeup_notifier(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    let r = std_layout(&mut img, WIDTH)?;
    img.render(r, r, &ThemeManager::default(), &mut Vec::new());
    drop(img);
    // Either cancelled before starting or finished without anyone to wake.
    assert!(wait_for(|| {
        let (j, c) = iron_engine_ui::widgets::image_decode_job_stats();
        j + c > jobs + cancelled
    }));
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "no wake after drop");
    assert_eq!(shared_image_textures(), 0, "nothing adopted");
    Ok(())
}

/// Paints `img` visibly, stepping it like a host (tick, then paint),
/// until its last paint showed `want`.
fn paint_until(img: &mut Md3Image, r: LayoutRect, want: ImageShown) -> Result<(), String> {
    let theme = ThemeManager::default();
    for _ in 0..5000 {
        img.render(r, r, &theme, &mut Vec::new());
        if shown_now(img) == want {
            return Ok(());
        }
        img.tick(0.016);
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Err(format!("never showed {want:?}"))
}

/// What the widget shows now, read from its paint (placeholder or texture).
fn shown_now(img: &Md3Image) -> ImageShown {
    if img.texture().is_some() {
        ImageShown::Image
    } else if img.error().is_some() {
        ImageShown::Failed
    } else {
        ImageShown::Waiting
    }
}

/// The telemetry's `images` section counts the image widgets by what
/// their last visible paint showed: loading, failed or the image. Dropping
/// a widget takes it out.
#[test]
fn the_images_gauge_counts_what_each_widget_shows() -> Result<(), String> {
    let _serial = serial();
    let base = image_widgets();
    let texture = TextureHandle::create(4, 4, vec![255; 64]).map_err(|e| e.to_string())?;
    let mut app = Md3Image::new(ImageSource::Texture(texture)).with_size(40.0, 40.0);
    let r = std_layout(&mut app, WIDTH)?;
    assert_eq!(image_widgets(), base, "not painted yet: not counted");
    paint_until(&mut app, r, ImageShown::Image)?;
    assert_eq!(image_widgets().shown, base.shown + 1);

    let mut bytes = png(8, 8, 3);
    let n = bytes.len();
    bytes[n - 20] ^= 0xff; // corrupt IDAT → CRC error
    let mut bad = Md3Image::new(ImageSource::png(bytes)).with_size(40.0, 40.0);
    let rb = std_layout(&mut bad, WIDTH)?;
    paint_until(&mut bad, rb, ImageShown::Failed)?;
    assert_eq!(image_widgets().failed, base.failed + 1);

    // Above the inline limit: the first paint shows the placeholder while the
    // decode runs, then the image.
    let mut big = Md3Image::new(ImageSource::png(png(300, 300, 9))).with_size(40.0, 40.0);
    let rg = std_layout(&mut big, WIDTH)?;
    let theme = ThemeManager::default();
    big.render(rg, rg, &theme, &mut Vec::new());
    assert_eq!(image_widgets().waiting, base.waiting + 1, "loading");
    paint_until(&mut big, rg, ImageShown::Image)?;
    assert_eq!(image_widgets().waiting, base.waiting, "loaded");
    assert_eq!(image_widgets().shown, base.shown + 2);

    drop((app, bad, big));
    assert_eq!(image_widgets(), base, "dropped widgets leave the gauges");
    texture.release();
    Ok(())
}

/// The defect of a rebuilt tree seen through the gauge. A tree rebuilt every
/// frame around the same app texture (a video preview) shows the texture at
/// every first paint; the web build kept these widgets on the placeholder,
/// and `images.waiting` would have stayed above zero on a screen at rest.
#[test]
fn an_app_texture_rebuilt_every_frame_never_waits() -> Result<(), String> {
    let _serial = serial();
    let base = image_widgets();
    let texture = TextureHandle::create(4, 4, vec![255; 64]).map_err(|e| e.to_string())?;
    let theme = ThemeManager::default();
    for frame in 0..3 {
        let mut img = Md3Image::new(ImageSource::Texture(texture)).with_size(40.0, 40.0);
        let r = std_layout(&mut img, WIDTH)?;
        img.render(r, r, &theme, &mut Vec::new());
        let now = image_widgets();
        assert_eq!(now.waiting, base.waiting, "frame {frame}: {now:?}");
        assert_eq!(now.shown, base.shown + 1, "frame {frame}: {now:?}");
    }
    assert_eq!(image_widgets(), base);
    texture.release();
    Ok(())
}
