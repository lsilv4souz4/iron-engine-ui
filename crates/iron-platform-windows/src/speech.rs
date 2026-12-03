//! Dictation through `Windows.Media.SpeechRecognition` (WinRT).
//!
//! Each session runs on its own worker thread in the multithreaded COM
//! apartment: the WinRT calls block (`CompileConstraintsAsync`, `StartAsync`)
//! and must not stall the UI. The session uses the default dictation
//! constraint and a `SpeechContinuousRecognitionSession`:
//!
//! * `HypothesisGenerated` → [`SpeechEvent::Partial`] (only with interim results);
//! * `ResultGenerated` → [`SpeechEvent::Final`];
//! * `Completed` → an [`SpeechEvent::Error`] when it failed, then [`SpeechEvent::Ended`].
//!
//! WinRT reports no microphone level. While listening, the worker
//! also reads the default microphone in WASAPI shared mode
//! ([`crate::mic_meter`]) about every 33 ms and sends
//! [`SpeechEvent::Level`] when it moves; without a readable microphone the
//! session simply has no level. The meter is dropped on stop, cancel and
//! end, so nothing runs at rest.
//! A denied microphone (`E_ACCESSDENIED`) or the "Online speech recognition"
//! privacy setting being off (`SPERR_SPEECH_PRIVACY_POLICY_NOT_ACCEPTED`)
//! become [`SpeechError::PermissionDenied`]; see [`crate::speech_map`].
//!
//! Silence rule: the worker keeps a [`SilenceWatch`] fed by every
//! event; when no text was recognized for the shared timeout
//! ([`iron_platform::speech::silence_timeout`], 8 s by default) it stops the
//! session as a user stop would (with `NoMatch` first when nothing at all
//! was heard). It waits on its command channel with that deadline, so no
//! timer exists outside a session. WinRT's own auto-stop is pushed past it.
//!
//! The UI thread never blocks: `start` spawns the worker and returns, setup
//! failures arrive as `Error` + `Ended`; `stop` and `cancel` only send a
//! command to the worker.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use iron_platform::speech::SilenceWatch;
use iron_platform::{SpeechError, SpeechEvent, SpeechOptions, SpeechRecognizer, SpeechSink};
use windows::core::{Ref, HSTRING};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Globalization::Language;
use windows::Media::SpeechRecognition::{
    SpeechContinuousRecognitionCompletedEventArgs,
    SpeechContinuousRecognitionResultGeneratedEventArgs, SpeechContinuousRecognitionSession,
    SpeechRecognitionHypothesisGeneratedEventArgs, SpeechRecognizer as WinRtRecognizer,
};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::mic_meter::{MicMeter, METER_PERIOD};
use crate::speech_map;

/// How long the worker waits for `Completed` after a stop before ending the
/// session by itself.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// WinRT's own auto-stop (no audio at all) is set this much past the
/// shared silence rule, so the worker's rule always decides.
const WINRT_SILENCE_MARGIN: Duration = Duration::from_secs(10);

/// Commands from the UI thread (and the `Completed` handler) to the worker.
enum Command {
    Stop,
    Cancel,
    Completed(i32),
}

/// One running session: its command channel and the switch that silences it.
struct Session {
    commands: Sender<Command>,
    alive: Arc<AtomicBool>,
}

/// Dictation with `Windows.Media.SpeechRecognition`.
#[derive(Default)]
pub struct WindowsSpeechRecognizer {
    session: Option<Session>,
}

impl std::fmt::Debug for WindowsSpeechRecognizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowsSpeechRecognizer")
            .field("listening", &self.session.is_some())
            .finish()
    }
}

impl WindowsSpeechRecognizer {
    /// A recognizer with no session.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SpeechRecognizer for WindowsSpeechRecognizer {
    fn is_supported(&self) -> bool {
        // The WinRT classes exist on every supported Windows 10/11 desktop;
        // an edition without them answers `Unsupported` on start.
        true
    }

    fn start(&mut self, options: &SpeechOptions, events: SpeechSink) -> Result<(), SpeechError> {
        self.cancel();
        let alive = Arc::new(AtomicBool::new(true));
        let watch = Arc::new(SessionClock::new(
            SilenceWatch::with_current_timeout(),
            Instant::now(),
        ));
        let sink = watched(gated(events, alive.clone()), watch.clone());
        let (commands, inbox) = channel();
        let completed = commands.clone();
        let options = options.clone();
        iron_engine_runtime::conductor::spawn_dedicated("iron-speech", move || {
            run_session(&options, &sink, &watch, &inbox, &completed)
        })
        .map_err(|e| SpeechError::Other(format!("speech thread: {e}")))?;
        self.session = Some(Session { commands, alive });
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(session) = self.session.take() {
            let _ = session.commands.send(Command::Stop);
        }
    }

    fn cancel(&mut self) {
        if let Some(session) = self.session.take() {
            session.alive.store(false, Ordering::Release);
            let _ = session.commands.send(Command::Cancel);
        }
    }
}

impl Drop for WindowsSpeechRecognizer {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Forwards to `events` while `alive` is on; `cancel` turns it off so a
/// cancelled session is silent even if WinRT still raises events.
fn gated(events: SpeechSink, alive: Arc<AtomicBool>) -> SpeechSink {
    Arc::new(move |event| {
        if alive.load(Ordering::Acquire) {
            events(event);
        }
    })
}

/// Balances a successful `CoInitializeEx` (MTA) on drop.
struct Mta {
    owned: bool,
}

impl Mta {
    fn enter() -> Result<Self, SpeechError> {
        // SAFETY: no reserved pointer; the result says whether this thread
        // owes the matching CoUninitialize.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self { owned: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { owned: false })
        } else {
            Err(speech_map::error_from_hresult(hr.0, &hr.message()))
        }
    }
}

impl Drop for Mta {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: pairs the successful CoInitializeEx of this thread; every
            // WinRT object of the session was dropped before this guard.
            unsafe { CoUninitialize() };
        }
    }
}

fn hresult_error(error: &windows::core::Error) -> SpeechError {
    speech_map::error_from_hresult(error.code().0, &error.message())
}

/// The whole session on the worker thread.
fn run_session(
    options: &SpeechOptions,
    sink: &SpeechSink,
    watch: &SessionClock,
    commands: &Receiver<Command>,
    completed: &Sender<Command>,
) {
    let _mta = match Mta::enter() {
        Ok(guard) => guard,
        Err(error) => {
            sink(SpeechEvent::Error(error));
            sink(SpeechEvent::Ended);
            return;
        }
    };
    let started = open_session(options, sink, completed, watch.read().0.timeout());
    let (recognizer, session) = match started {
        Ok(pair) => pair,
        Err(error) => {
            sink(SpeechEvent::Error(error));
            sink(SpeechEvent::Ended);
            return;
        }
    };
    // The level, read between commands while listening.
    let mut meter = MicMeter::open();
    let mut stopping = false;
    loop {
        let (rule, at) = watch.read();
        let next = commands.recv_timeout(next_wait(stopping, meter.is_some(), rule.remaining(at)));
        let stop = match next {
            Err(RecvTimeoutError::Timeout) if !stopping => {
                let (rule, at) = watch.read();
                if rule.expired(at) {
                    // The shared silence rule ends the session.
                    if let Some(event) = rule.finish_event() {
                        sink(event);
                    }
                    true
                } else {
                    match meter.as_mut().map(MicMeter::read) {
                        Some(Ok(Some(level))) => sink(SpeechEvent::Level(level)),
                        Some(Ok(None)) | None => {}
                        // The device went away: go on without a level.
                        Some(Err(_)) => meter = None,
                    }
                    false
                }
            }
            Ok(Command::Stop) => true,
            Ok(Command::Completed(status)) => {
                for event in speech_map::completion_events(status) {
                    sink(event);
                }
                break;
            }
            Ok(Command::Cancel) | Err(RecvTimeoutError::Disconnected) => {
                // Cancelled (the sink is already silent) or the recognizer
                // was dropped: discard what was heard.
                let _ = session.CancelAsync().and_then(|op| op.join());
                break;
            }
            Err(RecvTimeoutError::Timeout) => {
                sink(SpeechEvent::Ended);
                break;
            }
        };
        if stop && !stopping {
            stopping = true;
            meter = None;
            if let Err(error) = session.StopAsync().and_then(|op| op.join()) {
                sink(SpeechEvent::Error(hresult_error(&error)));
                sink(SpeechEvent::Ended);
                break;
            }
        }
    }
    drop(meter);
    let _ = recognizer.Close();
}

/// How long the worker waits for a command: the stop grace while stopping;
/// otherwise until the silence rule expires, and at most one meter period
/// when a meter is read.
fn next_wait(stopping: bool, metering: bool, silence_left: Duration) -> Duration {
    if stopping {
        STOP_GRACE
    } else if metering {
        silence_left.min(METER_PERIOD)
    } else {
        silence_left
    }
}

/// The silence rule of a session and its clock, shared by the event
/// handlers (WinRT threads) and the worker.
struct SessionClock {
    started: Instant,
    watch: Mutex<SilenceWatch>,
}

impl SessionClock {
    fn new(watch: SilenceWatch, started: Instant) -> Self {
        Self {
            started,
            watch: Mutex::new(watch),
        }
    }

    /// The rule and the time since the session started.
    fn read(&self) -> (SilenceWatch, Duration) {
        let rule = *self.watch.lock().unwrap_or_else(PoisonError::into_inner);
        (rule, self.started.elapsed())
    }

    fn note(&self, event: &SpeechEvent) {
        let at = self.started.elapsed();
        self.watch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .note(event, at);
    }
}

/// `events`, also feeding the session's silence rule.
fn watched(events: SpeechSink, clock: Arc<SessionClock>) -> SpeechSink {
    Arc::new(move |event| {
        clock.note(&event);
        events(event);
    })
}

/// Creates the recognizer, compiles the dictation constraint, hooks the
/// events and starts the continuous session.
fn open_session(
    options: &SpeechOptions,
    sink: &SpeechSink,
    completed: &Sender<Command>,
    silence: Duration,
) -> Result<(WinRtRecognizer, SpeechContinuousRecognitionSession), SpeechError> {
    let recognizer = match options.language.as_deref() {
        Some(tag) if !tag.is_empty() => Language::CreateLanguage(&HSTRING::from(tag))
            .and_then(|language| WinRtRecognizer::Create(&language)),
        _ => WinRtRecognizer::new(),
    }
    .map_err(|e| hresult_error(&e))?;
    // No constraint added: the default is the dictation topic.
    let compiled = recognizer
        .CompileConstraintsAsync()
        .and_then(|op| op.join())
        .map_err(|e| hresult_error(&e))?;
    let status = compiled.Status().map_err(|e| hresult_error(&e))?;
    if let Some(error) = speech_map::error_from_status(status.0) {
        return Err(error);
    }
    if options.interim_results {
        let partial = sink.clone();
        recognizer
            .HypothesisGenerated(&TypedEventHandler::new(
                move |_: Ref<WinRtRecognizer>,
                      args: Ref<SpeechRecognitionHypothesisGeneratedEventArgs>| {
                    let text = args.ok()?.Hypothesis()?.Text()?;
                    if let Some(event) = speech_map::hypothesis_event(&text.to_string_lossy()) {
                        partial(event);
                    }
                    Ok(())
                },
            ))
            .map_err(|e| hresult_error(&e))?;
    }
    let session = recognizer
        .ContinuousRecognitionSession()
        .map_err(|e| hresult_error(&e))?;
    let finals = sink.clone();
    session
        .ResultGenerated(&TypedEventHandler::new(
            move |_: Ref<SpeechContinuousRecognitionSession>,
                  args: Ref<SpeechContinuousRecognitionResultGeneratedEventArgs>| {
                let result = args.ok()?.Result()?;
                let event = speech_map::result_event(
                    result.Status()?.0,
                    result.Confidence()?.0,
                    &result.Text()?.to_string_lossy(),
                );
                if let Some(event) = event {
                    finals(event);
                }
                Ok(())
            },
        ))
        .map_err(|e| hresult_error(&e))?;
    let done = completed.clone();
    session
        .Completed(&TypedEventHandler::new(
            move |_: Ref<SpeechContinuousRecognitionSession>,
                  args: Ref<SpeechContinuousRecognitionCompletedEventArgs>| {
                let status = args.ok()?.Status()?;
                let _ = done.send(Command::Completed(status.0));
                Ok(())
            },
        ))
        .map_err(|e| hresult_error(&e))?;
    // The worker applies the shared silence rule (no text); WinRT's
    // own rule (no audio) must not end the session before it.
    let _ = session.SetAutoStopSilenceTimeout(TimeSpan::from(silence + WINRT_SILENCE_MARGIN));
    session
        .StartAsync()
        .and_then(|op| op.join())
        .map_err(|e| hresult_error(&e))?;
    Ok((recognizer, session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_and_cancel_without_a_session_do_nothing() {
        let mut recognizer = WindowsSpeechRecognizer::new();
        assert!(recognizer.is_supported());
        recognizer.stop();
        recognizer.cancel();
        assert!(recognizer.session.is_none());
    }

    /// Manual check with a real microphone (not run by default):
    /// `cargo test -p iron-platform-windows live_dictation -- --ignored --nocapture`,
    /// then speak for 8 seconds. Prints every event.
    #[test]
    #[ignore = "needs a microphone and the speech privacy settings"]
    fn live_dictation_prints_events() {
        let (tx, rx) = channel();
        let tx = std::sync::Mutex::new(tx);
        let sink: SpeechSink = Arc::new(move |event| {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(event);
            }
        });
        let mut recognizer = WindowsSpeechRecognizer::new();
        assert!(recognizer.start(&SpeechOptions::default(), sink).is_ok());
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(event) => println!("{event:?}"),
                Err(_) => break,
            }
        }
        recognizer.stop();
        while let Ok(event) = rx.recv_timeout(STOP_GRACE) {
            println!("{event:?}");
            if event == SpeechEvent::Ended {
                break;
            }
        }
    }

    #[test]
    fn the_worker_waits_for_the_silence_rule() {
        let left = Duration::from_secs(3);
        assert_eq!(next_wait(true, true, left), STOP_GRACE);
        assert_eq!(next_wait(false, true, left), METER_PERIOD);
        assert_eq!(next_wait(false, false, left), left, "no meter: one wake");
        assert_eq!(
            next_wait(false, true, Duration::from_millis(5)),
            Duration::from_millis(5)
        );
        // Text restarts the session's clock; other events do not.
        let t0 = Instant::now() - Duration::from_secs(60);
        let clock = Arc::new(SessionClock::new(
            SilenceWatch::new(Duration::from_secs(8)),
            t0,
        ));
        let sink = watched(Arc::new(|_| {}), clock.clone());
        let expired = || {
            let (rule, at) = clock.read();
            rule.expired(at)
        };
        assert!(expired());
        sink(SpeechEvent::Level(1.0));
        assert!(expired());
        sink(SpeechEvent::Final("hello".into()));
        assert!(!expired());
        assert!(clock.read().0.heard_anything());
    }

    #[test]
    fn a_cancelled_session_is_silent() {
        // Without touching the microphone: a session whose switch is off
        // forwards nothing, which is what `cancel` relies on.
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let store = seen.clone();
        let events: SpeechSink = Arc::new(move |e| {
            if let Ok(mut seen) = store.lock() {
                seen.push(e);
            }
        });
        let alive = Arc::new(AtomicBool::new(true));
        let sink = gated(events, alive.clone());
        sink(SpeechEvent::Partial("a".into()));
        alive.store(false, Ordering::Release);
        sink(SpeechEvent::Final("b".into()));
        assert_eq!(
            seen.lock().map(|s| s.clone()).unwrap_or_default(),
            [SpeechEvent::Partial("a".into())]
        );
    }
}
