//! Embedded fonts (Geist default, Roboto), variable axes and
//! optical sizing (tracking/weight by size) configurable by the theme.
//!
//! Without the `font-geist`/`font-roboto` features (`--no-default-features`) the
//! tests that depend on the embedded faces return early.

use crate::support;
use support::*;

use iron_engine_ui::prelude::*;
use iron_engine_ui::text::atlas::face_family_name;
use iron_engine_ui::text::font_system::{builtin_families, EmbeddedFamily};
use iron_engine_ui::text::layout::TextLayout;
use iron_engine_ui::text::{FontSourceConfig, GlyphAtlas};

fn has(family: EmbeddedFamily) -> bool {
    builtin_families().contains(&family)
}

fn embedded_only() -> FontSourceConfig {
    FontSourceConfig {
        system_fonts: false,
        registered_embedded_fonts: false,
        embedded: Vec::new(),
        builtin_fonts: true,
    }
}

fn atlas_with(settings: &FontSettings) -> GlyphAtlas {
    let mut atlas = GlyphAtlas::new(1024);
    atlas.set_font_settings(settings);
    atlas
}

fn flat(weight: u16) -> FontSettings {
    FontSettings {
        weight,
        optical: OpticalSizing::disabled(),
        ..FontSettings::default()
    }
}

#[test]
fn default_family_is_geist() {
    assert_eq!(DesignConfig::default().font.family, FontFamily::Geist);
    assert_eq!(
        ThemeManager::default().font_settings().family,
        FontFamily::Geist
    );
    if !has(EmbeddedFamily::Geist) {
        eprintln!("SKIPPED (no Geist font): the primary face cannot be checked");
        return;
    }
    // Even with system fonts installed, the embedded Geist is the primary face.
    let atlas = GlyphAtlas::new(1);
    assert_eq!(atlas.primary_family_name().as_deref(), Some("Geist"));
    let face = TextLayout::primary_face().map(|f| face_family_name(&f));
    assert_eq!(face.flatten().as_deref(), Some("Geist"));
}

#[test]
fn fallback_order_is_family_then_other_embedded_then_system() {
    if !has(EmbeddedFamily::Geist) || !has(EmbeddedFamily::Roboto) {
        eprintln!("SKIPPED (no Geist or Roboto font): the fallback order needs both");
        return;
    }
    let name = |settings: &FontSettings| atlas_with(settings).primary_family_name();
    let roboto = FontSettings {
        family: FontFamily::Roboto,
        ..FontSettings::default()
    };
    assert_eq!(name(&roboto).as_deref(), Some("Roboto"));
    let missing = FontSettings {
        family: FontFamily::Named("Família Que Não Existe".into()),
        ..FontSettings::default()
    };
    assert_eq!(name(&missing).as_deref(), Some("Geist"));

    // A character Geist lacks is drawn by Roboto before any system face.
    let geist = GlyphAtlas::with_font_config(1, embedded_only());
    let probe = ['Ω', 'Ж', 'ő', 'ά', 'ђ', 'ǅ', 'Ѣ'].into_iter().find(|ch| {
        let mut only_roboto = GlyphAtlas::with_font_config(1, embedded_only());
        only_roboto.set_font_settings(&roboto);
        let text = ch.to_string();
        let geist_has = geist
            .primary_face()
            .is_some_and(|f| f.font_ref().charmap().map(*ch) != 0);
        !geist_has
            && only_roboto
                .shape_text(&text, 14)
                .iter()
                .all(|g| g.glyph_id != 0)
    });
    if let Some(ch) = probe {
        let mut atlas = GlyphAtlas::new(1);
        let glyphs = atlas.shape_text(&ch.to_string(), 14);
        let family = glyphs.first().and_then(|g| face_family_name(&g.font));
        assert_eq!(family.as_deref(), Some("Roboto"), "{ch}");
    }

    // Without the embedded families and without system fonts: no face at all.
    let none = GlyphAtlas::with_font_config(
        1,
        FontSourceConfig {
            builtin_fonts: false,
            ..embedded_only()
        },
    );
    assert!(!none.has_primary_font());
}

#[test]
fn weight_axis_changes_advances_and_outlines_without_synthetic_bold() -> Result<(), String> {
    if !has(EmbeddedFamily::Geist) {
        eprintln!("SKIPPED (no Geist font): the weight axis test needs it");
        return Ok(());
    }
    let text = "Hamburgefonstiv";
    let mut regular = atlas_with(&flat(400));
    let mut bold = atlas_with(&flat(700));
    let a = regular.shape_text(text, 20);
    let b = bold.shape_text(text, 20);
    // Same glyphs (one face, no emboldening pass), another instance of the face.
    assert_eq!(
        a.iter().map(|g| g.glyph_id).collect::<Vec<_>>(),
        b.iter().map(|g| g.glyph_id).collect::<Vec<_>>()
    );
    let (ga, gb) = (a.first().ok_or("glyph")?, b.first().ok_or("glyph")?);
    // Same file bytes (shared process-wide), different variable instance.
    assert!(ga.font.data().same(gb.font.data()));
    assert_ne!(ga.font.coords(), gb.font.coords());
    let wa = ga.font.axis_value(b"wght").ok_or("wght")?;
    let wb = gb.font.axis_value(b"wght").ok_or("wght")?;
    assert!(
        (wa - 400.0).abs() < 1.0 && (wb - 700.0).abs() < 1.0,
        "{wa} {wb}"
    );
    let width = |glyphs: &[iron_engine_ui::text::atlas::ShapedGlyph]| -> f32 {
        glyphs.iter().map(|g| g.advance).sum()
    };
    assert!(width(&b) > width(&a) * 1.02, "{} {}", width(&a), width(&b));

    // Ink: the 700 instance rasterizes a heavier 'H' outline.
    let ink = |atlas: &mut GlyphAtlas, glyph| -> Result<f32, String> {
        let cached = atlas
            .get_or_rasterize_shaped_px(glyph, 40.0)
            .ok_or("raster")?;
        let [u0, v0, u1, v1] = cached.uv_bounds;
        let (w, h) = (atlas.width as f32, atlas.height as f32);
        let mut sum = 0.0;
        for y in (v0 * h) as usize..(v1 * h) as usize {
            for x in (u0 * w) as usize..(u1 * w) as usize {
                sum += f32::from(atlas.pixels[y * atlas.width as usize + x]);
            }
        }
        Ok(sum)
    };
    let (ia, ib) = (ink(&mut regular, ga)?, ink(&mut bold, gb)?);
    assert!(ib > ia * 1.2, "ink {ia} vs {ib}");
    Ok(())
}

fn per_em(size: u32) -> f32 {
    TextLayout::shape("Hamburgefonstiv", size).width / size as f32
}

#[test]
fn tracking_curve_is_monotonic_and_applied_per_size() {
    let optical = OpticalSizing::default();
    let mut last = f32::INFINITY;
    for size in 10..=57 {
        let tracking = optical.tracking_em(size as f32);
        assert!(tracking <= last);
        last = tracking;
    }
    if !has(EmbeddedFamily::Geist) {
        eprintln!("SKIPPED (no Geist font): the measured tracking needs it");
        return;
    }
    TextLayout::set_font_settings(&flat(400));
    let (flat_small, flat_large) = (per_em(11), per_em(34));
    assert!(
        (flat_small / flat_large - 1.0).abs() < 0.005,
        "without optical: {flat_small} vs {flat_large}"
    );
    TextLayout::set_font_settings(&FontSettings::default());
    let (small, large) = (per_em(11), per_em(34));
    // 15 clusters: +0.0055 em at 11 px, -0.022 em at 34 px, plus weight.
    assert!(small > flat_small && large < flat_large);
    assert!(small / large > 1.03, "{small} vs {large}");
}

#[test]
fn layout_caches_follow_family_and_optical_changes() {
    if !has(EmbeddedFamily::Geist) || !has(EmbeddedFamily::Roboto) {
        eprintln!("SKIPPED (no Geist or Roboto font): the cache test needs both");
        return;
    }
    let text = "Configuração de fontes";
    TextLayout::set_font_settings(&FontSettings::default());
    let geist = TextLayout::shape(text, 16).width;
    let revision = TextLayout::font_revision();
    // Unchanged settings: no revision bump, cache hit.
    assert!(!TextLayout::set_font_settings(&FontSettings::default()));
    assert_eq!(TextLayout::font_revision(), revision);
    TextLayout::reset_cache_stats();
    assert_eq!(TextLayout::shape(text, 16).width, geist);
    assert_eq!(TextLayout::cache_stats().hits, 1);

    let roboto = FontSettings {
        family: FontFamily::Roboto,
        ..FontSettings::default()
    };
    assert!(TextLayout::set_font_settings(&roboto));
    assert_ne!(TextLayout::font_revision(), revision);
    let other = TextLayout::shape(text, 16).width;
    assert_ne!(other, geist);
    let flat_roboto = FontSettings {
        optical: OpticalSizing::disabled(),
        ..roboto
    };
    let before = TextLayout::font_revision();
    assert!(TextLayout::set_font_settings(&flat_roboto));
    assert_ne!(TextLayout::font_revision(), before);
    assert_ne!(TextLayout::shape(text, 16).width, other);
    // Wrap results are keyed on the settings too: a width that fits the flat
    // Roboto line exactly does not fit the wider default Geist line.
    let roboto_width = TextLayout::shape(text, 16).width;
    let wrap = |width| iron_engine_ui::text::layout::wrap_line_count(text, 16, width);
    assert_eq!(wrap(roboto_width), 1);
    assert!(TextLayout::set_font_settings(&FontSettings::default()));
    assert_eq!(TextLayout::shape(text, 16).width, geist);
    assert_eq!(wrap(roboto_width), if geist > roboto_width { 2 } else { 1 });
}

#[test]
fn theme_setters_bump_revision_and_reach_the_shaper_through_a_frame() {
    let mut theme = ThemeManager::default();
    let revision = theme.revision();
    theme.set_font_family(FontFamily::Geist);
    assert_eq!(
        theme.revision(),
        revision,
        "the same value does not change the revision"
    );
    theme.set_font_family(FontFamily::Roboto);
    assert_ne!(theme.revision(), revision);
    let revision = theme.revision();
    theme.set_optical_sizing(OpticalSizing::disabled());
    assert_ne!(theme.revision(), revision);
    let config = DesignConfig::default()
        .with_font_family(FontFamily::Named("Inter".into()))
        .with_optical_sizing(OpticalSizing::disabled())
        .with_font_weight(1200);
    assert_eq!(config.font.weight, 900);

    let mut root: Box<dyn Widget> = Box::new(Md3Text::new("Typography"));
    let _ = Frame::draw_with(&mut root, 200.0, 60.0, &theme);
    assert_eq!(TextLayout::font_settings(), *theme.font_settings());
    // Idle: another frame with the same theme does not touch the font revision.
    let font_revision = TextLayout::font_revision();
    let _ = Frame::draw_with(&mut root, 200.0, 60.0, &theme);
    assert_eq!(TextLayout::font_revision(), font_revision);
}
