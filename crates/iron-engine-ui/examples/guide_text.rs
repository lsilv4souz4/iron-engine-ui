//! Text guide: `Md3Text`, `Md3RichText` (assembled document) and `Md3Markdown`.
//!
//! cargo run -p iron-engine-ui --example guide_text
use iron_engine_ui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Plain text with a heading and selectable text.
    let titulo = Md3Text::new("Interface text").with_heading_level(1);
    let corpo = Md3Text::new("An example paragraph.").with_selectable(true);

    // Rich document assembled from blocks and styled spans.
    let documento = RichText::from_blocks([
        RichBlock::heading(2, [RichSpan::new("Summary")]),
        RichBlock::paragraph([
            RichSpan::new("Text with "),
            RichSpan::new("bold").bold(),
            RichSpan::new(" and "),
            RichSpan::new("code").code(),
            RichSpan::new("."),
        ]),
        RichBlock::bullet([RichSpan::new("First item")]),
        RichBlock::quote([RichSpan::new("A short quote.")]),
    ]);
    let rico = Md3RichText::new(documento);

    // Full Markdown rendered by the widget.
    let markdown =
        Md3Markdown::new("# Notes\n\nList:\n\n- one\n- two\n\n```rust\nfn main() {}\n```\n");

    let page = FlexContainer::col()
        .with_child(titulo)
        .with_child(corpo)
        .with_child(rico)
        .with_child(markdown);

    WinitApp::new("Guide: text", 800, 900)
        .with_root(Md3ScrollView::new(page))
        .run()
}
