//! Layout guide: `FlexContainer` in row and column, scrolling and adaptive scaffold.
//!
//! cargo run -p iron-engine-ui --example guide_layout
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Row: items side by side, with horizontal spacing.
    let mut row = FlexContainer::row();
    row.style = FlexDivStyle::row().with_gap(12.0);
    row.add_child(Md3Button::new("One", ButtonVariant::Filled));
    row.add_child(Md3Button::new("Two", ButtonVariant::Tonal));
    row.add_child(Md3Button::new("Three", ButtonVariant::Outlined));

    // Column with vertical spacing and inner padding.
    let mut column = FlexContainer::col();
    column.style = FlexDivStyle::col().with_gap(16.0).with_padding_all(24.0);
    column.add_child(Md3Text::new("Column with spacing"));
    column.add_child(row);

    // Scrolling: the content can be larger than the available area.
    let scroll = Md3ScrollView::new(column);

    // Adaptive scaffold: the navigation changes shape with the width.
    let scaffold = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("Home", Md3IconPaths::HOME, true),
        NavigationItem::new("Folders", Md3IconPaths::FOLDER, false),
    ]);

    let page = FlexContainer::col().with_child(scroll).with_child(scaffold);

    WinitApp::new("Guide: layout", 800, 900)
        .with_root(Md3ScrollView::new(page))
        .run()
}
