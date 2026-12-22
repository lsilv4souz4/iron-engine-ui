//! Root README example: form whose button updates a text through a `Signal`.
//!
//! cargo run --release -p iron-engine-ui --example readme_quickstart
use iron_engine_ui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The text exposes its Signal; the button writes to it and the host redraws on its own.
    let status = Md3Text::new("Counter: 0");
    let label = status.signal();
    let count = Signal::new(0u32);

    let form = FlexContainer::col()
        .with_child(Md3TextField::new("User name"))
        .with_child(Md3Switch::new(true))
        .with_child(
            Md3Button::new("Increment", ButtonVariant::Filled).with_on_click(move || {
                count.update(|c| *c += 1);
                label.set(format!("Counter: {}", count.get()));
            }),
        )
        .with_child(status);

    WinitApp::new("My MD3 app", 800, 600)
        .with_root(Md3ScrollView::new(form))
        .run()
}
