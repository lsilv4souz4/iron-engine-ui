# Iron Engine UI for Node

(Português · [Browser](../js/README.md))

Iron Engine UI functions for Node, compiled to WebAssembly from the `iron-js` crate. Node needs no native addon, and the `.wasm` is the same one the browser package uses. With it you can:
- validate declarative screens (JSON or TOML) before an app loads them;
- build Material 3 theme colors from a seed color;
- list the named theme presets.

This package does not open windows or draw. For an app with a UI, use Rust, the C ABI (`iron-ffi`) or Python (`bindings/python`).

## Build

You need Node 18 or newer, the `wasm32-unknown-unknown` Rust target and `wasm-bindgen-cli` 0.2.129 (the version in `Cargo.lock`):

```sh
rustup target add wasm32-unknown-unknown
```

```sh
cargo install wasm-bindgen-cli --version =0.2.129 --locked
```

```sh
cd bindings/node && npm run build
```

`build.mjs` compiles the crate, runs `wasm-bindgen --target nodejs` into `pkg/`, and marks that folder as CommonJS.

## Use

```js
import { validateScreen, themeColors, themePresets, schemaVersion } from "iron-engine-ui";

const result = validateScreen('{"version":1,"root":{"type":"text","text":"Hello, {name}!"}}');
if (!result.ok) {
  for (const e of result.errors) console.error(e.path, e.message);
}

const colors = themeColors("#6750A4", { variant: "vibrant", dark: true });
console.log(colors.primary, colors.surface);

console.log(themePresets().map((p) => p.id), schemaVersion);
```

How the functions behave:
- They return parsed values, typed in `index.d.ts`.
- `validateScreen(text, format = "json")` also takes `"toml"`.
- `themeColors` throws an `Error` for an invalid seed or variant.
- `raw` holds the `wasm-bindgen` exports, which return JSON text, as in the browser.

## Test

```sh
cd bindings/node && npm test
```

The 8 tests run the real `.wasm` (two of them, which check the package itself, also run before the build). They validate the gallery's own screen, a TOML screen, syntax and schema errors, layout fields, theme colors and the presets, and check that a missing `pkg/` gives a message that points to `npm run build`. `tools/check-bindings.ps1` and `tools/check-bindings.sh` run them together with the C and Python checks.
