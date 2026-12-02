//! Independent consumer: cargo run -p iron-engine-ui --example picker_toolbox
use iron_engine_ui::prelude::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut page = FlexContainer::col();
    page.style = page.style.with_gap(16.0).with_padding_all(24.0);
    page.add_child(Md3Text::heading("Adaptive picker"));
    page.add_child(Md3Text::new(
        "Resize the window; the swatches and labels rearrange.",
    ));
    let output = Md3Text::new("Select a color");
    let value = output.signal();
    page.add_child(
        Md3ColorPicker::default()
            .with_on_color_changed(move |color| value.set(color.argb().to_hex())),
    );
    page.add_child(output);
    let name = Md3Text::new("Type in the field");
    page.add_child(StateObserver::for_text(
        Md3TextField::new("Name"),
        &name,
        |field| field.value().to_owned(),
    ));
    page.add_child(name);
    WinitApp::new("Iron Engine UI · Picker toolbox", 800, 700)
        .with_root(Md3ScrollView::new(page))
        .run()
}
