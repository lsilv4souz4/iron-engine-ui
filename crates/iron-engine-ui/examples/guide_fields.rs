//! Fields guide: text, number, password, select, autocomplete, checkbox, switch, radio and slider.
//!
//! cargo run -p iron-engine-ui --example guide_fields
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let text = Md3TextField::new("Full name")
        .with_placeholder("Type your name")
        .with_leading_icon(Md3IconPaths::PERSON)
        .with_supporting_text("As it appears in documents")
        .with_required(true);

    let number = Md3NumberField::new("Quantity", 3.0)
        .with_range(0.0, 10.0)
        .with_step(1.0)
        .with_suffix("pcs");

    let password = Md3PasswordField::new("Password").with_supporting_text("At least 8 characters");

    let select = Md3Select::new("Rust edition", ["2024", "2021", "2018"]);

    let autocomplete = Md3Autocomplete::new("City").with_placeholder("Type to search");

    let checkbox = Md3Checkbox::new(CheckState::Checked).with_label("I accept the terms");
    let switch = Md3Switch::new(true).with_label("Notifications");

    let radios = FlexContainer::col()
        .with_child(Md3RadioButton::new("Small").with_selected(true))
        .with_child(Md3RadioButton::new("Medium"))
        .with_child(Md3RadioButton::new("Large").with_disabled(true));

    let slider = Md3Slider::new("Volume", 0.0, 100.0, 40.0).with_steps(10);

    let form = FlexContainer::col()
        .with_child(text)
        .with_child(number)
        .with_child(password)
        .with_child(select)
        .with_child(autocomplete)
        .with_child(checkbox)
        .with_child(switch)
        .with_child(radios)
        .with_child(slider);

    WinitApp::new("Guide: fields", 800, 900)
        .with_root(Md3ScrollView::new(form))
        .run()
}
