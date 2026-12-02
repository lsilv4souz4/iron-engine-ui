//! Feedback guide: progress, loading indicator, badges and inline alert.
//!
//! cargo run -p iron-engine-ui --example guide_feedback
use iron_engine_ui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Determinate (value from 0.0 to 1.0) and indeterminate.
    let linear = Md3LinearProgressIndicator::determinate("Upload", 0.6);
    let circular = Md3CircularProgressIndicator::indeterminate("Syncing");
    let loading = Md3LoadingIndicator::new("Loading data");

    // Numeric badge on a button.
    let badged = Md3BadgedBox::new(
        Md3Button::new("Messages", ButtonVariant::Tonal),
        BadgeContent::Count(3),
    );

    // Inline alert with a title.
    let alert =
        Md3InlineAlert::new(Severity::Warning, "Disk space below 10%.").with_title("Warning");

    let page = FlexContainer::col()
        .with_child(linear)
        .with_child(circular)
        .with_child(loading)
        .with_child(badged)
        .with_child(alert);

    WinitApp::new("Guide: feedback", 800, 600)
        .with_root(Md3ScrollView::new(page))
        .run()
}
