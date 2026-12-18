# iron-platform-web

**Depends on:** `iron-thread-store` (per-thread values), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-platform` (the contracts it implements), `iron-semantics` (accessibility tree, text rasterizer contract).

Platform services for the browser. On `wasm32` it implements, over
`web-sys`, the contracts of [`iron-platform`](../iron-platform/README.md):

| Contract | Browser |
|---|---|
| preferences (`read`, `subscribe`) | `matchMedia` (theme, reduced motion, contrast, transparency) and `getComputedStyle` (text scale) |
| `StorageProvider` | `localStorage`, keys `iron:<app>:<key>`; readable UTF-8 text, binary as base64 |
| `Clipboard` | copy through `navigator.clipboard.writeText`; synchronous read from a cache of the app's last copy or of the last `paste` (`install_paste_listener`) |
| `UrlOpener` | `window.open(..., 'noopener,noreferrer')` after `validate_url` |

File/message dialogs, video memory budget, native windows and
process metrics remain `Unsupported` (docking uses the internal MDI).
Outside `wasm32` the crate returns only stubs, so the workspace builds and tests on
the desktop. The browser dependencies (`wasm-bindgen`, `js-sys`, `web-sys`, with
exact versions) exist only here and in `iron-host-web`.

```rust
let services = iron_platform_web::services();
assert_eq!(services.family.name(), "web");
```

## `DomSemantics`: accessibility on the web

It mirrors the engine's `AccessibilityTree` (`iron-semantics`) into a visually
hidden DOM subtree over the canvas, with real roles and ARIA attributes, for
screen readers and other assistive technologies. Two levels:

- `semantics_plan` (pure, tested on the desktop): role map
  (`AccessibilityRole` → `role`), attributes (`aria-label`, `aria-checked`/`pressed`/
  `selected`/`expanded`, `aria-valuenow/min/max`, `aria-level`, `aria-disabled`,
  `aria-invalid`, `aria-description`, `aria-activedescendant`, roving
  `tabindex`), position relative to the parent, the **incremental diff by `WidgetId`**
  (`plan`: `Remove`, `Create`, `Update`, `SetChildren`), the messages for the live
  regions (`announcements`) and the overlay keyboard rules
  (`overlay_keydown`: Tab leaves the page at the ends, arrows on ranges become
  increment/decrement, the rest goes to the engine).
- `DomSemantics` (wasm32): runs the plan. A tree equal to the previous one costs
  one comparison and zero DOM mutations; the listeners (`click`, `focusin`,
  `keydown`, `keyup`) are **one per type, on the overlay root** (delegation), so
  there is no closure per element or per frame. Two persistent live regions
  (a polite `role=status` and an assertive `role=alert`) announce `Status`/`Alert`/
  `live`; the mirrored element keeps `aria-live=off` so nothing is read twice
  (a region created together with its text is often not read).

Actions come back through a sink (`Rc<dyn Fn(SemanticAction)>`): the host posts each
one to the engine's main queue (`WinitApp::dispatch_semantic_action`).
It also exports `find_canvas`, `clone_keyboard_event` and `forward_keyboard_event`
(forwarding keys to the canvas) and, for the clipboard,
`store_clipboard_text` and `take_pending_copy`.
