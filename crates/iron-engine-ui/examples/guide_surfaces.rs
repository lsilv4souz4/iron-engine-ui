//! Surfaces guide: cards, modal dialog, tooltip and snackbar.
//!
//! cargo run -p iron-engine-ui --example guide_surfaces
use iron_engine_ui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Three card variants.
    let elevated = Md3Card::new(CardVariant::Elevated).with_child(Md3Text::new("Elevated card"));
    let filled = Md3Card::new(CardVariant::Filled).with_child(Md3Text::new("Filled card"));
    let outlined = Md3Card::new(CardVariant::Outlined).with_child(Md3Text::new("Outlined card"));

    // Tooltip on a button.
    let tooltip = Md3TooltipBox::new(
        Md3Button::new("Hover here", ButtonVariant::Tonal),
        TooltipContent::plain("Shows a quick hint"),
    );

    // Modal dialog: the controller opens and closes the layer.
    let modal_controller = ModalController::new();
    let open = modal_controller.clone();
    let close = modal_controller.clone();
    let base =
        Md3Button::new("Open dialog", ButtonVariant::Filled).with_on_click(move || open.open());
    let dialog_body = FlexContainer::col()
        .with_child(Md3Text::new("Discard draft?"))
        .with_child(
            Md3Button::new("Cancel", ButtonVariant::Text).with_on_click(move || close.close()),
        );
    let modal = Md3Modal::new(base, dialog_body, modal_controller)
        .with_title("Confirmation")
        .with_light_dismiss(true);

    // Snackbar: short message with an optional action.
    let snackbar_controller = SnackbarController::new();
    let feedback = snackbar_controller.clone();
    let show = Md3Button::new("Delete file", ButtonVariant::Outlined).with_on_click(move || {
        feedback.show(SnackbarMessage::new("File deleted").with_action("Undo"));
    });
    let snackbar = Md3Snackbar::new(snackbar_controller);

    let page = FlexContainer::col()
        .with_child(elevated)
        .with_child(filled)
        .with_child(outlined)
        .with_child(tooltip)
        .with_child(modal)
        .with_child(show)
        .with_child(snackbar);

    WinitApp::new("Guide: surfaces", 800, 900)
        .with_root(Md3ScrollView::new(page))
        .run()
}
