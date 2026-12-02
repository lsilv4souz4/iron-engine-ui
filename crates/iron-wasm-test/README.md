# iron-wasm-test

Test-only shim: lets a crate's ordinary `#[test]` functions run on `wasm32-unknown-unknown` under `wasm-bindgen-test`, without rewriting them. Never part of a product build (`publish = false`, proc-macro, used only as a wasm32 dev-dependency).

**Depends on:** no other workspace crate.

A crate opts in with a wasm32 dev-dependency on this crate and on `wasm-bindgen-test`, plus, at its root:

```rust
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;
```

`sh tools/test-wasm.sh` runs every crate that opted in, in Node.
