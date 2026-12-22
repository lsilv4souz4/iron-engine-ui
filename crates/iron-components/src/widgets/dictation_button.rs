//! # Dictation button
//!
//! `Md3DictationButton` turns speech into text with the platform recognizer
//! ([`iron_platform::SpeechRecognizer`]): a microphone icon button
//! (`dictation_start`); while listening, a stop icon (`dictation_stop`), a ring
//! around the button that follows the microphone level, and the interim text in
//! a small bubble next to it, announced politely.
//!
//! ## Where the text goes
//!
//! * [`with_target`](Md3DictationButton::with_target) with a text field id
//!   ([`DictationTarget::Field`]): each final phrase is typed into that field
//!   through the same path an input method commit takes
//!   ([`request_dictated_text_in_group`]): the field gets focus, then a
//!   `TextInput` event, so its validation, change notification and **undo**
//!   work as if the user had typed it. A phrase typed right after a word
//!   starts with a space. All phrases of one session share an undo group,
//!   so the field's Ctrl+Z removes the **whole session** at once
//!   (unless the user typed in the field in between).
//! * With a `Signal<String>` ([`DictationTarget::Text`]): the phrase is
//!   appended to the signal (with a space when needed) and recorded in an
//!   undo history kept by the text fields' editing core
//!   ([`TextEditState`], same limits). **One dictation session is one undo
//!   step**, however many phrases it had: [`undo`](Md3DictationButton::undo)
//!   and [`redo`](Md3DictationButton::redo) (also Ctrl+Z / Ctrl+Shift+Z,
//!   Cmd on macOS, while the button has focus) put the signal back. A change
//!   the app makes to the signal outside dictation starts the history over,
//!   so an undo never reverts it.
//! * [`on_final`](Md3DictationButton::with_on_final) is called with every final
//!   phrase, with or without a target.
//!
//! ## States
//!
//! * **Idle:** microphone icon, tooltip "Dictate".
//! * **Listening:** stop icon (filled), the level ring, and the interim text
//!   (or, with [`with_label_visible(true)`](Md3DictationButton::with_label_visible), "Listening…"
//!   until the first words). Click stops: what was heard still becomes text.
//!   [`cancel`](Md3DictationButton::cancel) drops the session without text.
//! * **Error:** the message shows inline next to the button and is announced
//!   (assertive): `dictation_denied` for a denied microphone,
//!   `dictation_unsupported`, `dictation_error` for the rest. The next start
//!   clears it.
//! * **Unsupported platform** (no recognizer: macOS, iOS and Linux for now, a
//!   browser without `SpeechRecognition`, Android without the app's bridge):
//!   the button is shown **disabled** with the `dictation_unsupported`
//!   tooltip, instead of disappearing, so the layout does not depend on the
//!   platform and the user learns why it does nothing.
//!
//! ## Recognizer
//!
//! The recognizer of the UI thread, through
//! `iron_platform_detect::with_speech_recognizer`: the app's own if it called
//! [`iron_platform::set_speech_recognizer`], otherwise the platform one. Its
//! events cross threads through a [`SpeechInbox`] that wakes the host; the
//! button drains it on the UI thread.
//!
//! ## Work and motion
//!
//! Zero work when idle: `tick()` is `false` and `tick_idle()` `true`. While
//! listening the ring animates (level smoothing, or a slow pulse where the
//! platform reports no level: a recognizer of the app's own, or a session
//! whose microphone could not be read for its level). Under reduced motion
//! the ring is static and `tick()` stays `false`; events still arrive through
//! the inbox's wake-up.
//!
//! All texts come from `UiStrings` (`dictation_*`), resolved in layout. RTL
//! puts the bubble on the left of the button.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{announce, AccessibleLive};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::interaction::{
    key_event_focus, next_undo_group, request_dictated_text_in_group,
};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, EventResponse, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::edit::{
    key_command, EditCommand, EditOutcome, FixedAdvance, TextEditState,
};
use iron_platform::{SpeechError, SpeechEvent, SpeechInbox, SpeechOptions};
use md3_design::{ComponentMetrics, DictationMetrics};

use super::icon_button::{IconButtonVariant, Md3IconButton};
use super::text::{Md3Text, TextOverflow};

/// Icon of the idle button.
const START_ICON: &str = "mic";
/// Icon while listening.
const STOP_ICON: &str = "stop";
/// Pulse period where the platform reports no level (seconds).
const PULSE_PERIOD: f32 = 1.6;
/// Metric the signal history's editing core is driven with (it never lays
/// out or moves a caret by position).
const HISTORY_METRIC: FixedAdvance = FixedAdvance {
    advance: 1.0,
    wrap_columns: None,
};

type Wake = Arc<dyn Fn() + Send + Sync>;
/// Callback with a phrase.
type TextCallback = Rc<dyn Fn(&str)>;

/// Where a dictation button puts the final text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DictationTarget {
    /// A text field or area by id: typed in as an input method commit
    /// (focus, then `TextInput`), so undo works.
    Field(WidgetId),
    /// A string signal: the text is appended.
    Text(Signal<String>),
}

impl From<WidgetId> for DictationTarget {
    fn from(id: WidgetId) -> Self {
        Self::Field(id)
    }
}

impl From<Signal<String>> for DictationTarget {
    fn from(signal: Signal<String>) -> Self {
        Self::Text(signal)
    }
}

/// What the button shows.
#[derive(Debug, Clone, PartialEq)]
pub enum DictationState {
    /// Waiting for a click.
    Idle,
    /// A session is open.
    Listening,
    /// The last session failed; the message shows inline.
    Failed(SpeechError),
    /// No recognizer here: the button is disabled.
    Unsupported,
}

/// The localized message of a dictation error.
pub fn dictation_error_text(strings: &UiStrings, error: &SpeechError) -> &'static str {
    match error {
        SpeechError::PermissionDenied => strings.dictation_denied,
        SpeechError::Unsupported => strings.dictation_unsupported,
        _ => {
            // No match, the network, or another failure.
            strings.dictation_error
        }
    }
}

/// Microphone button that dictates into a text field.
///
/// ```ignore
/// let note = WidgetId::from_key("note");
/// let field = Md3TextArea::new("Note").with_id(note);
/// let mic = Md3DictationButton::new()
///     .with_target(note)
///     .with_language("pt-BR");
/// ```
pub struct Md3DictationButton {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    id: WidgetId,
    /// Id of the inner icon button (fixed at the first assembly).
    inner_id: Option<WidgetId>,
    language: Option<String>,
    interim_results: bool,
    labeled: bool,
    target: Option<DictationTarget>,
    on_final: Option<TextCallback>,
    on_partial: Option<TextCallback>,
    strings: &'static UiStrings,
    state: DictationState,
    /// `None` until the first layout asks the recognizer.
    supported: Option<bool>,
    partial: String,
    /// Last level reported, and the one drawn (smoothed).
    level_target: f32,
    level_shown: f32,
    /// The platform reported a level in this session.
    has_level: bool,
    pulse_phase: f32,
    reduced_motion: bool,
    /// Sizes of the theme, as of the last layout.
    theme: DictationMetrics,
    inbox: SpeechInbox,
    /// Set by the inner button's click.
    clicked: Rc<Cell<bool>>,
    /// Undo history of a `Signal<String>` target, kept by the text
    /// fields' editing core; its text mirrors the signal.
    history: TextEditState,
    /// The current session already recorded its undo step.
    session_step: bool,
    /// Undo group of the current session in a field target.
    session_group: u64,
    wake: Option<Wake>,
    assembled: bool,
    rtl: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3DictationButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DictationButton")
            .field("id", &self.id)
            .field("state", &self.state)
            .field("partial", &self.partial)
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

impl Default for Md3DictationButton {
    fn default() -> Self {
        Self::new()
    }
}

impl Md3DictationButton {
    /// A dictation button in the system language, with interim results.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new() -> Self {
        Self {
            motion_seen: Default::default(),
            id: WidgetId::next(),
            inner_id: None,
            language: None,
            interim_results: true,
            labeled: false,
            target: None,
            on_final: None,
            on_partial: None,
            strings: UiStrings::of(Locale::default()),
            state: DictationState::Idle,
            supported: None,
            partial: String::new(),
            level_target: 0.0,
            level_shown: 0.0,
            has_level: false,
            pulse_phase: 0.0,
            reduced_motion: false,
            theme: ComponentMetrics::MATERIAL3.dictation,
            inbox: SpeechInbox::new(),
            clicked: Rc::default(),
            history: TextEditState::new(),
            session_step: false,
            session_group: 0,
            wake: None,
            assembled: false,
            rtl: false,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// Recognition language as a BCP 47 tag (`"pt-BR"`); default: the system's.
    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    /// Show interim text while the user speaks (default `true`).
    pub fn with_interim_results(mut self, on: bool) -> Self {
        self.interim_results = on;
        self
    }

    /// `true`: "Listening…" shows next to the button until the first words.
    pub fn with_label_visible(mut self, labeled: bool) -> Self {
        self.labeled = labeled;
        self
    }

    /// Where final text goes: a text field id or a `Signal<String>`.
    pub fn with_target(mut self, target: impl Into<DictationTarget>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Called with each final phrase (with or without a target).
    pub fn with_on_final(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_final = Some(Rc::new(callback));
        self
    }

    /// Called with each interim hypothesis (it replaces the previous one).
    pub fn with_on_partial(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_partial = Some(Rc::new(callback));
        self
    }

    /// Current state.
    pub fn state(&self) -> &DictationState {
        &self.state
    }

    /// A session is open.
    pub fn is_listening(&self) -> bool {
        self.state == DictationState::Listening
    }

    /// The interim text shown now (empty when none).
    pub fn partial_text(&self) -> &str {
        &self.partial
    }

    /// The text next to the button now (interim text, "Listening…", an error
    /// or nothing).
    pub fn status_text(&self) -> &str {
        match &self.state {
            DictationState::Failed(error) => dictation_error_text(self.strings, error),
            DictationState::Listening if !self.partial.is_empty() => &self.partial,
            DictationState::Listening if self.labeled => self.strings.dictation_listening,
            _ => "",
        }
    }

    /// Starts listening (as a click on the idle button does).
    pub fn start(&mut self) {
        if matches!(
            self.state,
            DictationState::Listening | DictationState::Unsupported
        ) {
            return;
        }
        self.inbox.set_wake(self.wake.clone());
        let sink = self.inbox.sink();
        let options = SpeechOptions {
            language: self.language.clone(),
            interim_results: self.interim_results,
        };
        let started = iron_platform_detect::with_speech_recognizer(|recognizer| {
            if recognizer.is_supported() {
                recognizer.start(&options, sink)
            } else {
                Err(SpeechError::Unsupported)
            }
        });
        match started {
            Ok(()) => {
                // A new session is a new undo step (signal and field).
                self.session_step = false;
                self.session_group = next_undo_group();
                self.partial.clear();
                self.level_target = 0.0;
                self.level_shown = 0.0;
                self.has_level = false;
                self.pulse_phase = 0.0;
                self.set_state(DictationState::Listening);
                announce(self.strings.dictation_listening, AccessibleLive::Polite);
                // Events the recognizer sent synchronously.
                self.pump();
            }
            Err(error) => {
                self.inbox.discard();
                self.fail(error);
            }
        }
    }

    /// Stops listening; what was heard still becomes text, then the button
    /// goes idle when the recognizer reports the end.
    pub fn stop(&mut self) {
        if self.is_listening() {
            iron_platform_detect::with_speech_recognizer(|recognizer| recognizer.stop());
            self.pump();
        }
    }

    /// Drops the session: nothing heard becomes text; the button is idle at once.
    pub fn cancel(&mut self) {
        if self.is_listening() {
            self.inbox.discard();
            iron_platform_detect::with_speech_recognizer(|recognizer| recognizer.cancel());
            self.partial.clear();
            self.set_state(DictationState::Idle);
        }
    }

    fn fail(&mut self, error: SpeechError) {
        let state = if error == SpeechError::Unsupported {
            self.supported = Some(false);
            DictationState::Unsupported
        } else {
            DictationState::Failed(error.clone())
        };
        announce(
            dictation_error_text(self.strings, &error),
            AccessibleLive::Assertive,
        );
        self.partial.clear();
        self.set_state(state);
    }

    fn set_state(&mut self, state: DictationState) {
        if self.state != state {
            self.state = state;
            // Icon, name, tooltip and status in the new state (same inner id).
            self.assembled = false;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        self.sync_status();
    }

    /// Applies the queued recognizer events; `true` when something changed.
    fn pump(&mut self) -> bool {
        let events = self.inbox.drain();
        let changed = !events.is_empty();
        for event in events {
            match event {
                SpeechEvent::Partial(text) if self.is_listening() => {
                    if text != self.partial {
                        announce(text.clone(), AccessibleLive::Polite);
                        if let Some(callback) = &self.on_partial {
                            callback(&text);
                        }
                        self.partial = text;
                        self.sync_status();
                    }
                }
                SpeechEvent::Final(text) => {
                    self.partial.clear();
                    self.deliver(&text);
                    self.sync_status();
                }
                SpeechEvent::Level(level) if self.is_listening() => {
                    self.has_level = true;
                    self.level_target = if level.is_finite() {
                        level.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    self.retained.mark(Dirty::PAINT);
                }
                SpeechEvent::Error(error) => self.fail(error),
                SpeechEvent::Ended => {
                    self.partial.clear();
                    if self.is_listening() {
                        self.set_state(DictationState::Idle);
                    }
                }
                SpeechEvent::Partial(_) | SpeechEvent::Level(_) => {}
            }
        }
        changed
    }

    /// Sends one final phrase to the target and the callback.
    fn deliver(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        match self.target {
            Some(DictationTarget::Field(id)) => {
                request_dictated_text_in_group(id, text, self.session_group);
                // A frame (and its layout) applies the commit.
                self.retained.mark(Dirty::LAYOUT);
                if let Some(wake) = &self.wake {
                    wake();
                }
            }
            Some(DictationTarget::Text(signal)) => self.append_to_signal(signal, text),
            None => {}
        }
        if let Some(callback) = &self.on_final {
            callback(text);
        }
    }

    /// Appends a phrase to a signal target (with a space when needed) and
    /// records it in the history: every phrase of one session folds into
    /// that session's single undo step.
    fn append_to_signal(&mut self, signal: Signal<String>, text: &str) {
        let before = signal.get_untracked();
        let mut after = before.clone();
        if !after.is_empty() && !after.ends_with(char::is_whitespace) {
            after.push(' ');
        }
        after.push_str(text);
        self.sync_history(&before);
        if self.session_step && self.history.can_undo() {
            // Back to the text before this session; the step below then
            // covers the whole session.
            let _ = self.history.apply(EditCommand::Undo, &HISTORY_METRIC);
        }
        let _ = self
            .history
            .apply(EditCommand::SetText(after.clone()), &HISTORY_METRIC);
        self.session_step = true;
        signal.set(after);
    }

    /// Keeps the history on the signal's text. When the signal changed
    /// outside dictation, the history no longer describes it: it starts over
    /// from the current text, so an undo never reverts the app's own change.
    /// `true` when it was in sync.
    fn sync_history(&mut self, current: &str) -> bool {
        if self.history.text() == current {
            return true;
        }
        self.history = TextEditState::from_text(current);
        self.session_step = false;
        false
    }

    /// The signal target, if that is the target.
    fn signal_target(&self) -> Option<Signal<String>> {
        match self.target {
            Some(DictationTarget::Text(signal)) => Some(signal),
            _ => None,
        }
    }

    /// Applies `command` (undo or redo) to the signal target's history.
    fn step_history(&mut self, command: EditCommand) -> bool {
        let Some(signal) = self.signal_target() else {
            return false;
        };
        if !self.sync_history(&signal.get_untracked()) {
            return false;
        }
        if self.history.apply(command, &HISTORY_METRIC) != EditOutcome::Edited {
            return false;
        }
        // A phrase heard after this starts a new step.
        self.session_step = false;
        signal.set(self.history.text());
        true
    }

    /// With a `Signal<String>` target: a dictation session can be undone.
    /// Each session is one step; a field target keeps its own history.
    pub fn can_undo(&self) -> bool {
        self.signal_target()
            .is_some_and(|s| self.history.can_undo() && self.history.text() == s.get_untracked())
    }

    /// With a `Signal<String>` target: an undone session can be redone.
    pub fn can_redo(&self) -> bool {
        self.signal_target()
            .is_some_and(|s| self.history.can_redo() && self.history.text() == s.get_untracked())
    }

    /// Undoes the last dictation session written to the `Signal<String>`
    /// target (the signal gets the text it had before it); `false` when
    /// there is nothing to undo, the target is a field (it has its own undo)
    /// or the signal changed outside dictation since.
    pub fn undo(&mut self) -> bool {
        self.step_history(EditCommand::Undo)
    }

    /// Redoes the last undone dictation session of the `Signal<String>` target.
    pub fn redo(&mut self) -> bool {
        self.step_history(EditCommand::Redo)
    }

    /// The inner button's id: derived from a keyed id so a rebuilt tree keeps
    /// focus on it, else a fresh one.
    fn inner_id(&mut self) -> WidgetId {
        let id = self.id;
        *self.inner_id.get_or_insert_with(|| {
            if id.is_keyed() {
                WidgetId::from_key((id, "md3-dictation-button"))
            } else {
                WidgetId::next()
            }
        })
    }

    /// Mounts the icon button and the status text for the current state.
    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let id = self.inner_id();
        let clicked = self.clicked.clone();
        let flags = self.retained.handle();
        let (icon, name, tooltip) = match self.state {
            DictationState::Listening => (
                STOP_ICON,
                self.strings.dictation_stop,
                self.strings.dictation_stop,
            ),
            DictationState::Unsupported => (
                START_ICON,
                self.strings.dictation_start,
                self.strings.dictation_unsupported,
            ),
            _ => (
                START_ICON,
                self.strings.dictation_start,
                self.strings.dictation_start,
            ),
        };
        let mut button = Md3IconButton::new(icon, name)
            .with_id(id)
            .with_symbol(icon)
            .with_tooltip(tooltip)
            .with_on_click(move || {
                clicked.set(true);
                flags.mark(Dirty::TICK);
            });
        if self.is_listening() {
            button = button.with_variant(IconButtonVariant::Filled);
        }
        button.disabled = self.state == DictationState::Unsupported;
        let mut status = Md3Text::new(self.status_text().to_owned())
            .with_role(TypeRole::BodyMedium)
            .with_overflow(TextOverflow::Ellipsis);
        status = if matches!(self.state, DictationState::Failed(_)) {
            status.with_color_role(md3_design::ColorRole::Error)
        } else {
            status.with_color_role(md3_design::ColorRole::OnSurfaceVariant)
        };
        status.style.max_width = CssValue::Dp(self.theme.status_max_width);
        status.style.flex_shrink = 1.0;
        self.children = vec![Box::new(button), Box::new(status)];
        if let Some(wake) = &self.wake {
            for child in &mut self.children {
                child.set_wakeup_notifier(wake.clone());
            }
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Shows [`status_text`](Self::status_text) on the status child.
    fn sync_status(&mut self) {
        let text = self.status_text().to_owned();
        let bubble = self.shows_bubble();
        if let Some(status) = self
            .children
            .get_mut(1)
            .and_then(|c| c.as_any_mut().downcast_mut::<Md3Text>())
        {
            let pad = if bubble {
                self.theme.bubble_padding
            } else {
                0.0
            };
            if status.style.padding_left != CssValue::Dp(pad) {
                status.style.padding_left = CssValue::Dp(pad);
                status.style.padding_right = CssValue::Dp(pad);
                self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
            }
            if status.text() != text {
                status.set_text(text);
                self.retained.mark(Dirty::PAINT);
            }
        }
    }

    /// The interim text shows in a bubble.
    fn shows_bubble(&self) -> bool {
        self.is_listening() && !self.partial.is_empty()
    }

    /// Applies a click of the inner button: start when idle, stop when listening.
    fn apply_click(&mut self) {
        if !self.clicked.replace(false) {
            return;
        }
        if self.is_listening() {
            self.stop();
        } else {
            self.start();
        }
    }

    fn flex_style(&self) -> FlexDivStyle {
        let mut style = FlexDivStyle::row();
        style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        style.gap_col = CssValue::Dp(self.theme.gap);
        style.flex_shrink = 0.0;
        style
    }

    /// Ring diameter now: static under reduced motion, else the level or a
    /// slow pulse.
    fn ring_diameter(&self, base: f32) -> f32 {
        if self.reduced_motion {
            return base + 4.0;
        }
        let swing = if self.has_level {
            self.level_shown
        } else {
            0.5 - 0.5 * (self.pulse_phase * std::f32::consts::TAU).cos()
        };
        base + 2.0 + 8.0 * swing
    }
}

impl Widget for Md3DictationButton {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.clean(&self.children)
    }

    fn tick_idle(&self) -> bool {
        !self.is_listening()
            && !self.clicked.get()
            && !self.inbox.has_pending()
            && self.retained.idle(&self.children)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paints_self(&self) -> bool {
        true
    }

    fn set_wakeup_notifier(&mut self, wakeup: Wake) {
        self.inbox.set_wake(Some(wakeup.clone()));
        self.wake = Some(wakeup.clone());
        for child in &mut self.children {
            child.set_wakeup_notifier(wakeup.clone());
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            self.retained.mark(Dirty::PAINT);
        }
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        let strings = ctx.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            self.assembled = false;
        }
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let theme = ctx.ui_metrics.components().dictation;
        if self.theme != theme {
            self.theme = theme;
            // The status text was sized for the previous theme.
            if let Some(status) = self
                .children
                .get_mut(1)
                .and_then(|c| c.as_any_mut().downcast_mut::<Md3Text>())
            {
                status.style.max_width = CssValue::Dp(theme.status_max_width);
                status.style.padding_left = CssValue::Dp(0.0);
                status.style.padding_right = CssValue::Dp(0.0);
            }
            self.sync_status();
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        if self.supported.is_none() {
            let supported = iron_platform_detect::with_speech_recognizer(|r| r.is_supported());
            self.supported = Some(supported);
            if !supported {
                self.state = DictationState::Unsupported;
                self.assembled = false;
            }
        }
        self.assemble();
        let style = self.flex_style();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let child_node = child.laid_out(engine, ctx);
            self.child_node_ids.push(child_node);
        }
        let parent_node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.retained
            .record(engine, start, parent_node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let button = self
            .children
            .first()
            .and_then(|c| c.as_any().downcast_ref::<Md3IconButton>());
        let (target_w, _) = button.map_or((48.0, 48.0), Md3IconButton::touch_target);
        let container = button.map_or(40.0, |b| b.metrics().container_height);
        let button_x = if self.rtl {
            rect.x + rect.width - target_w
        } else {
            rect.x
        };
        if self.is_listening() {
            let diameter = self.ring_diameter(container);
            let cx = button_x + target_w / 2.0;
            let cy = rect.y + rect.height / 2.0;
            let r = diameter / 2.0;
            let mut ring = s.primary.to_linear_f32_rgba();
            ring[3] *= 0.7;
            instances.push(GpuPrimitiveInstance {
                bounds: [cx - r, cy - r, diameter, diameter],
                clip_bounds: clip.to_array(),
                corner_radii: [r, r, r, r],
                border_color: ring,
                notch_data: [0.0, 0.0, self.theme.ring, 0.0],
                ..GpuPrimitiveInstance::default()
            });
        }
        if self.shows_bubble() {
            let text_w = (rect.width - target_w - self.theme.gap).max(0.0);
            let x = if self.rtl {
                rect.x
            } else {
                button_x + target_w + self.theme.gap
            };
            let height = 32.0_f32.min(rect.height);
            let radius = height / 2.0;
            instances.push(GpuPrimitiveInstance {
                bounds: [x, rect.y + (rect.height - height) / 2.0, text_w, height],
                clip_bounds: clip.to_array(),
                corner_radii: [radius, radius, radius, radius],
                bg_color: s.surface_container_high.to_linear_f32_rgba(),
                ..GpuPrimitiveInstance::default()
            });
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        self.apply_click();
    }

    /// Ctrl+Z / Ctrl+Shift+Z (Cmd on macOS, the text fields' map) undo and
    /// redo the signal target's dictation while the button has focus (the
    /// focused button ignores the chord, so it bubbles here).
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        let focused = key_event_focus();
        if focused.is_some() && focused == self.inner_id && self.signal_target().is_some() {
            // The chord is the button's, even with nothing to undo.
            match key_command(event, false, 1) {
                Some(EditCommand::Undo) => {
                    self.undo();
                    return EventResponse::Consumed;
                }
                Some(EditCommand::Redo) => {
                    self.redo();
                    return EventResponse::Consumed;
                }
                _ => {}
            }
        }
        for child in self.children.iter_mut().rev() {
            let response = child.handle_global_shortcut(event, boxes);
            if response != EventResponse::Ignored {
                return response;
            }
        }
        EventResponse::Ignored
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        // A click that reached the button outside the event path.
        self.apply_click();
        self.pump();
        if !self.is_listening() || self.reduced_motion {
            return active;
        }
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        if self.has_level {
            let step = (dt * 12.0).min(1.0);
            self.level_shown += (self.level_target - self.level_shown) * step;
            if (self.level_target - self.level_shown).abs() < 0.002 {
                self.level_shown = self.level_target;
            }
        } else {
            self.pulse_phase = (self.pulse_phase + dt / PULSE_PERIOD).fract();
        }
        self.retained.mark(Dirty::PAINT);
        // The ring animates while listening.
        true
    }
}

#[cfg(test)]
mod tests;
