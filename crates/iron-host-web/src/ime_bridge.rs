//! The browser text input bridge: a hidden `<input>` that
//! follows the focused text widget of the engine.
//!
//! winit's web backend reports key presses but has no input method support,
//! so composition (CJK, dead keys), soft keyboards, dictation and the emoji
//! picker never reached the engine. This bridge gives the page something that
//! the browser knows how to feed: when a text widget takes focus the engine
//! tells us where its caret is and what text it expects ([`ImeState`]); the
//! `<input>` moves there (so the input method's candidate window opens at the
//! caret), takes the attributes that match the field (`inputmode`,
//! `autocomplete`, `enterkeyhint`, `autocapitalize`: the on-screen keyboard
//! and the autofill the browser offers), takes DOM focus
//! and translates what it receives into the same events the desktop host
//! produces (`Ime::Preedit`, `Ime::Commit`, key presses). The rules live in
//! [`crate::text_input`], where they are unit-tested; this file only wires
//! them to the DOM.
//!
//! Keys the layout turns into characters, arrows, Backspace, Enter, Tab and so
//! on are re-dispatched on the canvas, where winit already turns them into
//! engine key events (that is how accents from a physical keyboard worked
//! before this bridge). Text from an input method goes to the engine through
//! the main conductor queue.
//!
//! Those are two roads with different speeds: a key
//! re-dispatched on the canvas reaches the engine at once, a queued text only
//! when the conductor drains. Everything the bridge sends therefore goes
//! through one ordered outbox: a key is re-dispatched only when no queued
//! text ahead of it is still waiting, and a Ctrl/Cmd+V waiting for its
//! `paste` holds back whatever was typed after it (its own `keyup`
//! included).
//!
//! One closure per event type is created when the bridge is built and lives for
//! the rest of the page; nothing is allocated per frame or per key.
use crate::text_input::{
    attributes, classify_keydown, classify_keyup, placement, reclaim_on_canvas_focus,
    translate_beforeinput, translate_composition, translate_copy, translate_paste,
    CanvasFocusSource, ClipboardWrite, CompositionPhase, InputAction, InputAttributes,
    KeyDisposition, KeyInfo, PasteOutcome,
};
use iron_engine_core::core::conductor::{MainHandle, Priority};
use iron_host_winit::app::host_job;
use iron_host_winit::web_bridge::{ImeObserver, ImeState};
use iron_platform_web::{
    find_canvas, forward_keyboard_event, store_clipboard_text, take_pending_copy, OWNED_ATTRIBUTE,
};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    ClipboardEvent, CompositionEvent, Document, Element, Event, EventTarget, FocusEvent,
    FocusOptions, HtmlElement, InputEvent, KeyboardEvent,
};

/// How long a held Ctrl/Cmd+V waits for its `paste` event.
const PASTE_WAIT_MS: i32 = 150;

/// The text widget a queued text was typed for (`None`: whatever has focus).
type Target = Option<iron_engine_core::core::widget::WidgetId>;

/// Text the engine must receive.
enum Posted {
    Commit(String, Target),
    Preedit(String, Option<(usize, usize)>, Target),
    Key(u32, bool),
    /// Ctrl+`key` through the engine's shortcut path (a copy or a
    /// cut asked by the browser's menu, with no key press of its own).
    Shortcut(u32),
}

/// One thing for the engine, in the order the page produced it.
enum Out {
    /// Through the conductor queue.
    Post(Posted),
    /// Re-dispatched on the canvas.
    Key(KeyboardEvent),
    /// A Ctrl/Cmd+V `keydown` waiting for its `paste` event (`true` once the
    /// clipboard text came or the wait ran out).
    Paste(KeyboardEvent, bool),
}

/// Queues a batch of [`Posted`] for the engine; `false` when the app is gone.
/// The queued job calls [`job_done`] after applying the batch.
type PostBatch = Box<dyn Fn(Vec<Posted>) -> bool>;

struct Inner {
    document: Document,
    input: HtmlElement,
    canvas: HtmlElement,
    post: PostBatch,
    /// Everything not yet handed over, oldest first.
    outbox: RefCell<VecDeque<Out>>,
    /// A posted batch the conductor has not applied yet.
    in_flight: Cell<bool>,
    enabled: Cell<bool>,
    /// The focused field is secret (from `ImeState`): nothing is copied out.
    password: Cell<bool>,
    /// The field attributes last written to the input.
    attributes: Cell<Option<InputAttributes>>,
    /// Whether the engine has a Tab / Shift+Tab focus target (from `ImeState`).
    tab_next: Cell<bool>,
    tab_prev: Cell<bool>,
    composing: Cell<bool>,
    /// The field the composition in progress was started in.
    composition_widget: Cell<Target>,
    /// Text widget the hidden input serves (from `ImeState`).
    widget: Cell<Option<iron_engine_core::core::widget::WidgetId>>,
    /// The paste wait's timeout.
    timer: Cell<Option<i32>>,
}

type Listener = Closure<dyn FnMut(Event)>;

/// The bridge. Held for the life of the page.
pub struct TextBridge {
    inner: Rc<Inner>,
    /// Owns every registered listener and the hidden input; removes them all
    /// when dropped (also when `TextBridge::new` fails half-way).
    _dom: DomCleanup,
}

/// Listeners registered so far plus the hidden `<input>`. Dropping it removes
/// each listener from its target (so no listener keeps calling a dropped
/// closure) and takes the input out of the document (so a retry does not leave
/// an orphan with a duplicate `id`).
struct DomCleanup {
    input: HtmlElement,
    registered: Vec<(EventTarget, &'static str, bool, Listener)>,
}

impl DomCleanup {
    /// Adds `f` as a listener of `target` and remembers how to undo it.
    fn listen(
        &mut self,
        target: &EventTarget,
        name: &'static str,
        capture: bool,
        f: Box<dyn FnMut(Event)>,
    ) -> Result<(), JsValue> {
        let closure: Listener = Closure::new(f);
        target.add_event_listener_with_callback_and_bool(
            name,
            closure.as_ref().unchecked_ref(),
            capture,
        )?;
        self.registered
            .push((target.clone(), name, capture, closure));
        Ok(())
    }
}

impl Drop for DomCleanup {
    fn drop(&mut self) {
        for (target, name, capture, closure) in self.registered.drain(..) {
            let _ = target.remove_event_listener_with_callback_and_bool(
                name,
                closure.as_ref().unchecked_ref(),
                capture,
            );
        }
        self.input.remove();
    }
}

fn set_style(el: &HtmlElement, css: &str) {
    el.style().set_css_text(css);
}

const INPUT_STYLE: &str = "position:fixed;left:0;top:0;width:1px;height:16px;margin:0;padding:0;\
    border:0;outline:none;opacity:0;pointer-events:none;background:transparent;color:transparent;\
    caret-color:transparent;font-size:16px;line-height:16px;resize:none;overflow:hidden;z-index:0";

fn focus_quietly(el: &HtmlElement) {
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    let _ = el.focus_with_options(&options);
}

impl Inner {
    fn is_input_active(&self) -> bool {
        self.document.active_element().as_ref() == Some(self.input.unchecked_ref::<Element>())
    }

    fn forward(&self, event: &KeyboardEvent) {
        let _ = forward_keyboard_event(&self.canvas, event);
    }

    fn send(&self, out: Out) {
        self.outbox.borrow_mut().push_back(out);
        self.pump();
    }

    fn post(&self, posted: Posted) {
        self.send(Out::Post(posted));
    }

    /// Hands over what may go now, in order: keys while nothing queued is
    /// pending, queued text as one batch, nothing past an unanswered paste.
    fn pump(&self) {
        loop {
            if self.in_flight.get() {
                return;
            }
            let front = self.outbox.borrow_mut().pop_front();
            match front {
                None => return,
                Some(Out::Key(event) | Out::Paste(event, true)) => self.forward(&event),
                Some(waiting @ Out::Paste(_, false)) => {
                    self.outbox.borrow_mut().push_front(waiting);
                    return;
                }
                Some(Out::Post(first)) => {
                    let mut batch = vec![first];
                    loop {
                        let next = self.outbox.borrow_mut().pop_front();
                        match next {
                            Some(Out::Post(more)) => batch.push(more),
                            Some(other) => {
                                self.outbox.borrow_mut().push_front(other);
                                break;
                            }
                            None => break,
                        }
                    }
                    // An app that is gone takes nothing: the batch is dropped
                    // and the rest goes on.
                    self.in_flight.set((self.post)(batch));
                }
            }
        }
    }

    /// Releases the oldest paste still waiting (its clipboard text came, or
    /// the wait ran out) and re-arms the wait for the next one. Whether there
    /// was one.
    fn release_paste(&self) -> bool {
        let released = self
            .outbox
            .borrow_mut()
            .iter_mut()
            .find_map(|out| match out {
                Out::Paste(_, done @ false) => {
                    *done = true;
                    Some(())
                }
                _ => None,
            })
            .is_some();
        if let Some(old) = self.timer.take() {
            if let Some(window) = web_sys::window() {
                window.clear_timeout_with_handle(old);
            }
        }
        if self.paste_waiting() {
            self.arm_timer();
        }
        released
    }

    fn paste_waiting(&self) -> bool {
        self.outbox
            .borrow()
            .iter()
            .any(|out| matches!(out, Out::Paste(_, false)))
    }

    fn key_info<'a>(&self, event: &KeyboardEvent, key: &'a str) -> KeyInfo<'a> {
        KeyInfo {
            key,
            composing: event.is_composing(),
            key_code: event.key_code(),
            ctrl: event.ctrl_key(),
            meta: event.meta_key(),
            alt: event.alt_key(),
            alt_graph: event.get_modifier_state("AltGraph"),
            shift: event.shift_key(),
            tab_next: self.tab_next.get(),
            tab_prev: self.tab_prev.get(),
        }
    }

    fn on_key(&self, event: &KeyboardEvent, down: bool) {
        let key = event.key();
        let info = self.key_info(event, &key);
        let disposition = if down {
            classify_keydown(&info)
        } else {
            classify_keyup(&info)
        };
        match disposition {
            KeyDisposition::Ignore => {}
            KeyDisposition::Forward { prevent } => {
                if prevent {
                    event.prevent_default();
                }
                self.send(Out::Key(event.clone()));
            }
            KeyDisposition::AwaitPaste => {
                // Keep the key until the clipboard text has arrived. The
                // browser's default stays on so that `paste` fires.
                let waiting = self.paste_waiting();
                self.send(Out::Paste(event.clone(), false));
                if !waiting {
                    self.arm_timer();
                }
            }
        }
    }

    fn arm_timer(&self) {
        TIMEOUT.with(|slot| {
            if let (Some(window), Some(callback)) = (web_sys::window(), slot.borrow().as_ref()) {
                if let Some(old) = self.timer.take() {
                    window.clear_timeout_with_handle(old);
                }
                let id = window
                    .set_timeout_with_callback_and_timeout_and_arguments_0(
                        callback.as_ref().unchecked_ref(),
                        PASTE_WAIT_MS,
                    )
                    .ok();
                self.timer.set(id);
            }
        });
    }

    /// The `paste` event never came: let the engine read whatever the cache has.
    fn flush_held(&self) {
        self.timer.set(None);
        if self.release_paste() {
            self.pump();
        }
    }

    fn on_beforeinput(&self, event: &InputEvent) {
        let data = event.data();
        match translate_beforeinput(
            &event.input_type(),
            data.as_deref(),
            self.composing.get() || event.is_composing(),
        ) {
            InputAction::None => {}
            InputAction::Cancel => event.prevent_default(),
            InputAction::Commit(text) => {
                event.prevent_default();
                self.post(Posted::Commit(text, self.widget.get()));
            }
            InputAction::Key(key) => {
                event.prevent_default();
                // Through the same queue as the text, so a burst such as
                // "insertText, deleteContentBackward" keeps its order.
                self.post(Posted::Key(key.key_code, key.ctrl));
            }
        }
    }

    fn on_composition(&self, event: &CompositionEvent, phase: CompositionPhase) {
        match phase {
            CompositionPhase::Start => {
                self.composing.set(true);
                self.composition_widget.set(self.widget.get());
            }
            CompositionPhase::End => self.composing.set(false),
            CompositionPhase::Update => {}
        }
        // The field this composition belongs to; it may have lost the focus
        // since (the check is made when the text reaches the engine).
        let target = self.composition_widget.get().or(self.widget.get());
        let data = event.data().unwrap_or_default();
        let out = translate_composition(phase, &data);
        if let Some((text, cursor)) = out.preedit {
            self.post(Posted::Preedit(text, cursor, target));
        }
        if let Some(text) = out.commit {
            self.post(Posted::Commit(text, target));
        }
        if phase == CompositionPhase::End {
            self.clear_value();
        }
    }

    fn clear_value(&self) {
        if let Some(input) = self.input.dyn_ref::<web_sys::HtmlInputElement>() {
            if !input.value().is_empty() {
                input.set_value("");
            }
        }
    }

    fn on_paste(&self, event: &ClipboardEvent) {
        let text = event
            .clipboard_data()
            .and_then(|data| data.get_data("text/plain").ok());
        match translate_paste(self.paste_waiting(), text.as_deref()) {
            PasteOutcome::StoreAndReplayKey(text) => {
                event.prevent_default();
                store_clipboard_text(&text);
                self.release_paste();
                self.pump();
            }
            PasteOutcome::Commit(text) => {
                event.prevent_default();
                self.post(Posted::Commit(text, self.widget.get()));
            }
            PasteOutcome::Ignore => event.prevent_default(),
        }
    }

    fn on_copy(&self, event: &ClipboardEvent) {
        match translate_copy(self.password.get(), take_pending_copy()) {
            ClipboardWrite::Write(text) => {
                if let Some(data) = event.clipboard_data() {
                    let _ = data.set_data("text/plain", &text);
                    event.prevent_default();
                }
            }
            ClipboardWrite::Skip => {
                if self.password.get() {
                    // Never let the browser copy anything from a password field.
                    event.prevent_default();
                } else if self.enabled.get() {
                    // No Ctrl+C/X came first (the browser's or the
                    // phone's menu): the engine copies its own selection, as
                    // the shortcut would, and writes it with
                    // `navigator.clipboard` while the menu's activation lasts.
                    // The hidden input holds nothing worth copying.
                    event.prevent_default();
                    let key = if event.type_() == "cut" { 88 } else { 67 };
                    self.post(Posted::Shortcut(key));
                }
            }
        }
    }

    fn set_state(&self, state: Option<ImeState>) {
        let Some(state) = state else {
            self.disable();
            return;
        };
        // Another field: the browser's composition and suggestion context
        // belong to the previous one, so they start over.
        if self.widget.replace(Some(state.widget)) != Some(state.widget) {
            if self.composing.replace(false) {
                self.post(Posted::Preedit(String::new(), None, None));
            }
            self.clear_value();
        }
        let attrs = attributes(&state.traits);
        self.password.set(state.is_secret());
        self.tab_next.set(state.tab_next);
        self.tab_prev.set(state.tab_prev);
        // The state arrives on every caret move: the attributes are written
        // only when the field's traits changed them.
        if self.attributes.replace(Some(attrs)) != Some(attrs) {
            self.apply_attributes(&attrs);
        }
        let _ = self.input.remove_attribute("aria-hidden");
        let rect = self.canvas.get_bounding_client_rect();
        let p = placement(
            rect.left(),
            rect.top(),
            state.caret.x,
            state.caret.y,
            state.caret.width,
            state.caret.height,
        );
        let style = self.input.style();
        let _ = style.set_property("left", &format!("{}px", p.left));
        let _ = style.set_property("top", &format!("{}px", p.top));
        let _ = style.set_property("width", &format!("{}px", p.width));
        let _ = style.set_property("height", &format!("{}px", p.height));
        let _ = style.set_property("line-height", &format!("{}px", p.height));
        self.enabled.set(true);
        if !self.is_input_active() {
            focus_quietly(&self.input);
        }
    }

    /// Writes the attributes that describe the focused field to the input.
    fn apply_attributes(&self, attrs: &InputAttributes) {
        let input = &self.input;
        let _ = input.set_attribute("type", attrs.input_type);
        match attrs.input_mode {
            Some(mode) => {
                let _ = input.set_attribute("inputmode", mode);
            }
            None => {
                let _ = input.remove_attribute("inputmode");
            }
        }
        let _ = input.set_attribute("autocomplete", attrs.autocomplete);
        let _ = input.set_attribute("enterkeyhint", attrs.enter_key_hint);
        let _ = input.set_attribute("autocapitalize", attrs.autocapitalize);
        let _ = input.set_attribute("autocorrect", attrs.autocorrect);
        let _ = input.set_attribute(
            "spellcheck",
            if attrs.spellcheck { "true" } else { "false" },
        );
    }

    fn disable(&self) {
        self.widget.set(None);
        if !self.enabled.replace(false) {
            return;
        }
        if self.composing.replace(false) {
            self.post(Posted::Preedit(String::new(), None, None));
        }
        self.password.set(false);
        self.tab_next.set(false);
        self.tab_prev.set(false);
        self.clear_value();
        let _ = self.input.set_attribute("aria-hidden", "true");
        let _ = self.input.remove_attribute("aria-label");
        let _ = self.input.remove_attribute("aria-description");
        if self.is_input_active() {
            focus_quietly(&self.canvas);
        }
    }

    fn owned(target: &Option<EventTarget>) -> bool {
        target
            .as_ref()
            .and_then(|t| t.dyn_ref::<Element>())
            .is_some_and(|e| e.closest("[data-iron-owned]").ok().flatten().is_some())
    }

    /// Window-level focus relay. winit reports `Focused(false)` when the canvas
    /// blurs; moving focus between the canvas and our own elements must not
    /// look like that, while a real loss of window focus must.
    fn on_focus_change(&self, event: &FocusEvent, gained: bool) {
        let target = event.target();
        let related = event.related_target();
        let is_canvas = |t: &Option<EventTarget>| {
            t.as_ref()
                .is_some_and(|t| js_sys::Object::is(t.as_ref(), self.canvas.as_ref()))
        };
        let canvas_target = is_canvas(&target);
        let related_ours = Self::owned(&related) || is_canvas(&related);
        if canvas_target {
            if !gained && Self::owned(&related) {
                // Canvas -> our element: still the same window focus for winit.
                event.stop_immediate_propagation();
            }
            let source = if related
                .as_ref()
                .is_some_and(|t| js_sys::Object::is(t.as_ref(), self.input.as_ref()))
            {
                CanvasFocusSource::HiddenInput
            } else if related_ours {
                CanvasFocusSource::OtherOwned
            } else {
                CanvasFocusSource::Outside
            };
            if gained && reclaim_on_canvas_focus(self.enabled.get(), source) {
                // A click on the canvas while a text widget is focused: the
                // keyboard belongs to the input again (also when the focus
                // came from the input itself, see `reclaim_on_canvas_focus`).
                focus_quietly(&self.input);
            }
        } else if Self::owned(&target) && !related_ours {
            // Focus left (or came back to) the page from one of our elements:
            // tell winit, which only listens to the canvas.
            let kind = if gained { "focus" } else { "blur" };
            if let Ok(synthetic) = FocusEvent::new(kind) {
                let _ = self.canvas.dispatch_event(&synthetic);
            }
        }
    }
}

/// What one posted item does to the app.
///
/// Text typed for a field that no longer has the focus (the focus
/// moved while it waited in the queue) is dropped, so a composition left
/// behind in one field never lands in the next.
fn apply(app: &mut iron_host_winit::WinitApp, posted: Posted) {
    let still_focused =
        |target: Target| target.is_none_or(|widget| app.focused_widget() == Some(widget));
    match posted {
        Posted::Commit(_, target) | Posted::Preedit(_, _, target) if !still_focused(target) => {}
        Posted::Commit(text, _) => {
            app.report_user_input(iron_host_winit::UserInput::Text(text.clone()));
            app.inject_text_commit(text);
        }
        Posted::Preedit(text, cursor, _) => {
            app.inject_ime_preedit(text, cursor);
        }
        Posted::Key(key_code, ctrl) => {
            app.report_user_input(iron_host_winit::UserInput::Key {
                key_code,
                shift: false,
                ctrl,
                alt: false,
            });
            app.inject_key(key_code, ctrl);
        }
        Posted::Shortcut(key_code) => {
            app.inject_key_with(key_code, false, true, false);
        }
    }
}

/// The conductor applied a posted batch. The bridge goes on with what waited
/// behind it on the next microtask, when the event loop is idle again (a key
/// re-dispatched from inside the loop's own turn would be queued by winit
/// behind the rest of that turn).
fn job_done() {
    wasm_bindgen_futures::spawn_local(async {
        let inner = BRIDGE.with(|slot| slot.borrow().as_ref().map(|b| b.inner.clone()));
        if let Some(inner) = inner {
            inner.in_flight.set(false);
            inner.pump();
        }
    });
}

iron_thread_store::thread_store! {
    static TIMEOUT: RefCell<Option<Closure<dyn FnMut()>>> = const { RefCell::new(None) };
    static BRIDGE: RefCell<Option<TextBridge>> = const { RefCell::new(None) };
}

impl TextBridge {
    fn new(handle: MainHandle) -> Result<Self, JsValue> {
        let window = web_sys::window().ok_or("no window")?;
        let document = window.document().ok_or("no document")?;
        let canvas = find_canvas().ok_or("no canvas yet")?;
        let input = document
            .create_element("input")?
            .dyn_into::<HtmlElement>()?;
        // Not in the document yet: a failure while configuring it leaves
        // nothing behind. From the append on, `cleanup` removes it on any error.
        input.set_attribute("id", "iron-text-input")?;
        input.set_attribute(OWNED_ATTRIBUTE, "text-input")?;
        input.set_attribute("type", "text")?;
        input.set_attribute("autocomplete", "off")?;
        input.set_attribute("autocapitalize", "off")?;
        input.set_attribute("autocorrect", "off")?;
        input.set_attribute("spellcheck", "false")?;
        input.set_attribute("enterkeyhint", "enter")?;
        input.set_attribute("aria-hidden", "true")?;
        set_style(&input, INPUT_STYLE);
        document.body().ok_or("no body")?.append_child(&input)?;
        let mut cleanup = DomCleanup {
            input: input.clone(),
            registered: Vec::new(),
        };

        // Typed, composed, pasted or keyed by the user: the urgent lane,
        // so it never waits behind progress jobs.
        let post: PostBatch = Box::new(move |batch: Vec<Posted>| {
            handle
                .post_with(
                    Priority::Urgent,
                    host_job(move |app| {
                        for posted in batch {
                            apply(app, posted);
                        }
                        job_done();
                    }),
                )
                .is_ok()
        });
        let inner = Rc::new(Inner {
            document: document.clone(),
            input: input.clone(),
            canvas,
            post,
            outbox: RefCell::new(VecDeque::new()),
            in_flight: Cell::new(false),
            enabled: Cell::new(false),
            password: Cell::new(false),
            attributes: Cell::new(None),
            tab_next: Cell::new(false),
            tab_prev: Cell::new(false),
            composing: Cell::new(false),
            composition_widget: Cell::new(None),
            widget: Cell::new(None),
            timer: Cell::new(None),
        });

        let weak = Rc::downgrade(&inner);
        TIMEOUT.with(|slot| {
            // One shared closure for the whole page; the bridge is a singleton.
            *slot.borrow_mut() = Some(Closure::new(move || {
                if let Some(inner) = weak.upgrade() {
                    inner.flush_held();
                }
            }));
        });

        macro_rules! typed {
            ($name:literal, $ty:ty, $method:ident $(, $arg:expr)?) => {{
                let inner = inner.clone();
                cleanup.listen(
                    input.as_ref(),
                    $name,
                    false,
                    Box::new(move |event: Event| {
                        if let Ok(event) = event.dyn_into::<$ty>() {
                            inner.$method(&event $(, $arg)?);
                        }
                    }),
                )?;
            }};
        }
        typed!("keydown", KeyboardEvent, on_key, true);
        typed!("keyup", KeyboardEvent, on_key, false);
        typed!("beforeinput", InputEvent, on_beforeinput);
        typed!(
            "compositionstart",
            CompositionEvent,
            on_composition,
            CompositionPhase::Start
        );
        typed!(
            "compositionupdate",
            CompositionEvent,
            on_composition,
            CompositionPhase::Update
        );
        typed!(
            "compositionend",
            CompositionEvent,
            on_composition,
            CompositionPhase::End
        );
        typed!("paste", ClipboardEvent, on_paste);
        typed!("copy", ClipboardEvent, on_copy);
        typed!("cut", ClipboardEvent, on_copy);
        {
            // Whatever the browser inserted anyway (autofill, drop) is not engine
            // text: keep the input empty.
            let inner = inner.clone();
            cleanup.listen(
                input.as_ref(),
                "input",
                false,
                Box::new(move |_| {
                    if !inner.composing.get() {
                        inner.clear_value();
                    }
                }),
            )?;
        }
        for (name, gained) in [("blur", false), ("focus", true)] {
            let inner = inner.clone();
            cleanup.listen(
                document.as_ref(),
                name,
                true,
                Box::new(move |event: Event| {
                    if let Ok(event) = event.dyn_into::<FocusEvent>() {
                        inner.on_focus_change(&event, gained);
                    }
                }),
            )?;
        }
        Ok(TextBridge {
            inner,
            _dom: cleanup,
        })
    }
}

/// Names the focused field for assistive technology: the engine's label and
/// description go on the hidden input, which is what a screen reader reads
/// while the user types.
pub fn describe(label: Option<&str>, description: Option<&str>) {
    BRIDGE.with(|slot| {
        if let Some(bridge) = slot.borrow().as_ref() {
            let input = &bridge.inner.input;
            match label {
                Some(l) if !l.is_empty() => {
                    let _ = input.set_attribute("aria-label", l);
                }
                _ => {
                    let _ = input.remove_attribute("aria-label");
                }
            }
            match description {
                Some(d) if !d.is_empty() => {
                    let _ = input.set_attribute("aria-description", d);
                }
                _ => {
                    let _ = input.remove_attribute("aria-description");
                }
            }
        }
    });
}

/// The engine's IME observer: builds the bridge on the first text focus (the
/// canvas exists by then) and keeps it in step afterwards.
pub fn observer(handle: MainHandle) -> ImeObserver {
    Box::new(move |state: Option<ImeState>| {
        let existing = BRIDGE.with(|slot| slot.borrow().as_ref().map(|b| b.inner.clone()));
        let inner = match existing {
            Some(inner) => inner,
            None => {
                if state.is_none() {
                    return;
                }
                match TextBridge::new(handle.clone()) {
                    Ok(bridge) => {
                        let inner = bridge.inner.clone();
                        BRIDGE.with(|slot| *slot.borrow_mut() = Some(bridge));
                        inner
                    }
                    Err(error) => {
                        web_sys::console::warn_1(&error);
                        return;
                    }
                }
            }
        };
        inner.set_state(state);
    })
}

/// Facts for the probe: is the hidden input currently the focused element?
pub fn is_focused() -> bool {
    BRIDGE.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|b| b.inner.enabled.get() && b.inner.is_input_active())
    })
}
