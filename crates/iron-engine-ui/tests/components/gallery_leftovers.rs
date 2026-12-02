//! Gallery leftovers. The SEARCH icon of the "Search" buttons is
//! rasterized (the path must pass Zeno's validation).

use iron_engine_ui::text::GlyphAtlas;
use md3_icons::Md3IconPaths;

#[test]
fn search_icon_rasterizes_with_ink() -> Result<(), String> {
    let mut atlas = GlyphAtlas::new(512);
    for size in [18, 24, 48] {
        let glyph = atlas
            .get_or_rasterize_icon(Md3IconPaths::SEARCH, size)
            .ok_or(format!("SEARCH did not rasterize at {size}"))?;
        let px = (glyph.uv_bounds[0] * atlas.width as f32).round() as u32;
        let py = (glyph.uv_bounds[1] * atlas.height as f32).round() as u32;
        let ink: u32 = (0..size)
            .flat_map(|y| (0..size).map(move |x| (x, y)))
            .map(|(x, y)| u32::from(atlas.pixels[((py + y) * atlas.width + px + x) as usize]))
            .sum();
        assert!(ink > 255 * size, "SEARCH without ink at {size}: {ink}");
    }
    Ok(())
}
