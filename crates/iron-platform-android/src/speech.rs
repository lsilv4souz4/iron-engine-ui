//! Dictation with `android.speech.SpeechRecognizer`, through a small
//! Kotlin bridge in the app.
//!
//! A `RecognitionListener` must be a Java object, and a `NativeActivity` app
//! has no dex of its own to put one in, so the app carries the bridge
//! (`SpeechBridge.kt`, in the crate README). The protocol has two halves:
//!
//! * **Kotlin → Rust.** The bridge calls two `external` functions that the
//!   app's Rust library exports with its own package name (JNI names carry
//!   the Java class) and forwards to this module:
//!   `nativeRegister(bridge)` → `register_speech_bridge` and
//!   `nativeEvent(kind, text, code, value)` → `jni_speech_event`.
//! * **Rust → Kotlin.** [`AndroidSpeechRecognizer`] calls the registered
//!   bridge object: `start(String language, boolean interim)`, `stop()` and
//!   `cancel()`; [`deliver_speech_event`] answers a segment end with
//!   `listenAgain()` or `finish()`. The bridge moves them to the main looper, asks for
//!   `RECORD_AUDIO` when needed and drives the `SpeechRecognizer`.
//!
//! Events (`kind`): [`KIND_PARTIAL`], [`KIND_FINAL`], [`KIND_RMS`] (the
//! `onRmsChanged` dB value, mapped to `0..1` by [`level_from_rms_db`]),
//! [`KIND_END`], [`KIND_ERROR`] (an `ERROR_*` code of `SpeechRecognizer`,
//! or [`ERROR_NOT_AVAILABLE`], mapped by [`error_from_android`]) and
//! [`KIND_SEGMENT_END`].
//!
//! ## Continuous sessions
//!
//! `android.speech.SpeechRecognizer` recognizes one utterance per
//! `startListening`. To dictate until the user stops, the bridge reports the
//! end of each utterance as [`KIND_SEGMENT_END`] (after `onResults`, or with
//! the code of a no-match / speech-timeout error) instead of ending, and Rust
//! answers on the bridge with `listenAgain()` (a new utterance on a fresh
//! recognizer) or `finish()` (the bridge releases the recognizer and sends
//! [`KIND_END`]); the policy is [`after_segment`]: listen again until
//! [`stop`](SpeechRecognizer::stop) or the shared silence rule
//! ([`iron_platform::speech::silence_timeout`], 8 s by default) without text.
//! Each utterance's results arrive as their own `Final`, so the text of the
//! whole session accumulates in the target. A bridge that never sends
//! [`KIND_SEGMENT_END`] (the original one) keeps working, one phrase per session.
//!
//! Without a registered bridge the recognizer is unsupported, so the
//! dictation button shows its disabled state. Outside Android everything
//! compiles; the bridge never registers.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use iron_platform::speech::SilenceWatch;
use iron_platform::{SpeechError, SpeechEvent, SpeechOptions, SpeechRecognizer, SpeechSink};

/// `nativeEvent` kind: interim hypothesis (`text`).
pub const KIND_PARTIAL: i32 = 0;
/// `nativeEvent` kind: final result (`text`).
pub const KIND_FINAL: i32 = 1;
/// `nativeEvent` kind: `onRmsChanged` (`value`, in dB).
pub const KIND_RMS: i32 = 2;
/// `nativeEvent` kind: the session ended.
pub const KIND_END: i32 = 3;
/// `nativeEvent` kind: an error (`code`).
pub const KIND_ERROR: i32 = 4;
/// `nativeEvent` kind: one utterance of a continuous session ended
/// (`code` 0 after `onResults`, or the `onError` code), and the bridge waits
/// for Rust to call `listenAgain()` or `finish()` ([`after_segment`]).
pub const KIND_SEGMENT_END: i32 = 5;

/// Bridge code: `SpeechRecognizer.isRecognitionAvailable` is `false` (no
/// recognition service on the device, or no `<queries>` entry for it).
pub const ERROR_NOT_AVAILABLE: i32 = -1;

/// `SpeechRecognizer.ERROR_*` values used by the mapping.
pub mod codes {
    /// `ERROR_NETWORK_TIMEOUT`.
    pub const NETWORK_TIMEOUT: i32 = 1;
    /// `ERROR_NETWORK`.
    pub const NETWORK: i32 = 2;
    /// `ERROR_AUDIO`.
    pub const AUDIO: i32 = 3;
    /// `ERROR_SERVER`.
    pub const SERVER: i32 = 4;
    /// `ERROR_CLIENT`.
    pub const CLIENT: i32 = 5;
    /// `ERROR_SPEECH_TIMEOUT`.
    pub const SPEECH_TIMEOUT: i32 = 6;
    /// `ERROR_NO_MATCH`.
    pub const NO_MATCH: i32 = 7;
    /// `ERROR_RECOGNIZER_BUSY`.
    pub const RECOGNIZER_BUSY: i32 = 8;
    /// `ERROR_INSUFFICIENT_PERMISSIONS` (also sent by the bridge when the
    /// user refuses `RECORD_AUDIO`).
    pub const INSUFFICIENT_PERMISSIONS: i32 = 9;
    /// `ERROR_TOO_MANY_REQUESTS`.
    pub const TOO_MANY_REQUESTS: i32 = 10;
    /// `ERROR_SERVER_DISCONNECTED`.
    pub const SERVER_DISCONNECTED: i32 = 11;
    /// `ERROR_LANGUAGE_NOT_SUPPORTED`.
    pub const LANGUAGE_NOT_SUPPORTED: i32 = 12;
    /// `ERROR_LANGUAGE_UNAVAILABLE`.
    pub const LANGUAGE_UNAVAILABLE: i32 = 13;
}

/// Error of a `RecognitionListener.onError` code (or a bridge code).
pub fn error_from_android(code: i32) -> SpeechError {
    match code {
        codes::INSUFFICIENT_PERMISSIONS => SpeechError::PermissionDenied,
        codes::NETWORK_TIMEOUT | codes::NETWORK | codes::SERVER | codes::SERVER_DISCONNECTED => {
            SpeechError::Network
        }
        codes::SPEECH_TIMEOUT | codes::NO_MATCH => SpeechError::NoMatch,
        ERROR_NOT_AVAILABLE | codes::LANGUAGE_NOT_SUPPORTED => SpeechError::Unsupported,
        codes::AUDIO => SpeechError::Other("audio recording error".to_owned()),
        codes::CLIENT => SpeechError::Other("client error".to_owned()),
        codes::RECOGNIZER_BUSY => SpeechError::Other("recognizer busy".to_owned()),
        codes::TOO_MANY_REQUESTS => SpeechError::Other("too many requests".to_owned()),
        codes::LANGUAGE_UNAVAILABLE => SpeechError::Other("language unavailable".to_owned()),
        other => SpeechError::Other(format!("android speech error {other}")),
    }
}

/// `onRmsChanged` reports about -2 dB (silence) to 10 dB (loud speech);
/// mapped linearly to `0..=1`.
pub fn level_from_rms_db(rms_db: f32) -> f32 {
    if !rms_db.is_finite() {
        return 0.0;
    }
    ((rms_db + 2.0) / 12.0).clamp(0.0, 1.0)
}

/// The event of one `nativeEvent(kind, text, code, value)` call.
pub fn event_from_bridge(
    kind: i32,
    text: Option<&str>,
    code: i32,
    value: f32,
) -> Option<SpeechEvent> {
    let text = text.map(str::trim).filter(|t| !t.is_empty());
    match kind {
        KIND_PARTIAL => text.map(|t| SpeechEvent::Partial(t.to_owned())),
        KIND_FINAL => text.map(|t| SpeechEvent::Final(t.to_owned())),
        KIND_RMS => Some(SpeechEvent::Level(level_from_rms_db(value))),
        KIND_END => Some(SpeechEvent::Ended),
        KIND_ERROR => Some(SpeechEvent::Error(error_from_android(code))),
        _ => None,
    }
}

/// What Rust asks the bridge after a [`KIND_SEGMENT_END`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentReply {
    /// `bridge.listenAgain()`: the session goes on with a new utterance.
    ListenAgain,
    /// `bridge.finish()`: the session is over; the bridge sends [`KIND_END`].
    Finish,
}

impl SegmentReply {
    /// The bridge method this reply calls.
    pub fn method(self) -> &'static str {
        match self {
            Self::ListenAgain => "listenAgain",
            Self::Finish => "finish",
        }
    }
}

/// What follows the end of one utterance of a continuous session.
///
/// * after [`stop`](SpeechRecognizer::stop): finish, silently;
/// * after results (`code` 0): listen again;
/// * after nothing was heard (`ERROR_NO_MATCH`, `ERROR_SPEECH_TIMEOUT`):
///   listen again until the session's [`SilenceWatch`] expired (the shared
///   rule, [`iron_platform::speech::silence_timeout`]), then finish, with
///   [`SpeechError::NoMatch`] when the whole session heard nothing;
/// * any other code: that error, then finish.
pub fn after_segment(
    stopping: bool,
    watch: &SilenceWatch,
    at: Duration,
    code: i32,
) -> (Option<SpeechEvent>, SegmentReply) {
    if stopping {
        return (None, SegmentReply::Finish);
    }
    match code {
        0 => (None, SegmentReply::ListenAgain),
        codes::NO_MATCH | codes::SPEECH_TIMEOUT if !watch.expired(at) => {
            (None, SegmentReply::ListenAgain)
        }
        codes::NO_MATCH | codes::SPEECH_TIMEOUT => (watch.finish_event(), SegmentReply::Finish),
        other => (
            Some(SpeechEvent::Error(error_from_android(other))),
            SegmentReply::Finish,
        ),
    }
}

/// The running session; `None` when idle or cancelled.
struct Session {
    sink: SpeechSink,
    /// `stop` was called: the next segment end finishes.
    stopping: bool,
    /// When text was last recognized (times since `started`).
    watch: SilenceWatch,
    started: Instant,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn session_slot() -> std::sync::MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Puts `session` in `slot` and hands back the sink of the session it
/// replaced, if any. The slot never holds two sessions: the caller must tell
/// the returned sink the old session is over (`Ended`), outside the lock.
fn replace_session(slot: &mut Option<Session>, session: Session) -> Option<SpeechSink> {
    slot.replace(session).map(|old| old.sink)
}

fn open_session(sink: SpeechSink, watch: SilenceWatch, started: Instant) -> bool {
    let replaced = replace_session(
        &mut session_slot(),
        Session {
            sink,
            stopping: false,
            watch,
            started,
        },
    );
    // The session lock is not held while the old sink runs.
    match replaced {
        Some(old) => {
            old(SpeechEvent::Ended);
            true
        }
        None => false,
    }
}

/// Applies one bridge event at `now`: events go to the session's sink (the
/// session lock is not held while it runs) and a segment end returns the
/// reply to send to the bridge.
fn handle_bridge_event(
    kind: i32,
    text: Option<&str>,
    code: i32,
    value: f32,
    now: Instant,
) -> Option<SegmentReply> {
    let (sink, events, reply) = {
        let mut slot = session_slot();
        let session = slot.as_mut()?;
        let at = now.saturating_duration_since(session.started);
        if kind == KIND_SEGMENT_END {
            let (event, reply) = after_segment(session.stopping, &session.watch, at, code);
            (
                session.sink.clone(),
                event.into_iter().collect(),
                Some(reply),
            )
        } else {
            let event = event_from_bridge(kind, text, code, value)?;
            session.watch.note(&event, at);
            let sink = session.sink.clone();
            if event == SpeechEvent::Ended {
                *slot = None;
            }
            (sink, vec![event], None)
        }
    };
    for event in events {
        sink(event);
    }
    reply
}

/// Delivers one bridge event to the running session (any thread). `Ended`
/// closes the session; events with no session are dropped. A
/// [`KIND_SEGMENT_END`] is answered on the bridge (`listenAgain` or
/// `finish`, see [`after_segment`]).
pub fn deliver_speech_event(kind: i32, text: Option<&str>, code: i32, value: f32) {
    if let Some(reply) = handle_bridge_event(kind, text, code, value, Instant::now()) {
        call_bridge(reply.method());
    }
}

#[cfg(target_os = "android")]
mod bridge {
    use super::{PoisonError, SpeechError};
    use jni::objects::{GlobalRef, JObject, JString, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::sync::{Arc, Mutex};

    /// The app's bridge object and the VM to call it from any thread.
    static BRIDGE: Mutex<Option<Arc<(JavaVM, GlobalRef)>>> = Mutex::new(None);

    pub fn register(env: &mut JNIEnv, bridge: &JObject) -> Result<(), SpeechError> {
        let failed = |e: jni::errors::Error| SpeechError::Other(format!("speech bridge: {e}"));
        let vm = env.get_java_vm().map_err(failed)?;
        let global = env.new_global_ref(bridge).map_err(failed)?;
        *BRIDGE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new((vm, global)));
        Ok(())
    }

    fn current() -> Option<Arc<(JavaVM, GlobalRef)>> {
        BRIDGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn registered() -> bool {
        current().is_some()
    }

    /// Runs `f` with an attached `JNIEnv` and the bridge object (the lock is
    /// not held during the Java call); a Java exception is described in
    /// logcat and cleared.
    fn with_bridge(
        method: &str,
        f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<()>,
    ) -> Result<(), SpeechError> {
        let Some(bridge) = current() else {
            return Err(SpeechError::Unsupported);
        };
        let (vm, object) = (&bridge.0, &bridge.1);
        let failed =
            |e: jni::errors::Error| SpeechError::Other(format!("speech bridge {method}: {e}"));
        let mut env = vm.attach_current_thread().map_err(failed)?;
        let result = f(&mut env, object.as_obj());
        if result.is_err() && env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        result.map_err(failed)
    }

    /// `bridge.start(language, interim)`.
    pub fn start(language: Option<&str>, interim: bool) -> Result<(), SpeechError> {
        with_bridge("start", |env, bridge| {
            let language = match language {
                Some(tag) => JObject::from(env.new_string(tag)?),
                None => JObject::null(),
            };
            let result = env.call_method(
                bridge,
                "start",
                "(Ljava/lang/String;Z)V",
                &[JValue::Object(&language), JValue::Bool(u8::from(interim))],
            );
            if !language.is_null() {
                let _ = env.delete_local_ref(language);
            }
            result.map(|_| ())
        })
    }

    /// `bridge.<method>()` (`stop`, `cancel`).
    pub fn call0(method: &str) {
        let _ = with_bridge(method, |env, bridge| {
            env.call_method(bridge, method, "()V", &[]).map(|_| ())
        });
    }

    /// `text` as a Rust string (`None` for a null or unreadable string).
    pub fn string(env: &mut JNIEnv, text: &JString) -> Option<String> {
        if text.is_null() {
            return None;
        }
        env.get_string(text).ok().map(String::from)
    }
}

/// Stores the app's `SpeechBridge` object (Kotlin `nativeRegister`). From
/// then on [`AndroidSpeechRecognizer`] is supported.
#[cfg(target_os = "android")]
pub fn register_speech_bridge(
    env: &mut jni::JNIEnv,
    bridge: &jni::objects::JObject,
) -> Result<(), SpeechError> {
    bridge::register(env, bridge)
}

/// Forwards one Kotlin `nativeEvent(kind, text, code, value)` call.
#[cfg(target_os = "android")]
pub fn jni_speech_event(
    env: &mut jni::JNIEnv,
    kind: i32,
    text: &jni::objects::JString,
    code: i32,
    value: f32,
) {
    let text = bridge::string(env, text);
    deliver_speech_event(kind, text.as_deref(), code, value);
}

/// `true` once the app registered its bridge (always `false` off Android).
pub fn has_speech_bridge() -> bool {
    #[cfg(target_os = "android")]
    {
        bridge::registered()
    }
    #[cfg(not(target_os = "android"))]
    {
        false
    }
}

/// Dictation through the app's Kotlin `SpeechBridge`.
#[derive(Debug, Default)]
pub struct AndroidSpeechRecognizer;

impl AndroidSpeechRecognizer {
    /// The recognizer; supported once the app registered its bridge.
    pub fn new() -> Self {
        Self
    }
}

impl SpeechRecognizer for AndroidSpeechRecognizer {
    fn is_supported(&self) -> bool {
        has_speech_bridge()
    }

    fn start(&mut self, options: &SpeechOptions, events: SpeechSink) -> Result<(), SpeechError> {
        if !has_speech_bridge() {
            return Err(SpeechError::Unsupported);
        }
        let replaced = open_session(events, SilenceWatch::with_current_timeout(), Instant::now());
        if replaced {
            // One recognizer at a time: the bridge drops the old one (without
            // an `END`, which would close the new session) before it starts.
            call_bridge("cancel");
        }
        let started = start_bridge(options);
        if started.is_err() {
            *session_slot() = None;
        }
        started
    }

    fn stop(&mut self) {
        if let Some(session) = session_slot().as_mut() {
            session.stopping = true;
        }
        call_bridge("stop");
    }

    fn cancel(&mut self) {
        let had = session_slot().take().is_some();
        if had {
            call_bridge("cancel");
        }
    }
}

#[cfg(target_os = "android")]
fn start_bridge(options: &SpeechOptions) -> Result<(), SpeechError> {
    bridge::start(options.language.as_deref(), options.interim_results)
}

#[cfg(not(target_os = "android"))]
fn start_bridge(_: &SpeechOptions) -> Result<(), SpeechError> {
    Err(SpeechError::Unsupported)
}

#[cfg(target_os = "android")]
fn call_bridge(method: &str) {
    bridge::call0(method);
}

#[cfg(not(target_os = "android"))]
fn call_bridge(_: &str) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const EIGHT: Duration = Duration::from_secs(8);

    #[test]
    fn android_error_codes_map_to_speech_errors() {
        assert_eq!(
            error_from_android(codes::INSUFFICIENT_PERMISSIONS),
            SpeechError::PermissionDenied
        );
        for network in [
            codes::NETWORK,
            codes::NETWORK_TIMEOUT,
            codes::SERVER,
            codes::SERVER_DISCONNECTED,
        ] {
            assert_eq!(error_from_android(network), SpeechError::Network);
        }
        assert_eq!(error_from_android(codes::NO_MATCH), SpeechError::NoMatch);
        assert_eq!(
            error_from_android(codes::SPEECH_TIMEOUT),
            SpeechError::NoMatch
        );
        assert_eq!(
            error_from_android(ERROR_NOT_AVAILABLE),
            SpeechError::Unsupported
        );
        assert!(matches!(
            error_from_android(codes::AUDIO),
            SpeechError::Other(_)
        ));
        assert!(matches!(error_from_android(99), SpeechError::Other(_)));
    }

    #[test]
    fn rms_maps_to_a_unit_level() {
        assert_eq!(level_from_rms_db(-2.0), 0.0);
        assert_eq!(level_from_rms_db(-10.0), 0.0);
        assert_eq!(level_from_rms_db(10.0), 1.0);
        assert!((level_from_rms_db(4.0) - 0.5).abs() < 1e-6);
        assert_eq!(level_from_rms_db(f32::NAN), 0.0);
    }

    #[test]
    fn bridge_calls_become_events() {
        assert_eq!(
            event_from_bridge(KIND_PARTIAL, Some(" hello "), 0, 0.0),
            Some(SpeechEvent::Partial("hello".into()))
        );
        assert_eq!(event_from_bridge(KIND_PARTIAL, None, 0, 0.0), None);
        assert_eq!(
            event_from_bridge(KIND_FINAL, Some("hello world"), 0, 0.0),
            Some(SpeechEvent::Final("hello world".into()))
        );
        assert_eq!(event_from_bridge(KIND_FINAL, Some("  "), 0, 0.0), None);
        assert_eq!(
            event_from_bridge(KIND_RMS, None, 0, 10.0),
            Some(SpeechEvent::Level(1.0))
        );
        assert_eq!(
            event_from_bridge(KIND_END, None, 0, 0.0),
            Some(SpeechEvent::Ended)
        );
        assert_eq!(
            event_from_bridge(KIND_ERROR, None, codes::NO_MATCH, 0.0),
            Some(SpeechEvent::Error(SpeechError::NoMatch))
        );
        assert_eq!(event_from_bridge(42, Some("x"), 0, 0.0), None);
    }

    #[test]
    fn without_a_bridge_it_is_unsupported_and_events_reach_only_a_session() {
        let mut recognizer = AndroidSpeechRecognizer::new();
        assert!(!recognizer.is_supported());
        let inbox = iron_platform::SpeechInbox::new();
        assert_eq!(
            recognizer.start(&SpeechOptions::default(), inbox.sink()),
            Err(SpeechError::Unsupported)
        );
        deliver_speech_event(KIND_FINAL, Some("nobody listens"), 0, 0.0);
        assert!(inbox.drain().is_empty());
        recognizer.stop();
        recognizer.cancel();

        // One test owns the process-wide session slot (tests run in parallel).
        let inbox = iron_platform::SpeechInbox::new();
        open_session(inbox.sink(), SilenceWatch::new(EIGHT), Instant::now());
        deliver_speech_event(KIND_PARTIAL, Some("hello"), 0, 0.0);
        deliver_speech_event(KIND_END, None, 0, 0.0);
        deliver_speech_event(KIND_FINAL, Some("late"), 0, 0.0);
        assert_eq!(
            inbox.drain(),
            [SpeechEvent::Partial("hello".into()), SpeechEvent::Ended]
        );
        assert!(session_slot().is_none());

        // A continuous session (same slot, so in this test).
        let t0 = Instant::now();
        let at = |secs: u64| t0 + Duration::from_secs(secs);
        let inbox = iron_platform::SpeechInbox::new();
        open_session(inbox.sink(), SilenceWatch::new(EIGHT), t0);
        let mut recognizer = AndroidSpeechRecognizer::new();
        // First utterance: results, then the bridge asks what next.
        assert_eq!(
            handle_bridge_event(KIND_FINAL, Some("hello world"), 0, 0.0, at(2)),
            None
        );
        assert_eq!(
            handle_bridge_event(KIND_SEGMENT_END, None, 0, 0.0, at(2)),
            Some(SegmentReply::ListenAgain),
            "the session goes on after a phrase"
        );
        // A pause shorter than the silence timeout keeps listening.
        assert_eq!(
            handle_bridge_event(KIND_SEGMENT_END, None, codes::SPEECH_TIMEOUT, 0.0, at(7)),
            Some(SegmentReply::ListenAgain)
        );
        assert_eq!(
            handle_bridge_event(KIND_FINAL, Some("tudo bem"), 0, 0.0, at(9)),
            None
        );
        assert_eq!(
            handle_bridge_event(KIND_SEGMENT_END, None, 0, 0.0, at(9)),
            Some(SegmentReply::ListenAgain)
        );
        // The user stops: the next segment end finishes, the bridge ends.
        recognizer.stop();
        assert_eq!(
            handle_bridge_event(KIND_SEGMENT_END, None, 0, 0.0, at(10)),
            Some(SegmentReply::Finish)
        );
        assert_eq!(handle_bridge_event(KIND_END, None, 0, 0.0, at(10)), None);
        assert_eq!(
            inbox.drain(),
            [
                SpeechEvent::Final("hello world".into()),
                SpeechEvent::Final("tudo bem".into()),
                SpeechEvent::Ended
            ],
            "both phrases of one session, no error for the pause"
        );
        assert!(session_slot().is_none(), "nothing kept after the end");

        // Silence ends a session by itself; NoMatch only if nothing was heard.
        let inbox = iron_platform::SpeechInbox::new();
        open_session(inbox.sink(), SilenceWatch::new(EIGHT), t0);
        assert_eq!(
            handle_bridge_event(KIND_SEGMENT_END, None, codes::NO_MATCH, 0.0, at(9)),
            Some(SegmentReply::Finish)
        );
        assert_eq!(inbox.drain(), [SpeechEvent::Error(SpeechError::NoMatch)]);
        recognizer.cancel();
        assert!(session_slot().is_none());
        assert_eq!(
            handle_bridge_event(KIND_SEGMENT_END, None, 0, 0.0, at(9)),
            None,
            "no reply without a session"
        );
    }

    fn session_of(sink: SpeechSink) -> Session {
        Session {
            sink,
            stopping: false,
            watch: SilenceWatch::new(EIGHT),
            started: Instant::now(),
        }
    }

    #[test]
    fn a_second_session_ends_the_first() {
        let first = iron_platform::SpeechInbox::new();
        let second = iron_platform::SpeechInbox::new();
        let mut slot = None;
        assert!(replace_session(&mut slot, session_of(first.sink())).is_none());
        let old = replace_session(&mut slot, session_of(second.sink()));
        assert!(old.is_some(), "the first session's sink comes back");
        if let Some(old) = old {
            old(SpeechEvent::Ended);
        }
        assert_eq!(first.drain(), [SpeechEvent::Ended]);
        assert!(second.drain().is_empty());
        // The slot holds the second one: its events reach only its sink.
        assert!(slot.is_some(), "second session kept");
        if let Some(live) = slot.as_ref().map(|s| s.sink.clone()) {
            live(SpeechEvent::Level(0.5));
        }
        assert!(first.drain().is_empty());
        assert_eq!(second.drain(), [SpeechEvent::Level(0.5)]);
    }

    #[test]
    fn segment_policy() {
        let at = Duration::from_secs;
        let silent = SilenceWatch::new(EIGHT);
        let mut heard = silent;
        heard.heard(Duration::ZERO);
        assert_eq!(
            after_segment(true, &silent, at(1), codes::NO_MATCH),
            (None, SegmentReply::Finish)
        );
        assert_eq!(
            after_segment(false, &heard, at(16), 0),
            (None, SegmentReply::ListenAgain)
        );
        assert_eq!(
            after_segment(false, &heard, at(8), codes::SPEECH_TIMEOUT),
            (None, SegmentReply::Finish)
        );
        // The rule is the session's: a longer one keeps listening.
        assert_eq!(
            after_segment(
                false,
                &SilenceWatch::new(Duration::from_secs(20)),
                at(8),
                codes::SPEECH_TIMEOUT
            ),
            (None, SegmentReply::ListenAgain)
        );
        assert_eq!(
            after_segment(false, &silent, at(1), codes::NETWORK),
            (
                Some(SpeechEvent::Error(SpeechError::Network)),
                SegmentReply::Finish
            )
        );
        assert_eq!(SegmentReply::ListenAgain.method(), "listenAgain");
        assert_eq!(SegmentReply::Finish.method(), "finish");
    }
}
