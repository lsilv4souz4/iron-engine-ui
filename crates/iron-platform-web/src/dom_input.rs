//! Small DOM helpers shared by the web hosts' text input bridge (part 2)
//! and the accessibility mirror: finding the engine canvas and
//! re-dispatching keyboard events on it.
//!
//! winit's web backend listens for keys on its canvas. A hidden `<input>` (the
//! text bridge) or a mirrored element (the accessibility overlay) holds the DOM
//! focus instead, so what they receive is copied onto the canvas, where the
//! engine already understands it.
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{EventTarget, HtmlElement, KeyboardEvent, KeyboardEventInit};

/// Marks DOM owned by the engine bridges (overlay, text input). Focus moving
/// between the canvas and such an element is not a window focus change.
pub const OWNED_ATTRIBUTE: &str = "data-iron-owned";

/// Selectors tried in order by [`find_canvas`]: a canvas the page marked as the
/// engine's (`data-iron-canvas` attribute or `id="iron-canvas"`), then the
/// first canvas that is not engine-owned DOM (the one winit appends). A page
/// with other canvases (charts, previews) should mark the engine's.
const CANVAS_SELECTORS: [&str; 2] = [
    "canvas[data-iron-canvas], canvas#iron-canvas",
    "canvas:not([data-iron-owned])",
];

/// Where the engine's canvas lives; see [`CANVAS_SELECTORS`] for the order.
pub fn find_canvas() -> Option<HtmlElement> {
    let document = web_sys::window()?.document()?;
    CANVAS_SELECTORS.iter().find_map(|selector| {
        document
            .query_selector(selector)
            .ok()??
            .dyn_into::<HtmlElement>()
            .ok()
    })
}

/// Copy of `event` to dispatch on the canvas (same key, code, location,
/// repeat and modifiers).
pub fn clone_keyboard_event(event: &KeyboardEvent, kind: &str) -> Result<KeyboardEvent, JsValue> {
    let init = KeyboardEventInit::new();
    init.set_key(&event.key());
    init.set_code(&event.code());
    init.set_location(event.location());
    init.set_repeat(event.repeat());
    init.set_ctrl_key(event.ctrl_key());
    init.set_shift_key(event.shift_key());
    init.set_alt_key(event.alt_key());
    init.set_meta_key(event.meta_key());
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_composed(true);
    KeyboardEvent::new_with_keyboard_event_init_dict(kind, &init)
}

/// Re-dispatches `event` (a `keydown` or `keyup`) on the canvas.
pub fn forward_keyboard_event(canvas: &EventTarget, event: &KeyboardEvent) -> Result<(), JsValue> {
    let clone = clone_keyboard_event(event, &event.type_())?;
    canvas.dispatch_event(&clone).map(|_| ())
}
