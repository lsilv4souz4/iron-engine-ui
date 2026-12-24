//! Tests of the glyph atlas.
//! Split out of `atlas.rs`; every public item keeps its
//! `iron_engine_core::text::atlas` path.

use super::*;

/// The atlas SVG parser (zeno) must accept the compact form that
/// exporters generate: glued arc flags and glued numbers.
#[test]
fn icon_path_accepts_compact_arc_flags_and_numbers() {
    let render = |d: &str| {
        assert!(swash::zeno::validate_svg(d).is_ok(), "rejeitado: {d}");
        let mut raster = vec![0u8; 24 * 24];
        swash::zeno::Mask::new(d)
            .size(24, 24)
            .format(Format::Alpha)
            .render_into(&mut raster, None);
        raster
    };
    let spaced = render("M4 12 a8 8 0 0 1 16 0 a8 8 0 0 1 -16 0 Z");
    let compact = render("M4 12a8 8 0 0116 0a8 8 0 01-16 0Z");
    assert!(spaced.iter().any(|&a| a > 0), "nada desenhado");
    assert_eq!(spaced, compact);
    let a = render("M2 2 L.5 .5 L10 -2 L20 20Z");
    let b = render("M2 2L.5.5L10-2L20 20Z");
    assert_eq!(a, b);
}

#[test]
fn test_glyph_atlas_rasterization() {
    let mut atlas = GlyphAtlas::new(512);
    if !atlas.has_primary_font() {
        eprintln!("SKIPPED (no font): the embedded-font tests cover the rasterization");
        return;
    }
    let glyph = atlas.get_or_rasterize('A', 14);
    assert!(glyph.is_some(), "Glyph 'A' must be rasterized");
    if let Some(g) = glyph {
        assert!(g.width > 0.0);
        assert!(g.height > 0.0);
        assert!(g.advance > 0.0);
        let cached = atlas.get_or_rasterize('A', 14);
        assert!(cached.is_some());
        if let Some(c) = cached {
            assert_eq!(c.width, g.width);
        }
    }
}

#[test]
fn test_measure_text_and_ellipsis() {
    let mut atlas = GlyphAtlas::new(512);
    if !atlas.has_primary_font() {
        eprintln!("SKIPPED (no font): measuring text needs one");
        return;
    }
    let text = "Explorer & File Tree";
    let width = atlas.measure_text(text, 14);
    // Relative assertion: independent of the face picked by the host.
    assert!(width > atlas.measure_text("Explorer", 14));
    let truncated = atlas.truncate_with_ellipsis(text, 14, width * 0.5);
    assert!(truncated.ends_with('…'));
    assert!(truncated.len() < text.len());
    assert!(atlas.measure_text(&truncated, 14) <= width * 0.5);
}

#[test]
fn font_ref_is_stable_per_face() {
    let atlas = GlyphAtlas::new(1);
    let Some(face) = atlas.primary_font.clone() else {
        eprintln!("SKIPPED (no font): the primary face is what the test compares");
        return;
    };
    assert_eq!(face.font_ref().key, face.font_ref().key);
    assert_eq!(face.font_ref().offset, face.offset);
}

#[test]
fn presentation_selectors_are_honored() {
    assert_eq!(presentation("\u{263a}\u{fe0f}"), Presentation::Emoji);
    assert_eq!(presentation("\u{263a}\u{fe0e}"), Presentation::Text);
    assert_eq!(presentation("\u{263a}"), Presentation::Default);
    assert_eq!(presentation("👩\u{200d}💻"), Presentation::Emoji);
    assert_eq!(presentation("1\u{fe0f}\u{20e3}"), Presentation::Emoji);
    assert_eq!(presentation("a"), Presentation::Default);
}

/// An emoji comes from the system emoji face through the fallback
/// chain and lands in the RGBA color page with real colors (not a mask, not
/// tofu). Windows always ships Segoe UI Emoji, so there it is required;
/// hosts without any color face skip.
#[test]
fn color_emoji_comes_from_the_fallback_face_in_color() {
    // A primary face does not mean the system fonts were read. Testing
    // iron-engine-core together with other packages unifies features: md3-fonts
    // brings the embedded Roboto while `system-fonts` stays off, so the system
    // database is empty and no color face can exist. Only a build that reads
    // the system fonts may demand Segoe UI Emoji.
    if !cfg!(feature = "system-fonts") {
        eprintln!("SKIPPED (no system fonts in the build): the color emoji face is a system font");
        return;
    }
    let mut atlas = GlyphAtlas::new(512);
    if !atlas.has_primary_font() {
        eprintln!("SKIPPED (no font): shaping the emoji needs one");
        return;
    }
    let shaped = atlas.shape_text("🎉", 32);
    let glyph = shaped.first();
    assert!(glyph.is_some(), "no glyph for 🎉");
    let Some(glyph) = glyph else { return };
    let windows = std::env::consts::OS == "windows";
    if !glyph.font.is_color() {
        // Enough to tell a missing face from a bad memo entry.
        let emoji_in_db = atlas
            .database()
            .faces()
            .any(|f| f.families.iter().any(|(name, _)| name == "Segoe UI Emoji"));
        let memo = atlas
            .fallback_memo
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get("🎉", true);
        assert!(
            !windows,
            "Windows ships Segoe UI Emoji: 🎉 must come from a color face; \
             chosen family {:?}, Segoe UI Emoji in the database: {emoji_in_db}, \
             memo entry: {memo:?}",
            face_family_name(&glyph.font)
        );
        eprintln!("SKIPPED (no color emoji font): the emoji came from a face without colors");
        return;
    }
    let cached = atlas.get_or_rasterize_shaped(glyph, 32);
    assert!(cached.is_some(), "color glyph rasterizes");
    let Some(cached) = cached else { return };
    assert!(cached.color, "goes to the RGBA color page");
    assert!(cached.width > 8.0 && cached.height > 8.0);
    // Only the glyph's rows wait to be sent, not the whole page.
    let rows = atlas.pending_color_rows().map(|(start, end)| end - start);
    assert_eq!(rows, Some(cached.height as u32));
    let pixels = atlas.color_pixels();
    assert!(pixels.is_some(), "color page allocated");
    let Some(pixels) = pixels else { return };
    let size = COLOR_PAGE_SIZE as f32;
    let [u0, v0, u1, v1] = cached.uv_bounds;
    let (x0, y0) = ((u0 * size) as usize, (v0 * size) as usize);
    let (x1, y1) = ((u1 * size) as usize, (v1 * size) as usize);
    let mut colorful = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * COLOR_PAGE_SIZE as usize + x) * 4;
            let [r, g, b, a] = [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]];
            // Opaque and clearly not gray: a real color, not a tinted mask.
            if a > 200 && (r.abs_diff(g) > 40 || g.abs_diff(b) > 40) {
                colorful += 1;
            }
        }
    }
    assert!(colorful > 20, "only {colorful} colored pixels in 🎉");
}

/// The app-shell icons added for the gallery redesign rasterize (the
/// atlas validates the SVG data before drawing it).
#[test]
fn app_shell_icon_paths_rasterize() {
    use md3_icons::Md3IconPaths as P;
    let mut atlas = GlyphAtlas::with_font_config(
        1024,
        FontSourceConfig {
            system_fonts: false,
            registered_embedded_fonts: false,
            embedded: Vec::new(),
            builtin_fonts: false,
        },
    );
    for path in [
        P::WIDGETS,
        P::ANIMATION,
        P::PALETTE,
        P::DARK_MODE,
        P::LIGHT_MODE,
        P::CODE,
        P::REFRESH,
        P::ACCESSIBILITY,
    ] {
        assert!(atlas.get_or_rasterize_icon(path, 24).is_some(), "{path}");
    }
}

#[test]
fn cache_epoch_is_unique_and_renewed_by_reset() {
    let config = || FontSourceConfig {
        system_fonts: false,
        registered_embedded_fonts: false,
        embedded: Vec::new(),
        builtin_fonts: false,
    };
    let mut atlas = GlyphAtlas::with_font_config(512, config());
    let other = GlyphAtlas::with_font_config(512, config());
    let first = atlas.cache_epoch();
    assert_ne!(first, other.cache_epoch());
    atlas.prepare_scene();
    assert_eq!(atlas.cache_epoch(), first, "no reset, same rasters");
    atlas.reset();
    assert_ne!(atlas.cache_epoch(), first);
    assert_ne!(atlas.cache_epoch(), other.cache_epoch());
}

#[test]
fn oversized_request_after_high_cursor_recovers_without_reset() {
    // Reproduction: tall glyph requested near the end of the atlas.
    // Before the fix, the fixed 256-row reserve never fired here (1700 + 10 + 256 <
    // 2048), so the 400 px request failed in this and every following scene.
    // Decision 6: at its maximum size the atlas repacks instead of resetting.
    let mut atlas = bare_atlas(2048);
    atlas.set_max_size(2048);
    atlas.set_moves_allowed(false);
    atlas.cursor_y = 1700;
    atlas.row_height = 10;
    let square = "M0 0H24V24H0Z";
    assert!(!atlas.needs_scene_reset());
    assert!(atlas.get_or_rasterize_icon(square, 400).is_none());
    assert!(atlas.overflowed());
    assert!(atlas.needs_scene_reset());
    assert_eq!(atlas.stats().dropped_glyphs, 1);
    assert_eq!(atlas.stats().overflow_events, 1);
    atlas.prepare_scene();
    assert!(!atlas.overflowed());
    assert_eq!(atlas.stats().resets, 0);
    assert_eq!(atlas.stats().compactions, 1);
    assert!(atlas.get_or_rasterize_icon(square, 400).is_some());
    // Larger than the atlas itself: dropped and counted, but no reset loop.
    assert!(atlas.get_or_rasterize_icon(square, 2045).is_none());
    assert_eq!(atlas.stats().dropped_glyphs, 2);
    assert!(!atlas.overflowed());
}

/// A browser-like atlas: one embedded text face (Geist), no system fonts,
/// so there is no emoji or CJK face at all.
fn web_like_atlas() -> GlyphAtlas {
    static GEIST: &[u8] = include_bytes!("../../../../md3-fonts/assets/geist/Geist-Variable.ttf");
    GlyphAtlas::with_font_config(
        512,
        FontSourceConfig {
            system_fonts: false,
            registered_embedded_fonts: false,
            embedded: vec![(Arc::from(GEIST), 0)],
            builtin_fonts: false,
        },
    )
}

/// Stand-in for the browser's Canvas 2D: emoji are an orange square,
/// anything else a white one; counts every call.
#[derive(Default)]
struct FakeRasterizer {
    advances: std::sync::atomic::AtomicUsize,
    rasters: std::sync::atomic::AtomicUsize,
    seen: Mutex<Vec<String>>,
}
impl ClusterRasterizer for FakeRasterizer {
    fn advance(&self, cluster: &str, px: f32, _emoji: bool) -> Option<f32> {
        self.advances.fetch_add(1, Ordering::Relaxed);
        (!cluster.contains('\u{e000}')).then_some(px * 1.25)
    }
    fn rasterize(
        &self,
        cluster: &str,
        px: f32,
        emoji: bool,
    ) -> Option<cluster_raster::ClusterBitmap> {
        self.rasters.fetch_add(1, Ordering::Relaxed);
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(cluster.to_owned());
        let side = px.ceil() as u32;
        let pixel = if emoji {
            [255, 140, 0, 255]
        } else {
            [255, 255, 255, 200]
        };
        Some(cluster_raster::ClusterBitmap {
            width: side,
            height: side,
            left: 1,
            top: side as i32 - 2,
            rgba: pixel.repeat((side * side) as usize),
        })
    }
}

fn web_atlas_with_fake() -> (GlyphAtlas, Arc<FakeRasterizer>) {
    let mut atlas = web_like_atlas();
    let fake = Arc::new(FakeRasterizer::default());
    atlas.set_cluster_rasterizer(Some(fake.clone()));
    (atlas, fake)
}

/// Failing-first: without an emoji face the cluster shaped to the
/// primary face's `.notdef` (glyph 0, drawn as a tofu box). With the
/// host's cluster rasterizer it becomes one color glyph from the host.
#[test]
fn emoji_without_any_color_face_is_not_tofu() -> Result<(), String> {
    let (mut atlas, fake) = web_atlas_with_fake();
    assert!(atlas.has_primary_font());
    let glyphs = atlas.shape_text("👍", 16);
    assert_eq!(glyphs.len(), 1);
    assert_ne!(glyphs[0].glyph_id, 0, "tofu");
    assert_eq!(glyphs[0].font.rasterized_cluster(), Some("👍"));
    assert!(glyphs[0].font.is_color());
    let tracking = atlas.font_settings().tracking_em(16.0) * 16.0;
    assert!(
        (glyphs[0].advance - (20.0 + tracking)).abs() < 1e-4,
        "advance measured by the host"
    );
    let cached = atlas
        .get_or_rasterize_shaped_px(&glyphs[0], 32.0)
        .ok_or("host bitmap stored")?;
    assert!(cached.color, "emoji go to the RGBA color page");
    assert_eq!((cached.width, cached.height), (32.0, 32.0));
    assert_eq!((cached.left, cached.top, cached.advance), (1.0, 30.0, 40.0));
    let pixels = atlas.color_pixels().unwrap_or_default();
    let size = COLOR_PAGE_SIZE as usize;
    let (x, y) = (
        (cached.uv_bounds[0] * size as f32) as usize,
        (cached.uv_bounds[1] * size as f32) as usize,
    );
    let i = (y * size + x) * 4;
    assert_eq!(&pixels[i..i + 4], &[255, 140, 0, 255]);
    assert_eq!(fake.rasters.load(Ordering::Relaxed), 1);
    Ok(())
}

#[test]
fn host_rasterized_clusters_are_cached_per_cluster_and_size() {
    let (mut atlas, fake) = web_atlas_with_fake();
    // Two equal emoji in a row: one run, two glyphs, one face.
    let glyphs = atlas.shape_text("ok 👍👍 ❤️ 🎉", 16);
    let host: Vec<&ShapedGlyph> = glyphs
        .iter()
        .filter(|g| g.font.rasterized_cluster().is_some())
        .collect();
    assert_eq!(host.len(), 4);
    assert_eq!(host[0].font.key, host[1].font.key);
    assert_eq!((host[0].cluster, host[0].cluster_end), (3, 7));
    assert_eq!((host[1].cluster, host[1].cluster_end), (7, 11));
    assert_eq!(host[2].font.rasterized_cluster(), Some("❤️"));
    let advances = fake.advances.load(Ordering::Relaxed);
    // Shaping again: font choice and advances come from the caches.
    let _ = atlas.shape_text("ok 👍👍 ❤️ 🎉", 16);
    assert_eq!(fake.advances.load(Ordering::Relaxed), advances);
    for g in &host {
        assert!(atlas.get_or_rasterize_shaped_px(g, 16.0).is_some());
        assert!(atlas.get_or_rasterize_shaped_px(g, 16.0).is_some());
    }
    assert_eq!(fake.rasters.load(Ordering::Relaxed), 3, "one per cluster");
    assert!(atlas.get_or_rasterize_shaped_px(host[0], 24.0).is_some());
    assert_eq!(fake.rasters.load(Ordering::Relaxed), 4, "new size");
}

#[test]
fn zwj_sequences_flags_and_keycaps_reach_the_host_whole() {
    let (mut atlas, fake) = web_atlas_with_fake();
    let family = "👩\u{200d}👩\u{200d}👧";
    let flag = "🇧🇷";
    let keycap = "1\u{fe0f}\u{20e3}";
    for cluster in [family, flag, keycap] {
        let glyphs = atlas.shape_text(cluster, 16);
        assert_eq!(glyphs.len(), 1, "{cluster}");
        assert_eq!(glyphs[0].font.rasterized_cluster(), Some(cluster));
        assert!(atlas.get_or_rasterize_shaped(&glyphs[0], 16).is_some());
    }
    let seen = fake.seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(seen, [family, flag, keycap]);
}

#[test]
fn uncovered_scripts_become_tinted_masks_and_covered_text_is_untouched() -> Result<(), String> {
    let (mut atlas, fake) = web_atlas_with_fake();
    let glyphs = atlas.shape_text("Hi 漢字", 16);
    let latin: Vec<&ShapedGlyph> = glyphs
        .iter()
        .filter(|g| g.font.rasterized_cluster().is_none())
        .collect();
    assert_eq!(latin.len(), 3, "Latin still comes from the font");
    let cjk: Vec<&ShapedGlyph> = glyphs
        .iter()
        .filter(|g| g.font.rasterized_cluster().is_some())
        .collect();
    assert_eq!(cjk.len(), 2);
    assert!(!cjk[0].font.is_color());
    let cached = atlas
        .get_or_rasterize_shaped(cjk[0], 16)
        .ok_or("CJK drawn by the host")?;
    assert!(
        !cached.color,
        "white bitmap: a mask tinted by the text color"
    );
    assert_eq!(pixels_of(&atlas, &cached), vec![200; 16 * 16]);
    // A cluster the host cannot draw keeps the old behavior.
    let private = atlas.shape_text("\u{e000}", 16);
    assert!(private[0].font.rasterized_cluster().is_none());
    assert_eq!(private[0].glyph_id, 0);
    assert_eq!(fake.rasters.load(Ordering::Relaxed), 1);
    Ok(())
}

/// Desktop: without a cluster rasterizer nothing changes (still `.notdef`
/// when no face exists; system emoji faces keep winning when they do).
#[test]
fn without_a_cluster_rasterizer_resolution_is_unchanged() {
    let mut atlas = web_like_atlas();
    if atlas.active_cluster_rasterizer().is_some() {
        return; // another test of this process installed a global one
    }
    let glyphs = atlas.shape_text("👍", 16);
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].glyph_id, 0);
    assert!(glyphs[0].font.rasterized_cluster().is_none());
}

fn bare_atlas(size: u32) -> GlyphAtlas {
    GlyphAtlas::with_font_config(
        size,
        FontSourceConfig {
            system_fonts: false,
            registered_embedded_fonts: false,
            embedded: Vec::new(),
            builtin_fonts: false,
        },
    )
}

/// A distinct shape per `i`: two bars whose widths encode `i`.
fn icon_path(i: u32) -> String {
    let a = 2 + i % 20;
    let b = 2 + (i / 20) % 20;
    format!("M0 0H{a}V10H0Z M0 12H{b}V24H0Z")
}

/// The mask pixels the atlas holds for `glyph`.
fn pixels_of(atlas: &GlyphAtlas, glyph: &CachedGlyph) -> Vec<u8> {
    let x = (glyph.uv_bounds[0] * atlas.width as f32).round() as usize;
    let y = (glyph.uv_bounds[1] * atlas.height as f32).round() as usize;
    let (w, h) = (glyph.width as usize, glyph.height as usize);
    let mut out = Vec::with_capacity(w * h);
    for row in y..y + h {
        let start = row * atlas.width as usize + x;
        out.extend_from_slice(&atlas.pixels[start..start + w]);
    }
    out
}

/// The same icon rasterized alone in a fresh atlas.
fn reference_pixels(path: &str, px: u32) -> Vec<u8> {
    let mut fresh = bare_atlas(512);
    let Some(glyph) = fresh.get_or_rasterize_icon(path, px) else {
        return Vec::new();
    };
    pixels_of(&fresh, &glyph)
}

#[test]
fn full_atlas_grows_and_keeps_every_raster() -> Result<(), String> {
    // 400 distinct 40 px icons need ~ 0.7 M px: a 512 atlas (0.26 M) must grow.
    let mut atlas = bare_atlas(512);
    atlas.set_max_size(2048);
    let epoch = atlas.cache_epoch();
    let count = 400;
    for i in 0..count {
        assert!(
            atlas.get_or_rasterize_icon(&icon_path(i), 40).is_some(),
            "{i}"
        );
    }
    let stats = atlas.stats();
    assert_eq!(stats.resets, 0, "{stats:?}");
    assert_eq!(stats.dropped_glyphs, 0, "{stats:?}");
    assert!(stats.grows >= 1 && atlas.width >= 1024, "{stats:?}");
    assert_ne!(atlas.cache_epoch(), epoch, "moved UVs renew the epoch");
    // Every raster, including the first ones, is still cached (no new
    // allocation) and its pixels are exactly the reference raster.
    let cursor = (atlas.cursor_x, atlas.cursor_y);
    for i in 0..count {
        let glyph = atlas
            .get_or_rasterize_icon(&icon_path(i), 40)
            .ok_or("cached")?;
        assert_eq!(
            pixels_of(&atlas, &glyph),
            reference_pixels(&icon_path(i), 40),
            "{i}"
        );
    }
    assert_eq!((atlas.cursor_x, atlas.cursor_y), cursor);
    Ok(())
}

#[test]
fn full_atlas_at_max_size_evicts_least_recently_used() -> Result<(), String> {
    let mut atlas = bare_atlas(512);
    atlas.set_max_size(512);
    // Scene 1 fills most of the atlas with icons A.
    for i in 0..100 {
        atlas
            .get_or_rasterize_icon(&icon_path(i), 40)
            .ok_or("scene 1")?;
    }
    atlas.prepare_scene();
    // Scene 2 uses a few A icons again, then many new icons B.
    let reused: Vec<u32> = (0..100).step_by(10).collect();
    for &i in &reused {
        atlas
            .get_or_rasterize_icon(&icon_path(i), 40)
            .ok_or("reused")?;
    }
    for i in 100..180 {
        assert!(
            atlas.get_or_rasterize_icon(&icon_path(i), 40).is_some(),
            "{i}"
        );
    }
    let stats = atlas.stats();
    assert_eq!(stats.resets, 0, "{stats:?}");
    assert_eq!(stats.dropped_glyphs, 0, "{stats:?}");
    assert!(stats.compactions >= 1, "{stats:?}");
    assert!(stats.evicted_glyphs > 0, "{stats:?}");
    // Everything this scene used survived with correct pixels, without
    // rasterizing again.
    let cursor = (atlas.cursor_x, atlas.cursor_y);
    for i in reused.iter().copied().chain(100..180) {
        let glyph = atlas
            .get_or_rasterize_icon(&icon_path(i), 40)
            .ok_or("kept")?;
        assert_eq!(
            pixels_of(&atlas, &glyph),
            reference_pixels(&icon_path(i), 40),
            "{i}"
        );
    }
    assert_eq!((atlas.cursor_x, atlas.cursor_y), cursor);
    Ok(())
}

#[test]
fn scene_larger_than_max_atlas_drops_then_recovers_without_reset() {
    let mut atlas = bare_atlas(256);
    atlas.set_max_size(256);
    // One scene needing more than the whole atlas: some requests fail.
    let ok = (0..60)
        .filter(|&i| atlas.get_or_rasterize_icon(&icon_path(i), 40).is_some())
        .count();
    assert!(ok < 60);
    assert!(atlas.overflowed());
    atlas.prepare_scene();
    assert!(!atlas.overflowed());
    assert_eq!(
        atlas.stats().resets,
        0,
        "repack keeps the last scene's rasters"
    );
    assert!(atlas.get_or_rasterize_icon(&icon_path(0), 40).is_some());
}

/// An atlas with only `bytes` as its face.
fn atlas_with(bytes: &'static [u8]) -> Result<GlyphAtlas, String> {
    let mut atlas = bare_atlas(512);
    atlas
        .set_primary_font(Arc::from(bytes), 0)
        .map_err(|e| e.to_string())?;
    Ok(atlas)
}

/// `GEIST` with `change` made to the entry of `tag` in its table directory;
/// `change` gets the file and where that entry starts.
fn geist_changed(tag: &[u8; 4], change: impl Fn(&mut Vec<u8>, usize)) -> Arc<[u8]> {
    let mut bytes = GEIST.to_vec();
    let entry = bytes.windows(4).position(|w| w == tag);
    assert!(entry.is_some(), "the font has {tag:?}");
    change(&mut bytes, entry.unwrap_or_default());
    bytes.into()
}

/// Where the data of the table of a directory entry starts.
fn table_start(bytes: &[u8], entry: usize) -> usize {
    bytes[entry + 8..entry + 12]
        .iter()
        .fold(0, |at, b| at << 8 | usize::from(*b))
}

/// The shaping library does arithmetic on these without looking: the file is
/// refused where it comes in.
#[test]
fn a_font_without_metrics_is_refused() {
    use crate::text::font_system::{register_embedded_font, FontLoadError};
    let no_count = geist_changed(b"hhea", |bytes, entry| {
        let at = table_start(bytes, entry);
        assert_ne!(bytes[at + 34..at + 36], [0, 0]);
        bytes[at + 34..at + 36].fill(0);
    });
    let short_header = geist_changed(b"hhea", |bytes, entry| {
        bytes[entry + 12..entry + 16].copy_from_slice(&[0, 0, 0, 10]);
    });
    // The last letter changes: the directory stays in order.
    let no_head = geist_changed(b"head", |bytes, entry| bytes[entry + 3] = b'b');
    let no_maxp = geist_changed(b"maxp", |bytes, entry| bytes[entry + 3] = b'q');
    let descender = geist_changed(b"hhea", |bytes, entry| {
        let at = table_start(bytes, entry);
        bytes[at + 6..at + 8].copy_from_slice(&[0x80, 0]);
    });
    let glyph_number = geist_changed(b"cmap", |bytes, entry| {
        // A table with one subtable, of format 12, with one group.
        let mut cmap = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12];
        cmap.extend([0, 12, 0, 0, 0, 0, 0, 28, 0, 0, 0, 0, 0, 0, 0, 1]);
        cmap.extend([0, 0, 0, 32, 0, 0, 0, 126, 255, 255, 255, 255]);
        let at = table_start(bytes, entry);
        bytes[at..at + cmap.len()].copy_from_slice(&cmap);
    });
    // The same group, under a format whose low byte is 12.
    let mut low_byte = glyph_number.to_vec();
    let entry = low_byte.windows(4).position(|w| w == b"cmap");
    let at = table_start(&low_byte, entry.unwrap_or_default());
    low_byte[at + 12] = 0x61;
    // A subtable of format 12 whose header is cut by the end of the file.
    let mut cut_header = glyph_number.to_vec();
    let entry = cut_header.windows(4).position(|w| w == b"cmap");
    let at = table_start(&cut_header, entry.unwrap_or_default());
    let end = cut_header.len() as u32;
    cut_header.extend([0, 12, 0, 0]);
    cut_header[at + 8..at + 12].copy_from_slice(&(end - at as u32).to_be_bytes());
    // The same group, in a table that says it goes past the end of the file.
    let mut long_table = glyph_number.to_vec();
    let entry = long_table.windows(4).position(|w| w == b"cmap");
    let length = entry.unwrap_or_default() + 12;
    long_table[length..length + 4].copy_from_slice(&[0, 255, 255, 255]);
    for broken in [
        low_byte.into(),
        cut_header.into(),
        long_table.into(),
        no_count,
        short_header,
        no_head,
        no_maxp,
        descender,
        glyph_number,
    ] {
        let mut atlas = bare_atlas(512);
        let invalid = Err(FontLoadError::InvalidFont { index: 0 });
        assert_eq!(atlas.set_primary_font(broken.clone(), 0), invalid);
        let invalid = Err(FontLoadError::InvalidFallbackFont { index: 0 });
        assert_eq!(atlas.add_fallback_font(broken.clone(), 0), invalid);
        let invalid = Err(FontLoadError::InvalidEmbeddedFont { index: 0 });
        assert_eq!(register_embedded_font(broken, 0), invalid);
    }
}

#[test]
fn font_load_errors_name_the_failure() {
    use crate::text::font_system::{register_embedded_font, FontLoadError};
    let junk: Arc<[u8]> = Arc::from(&b"not a font"[..]);
    let mut atlas = bare_atlas(512);
    let err = atlas.set_primary_font(junk.clone(), 3);
    assert_eq!(err, Err(FontLoadError::InvalidFont { index: 3 }));
    assert_eq!(err.map_err(|e| e.to_string()), Err("Invalid font".into()));
    let err = atlas.add_fallback_font(junk.clone(), 1);
    assert_eq!(err, Err(FontLoadError::InvalidFallbackFont { index: 1 }));
    assert_eq!(
        err.map_err(|e| e.to_string()),
        Err("Invalid fallback font".into())
    );
    let err = register_embedded_font(junk, 2);
    assert_eq!(err, Err(FontLoadError::InvalidEmbeddedFont { index: 2 }));
    assert_eq!(
        err.map_err(|e| e.to_string()),
        Err("Invalid embedded font".into())
    );
    let fallback = FontLoadError::FallbackBudgetExceeded {
        fonts: 16,
        bytes: 1,
    };
    assert_eq!(fallback.to_string(), "Fallback budget exceeded");
    let embedded = FontLoadError::EmbeddedBudgetExceeded {
        fonts: 16,
        bytes: 1,
    };
    assert_eq!(embedded.to_string(), "Embedded font budget exceeded");
    let _: &dyn std::error::Error = &embedded;
}
const GEIST: &[u8] = include_bytes!("../../../../md3-fonts/assets/geist/Geist-Variable.ttf");
const ROBOTO: &[u8] = include_bytes!("../../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");

fn features(features: crate::text::opentype::FontFeatures) -> crate::text::opentype::FontOptions {
    crate::text::opentype::FontOptions {
        features,
        ..Default::default()
    }
}
fn variations(
    variations: crate::text::opentype::FontVariations,
) -> crate::text::opentype::FontOptions {
    crate::text::opentype::FontOptions {
        variations,
        ..Default::default()
    }
}
fn advances(glyphs: &[ShapedGlyph]) -> Vec<f32> {
    glyphs.iter().map(|g| g.advance).collect()
}

#[test]
fn tabular_numbers_give_one_and_eight_the_same_advance() -> Result<(), String> {
    use crate::text::opentype::{FontFeatures, FontOptions};
    // Geist has proportional figures by default and a `tnum` feature.
    let mut atlas = atlas_with(GEIST)?;
    let plain = advances(&atlas.shape_text_with("18", 32, 0, &FontOptions::NONE));
    assert_eq!(plain.len(), 2);
    assert!((plain[0] - plain[1]).abs() > 1.0, "proportional: {plain:?}");
    let tabular = FontFeatures::new().tabular_numbers();
    let tab = advances(&atlas.shape_text_with("18", 32, 0, &features(tabular)));
    assert_eq!(tab.len(), 2);
    assert!((tab[0] - tab[1]).abs() < 1e-3, "tabular: {tab:?}");
    // The raw-tag path does the same.
    let raw =
        advances(&atlas.shape_text_with("18", 32, 0, &features(FontFeatures::new().on(b"tnum"))));
    assert_eq!(raw, tab);
    // Roboto has tabular figures by default; `pnum` makes them proportional.
    let mut roboto = atlas_with(ROBOTO)?;
    let r = advances(&roboto.shape_text_with("18", 32, 0, &FontOptions::NONE));
    assert!((r[0] - r[1]).abs() < 1e-3, "{r:?}");
    let proportional = FontFeatures::new().proportional_numbers();
    let p = advances(&roboto.shape_text_with("18", 32, 0, &features(proportional)));
    assert!((p[0] - p[1]).abs() > 1.0, "{p:?}");
    Ok(())
}

#[test]
fn turning_ligatures_off_splits_ffi_and_kerning_off_widens_av() -> Result<(), String> {
    use crate::text::opentype::{FontFeatures, FontOptions};
    for bytes in [GEIST, ROBOTO] {
        let mut atlas = atlas_with(bytes)?;
        let liga = atlas
            .shape_text_with("ffi", 32, 0, &FontOptions::NONE)
            .len();
        assert!(liga < 3, "the font has an ffi/fi ligature: {liga} glyphs");
        let off = FontFeatures::new().common_ligatures(false);
        assert_eq!(atlas.shape_text_with("ffi", 32, 0, &features(off)).len(), 3);
        // Raw tags: `liga` 0 alone also splits it.
        let raw = FontFeatures::new().off(b"liga");
        assert_eq!(atlas.shape_text_with("ffi", 32, 0, &features(raw)).len(), 3);
        let kerned: f32 = advances(&atlas.shape_text_with("AV", 32, 0, &FontOptions::NONE))
            .iter()
            .sum();
        let off = FontFeatures::new().kerning(false);
        let loose: f32 = advances(&atlas.shape_text_with("AV", 32, 0, &features(off)))
            .iter()
            .sum();
        assert!(loose > kerned + 0.5, "{loose} vs {kerned}");
    }
    Ok(())
}

#[test]
fn small_caps_pick_other_glyphs() -> Result<(), String> {
    use crate::text::opentype::{FontFeatures, FontOptions};
    let mut atlas = atlas_with(ROBOTO)?;
    let ids = |g: Vec<ShapedGlyph>| g.iter().map(|g| g.glyph_id).collect::<Vec<_>>();
    let plain = ids(atlas.shape_text_with("ab", 32, 0, &FontOptions::NONE));
    let small =
        ids(atlas.shape_text_with("ab", 32, 0, &features(FontFeatures::new().small_caps())));
    assert_ne!(plain, small);
    Ok(())
}

#[test]
fn a_variation_axis_changes_advance_and_outline_and_is_clamped() -> Result<(), String> {
    use crate::text::opentype::{FontOptions, FontVariations};
    let mut atlas = atlas_with(ROBOTO)?;
    let normal = atlas.shape_text_with("H", 32, 0, &FontOptions::NONE);
    let narrow = atlas.shape_text_with("H", 32, 0, &variations(FontVariations::new().width(75.0)));
    let (Some(n), Some(c)) = (normal.first(), narrow.first()) else {
        return Err("no glyph".into());
    };
    assert!(
        c.advance < n.advance - 1.0,
        "{} vs {}",
        c.advance,
        n.advance
    );
    assert_ne!(
        n.font.key, c.font.key,
        "each instance is its own raster face"
    );
    assert_eq!(c.font.axis_value(b"wdth").map(f32::round), Some(75.0));
    let wide = atlas.get_or_rasterize_shaped_px(n, 32.0).ok_or("raster")?;
    let thin = atlas.get_or_rasterize_shaped_px(c, 32.0).ok_or("raster")?;
    assert!(thin.width < wide.width, "{} vs {}", thin.width, wide.width);
    // Out of range: clamped to the axis minimum (75).
    let clamped = atlas.shape_text_with("H", 32, 0, &variations(FontVariations::new().width(10.0)));
    let k = clamped.first().ok_or("no glyph")?;
    assert_eq!(k.advance, c.advance);
    assert_eq!(k.font.coords(), c.font.coords());
    // An axis the font lacks changes nothing.
    let grade = atlas.shape_text_with("H", 32, 0, &variations(FontVariations::new().grade(150.0)));
    assert_eq!(advances(&grade), advances(&normal));
    // Free axes override the type style weight.
    let heavy = variations(FontVariations::new().weight(900.0));
    let from_light = atlas.shape_text_with("H", 32, 100, &heavy);
    let from_regular = atlas.shape_text_with("H", 32, 0, &heavy);
    let light = atlas.shape_text_with("H", 32, 100, &FontOptions::NONE);
    assert_eq!(advances(&from_light), advances(&from_regular));
    assert_ne!(advances(&from_light), advances(&light));
    assert_eq!(
        from_light
            .first()
            .and_then(|g| g.font.axis_value(b"wght"))
            .map(f32::round),
        Some(900.0)
    );
    Ok(())
}

/// Path of a system color face that draws 🎉, if the host has one.
#[cfg(feature = "system-fonts")]
fn system_color_emoji_file() -> Option<std::path::PathBuf> {
    let db = font_system::system_database();
    let found = db.faces().find_map(|face| {
        let fontdb::Source::File(path) = &face.source else {
            return None;
        };
        db.with_face_data(face.id, |data, index| {
            let font = FontRef::from_index(data, index as usize)?;
            (covers(font, "🎉") && has_color_tables(font)).then(|| path.clone())
        })
        .flatten()
    });
    found
}

/// Failing-first: the system fallback memo was keyed by the base
/// codepoint of a cluster but held the answer for the whole cluster. A
/// cluster no color face draws (🎉 plus a combining acute) stored "no face"
/// under 🎉, and plain 🎉 then lost its color face for the whole process.
#[cfg(feature = "system-fonts")]
#[test]
fn a_cluster_scan_does_not_decide_for_its_base_codepoint() -> Result<(), String> {
    let Some(path) = system_color_emoji_file() else {
        eprintln!("SKIPPED (no color emoji font): the fallback memo test needs one");
        return Ok(());
    };
    let mut db = Database::new();
    db.load_font_file(&path).map_err(|e| e.to_string())?;
    let marked = "🎉\u{301}";
    let mark_drawn = db
        .faces()
        .filter_map(|face| {
            db.with_face_data(face.id, |data, index| {
                FontRef::from_index(data, index as usize).is_some_and(|f| covers(f, marked))
            })
        })
        .any(|covered| covered);
    if mark_drawn {
        eprintln!("SKIPPED (emoji font draws the mark): the test needs a cluster that no color face draws");
        return Ok(());
    }
    let mut atlas = GlyphAtlas::with_database(Arc::new(db));
    assert!(
        atlas.resolve_font(marked).is_none(),
        "no face draws {marked}"
    );
    atlas.fallback_choices.clear();
    let plain = atlas.resolve_font("🎉");
    assert!(
        plain.as_ref().is_some_and(|f| f.is_color()),
        "plain 🎉 must still come from the color face, got {plain:?}"
    );
    Ok(())
}

/// Failing-first: a face whose bytes could not be read (file gone,
/// locked, out of resources) made the resolution fail, and that failure was
/// memoized for the whole process. Here the font file disappears, then
/// comes back: the next resolution must find the color face again.
#[cfg(feature = "system-fonts")]
#[test]
fn a_face_that_failed_to_load_is_not_remembered_as_missing() -> Result<(), String> {
    let Some(path) = system_color_emoji_file() else {
        eprintln!("SKIPPED (no color emoji font): the failed-load test needs one");
        return Ok(());
    };
    let dir = std::env::temp_dir().join(format!("iron-r69-03-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let copy = dir.join("emoji-face.ttf");
    std::fs::copy(&path, &copy).map_err(|e| e.to_string())?;
    let mut db = Database::new();
    db.load_font_file(&copy).map_err(|e| e.to_string())?;
    std::fs::remove_file(&copy).map_err(|e| e.to_string())?;
    let mut atlas = GlyphAtlas::with_database(Arc::new(db));
    let lost = atlas.resolve_font("🎉");
    std::fs::copy(&path, &copy).map_err(|e| e.to_string())?;
    atlas.fallback_choices.clear();
    let back = atlas.resolve_font("🎉");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(lost.is_none(), "the face bytes were unreadable: {lost:?}");
    assert!(
        back.as_ref().is_some_and(|f| f.is_color()),
        "the face is readable again, got {back:?}"
    );
    Ok(())
}

/// Printable ASCII takes a shorter path than the rest; both give the same
/// glyphs. A last word outside ASCII sends the same text down the other one.
#[test]
fn ascii_text_is_shaped_as_the_general_path_shapes_it() {
    let mut atlas = GlyphAtlas::new(256);
    if !atlas.has_primary_font() {
        eprintln!("SKIPPED (no font): shaping needs one");
        return;
    }
    for text in [
        "Selected action 12: move, focus, or transform",
        "office fi fl AV To",
        "42 % (3 + 4) ~ [x]",
    ] {
        let short = atlas.shape_text(text, 16);
        let long = atlas.shape_text(&format!("{text} \u{e9}"), 16);
        assert!(!short.is_empty() && long.len() > short.len());
        for (a, b) in short.iter().zip(&long) {
            assert_eq!(
                (a.glyph_id, a.cluster, a.cluster_end, a.rtl, a.font.key),
                (b.glyph_id, b.cluster, b.cluster_end, b.rtl, b.font.key),
                "{text}"
            );
            assert!((a.advance - b.advance).abs() < 1e-4, "{text}");
        }
    }
}
