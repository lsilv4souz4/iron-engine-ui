//! Buttons guide: `Md3Button` (variants), `Md3IconButton`, `Md3Fab` and `Md3SegmentedButton`.
//!
//! cargo run -p iron-engine-ui --example guide_buttons
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A Signal exposes the state; the click writes to it and the host redraws on its own.
    let status = Md3Text::new("Clicks: 0");
    let label = status.signal();
    let count = Signal::new(0u32);

    // Five variants of Md3Button.
    let variants = FlexContainer::row()
        .with_child(Md3Button::new("Filled", ButtonVariant::Filled))
        .with_child(Md3Button::new("Elevated", ButtonVariant::Elevated))
        .with_child(Md3Button::new("Tonal", ButtonVariant::Tonal))
        .with_child(Md3Button::new("Outlined", ButtonVariant::Outlined))
        .with_child(Md3Button::new("Text", ButtonVariant::Text));

    // Button with an action and a disabled button.
    let actions = FlexContainer::row()
        .with_child(
            Md3Button::new("Increment", ButtonVariant::Filled).with_on_click(move || {
                count.update(|c| *c += 1);
                label.set(format!("Clicks: {}", count.get()));
            }),
        )
        .with_child(Md3Button::new("Disabled", ButtonVariant::Tonal).with_disabled(true));

    // Icon buttons: the accessible name is required.
    let icons = FlexContainer::row()
        .with_child(Md3IconButton::new(Md3IconPaths::FAVORITE, "Favorite"))
        .with_child(
            Md3IconButton::new(Md3IconPaths::SETTINGS, "Settings")
                .with_variant(IconButtonVariant::Filled)
                .with_size(IconButtonSize::Medium),
        )
        .with_child(
            Md3IconButton::new(Md3IconPaths::DELETE, "Delete")
                .with_variant(IconButtonVariant::Outlined)
                .with_disabled(true),
        );

    // Floating action button.
    let fab = Md3Fab::regular(Md3IconPaths::ADD, "New document");

    // Segmented: between 2 and 5 segments; single selection.
    let segmented = Md3SegmentedButton::new(
        "View mode",
        vec![
            SegmentedButtonSegment::new("Day"),
            SegmentedButtonSegment::new("Week"),
            SegmentedButtonSegment::new("Month"),
        ],
        SegmentedButtonMode::Single,
    )?
    .with_selected_indices(vec![0]);

    let page = FlexContainer::col()
        .with_child(status)
        .with_child(variants)
        .with_child(actions)
        .with_child(icons)
        .with_child(segmented)
        .with_child(fab);

    WinitApp::new("Guide: buttons", 800, 600)
        .with_root(Md3ScrollView::new(page))
        .run()
}
