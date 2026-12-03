//! Decision 11: the pointer position of `wheel`, `pointerdown`, `pointerup` and
//! `click`.
//!
//! winit's web backend delivers `MouseWheel`/`MouseInput` without a position,
//! so the host would use the last `pointermove`, which is stale after the page
//! scrolled under a still cursor, a trackpad scroll right after loading, or a
//! touch with no movement. These listeners run in the capture phase on the
//! window, before winit's listeners on the canvas, and record the event's
//! coordinates with `set_pointer_hint`; the host uses them for the wheel or
//! button event that follows. The wheel listener is passive (it never cancels
//! the scroll). One closure, created once at `install`; nothing runs while the
//! pointer is idle.
use iron_engine_core::core::coords::LogicalPoint;
use iron_host_winit::app::set_pointer_hint;
use iron_platform_web::find_canvas;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{AddEventListenerOptions, MouseEvent};

/// Installs the capture listeners on the window.
pub fn install() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let record = Closure::<dyn FnMut(MouseEvent)>::new(|event: MouseEvent| {
        let Some(canvas) = find_canvas() else {
            return;
        };
        let on_canvas = event.target().is_some_and(|t| {
            t.dyn_ref::<web_sys::Node>()
                .is_some_and(|n| canvas.contains(Some(n)))
        });
        if !on_canvas {
            return;
        }
        let rect = canvas.get_bounding_client_rect();
        set_pointer_hint(LogicalPoint::new(
            (f64::from(event.client_x()) - rect.left()) as f32,
            (f64::from(event.client_y()) - rect.top()) as f32,
        ));
    });
    let options = AddEventListenerOptions::new();
    options.set_capture(true);
    options.set_passive(true);
    for kind in ["wheel", "pointerdown", "pointerup", "click"] {
        let _ = window.add_event_listener_with_callback_and_add_event_listener_options(
            kind,
            record.as_ref().unchecked_ref(),
            &options,
        );
    }
    record.forget();
}
