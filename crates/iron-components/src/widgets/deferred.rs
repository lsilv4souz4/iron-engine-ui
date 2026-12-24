//! `Md3Deferred`, deferred mounting of a heavy block.
//!
//! Before entering the viewport the block is just a space of `placeholder_height`
//! dp, with no children in the layout. The factory runs **once**, when the rectangle of the
//! placeholder intersects the visible clip (`clip`) during a paint.
//!
//! Visibility: the same signal as the indicators and the skeleton
//! (`iron_engine_core::core::visibility::PaintVisibility`). With the host's waker
//! (`set_wakeup_notifier`), the paint that finds the block visible requests the
//! mounting frame and `tick` does not stay active; without a waker (tests),
//! the path below applies.
//!
//! No polling and no timer. Painting marks the wish; `tick` (called
//! by the host every frame) returns `true` exactly once to request the frame
//! in which mounting happens. That frame is the layout one: `prepare_layout`
//! mounts the child and returns `true` to measure again. Once mounted, the
//! widget delegates to the container and goes back to being retained and idle. A block that is
//! already in the viewport on the first frame mounts on the second.
//!
//! The block is its container's node, so it answers for the retained
//! contract with the container's marks before the mount too: a placeholder
//! nothing asked for (out of sight) is clean and idle, and the paint that
//! finds it in view marks its layout, so the next frame runs the layout pass
//! whose `prepare_layout` mounts it.
//!
//! Accessibility: the placeholder publishes no node; only the mounted child
//! appears in the semantic tree.
//!
//! First visit without a hitch: with [`Md3Deferred::with_staggered`], several
//! blocks visible in the same frame mount one per frame (the others request the
//! next frame), instead of adding their cost into a single frame.
//! [`Md3Deferred::background`] prepares the block's data on the conductor's
//! compute executor, starting at construction; the factory receives the
//! result on the UI thread (on `wasm32`, without threads, the work
//! runs at construction).
//!
//! What asks for the mount is a [`DeferTrigger`]; entering the viewport is
//! the default and several can be given (the first to fire mounts). A second
//! trigger, [`Md3Deferred::with_prefetch`], starts only the background job,
//! so the data is ready before the mount is asked for.
//!
//! While it waits the block can show a placeholder, a loading widget (only
//! when the job outlasts [`Md3Deferred::with_loading_delay`], and then for at
//! least [`Md3Deferred::with_min_loading`], so a fast job never flashes it)
//! and, for a job that can fail ([`Md3Deferred::try_background`]), an error
//! widget with a way to try again. [`Md3Deferred::state`] is a signal of the
//! [`DeferState`].
use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_engine_core::core::visibility::PaintVisibility;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::conductor::{current_main_handle, Clock, TaskHandle};
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::graph::{Scope, Signal};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

/// Default height of the placeholder, in dp.
pub const DEFAULT_PLACEHOLDER_HEIGHT: f32 = 120.0;

use iron_engine_runtime::conductor::{CancellationToken, TaskScope};

type Factory = Box<dyn FnOnce() -> Box<dyn Widget>>;
/// Queries the background job (`true`: wait for it): `None` while it
/// runs; `Some(Err(message))` if it failed (nothing to mount).
type Poll = Box<dyn FnMut(bool) -> Option<Result<Factory, String>>>;
/// Sends a job that can run again (see [`Md3Deferred::try_background`]).
type Restart = Rc<dyn Fn(Option<WakeSlot>, CancellationToken) -> Poll>;
type LoadingFn = Box<dyn Fn() -> Box<dyn Widget>>;
type ErrorFn = Box<dyn Fn(&str, DeferRetry) -> Box<dyn Widget>>;

/// A frame budget for [`Md3Deferred::with_frame_budget`] that leaves most of
/// a 60 Hz frame to the rest of the page.
pub const DEFAULT_FRAME_BUDGET: Duration = Duration::from_millis(4);
/// Default wait before the loading widget shows.
pub const DEFAULT_LOADING_DELAY: Duration = Duration::from_millis(150);
/// Default shortest time the loading widget stays once shown.
pub const DEFAULT_MIN_LOADING: Duration = Duration::from_millis(300);

/// What asks a deferred block to mount (or, with
/// [`Md3Deferred::with_prefetch`], to start its background job).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum DeferTrigger {
    /// The block enters the viewport (the default).
    Visible,
    /// The block comes within this many dp of the viewport.
    VisibleWithin(f32),
    /// The frame after the block is first painted, in view or not.
    Immediate,
    /// The first idle moment of the host after the block is first painted:
    /// no input and no animation. Without a host that tells its idle
    /// moments, the same as [`DeferTrigger::Immediate`].
    Idle,
    /// A press on the placeholder, or Enter or Space with the focus on it.
    Interaction,
    /// The pointer over the placeholder.
    Hover,
    /// This long after the block is first painted.
    After(Duration),
    /// The value turns `true` (see [`DeferTrigger::when`]).
    When(Prop<bool>),
}

impl DeferTrigger {
    /// Fires when `condition` is `true`: a signal, a computed or derived
    /// value, or a fixed `bool`.
    pub fn when(condition: impl Into<Prop<bool>>) -> Self {
        Self::When(condition.into())
    }
}

/// Where a deferred block is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum DeferState {
    /// Nothing asked for the mount yet.
    #[default]
    Waiting,
    /// The mount was asked for and the content is not there yet.
    Loading,
    /// The content is mounted.
    Ready,
    /// The background job failed.
    Failed,
}

/// Given to the error widget of [`Md3Deferred::with_error`]: runs the
/// background job again.
#[derive(Clone)]
pub struct DeferRetry {
    asked: Arc<AtomicBool>,
    wake: WakeSlot,
}

impl std::fmt::Debug for DeferRetry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeferRetry").finish_non_exhaustive()
    }
}

impl DeferRetry {
    /// Asks the block to run its job again; the block does it in its next
    /// frame.
    pub fn retry(&self) {
        self.asked.store(true, Ordering::SeqCst);
        self.wake.call();
    }
}

/// The triggers of one wish (the mount, or the prefetch) and what they wait for.
struct Watch {
    triggers: Vec<DeferTrigger>,
    /// One per [`DeferTrigger::When`], in order, with its last value.
    binds: Vec<(Bind<bool>, bool)>,
    /// Clock reading of the first paint.
    since: Option<Duration>,
    /// The host's idle count at the first paint ([`DeferTrigger::Idle`]).
    idle_at: Option<u64>,
    /// Timers of [`DeferTrigger::After`]: they wake the host at the deadline.
    timers: Vec<TaskHandle>,
    painted: Cell<bool>,
    fired: Cell<bool>,
}

impl Watch {
    fn new(triggers: Vec<DeferTrigger>) -> Self {
        let binds = triggers
            .iter()
            .filter_map(|t| match t {
                DeferTrigger::When(prop) => {
                    let now = prop.get_untracked().unwrap_or(false);
                    Some((Bind::new(prop.clone()), now))
                }
                _ => None,
            })
            .collect();
        Self {
            triggers,
            binds,
            since: None,
            idle_at: None,
            timers: Vec::new(),
            painted: Cell::new(false),
            fired: Cell::new(false),
        }
    }

    fn has(&self, wanted: impl Fn(&DeferTrigger) -> bool) -> bool {
        self.triggers.iter().any(wanted)
    }

    /// Some trigger can only be seen from `tick`.
    fn needs_tick(&self) -> bool {
        !self.fired.get()
            && self.has(|t| {
                matches!(
                    t,
                    DeferTrigger::Immediate
                        | DeferTrigger::Idle
                        | DeferTrigger::After(_)
                        | DeferTrigger::When(_)
                )
            })
    }

    /// Painting at `rect` inside `clip`: `true` when
    /// [`DeferTrigger::VisibleWithin`] fires.
    fn near(&self, rect: LayoutRect, clip: LayoutRect) -> bool {
        self.triggers.iter().any(|t| match t {
            DeferTrigger::VisibleWithin(margin) if margin.is_finite() => {
                let reach = clip.inset(-margin.max(0.0), -margin.max(0.0));
                let seen = rect.intersect(reach);
                seen.width > 0.0 && seen.height > 0.0
            }
            _ => false,
        })
    }

    fn on_event(&self, event: &DomEvent) -> bool {
        // `Click` alone is how assistive technology and the MCP activate it.
        let press = matches!(
            event.kind,
            DomEventKind::PointerDown { .. } | DomEventKind::Click
        ) || iron_controls::widget_kit::expressive_support::is_activation_key(event);
        let over = matches!(
            event.kind,
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. }
        );
        self.triggers.iter().any(|t| match t {
            DeferTrigger::Interaction => press,
            DeferTrigger::Hover => over,
            _ => false,
        })
    }

    /// The triggers `tick` sees, at clock reading `now`; arms the timers on
    /// the first call after a paint.
    fn on_tick(&mut self, now: Duration, wake: &WakeSlot) -> bool {
        let mut fire = false;
        for (bind, value) in &mut self.binds {
            bind.apply(value);
            fire |= *value;
        }
        if self.painted.get() {
            let since = match self.since {
                Some(since) => since,
                None => {
                    self.since = Some(now);
                    for t in &self.triggers {
                        if let DeferTrigger::After(delay) = t {
                            if let Some(timer) = wake.arm(*delay) {
                                self.timers.push(timer);
                            }
                        }
                    }
                    now
                }
            };
            if self.has(|t| matches!(t, DeferTrigger::Idle)) {
                use iron_engine_core::core::idle;
                match self.idle_at {
                    Some(at) => fire |= idle::idle_count() != at,
                    None => {
                        self.idle_at = Some(idle::idle_count());
                        match wake.waker().filter(|_| idle::is_reported()) {
                            Some(waker) => idle::wake_when_idle(waker),
                            // Nobody will tell: go on now.
                            None => fire = true,
                        }
                    }
                }
            }
            fire |= self.triggers.iter().any(|t| match t {
                DeferTrigger::Immediate => true,
                DeferTrigger::After(delay) => now >= since.saturating_add(*delay),
                _ => false,
            });
        }
        fire
    }

    fn set_wake(&self, wake: &Arc<dyn Fn() + Send + Sync>) {
        for (bind, _) in &self.binds {
            bind.set_wake(wake.clone());
        }
    }
}
/// What the block shares with the end of its background job.
#[derive(Default)]
struct JobSignal {
    /// The host's waker.
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Painting asked for the mount: the end of the job wakes the host.
    /// A block nobody asked for (out of sight) wakes nobody: its frame
    /// would repaint the page for nothing.
    owed: AtomicBool,
    /// The job's reply is resolved (its end has run).
    done: AtomicBool,
}

type WakeSlot = Arc<JobSignal>;

impl JobSignal {
    /// The host's wake, if there is one.
    fn waker(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        self.wake.lock().ok().and_then(|slot| slot.clone())
    }

    /// Wakes the host, if there is one.
    fn call(&self) {
        if let Some(waker) = self.waker() {
            waker();
        }
    }

    /// A conductor timer that wakes the host after `delay`; `None` without a
    /// host (then `tick` polls the clock).
    fn arm(self: &Arc<Self>, delay: Duration) -> Option<TaskHandle> {
        let slot = self.clone();
        self.wake.lock().ok()?.as_ref()?;
        current_main_handle()?
            .run_after(delay, move |_| slot.call())
            .ok()
    }

    /// The end of a hosted job: resolved, and the host woken when painting
    /// asked for the block.
    fn job_ended(&self) {
        self.done.store(true, Ordering::SeqCst);
        if self.owed.load(Ordering::SeqCst) {
            self.call();
        }
    }
}

/// Sends the background job (`Some`: to the executor, waking the host at the end;
/// `None`: runs on the UI thread when queried).
type Start = Box<dyn FnOnce(Option<WakeSlot>, CancellationToken) -> Poll>;

/// Where the content comes from.
enum Source {
    Factory(Factory),
    /// Background job not yet sent.
    Start(Start),
    Background(Poll),
}

iron_thread_store::thread_store! {
    /// The layout run of the last staggered mount on this thread.
    static LAST_STAGGERED: Cell<Option<u64>> = const { Cell::new(None) };
    /// Time the staggered mounts of that layout run took.
    static STAGGERED_SPENT: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// Longest wait for a background job when there is no host to wake.
const BACKGROUND_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Container that mounts the child on demand, using the deferred factory.
pub struct Md3Deferred {
    /// A single container that receives the child when it is mounted.
    content: Box<dyn Widget>,
    factory: Option<Source>,
    placeholder_height: f32,
    wanted: Cell<bool>,
    /// Single visibility signal, pessimistic: only painting
    /// inside the clip turns it on.
    visibility: PaintVisibility,
    mounted: bool,
    /// One block per frame (see [`Md3Deferred::with_staggered`]).
    staggered: bool,
    /// Takes the room of its parent (see [`Md3Deferred::with_fill`]).
    fill: bool,
    /// The name of the button a block waiting for a press is.
    label: Option<String>,
    /// Staggered blocks go on mounting in the same frame while their mounts
    /// took less than this (see [`Md3Deferred::with_frame_budget`]).
    frame_budget: Option<Duration>,
    /// Mounting was deferred by another block or by the background job.
    waiting: bool,
    /// The last mount attempt found the hosted background job still
    /// running; its end wakes the host (see [`JobSignal`]).
    job_running: bool,
    wake: WakeSlot,
    /// Owner of the background job: a block dropped before its job ran
    /// (the page was left) skips it.
    scope: TaskScope,
    /// What asks for the mount.
    mount_watch: Watch,
    /// What starts the background job ahead of the mount; `None`: the job is
    /// sent when the host installs the waker.
    prefetch: Option<Watch>,
    /// A host installed its waker.
    hosted: bool,
    /// Sends the job again (a job that can fail).
    restart: Option<Restart>,
    /// The error widget asked for another try.
    retry: Arc<AtomicBool>,
    loading: Option<LoadingFn>,
    on_error: Option<ErrorFn>,
    /// Message of a failed job not yet shown.
    failure: Option<String>,
    loading_delay: Duration,
    min_loading: Duration,
    /// Clock reading when the mount was asked for.
    asked_at: Cell<Option<Duration>>,
    /// Clock reading when the loading widget was shown.
    loading_since: Option<Duration>,
    /// The mount waits for this reading (the loading widget's shortest stay).
    hold_until: Option<Duration>,
    /// Timers of the loading delay and of the hold.
    timers: Vec<TaskHandle>,
    /// The loading widget already had its shortest stay.
    held: bool,
    state: Signal<DeferState>,
    /// Owns the state signal: it goes with the block.
    _graph: Scope,
    /// What the inspector and the MCP server read about this block.
    #[cfg(feature = "inspector")]
    stats: iron_engine_core::core::defer_stats::Entry,
    strings: &'static UiStrings,
}

impl std::fmt::Debug for Md3Deferred {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Deferred")
            .field("mounted", &self.mounted)
            .field("placeholder_height", &self.placeholder_height)
            .finish_non_exhaustive()
    }
}

impl Md3Deferred {
    /// `factory` creates the content; it is called at most once.
    pub fn new(factory: impl FnOnce() -> Box<dyn Widget> + 'static) -> Self {
        Self::from_source(Source::Factory(Box::new(factory)))
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn from_source(source: Source) -> Self {
        let placeholder_height = DEFAULT_PLACEHOLDER_HEIGHT;
        let graph = Scope::new();
        let mut body = FlexContainer::col();
        body.style.height = CssValue::Dp(placeholder_height);
        body.style.flex_shrink = 0.0;
        #[cfg(feature = "inspector")]
        let stats =
            iron_engine_core::core::defer_stats::Entry::new(body.id(), Clock::current().now());
        Self {
            #[cfg(feature = "inspector")]
            stats,
            content: Box::new(body),
            factory: Some(source),
            placeholder_height,
            wanted: Cell::new(false),
            visibility: PaintVisibility::pessimistic(),
            mounted: false,
            staggered: false,
            fill: false,
            label: None,
            frame_budget: None,
            waiting: false,
            job_running: false,
            wake: Arc::default(),
            scope: TaskScope::new(),
            mount_watch: Watch::new(vec![DeferTrigger::Visible]),
            prefetch: None,
            hosted: false,
            restart: None,
            retry: Arc::default(),
            loading: None,
            on_error: None,
            failure: None,
            loading_delay: DEFAULT_LOADING_DELAY,
            min_loading: DEFAULT_MIN_LOADING,
            asked_at: Cell::new(None),
            loading_since: None,
            hold_until: None,
            timers: Vec::new(),
            held: false,
            state: graph.run(|| Signal::new(DeferState::Waiting)),
            _graph: graph,
            strings: UiStrings::of(Locale::default()),
        }
    }

    /// Like [`Md3Deferred::background`] for a job that can fail and run
    /// again: an `Err` (or a panic) leaves the block [`DeferState::Failed`]
    /// and shows the widget of [`Md3Deferred::with_error`], whose
    /// [`DeferRetry`] runs `job` again. `factory` runs once, with the first
    /// `Ok`.
    pub fn try_background<T, E>(
        job: impl Fn() -> Result<T, E> + Send + Sync + 'static,
        factory: impl FnOnce(T) -> Box<dyn Widget> + 'static,
    ) -> Self
    where
        T: Send + 'static,
        E: std::fmt::Display,
    {
        let job = Arc::new(move || job().map_err(|e| e.to_string()));
        let factory = Rc::new(RefCell::new(Some(factory)));
        let restart: Restart = Rc::new(move |hosted: Option<WakeSlot>, token| {
            let factory = factory.clone();
            let build = move |answer: Result<T, String>| -> Result<Factory, String> {
                let value = answer?;
                let factory = factory.borrow_mut().take().ok_or_else(String::new)?;
                Ok(Box::new(move || factory(value)) as Factory)
            };
            let reply = hosted.map(|wake| {
                let worker = job.clone();
                iron_engine_runtime::conductor::spawn_with_token(
                    iron_engine_runtime::conductor::Traits::compute(),
                    token,
                    move || worker(),
                    move || wake.job_ended(),
                )
            });
            match reply {
                Some(Ok(reply)) => {
                    let mut reply = Some(reply);
                    Box::new(move |wait| {
                        let answer = if wait {
                            reply.take()?.recv_timeout(BACKGROUND_WAIT)
                        } else {
                            let answer = reply.as_ref()?.try_take()?;
                            reply = None;
                            answer
                        };
                        Some(build(answer.unwrap_or_else(|_| Err(String::new()))))
                    }) as Poll
                }
                // No host, or refused: the job runs on this thread.
                _ => {
                    let job = job.clone();
                    Box::new(move |_| Some(build(job()))) as Poll
                }
            }
        });
        let first = restart.clone();
        let mut block = Self::from_source(Source::Start(Box::new(move |wake, token| {
            first(wake, token)
        })));
        block.restart = Some(restart);
        block
    }

    /// What asks for the mount, instead of entering the viewport.
    pub fn with_trigger(self, trigger: DeferTrigger) -> Self {
        self.with_triggers([trigger])
    }

    /// Several triggers: the first to fire mounts the block. An empty list
    /// keeps the current ones.
    pub fn with_triggers(mut self, triggers: impl IntoIterator<Item = DeferTrigger>) -> Self {
        let triggers: Vec<DeferTrigger> = triggers.into_iter().collect();
        if !triggers.is_empty() {
            self.mount_watch = Watch::new(triggers);
        }
        self
    }

    /// Starts the background job when `trigger` fires, ahead of the mount,
    /// instead of when the host takes the block. The mount's own trigger
    /// starts a job that has not started yet.
    pub fn with_prefetch(mut self, trigger: DeferTrigger) -> Self {
        self.prefetch = Some(Watch::new(vec![trigger]));
        self
    }

    /// Shown until the mount is asked for, instead of the empty space; the
    /// block is then as tall as `placeholder`.
    pub fn with_placeholder(mut self, placeholder: impl Widget + 'static) -> Self {
        if !self.mounted {
            self.show(Some(Box::new(placeholder)));
        }
        self
    }

    /// Shown while the background job runs, once it has outlasted
    /// [`with_loading_delay`](Self::with_loading_delay). Built each time it
    /// shows.
    pub fn with_loading(mut self, loading: impl Fn() -> Box<dyn Widget> + 'static) -> Self {
        self.loading = Some(Box::new(loading));
        self
    }

    /// Shown when the job of [`try_background`](Self::try_background) fails,
    /// with its message and a [`DeferRetry`]. Without it a failed block stays
    /// empty.
    pub fn with_error(
        mut self,
        error: impl Fn(&str, DeferRetry) -> Box<dyn Widget> + 'static,
    ) -> Self {
        self.on_error = Some(Box::new(error));
        self
    }

    /// How long the job runs before the loading widget shows (default
    /// [`DEFAULT_LOADING_DELAY`]): a faster job never shows it.
    pub fn with_loading_delay(mut self, delay: Duration) -> Self {
        self.loading_delay = delay;
        self
    }

    /// The shortest time the loading widget stays once shown (default
    /// [`DEFAULT_MIN_LOADING`]), so it never flashes.
    pub fn with_min_loading(mut self, least: Duration) -> Self {
        self.min_loading = least;
        self
    }

    /// The block takes the width and the free height of its parent, before
    /// and after the mount: for a block that stands for a whole screen or
    /// panel. Default `false`: as tall as its placeholder, then as its
    /// content.
    pub fn with_fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        let (mounted, height) = (self.mounted, self.placeholder_height);
        if let Some(body) = self.body_mut() {
            body.style.width = if fill {
                CssValue::Percent(100.0)
            } else {
                CssValue::Auto
            };
            body.style.flex_grow = if fill { 1.0 } else { 0.0 };
            if fill || mounted || !body.children.is_empty() {
                body.style.height = CssValue::Auto;
            } else {
                body.style.height = CssValue::Dp(height);
            }
            body.mark_dirty(Dirty::LAYOUT);
        }
        self
    }

    /// What the block is called while it waits for a press
    /// ([`DeferTrigger::Interaction`]): the name of its button for assistive
    /// technology and automation. Without it, a general "show hidden items"
    /// in the language of the app.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Where the block is, as a signal. It lives as long as the block.
    pub fn state(&self) -> Signal<DeferState> {
        self.state
    }

    fn set_state(&self, state: DeferState) {
        if self.state.get_untracked() != state {
            self.state.set(state);
            #[cfg(feature = "inspector")]
            {
                use iron_engine_core::core::defer_stats::DeferPhase;
                let phase = match state {
                    DeferState::Waiting => DeferPhase::Waiting,
                    DeferState::Loading => DeferPhase::Loading,
                    DeferState::Ready => DeferPhase::Ready,
                    DeferState::Failed => DeferPhase::Failed,
                };
                self.stats.set(phase, Clock::current().now());
            }
        }
    }

    /// Replaces what the unmounted block shows: `None` is the empty space
    /// of `placeholder_height`.
    fn show(&mut self, child: Option<Box<dyn Widget>>) {
        let (height, fill) = (self.placeholder_height, self.fill);
        if let Some(body) = self.body_mut() {
            body.children.clear();
            match child {
                Some(child) => {
                    body.style.height = CssValue::Auto;
                    body.children.push(child);
                }
                None if fill => body.style.height = CssValue::Auto,
                None => body.style.height = CssValue::Dp(height),
            }
            body.mark_dirty(Dirty::LAYOUT);
        }
    }

    /// The failed job's widget is on screen: only another try moves the
    /// block, no trigger asks for the mount again.
    fn failed(&self) -> bool {
        !self.mounted && self.state.get_untracked() == DeferState::Failed
    }

    /// The loading widget is on screen.
    fn loading_shown(&self) -> bool {
        self.loading_since.is_some() && !self.mounted
    }

    /// A trigger asked for the mount, from `tick` or an event.
    fn fire_mount(&mut self) {
        self.mount_watch.fired.set(true);
        if self.ask_mount() {
            self.content.mark_dirty(Dirty::LAYOUT);
        }
    }

    /// What only the clock can tell: the loading widget's turn to show, and
    /// the end of its shortest stay.
    fn see_clock(&mut self, now: Duration) {
        if self.job_running && self.loading.is_some() && self.loading_since.is_none() {
            let due = self
                .asked_at
                .get()
                .is_some_and(|asked| now >= asked.saturating_add(self.loading_delay));
            if due {
                let widget = self.loading.as_ref().map(|build| build());
                self.show(widget);
                self.loading_since = Some(now);
            }
        }
        if self.hold_until.is_some_and(|until| now >= until) {
            self.hold_until = None;
            self.content.mark_dirty(Dirty::LAYOUT);
        }
    }

    /// The error widget asked for another try: the job is sent again.
    fn see_retry(&mut self) -> bool {
        if !self.retry.swap(false, Ordering::SeqCst) || self.mounted {
            return false;
        }
        let Some(restart) = self.restart.clone() else {
            return false;
        };
        self.wake.done.store(false, Ordering::SeqCst);
        self.factory = Some(Source::Start(Box::new(move |wake, token| {
            restart(wake, token)
        })));
        self.failure = None;
        self.loading_since = None;
        self.hold_until = None;
        self.held = false;
        self.timers.clear();
        self.asked_at.set(None);
        self.wanted.set(false);
        #[cfg(feature = "inspector")]
        self.stats.retried();
        self.show(None);
        self.start(self.hosted);
        self.fire_mount();
        true
    }

    /// The failed job's widget takes the block's place.
    fn show_failure(&mut self, message: &str) {
        let retry = DeferRetry {
            asked: self.retry.clone(),
            wake: self.wake.clone(),
        };
        let widget = self.on_error.as_ref().map(|build| build(message, retry));
        self.show(widget);
        self.wanted.set(false);
        self.loading_since = None;
        self.set_state(DeferState::Failed);
        #[cfg(feature = "inspector")]
        self.stats.failed();
    }

    /// `job` prepares the data off the UI thread (conductor's
    /// compute executor, sent when the host installs the
    /// waker, before the first frame); `factory` builds the content with
    /// the result when the block becomes visible. Without a host (tests, headless
    /// use) or if the executor refuses the job, it runs on the UI
    /// thread, at mount time; if the job panics, the block stays
    /// empty.
    pub fn background<T: Send + 'static>(
        job: impl FnOnce() -> T + Send + 'static,
        factory: impl FnOnce(T) -> Box<dyn Widget> + 'static,
    ) -> Self {
        let start: Start = Box::new(move |hosted: Option<WakeSlot>, token| {
            let mut factory = Some(factory);
            let job = Arc::new(Mutex::new(Some(job)));
            let reply = hosted.map(|wake| {
                let worker = job.clone();
                iron_engine_runtime::conductor::spawn_with_token(
                    iron_engine_runtime::conductor::Traits::compute(),
                    token,
                    move || {
                        let job = worker.lock().ok().and_then(|mut slot| slot.take());
                        job.map(|job| job())
                    },
                    // The reply is resolved before `then` runs (in every
                    // case, a panic too): wake the host so the frame that
                    // mounts the block comes even without other activity,
                    // but only for a block painting asked for. A block that
                    // asks later finds the reply already resolved.
                    move || {
                        wake.done.store(true, Ordering::SeqCst);
                        if !wake.owed.load(Ordering::SeqCst) {
                            return;
                        }
                        let waker = wake.wake.lock().ok().and_then(|slot| slot.clone());
                        if let Some(waker) = waker {
                            waker();
                        }
                    },
                )
            });
            match reply {
                Some(Ok(reply)) => {
                    let mut reply = Some(reply);
                    Box::new(move |wait| {
                        let answer = if wait {
                            reply.take()?.recv_timeout(BACKGROUND_WAIT)
                        } else {
                            let answer = reply.as_ref()?.try_take()?;
                            reply = None;
                            answer
                        };
                        let factory = factory.take()?;
                        Some(match answer {
                            Ok(Some(value)) => Ok(Box::new(move || factory(value)) as Factory),
                            _ => Err(String::new()),
                        })
                    }) as Poll
                }
                // No host, or refused: the job runs on this thread.
                _ => Box::new(move |_| {
                    let job = job.lock().ok().and_then(|mut slot| slot.take());
                    let factory = factory.take()?;
                    Some(
                        job.map(|job| {
                            let value = job();
                            Box::new(move || factory(value)) as Factory
                        })
                        .ok_or_else(String::new),
                    )
                }),
            }
        });
        Self::from_source(Source::Start(start))
    }

    /// Sends the background job (once): to the executor when hosted.
    fn start(&mut self, hosted: bool) {
        if !matches!(self.factory, Some(Source::Start(_))) {
            return;
        }
        if let Some(Source::Start(start)) = self.factory.take() {
            let wake = hosted.then(|| self.wake.clone());
            self.factory = Some(Source::Background(start(wake, self.scope.token())));
        }
    }

    /// Staggered, with a time budget per frame: blocks go on mounting in the
    /// same frame while the mounts before them took less than `budget`
    /// ([`DEFAULT_FRAME_BUDGET`] is a good value), so several small blocks
    /// share a frame. The block that crosses the limit still finishes: one
    /// block more expensive than the budget takes its whole frame.
    pub fn with_frame_budget(mut self, budget: Duration) -> Self {
        self.staggered = true;
        self.frame_budget = Some(budget);
        self
    }

    /// Staggered blocks mount at most one per frame (the first to
    /// ask); the rest wait for the next frame. Default `false`: every
    /// visible block mounts in the frame in which it appears.
    pub fn with_staggered(mut self, staggered: bool) -> Self {
        self.staggered = staggered;
        self
    }

    /// The background job (from [`Md3Deferred::background`]) has finished, or
    /// there is no background job.
    pub fn is_ready(&mut self) -> bool {
        self.poll_ready(false)
    }

    /// Like [`Md3Deferred::is_ready`]; `wait` blocks until the job ends.
    fn poll_ready(&mut self, wait: bool) -> bool {
        if wait {
            // Never hosted: the job runs here, now.
            self.start(false);
        }
        match &mut self.factory {
            Some(Source::Start(_)) => false,
            Some(Source::Background(poll)) => match poll(wait) {
                None => false,
                Some(result) => {
                    self.factory = Some(Source::Factory(match result {
                        Ok(factory) => factory,
                        Err(message) => {
                            // Failed job: nothing to mount, the block stays
                            // empty unless an error widget takes its place.
                            self.failure = Some(message);
                            Box::new(|| Box::new(FlexContainer::col()) as Box<dyn Widget>)
                        }
                    }));
                    true
                }
            },
            _ => true,
        }
    }

    /// Height of the space reserved while the block has not been mounted, in dp.
    pub fn with_placeholder_height(mut self, px: f32) -> Self {
        if px.is_finite() && px >= 0.0 {
            self.placeholder_height = px;
            if !self.mounted && !self.fill {
                if let Some(body) = self.body_mut() {
                    body.style.height = CssValue::Dp(px);
                    body.mark_dirty(Dirty::LAYOUT);
                }
            }
        }
        self
    }

    /// `true` after the factory has run (once, forever).
    pub fn is_mounted(&self) -> bool {
        self.mounted
    }

    fn body_mut(&mut self) -> Option<&mut FlexContainer> {
        self.content.as_any_mut().downcast_mut::<FlexContainer>()
    }

    /// Mounts if it can now; `false` when mounting is left for another
    /// frame (background job running, or another staggered block already
    /// mounted in this pass).
    fn try_mount(&mut self) -> bool {
        // Without a host wakeup (headless, tests) nothing would ask for the
        // later frame: wait for the job and mount now.
        let hosted = self.visibility.has_wakeup();
        if hosted {
            // A job a prefetch trigger was to start has to run now.
            self.start(true);
        }
        if !self.poll_ready(!hosted) {
            self.job_running = true;
            if self.loading.is_some() && self.loading_since.is_none() && self.timers.is_empty() {
                // The host sleeps through the delay; the timer's wake makes
                // `tick` look at the clock.
                if let Some(timer) = self.wake.arm(self.loading_delay) {
                    self.timers.push(timer);
                }
            }
            return false;
        }
        self.job_running = false;
        if let Some(shown) = self.loading_since {
            let until = shown.saturating_add(self.min_loading);
            let now = Clock::current().now();
            if self.hold_until.is_none() && now < until && !self.held {
                self.held = true;
                self.hold_until = Some(until);
                if let Some(timer) = self.wake.arm(until.saturating_sub(now)) {
                    self.timers.push(timer);
                }
            }
            if self.hold_until.is_some() {
                return false;
            }
        }
        if self.on_error.is_some() {
            if let Some(message) = self.failure.take() {
                self.show_failure(&message);
                return true;
            }
        }
        if self.staggered && hosted {
            // One staggered mount per layout run (per frame). A
            // 1 ms wall-clock gap stood for "another frame": a layout run
            // longer than that (a loaded machine, a long page, the passes of
            // the fixed point) mounted several blocks in one frame.
            let run = iron_engine_core::core::widget::layout_run();
            let free = LAST_STAGGERED.with(|last| last.get() != Some(run));
            // With a budget, the frame takes another block while the mounts
            // before it left time.
            let within = self
                .frame_budget
                .is_some_and(|budget| STAGGERED_SPENT.with(Cell::get) < budget);
            if !free && !within {
                return false;
            }
        }
        let started = Clock::current().now();
        self.mount();
        if self.staggered {
            let run = iron_engine_core::core::widget::layout_run();
            let took = Clock::current().now().saturating_sub(started);
            let before = if LAST_STAGGERED.with(Cell::get) == Some(run) {
                STAGGERED_SPENT.with(Cell::get)
            } else {
                Duration::ZERO
            };
            STAGGERED_SPENT.with(|spent| spent.set(before.saturating_add(took)));
            LAST_STAGGERED.with(|last| last.set(Some(run)));
        }
        true
    }

    /// Painting asked for the mount and it has not happened yet.
    fn mount_owed(&self) -> bool {
        !self.mounted && self.wanted.get()
    }

    /// Painting asks for the mount (once); `true` the first time.
    fn ask_mount(&self) -> bool {
        self.wake.owed.store(true, Ordering::SeqCst);
        let first = !self.wanted.replace(true);
        if first {
            self.asked_at.set(Some(Clock::current().now()));
            self.set_state(DeferState::Loading);
        }
        first
    }

    /// A mount is owed that a layout pass can make now. Not while the hosted
    /// background job runs: `job_running` is UI-thread state, cleared
    /// by `tick` once the job's end is seen, so the answers of
    /// `layout_clean` and `tick_idle` never change under a container's
    /// record from another thread.
    fn mount_due(&self) -> bool {
        self.mount_owed() && !self.job_running && self.hold_until.is_none()
    }

    /// `tick` has something to look at that asks for no frame by itself: a
    /// trigger, the clock of the loading widget, another try.
    fn watching(&self) -> bool {
        !self.mounted
            && (self.mount_watch.needs_tick()
                || self.prefetch.as_ref().is_some_and(Watch::needs_tick)
                || self.hold_until.is_some()
                || self.failed())
    }

    /// On the UI thread, the job's end becomes a layout mark (the pass
    /// that mounts the block).
    fn see_job_end(&mut self) {
        if self.job_running && self.wake.done.load(Ordering::SeqCst) {
            self.job_running = false;
            // The pass this mark asks for mounts the block (or, staggered,
            // waits again for its turn): no extra frame.
            self.waiting = false;
            self.content.mark_dirty(Dirty::LAYOUT);
        }
    }

    /// A mount is owed that only a later frame can make: deferred by another
    /// staggered block, or with no host wake to ask for it. Not while the
    /// background job runs: its end wakes the host (the block asked
    /// for a frame and a layout pass every frame until then).
    fn tick_pending(&self) -> bool {
        self.mount_due() && (self.waiting || !self.visibility.has_wakeup())
    }

    fn mount(&mut self) {
        self.mounted = true;
        self.timers.clear();
        self.mount_watch.timers.clear();
        self.prefetch = None;
        let failed = self.failure.take().is_some();
        self.set_state(if failed {
            DeferState::Failed
        } else {
            DeferState::Ready
        });
        let Some(Source::Factory(factory)) = self.factory.take() else {
            return;
        };
        #[cfg(feature = "inspector")]
        let started = Clock::current().now();
        let child = factory();
        #[cfg(feature = "inspector")]
        if failed {
            self.stats.failed();
        } else {
            self.stats
                .mounted(self.asked_at.get(), started, Clock::current().now());
        }
        // The focus on the placeholder (a keyboard activation) follows to
        // the content.
        let focused = iron_engine_core::core::interaction::focused_widget_now() == Some(self.id());
        let target = focused.then(|| first_focusable(child.as_ref())).flatten();
        if let Some(body) = self.body_mut() {
            // The placeholder or the loading widget gives its place.
            body.children.clear();
            body.style.height = CssValue::Auto;
            body.add_child_box(child);
            body.mark_dirty(Dirty::LAYOUT);
        }
        if let Some(target) = target {
            iron_engine_core::core::interaction::request_focus_after_layout(target);
        }
    }

    /// The placeholder waits for a press or a key.
    fn takes_interaction(&self) -> bool {
        // Not after a failure either: then the way on is "try again".
        !self.mounted
            && !self.wanted.get()
            && !self.failed()
            && self
                .mount_watch
                .has(|t| matches!(t, DeferTrigger::Interaction))
    }
}

/// The first widget of `root`'s subtree that takes the focus.
fn first_focusable(root: &dyn Widget) -> Option<WidgetId> {
    if root.is_focusable() {
        return Some(root.id());
    }
    root.children()
        .iter()
        .find_map(|child| first_focusable(child.as_ref()))
}

impl Widget for Md3Deferred {
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.content.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.content.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.content.cursor_at(point, rect)
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.strings = ctx.strings();
        self.content.laid_out(engine, ctx)
    }

    fn handle_event(&mut self, event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        if self.mounted || self.failed() {
            return EventResponse::Ignored;
        }
        if self.prefetch.as_ref().is_some_and(|w| w.on_event(event)) {
            self.prefetch = None;
            self.start(self.hosted);
        }
        if !self.wanted.get() && self.mount_watch.on_event(event) {
            self.fire_mount();
            self.wake.call();
            // The activation of the block's button was served; a press goes
            // on to whoever else listens, as before.
            if matches!(event.kind, DomEventKind::Click) {
                return EventResponse::Handled;
            }
        }
        EventResponse::Ignored
    }

    fn is_focusable(&self) -> bool {
        self.takes_interaction()
    }

    /// While the loading widget shows, the block is a busy status region.
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        // A block that waits for a press is a button: the keyboard reaches
        // it, so assistive technology must be able to name and press it.
        if self.takes_interaction() {
            let label = self
                .label
                .as_deref()
                .unwrap_or(self.strings.show_hidden_items);
            return Some(
                AccessibleNode::new(self.id(), AccessibilityRole::Button, rect)
                    .with_label(label)
                    .with_focusable(true),
            );
        }
        self.loading_shown().then(|| {
            AccessibleNode::new(self.id(), AccessibilityRole::Status, rect)
                .with_label(self.strings.loading)
                .with_busy(true)
        })
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut slot) = self.wake.wake.lock() {
            *slot = Some(wake.clone());
        }
        self.hosted = true;
        self.mount_watch.set_wake(&wake);
        match &self.prefetch {
            Some(watch) => watch.set_wake(&wake),
            None => self.start(true),
        }
        self.visibility.set_wakeup(wake.clone());
        self.content.set_wakeup_notifier(wake);
    }

    // Transparent wrapper: `layout` returns the content's node and `id` is
    // the content's id, so the children are the content's own children (the
    // paint, hit and box walks index the layout node's children). Exposing
    // the content itself here paired each widget with its first child's node.
    fn children(&self) -> &[Box<dyn Widget>] {
        self.content.children()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.content.children_mut()
    }

    // A theme scope wrapped here keeps its theme.
    fn scoped_theme(&self, inherited: &ThemeManager) -> Option<std::rc::Rc<ThemeManager>> {
        self.content.scoped_theme(inherited)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.mounted && !self.failed() {
            let watch = &self.mount_watch;
            let plain = watch.has(|t| matches!(t, DeferTrigger::Visible));
            // The plain trigger keeps the visibility signal's own wake; the
            // others wake the host themselves.
            let seen = (plain && self.visibility.note(rect, clip)) || watch.near(rect, clip);
            if seen && self.ask_mount() {
                watch.fired.set(true);
                // An unmounted block that nothing asked for is clean, so
                // the paint that asks marks the layout: the next frame lays the
                // tree out and `prepare_layout` mounts it.
                self.content.mark_dirty(Dirty::LAYOUT);
                if !plain {
                    self.wake.call();
                }
            }
            // The triggers `tick` sees start counting at the first paint.
            let mut first = !watch.painted.replace(true) && watch.needs_tick();
            if let Some(ahead) = &self.prefetch {
                let fresh = !ahead.painted.replace(true);
                let inside = rect.intersect(clip);
                let near = ahead.has(|t| matches!(t, DeferTrigger::Visible))
                    && inside.width > 0.0
                    && inside.height > 0.0;
                if !ahead.fired.get() && (near || ahead.near(rect, clip)) {
                    // `tick` sends the job (painting cannot).
                    ahead.fired.set(true);
                    first = true;
                }
                first |= fresh && ahead.needs_tick();
            }
            if first {
                self.wake.call();
            }
        }
        self.content.render(rect, clip, theme, out);
    }

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut again = false;
        if !self.mounted && self.wanted.get() {
            if self.try_mount() {
                self.waiting = false;
                again = true;
            } else {
                // Another frame mounts it: `tick` asks for it.
                self.waiting = true;
            }
        }
        again | self.content.prepare_layout(boxes)
    }

    fn tick(&mut self, dt: f32) -> bool {
        // A mount request not yet served asks for a frame, but only without
        // a host waker: with one, the painting itself already asked for the frame
        // of the mount and `tick` does not need to stay active (no extra frame).
        // A deferred mount (staggered block or background job) asks for the
        // next frame until it happens.
        self.see_job_end();
        let mut frame = false;
        if !self.mounted {
            let now = Clock::current().now();
            self.see_clock(now);
            frame |= self.see_retry();
            let wake = self.wake.clone();
            let ahead = self
                .prefetch
                .as_mut()
                .is_some_and(|watch| watch.fired.get() || watch.on_tick(now, &wake));
            if ahead {
                self.prefetch = None;
                self.start(self.hosted);
            }
            if !self.wanted.get()
                && !self.failed()
                && !self.mount_watch.fired.get()
                && self.mount_watch.on_tick(now, &wake)
            {
                self.fire_mount();
                frame = true;
            }
        }
        frame
            | self.tick_pending()
            | iron_engine_core::core::widget::tick_child(self.content.as_mut(), dt)
    }

    /// A transparent wrapper shares the content's marks (the same node and id);
    /// mounting marks the content with `Dirty::LAYOUT`.
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        self.content.dirty_flags()
    }

    /// The block is the content's node (same id, layout node and
    /// paint), so it answers for the retained contract with the content's
    /// marks, mounted or not.
    fn retained_layout(&self) -> bool {
        self.content.retained_layout()
    }

    /// Clean like the content, except while a mount painting asked
    /// for is due: `prepare_layout`, which mounts, runs only on a pass
    /// that lays the tree out. A placeholder nothing asked for (out of sight)
    /// is clean, and the paint that asks marks the layout. Clean too
    /// while the background job runs (a pass could not mount yet); the
    /// job's end wakes the host and the woken frame lays the block out.
    fn layout_clean(&self) -> bool {
        !self.mount_due() && self.content.layout_clean()
    }

    /// Idle when no mount is being waited for and the content is idle.
    /// While the job runs, `tick` is asked (it looks for the job's end and
    /// asks for no frame).
    fn tick_idle(&self) -> bool {
        !self.tick_pending() && !self.job_running && !self.watching() && self.content.tick_idle()
    }

    /// Before the mount, painting is what notes the visibility that asks for it.
    fn retains_paint(&self) -> bool {
        self.mounted && self.content.retains_paint()
    }

    /// The block paints nothing of its own (the content does).
    fn paints_self(&self) -> bool {
        self.content.paints_self()
    }

    /// Once mounted, the subtree can be copied whole like the
    /// content's; before, painting must reach the placeholder.
    fn paint_subtree_cacheable(&self) -> bool {
        self.mounted && self.content.paint_subtree_cacheable()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
mod tests {
    use super::*;
    use iron_engine_core::time::Instant;
    use std::rc::Rc;
    use std::time::Duration;

    fn counted(builds: &Rc<Cell<usize>>) -> impl FnOnce() -> Box<dyn Widget> + 'static {
        let builds = builds.clone();
        move || {
            builds.set(builds.get() + 1);
            Box::new(FlexContainer::col()) as Box<dyn Widget>
        }
    }

    #[test]
    fn staggered_blocks_mount_one_per_pass() {
        LAST_STAGGERED.with(|last| last.set(None));
        let builds = Rc::new(Cell::new(0));
        let boxes = LayoutBoxes::default();
        let mut blocks: Vec<Md3Deferred> = (0..3)
            .map(|_| Md3Deferred::new(counted(&builds)).with_staggered(true))
            .collect();
        for block in &mut blocks {
            // Staggering needs a host to ask for the later frames.
            block.set_wakeup_notifier(Arc::new(|| {}));
            block.wanted.set(true);
        }
        let mut passes = 0;
        while blocks.iter().any(|b| !b.is_mounted()) && passes < 10 {
            iron_engine_core::core::widget::begin_layout_run();
            let before = builds.get();
            for block in &mut blocks {
                block.prepare_layout(&boxes);
            }
            assert_eq!(builds.get(), before + 1, "one mount per layout pass");
            // The fixed point runs prepare_layout again in the same
            // run, however long it takes: still one mount.
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::sleep(Duration::from_millis(2));
            for block in &mut blocks {
                block.prepare_layout(&boxes);
            }
            assert_eq!(builds.get(), before + 1, "one mount per layout run");
            // Every block still waiting asks for the next frame.
            for block in &mut blocks {
                assert_eq!(block.tick(0.016), !block.is_mounted());
            }
            passes += 1;
        }
        assert_eq!((builds.get(), passes), (3, 3));
    }

    /// With a budget, small blocks share a frame until their mounts used it
    /// up; the block that crosses the limit is the last of that frame.
    #[test]
    fn a_frame_budget_mounts_small_blocks_together_and_stops_at_the_limit() {
        let clock = iron_engine_runtime::conductor::VirtualClock::new();
        let _time = clock.enter();
        LAST_STAGGERED.with(|last| last.set(None));
        let builds = Rc::new(Cell::new(0));
        let boxes = LayoutBoxes::default();
        let cost = Duration::from_micros(1500);
        let mut blocks: Vec<Md3Deferred> = (0..7)
            .map(|_| {
                let (builds, clock) = (builds.clone(), clock.clone());
                Md3Deferred::new(move || {
                    builds.set(builds.get() + 1);
                    // A mount of known cost.
                    clock.advance(cost);
                    Box::new(FlexContainer::col()) as Box<dyn Widget>
                })
                .with_frame_budget(DEFAULT_FRAME_BUDGET)
            })
            .collect();
        for block in &mut blocks {
            block.set_wakeup_notifier(Arc::new(|| {}));
            block.wanted.set(true);
        }
        let mut per_frame = Vec::new();
        while blocks.iter().any(|b| !b.is_mounted()) && per_frame.len() < 10 {
            iron_engine_core::core::widget::begin_layout_run();
            let before = builds.get();
            for _ in 0..2 {
                // The fixed point runs prepare_layout again in the same run.
                for block in &mut blocks {
                    block.prepare_layout(&boxes);
                }
            }
            per_frame.push(builds.get() - before);
        }
        // 1.5 ms each under 4 ms: a block starts at 0, 1.5 and 3.0 ms.
        assert_eq!(per_frame, vec![3, 3, 1]);
    }

    /// Without a host that tells its idle moments the idle trigger goes on
    /// at once; with one it waits for the moment.
    #[test]
    fn the_idle_trigger_waits_for_the_host_idle_moment() {
        use iron_engine_core::core::idle;
        let mut alone = Md3Deferred::new(empty).with_trigger(DeferTrigger::Idle);
        alone.mount_watch.painted.set(true);
        assert!(alone.tick(0.016), "no host tells: at once");
        assert!(mounts(&mut alone));

        idle::host_reports_idle();
        let mut block = Md3Deferred::new(empty).with_trigger(DeferTrigger::Idle);
        let wakes = hosted_counter(&mut block);
        assert!(!block.tick(0.016), "not painted yet");
        assert!(!idle::has_waiters());
        block.mount_watch.painted.set(true);
        assert!(!block.tick(0.016), "the host is busy");
        assert!(!mounts(&mut block));
        assert!(idle::has_waiters());
        let before = wakes.load(Ordering::SeqCst);
        assert_eq!(idle::note_idle(), 1);
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            before + 1,
            "idle asks for a frame"
        );
        assert!(block.tick(0.016));
        assert!(mounts(&mut block));
    }

    /// With the `inspector` feature the block tells its state and what its
    /// mount took, and nothing is kept for a block that is gone.
    #[cfg(feature = "inspector")]
    #[test]
    fn a_block_reports_its_state_and_its_mount() {
        use iron_engine_core::core::defer_stats::{self, DeferPhase};
        let before = defer_stats::snapshot();
        let mut block = Md3Deferred::new(empty);
        assert_eq!(
            defer_stats::snapshot().count(DeferPhase::Waiting),
            before.count(DeferPhase::Waiting) + 1
        );
        block.ask_mount();
        assert_eq!(defer_stats::snapshot().count(DeferPhase::Loading), 1);
        assert!(mounts(&mut block));
        let seen = defer_stats::snapshot();
        assert_eq!(seen.count(DeferPhase::Ready), 1);
        assert_eq!(seen.mounts, before.mounts + 1);
        assert_eq!(seen.mount.count, before.mount.count + 1);
        drop(block);
        assert_eq!(defer_stats::snapshot().blocks.len(), before.blocks.len());
    }

    /// A block that waits for a press is a named button, and the click of
    /// assistive technology builds it.
    #[test]
    fn a_block_waiting_for_a_press_is_a_button_that_a_click_builds() {
        let rect = LayoutRect::default();
        let mut block = Md3Deferred::new(empty)
            .with_trigger(DeferTrigger::Interaction)
            .with_label("Show details");
        let node = block.accessibility_node(rect).expect("a button");
        assert_eq!(node.role, AccessibilityRole::Button);
        assert_eq!(node.label.as_deref(), Some("Show details"));
        assert!(node.is_focusable && node.activates());
        assert_eq!(
            block.handle_event(&DomEvent::click(1.0, 1.0), rect),
            EventResponse::Handled
        );
        assert!(mounts(&mut block));
        assert!(block.accessibility_node(rect).is_none());
        // Without a label it still has a name; other triggers make no button.
        let unnamed = Md3Deferred::new(empty).with_trigger(DeferTrigger::Interaction);
        assert!(unnamed
            .accessibility_node(rect)
            .is_some_and(|n| n.label.is_some_and(|l| !l.is_empty())));
        assert!(Md3Deferred::new(empty).accessibility_node(rect).is_none());
    }

    #[test]
    fn unstaggered_blocks_all_mount_in_one_pass() {
        let builds = Rc::new(Cell::new(0));
        let boxes = LayoutBoxes::default();
        let mut blocks: Vec<Md3Deferred> =
            (0..3).map(|_| Md3Deferred::new(counted(&builds))).collect();
        for block in &mut blocks {
            block.wanted.set(true);
            block.prepare_layout(&boxes);
        }
        assert_eq!(builds.get(), 3);
    }

    /// The wrapper shares the content's id and layout node, so its children
    /// are the content's children: the mounted widget itself, whose node is
    /// the first child of that layout node.
    #[test]
    fn mounted_child_is_a_direct_child() {
        let inner = FlexContainer::col();
        let id = inner.id();
        let mut block = Md3Deferred::new(move || Box::new(inner) as Box<dyn Widget>);
        assert!(block.children().is_empty(), "nothing before the mount");
        block.wanted.set(true);
        block.prepare_layout(&LayoutBoxes::default());
        let ids: Vec<WidgetId> = block.children().iter().map(|c| c.id()).collect();
        assert_eq!(ids, vec![id]);
        assert_eq!(block.id(), block.content.id());
    }

    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the test sleeps; wasm32 cannot block"
    )]
    fn background_data_reaches_the_factory_on_mount() {
        let seen = Rc::new(Cell::new(0u64));
        let out = seen.clone();
        let mut block = Md3Deferred::background(
            || (1..=1000u64).sum::<u64>(),
            move |sum| {
                out.set(sum);
                Box::new(FlexContainer::col()) as Box<dyn Widget>
            },
        );
        assert!(!block.is_mounted(), "construction mounts nothing");
        block.wanted.set(true);
        let boxes = LayoutBoxes::default();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !block.is_mounted() && Instant::now() < deadline {
            block.prepare_layout(&boxes);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(block.is_mounted());
        assert_eq!(seen.get(), 500_500);
        assert_eq!(block.content.children().len(), 1);
    }

    fn empty() -> Box<dyn Widget> {
        Box::new(FlexContainer::col())
    }

    fn mounts(block: &mut Md3Deferred) -> bool {
        block.prepare_layout(&LayoutBoxes::default());
        block.is_mounted()
    }

    /// Without a trigger the block waits for the viewport, as before.
    #[test]
    fn the_default_trigger_is_the_viewport() {
        let mut block = Md3Deferred::new(empty);
        assert!(matches!(
            block.mount_watch.triggers.as_slice(),
            [DeferTrigger::Visible]
        ));
        assert!(!block.watching(), "nothing to watch from tick");
        assert!(!block.tick(0.016));
        assert!(!mounts(&mut block));
        assert_eq!(block.state().get_untracked(), DeferState::Waiting);
    }

    #[test]
    fn immediate_mounts_the_frame_after_the_first_paint() {
        let mut block = Md3Deferred::new(empty).with_trigger(DeferTrigger::Immediate);
        assert!(block.watching(), "tick watches the trigger");
        assert!(!block.tick(0.016), "not painted yet");
        assert!(!mounts(&mut block));
        block.mount_watch.painted.set(true);
        assert!(block.tick(0.016), "the trigger asks for the frame");
        assert_eq!(block.state().get_untracked(), DeferState::Loading);
        assert!(mounts(&mut block));
        assert_eq!(block.state().get_untracked(), DeferState::Ready);
        assert!(!block.watching());
    }

    #[test]
    fn a_condition_mounts_when_it_turns_true() {
        let ready = Signal::new(false);
        let mut block = Md3Deferred::new(empty).with_trigger(DeferTrigger::when(ready));
        assert!(!block.tick(0.016));
        assert!(!mounts(&mut block));
        ready.set(true);
        assert!(block.tick(0.016));
        assert!(mounts(&mut block));
    }

    /// Waits for the clock of the system to read `until`. Only for tests that
    /// wasm32 skips: without a host, its clock stands still.
    fn clock_at_least(until: Duration) {
        while Clock::current().now() < until {
            std::hint::spin_loop();
        }
    }

    #[test]
    fn a_delay_counts_from_the_first_paint() {
        let clock = iron_engine_runtime::conductor::VirtualClock::new();
        let _time = clock.enter();
        let wait = Duration::from_millis(60);
        let mut block = Md3Deferred::new(empty).with_trigger(DeferTrigger::After(wait));
        block.mount_watch.painted.set(true);
        assert!(!block.tick(0.016), "the delay has just started");
        clock.advance(wait - Duration::from_millis(1));
        assert!(!block.tick(0.016), "one millisecond to go");
        clock.advance(Duration::from_millis(1));
        assert!(block.tick(0.016));
        assert!(mounts(&mut block));
    }

    #[test]
    fn a_press_or_the_pointer_over_the_placeholder_mounts() {
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 40.0);
        let mut pressed = Md3Deferred::new(empty).with_trigger(DeferTrigger::Interaction);
        assert!(
            pressed.is_focusable(),
            "the keyboard reaches the placeholder"
        );
        pressed.handle_event(&DomEvent::pointer_move(4.0, 4.0), rect);
        assert!(!mounts(&mut pressed), "a move is not a press");
        pressed.handle_event(&DomEvent::pointer_down(4.0, 4.0, 0), rect);
        assert!(mounts(&mut pressed));
        assert!(!pressed.is_focusable());

        let mut hovered = Md3Deferred::new(empty).with_trigger(DeferTrigger::Hover);
        assert!(!hovered.is_focusable());
        hovered.handle_event(&DomEvent::pointer_move(4.0, 4.0), rect);
        assert!(mounts(&mut hovered));
    }

    #[test]
    fn near_the_viewport_counts_the_margin() {
        let watch = Watch::new(vec![DeferTrigger::VisibleWithin(200.0)]);
        let clip = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
        let just_below = LayoutRect::new(0.0, 450.0, 400.0, 120.0);
        let far_below = LayoutRect::new(0.0, 900.0, 400.0, 120.0);
        assert!(watch.near(just_below, clip));
        assert!(!watch.near(far_below, clip));
        // The plain trigger has no margin.
        assert!(!Watch::new(vec![DeferTrigger::Visible]).near(just_below, clip));
    }

    /// With a prefetch trigger the job waits for it instead of starting
    /// when the host takes the block.
    #[test]
    fn a_prefetch_trigger_starts_the_job_ahead_of_the_mount() {
        let go = Signal::new(false);
        let mut block =
            Md3Deferred::background(|| 7u32, |_| empty()).with_prefetch(DeferTrigger::when(go));
        let _wakes = hosted_counter(&mut block);
        assert!(
            matches!(block.factory, Some(Source::Start(_))),
            "the host took the block and the job was not sent"
        );
        block.tick(0.016);
        assert!(matches!(block.factory, Some(Source::Start(_))));
        go.set(true);
        block.tick(0.016);
        assert!(matches!(block.factory, Some(Source::Background(_))));
        assert!(!block.is_mounted(), "prefetch mounts nothing");
        assert_eq!(block.state().get_untracked(), DeferState::Waiting);
    }

    /// Without a prefetch trigger the job is sent when the host takes the
    /// block, as before.
    #[test]
    fn without_prefetch_the_job_starts_with_the_host() {
        let mut block = Md3Deferred::background(|| 7u32, |_| empty());
        let _wakes = hosted_counter(&mut block);
        assert!(matches!(block.factory, Some(Source::Background(_))));
    }

    #[test]
    fn a_failed_job_shows_the_error_and_another_try_recovers() {
        let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = tries.clone();
        let again: Rc<RefCell<Option<DeferRetry>>> = Rc::default();
        let (keep, seen) = (again.clone(), Rc::new(RefCell::new(String::new())));
        let message = seen.clone();
        let mut block = Md3Deferred::try_background(
            move || {
                if count.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err("offline")
                } else {
                    Ok(5u32)
                }
            },
            |_| empty(),
        )
        .with_error(move |text, retry| {
            *message.borrow_mut() = text.to_owned();
            *keep.borrow_mut() = Some(retry);
            empty()
        })
        .with_trigger(DeferTrigger::Interaction);
        assert!(block.is_focusable());
        block.ask_mount();
        assert!(!mounts(&mut block), "the job failed");
        // Failed: the way on is the error widget's, not the block's button.
        assert!(!block.is_focusable());
        assert!(block.accessibility_node(LayoutRect::default()).is_none());
        assert_eq!(block.state().get_untracked(), DeferState::Failed);
        assert_eq!(seen.borrow().as_str(), "offline");
        assert_eq!(block.children().len(), 1, "the error widget");
        // A paint or a trigger does not mount an empty block over the error.
        assert!(!block.mount_owed());
        assert!(!block.tick(0.016));
        assert!(!mounts(&mut block));

        let retry = again.borrow_mut().take().expect("the error widget got it");
        retry.retry();
        assert!(block.tick(0.016), "the try asks for the frame");
        assert_eq!(block.state().get_untracked(), DeferState::Loading);
        assert!(mounts(&mut block));
        assert_eq!(block.state().get_untracked(), DeferState::Ready);
        assert_eq!(tries.load(Ordering::SeqCst), 2);
    }

    /// Without an error widget a failed block stays empty, as before.
    #[test]
    fn a_failed_job_without_an_error_widget_leaves_the_block_empty() {
        let mut block = Md3Deferred::try_background(|| Err::<u32, _>("no"), |_| empty());
        block.ask_mount();
        assert!(mounts(&mut block));
        assert_eq!(block.state().get_untracked(), DeferState::Failed);
    }

    /// The loading widget shows only after the delay, and then stays for
    /// its shortest time even when the job ends at once.
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the test sleeps; wasm32 cannot block"
    )]
    fn the_loading_widget_waits_its_delay_and_keeps_its_shortest_stay() {
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let mut block =
            Md3Deferred::background(move || gate.recv().is_ok(), |_| empty()).with_loading(empty);
        let _wakes = hosted_counter(&mut block);
        block.ask_mount();
        assert!(!mounts(&mut block), "the job is still running");
        block.tick(0.016);
        assert!(
            block.children().is_empty(),
            "inside the delay: no loading yet"
        );
        assert!(block.accessibility_node(LayoutRect::default()).is_none());
        let asked = block.asked_at.get().expect("asked");
        clock_at_least(asked + DEFAULT_LOADING_DELAY);
        block.tick(0.016);
        assert_eq!(block.children().len(), 1, "the loading widget");
        let node = block
            .accessibility_node(LayoutRect::default())
            .expect("a status node while loading");
        assert!(node.busy);

        assert!(release.send(()).is_ok());
        let signal = block.wake.clone();
        assert!(wait_until(|| signal.done.load(Ordering::SeqCst)));
        block.tick(0.016);
        assert!(!mounts(&mut block), "the loading widget has just shown");
        assert!(block.hold_until.is_some());
        assert!(!block.tick(0.016), "the hold asks for no frame");
        block.hold_until = Some(Duration::ZERO);
        block.tick(0.016);
        assert!(mounts(&mut block));
        assert_eq!(block.children().len(), 1, "the content took its place");
        assert!(block.accessibility_node(LayoutRect::default()).is_none());
    }

    /// A job faster than the delay never shows the loading widget.
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the test sleeps; wasm32 cannot block"
    )]
    fn a_fast_job_never_shows_the_loading_widget() {
        let shown = Rc::new(Cell::new(0));
        let count = shown.clone();
        let mut block = Md3Deferred::background(|| 1u32, |_| empty()).with_loading(move || {
            count.set(count.get() + 1);
            empty()
        });
        let _wakes = hosted_counter(&mut block);
        let signal = block.wake.clone();
        assert!(wait_until(|| signal.done.load(Ordering::SeqCst)));
        block.ask_mount();
        block.tick(0.016);
        assert!(mounts(&mut block));
        assert_eq!(shown.get(), 0);
    }

    #[test]
    fn a_placeholder_gives_its_place_to_the_content() {
        let inner = FlexContainer::col();
        let id = inner.id();
        let mut block = Md3Deferred::new(move || Box::new(inner) as Box<dyn Widget>)
            .with_placeholder(FlexContainer::col());
        assert_eq!(block.children().len(), 1, "the placeholder");
        block.ask_mount();
        assert!(mounts(&mut block));
        let ids: Vec<WidgetId> = block.children().iter().map(|c| c.id()).collect();
        assert_eq!(ids, vec![id]);
    }

    fn hosted_counter(block: &mut Md3Deferred) -> Arc<std::sync::atomic::AtomicUsize> {
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = wakes.clone();
        block.set_wakeup_notifier(Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        wakes
    }

    fn wait_until(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        done()
    }

    /// While the background job of a block painting asked for runs,
    /// the block asks for no frame: the end of the job wakes the host. It
    /// asked for a frame and a layout pass every frame (the gallery's
    /// `canvas` page at rest under load: 10 layouts in 10 frames).
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the test sleeps; wasm32 cannot block"
    )]
    fn a_running_background_job_asks_for_no_frame() {
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let mut block = Md3Deferred::background(
            move || gate.recv().is_ok(),
            |_| Box::new(FlexContainer::col()) as Box<dyn Widget>,
        );
        let wakes = hosted_counter(&mut block);
        block.ask_mount();
        let boxes = LayoutBoxes::default();
        block.prepare_layout(&boxes);
        assert!(!block.is_mounted(), "the job is still running");
        assert!(!block.tick(0.016), "no frame while the job runs");
        assert!(!block.mount_due(), "a layout pass cannot mount yet");
        assert!(release.send(()).is_ok());
        let woken = || wakes.load(std::sync::atomic::Ordering::SeqCst) == 1;
        assert!(wait_until(woken), "the end of the job wakes the host");
        // Nothing changes under a container's record until the UI thread
        // sees the end, in the woken frame's tick.
        assert!(!block.mount_due());
        assert!(!block.tick(0.016));
        assert!(block.mount_due(), "the woken frame lays the block out");
        block.prepare_layout(&boxes);
        assert!(block.is_mounted());
        assert!(!block.tick(0.016));
    }

    /// A block nobody asked for (out of sight) is not mounted when its
    /// job ends, so the end wakes nobody. It woke the host, whose frame
    /// repainted the page for nothing (`widget_marks: 1`, no widget
    /// repainted: the gallery's `data_r9` page at rest under load).
    #[test]
    #[cfg_attr(
        target_arch = "wasm32",
        ignore = "the test sleeps; wasm32 cannot block"
    )]
    fn the_job_of_a_block_out_of_sight_wakes_nobody() {
        let mut block = Md3Deferred::background(
            || 7u32,
            |_| Box::new(FlexContainer::col()) as Box<dyn Widget>,
        );
        let wakes = hosted_counter(&mut block);
        let signal = block.wake.clone();
        let ended = || signal.done.load(std::sync::atomic::Ordering::SeqCst);
        assert!(wait_until(ended));
        assert_eq!(wakes.load(std::sync::atomic::Ordering::SeqCst), 0);
        // Scrolled into view later: it mounts at once, nothing to wait for.
        block.ask_mount();
        block.prepare_layout(&LayoutBoxes::default());
        assert!(block.is_mounted());
    }
}
