//! The bytecode was made from the WGSL the wgpu renderer uses today.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]

#[path = "support/wgsl.rs"]
mod wgsl;

#[test]
fn the_bytecode_is_up_to_date() {
    let shaders = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let made_from = std::fs::read_to_string(shaders.join(wgsl::FINGERPRINT)).unwrap();
    assert_eq!(
        made_from.trim(),
        wgsl::fingerprint().unwrap().trim(),
        "the WGSL changed: cargo run -p iron-gpu-d3d11 --example build_shaders"
    );
    for module in wgsl::MODULES {
        for (pair, vertex, fragment) in module.pairs {
            assert!(!vertex.is_empty() && !fragment.is_empty());
            for stage in ["vs", "ps"] {
                let code = std::fs::read(shaders.join(format!("{pair}.{stage}.cso"))).unwrap();
                assert!(code.starts_with(b"DXBC"), "{} {pair}.{stage}", module.name);
            }
        }
    }
}
