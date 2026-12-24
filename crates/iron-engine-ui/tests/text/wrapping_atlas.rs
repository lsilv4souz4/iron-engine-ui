//! Reproductions: word wrapping, atlas overflow, fractional DPI,
//! hosts without system fonts, VS16 and shared wrap results.
use iron_engine_ui::core::widget::TextDrawCommand;
use iron_engine_ui::render::text_pipeline::TextRenderer;
use iron_engine_ui::text::{
    grapheme_count,
    layout::{wrap_line_count, wrap_line_ranges, wrap_lines, TextLayout},
    FontSourceConfig, GlyphAtlas,
};
use std::sync::Arc;

fn no_system_fonts(embedded: Vec<(Arc<[u8]>, u32)>) -> FontSourceConfig {
    FontSourceConfig {
        system_fonts: false,
        registered_embedded_fonts: false,
        embedded,
        // No compiled-in families either (a host with no font at all).
        builtin_fonts: false,
    }
}

fn has_fonts() -> bool {
    TextLayout::has_font()
}

#[test]
fn words_are_never_split_when_they_fit_accents_emoji_and_rtl() {
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the wrapping test needs one");
        return;
    }
    let size = 16;
    let word = TextLayout::shape("configuração", size).width;
    // Room for the longest word, not for the whole sentence.
    let width = word + 2.0;
    for text in [
        "configuração de texto acentuação",
        "café e\u{301}gua 👩\u{200d}💻 configuração",
        "שלום עולם configuração טוב",
        "مرحبا بالعالم configuração",
    ] {
        let lines = wrap_lines(text, size, width);
        assert!(lines.len() > 1, "{text:?} must wrap");
        assert_eq!(lines.concat(), text);
        for line in &lines {
            assert!(
                line.trim_end().is_empty()
                    || TextLayout::shape(line.trim_end(), size).width <= width + 0.5,
                "{line:?}"
            );
            // Spaces hang at the end, never start a continuation line.
            assert!(!line.starts_with(' '), "{line:?}");
        }
        assert!(
            lines.iter().any(|l| l.contains("configuração")),
            "word split: {lines:?}"
        );
    }
    // A ZWJ sequence or combining sequence is never broken, even at width 1.
    for line in wrap_lines("👩\u{200d}💻👩\u{200d}💻e\u{301}", size, 1.0) {
        assert_eq!(grapheme_count(&line), 1, "{line:?}");
    }
    // Only a word wider than the line falls back to grapheme breaks.
    let long = "Internacionalização";
    let lines = wrap_lines(long, size, TextLayout::shape(long, size).width * 0.4);
    assert!(lines.len() >= 3);
    assert_eq!(lines.concat(), long);
    // CRLF is a single mandatory break and never part of a line.
    assert_eq!(wrap_lines("a\r\nb", size, 500.0), vec!["a", "b"]);
}

#[test]
fn wrapping_shapes_each_paragraph_once_and_shares_the_result() {
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the wrapping test needs one");
        return;
    }
    TextLayout::clear_cache();
    TextLayout::reset_cache_stats();
    let paragraph = "palavra ".repeat(120);
    let lines = wrap_line_ranges(&paragraph, 14, 120.0);
    assert!(lines.len() > 10);
    let stats = TextLayout::cache_stats();
    // One shape for the paragraph: no per-grapheme candidate shaping.
    assert_eq!(stats.misses, 1, "{stats:?}");
    assert_eq!(stats.entries, 1);
    // Cache hit returns the same shared allocation, no String copies.
    let again = wrap_line_ranges(&paragraph, 14, 120.0);
    assert!(Arc::ptr_eq(&lines, &again));
    assert_eq!(wrap_line_count(&paragraph, 14, 120.0), lines.len());
    assert_eq!(TextLayout::cache_stats().wrap_hits, 2);
}

#[test]
fn glyphs_rasterize_at_the_exact_fractional_physical_size() -> Result<(), String> {
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the rasterization test needs one");
        return Ok(());
    }
    let layout = TextLayout::shape("Hamburgefonstiv", 14);
    let mut atlas = GlyphAtlas::new(1024);
    for scale in [1.25f32, 1.5, 1.75] {
        for g in &layout.glyphs {
            let cached = atlas
                .get_or_rasterize_shaped_px(g, 14.0 * scale)
                .ok_or("raster")?;
            // Raster advance scales exactly with the physical size: bitmap =
            // logical * scale. Rounding 17.5 px up to 18 px made this ratio
            // 2.9% off. (compared with the 1x raster advance, since
            // the shaped advance now also carries kerning and optical tracking.)
            let logical = atlas
                .get_or_rasterize_shaped_px(g, 14.0)
                .ok_or("raster 1x")?;
            assert!(
                (cached.advance / scale - logical.advance).abs() < 0.01,
                "{scale}: {} vs {}",
                cached.advance / scale,
                logical.advance
            );
        }
    }
    // 17.5 px and 18 px are distinct cache entries.
    let g = layout.glyphs.first().ok_or("glyph")?;
    let a = atlas.get_or_rasterize_shaped_px(g, 17.5).ok_or("a")?;
    let b = atlas.get_or_rasterize_shaped_px(g, 18.0).ok_or("b")?;
    assert_ne!(a.uv_bounds, b.uv_bounds);
    Ok(())
}

#[test]
fn host_without_system_fonts_reports_it_and_uses_embedded_bytes() -> Result<(), String> {
    let mut empty = GlyphAtlas::with_font_config(64, no_system_fonts(Vec::new()));
    assert!(!empty.has_primary_font());
    assert!(empty.shape_text("Texto", 14).is_empty());
    assert_eq!(empty.measure_text("Texto", 14), 0.0);
    assert_eq!(empty.fallback_font_count(), 0);

    // Any real font file stands in for the app-bundled bytes (e.g. include_bytes!).
    let (bytes, index) = GlyphAtlas::new(1).primary_font_bytes();
    if bytes.is_empty() {
        eprintln!("SKIPPED (no font): the bundled-font part needs the bytes of one");
        return Ok(());
    }
    let mut bundled = GlyphAtlas::with_font_config(64, no_system_fonts(vec![(bytes, index)]));
    assert!(bundled.has_primary_font());
    let glyphs = bundled.shape_text("Texto café", 14);
    assert!(!glyphs.is_empty());
    assert!(glyphs.iter().all(|g| g.glyph_id != 0));
    assert!(bundled.measure_text("Texto", 14) > 0.0);
    Ok(())
}

#[test]
fn registered_embedded_fonts_reach_new_atlases() -> Result<(), String> {
    let (bytes, index) = GlyphAtlas::new(1).primary_font_bytes();
    if bytes.is_empty() {
        eprintln!("SKIPPED (no font): the registration test needs the bytes of one");
        return Ok(());
    }
    assert!(iron_engine_ui::text::register_embedded_font(Arc::from([1u8, 2, 3]), 0).is_err());
    iron_engine_ui::text::register_embedded_font(bytes.clone(), index)
        .map_err(|e| e.to_string())?;
    // Idempotent for the same bytes.
    iron_engine_ui::text::register_embedded_font(bytes, index).map_err(|e| e.to_string())?;
    assert_eq!(iron_engine_ui::text::font_system::embedded_fonts().len(), 1);
    let atlas = GlyphAtlas::with_font_config(
        64,
        FontSourceConfig {
            system_fonts: false,
            registered_embedded_fonts: true,
            embedded: Vec::new(),
            builtin_fonts: false,
        },
    );
    assert!(atlas.has_primary_font());
    assert!(TextLayout::has_font());
    Ok(())
}

#[test]
fn shaping_reuses_one_font_ref_per_face() {
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the shaping test needs one");
        return;
    }
    let a = TextLayout::shape("Primeiro texto", 15);
    let b = TextLayout::shape("Outro texto", 15);
    let (Some(a), Some(b)) = (a.glyphs.first(), b.glyphs.first()) else {
        return;
    };
    assert!(Arc::ptr_eq(&a.font, &b.font));
    // Stable swash CacheKey: the shape/scale caches can hit.
    assert_eq!(a.font.font_ref().key, b.font.font_ref().key);
}

#[test]
#[cfg(target_os = "windows")]
fn variation_selector_16_picks_a_color_face_and_15_a_text_face() {
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the variation selector test needs one");
        return;
    }
    let emoji = TextLayout::shape("\u{263a}\u{fe0f}", 20);
    let text = TextLayout::shape("\u{263a}\u{fe0e}", 20);
    if let (Some(e), Some(t)) = (emoji.glyphs.first(), text.glyphs.first()) {
        assert!(e.font.is_color(), "VS16 must prefer a color face");
        assert!(!t.font.is_color(), "VS15 must prefer a text face");
    }
    let woman = TextLayout::shape("👩\u{200d}💻", 20);
    assert!(woman.glyphs.iter().all(|g| g.font.is_color()));
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    let mut f = Box::pin(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(r) = f.as_mut().poll(&mut cx) {
            return r;
        }
        std::thread::yield_now();
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn full_atlas_is_repacked_instead_of_dropping_glyphs() -> Result<(), Box<dyn std::error::Error>> {
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the atlas pressure test needs one");
        return Ok(());
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, _queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let commands = vec![TextDrawCommand::text(
        "ABCDEFGHIJKLMNOP",
        0.0,
        200.0,
        150,
        [1.0; 4],
        [0.0, 0.0, 4096.0, 4096.0],
    )];

    let mut reference = TextRenderer::new(&device, format);
    reference.begin_scene_at_scale(1.0);
    reference.queue_commands(&commands);
    let expected = reference.glyph_instances.len();
    assert!(expected > 0);

    let mut renderer = TextRenderer::new(&device, format);
    // No room to grow, and the filler belongs to this same scene (nothing to
    // evict): the full reset is the last resort.
    renderer.atlas.set_max_size(2048);
    renderer.begin_scene_at_scale(1.0);
    for i in 0..16 {
        renderer
            .atlas
            .get_or_rasterize_icon(&format!("M0 0H24V24H{i}Z"), 500)
            .ok_or("prefill")?;
    }
    renderer.begin_frame();
    renderer.queue_commands(&commands);
    let stats = renderer.atlas.stats();
    assert!(stats.overflow_events > 0, "{stats:?}");
    assert_eq!(stats.resets, 1);
    assert_eq!(renderer.glyph_instances.len(), expected, "no glyph lost");
    assert!(!renderer.atlas.overflowed());

    // Decision 6: with room to grow the same pressure keeps every raster.
    let mut grown = TextRenderer::new(&device, format);
    if grown.atlas.max_size() > 2048 {
        grown.begin_scene_at_scale(1.0);
        for i in 0..16 {
            grown
                .atlas
                .get_or_rasterize_icon(&format!("M0 0H24V24H{i}Z"), 500)
                .ok_or("prefill")?;
        }
        grown.begin_frame();
        grown.queue_commands(&commands);
        let stats = grown.atlas.stats();
        assert_eq!(stats.resets, 0, "{stats:?}");
        assert!(stats.grows >= 1, "{stats:?}");
        assert_eq!(grown.glyph_instances.len(), expected, "no glyph lost");
    }
    Ok(())
}

/// Atlas pixels under each instance's UV rectangle (mask page).
fn instance_pixels(renderer: &TextRenderer) -> Vec<Vec<u8>> {
    let atlas = &renderer.atlas;
    renderer
        .glyph_instances
        .iter()
        .map(|g| {
            let x0 = (g.uv_bounds[0] * atlas.width as f32).round() as usize;
            let y0 = (g.uv_bounds[1] * atlas.height as f32).round() as usize;
            let x1 = (g.uv_bounds[2] * atlas.width as f32).round() as usize;
            let y1 = (g.uv_bounds[3] * atlas.height as f32).round() as usize;
            let mut out = Vec::new();
            for y in y0..y1 {
                let row = y * atlas.width as usize;
                out.extend_from_slice(atlas.pixels.get(row + x0..row + x1).unwrap_or_default());
            }
            out
        })
        .collect()
}

/// Decision 6: many distinct CJK glyphs, scene after scene, fill the atlas.
/// It must grow and then evict least-recently-used rasters, never reset, and
/// every instance must sample exactly the pixels a fresh atlas would hold.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn cjk_pressure_grows_and_evicts_without_reset() -> Result<(), Box<dyn std::error::Error>> {
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the atlas pressure test needs one");
        return Ok(());
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, _queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    // Scene k: 6 lines of 50 distinct ideographs at 48 px (~0.75 M px each).
    let scene = |k: u32| -> Vec<TextDrawCommand> {
        (0..6)
            .map(|line| {
                let text: String = (0..50)
                    .filter_map(|i| char::from_u32(0x4E00 + k * 300 + line * 50 + i))
                    .collect();
                TextDrawCommand::text(
                    &text,
                    0.0,
                    60.0 + line as f32 * 60.0,
                    48,
                    [1.0; 4],
                    [0.0, 0.0, 4096.0, 4096.0],
                )
            })
            .collect()
    };
    let mut renderer = TextRenderer::new(&device, format);
    // 2048 -> 4096 growth, then LRU eviction at 4096.
    renderer
        .atlas
        .set_max_size(4096.min(renderer.atlas.max_size()));
    let mut checked = 0;
    let mut times = Vec::new();
    for k in 0..30 {
        let commands = scene(k % 24);
        let started = std::time::Instant::now();
        renderer.begin_scene_at_scale(1.0);
        renderer.queue_commands(&commands);
        times.push(started.elapsed().as_secs_f64() * 1e3);
        let mut fresh = TextRenderer::new(&device, format);
        fresh.begin_scene_at_scale(1.0);
        fresh.queue_commands(&commands);
        if k == 0 {
            let distinct: std::collections::HashSet<[u32; 4]> = fresh
                .glyph_instances
                .iter()
                .map(|g| g.uv_bounds.map(f32::to_bits))
                .collect();
            if distinct.len() < 250 {
                eprintln!("SKIPPED (no CJK font): the atlas pressure test needs one");
                return Ok(());
            }
        }
        assert_eq!(
            renderer.glyph_instances.len(),
            fresh.glyph_instances.len(),
            "scene {k}"
        );
        assert_eq!(
            instance_pixels(&renderer),
            instance_pixels(&fresh),
            "scene {k}"
        );
        checked += 1;
    }
    let stats = renderer.atlas.stats();
    assert_eq!(stats.resets, 0, "{stats:?}");
    assert_eq!(stats.dropped_glyphs, 0, "{stats:?}");
    assert!(stats.grows >= 1, "{stats:?}");
    if renderer.atlas.max_size() >= 4096 {
        assert!(
            stats.compactions >= 1 && stats.evicted_glyphs > 0,
            "{stats:?}"
        );
    }
    eprintln!("cjk atlas stats: {stats:?}; scene ms: {times:?}");
    assert_eq!(checked, 30);
    Ok(())
}

/// Reused runs (same text, other position, after a reset) must yield exactly the
/// instances a renderer that never saw the run produces.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs a GPU device; these tests cannot open one on wasm32"
)]
fn reused_runs_match_fresh_shaping() -> Result<(), Box<dyn std::error::Error>> {
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the shaping test needs one");
        return Ok(());
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, _queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let at = |x: f32, y: f32| {
        [TextDrawCommand::text(
            "Reuse fi Wa 12",
            x,
            y,
            15,
            [1.0; 4],
            [0.0, 0.0, 512.0, 512.0],
        )]
    };
    let flat = |r: &TextRenderer| -> Vec<[[u32; 4]; 4]> {
        r.glyph_instances
            .iter()
            .map(|g| [g.bounds, g.uv_bounds, g.color, g.clip_bounds].map(|a| a.map(f32::to_bits)))
            .collect()
    };
    let mut warm = TextRenderer::new(&device, format);
    warm.begin_scene_at_scale(1.25);
    warm.queue_commands(&at(3.0, 40.0));
    for (x, y, reset) in [(10.3, 77.7, false), (0.55, 13.1, true), (10.3, 77.7, false)] {
        if reset {
            // Rasters move: cached atlas lookups must not survive.
            let _ = warm.atlas.get_or_rasterize_icon("M0 0H24V24H0Z", 300);
            warm.atlas.reset();
        }
        warm.begin_scene_at_scale(1.25);
        warm.queue_commands(&at(x, y));
        let mut fresh = TextRenderer::new(&device, format);
        if reset {
            let _ = fresh.atlas.get_or_rasterize_icon("M0 0H24V24H0Z", 300);
            fresh.atlas.reset();
        }
        fresh.begin_scene_at_scale(1.25);
        fresh.queue_commands(&at(x, y));
        assert!(!fresh.glyph_instances.is_empty());
        assert_eq!(flat(&warm), flat(&fresh), "at ({x}, {y}), reset {reset}");
    }
    Ok(())
}

/// Renders `text` in mid-gray on black and returns RGBA8 pixels (128x128).
#[cfg(target_os = "windows")]
fn render_text_pixels(text: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    use iron_engine_ui::render::text_pipeline::RenderTextParams;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let extent = wgpu::Extent3d {
        width: 128,
        height: 128,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("text offscreen"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    let mut renderer = TextRenderer::new(&device, format);
    renderer.begin_scene_at_scale(1.0);
    renderer.queue_commands(&[TextDrawCommand::text(
        text,
        8.0,
        96.0,
        72,
        [0.5, 0.5, 0.5, 1.0],
        [0.0, 0.0, 128.0, 128.0],
    )]);
    renderer.render(RenderTextParams {
        device: &device,
        queue: &queue,
        encoder: &mut encoder,
        view: &view,
        width: 128,
        height: 128,
        scale_factor: 1.0,
        is_overlay: false,
    });
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: 128 * 512,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(512),
                rows_per_image: Some(128),
            },
        },
        extent,
    );
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(std::time::Duration::from_secs(10)),
    })?;
    receive.recv_timeout(std::time::Duration::from_secs(10))??;
    let pixels = buffer.slice(..).get_mapped_range()?.to_vec();
    buffer.unmap();
    Ok(pixels)
}

#[cfg(target_os = "windows")]
fn chromatic_pixels(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            max > 40 && max - min > 40
        })
        .count()
}

#[test]
#[cfg(target_os = "windows")]
fn color_emoji_keeps_its_colors_while_text_stays_tinted() -> Result<(), Box<dyn std::error::Error>>
{
    if !has_fonts() {
        eprintln!("SKIPPED (no font): the color test needs one");
        return Ok(());
    }
    let emoji = TextLayout::shape("😀", 72);
    if !emoji.glyphs.iter().any(|g| g.font.is_color()) {
        eprintln!("SKIPPED (no color emoji font): the color test needs one");
        return Ok(());
    }
    // Gray text has no chroma; a color emoji does (more than one hue).
    let text = render_text_pixels("Ag")?;
    assert!(text.as_chunks::<4>().0.iter().any(|p| p[0] > 40));
    assert_eq!(chromatic_pixels(&text), 0);
    let color = render_text_pixels("😀")?;
    eprintln!("chromatic emoji pixels: {}", chromatic_pixels(&color));
    assert!(
        chromatic_pixels(&color) > 50,
        "emoji rendered as a silhouette"
    );
    Ok(())
}
