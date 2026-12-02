//! Baseline for the wasm size budget: the same shell as
//! `wasm_size.rs` without the router. Build both with
//! `cargo build --profile release-wasm --target wasm32-unknown-unknown -p iron-router --examples`
//! and compare the `.wasm` files.

fn main() {
    let url = std::hint::black_box(String::from("/boards/7?page=2"));
    std::hint::black_box(url.len());
}
