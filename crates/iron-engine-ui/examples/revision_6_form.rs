//! Public consumer: cargo run -p iron-engine-ui --example revision_6_form
use iron_engine_ui::{core::diagnostics::UiDiagnostics, prelude::*};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut fields = FlexContainer::col();
    fields.style = FlexDivStyle::col().with_gap(16.0).with_padding_all(24.0);
    fields.add_child(Md3TextField::new("Full name").with_placeholder("Type your name"));
    let mut email = Md3TextField::new("Email (required)")
        .with_required(true)
        .with_value("invalid-email");
    email.validate_email();
    fields.add_child(email);
    fields.add_child(Md3Select::new("Rust edition", ["2024", "2021", "2018"]));
    fields.add_child(Md3CodeEditor::from_text(
        "fn main() {\n    println!(\"Hello!\");\n}",
    ));
    fields.add_child(Md3CodeEditor::from_text("// Read-only").with_readonly(true));
    // Snapshot/export can be performed by a consumer outside the frame path.
    // These stamps measure receipt → submit, not input hardware → display pixels.
    let diagnostics = UiDiagnostics::new(2048);
    WinitApp::new("Iron Engine UI · Public form", 800, 600)
        .with_diagnostics(diagnostics.clone())
        .with_root(Md3ScrollView::new(fields))
        .run()?;
    for sample in diagnostics.snapshot() {
        println!(
            "event={} class={:?} receive_to_submit={:?}",
            sample.event_id,
            sample.class,
            sample.receive_to_submit()
        );
    }
    Ok(())
}
