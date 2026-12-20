# iron-host-web

**Depends on:** `iron-thread-store` (per-thread values), `iron-engine-core` (the key table read by the text input rules; the widget tree, on wasm32), `iron-host-winit` (the event loop and the window, on wasm32), `iron-engine-runtime` (telemetry, on wasm32) and `iron-platform-web` (browser services, on wasm32). Never the facade above it: the declarative JS exports live in `iron-web`.

Browser glue for Iron Engine UI. On `wasm32` it installs, once,
what the page needs to provide to the engine:

- monotonic clock (`performance.now()`) and wall clock (`Date.now()`);
- the local task executor (`spawn_local`) that drives the asynchronous GPU
  initialization, with no thread and no busy waiting;
- `console` as the destination of host messages and a `panic hook` that writes to the
  console;
- the embedded font (Roboto, OFL; the browser has no system font scan);
- a cache of `paste` events for the clipboard contract;
- a frame probe, `iron_probe_json()`, exported to JS.

Canvas, `devicePixelRatio`, `ResizeObserver`, pointer, keyboard, wheel and the
on-demand `requestAnimationFrame` come from the winit web backend: the frame
loop only schedules `requestAnimationFrame` while something is animating or
invalidated.

Outside `wasm32` only the `text_input` module exists (pure translation rules for
text events, tested on the desktop); the rest of the crate is empty.

```rust,ignore
#[wasm_bindgen(start)]
pub fn start() {
    iron_host_web::init();
    let mut app = WinitApp::new("My app", 1280, 800);
    app.set_root(MyRoot::new());
    // A start-up error (for example, a second app on the same page) must not
    // vanish: the page would stay blank, with nothing in the console.
    if let Err(error) = iron_host_web::run(app) {
        web_sys::console::error_1(&format!("[iron] the app did not start: {error}").into());
    }
}
```

A page runs one app, for the whole life of the page: a second `run` is refused
before installing anything. `init()` comes before building the app (the
clock is read at construction); a single-use installer that arrives late
warns in the console. `iron_probe_json()` returns `{"running":false}` before an
app runs, which is not idle; afterwards it carries `"running":true`, the
engine counters and `timer_wakeups` (app timer wake-ups).

When the app cannot go on (no WebGPU, a GPU that does not start or recover, a
panic) the page shows a banner with a "Reload" button. Rust code replaces it
with `set_notice_handler`; the page alone can do it with the `iron:notice`
event, which is also how a loading screen knows at once that no frame will come:

```js
window.addEventListener('iron:notice', (event) => {
  const { kind, message, reloadLabel, detail } = event.detail; // kind: no-webgpu | gpu-failed | panic
  event.preventDefault(); // keeps the default banner away
  showMyOwnMessage(message);
});
```

Third-party dependencies (`wasm-bindgen`, `wasm-bindgen-futures`, `js-sys`,
`web-sys`) belong only to this crate and to `iron-platform-web`, with exact
versions. The text fonts (Geist Sans and Roboto) come from the `font-geist`/`font-roboto`
features of `iron-engine-ui`, always enabled by this crate; provenance and license in
`crates/md3-fonts/assets/`.

## Text, IME and clipboard

winit on the web delivers keys, but has no input method. This crate creates a
hidden `<input>` (`#iron-text-input`, `opacity:0`, `pointer-events:none`) that
**follows the focused text widget**: the engine says where the caret is
(`WinitApp::with_ime_observer`) and the `<input>` moves there, so that the IME
candidate window opens next to the caret, and it takes the DOM focus. What it
receives becomes the same events as on the desktop:

| DOM origin | Reaches the engine as |
|---|---|
| `keydown`/`keyup` of a key that the layout turns into a character, arrows, Backspace, Enter, Tab... | the same event, resent to the `<canvas>` (winit already understands it); the browser default is cancelled, so the `<input>` never inserts anything (no duplicate character) |
| `compositionupdate` | `Ime::Preedit(text, cursor)` |
| `compositionend` | `Preedit("")` and then `Ime::Commit(text)` |
| `beforeinput` `insertText` (virtual keyboard, dictation, emoji picker) | `Ime::Commit(text)` |
| `beforeinput` `deleteContent*`, `insertLineBreak` | Backspace/Delete/Enter key, **in the same queue** as the text (order is preserved) |
| Ctrl/Cmd+V | the key is held until the `paste` event; its text becomes the clipboard content and only then does the key go to the engine (the engine reads the clipboard when it receives the key) |
| `paste` without a key (context menu, phone) | `Ime::Commit(text)` |
| `copy`/`cut` | the engine copies when it receives Ctrl+C/X; the `copy`/`cut` event writes that text to `clipboardData` (synchronous, always allowed). Password field: nothing is written |

Password fields use `type=password` and `autocomplete=new-password`. Synthetic
texts and keys go through the `MainConductor` queue (`MainHandle::post`).
The rules are pure functions in [`text_input`](src/text_input.rs), tested on the
desktop (`cargo test -p iron-host-web`); the rest is DOM glue in
`src/ime_bridge.rs`.

DOM focus moving between the `<canvas>` and the crate's own elements (`data-iron-owned`)
is no longer treated by winit as the window losing focus (a synthetic `blur`
is only sent when the window or the page really lose focus).

## Accessibility

The canvas has no DOM, so a screen reader does not see the interface. When someone
may use it, the host mirrors the engine's semantic tree into an invisible DOM over the
canvas (`iron_platform_web::DomSemantics`). This is only turned on:

- on the first `Tab` key on the page;
- when focusing/clicking the "Enable screen reader accessibility" button, the
  first element on the page, invisible and reachable by a screen reader;
- with `?a11y=1` in the URL, or `wasm.iron_a11y_enable()` in the console.

Before that nothing is built and an idle page does zero work.
`wasm.iron_a11y_json()` returns the mirror counters (applications, created,
updated, removed, elements, engine nodes). DOM actions (focus, click,
arrows on ranges, keys) go back to the engine through the main queue; the engine
remains the only source of truth.
