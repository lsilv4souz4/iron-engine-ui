//! The app's validators of a text-bearing field, one runner for every
//! component.
//!
//! A component keeps one [`FieldValidation`] next to its
//! [`FieldStatus`] and gets `with_validator`, `add_validator`,
//! `with_async_validator`, `set_async_validator` and `is_validating` from
//! [`field_status_builders!`](crate::field_status_builders) (the
//! `validators ..` forms), so the names and the rules are the same
//! everywhere:
//!
//! - A **synchronous validator** (`Fn(&str) -> Option<String>`) answers at
//!   once: `Some(message)` rejects the text, `None` accepts it.
//! - An **asynchronous validator** (`Fn(String, ValidationResponder)`)
//!   answers later through [`ValidationResponder::respond`], from the UI
//!   thread. It runs only when every synchronous rule passed.
//!
//! **When they run.** At the moments of the component's own validation: when
//! the focus leaves ([`ValidationTrigger::Blur`]), on submit
//! ([`ValidationTrigger::Submit`]), and, once one of those ran, after each
//! edit ([`ValidationTrigger::Edit`]) and after each value set by the app
//! ([`ValidationTrigger::Value`]). Before the first blur or submit, typing
//! runs none of them. They always run after the component's built-in rules
//! (required, pattern, e-mail, length): a built-in error wins and the
//! validators are not asked. An empty text is never given to them: whether a
//! field may be empty is the required flag's question.
//!
//! **Where the message goes.** In the slot of the component's own validation
//! ([`FieldStatus::set_validation`]), under the app's error and the owner's:
//! `is_invalid()` stays the one definition of invalid.
//!
//! **Debounce.** After an edit the asynchronous validator waits for its delay
//! after the last edit; on blur, on submit and after a value set by the app
//! it runs at once. Each run has a serial: an answer for a text that changed
//! since (or for a run given up) is dropped. While a run waits (for its delay
//! or for its answer) [`FieldValidation::is_validating`] is `true`: the
//! component paints the kit's spinner ([`paint_spinner`](super::loading::paint_spinner),
//! through [`Loading`]) and reports `busy` to assistive technology.
//!
//! **Submit.** A submit while a run waits is held: the component calls its
//! submit callback when the answer arrives ([`ValidationPoll::submit`]), and
//! drops it when the text changes first. Only a text change gives a run up:
//! a blur, a submit or an app value with the text of the run in progress
//! keeps the run, its coming answer and a held submit (a run still in its
//! delay is sent at once).
//!
//! **Announcement.** Assistive technology does not read a change of the
//! description of the focused node, so an answer that rejects the text
//! announces its message politely ([`announce`]) when it appears or
//! changes; the same message is not announced again until an answer
//! accepts a text.
//!
//! **Dropping.** The responder holds a weak reference: an answer that
//! arrives after the component was dropped finds nobody and does nothing.
//!
//! A component with no validator keeps a null pointer: nothing is allocated
//! and every query is one test.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use iron_engine_core::core::accessibility::{announce, AccessibleLive, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::prop::HostWake;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::UiStrings;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::Argb;

use super::field_status::FieldStatus;
use super::interaction_events::{HoldPoll, HoldTimer};
use super::loading::Loading;

/// A synchronous validator: `Some(message)` rejects the text.
pub type SyncValidator = Rc<dyn Fn(&str) -> Option<String>>;

/// An asynchronous validator: gets the text and answers through the
/// responder, now or later.
pub type AsyncValidator = Rc<dyn Fn(String, ValidationResponder)>;

/// What a change of the validating state marks on the component: the
/// spinner appears or goes, the message may change.
pub const VALIDATION_DIRTY: Dirty = Dirty::PAINT.union(Dirty::TEXT).union(Dirty::TICK);

/// Side of the spinner, in dp: the icon of a field's trailing area.
pub const SPINNER_DP: f32 = 24.0;

/// The moment a validation runs (see the module).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidationTrigger {
    /// The user changed the text: runs only once the field was validated
    /// (blur or submit); the asynchronous validator waits for its delay.
    Edit,
    /// The focus left the field: runs, and arms the runs after each edit.
    Blur,
    /// The user submitted: runs at once, and arms the runs after each edit.
    Submit,
    /// The app set the text: runs only once the field was validated, at
    /// once.
    Value,
}

/// What [`FieldValidation::poll`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ValidationPoll {
    /// The status or the validating state changed: the component repaints.
    pub changed: bool,
    /// A submit held for the answer goes on now: the component calls its
    /// submit callback.
    pub submit: bool,
    /// No host timer or wake reaches the component: it must be ticked
    /// again to see the delay end or the answer arrive.
    pub waiting: bool,
}

/// What a run shares with its responders: the serial of the current run and
/// the answer that arrived for it.
#[derive(Default)]
struct Mailbox {
    /// Serial of the current run; a responder with another one is stale.
    serial: Cell<u64>,
    /// The answer for the current run, until the component takes it.
    answer: RefCell<Option<Option<String>>>,
    /// Answers dropped because they were stale.
    stale: Cell<u64>,
    /// The component's marks: an answer marks it for a tick.
    flags: RefCell<Option<DirtyFlags>>,
    /// The host's wake: an answer wakes it.
    wake: RefCell<Option<HostWake>>,
}

/// Reply handle of one run of an asynchronous validator.
///
/// Not `Send`: it answers from the UI thread (a task that finished
/// elsewhere hands its result to the UI thread first). An answer for a text
/// that changed since, or after the component was dropped, is dropped.
pub struct ValidationResponder {
    serial: u64,
    mailbox: Weak<Mailbox>,
}

impl std::fmt::Debug for ValidationResponder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ValidationResponder")
            .field("serial", &self.serial)
            .field("current", &self.is_current())
            .finish()
    }
}

impl ValidationResponder {
    /// Serial of the run this responder answers (grows with every run of
    /// the component).
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// The run is still the current one: the component is alive and its
    /// text did not change since. An answer now is applied.
    pub fn is_current(&self) -> bool {
        self.mailbox
            .upgrade()
            .is_some_and(|mailbox| mailbox.serial.get() == self.serial)
    }

    /// Delivers the answer: `Some(message)` rejects the text, `None`
    /// accepts it. A stale answer is dropped.
    pub fn respond(self, error: Option<String>) {
        let Some(mailbox) = self.mailbox.upgrade() else {
            return;
        };
        if mailbox.serial.get() != self.serial {
            mailbox.stale.set(mailbox.stale.get() + 1);
            return;
        }
        if let Ok(mut answer) = mailbox.answer.try_borrow_mut() {
            *answer = Some(error);
        }
        if let Ok(flags) = mailbox.flags.try_borrow() {
            if let Some(flags) = flags.as_ref() {
                flags.mark(VALIDATION_DIRTY);
            }
        }
        let wake = mailbox.wake.try_borrow().ok().and_then(|w| w.clone());
        if let Some(wake) = wake {
            wake();
        }
    }
}

struct Inner {
    sync: Vec<SyncValidator>,
    asynchronous: Option<(Duration, AsyncValidator)>,
    /// A blur or a submit ran the validators: edits run them again.
    armed: bool,
    /// The validators' own error is in the status slot now.
    rejects: bool,
    /// The text whose asynchronous run waits for the delay.
    queued: Option<String>,
    timer: HoldTimer,
    /// A run waits for its delay or its answer: the spinner shows.
    loading: Loading,
    /// A submit waits for the answer.
    submit_held: bool,
    /// The text of the run in progress (waiting for its delay or its
    /// answer): a check with the same text keeps the run.
    in_flight: Option<String>,
    /// The last rejection of an answer announced to assistive technology.
    announced: Option<String>,
    mailbox: Rc<Mailbox>,
    reduced_motion: bool,
    wake: Option<HostWake>,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            sync: Vec::new(),
            asynchronous: None,
            armed: false,
            rejects: false,
            queued: None,
            timer: HoldTimer::new(),
            loading: Loading::new(),
            submit_held: false,
            in_flight: None,
            announced: None,
            mailbox: Rc::new(Mailbox::default()),
            reduced_motion: false,
            wake: None,
        }
    }
}

impl Clone for Inner {
    /// The validators and whether the field was validated; a copy runs
    /// nothing and waits for no answer.
    fn clone(&self) -> Self {
        Self {
            sync: self.sync.clone(),
            asynchronous: self.asynchronous.clone(),
            armed: self.armed,
            rejects: self.rejects,
            reduced_motion: self.reduced_motion,
            ..Self::default()
        }
    }
}

impl Inner {
    /// Gives up the run in progress: a new serial makes its answer stale.
    /// `true` when a run was waiting.
    fn cancel(&mut self) -> bool {
        let mailbox = &self.mailbox;
        mailbox.serial.set(mailbox.serial.get() + 1);
        if let Ok(mut answer) = mailbox.answer.try_borrow_mut() {
            *answer = None;
        }
        self.queued = None;
        self.in_flight = None;
        self.timer.cancel();
        self.submit_held = false;
        self.loading.set(false)
    }

    /// Sends `text` to the asynchronous validator; an answer given at once
    /// is applied at once.
    fn fire(&mut self, text: String, status: &mut FieldStatus) {
        let Some((_, validator)) = self.asynchronous.clone() else {
            return;
        };
        self.loading.set(true);
        self.in_flight = Some(text.clone());
        let responder = ValidationResponder {
            serial: self.mailbox.serial.get(),
            mailbox: Rc::downgrade(&self.mailbox),
        };
        validator(text, responder);
        self.apply_answer(status);
    }

    /// Applies the answer that arrived for the current run; `true` when
    /// there was one.
    fn apply_answer(&mut self, status: &mut FieldStatus) -> bool {
        let answer = match self.mailbox.answer.try_borrow_mut() {
            Ok(mut answer) => answer.take(),
            Err(_) => None,
        };
        let Some(error) = answer else {
            return false;
        };
        self.loading.set(false);
        self.in_flight = None;
        self.rejects = error.is_some();
        // Read once when it appears or changes: a reader does not read a
        // new description of the focused node by itself.
        match &error {
            Some(message) if self.announced.as_ref() != Some(message) => {
                announce(message.clone(), AccessibleLive::Polite);
                self.announced = Some(message.clone());
            }
            Some(_) => {}
            None => self.announced = None,
        }
        status.set_validation(error.is_some(), error);
        true
    }
}

/// The app's validators of one field and the state of their runs.
///
/// One pointer wide; empty until a validator is set.
#[derive(Clone, Default)]
pub struct FieldValidation(Option<Box<Inner>>);

impl std::fmt::Debug for FieldValidation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0.as_deref() {
            None => f.write_str("FieldValidation(None)"),
            Some(inner) => f
                .debug_struct("FieldValidation")
                .field("validators", &inner.sync.len())
                .field(
                    "async_delay",
                    &inner.asynchronous.as_ref().map(|(delay, _)| *delay),
                )
                .field("armed", &inner.armed)
                .field("validating", &inner.loading.is_loading())
                .finish_non_exhaustive(),
        }
    }
}

impl PartialEq for FieldValidation {
    /// The same validators (by identity) and the same armed state.
    fn eq(&self, other: &Self) -> bool {
        match (self.0.as_deref(), other.0.as_deref()) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.armed == b.armed
                    && a.sync.len() == b.sync.len()
                    && a.sync.iter().zip(&b.sync).all(|(x, y)| Rc::ptr_eq(x, y))
                    && match (&a.asynchronous, &b.asynchronous) {
                        (None, None) => true,
                        (Some((da, fa)), Some((db, fb))) => da == db && Rc::ptr_eq(fa, fb),
                        _ => false,
                    }
            }
            _ => false,
        }
    }
}

impl FieldValidation {
    /// No validator.
    pub const fn new() -> Self {
        Self(None)
    }

    fn inner(&mut self) -> &mut Inner {
        self.0.get_or_insert_with(Default::default)
    }

    /// Adds a synchronous validator, run after the ones added before it;
    /// the first that rejects the text gives the message.
    pub fn add_validator(&mut self, validator: SyncValidator) {
        self.inner().sync.push(validator);
    }

    /// Sets the asynchronous validator (replacing one set before), with the
    /// wait after the last edit.
    pub fn set_async_validator(&mut self, delay: Duration, validator: AsyncValidator) {
        let inner = self.inner();
        inner.cancel();
        inner.asynchronous = Some((delay, validator));
    }

    /// The component's marks: an answer marks them with
    /// [`VALIDATION_DIRTY`], so the component is ticked and repainted.
    pub fn set_flags(&mut self, flags: DirtyFlags) {
        if let Some(inner) = self.0.as_deref() {
            if let Ok(mut slot) = inner.mailbox.flags.try_borrow_mut() {
                *slot = Some(flags);
            }
        }
    }

    /// Hands the host's wake to the runs (call from `set_wakeup_notifier`):
    /// the delay ends on a host timer and an answer wakes the host.
    pub fn set_wake(&mut self, wake: &HostWake) {
        if let Some(inner) = self.0.as_deref_mut() {
            inner.wake = Some(wake.clone());
            if let Ok(mut slot) = inner.mailbox.wake.try_borrow_mut() {
                *slot = Some(wake.clone());
            }
        }
    }

    /// Reduced motion: the spinner is a static arc.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        if let Some(inner) = self.0.as_deref_mut() {
            inner.reduced_motion = reduced;
        }
    }

    /// Adopts the texts of the layout's locale (the "Loading" value of
    /// [`Self::annotate`]) and the theme's duration scale (the spinner's
    /// turn). Call from `layout`.
    pub fn set_context(&mut self, strings: &'static UiStrings, motion: &md3_design::MotionTokens) {
        if let Some(inner) = self.0.as_deref_mut() {
            inner.loading.set_strings(strings);
            inner.loading.set_motion(motion);
        }
    }

    /// A validator is set.
    #[inline]
    pub fn is_set(&self) -> bool {
        self.0.is_some()
    }

    /// An asynchronous validator is set (the component keeps room for the
    /// spinner).
    #[inline]
    pub fn has_async(&self) -> bool {
        self.0
            .as_deref()
            .is_some_and(|inner| inner.asynchronous.is_some())
    }

    /// A blur or a submit ran the validators: each edit runs them again.
    #[inline]
    pub fn is_armed(&self) -> bool {
        self.0.as_deref().is_some_and(|inner| inner.armed)
    }

    /// The validators' own message is the one in the status slot now.
    #[inline]
    pub fn rejects(&self) -> bool {
        self.0.as_deref().is_some_and(|inner| inner.rejects)
    }

    /// An asynchronous run waits for its delay or its answer.
    #[inline]
    pub fn is_validating(&self) -> bool {
        self.0
            .as_deref()
            .is_some_and(|inner| inner.loading.is_loading())
    }

    /// Nothing waits: no run, no answer to apply. The component may rest
    /// (`tick_idle`) only while this holds.
    #[inline]
    pub fn is_idle(&self) -> bool {
        match self.0.as_deref() {
            None => true,
            Some(inner) => {
                !inner.loading.is_loading()
                    && inner
                        .mailbox
                        .answer
                        .try_borrow()
                        .map_or(true, |answer| answer.is_none())
            }
        }
    }

    /// Answers dropped because their text had changed or their run was
    /// given up.
    pub fn stale_answers(&self) -> u64 {
        self.0
            .as_deref()
            .map_or(0, |inner| inner.mailbox.stale.get())
    }

    /// Runs the validators over `text` at the moment `trigger`; `true` when
    /// the status or the validating state changed.
    ///
    /// Call it after recording the built-in result for the same text in
    /// `status` (a component with no built-in rule records a valid result
    /// first, or calls [`FieldStatus::check_required`]): a value the
    /// built-in rules rejected is not given to the validators. A run in
    /// progress for another text is given up, with a held submit; a run for
    /// the same `text` is kept, with its coming answer and a held submit (a
    /// blur, a submit or an app value sends a run still in its delay at
    /// once). An edit or an app value before the first blur or submit runs
    /// nothing.
    pub fn check(
        &mut self,
        text: &str,
        trigger: ValidationTrigger,
        status: &mut FieldStatus,
    ) -> bool {
        let Some(inner) = self.0.as_deref_mut() else {
            return false;
        };
        match trigger {
            ValidationTrigger::Blur | ValidationTrigger::Submit => inner.armed = true,
            ValidationTrigger::Edit | ValidationTrigger::Value if !inner.armed => return false,
            ValidationTrigger::Edit | ValidationTrigger::Value => {}
        }
        // The text of the run in progress: only a change of the text gives
        // it up (a blur after Enter must not drop the held submit).
        if inner.loading.is_loading()
            && !status.is_rejected()
            && inner.in_flight.as_deref() == Some(text)
        {
            if trigger != ValidationTrigger::Edit {
                if let Some(queued) = inner.queued.take() {
                    inner.timer.cancel();
                    inner.fire(queued, status);
                    return true;
                }
            }
            return false;
        }
        let mut changed = inner.cancel();
        // The built-in result recorded before replaced the validators'.
        inner.rejects = false;
        if status.is_rejected() || text.is_empty() {
            return changed;
        }
        for validator in inner.sync.clone() {
            if let Some(message) = validator(text) {
                inner.rejects = true;
                return status.set_validation(true, Some(message)) || changed;
            }
        }
        let Some((delay, _)) = inner.asynchronous.clone() else {
            return changed;
        };
        if trigger == ValidationTrigger::Edit && !delay.is_zero() {
            inner.queued = Some(text.to_owned());
            inner.in_flight = Some(text.to_owned());
            inner.timer.arm(delay, inner.wake.as_ref());
            changed |= inner.loading.set(true);
            return changed;
        }
        inner.fire(text.to_owned(), status);
        true
    }

    /// The message of the first synchronous validator that rejects `text`,
    /// without recording anything (a component that judges several pieces
    /// of text at once: the values pasted into a chips field). `None` for an
    /// empty text.
    pub fn first_error(&self, text: &str) -> Option<String> {
        let inner = self.0.as_deref()?;
        if text.is_empty() {
            return None;
        }
        inner.sync.iter().find_map(|validator| validator(text))
    }

    /// Gives up the run in progress (its answer will be dropped) and a held
    /// submit; `true` when one was waiting.
    pub fn cancel(&mut self) -> bool {
        self.0.as_deref_mut().is_some_and(Inner::cancel)
    }

    /// Holds a submit until the answer of the run in progress
    /// ([`ValidationPoll::submit`]). Nothing without a run.
    pub fn hold_submit(&mut self) {
        if let Some(inner) = self.0.as_deref_mut() {
            inner.submit_held = inner.loading.is_loading();
        }
    }

    /// A submit waits for the answer.
    pub fn holds_submit(&self) -> bool {
        self.0.as_deref().is_some_and(|inner| inner.submit_held)
    }

    /// Call in `tick` (and wherever the component reads its status): sends
    /// the text whose delay ended to the validator and applies the answer
    /// that arrived, into `status`.
    pub fn poll(&mut self, status: &mut FieldStatus) -> ValidationPoll {
        let mut poll = ValidationPoll::default();
        let Some(inner) = self.0.as_deref_mut() else {
            return poll;
        };
        match inner.timer.poll() {
            HoldPoll::Due => {
                if let Some(text) = inner.queued.take() {
                    inner.fire(text, status);
                    poll.changed = true;
                }
            }
            HoldPoll::Waiting { needs_tick } => poll.waiting |= needs_tick,
            HoldPoll::Idle => {}
        }
        if inner.apply_answer(status) {
            poll.changed = true;
        }
        if poll.changed && !inner.loading.is_loading() && inner.submit_held {
            inner.submit_held = false;
            poll.submit = true;
        }
        // Without a wake the answer is seen only by ticking again.
        if inner.loading.is_loading() && inner.wake.is_none() {
            poll.waiting = true;
        }
        poll
    }

    /// Turns the spinner by `dt` seconds; `true` while it turns (the
    /// component asks for another frame).
    pub fn tick_spinner(&mut self, dt: f32) -> bool {
        match self.0.as_deref_mut() {
            Some(inner) => {
                let reduced = inner.reduced_motion;
                inner.loading.tick(dt, reduced)
            }
            None => false,
        }
    }

    /// Paints the spinner in `slot` while validating; nothing otherwise.
    pub fn paint(
        &self,
        slot: LayoutRect,
        color: Argb,
        clip: LayoutRect,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(inner) = self.0.as_deref() {
            inner.loading.paint(slot, color, clip, out);
        }
    }

    /// `node` with `busy` while validating (and the localized "Loading" as
    /// its value when it has none), as [`Loading::annotate`].
    pub fn annotate(&self, node: AccessibleNode) -> AccessibleNode {
        match self.0.as_deref() {
            Some(inner) => inner.loading.annotate(node),
            None => node,
        }
    }
}

/// The validation plumbing of a text-bearing field that a sibling
/// component drives when it wraps the field (a text area shows its status
/// through one and runs its own validators; a number field takes Enter to
/// commit its number). A kit trait, not part of the field's app-facing
/// methods: a component imports it to reach these.
///
/// ```compile_fail
/// // Without the trait in scope the field has no such method.
/// let mut field = iron_controls::inputs::Md3TextField::new("Name");
/// let _ = field.status_mut();
/// ```
///
/// ```
/// use iron_controls::widget_kit::field_validation::ValidatedField as _;
/// let mut field = iron_controls::inputs::Md3TextField::new("Name");
/// let _ = field.status_mut();
/// ```
pub trait ValidatedField {
    /// The status itself, for a component that edits its own text, shows
    /// its status through this field and runs its own validators over that
    /// text. Taking it marks the status changed.
    fn status_mut(&mut self) -> &mut FieldStatus;

    /// Runs the built-in rules and the validators over the value at the
    /// moment `trigger`, for a component that handles that moment itself.
    fn run_validation(&mut self, trigger: ValidationTrigger);

    /// The app's validators of the field and the state of their runs.
    fn validation(&self) -> &FieldValidation;

    /// The 48 dp area of the spinner of an asynchronous validator, in the
    /// field's box `rect`.
    fn validation_spinner_area(&self, rect: LayoutRect) -> LayoutRect;
}

/// The square slot of the spinner, [`SPINNER_DP`] wide, centred in `area`.
pub fn spinner_slot(area: LayoutRect) -> LayoutRect {
    LayoutRect::new(
        area.x + (area.width - SPINNER_DP) * 0.5,
        area.y + (area.height - SPINNER_DP) * 0.5,
        SPINNER_DP,
        SPINNER_DP,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::conductor::VirtualClock;

    fn short(text: &str) -> Option<String> {
        (text.chars().count() < 3).then(|| "Too short".to_owned())
    }

    #[test]
    fn a_field_with_no_validator_allocates_nothing() {
        let mut validation = FieldValidation::new();
        let mut status = FieldStatus::new();
        assert!(!validation.check("x", ValidationTrigger::Blur, &mut status));
        assert_eq!(validation.poll(&mut status), ValidationPoll::default());
        assert!(validation.is_idle() && !validation.is_validating());
        assert_eq!(
            std::mem::size_of::<FieldValidation>(),
            std::mem::size_of::<usize>()
        );
    }

    #[test]
    fn edits_run_the_validators_only_after_a_blur_or_a_submit() {
        let mut validation = FieldValidation::new();
        validation.add_validator(Rc::new(short));
        let mut status = FieldStatus::new();
        assert!(!validation.check("ab", ValidationTrigger::Edit, &mut status));
        assert!(!status.is_invalid());
        assert!(validation.check("ab", ValidationTrigger::Blur, &mut status));
        assert_eq!(status.error(), Some("Too short"));
        assert!(validation.rejects());
        // The built-in result recorded before the next run clears the slot.
        status.set_validation(false, None);
        validation.check("abc", ValidationTrigger::Edit, &mut status);
        assert!(!status.is_invalid() && !validation.rejects());
    }

    #[test]
    fn a_built_in_error_wins_and_an_empty_text_is_not_validated() {
        let asked = Rc::new(Cell::new(0));
        let counted = asked.clone();
        let mut validation = FieldValidation::new();
        validation.add_validator(Rc::new(move |_: &str| {
            counted.set(counted.get() + 1);
            Some("Never".to_owned())
        }));
        let mut status = FieldStatus::new();
        status.set_validation(true, Some("Three digits".to_owned()));
        validation.check("ab", ValidationTrigger::Blur, &mut status);
        assert_eq!(status.error(), Some("Three digits"));
        status.set_validation(false, None);
        validation.check("", ValidationTrigger::Submit, &mut status);
        assert_eq!(asked.get(), 0);
        assert!(!status.is_invalid());
    }

    #[test]
    fn the_asynchronous_run_waits_for_its_delay_and_drops_a_stale_answer() {
        let clock = VirtualClock::new();
        let _time = clock.enter();
        let responders: Rc<RefCell<Vec<(String, ValidationResponder)>>> = Rc::default();
        let kept = responders.clone();
        let mut validation = FieldValidation::new();
        validation.set_async_validator(
            Duration::from_millis(300),
            Rc::new(move |text, responder| kept.borrow_mut().push((text, responder))),
        );
        let mut status = FieldStatus::new();
        validation.check("ana", ValidationTrigger::Blur, &mut status);
        assert!(validation.is_validating());
        let (text, first) = responders.borrow_mut().remove(0);
        assert_eq!(text, "ana");
        // An edit gives the first run up and waits for the delay.
        validation.check("anas", ValidationTrigger::Edit, &mut status);
        assert!(!first.is_current());
        first.respond(Some("Taken".to_owned()));
        assert_eq!(validation.stale_answers(), 1);
        assert!(responders.borrow().is_empty());
        clock.advance(Duration::from_millis(299));
        assert!(validation.poll(&mut status).waiting);
        assert!(responders.borrow().is_empty());
        clock.advance(Duration::from_millis(1));
        assert!(validation.poll(&mut status).changed);
        let (text, second) = responders.borrow_mut().remove(0);
        assert_eq!(text, "anas");
        second.respond(Some("Taken".to_owned()));
        assert!(validation.poll(&mut status).changed);
        assert_eq!(status.error(), Some("Taken"));
        assert!(!validation.is_validating() && validation.is_idle());
    }

    #[test]
    fn a_held_submit_goes_on_with_the_answer() {
        let responders: Rc<RefCell<Vec<ValidationResponder>>> = Rc::default();
        let kept = responders.clone();
        let mut validation = FieldValidation::new();
        validation.set_async_validator(
            Duration::ZERO,
            Rc::new(move |_, responder| kept.borrow_mut().push(responder)),
        );
        let mut status = FieldStatus::new();
        validation.check("ana", ValidationTrigger::Submit, &mut status);
        validation.hold_submit();
        assert!(validation.holds_submit());
        assert!(!validation.poll(&mut status).submit);
        let responder = responders.borrow_mut().pop();
        if let Some(responder) = responder {
            responder.respond(None);
        }
        let poll = validation.poll(&mut status);
        assert!(poll.submit && poll.changed);
        assert!(!status.is_invalid());
    }

    /// Steps of the audit: an asynchronous validator, Enter (the submit is
    /// held), then the focus leaves with the text unchanged. The run and the
    /// held submit are kept, and the submit goes on with the answer.
    #[test]
    fn a_blur_with_the_same_text_keeps_the_run_and_the_held_submit() {
        let responders: Rc<RefCell<Vec<ValidationResponder>>> = Rc::default();
        let kept = responders.clone();
        let mut validation = FieldValidation::new();
        validation.set_async_validator(
            Duration::from_millis(300),
            Rc::new(move |_, responder| kept.borrow_mut().push(responder)),
        );
        let mut status = FieldStatus::new();
        validation.check("ana", ValidationTrigger::Submit, &mut status);
        validation.hold_submit();
        assert!(validation.holds_submit());
        assert!(!validation.check("ana", ValidationTrigger::Blur, &mut status));
        assert!(validation.holds_submit(), "the blur keeps the held submit");
        assert_eq!(responders.borrow().len(), 1, "no second run");
        let responder = responders.borrow_mut().pop();
        assert!(
            responder
                .as_ref()
                .is_some_and(ValidationResponder::is_current),
            "the answer is still awaited"
        );
        if let Some(responder) = responder {
            responder.respond(None);
        }
        let poll = validation.poll(&mut status);
        assert!(poll.submit, "the held submit goes on");
        // A changed text still drops it.
        validation.check("anas", ValidationTrigger::Submit, &mut status);
        validation.hold_submit();
        validation.check("anass", ValidationTrigger::Edit, &mut status);
        assert!(!validation.holds_submit());
    }

    #[test]
    fn a_blur_sends_a_run_still_in_its_delay_at_once() {
        let clock = VirtualClock::new();
        let _time = clock.enter();
        let responders: Rc<RefCell<Vec<String>>> = Rc::default();
        let kept = responders.clone();
        let mut validation = FieldValidation::new();
        validation.set_async_validator(
            Duration::from_millis(300),
            Rc::new(move |text, _| kept.borrow_mut().push(text)),
        );
        let mut status = FieldStatus::new();
        validation.check("ana", ValidationTrigger::Blur, &mut status);
        validation.check("anas", ValidationTrigger::Edit, &mut status);
        assert_eq!(*responders.borrow(), ["ana"], "the edit waits");
        assert!(validation.check("anas", ValidationTrigger::Blur, &mut status));
        assert_eq!(*responders.borrow(), ["ana", "anas"], "sent at once");
        clock.advance(Duration::from_millis(300));
        validation.poll(&mut status);
        assert_eq!(responders.borrow().len(), 2, "not sent twice");
    }

    #[test]
    fn a_rejecting_answer_is_announced_once_per_message() {
        let _ = iron_engine_core::core::accessibility::take_announcements();
        let responders: Rc<RefCell<Vec<ValidationResponder>>> = Rc::default();
        let kept = responders.clone();
        let mut validation = FieldValidation::new();
        validation.set_async_validator(
            Duration::ZERO,
            Rc::new(move |_, responder| kept.borrow_mut().push(responder)),
        );
        let mut status = FieldStatus::new();
        let mut answer = |text: &str, error: Option<&str>, status: &mut FieldStatus| {
            status.set_validation(false, None);
            validation.check(text, ValidationTrigger::Blur, status);
            let responder = responders.borrow_mut().pop();
            if let Some(responder) = responder {
                responder.respond(error.map(str::to_owned));
            }
            validation.poll(status);
            iron_engine_core::core::accessibility::take_announcements()
                .into_iter()
                .map(|a| (a.text, a.live))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            answer("ana", Some("Taken"), &mut status),
            [("Taken".to_owned(), AccessibleLive::Polite)]
        );
        assert!(
            answer("anas", Some("Taken"), &mut status).is_empty(),
            "same"
        );
        assert_eq!(answer("x1", Some("Reserved"), &mut status).len(), 1);
        assert!(answer("free", None, &mut status).is_empty());
        assert_eq!(
            answer("ana", Some("Reserved"), &mut status).len(),
            1,
            "appears again after an accepted text"
        );
    }

    #[test]
    fn an_answer_after_the_field_is_gone_does_nothing() {
        let responders: Rc<RefCell<Vec<ValidationResponder>>> = Rc::default();
        let kept = responders.clone();
        let mut validation = FieldValidation::new();
        validation.set_async_validator(
            Duration::ZERO,
            Rc::new(move |_, responder| kept.borrow_mut().push(responder)),
        );
        let mut status = FieldStatus::new();
        validation.check("ana", ValidationTrigger::Blur, &mut status);
        drop(validation);
        let responder = responders.borrow_mut().pop();
        if let Some(responder) = responder {
            assert!(!responder.is_current());
            responder.respond(Some("Taken".to_owned()));
        }
    }
}
