//! An app whose embedded font covers its text never reads the system's fonts;
//! the first character it lacks does. In its own process: both are global.
#![cfg(feature = "font-geist")]

use iron_engine_ui::text::{install_font_discovery, FontDiscovery, FontSystem, GlyphAtlas};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

static READS: AtomicUsize = AtomicUsize::new(0);

struct Counted;
impl FontDiscovery for Counted {
    fn load_system_fonts(&self, _db: &mut fontdb::Database) {
        READS.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn system_fonts_are_read_only_for_text_the_embedded_font_lacks() {
    assert!(install_font_discovery(Arc::new(Counted)).is_ok());
    let mut atlas = GlyphAtlas::new(64);
    let _measurer = FontSystem::new();
    assert_eq!(atlas.primary_family_name().as_deref(), Some("Geist"));
    let plain = atlas.shape_text("Olá, ação! 123 — “ok”", 16);
    assert!(plain.iter().all(|glyph| glyph.glyph_id != 0));
    assert_eq!(READS.load(Ordering::SeqCst), 0, "read with no need");
    atlas.shape_text("漢", 16);
    atlas.shape_text("字", 16);
    assert_eq!(READS.load(Ordering::SeqCst), 1, "read once, when needed");
}
