//! Background work started by a component belongs to the component: it goes
//! through a `TaskScope` (dropping the widget, or asking for something new,
//! cancels what was queued) instead of the unowned `spawn_with`. A detached
//! job stays possible where it is meant, marked with a `detached:` comment
//! that says why, in the three lines above the call.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

// Reads the sources as text: native only.
#[cfg(not(target_arch = "wasm32"))]
#[path = "support/source.rs"]
mod source;

#[cfg(not(target_arch = "wasm32"))]
use source::{rs_files, Source};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

/// Crates whose widgets start background work.
#[cfg(not(target_arch = "wasm32"))]
const COMPONENT_CRATES: [&str; 5] = [
    "iron-controls",
    "iron-components",
    "iron-components-data",
    "iron-components-document",
    "md3-charts",
];

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn components_own_their_background_work() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut offenders = Vec::new();
    for name in COMPONENT_CRATES {
        let files = rs_files(&crates.join(name).join("src"));
        assert!(!files.is_empty(), "{name}: no sources found");
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let source = Source::parse(&text);
            for (index, code) in source.code.iter().enumerate() {
                if !code.contains("spawn_with(") {
                    continue;
                }
                let marked = source.raw[index.saturating_sub(3)..index]
                    .iter()
                    .any(|above| above.contains("detached:"));
                if !marked {
                    offenders.push(format!("{}:{}", file.display(), index + 1));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "unowned background work (use TaskScope::spawn, or say why with `detached:`):
{}",
        offenders.join(
            "
"
        )
    );
}
