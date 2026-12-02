# iron-js

**Depends on:** `iron-engine-ui` (the UI facade).

JavaScript bindings of Iron Engine UI through WebAssembly, for the browser (`bindings/js`) and Node (`bindings/node`).

The crate is a `cdylib` with four pure functions over strings:
- `validateScreen`;
- `themeColors`;
- `themePresets`;
- `declarativeSchemaVersion`.

The functions use no DOM, no window and no JS closures, so one `.wasm` (about 240 KB after `wasm-bindgen`) runs in a page and in Node without a native addon. They are exported under these names only on `wasm32`. On the desktop they are plain Rust, tested by `cargo test -p iron-js`.

`iron-web` (feature `declarative`) re-exports them (`iron-host-web` did until E2), so a page built with it keeps the same exports.

The crate adds no third-party dependency: `wasm-bindgen` is already used by the browser host.
