//! Lists guide: `Md3List` with items, filter chips and accordion.
//!
//! cargo run -p iron-engine-ui --example guide_lists
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // List with a title and supporting text on each item; single selection.
    let list = Md3List::new(
        "Contacts",
        vec![
            ListItem::new("Ana Souza").with_supporting("Designer"),
            ListItem::new("Bruno Lima").with_supporting("Engineer"),
            ListItem::new("Carla Dias")
                .with_supporting("Manager")
                .with_disabled(true),
        ],
    )
    .with_selection(ListSelection::Single)
    .with_selected_indices(vec![0]);

    // Filter chips (selectable) and action chips.
    let chips = FlexContainer::row()
        .with_child(
            Md3Chip::new("Favorites")
                .with_kind(ChipKind::Filter)
                .with_selected(true),
        )
        .with_child(Md3Chip::new("Recent").with_kind(ChipKind::Filter))
        .with_child(
            Md3Chip::new("Add")
                .with_kind(ChipKind::Assist)
                .with_leading_icon(Md3IconPaths::ADD),
        );

    // Accordion: one section open at a time.
    let accordion = Md3Accordion::new(vec![
        AccordionItem::new("About", Md3Text::new("Text of the first section.")).with_expanded(true),
        AccordionItem::new("Privacy", Md3Text::new("Text of the second section.")),
    ])
    .with_exclusive(true);

    let page = FlexContainer::col()
        .with_child(list)
        .with_child(chips)
        .with_child(accordion);

    WinitApp::new("Guide: lists", 800, 900)
        .with_root(Md3ScrollView::new(page))
        .run()
}
