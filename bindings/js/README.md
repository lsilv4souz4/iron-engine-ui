# Iron Engine UI: JavaScript bindings (browser)

([Node](../node/README.md))

Declarative functions of Iron Engine UI compiled to WebAssembly by the `iron-js` crate:
- validate JSON/TOML screens;
- get theme colors;
- list presets.

The same `.wasm` serves the browser (this package) and Node (`bindings/node`). The TypeScript declarations of the results and of the screen document are in `iron_engine_ui.d.ts`.

## Mount an interface on the page (`iron-web`)

The `iron-web` crate mounts a declarative screen on a `<canvas>` of the page and returns a session:

```js
import init, { mountScreen } from "./pkg-web/iron_web.js";
await init();
const session = mountScreen(canvas, JSON.stringify(screen), (event) => console.log(JSON.parse(event)));
session.setText("nome", "Bia");      // also setBool, setNumber, getText, getBool, getNumber
session.navigate("sobre");           // currentPage(), activate(id)
session.replaceScreen(JSON.stringify(otherScreen)); // returns the report as JSON
session.unmount();                   // one screen per page: mounting again needs a reload
```

Events arrive as `{"kind":"click"|"change"|"submit"|"navigate","source","action","value"}`. Build with `tools/build-iron-web.sh` (or `.ps1`), which writes `pkg-web/`; the example is `example-ui.html`. Node keeps only `iron-js` (there is no GPU there).

## Build

Needs the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` 0.2.129, the same version as in `Cargo.lock`:

```sh
cargo install wasm-bindgen-cli --version =0.2.129 --locked
```

```sh
cargo build -p iron-js --lib --target wasm32-unknown-unknown --release --locked
```

```sh
wasm-bindgen target/wasm32-unknown-unknown/release/iron_js.wasm --out-dir bindings/js/pkg --target web --out-name iron_js
```

The result (`pkg/`, about 240 KB of `.wasm`) is not versioned.

The functions come from `iron-js`, and `iron-web` with the `declarative` feature re-exports them. The `iron-host-web` crate does not produce its own `.wasm` (it is only an `rlib`).

## Usage

```js
import init, { validateScreen, themeColors, themePresets, declarativeSchemaVersion }
  from "./pkg/iron_js.js";

await init();

const check = JSON.parse(validateScreen(
  '{"version":1,"root":{"type":"text","text":"Hello, {nome}!"}}',
  "json",
));
if (!check.ok) {
  for (const e of check.errors) console.error(e.path, e.message);
}

const colors = JSON.parse(themeColors("#6750A4", "vibrant", false));
if (!("primary" in colors)) throw new Error(colors.error);
document.documentElement.style.setProperty("--md-primary", colors.primary);

const presets = JSON.parse(themePresets()); // [{ id, name, seed }]
console.log("schema", declarativeSchemaVersion()); // 1
```

All functions return JSON text; use `JSON.parse`. When `themeColors` receives an invalid seed or variant, the response is an object without `primary`, whose `error` holds the message. Do not test only for `error`, because the valid schema also has an `error` color.

## Verify

Serve this folder and open `example.html`:

```sh
node tools/serve-web.mjs 8772 bindings/js
```

The page runs 7 checks against the real `.wasm` and shows `PASS` or `FAIL` for each (`window.__ironChecks`).
