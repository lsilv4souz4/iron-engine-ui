//! "App parts" page: empty state, name/value list, shortcut keys, copy button
//! and status bar. Composes public APIs only.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::core::keyboard::{KeyChord, KeyCode, KeyPlatform};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("app_parts",build_app_parts_demo,GallerySection::Components,"Screen patterns","App parts","Empty state, name/value list, drawn shortcut keys, copy button and status bar.","let empty = Md3EmptyState::new(\"No files\")\n    .with_text(\"Drag files here.\")\n    .with_primary_action(\"New file\", || {});\nlet info = Md3DescriptionList::new().with_entry(\"Size\", \"1.2 MB\");\nlet copy = Md3CopyButton::new(\"sk-live-123\");\nlet keys = Md3Kbd::parse(\"Ctrl+Shift+P\")?;\nlet bar = Md3StatusBar::new().with_trailing(StatusItem::text(\"Ln 1, Col 1\"));");

fn row(gap: f32) -> FlexContainer {
    let mut row = crate::demos::common::wrap_row(gap);
    row.style.align_items = Some(iron_engine_ui::layout::AlignItems::Center);
    row
}

fn empty_states() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.add_child(
        Md3EmptyState::new(tr("No files"))
            .with_icon("folder_open")
            .with_text(tr("Drag files here or create a new one."))
            .with_primary_action(tr("New file"), || {})
            .with_secondary_action(tr("Import"), || {}),
    );
    col.add_child(
        Md3EmptyState::new(tr("No results"))
            .with_variant(EmptyStateVariant::Inline)
            .with_icon("search_off")
            .with_text(tr("Try another search.")),
    );
    col
}

fn description_list() -> Md3DescriptionList {
    Md3DescriptionList::new()
        .with_entry(tr("Name"), "quarterly-report.pdf")
        .with_entry(tr("Size"), "1.2 MB")
        .with_entry(tr("Modified"), "November 4, 2026, 10:42")
        .with_entry(tr("Location"), "Documents/Finance")
        .with_dividers(true)
}

fn keycaps() -> FlexContainer {
    let chord = KeyChord::new(KeyCode::P).ctrl().shift();
    let mut col = FlexContainer::col();
    col.style.gap_row = iron_engine_ui::css::values::CssValue::Dp(8.0);
    let mut other = row(12.0);
    other.add_child(Label::new(tr("Windows, Linux and web:")));
    other.add_child(Md3Kbd::new(chord).with_platform(KeyPlatform::Other));
    col.add_child(other);
    let mut mac = row(12.0);
    mac.add_child(Label::new(tr("macOS:")));
    mac.add_child(Md3Kbd::new(chord).with_platform(KeyPlatform::Mac));
    col.add_child(mac);
    col
}

fn copy_buttons() -> FlexContainer {
    let mut r = row(16.0);
    r.add_child(Label::new(tr("API key: sk-live-123")));
    r.add_child(Md3CopyButton::new("sk-live-123").with_label(tr("Copy API key")));
    r.add_child(
        Md3CopyButton::new("https://example.com/invite/42")
            .with_label(tr("Copy link"))
            .with_label_visible(true),
    );
    r
}

fn status_bar() -> Md3StatusBar {
    Md3StatusBar::new()
        .with_leading(StatusItem::icon_with_text("cloud_done", tr("Saved")))
        .with_leading(StatusItem::text("main"))
        .with_center(StatusItem::progress(0.6))
        .with_trailing(StatusItem::text("Ln 12, Col 4"))
        .with_trailing(StatusItem::button("UTF-8", || {}))
        .with_separators(true)
}

/// The bar at the narrowest width that shows every item: on a phone the reader
/// slides it sideways.
fn status_bar_strip() -> impl Widget {
    const EVERY_ITEM_DP: f32 = 420.0;
    let mut strip = FlexContainer::col();
    strip.style.width = CssValue::Percent(100.0);
    strip.style.min_width = CssValue::Dp(EVERY_ITEM_DP);
    strip.add_child(status_bar());
    crate::demos::common::wide_control(strip)
}

/// One column with the five components of the page.
pub fn build_app_parts_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Label::new(tr(
        "Parts almost every app uses: empty state, name/value details, shortcuts, copy and status bar.",
    )));
    col.add_child(section(tr("Empty state"), "", empty_states()));
    col.add_child(section(tr("Name/value list"), "", description_list()));
    col.add_child(section(tr("Shortcut keys"), "", keycaps()));
    col.add_child(section(tr("Copy button"), "", copy_buttons()));
    col.add_child(section(tr("Status bar"), "", status_bar_strip()));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_shows_the_five_components() {
        let mut root = build_app_parts_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        let texts: Vec<&str> = f.text.iter().map(|t| t.text.as_str()).collect();
        for expected in ["No files", "quarterly-report.pdf", "Ctrl", "Saved", "UTF-8"] {
            assert!(texts.contains(&expected), "{expected}: {texts:?}");
        }
    }
}
