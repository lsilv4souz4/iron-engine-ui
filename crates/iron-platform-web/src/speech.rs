//! Dictation with the browser's `SpeechRecognition` (wasm32 only).
//!
//! Chrome and Edge expose it (Chrome as `webkitSpeechRecognition`); Firefox
//! does not, and then [`BrowserSpeechRecognizer::is_supported`] is `false`
//! and `start` answers [`SpeechError::Unsupported`]. `web-sys` only has the
//! type behind its unstable flag, so the object is driven through
//! `js_sys::Reflect`: `continuous = true`, `interimResults` from the options,
//! `lang` from the language tag.
//!
//! `result` → `Partial`/`Final` ([`crate::speech_map::result_events`]),
//! `error` → `Error` ([`crate::speech_map::error_from_code`]), `end` → `Ended`.
//! The browser itself asks for the microphone permission on the first
//! `start`; a refusal arrives as `not-allowed` →
//! [`SpeechError::PermissionDenied`].
//!
//! ## Silence rule
//!
//! Even with `continuous = true` the browser ends a recognition by itself
//! after a pause. The session follows the shared rule instead
//! ([`iron_platform::speech::silence_timeout`], 8 s by default): on `end` it
//! starts the same object again ([`crate::speech_map::after_end`]) until the
//! user stopped, an error was reported, or no text was recognized for the
//! timeout; `no-speech` errors are part of that rule, not failures. While the
//! session listens, one `setTimeout` waits for the rule's deadline and then
//! stops the recognition; it is cleared when the session finishes or is
//! cancelled, so nothing runs at rest.
//!
//! ## Microphone level
//!
//! `SpeechRecognition` reports no level: [`crate::speech_meter`] reads the
//! microphone through an `AnalyserNode` once per animation frame and sends
//! `Level`; it stops on stop, `end`, cancel and drop. It opens its stream
//! (`getUserMedia`) only after the recognition's `audiostart` event, when
//! the browser already captures and the permission is granted, so the user
//! never sees two microphone prompts; a session whose audio never starts
//! (permission refused) has no meter at all.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use iron_platform::speech::SilenceWatch;
use iron_platform::{SpeechError, SpeechEvent, SpeechOptions, SpeechRecognizer, SpeechSink};
use js_sys::{Array, Function, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::speech_map::{self, EndAction};
use crate::speech_meter::WebMeter;

type Handler = Closure<dyn FnMut(JsValue)>;
type TimerCallback = Closure<dyn FnMut()>;

/// What the handlers of one session share.
struct Shared {
    recognition: JsValue,
    sink: SpeechSink,
    /// `false` once the session finished or was cancelled.
    alive: bool,
    /// The user stopped: the next `end` finishes.
    stopping: bool,
    /// An error was reported: the next `end` finishes.
    failed: bool,
    watch: SilenceWatch,
    /// `Date.now()` at the start (ms), the clock of `watch`.
    started_ms: f64,
    /// Pending silence check (`setTimeout` handle) and its callback; the
    /// callback holds the state, so finishing takes it to break the cycle.
    timer: Option<i32>,
    check: Option<TimerCallback>,
    meter: WebMeter,
}

type State = Rc<RefCell<Shared>>;

impl Shared {
    /// Time since the session started.
    fn at(&self) -> Duration {
        Duration::from_secs_f64((js_sys::Date::now() - self.started_ms).max(0.0) / 1000.0)
    }

    /// Clears the silence check and the meter; the session is silent after.
    fn close(&mut self) -> Option<TimerCallback> {
        self.alive = false;
        if let (Some(timer), Some(window)) = (self.timer.take(), web_sys::window()) {
            window.clear_timeout_with_handle(timer);
        }
        self.meter.stop();
        // Dropped by the caller, outside this borrow; the timer was cleared,
        // so the browser never calls it again.
        self.check.take()
    }
}

/// Arms the silence check for the rule's deadline (from the session's
/// current state).
fn schedule_check(state: &State) {
    let mut s = state.borrow_mut();
    if !s.alive {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    if let Some(timer) = s.timer.take() {
        window.clear_timeout_with_handle(timer);
    }
    let left = s.watch.remaining(s.at());
    // A little past the deadline, so the check finds it expired.
    let ms = i32::try_from(left.as_millis().saturating_add(50)).unwrap_or(i32::MAX);
    s.timer = s.check.as_ref().and_then(|check| {
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                check.as_ref().unchecked_ref(),
                ms,
            )
            .ok()
    });
}

/// The silence check: stops the recognition once the rule expired (its
/// `end` then finishes the session), else waits again.
fn check_silence(state: &State) {
    let expired = {
        let mut s = state.borrow_mut();
        s.timer = None;
        if !s.alive || s.stopping {
            return;
        }
        s.watch.expired(s.at())
    };
    if expired {
        let recognition = state.borrow().recognition.clone();
        let _ = call(&recognition, "stop");
    } else {
        schedule_check(state);
    }
}

/// One `SpeechRecognition` object and the handlers it calls.
struct WebSession {
    state: State,
    _handlers: Vec<Handler>,
}

impl WebSession {
    /// Silences the session and detaches its handlers, so the browser never
    /// calls a dropped closure.
    fn detach(&self) {
        let (check, recognition) = {
            let mut s = self.state.borrow_mut();
            (s.close(), s.recognition.clone())
        };
        drop(check);
        for name in ["onresult", "onerror", "onend", "onaudiostart"] {
            let _ = Reflect::set(&recognition, &JsValue::from_str(name), &JsValue::NULL);
        }
    }
}

/// Dictation with the browser's `SpeechRecognition`.
#[derive(Default)]
pub struct BrowserSpeechRecognizer {
    session: Option<WebSession>,
}

impl std::fmt::Debug for BrowserSpeechRecognizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserSpeechRecognizer")
            .field("session", &self.session.is_some())
            .finish()
    }
}

impl BrowserSpeechRecognizer {
    /// A recognizer with no session.
    pub fn new() -> Self {
        Self::default()
    }
}

/// `SpeechRecognition` or `webkitSpeechRecognition`, if the browser has one.
fn constructor() -> Option<Function> {
    let window = web_sys::window()?;
    ["SpeechRecognition", "webkitSpeechRecognition"]
        .into_iter()
        .find_map(|name| {
            Reflect::get(&window, &JsValue::from_str(name))
                .ok()
                .and_then(|value| value.dyn_into::<Function>().ok())
        })
}

fn js_text(value: &JsValue) -> String {
    value
        .as_string()
        .or_else(|| {
            Reflect::get(value, &JsValue::from_str("message"))
                .ok()
                .and_then(|m| m.as_string())
        })
        .unwrap_or_else(|| "unknown error".to_owned())
}

fn get(target: &JsValue, key: &str) -> JsValue {
    Reflect::get(target, &JsValue::from_str(key)).unwrap_or(JsValue::UNDEFINED)
}

fn call(target: &JsValue, method: &str) -> Result<(), SpeechError> {
    let function = get(target, method)
        .dyn_into::<Function>()
        .map_err(|_| SpeechError::Unsupported)?;
    function
        .call0(target)
        .map(|_| ())
        .map_err(|e| SpeechError::Other(format!("{method}: {}", js_text(&e))))
}

/// `(isFinal, transcript)` of `event.results` from `event.resultIndex` on.
fn read_results(event: &JsValue) -> Vec<(bool, String)> {
    let start = get(event, "resultIndex").as_f64().unwrap_or(0.0).max(0.0) as u32;
    let results = get(event, "results");
    let length = get(&results, "length").as_f64().unwrap_or(0.0).max(0.0) as u32;
    (start..length)
        .filter_map(|index| {
            let result = Reflect::get_u32(&results, index).ok()?;
            let is_final = get(&result, "isFinal").as_bool().unwrap_or(false);
            let best = Reflect::get_u32(&result, 0).ok()?;
            Some((is_final, get(&best, "transcript").as_string()?))
        })
        .collect()
}

/// A browser event handler that runs only while the session is alive.
fn handler(state: &State, f: impl Fn(&State, &JsValue) + 'static) -> Handler {
    let state = state.clone();
    Closure::new(move |event: JsValue| {
        if state.borrow().alive {
            f(&state, &event);
        }
    })
}

/// Sends `events` to the session's sink (no borrow held while it runs).
fn send(state: &State, events: impl IntoIterator<Item = SpeechEvent>) {
    let sink = state.borrow().sink.clone();
    for event in events {
        sink(event);
    }
}

fn on_result(state: &State, event: &JsValue) {
    let events = speech_map::result_events(&read_results(event));
    {
        let mut s = state.borrow_mut();
        let at = s.at();
        for event in &events {
            s.watch.note(event, at);
        }
    }
    send(state, events);
}

fn on_error(state: &State, event: &JsValue) {
    let code = get(event, "error").as_string().unwrap_or_default();
    if speech_map::is_silence(&code) {
        // The `end` that follows applies the silence rule.
        return;
    }
    let message = get(event, "message").as_string().unwrap_or_default();
    if let Some(error) = speech_map::error_from_code(&code, &message) {
        state.borrow_mut().failed = true;
        send(state, [SpeechEvent::Error(error)]);
    }
}

/// `audiostart`: the browser is capturing, so the microphone permission is
/// granted; only now the meter opens its own stream, which therefore never
/// shows a second permission prompt. A restart fires it again; the meter
/// is already running then.
fn on_audio_start(state: &State) {
    let (meter, sink, stopping) = {
        let s = state.borrow();
        (s.meter.clone(), s.sink.clone(), s.stopping)
    };
    if !stopping {
        meter.start(sink);
    }
}

fn on_end(state: &State) {
    let action = {
        let s = state.borrow();
        speech_map::after_end(s.stopping, s.failed, &s.watch, s.at())
    };
    let events = match action {
        EndAction::Restart => {
            let recognition = state.borrow().recognition.clone();
            match call(&recognition, "start") {
                Ok(()) => {
                    schedule_check(state);
                    return;
                }
                Err(error) => vec![SpeechEvent::Error(error), SpeechEvent::Ended],
            }
        }
        EndAction::Finish(events) => events,
    };
    let check = state.borrow_mut().close();
    drop(check);
    send(state, events);
}

impl SpeechRecognizer for BrowserSpeechRecognizer {
    fn is_supported(&self) -> bool {
        constructor().is_some()
    }

    fn start(&mut self, options: &SpeechOptions, events: SpeechSink) -> Result<(), SpeechError> {
        self.cancel();
        let constructor = constructor().ok_or(SpeechError::Unsupported)?;
        let recognition = Reflect::construct(&constructor, &Array::new())
            .map_err(|e| SpeechError::Other(format!("SpeechRecognition: {}", js_text(&e))))?;
        let set = |key: &str, value: &JsValue| {
            let _ = Reflect::set(&recognition, &JsValue::from_str(key), value);
        };
        set("continuous", &JsValue::TRUE);
        set(
            "interimResults",
            &JsValue::from_bool(options.interim_results),
        );
        if let Some(language) = options.language.as_deref().filter(|l| !l.is_empty()) {
            set("lang", &JsValue::from_str(language));
        }
        let state: State = Rc::new(RefCell::new(Shared {
            recognition: recognition.clone(),
            sink: events.clone(),
            alive: true,
            stopping: false,
            failed: false,
            watch: SilenceWatch::with_current_timeout(),
            started_ms: js_sys::Date::now(),
            timer: None,
            check: None,
            meter: WebMeter::default(),
        }));
        let check: TimerCallback = {
            let state = state.clone();
            Closure::new(move || check_silence(&state))
        };
        state.borrow_mut().check = Some(check);
        let handlers = vec![
            handler(&state, on_result),
            handler(&state, on_error),
            handler(&state, |state, _| on_end(state)),
            handler(&state, |state, _| on_audio_start(state)),
        ];
        let names = ["onresult", "onerror", "onend", "onaudiostart"];
        for (name, handler) in names.iter().zip(&handlers) {
            set(name, handler.as_ref().unchecked_ref());
        }
        let session = WebSession {
            state,
            _handlers: handlers,
        };
        if let Err(error) = call(&recognition, "start") {
            session.detach();
            return Err(error);
        }
        schedule_check(&session.state);
        self.session = Some(session);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(session) = &self.session {
            let (recognition, meter) = {
                let mut s = session.state.borrow_mut();
                s.stopping = true;
                (s.recognition.clone(), s.meter.clone())
            };
            meter.stop();
            let _ = call(&recognition, "stop");
        }
    }

    fn cancel(&mut self) {
        if let Some(session) = self.session.take() {
            session.detach();
            let recognition = session.state.borrow().recognition.clone();
            let _ = call(&recognition, "abort");
        }
    }
}

impl Drop for BrowserSpeechRecognizer {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use web_sys::{Event, EventTarget};

    // The sink is `Send + Sync`, so the recognizer it cancels is reached
    // through the thread (wasm32 has one thread).
    iron_thread_store::thread_store! {
        static RECOGNIZER: RefCell<Option<Rc<RefCell<BrowserSpeechRecognizer>>>> =
            const { RefCell::new(None) };
    }

    /// `false` on Node, which has no DOM or `SpeechRecognition`: the test needs
    /// the browser (`WASM_BINDGEN_USE_BROWSER=1`) and is skipped elsewhere.
    fn browser() -> bool {
        web_sys::window().is_some()
    }

    /// A `result` event with one final phrase, as the browser dispatches it.
    fn final_result(text: &str) -> Option<Event> {
        let alternative = js_sys::Object::new();
        Reflect::set(&alternative, &"transcript".into(), &text.into()).ok()?;
        let result = Array::of1(&alternative);
        Reflect::set(&result, &"isFinal".into(), &JsValue::TRUE).ok()?;
        let results = Array::of1(&result);
        let event = Event::new("result").ok()?;
        Reflect::set(&event, &"results".into(), &results).ok()?;
        Reflect::set(&event, &"resultIndex".into(), &JsValue::from_f64(0.0)).ok()?;
        Some(event)
    }

    /// `cancel` from the sink of a final result (inside the recognition's
    /// own `onresult` handler) ends the session without a panic, and the
    /// handlers no longer run.
    #[test]
    fn a_cancel_from_the_sink_of_a_result_ends_the_session() {
        if !browser() {
            wasm_bindgen_test::console_log!("SKIPPED (no browser): the test needs a page");
            return;
        }
        let recognizer = Rc::new(RefCell::new(BrowserSpeechRecognizer::default()));
        RECOGNIZER.with(|slot| *slot.borrow_mut() = Some(recognizer.clone()));
        let events = Arc::new(AtomicU32::new(0));
        let counted = events.clone();
        let sink: SpeechSink = Arc::new(move |event| {
            if let SpeechEvent::Final(_) = event {
                counted.fetch_add(1, Ordering::SeqCst);
                RECOGNIZER.with(|slot| {
                    if let Some(recognizer) = slot.borrow().as_ref() {
                        recognizer.borrow_mut().cancel();
                    }
                });
            }
        });
        let started = recognizer
            .borrow_mut()
            .start(&SpeechOptions::default(), sink);
        assert!(started.is_ok(), "the browser starts a recognition");
        let recognition = recognizer
            .borrow()
            .session
            .as_ref()
            .map(|session| session.state.borrow().recognition.clone());
        let target = recognition.and_then(|r| r.dyn_into::<EventTarget>().ok());
        assert!(target.is_some(), "the session has a recognition object");
        let first = final_result("first");
        assert!(first.is_some(), "the test builds a result event");
        if let (Some(target), Some(first)) = (&target, &first) {
            let _ = target.dispatch_event(first);
        }
        assert_eq!(events.load(Ordering::SeqCst), 1, "the sink got the phrase");
        assert!(
            recognizer.borrow().session.is_none(),
            "cancel from the sink ended the session"
        );
        if let (Some(target), Some(second)) = (&target, final_result("second")) {
            let _ = target.dispatch_event(&second);
        }
        assert_eq!(
            events.load(Ordering::SeqCst),
            1,
            "a cancelled session delivers nothing more"
        );
        RECOGNIZER.with(|slot| slot.borrow_mut().take());
    }
}
