//! Speech recognition (dictation) contract.
//!
//! A [`SpeechRecognizer`] listens to the microphone and reports what it hears
//! as [`SpeechEvent`]s: interim hypotheses ([`SpeechEvent::Partial`]), final
//! text ([`SpeechEvent::Final`]), the microphone level ([`SpeechEvent::Level`],
//! when the platform reports it), failures ([`SpeechEvent::Error`]) and the end
//! of the session ([`SpeechEvent::Ended`]).
//!
//! ## Session contract
//!
//! * [`start`](SpeechRecognizer::start) begins a session. An `Err` means
//!   nothing started and no event follows. A recognizer that is already
//!   listening cancels its previous session first.
//! * After a successful start the recognizer sends any number of `Partial`,
//!   `Level` and `Final` events, possibly one `Error`, and **exactly one
//!   `Ended`, always last** (also after an `Error`).
//! * [`stop`](SpeechRecognizer::stop) stops listening: audio already heard may
//!   still become a `Final`, then `Ended` arrives.
//! * [`cancel`](SpeechRecognizer::cancel) drops the session: nothing heard
//!   becomes text. Recognizers should send nothing after it; consumers must
//!   still ignore late events of a cancelled session (see [`SpeechInbox`]).
//! * **Silence rule.** The platform recognizers listen from phrase
//!   to phrase and finish by themselves when no text was recognized for
//!   [`silence_timeout`] ([`DEFAULT_SILENCE_TIMEOUT`], 8 s, changed with
//!   [`set_silence_timeout`]), with [`SpeechError::NoMatch`] first when the
//!   whole session recognized nothing. [`SilenceWatch`] is the shared rule.
//!
//! ## Threads
//!
//! The recognizer object lives on the UI thread (it is not `Send`: the browser
//! one holds JavaScript objects). Its events may come from any thread (the
//! Windows thread pool, the Android main looper): the [`SpeechSink`] only
//! queues them. [`SpeechInbox`] is the ready-made queue: it stores the events
//! and calls a wake function (the host's wake-up notifier), and the UI thread
//! drains it on its next frame. Nothing is polled.
//!
//! ## Which recognizer
//!
//! Each UI thread has at most one installed recognizer.
//! [`set_speech_recognizer`] installs the app's own (for example a cloud
//! service); otherwise `iron_platform_detect::with_speech_recognizer`
//! installs the platform one on first use (Windows, Android and the browser;
//! the other systems answer [`SpeechError::Unsupported`]).
//! [`MockSpeechRecognizer`] is the scriptable one for tests.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Options of one dictation session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechOptions {
    /// BCP 47 language tag (`"en-US"`, `"pt-BR"`); `None` uses the system
    /// or browser language.
    pub language: Option<String>,
    /// Send interim hypotheses ([`SpeechEvent::Partial`]) while the user speaks.
    pub interim_results: bool,
}

impl Default for SpeechOptions {
    fn default() -> Self {
        Self {
            language: None,
            interim_results: true,
        }
    }
}

impl SpeechOptions {
    /// Options with the given language tag and interim results on.
    pub fn with_language(language: impl Into<String>) -> Self {
        Self {
            language: Some(language.into()),
            ..Self::default()
        }
    }
}

/// Why dictation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpeechError {
    /// The user or a system policy denied the microphone (or, on Windows, the
    /// online speech recognition privacy setting is off).
    PermissionDenied,
    /// No recognizer on this platform, browser or device.
    Unsupported,
    /// Nothing recognizable was heard.
    NoMatch,
    /// The recognition service could not be reached.
    Network,
    /// Any other failure, with the platform's description.
    Other(String),
}

impl SpeechError {
    /// Stable, machine-readable code of the variant: `"permission_denied"`,
    /// `"unsupported"`, `"no_match"`, `"network"` or `"other"`.
    ///
    /// Like [`PlatformError::code`](crate::PlatformError::code): `Display` is
    /// technical English for logs; an app translates the message it shows by
    /// this code. Codes never change meaning.
    ///
    /// ```
    /// use iron_platform::SpeechError;
    /// assert_eq!(SpeechError::NoMatch.code(), "no_match");
    /// ```
    pub fn code(&self) -> &'static str {
        match self {
            Self::PermissionDenied => "permission_denied",
            Self::Unsupported => "unsupported",
            Self::NoMatch => "no_match",
            Self::Network => "network",
            Self::Other(_) => "other",
        }
    }
}

impl std::fmt::Display for SpeechError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PermissionDenied => f.write_str("microphone permission denied"),
            Self::Unsupported => f.write_str("speech recognition is not supported"),
            Self::NoMatch => f.write_str("no speech was recognized"),
            Self::Network => f.write_str("the speech service could not be reached"),
            Self::Other(why) => write!(f, "speech recognition failed: {why}"),
        }
    }
}

impl std::error::Error for SpeechError {}

/// One report of a dictation session.
#[derive(Debug, Clone, PartialEq)]
pub enum SpeechEvent {
    /// Interim hypothesis of the phrase being spoken; it replaces the previous
    /// one (it is not a delta).
    Partial(String),
    /// Final text of one phrase. Several may arrive in one session.
    Final(String),
    /// Microphone level, `0.0..=1.0`, when the platform reports it.
    Level(f32),
    /// The session ended; always the last event of a session.
    Ended,
    /// The session failed; `Ended` follows.
    Error(SpeechError),
}

/// Receives the events of a session. Callable from any thread; it must only
/// queue the event (see [`SpeechInbox`]).
pub type SpeechSink = Arc<dyn Fn(SpeechEvent) + Send + Sync>;

/// A dictation engine. See the [module documentation](self) for the session
/// contract. It lives on the UI thread.
pub trait SpeechRecognizer {
    /// `false` when dictation can never work here (no API on this platform or
    /// browser, no bridge installed); widgets then show their unsupported
    /// state. Cheap: it must not open the microphone.
    fn is_supported(&self) -> bool;

    /// Starts listening; events go to `events`. `Err` means nothing started.
    fn start(&mut self, options: &SpeechOptions, events: SpeechSink) -> Result<(), SpeechError>;

    /// Stops listening; what was heard may still become a `Final`, then `Ended`.
    fn stop(&mut self);

    /// Drops the session without producing text.
    fn cancel(&mut self);
}

/// The recognizer of platforms without one: [`SpeechError::Unsupported`].
#[derive(Debug, Clone, Copy, Default)]
pub struct UnsupportedSpeechRecognizer;

impl SpeechRecognizer for UnsupportedSpeechRecognizer {
    fn is_supported(&self) -> bool {
        false
    }

    fn start(&mut self, _: &SpeechOptions, _: SpeechSink) -> Result<(), SpeechError> {
        Err(SpeechError::Unsupported)
    }

    fn stop(&mut self) {}

    fn cancel(&mut self) {}
}

thread_local! {
    static RECOGNIZER: RefCell<Option<Box<dyn SpeechRecognizer>>> = const { RefCell::new(None) };
}

/// Installs `recognizer` for the current (UI) thread and returns the previous
/// one. Apps call it at startup to use their own engine (a cloud service);
/// tests install a [`MockSpeechRecognizer`]. Called from inside a use of the
/// installed recognizer (re-entrant), nothing changes and `recognizer` is
/// handed back.
pub fn set_speech_recognizer(
    recognizer: Box<dyn SpeechRecognizer>,
) -> Option<Box<dyn SpeechRecognizer>> {
    RECOGNIZER.with(|slot| match slot.try_borrow_mut() {
        Ok(mut slot) => slot.replace(recognizer),
        Err(_) => Some(recognizer),
    })
}

/// Removes and returns the recognizer of the current thread; the next use
/// installs the platform one again. `None` when re-entrant.
pub fn take_speech_recognizer() -> Option<Box<dyn SpeechRecognizer>> {
    RECOGNIZER.with(|slot| slot.try_borrow_mut().ok().and_then(|mut slot| slot.take()))
}

/// `true` when the current thread has a recognizer installed (also while it
/// is in use).
pub fn has_speech_recognizer() -> bool {
    RECOGNIZER.with(|slot| slot.try_borrow().map_or(true, |slot| slot.is_some()))
}

/// Runs `f` with the recognizer of the current thread, or `None` when none
/// is installed. A call made from inside `f` (re-entrant) also gets `None`.
pub fn with_installed_speech_recognizer<R>(
    f: impl FnOnce(Option<&mut dyn SpeechRecognizer>) -> R,
) -> R {
    RECOGNIZER.with(|slot| match slot.try_borrow_mut() {
        Ok(mut slot) => match slot.as_mut() {
            Some(recognizer) => f(Some(recognizer.as_mut())),
            None => f(None),
        },
        Err(_) => f(None),
    })
}

/// Shared state of a [`SpeechInbox`].
struct InboxState {
    session: u64,
    queue: VecDeque<SpeechEvent>,
}

/// Queue that brings speech events to the UI thread.
///
/// [`sink`](Self::sink) gives the [`SpeechSink`] of a new session: it queues
/// each event and calls `wake` (the host's wake-up notifier); the UI thread
/// takes them with [`drain`](Self::drain). Starting a new session or calling
/// [`discard`](Self::discard) makes the sinks of older sessions inert, so the
/// late events of a cancelled session never reach the UI.
#[derive(Clone)]
pub struct SpeechInbox {
    state: Arc<Mutex<InboxState>>,
    wake: Arc<Mutex<Option<crate::WakeFn>>>,
}

impl std::fmt::Debug for SpeechInbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeechInbox")
            .field("pending", &self.has_pending())
            .finish_non_exhaustive()
    }
}

impl Default for SpeechInbox {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeechInbox {
    /// An empty inbox without a wake function.
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(InboxState {
                session: 0,
                queue: VecDeque::new(),
            })),
            wake: Arc::new(Mutex::new(None)),
        }
    }

    /// Sets the function called after each queued event (any thread).
    pub fn set_wake(&self, wake: Option<crate::WakeFn>) {
        *self.wake.lock().unwrap_or_else(PoisonError::into_inner) = wake;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, InboxState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The sink of a new session; sinks of older sessions stop delivering and
    /// their queued events are dropped.
    pub fn sink(&self) -> SpeechSink {
        let session = {
            let mut state = self.lock();
            state.session = state.session.wrapping_add(1);
            state.queue.clear();
            state.session
        };
        let state = self.state.clone();
        let wake = self.wake.clone();
        Arc::new(move |event| {
            {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                if state.session != session {
                    return;
                }
                state.queue.push_back(event);
            }
            let wake = wake.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if let Some(wake) = wake {
                wake();
            }
        })
    }

    /// Makes every existing sink inert and drops the queued events.
    pub fn discard(&self) {
        let mut state = self.lock();
        state.session = state.session.wrapping_add(1);
        state.queue.clear();
    }

    /// `true` while events wait to be drained.
    pub fn has_pending(&self) -> bool {
        !self.lock().queue.is_empty()
    }

    /// Takes the queued events, oldest first.
    pub fn drain(&self) -> Vec<SpeechEvent> {
        self.lock().queue.drain(..).collect()
    }
}

/// How long a session may go without recognized text before it finishes
/// by itself, unless changed with [`set_silence_timeout`].
pub const DEFAULT_SILENCE_TIMEOUT: Duration = Duration::from_secs(8);

/// Shortest timeout [`set_silence_timeout`] accepts.
pub const MIN_SILENCE_TIMEOUT: Duration = Duration::from_secs(1);

static SILENCE_TIMEOUT_MS: AtomicU64 = AtomicU64::new(8_000);

/// Sets the silence rule of the platform recognizers (Windows, the browser,
/// Android): a session that recognized no text for `timeout` finishes by
/// itself (with [`SpeechError::NoMatch`] when it heard nothing at all).
/// Process-wide; read when a session starts. Clamped to at least
/// [`MIN_SILENCE_TIMEOUT`].
pub fn set_silence_timeout(timeout: Duration) {
    let ms = timeout.max(MIN_SILENCE_TIMEOUT).as_millis();
    SILENCE_TIMEOUT_MS.store(u64::try_from(ms).unwrap_or(u64::MAX), Ordering::Relaxed);
}

/// The current silence rule ([`set_silence_timeout`],
/// [`DEFAULT_SILENCE_TIMEOUT`] until changed).
pub fn silence_timeout() -> Duration {
    Duration::from_millis(SILENCE_TIMEOUT_MS.load(Ordering::Relaxed))
}

/// The silence rule of one session: when text was last recognized.
///
/// Times are durations since the session started (`at`), read from the
/// recognizer's own clock (`Instant` on native targets, `performance.now()`
/// in the browser, where `Instant` does not exist). Recognizers feed it
/// every event ([`note`](Self::note)); `Partial` and `Final` restart the
/// silence clock. The session finishes once [`expired`](Self::expired);
/// [`finish_event`](Self::finish_event) is the error to send then. It is
/// plain data: the recognizer decides when to look (a wait or a timer that
/// exists only while listening), so nothing runs at rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SilenceWatch {
    timeout: Duration,
    last_voice: Duration,
    heard: bool,
}

impl SilenceWatch {
    /// A session starting at `at` = 0 with the rule `timeout`.
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            last_voice: Duration::ZERO,
            heard: false,
        }
    }

    /// A session with the current [`silence_timeout`].
    pub fn with_current_timeout() -> Self {
        Self::new(silence_timeout())
    }

    /// The rule of this session.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Text was recognized at `at`.
    pub fn heard(&mut self, at: Duration) {
        self.heard = true;
        self.last_voice = self.last_voice.max(at);
    }

    /// Feeds one event of the session: text restarts the clock.
    pub fn note(&mut self, event: &SpeechEvent, at: Duration) {
        if matches!(event, SpeechEvent::Partial(_) | SpeechEvent::Final(_)) {
            self.heard(at);
        }
    }

    /// Some text was recognized in this session.
    pub fn heard_anything(&self) -> bool {
        self.heard
    }

    /// Time without text at `at`.
    pub fn silent_for(&self, at: Duration) -> Duration {
        at.saturating_sub(self.last_voice)
    }

    /// Time left before the rule ends the session (zero once expired).
    pub fn remaining(&self, at: Duration) -> Duration {
        self.timeout.saturating_sub(self.silent_for(at))
    }

    /// The session was silent for the whole timeout.
    pub fn expired(&self, at: Duration) -> bool {
        self.silent_for(at) >= self.timeout
    }

    /// The event to send when the rule ends the session:
    /// [`SpeechError::NoMatch`] if nothing at all was recognized.
    pub fn finish_event(&self) -> Option<SpeechEvent> {
        (!self.heard).then_some(SpeechEvent::Error(SpeechError::NoMatch))
    }
}

/// Quietest level shown, in dBFS: anything below reads as `0.0`.
pub const LEVEL_FLOOR_DB: f32 = -60.0;
/// Loudest level shown, in dBFS: anything above reads as `1.0`.
pub const LEVEL_CEIL_DB: f32 = -10.0;

/// Microphone level of a block of samples (`-1.0..=1.0`), for platforms that
/// read the microphone themselves (the browser's `AnalyserNode`, WASAPI on
/// Windows). The RMS of the block in dBFS is mapped linearly from
/// [`LEVEL_FLOOR_DB`] (`0.0`) to [`LEVEL_CEIL_DB`] (`1.0`), which follows
/// speech well; silence and an empty block are `0.0`. Non-finite samples are
/// ignored.
pub fn level_from_samples(samples: &[f32]) -> f32 {
    let (sum, count) = samples
        .iter()
        .filter(|s| s.is_finite())
        .fold((0.0_f64, 0_usize), |(sum, count), s| {
            (sum + f64::from(*s) * f64::from(*s), count + 1)
        });
    if count == 0 {
        return 0.0;
    }
    let rms = (sum / count as f64).sqrt() as f32;
    if rms <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * rms.log10();
    ((db - LEVEL_FLOOR_DB) / (LEVEL_CEIL_DB - LEVEL_FLOOR_DB)).clamp(0.0, 1.0)
}

/// Drops level readings too close to the last one sent, so a meter read at
/// the frame cadence wakes the UI only when the ring would visibly move
/// (and not at all while the room stays silent).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LevelThrottle {
    last: Option<f32>,
}

impl LevelThrottle {
    /// Smallest change that is sent.
    pub const MIN_STEP: f32 = 0.02;

    /// A throttle that sends the first reading.
    pub fn new() -> Self {
        Self::default()
    }

    /// `Some(level)` when `level` (clamped to `0..=1`) should be sent.
    pub fn next(&mut self, level: f32) -> Option<f32> {
        let level = if level.is_finite() {
            level.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self.last {
            Some(last) if (level - last).abs() < Self::MIN_STEP => None,
            _ => {
                self.last = Some(level);
                Some(level)
            }
        }
    }

    /// Forgets the last reading (a new session sends its first one).
    pub fn reset(&mut self) {
        self.last = None;
    }
}

/// What a [`MockSpeechRecognizer`] saw and will do.
#[derive(Default)]
struct MockState {
    supported: bool,
    start_error: Option<SpeechError>,
    script: Vec<SpeechEvent>,
    starts: Vec<SpeechOptions>,
    stops: usize,
    cancels: usize,
    sink: Option<SpeechSink>,
}

/// Scriptable recognizer for tests, without a microphone.
///
/// The events of [`with_script`](Self::with_script) are delivered right
/// after each successful `start`; [`MockSpeechHandle::emit`] delivers more
/// later. `stop` sends `Ended` (as a real recognizer would), `cancel` sends
/// nothing.
///
/// ```
/// use iron_platform::speech::*;
/// let (mut mock, handle) = MockSpeechRecognizer::new();
/// let inbox = SpeechInbox::new();
/// mock.start(&SpeechOptions::default(), inbox.sink()).unwrap();
/// handle.emit(SpeechEvent::Final("hello".into()));
/// assert_eq!(inbox.drain(), [SpeechEvent::Final("hello".into())]);
/// ```
pub struct MockSpeechRecognizer {
    state: Arc<Mutex<MockState>>,
}

/// Remote control of a [`MockSpeechRecognizer`] (it can be moved into the
/// test while the recognizer is installed).
#[derive(Clone)]
pub struct MockSpeechHandle {
    state: Arc<Mutex<MockState>>,
}

impl std::fmt::Debug for MockSpeechRecognizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockSpeechRecognizer")
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for MockSpeechHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockSpeechHandle")
            .field("listening", &self.is_listening())
            .finish_non_exhaustive()
    }
}

fn lock_mock(state: &Mutex<MockState>) -> std::sync::MutexGuard<'_, MockState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MockSpeechRecognizer {
    /// A supported recognizer with an empty script, and its handle.
    pub fn new() -> (Self, MockSpeechHandle) {
        let state = Arc::new(Mutex::new(MockState {
            supported: true,
            ..MockState::default()
        }));
        (
            Self {
                state: state.clone(),
            },
            MockSpeechHandle { state },
        )
    }

    /// Delivers `events` right after each successful `start`.
    pub fn with_script(self, events: impl IntoIterator<Item = SpeechEvent>) -> Self {
        lock_mock(&self.state).script = events.into_iter().collect();
        self
    }

    /// `start` fails with `error` (nothing starts).
    pub fn with_start_error(self, error: SpeechError) -> Self {
        lock_mock(&self.state).start_error = Some(error);
        self
    }

    /// Reports itself unsupported (and `start` answers `Unsupported`).
    pub fn unsupported(self) -> Self {
        {
            let mut state = lock_mock(&self.state);
            state.supported = false;
            state.start_error = Some(SpeechError::Unsupported);
        }
        self
    }
}

impl SpeechRecognizer for MockSpeechRecognizer {
    fn is_supported(&self) -> bool {
        lock_mock(&self.state).supported
    }

    fn start(&mut self, options: &SpeechOptions, events: SpeechSink) -> Result<(), SpeechError> {
        let script = {
            let mut state = lock_mock(&self.state);
            state.starts.push(options.clone());
            if let Some(error) = state.start_error.clone() {
                return Err(error);
            }
            state.sink = Some(events.clone());
            state.script.clone()
        };
        for event in script {
            events(event);
        }
        Ok(())
    }

    fn stop(&mut self) {
        let sink = {
            let mut state = lock_mock(&self.state);
            state.stops += 1;
            state.sink.take()
        };
        if let Some(sink) = sink {
            sink(SpeechEvent::Ended);
        }
    }

    fn cancel(&mut self) {
        let mut state = lock_mock(&self.state);
        state.cancels += 1;
        state.sink = None;
    }
}

impl MockSpeechHandle {
    /// Delivers `event` to the current session; ignored when not listening.
    /// `Ended` closes the session.
    pub fn emit(&self, event: SpeechEvent) {
        let sink = {
            let mut state = lock_mock(&self.state);
            if matches!(event, SpeechEvent::Ended) {
                state.sink.take()
            } else {
                state.sink.clone()
            }
        };
        if let Some(sink) = sink {
            sink(event);
        }
    }

    /// Delivers each of `events` in order.
    pub fn emit_all(&self, events: impl IntoIterator<Item = SpeechEvent>) {
        for event in events {
            self.emit(event);
        }
    }

    /// A session is open (started, not stopped, cancelled or ended).
    pub fn is_listening(&self) -> bool {
        lock_mock(&self.state).sink.is_some()
    }

    /// The options of every `start` call, in order.
    pub fn starts(&self) -> Vec<SpeechOptions> {
        lock_mock(&self.state).starts.clone()
    }

    /// How many times `stop` was called.
    pub fn stops(&self) -> usize {
        lock_mock(&self.state).stops
    }

    /// How many times `cancel` was called.
    pub fn cancels(&self) -> usize {
        lock_mock(&self.state).cancels
    }

    /// Changes the error of the next `start` calls (`None`: they succeed).
    pub fn set_start_error(&self, error: Option<SpeechError>) {
        lock_mock(&self.state).start_error = error;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn inbox_queues_wakes_and_drops_old_sessions() {
        let inbox = SpeechInbox::new();
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        inbox.set_wake(Some(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })));
        let old = inbox.sink();
        old(SpeechEvent::Partial("he".into()));
        assert!(inbox.has_pending());
        let new = inbox.sink();
        assert!(!inbox.has_pending(), "a new session drops the old queue");
        old(SpeechEvent::Final("late".into()));
        new(SpeechEvent::Final("hello".into()));
        assert_eq!(inbox.drain(), [SpeechEvent::Final("hello".into())]);
        assert_eq!(wakes.load(Ordering::SeqCst), 2, "inert sinks do not wake");
        inbox.discard();
        new(SpeechEvent::Ended);
        assert!(inbox.drain().is_empty());
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn inbox_sink_works_from_another_thread() {
        let inbox = SpeechInbox::new();
        let sink = inbox.sink();
        let joined = std::thread::spawn(move || sink(SpeechEvent::Level(0.5))).join();
        assert!(joined.is_ok());
        assert_eq!(inbox.drain(), [SpeechEvent::Level(0.5)]);
    }

    #[test]
    fn mock_follows_the_session_contract() {
        let (mock, handle) = MockSpeechRecognizer::new();
        let mut mock = mock.with_script([SpeechEvent::Partial("a".into())]);
        let inbox = SpeechInbox::new();
        let options = SpeechOptions::with_language("pt-BR");
        assert!(mock.is_supported());
        assert!(mock.start(&options, inbox.sink()).is_ok());
        assert!(handle.is_listening());
        handle.emit(SpeechEvent::Final("a b".into()));
        mock.stop();
        assert!(!handle.is_listening());
        assert_eq!(
            inbox.drain(),
            [
                SpeechEvent::Partial("a".into()),
                SpeechEvent::Final("a b".into()),
                SpeechEvent::Ended
            ]
        );
        assert!(mock.start(&SpeechOptions::default(), inbox.sink()).is_ok());
        mock.cancel();
        handle.emit(SpeechEvent::Final("lost".into()));
        assert_eq!(inbox.drain(), [SpeechEvent::Partial("a".into())]);
        assert_eq!(handle.starts().len(), 2);
        assert_eq!(handle.starts()[0], options);
        assert_eq!((handle.stops(), handle.cancels()), (1, 1));
    }

    #[test]
    fn mock_start_errors_and_unsupported() {
        let (mock, handle) = MockSpeechRecognizer::new();
        let mut mock = mock.with_start_error(SpeechError::PermissionDenied);
        let inbox = SpeechInbox::new();
        assert_eq!(
            mock.start(&SpeechOptions::default(), inbox.sink()),
            Err(SpeechError::PermissionDenied)
        );
        assert!(!handle.is_listening());
        handle.set_start_error(None);
        assert!(mock.start(&SpeechOptions::default(), inbox.sink()).is_ok());
        let (unsupported, _) = MockSpeechRecognizer::new();
        let mut unsupported = unsupported.unsupported();
        assert!(!unsupported.is_supported());
        assert_eq!(
            unsupported.start(&SpeechOptions::default(), inbox.sink()),
            Err(SpeechError::Unsupported)
        );
        let mut stub = UnsupportedSpeechRecognizer;
        assert!(!stub.is_supported());
        assert_eq!(
            stub.start(&SpeechOptions::default(), inbox.sink()),
            Err(SpeechError::Unsupported)
        );
    }

    #[test]
    #[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
    fn the_installed_recognizer_is_per_thread() {
        let _ = take_speech_recognizer();
        assert!(!has_speech_recognizer());
        let supported = |r: Option<&mut dyn SpeechRecognizer>| r.map(|r| r.is_supported());
        assert_eq!(with_installed_speech_recognizer(supported), None);
        let (mock, _) = MockSpeechRecognizer::new();
        assert!(set_speech_recognizer(Box::new(mock)).is_none());
        assert_eq!(with_installed_speech_recognizer(supported), Some(true));
        let other = std::thread::spawn(has_speech_recognizer).join();
        assert_eq!(other.ok(), Some(false), "another thread has its own slot");
        let nested = with_installed_speech_recognizer(|outer| {
            outer.is_some() && with_installed_speech_recognizer(|inner| inner.is_none())
        });
        assert!(nested, "re-entrant use gets None, no panic");
        assert!(take_speech_recognizer().is_some());
        assert!(!has_speech_recognizer());
    }

    #[test]
    fn samples_become_a_unit_level() {
        assert_eq!(level_from_samples(&[]), 0.0);
        assert_eq!(level_from_samples(&[0.0; 64]), 0.0);
        assert_eq!(level_from_samples(&[f32::NAN, f32::INFINITY]), 0.0);
        // Full scale square wave: 0 dBFS, above the ceiling.
        assert_eq!(level_from_samples(&[1.0, -1.0, 1.0, -1.0]), 1.0);
        // -60 dBFS is the floor, -35 dBFS the middle.
        assert!(level_from_samples(&[0.001, -0.001]) < 1e-3);
        let mid = 10f32.powf(-35.0 / 20.0);
        assert!((level_from_samples(&[mid, -mid]) - 0.5).abs() < 1e-3);
    }

    #[test]
    fn the_silence_watch_follows_recognized_text() {
        let at = Duration::from_secs;
        let mut watch = SilenceWatch::new(Duration::from_secs(8));
        assert_eq!(watch.remaining(at(3)), Duration::from_secs(5));
        assert!(!watch.expired(at(7)));
        assert!(watch.expired(at(8)));
        assert_eq!(
            watch.finish_event(),
            Some(SpeechEvent::Error(SpeechError::NoMatch))
        );
        watch.note(&SpeechEvent::Level(0.9), at(6));
        assert!(!watch.heard_anything(), "sound is not text");
        watch.note(&SpeechEvent::Partial("hello".into()), at(6));
        assert!(!watch.expired(at(13)));
        assert!(watch.expired(at(14)));
        assert_eq!(watch.finish_event(), None, "text was heard");
        assert_eq!(watch.remaining(at(20)), Duration::ZERO);
    }

    #[test]
    fn the_silence_rule_is_configurable_and_clamped() {
        assert_eq!(DEFAULT_SILENCE_TIMEOUT, Duration::from_secs(8));
        set_silence_timeout(Duration::from_millis(10));
        assert_eq!(silence_timeout(), MIN_SILENCE_TIMEOUT);
        set_silence_timeout(Duration::from_secs(12));
        assert_eq!(silence_timeout(), Duration::from_secs(12));
        assert_eq!(
            SilenceWatch::with_current_timeout().timeout(),
            Duration::from_secs(12)
        );
        set_silence_timeout(DEFAULT_SILENCE_TIMEOUT);
    }

    #[test]
    fn the_throttle_sends_only_visible_changes() {
        let mut throttle = LevelThrottle::new();
        assert_eq!(throttle.next(0.0), Some(0.0));
        assert_eq!(throttle.next(0.01), None, "silence stays silent");
        assert_eq!(throttle.next(0.5), Some(0.5));
        assert_eq!(throttle.next(0.51), None);
        assert_eq!(throttle.next(2.0), Some(1.0));
        assert_eq!(throttle.next(f32::NAN), Some(0.0));
        throttle.reset();
        assert_eq!(throttle.next(0.0), Some(0.0));
    }

    #[test]
    fn errors_have_readable_messages() {
        assert_eq!(
            SpeechError::Other("x".into()).to_string(),
            "speech recognition failed: x"
        );
        assert!(SpeechError::PermissionDenied
            .to_string()
            .contains("permission"));
    }
}
