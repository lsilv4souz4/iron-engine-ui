//! "Diff" page: compares two versions of a text, side by side or inline, with
//! syntax highlighting and unchanged stretches collapsed. Only composes public
//! APIs.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("diff_view",build_diff_view_demo,GallerySection::Components,"Documents and code","Diff","Side-by-side or inline diffs, highlighted words, collapsed stretches and F7 between changes.","let view = Md3DiffView::from_texts(before, after)\n    .with_mode(DiffMode::SideBySide)\n    .with_language(Language::Rust);");

const OLD: &str = "fn greeting(name: &str) -> String {
    format!(\"Hello, {name}\")
}

fn main() {
    let name = \"Ana\";
    println!(\"{}\", greeting(name));
    // end
}

fn sum(a: i32, b: i32) -> i32 {
    a + b
}

fn double(x: i32) -> i32 {
    x * 2
}
";

const NEW: &str = "fn greeting(name: &str, hour: u8) -> String {
    let period = if hour < 12 { \"Good morning\" } else { \"Good afternoon\" };
    format!(\"{period}, {name}\")
}

fn main() {
    let name = \"Ana\";
    println!(\"{}\", greeting(name, 9));
    // end
}

fn sum(a: i32, b: i32) -> i32 {
    a + b
}

fn double(x: i32) -> i32 {
    x * 2
}
";

/// Long lines: they scroll sideways (Shift+wheel, horizontal wheel, Left/Right,
/// the bar below or dragging the line numbers).
const LONG_OLD: &str = "[server]
address = \"0.0.0.0\"
port = 8080
allowed_origins = [\"https://app.example.com\", \"https://dashboard.example.com\", \"http://localhost:3000\"]
maintenance_message = \"The system is under scheduled maintenance between 2am and 4am; during this period submissions are queued and processed as soon as the service is back.\"

[database]
url = \"postgres://app@db.internal:5432/production?sslmode=require&application_name=main-server&connect_timeout=10\"
connections = 20
";
const LONG_NEW: &str = "[server]
address = \"0.0.0.0\"
port = 8443
allowed_origins = [\"https://app.example.com\", \"https://dashboard.example.com\", \"https://partners.example.com\"]
maintenance_message = \"The system is under scheduled maintenance between 1am and 3am; during this period submissions are queued and processed in order as soon as the service is back.\"

[database]
url = \"postgres://app@db.internal:5432/production?sslmode=verify-full&application_name=main-server&connect_timeout=5\"
connections = 32
";

pub fn build_diff_view_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Label::new(
        tr("Use the toolbar buttons or F7 / Shift+F7 to jump between changes. Drag over the code to select it, then Ctrl+C (or right-click) to copy."),
    ));
    col.add_child(section(
        tr("Side by side"),
        "",
        Md3DiffView::from_texts(OLD, NEW)
            .with_mode(DiffMode::SideBySide)
            .with_language(Language::Rust)
            .with_height(360.0),
    ));
    col.add_child(section(
        tr("Inline"),
        "",
        Md3DiffView::from_texts(OLD, NEW)
            .with_mode(DiffMode::Inline)
            .with_language(Language::Rust)
            .with_height(360.0),
    ));
    col.add_child(section(
        tr("Long lines"),
        tr("Shift+wheel, the horizontal wheel, the arrow keys or the bar below scroll the code sideways; the line numbers stay in place."),
        Md3DiffView::from_texts(LONG_OLD, LONG_NEW)
            .with_mode(DiffMode::Inline)
            .with_height(280.0),
    ));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_shows_the_changed_lines() {
        let mut root = build_diff_view_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        let texts: Vec<&str> = f.text.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.iter().any(|t| t.contains("period")), "{texts:?}");
        // The long-line sample is on the page.
        assert!(texts.iter().any(|t| t.contains("Long lines")), "{texts:?}");
    }

    #[test]
    fn the_long_line_sample_scrolls_sideways() {
        use crate::demos::common::test_frame::find_id;
        use iron_engine_ui::text::layout::TextLayout;
        // Unit tests have no system font: measure with Roboto.
        let roboto = iron_engine_ui::text::font_system::EmbeddedFamily::Roboto
            .bytes()
            .unwrap_or_default();
        assert!(TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0).is_ok());
        let mut root = build_diff_view_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        let long = find_id::<Md3DiffView>(root.as_ref(), |v| v.max_scroll_x() > 0.0);
        assert!(long.is_some(), "a sample wider than its view");
    }
}
