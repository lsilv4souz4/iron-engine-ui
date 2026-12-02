//! One place decides whether the native accessibility adapter is built.
//! `native_adapter` is on with the `native-accessibility` feature, except in
//! the browser: there `accesskit_winit` has no platform (its adapter is an
//! empty one) and the page host mirrors the tree into the DOM instead, so the
//! adapter would only add size. The conversion to AccessKit nodes and
//! `dispatch_action` stay on every target.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(native_adapter)");
    println!("cargo::rerun-if-changed=build.rs");
    let feature = std::env::var_os("CARGO_FEATURE_NATIVE_ACCESSIBILITY").is_some();
    let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "wasm32");
    if feature && !wasm {
        println!("cargo::rustc-cfg=native_adapter");
    }
}
