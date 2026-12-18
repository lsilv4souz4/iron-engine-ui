//! App-F2: drag files from the system into the window. `FileDropTarget` gathers the
//! files of one gesture into a batch (`on_drop`, once per gesture) and
//! `WinitApp::with_on_file_drop` receives the same batch at window level.
//!
//! cargo run -p iron-engine-ui --example file_drop
use iron_engine_ui::core::file_drop::{ExtensionFilter, FileDropBatch};
use iron_engine_ui::prelude::*;

/// List text: names, sizes (when the host supplied the content), rejected files and position.
fn describe(batch: &FileDropBatch) -> String {
    let mut out = String::new();
    if batch.files.is_empty() {
        out.push_str("No file accepted.\n");
    }
    for file in &batch.files {
        match &file.bytes {
            Some(bytes) => out.push_str(&format!("{} ({} bytes)\n", file.name, bytes.len())),
            None => out.push_str(&format!("{}\n", file.name)),
        }
    }
    out.push_str(&format!("Recusados: {}\n", batch.rejected.len()));
    out.push_str(&format!(
        "Position: {:.0}, {:.0}",
        batch.position.x, batch.position.y
    ));
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let status = Md3Text::new("Drag .mp4 or .mov files onto the window.");
    let listing = status.signal();

    let body = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_gap(12.0)
            .with_padding_all(16.0),
    )
    .with_child(Md3Text::heading("Soltar arquivos"))
    .with_child(status);

    // The whole root is the drop zone; only mp4 and mov are accepted.
    let root = FileDropTarget::new(body)
        .with_file_extensions(["mp4", "mov"])
        .with_on_drop(move |batch, _info| {
            listing.set(describe(batch));
        });

    WinitApp::new("Iron Engine UI · Soltar arquivos", 800, 600)
        .with_file_drop_filter(ExtensionFilter::of(["mp4", "mov"]))
        .with_on_file_drop(|_app, batch| {
            println!(
                "on_file_drop: {} accepted, {} rejected, position {:?}",
                batch.files.len(),
                batch.rejected.len(),
                batch.position
            );
        })
        .with_root(root)
        .run()
}
