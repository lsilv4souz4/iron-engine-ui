//! An emoji and a Chinese character open only the two fonts that draw them,
//! and Windows' own fonts are mapped, not copied. In its own process: the
//! open files are the process's.
use iron_engine_core::text::{font_system::open_system_fonts, GlyphAtlas};

#[test]
fn only_the_chosen_fonts_are_opened_and_windows_ones_are_not_copied() {
    let app = iron_host_winit::WinitApp::new("fonts", 100, 100);
    let mut atlas = GlyphAtlas::new(64);
    let (before, _) = open_system_fonts();
    let emoji = atlas.shape_text("🎉", 32);
    let chinese = atlas.shape_text("漢", 32);
    let (files, copied) = open_system_fonts();
    eprintln!("{before} files before, {files} after, {copied} bytes copied");
    if !cfg!(windows) {
        eprintln!("SKIPPED (not Windows): the font files are the ones Windows ships");
        return;
    }
    assert!(emoji.iter().all(|g| g.font.is_color() && g.glyph_id != 0));
    assert!(chinese.iter().all(|g| g.glyph_id != 0));
    assert!(!emoji.is_empty() && !chinese.is_empty());
    assert!(files <= before + 2, "{files} files for two characters");
    assert_eq!(copied, 0);
    drop(app);
}
