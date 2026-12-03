# iron-web

**Depends on:** `iron-engine-ui` (the UI facade), `iron-host-web` (the browser host, wasm32 only), `iron-js` (declarative JS exports, optional: feature `declarative`, wasm32 only), `iron-engine-winit` (winit as this project builds it, wasm32 only).

JavaScript mounts an Iron Engine UI interface on a page. The crate is a `cdylib` for `wasm32-unknown-unknown`: `wasm-bindgen` turns it into `bindings/js/pkg-web`, and a page does

```js
import init, { mountScreen } from "./pkg-web/iron_web.js";
await init();
const session = mountScreen(canvas, screenJson, (event) => console.log(JSON.parse(event)));
session.setText("nome", "Ana");
```

- `mountScreen(canvas, json, onEvent)`: loads the declarative screen (the same JSON that `validateScreen` of `iron-js` checks), draws it on the given `<canvas>` (handed to winit through `WinitApp::with_window_attributes`) with WebGPU (the browser must expose `navigator.gpu`; there is no WebGL2 fallback) and calls `onEvent` with a JSON text for every click, change or navigation. One screen per page: winit's web event loop runs once.
- `session.setText / setBool / setNumber / getText / getBool / getNumber`: the declared state.
- `session.navigate(page)`, `session.currentPage()`, `session.activate(nodeId)`.
- `session.replaceScreen(json)`: a new description keeps the state that still exists; the answer lists what was lost.
- `session.unmount()`: stops the event handler and asks the host to exit; the page owns the canvas.

Node keeps using `iron-js` (validation and themes): there is no GPU there.

On the desktop the crate is the session wrapper (`ScreenSession`) and its tests; the exports exist only on `wasm32`. Build with `tools/build-iron-web.sh` (or `.ps1`); the example page is `bindings/js/example-ui.html`.
