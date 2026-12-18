//! Web accessibility activation. The engine draws on a canvas, so a
//! screen reader sees nothing until the host mirrors the engine's semantic
//! tree into the DOM ([`iron_platform_web::DomSemantics`]). Building that
//! mirror costs a tree rebuild per frame and a DOM, so it is created only when
//! someone can use it:
//!
//! * the first `Tab` pressed on the page (a keyboard user);
//! * focus or click on a visually hidden "enable accessibility" button that is
//!   the first element of the page (how a screen-reader user finds out; the
//!   browser exposes no direct "assistive technology is running" signal);
//! * `?a11y=1` in the URL (debugging and tests), or [`iron_a11y_enable`] from
//!   script.
//!
//! Until then nothing is built and an idle page stays at zero work.
use crate::ime_bridge;
use iron_engine_core::core::accessibility::AccessibilityTree;
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::conductor::{MainHandle, Priority};
use iron_host_winit::app::host_job;
use iron_host_winit::web_bridge::{SemanticsObserver, SemanticsSwitch};
use iron_platform_web::{find_canvas, DomSemantics, OWNED_ATTRIBUTE};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, HtmlElement, KeyboardEvent};

type Listener = Closure<dyn FnMut(Event)>;

iron_thread_store::thread_store! {
    static STATE: RefCell<Option<Rc<Shared>>> = const { RefCell::new(None) };
}

struct Shared {
    switch: SemanticsSwitch,
    handle: MainHandle,
    overlay: RefCell<Option<DomSemantics>>,
    placeholder: RefCell<Option<HtmlElement>>,
    /// The activation button while the mirror is on (it is taken out of the
    /// page then), so a failed build can put it back.
    detached: RefCell<Option<HtmlElement>>,
    focus_first: std::cell::Cell<bool>,
    listeners: RefCell<Vec<Listener>>,
}

impl Shared {
    /// Turns the mirror on (idempotent) and asks for one frame so the tree is
    /// published.
    fn enable(&self) {
        if self.switch.is_on() {
            return;
        }
        self.switch.set(true);
        self.detach_button();
        let _ = self.handle.post(
            |ctx: &mut (dyn iron_engine_core::core::conductor::MainContext + 'static)| {
                ctx.request_redraw()
            },
        );
    }

    /// Takes the activation button out of the page (the mirror replaces it).
    fn detach_button(&self) {
        if let Some(button) = self.placeholder.borrow_mut().take() {
            button.remove();
            *self.detached.borrow_mut() = Some(button);
        }
    }

    /// The mirror could not be built: the button goes back as the first
    /// element of the page, so the user can ask again.
    fn restore_button(&self) {
        let Some(button) = self.detached.borrow_mut().take() else {
            return;
        };
        if let Some(body) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.body())
        {
            let first: Option<Element> = body.first_element_child();
            if body
                .insert_before(&button, first.as_ref().map(|e| e.as_ref()))
                .is_ok()
            {
                *self.placeholder.borrow_mut() = Some(button);
            }
        }
    }

    fn observe(&self, tree: &AccessibilityTree) {
        let mut overlay = self.overlay.borrow_mut();
        if overlay.is_none() {
            let Some(canvas) = find_canvas() else { return };
            let handle = self.handle.clone();
            let sink: Rc<dyn Fn(SemanticAction)> = Rc::new(move |action| {
                // Input-origin: the urgent lane.
                let _ = handle.post_with(
                    Priority::Urgent,
                    host_job(move |app| {
                        app.dispatch_semantic_action(&action);
                    }),
                );
            });
            match DomSemantics::new(canvas, sink) {
                Ok(mirror) => *overlay = Some(mirror),
                Err(error) => {
                    web_sys::console::warn_1(&error);
                    self.switch.set(false);
                    self.restore_button();
                    return;
                }
            }
        }
        if let Some(mirror) = overlay.as_mut() {
            mirror.apply(tree);
        }
        // The text input bridge speaks for the focused field.
        let focused = tree.find_focused();
        if focused.is_some_and(|n| {
            n.role == iron_engine_core::core::accessibility::AccessibilityRole::TextField
        }) {
            if let Some(n) = focused {
                ime_bridge::describe(n.label.as_deref(), n.description.as_deref());
            }
        }
        if self.focus_first.replace(false) {
            // Reached through the hidden button: land on the first tab stop.
            if let Some(mirror) = overlay.as_ref() {
                if let Ok(Some(stop)) = mirror
                    .root()
                    .query_selector("[data-iron-id][tabindex=\"0\"]")
                {
                    if let Ok(html) = stop.dyn_into::<HtmlElement>() {
                        let _ = html.focus();
                    }
                }
            }
        }
    }
}

fn query_flag(name: &str) -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .is_some_and(|search| {
            search
                .trim_start_matches('?')
                .split('&')
                .any(|pair| pair == format!("{name}=1") || pair == format!("{name}=true"))
        })
}

const SR_ONLY: &str = "position:fixed;left:0;top:0;width:1px;height:1px;margin:-1px;padding:0;\
    border:0;overflow:hidden;clip:rect(0 0 0 0);clip-path:inset(50%);white-space:nowrap";

/// Installs the activation hints and returns the observer for the window host.
pub fn install(handle: MainHandle) -> (SemanticsSwitch, SemanticsObserver) {
    let switch = SemanticsSwitch::new();
    let shared = Rc::new(Shared {
        switch: switch.clone(),
        handle,
        overlay: RefCell::new(None),
        placeholder: RefCell::new(None),
        detached: RefCell::new(None),
        focus_first: std::cell::Cell::new(false),
        listeners: RefCell::new(Vec::new()),
    });
    STATE.with(|slot| *slot.borrow_mut() = Some(shared.clone()));
    if let Some(document) = web_sys::window().and_then(|w| w.document()) {
        // First Tab on the page: capture phase, before anything swallows it.
        {
            let hint = shared.clone();
            let on_key: Closure<dyn FnMut(Event)> = Closure::new(move |event: Event| {
                if let Ok(key) = event.dyn_into::<KeyboardEvent>() {
                    if key.key() == "Tab" && !hint.switch.is_on() {
                        hint.enable();
                    }
                }
            });
            let _ = document.add_event_listener_with_callback_and_bool(
                "keydown",
                on_key.as_ref().unchecked_ref(),
                true,
            );
            shared.listeners.borrow_mut().push(on_key);
        }
        // The hidden button a screen-reader user can find and activate.
        if let (Some(body), Ok(button)) = (document.body(), document.create_element("button")) {
            if let Ok(button) = button.dyn_into::<HtmlElement>() {
                let _ = button.set_attribute(OWNED_ATTRIBUTE, "activate");
                let _ = button.set_attribute("type", "button");
                let _ =
                    button.set_attribute("aria-label", "Enable accessibility for screen readers");
                button.style().set_css_text(SR_ONLY);
                let activate = {
                    let hint = shared.clone();
                    let closure: Closure<dyn FnMut(Event)> = Closure::new(move |_: Event| {
                        hint.focus_first.set(true);
                        hint.enable();
                    });
                    closure
                };
                for kind in ["focus", "click"] {
                    let _ = button
                        .add_event_listener_with_callback(kind, activate.as_ref().unchecked_ref());
                }
                shared.listeners.borrow_mut().push(activate);
                let first: Option<Element> = body.first_element_child();
                let _ = body.insert_before(&button, first.as_ref().map(|e| e.as_ref()));
                *shared.placeholder.borrow_mut() = Some(button);
            }
        }
    }
    if query_flag("a11y") {
        switch.set(true);
        shared.detach_button();
    }
    let observer_shared = shared;
    let observer: SemanticsObserver = Box::new(move |tree, _scale| observer_shared.observe(tree));
    (switch, observer)
}

/// Turns the DOM mirror on from script (`wasm.iron_a11y_enable()`).
#[wasm_bindgen]
pub fn iron_a11y_enable() {
    STATE.with(|slot| {
        if let Some(shared) = slot.borrow().as_ref() {
            shared.enable();
        }
    });
}

/// State of the mirror as JSON: `{"active":bool,"overlay":bool,"applies":n,
/// "identical":n,"created":n,"updated":n,"removed":n,"reordered":n,
/// "announced":n,"elements":n,"text_input_focused":bool}`. Exported as
/// `iron_a11y_json`.
#[wasm_bindgen]
pub fn iron_a11y_json() -> String {
    STATE.with(|slot| match slot.borrow().as_ref() {
        Some(shared) => {
            let stats = shared.overlay.borrow().as_ref().map(DomSemantics::stats);
            let s = stats.unwrap_or_default();
            format!(
                "{{\"active\":{},\"overlay\":{},\"applies\":{},\"identical\":{},\"created\":{},\"updated\":{},\"removed\":{},\"reordered\":{},\"announced\":{},\"elements\":{},\"engine_nodes\":{},\"text_input_focused\":{}}}",
                shared.switch.is_on(),
                stats.is_some(),
                s.applies,
                s.identical,
                s.created,
                s.updated,
                s.removed,
                s.reordered,
                s.announced,
                s.elements,
                s.engine_nodes,
                ime_bridge::is_focused()
            )
        }
        None => "{}".to_owned(),
    })
}
