//! `Md3DictationButton` driven by the scriptable mock recognizer
//! (no microphone). Each test thread installs its own recognizer.

use super::*;
use iron_engine_core::core::accessibility::{take_announcements, Announcement};
use iron_engine_core::core::interaction::{pending_text_commit, take_text_commit_request};
use iron_engine_core::js::events::DomEvent;
use iron_platform::set_speech_recognizer;
use iron_platform::speech::{take_speech_recognizer, MockSpeechHandle, MockSpeechRecognizer};
use std::cell::RefCell;

const RECT: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 320.0,
    height: 48.0,
};

/// Installs `mock` for this test thread and clears the announcement queue.
fn install(mock: MockSpeechRecognizer) {
    let _ = take_speech_recognizer();
    let _ = set_speech_recognizer(Box::new(mock));
    let _ = take_announcements();
    let _ = take_text_commit_request();
}

fn mock() -> (MockSpeechRecognizer, MockSpeechHandle) {
    MockSpeechRecognizer::new()
}

fn mounted(mut button: Md3DictationButton) -> Md3DictationButton {
    let mut engine = LayoutEngine::new();
    button.layout(
        &mut engine,
        &CssContext::new(400.0, 300.0).with_locale(Locale::EnUs),
    );
    button
}

fn relayout(button: &mut Md3DictationButton) {
    let mut engine = LayoutEngine::new();
    button.layout(
        &mut engine,
        &CssContext::new(400.0, 300.0).with_locale(Locale::EnUs),
    );
}

fn icon_button(button: &Md3DictationButton) -> Option<&Md3IconButton> {
    button
        .children
        .first()
        .and_then(|c| c.as_any().downcast_ref::<Md3IconButton>())
}

fn click(button: &mut Md3DictationButton) {
    let target = button.children.first().map_or(button.id, |c| c.id());
    button.dispatch_event_to_target(target, &DomEvent::click(24.0, 24.0), RECT);
    relayout(button);
}

fn shown_status(button: &Md3DictationButton) -> String {
    button
        .children
        .get(1)
        .and_then(|c| c.as_any().downcast_ref::<Md3Text>())
        .map(Md3Text::text)
        .unwrap_or_default()
}

fn said() -> Vec<Announcement> {
    take_announcements()
}

fn texts(announcements: &[Announcement]) -> Vec<&str> {
    announcements.iter().map(|a| a.text.as_str()).collect()
}

#[test]
fn dictation_start_partial_final_and_stop_with_a_signal_target() {
    let (recognizer, handle) = mock();
    install(recognizer);
    let note = Signal::new("Note:".to_string());
    let finals = Rc::new(RefCell::new(Vec::new()));
    let seen = finals.clone();
    let mut button = mounted(
        Md3DictationButton::new()
            .with_language("pt-BR")
            .with_target(note)
            .with_label_visible(true)
            .with_on_final(move |t| seen.borrow_mut().push(t.to_owned())),
    );
    assert_eq!(button.state(), &DictationState::Idle);
    assert_eq!(icon_button(&button).map(|b| b.icon), Some("mic"));
    assert_eq!(
        icon_button(&button).and_then(|b| b.tooltip_text()),
        Some("Dictate")
    );

    click(&mut button);
    assert!(button.is_listening());
    assert!(handle.is_listening());
    assert_eq!(
        handle.starts(),
        [SpeechOptions {
            language: Some("pt-BR".into()),
            interim_results: true
        }]
    );
    assert_eq!(icon_button(&button).map(|b| b.icon), Some("stop"));
    assert_eq!(
        icon_button(&button).map(|b| b.accessible_name.as_str()),
        Some("Stop dictation")
    );
    assert_eq!(shown_status(&button), "Listening…", "label until words");
    let start = said();
    assert_eq!(texts(&start), ["Listening…"]);
    assert_eq!(start[0].live, AccessibleLive::Polite);

    handle.emit(SpeechEvent::Partial("hello wor".into()));
    let _ = button.tick(1.0 / 60.0);
    assert_eq!(button.partial_text(), "hello wor");
    assert_eq!(
        shown_status(&button),
        "hello wor",
        "interim text in the bubble"
    );
    assert!(button.shows_bubble());
    let partial = said();
    assert_eq!(texts(&partial), ["hello wor"]);
    assert_eq!(
        partial[0].live,
        AccessibleLive::Polite,
        "announced politely"
    );

    handle.emit(SpeechEvent::Final("hello world".into()));
    let _ = button.tick(1.0 / 60.0);
    assert_eq!(note.get_untracked(), "Note: hello world");
    assert_eq!(button.partial_text(), "");
    handle.emit(SpeechEvent::Final("again".into()));
    let _ = button.tick(1.0 / 60.0);
    assert_eq!(note.get_untracked(), "Note: hello world again");
    assert_eq!(*finals.borrow(), ["hello world", "again"]);

    // Click again: stop; the mock answers `Ended` and the button goes idle.
    click(&mut button);
    assert_eq!(handle.stops(), 1);
    let _ = button.tick(1.0 / 60.0);
    assert_eq!(button.state(), &DictationState::Idle);
    assert_eq!(icon_button(&button).map(|b| b.icon), Some("mic"));
    assert_eq!(shown_status(&button), "");
}

#[test]
fn dictation_field_target_goes_through_the_text_commit_path() {
    let (recognizer, handle) = mock();
    install(recognizer);
    let field = WidgetId::from_key("dictation-field");
    let mut button = mounted(Md3DictationButton::new().with_target(field));
    button.start();
    handle.emit(SpeechEvent::Final("first phrase".into()));
    let _ = button.tick(0.0);
    assert_eq!(
        pending_text_commit(),
        Some((field, "first phrase".to_string()))
    );
    handle.emit(SpeechEvent::Final("second".into()));
    let _ = button.tick(0.0);
    assert_eq!(
        take_text_commit_request(),
        Some((field, "first phrase second".to_string())),
        "dictated phrases are separated and queue up until the layout"
    );
}

#[test]
fn dictation_cancel_drops_the_session_without_text() {
    let (recognizer, handle) = mock();
    install(recognizer.with_script([SpeechEvent::Partial("draft".into())]));
    let note = Signal::new(String::new());
    let mut button = mounted(Md3DictationButton::new().with_target(note));
    button.start();
    assert_eq!(button.partial_text(), "draft", "synchronous script applied");
    button.cancel();
    assert_eq!(handle.cancels(), 1);
    assert_eq!(button.state(), &DictationState::Idle);
    assert_eq!(button.partial_text(), "");
    // A late event of the cancelled session never reaches the button.
    handle.emit(SpeechEvent::Final("late".into()));
    relayout(&mut button);
    assert!(settles(&mut button), "nothing left to animate");
    assert_eq!(note.get_untracked(), "");
    assert!(button.tick_idle());
}

#[test]
fn dictation_every_error_maps_to_its_string_and_announcement() {
    let cases = [
        (
            SpeechError::PermissionDenied,
            "Microphone permission denied",
        ),
        (SpeechError::NoMatch, "Dictation failed"),
        (SpeechError::Network, "Dictation failed"),
        (SpeechError::Other("boom".into()), "Dictation failed"),
    ];
    for (error, text) in cases {
        // Failing at start.
        let (recognizer, _) = mock();
        install(recognizer.with_start_error(error.clone()));
        let mut button = mounted(Md3DictationButton::new());
        click(&mut button);
        assert_eq!(button.state(), &DictationState::Failed(error.clone()));
        assert_eq!(shown_status(&button), text, "{error:?} inline");
        let announced = said();
        assert_eq!(texts(&announced), [text], "{error:?} announced");
        assert_eq!(announced[0].live, AccessibleLive::Assertive);
        assert!(!icon_button(&button).is_some_and(|b| b.disabled));

        // Failing during the session: Error, then Ended.
        let (recognizer, handle) = mock();
        install(recognizer);
        let mut button = mounted(Md3DictationButton::new());
        button.start();
        let _ = said();
        handle.emit_all([SpeechEvent::Error(error.clone()), SpeechEvent::Ended]);
        let _ = button.tick(0.0);
        relayout(&mut button);
        assert_eq!(button.state(), &DictationState::Failed(error.clone()));
        assert_eq!(shown_status(&button), text);
        assert_eq!(texts(&said()), [text]);
        // The next start clears the message.
        button.start();
        assert!(button.is_listening());
        relayout(&mut button);
        assert_eq!(shown_status(&button), "");
    }
    let strings = UiStrings::of(Locale::EnUs);
    assert_eq!(
        dictation_error_text(strings, &SpeechError::Unsupported),
        "Dictation is not available on this device"
    );
}

#[test]
fn dictation_unsupported_platform_shows_a_disabled_button_with_the_reason() {
    let (recognizer, handle) = mock();
    install(recognizer.unsupported());
    let mut button = mounted(Md3DictationButton::new());
    assert_eq!(button.state(), &DictationState::Unsupported);
    let inner = icon_button(&button);
    assert!(inner.is_some_and(|b| b.disabled), "shown, not hidden");
    assert_eq!(
        inner.and_then(|b| b.tooltip_text()),
        Some("Dictation is not available on this device")
    );
    button.start();
    assert!(handle.starts().is_empty(), "never starts");
    assert!(settles(&mut button), "nothing left to animate");
    assert!(button.tick_idle());

    // A recognizer that only learns it is unsupported at start.
    let (recognizer, _) = mock();
    install(recognizer.with_start_error(SpeechError::Unsupported));
    let mut button = mounted(Md3DictationButton::new());
    click(&mut button);
    assert_eq!(button.state(), &DictationState::Unsupported);
    assert!(icon_button(&button).is_some_and(|b| b.disabled));
    assert_eq!(
        texts(&said()),
        ["Dictation is not available on this device"]
    );
}

#[test]
fn dictation_tick_is_false_when_idle() {
    let (recognizer, handle) = mock();
    install(recognizer);
    let mut button = mounted(Md3DictationButton::new());
    assert!(!tick_child(&mut button, 1.0 / 60.0), "idle: no work");
    assert!(button.tick_idle());
    button.start();
    assert!(!button.tick_idle(), "listening: visited");
    assert!(button.tick(1.0 / 60.0), "the ring animates while listening");
    button.stop();
    assert_eq!(handle.stops(), 1);
    assert!(!button.tick(1.0 / 60.0), "the end stops the animation");
    assert!(!tick_child(&mut button, 1.0 / 60.0));
    assert!(button.tick_idle(), "idle again");
}

#[test]
fn dictation_level_drives_the_ring_and_reduced_motion_freezes_it() {
    let (recognizer, handle) = mock();
    install(recognizer);
    let mut button = mounted(Md3DictationButton::new());
    button.start();
    // Without a level the ring pulses.
    let before = button.ring_diameter(40.0);
    assert!(button.tick(0.4));
    assert!(button.ring_diameter(40.0) > before, "pulse grows");

    handle.emit(SpeechEvent::Level(1.0));
    assert!(button.tick(1.0), "smoothing toward the level");
    assert!(
        (button.ring_diameter(40.0) - 50.0).abs() < 0.01,
        "full level"
    );
    handle.emit(SpeechEvent::Level(0.0));
    assert!(button.tick(1.0));
    assert!((button.ring_diameter(40.0) - 42.0).abs() < 0.01, "silence");

    let mut paint = Vec::new();
    button.render(RECT, RECT, &ThemeManager::default(), &mut paint);
    assert_eq!(paint.len(), 1, "the ring");
    assert!(paint[0].border_width() > 0.0, "a stroke, not a fill");

    button.set_reduced_motion(true);
    handle.emit(SpeechEvent::Level(1.0));
    assert!(!button.tick(1.0), "reduced motion: no animation frames");
    assert_eq!(button.ring_diameter(40.0), 44.0, "static ring");
    assert!(button.is_listening(), "events still arrive");
    assert!(!button.tick_idle(), "still visited on wake-ups");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn dictation_events_wake_the_host_from_another_thread() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (recognizer, handle) = mock();
    install(recognizer);
    let mut button = mounted(Md3DictationButton::new().with_interim_results(false));
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    button.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    button.start();
    assert_eq!(
        handle.starts().first().map(|o| o.interim_results),
        Some(false)
    );
    let remote = handle.clone();
    let joined = std::thread::spawn(move || remote.emit(SpeechEvent::Partial("x".into()))).join();
    assert!(joined.is_ok());
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "one wake per event");
    assert!(button.inbox.has_pending());
    let _ = button.tick(0.0);
    assert_eq!(button.partial_text(), "x");
}

#[test]
fn dictation_rtl_puts_the_ring_on_the_right() {
    let (recognizer, _) = mock();
    install(recognizer);
    let mut button = Md3DictationButton::new();
    let mut engine = LayoutEngine::new();
    button.layout(
        &mut engine,
        &CssContext::new(400.0, 300.0)
            .with_locale(Locale::EnUs)
            .with_direction(iron_engine_core::core::theme::TextDirection::Rtl),
    );
    // The row stays `Row`; the engine runs it from the right in RTL.
    assert_eq!(
        button.flex_style().direction,
        iron_engine_core::layout::FlexDirection::Row
    );
    button.start();
    let mut paint = Vec::new();
    button.render(RECT, RECT, &ThemeManager::default(), &mut paint);
    let ring = paint.first().map(|p| p.bounds[0] + p.bounds[2] / 2.0);
    assert_eq!(ring, Some(RECT.width - 24.0), "ring centered on the button");
}

#[test]
fn dictation_keyed_id_gives_a_stable_inner_id() {
    let (recognizer, _) = mock();
    install(recognizer);
    let key = WidgetId::from_key("mic-key");
    let a = mounted(Md3DictationButton::new().with_id(key));
    let b = mounted(Md3DictationButton::new().with_id(key));
    let inner = |b: &Md3DictationButton| b.children.first().map(|c| c.id());
    assert_eq!(inner(&a), inner(&b));
    assert_ne!(inner(&a), Some(key));
}

/// Ticks like the host until nothing animates (child state layers settle
/// after a rebuild); `false` if it never does.
fn settles(button: &mut Md3DictationButton) -> bool {
    (0..300).any(|_| !tick_child(button, 1.0 / 60.0)) && !tick_child(button, 1.0 / 60.0)
}

/// Runs one session that hears `phrases`, then stops it.
fn dictate_session(button: &mut Md3DictationButton, handle: &MockSpeechHandle, phrases: &[&str]) {
    click(button);
    assert!(button.is_listening());
    for phrase in phrases {
        handle.emit(SpeechEvent::Final((*phrase).into()));
        let _ = button.tick(1.0 / 60.0);
    }
    click(button);
    let _ = button.tick(1.0 / 60.0);
    assert_eq!(button.state(), &DictationState::Idle);
}

#[test]
fn dictation_signal_target_undoes_one_session_per_step() {
    let (recognizer, handle) = mock();
    install(recognizer);
    let note = Signal::new("Note:".to_string());
    let mut button = mounted(Md3DictationButton::new().with_target(note));
    assert!(!button.can_undo());
    assert!(!button.undo(), "nothing dictated yet");

    dictate_session(&mut button, &handle, &["hello world", "again"]);
    assert_eq!(note.get_untracked(), "Note: hello world again");
    dictate_session(&mut button, &handle, &["bye"]);
    assert_eq!(note.get_untracked(), "Note: hello world again bye");

    assert!(button.can_undo());
    assert!(button.undo());
    assert_eq!(
        note.get_untracked(),
        "Note: hello world again",
        "one undo removes the whole last session"
    );
    assert!(button.undo());
    assert_eq!(
        note.get_untracked(),
        "Note:",
        "both phrases of the first session"
    );
    assert!(!button.can_undo());
    assert!(button.can_redo());
    assert!(button.redo());
    assert_eq!(note.get_untracked(), "Note: hello world again");

    // A new session after an undo starts a new step and clears redo.
    dictate_session(&mut button, &handle, &["new"]);
    assert_eq!(note.get_untracked(), "Note: hello world again new");
    assert!(!button.can_redo());
    assert!(button.undo());
    assert_eq!(note.get_untracked(), "Note: hello world again");
}

#[test]
fn dictation_signal_history_never_reverts_an_outside_change() {
    let (recognizer, handle) = mock();
    install(recognizer);
    let note = Signal::new(String::new());
    let mut button = mounted(Md3DictationButton::new().with_target(note));
    dictate_session(&mut button, &handle, &["first"]);
    assert_eq!(note.get_untracked(), "first");
    // The app edits the text itself.
    note.set("first, edited".to_string());
    assert!(
        !button.can_undo(),
        "the history no longer describes the text"
    );
    assert!(!button.undo());
    assert_eq!(note.get_untracked(), "first, edited");
    // Dictation goes on from the edited text, and its undo stops there.
    dictate_session(&mut button, &handle, &["second"]);
    assert_eq!(note.get_untracked(), "first, edited second");
    assert!(button.undo());
    assert_eq!(note.get_untracked(), "first, edited");
    assert!(!button.can_undo());
}

#[test]
fn dictation_field_target_has_no_button_history() {
    let (recognizer, handle) = mock();
    install(recognizer);
    let field = WidgetId::from_key("dictation-history-field");
    let mut button = mounted(Md3DictationButton::new().with_target(field));
    dictate_session(&mut button, &handle, &["typed"]);
    let _ = take_text_commit_request();
    assert!(!button.can_undo(), "the field keeps its own undo");
    assert!(!button.undo());
}
