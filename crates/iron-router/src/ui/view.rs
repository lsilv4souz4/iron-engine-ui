//! [`RouterView`]: the widget that shows the router's screens.

use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{announce, AccessibilityRole, AccessibleLive};
use iron_engine_ui::core::animation::InteractiveTransition;
use iron_engine_ui::core::dirty::{Dirty, DirtyFlags};
use iron_engine_ui::core::graph::{on_cleanup, use_context, Owner};
use iron_engine_ui::core::interaction::{focused_widget_now, request_focus_after_layout};
use iron_engine_ui::core::keyboard::{KeyChord, KeyCode};
use iron_engine_ui::core::theme::{TextDirection, ThemeManager};
use iron_engine_ui::core::widget::{
    keyed, tick_child, EventResponse, FlexContainer, Widget, WidgetId,
};
use iron_engine_ui::css::flexbox::{FlexDivStyle, LayoutPosition};
use iron_engine_ui::css::values::{CssContext, CssValue};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::{LayoutEngine, LayoutRect, NodeId};
use iron_engine_ui::locale::{fill, Locale};
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::prelude::motion::{MotionController, SpringPreset};
use iron_engine_ui::prelude::{
    Affine2, ButtonVariant, Md3Button, Md3Text, Md3Transform, ScrollState, TransformPose, TypeRole,
};

use super::async_screen::{AsyncScreens, LoadErrorFn, PendingFn, ScreenEnv};
use super::transition::{settle, Running, ScreenFrame, ScreenTransition};
use super::{Router, Wake};
use crate::navigator::{BackGesture, NavCause, NavOutcome};
use crate::route::Routable;
use crate::state::{Entry, EntryId};

/// How far a screen travels when it slides in, in dp.
const SLIDE_DP: f32 = 40.0;
/// Scale a screen starts from when it fades in.
const FADE_SCALE: f32 = 0.98;
/// How far a back gesture that a guard may refuse opens the screen below.
const GUARDED_REACH: f32 = 0.15;
/// First opacity of an entering screen: nearly invisible, yet above zero,
/// because a fully transparent transform ignores the pointer.
const ENTRY_OPACITY: f32 = 0.02;

type ScreenFn<R> = Box<dyn Fn(&R) -> Box<dyn Widget>>;
type UpdateFn<R> = Box<dyn Fn(&R, &mut dyn Widget)>;
type TransitionFn<R> = Box<dyn Fn(&R) -> ScreenTransition>;
type TitleFn<R> = Box<dyn Fn(&R) -> String>;
type NotFoundFn = Box<dyn Fn(&str) -> Box<dyn Widget>>;

/// The scroll states the screens asked for, by entry and name. They
/// outlive the screens: an entry whose screen is built again finds its own.
type KeptScrolls = Rc<RefCell<Vec<(EntryId, String, ScrollState)>>>;

/// What [`entry_scroll`] reads from the owner of the screen being built.
#[derive(Clone)]
struct ScrollScope {
    entry: EntryId,
    kept: KeptScrolls,
}

/// The scroll state of the entry whose screen is being built, for the
/// scrolling view `name` of that screen (`Scroll::with_state`, a list's
/// state). The [`RouterView`] keeps it for as long as the navigation
/// remembers the entry: when its screen is built again (Forward after
/// Back, or a hidden screen that was dropped for the budget of
/// [`RouterView::with_hidden_limit`]) the view opens where the user left
/// it. Two entries of the same route do not share it.
///
/// Called anywhere else, it answers a state of its own that nothing keeps.
pub fn entry_scroll(name: &str) -> ScrollState {
    let Some(scope) = use_context::<ScrollScope>() else {
        return ScrollState::new();
    };
    let mut kept = scope.kept.borrow_mut();
    if let Some((_, _, state)) = kept
        .iter()
        .find(|(entry, kept_name, _)| *entry == scope.entry && kept_name == name)
    {
        return state.clone();
    }
    let state = ScrollState::new();
    kept.push((scope.entry, name.to_owned(), state.clone()));
    state
}

/// One mounted entry.
struct Mounted {
    entry: EntryId,
    /// How it arrives and leaves ([`RouterView::with_transition`]).
    transition: ScreenTransition,
    /// The widget while the entry is hidden (off the tree, alive); `None`
    /// while it is in the stage.
    parked: Option<Box<dyn Widget>>,
    /// In the stage inside a transform of the view (motion or modal layer).
    wrapped: bool,
    /// Owner of the entry motion's signal; replaced by the next one.
    motion: Option<Owner>,
    /// Owner of what the screen created, child of the view's owner;
    /// provides the entry's route and id. Disposed with the entry.
    scope: Owner,
    screen_id: WidgetId,
    /// When it was last shown, for the hidden budget.
    shown_at: u64,
    /// The widget of this screen that had focus when a navigation
    /// hid it; the way back gives focus to it again.
    focus_origin: Option<WidgetId>,
}

/// Shows the screens of a [`Router`].
///
/// `screen` builds the widget of a route once per entry, inside
/// `keyed((view key, entry id))`: an entry the timeline brings back gets
/// the same widget ids, so focus and named state find it again. The view
/// then applies every [`NavDiff`](crate::NavDiff):
///
/// * `created` entries are mounted; `removed` ones are unmounted (dropped);
/// * `hidden` entries stay alive off the tree (at most
///   [`RouterView::with_hidden_limit`] of them, the least recently shown go
///   first and are built again when they show);
/// * `shown` entries are put in the tree, bottom first (the stack top,
///   then the modals, which cover it);
/// * `updated` entries keep their screen and go to
///   [`RouterView::with_update`] (without it, the screen is built again).
///
/// With [`RouterView::with_motion`], a screen that appears enters with a
/// motion chosen by the cause: push and present from the end edge, pop,
/// dismiss and back in the timeline from the start edge (mirrored right to
/// left), tab switches, replacements and resets fade. Under reduced motion
/// only the opacity moves. The first screen opens still.
///
/// Each entry has its own [`Owner`], a child of [`RouterView::owner`]: the
/// screen is built inside it, so signals and effects the screen creates go
/// with the entry, and screen code finds the entry's route (`R`) and
/// [`EntryId`] with [`use_context`](iron_engine_ui::core::graph::use_context),
/// as well as any value given to [`RouterView::with_context`].
///
/// The system back runs after the modals inside the screens:
/// `predictive_back(Some(_))` starts [`crate::Navigator::begin_back`]
/// `None` cancels it, and
/// `dismiss_active_modal` commits it (or runs the back). Alt+Left and
/// Alt+Right walk the timeline, and so do the browser Back and Forward
/// keys, which the desktop host also sends for the side mouse buttons. Commands from other threads wake the host
/// and run in `layout`; at rest the view does nothing.
pub struct RouterView<R: Routable, Ctx: 'static = ()> {
    router: Router<R, Ctx>,
    /// Parent of the entries' owners; holds the view-wide context.
    owner: Owner,
    screen: ScreenFn<R>,
    on_update: Option<UpdateFn<R>>,
    /// The title of a screen, announced when it comes up.
    title: Option<TitleFn<R>>,
    /// The app's own "page not found"; the library's by default.
    not_found_page: Option<NotFoundFn>,
    /// The address and locale of the "page not found" the stage shows now.
    not_found_shown: Option<(String, Locale)>,
    /// The stage's frames while the "page not found" takes their place.
    suspended: Vec<Box<dyn Widget>>,
    locale: Locale,
    stage: FlexContainer,
    /// The entries in the stage, in its order.
    visible: Vec<EntryId>,
    mounted: Vec<Mounted>,
    key: u64,
    motion: bool,
    /// How the screens of each route arrive; none by default.
    transition: Option<TransitionFn<R>>,
    /// The transition between two screens, while it lasts or is held by the
    /// back gesture.
    running: Option<Running>,
    /// The screen that leaves although the state no longer has its entry.
    leaving: Option<Mounted>,
    /// Where the stage was last painted.
    stage_rect: Cell<LayoutRect>,
    /// How far the back gesture can open the transition.
    gesture_reach: f32,
    reduced: bool,
    rtl: bool,
    keep_hidden: usize,
    /// Scroll states of the entries ([`entry_scroll`]).
    scrolls: KeptScrolls,
    gesture: bool,
    started: bool,
    wake: Option<Wake>,
    shows: u64,
    /// The routes whose data loads off the UI thread.
    async_screens: Option<AsyncScreens<R>>,
    /// Shown while such a route loads.
    pending: Option<PendingFn<R>>,
    /// Shown when its load failed.
    load_error: Option<LoadErrorFn<R>>,
}

impl<R: Routable, Ctx: 'static> std::fmt::Debug for RouterView<R, Ctx> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouterView")
            .field("visible", &self.visible)
            .field("mounted", &self.mounted.len())
            .finish_non_exhaustive()
    }
}

/// A spring that runs once from 0 to 1 (reduced motion is handled by the
/// transform's player).
fn entry_motion() -> MotionController {
    let motion = MotionController::default();
    motion.set_spring(SpringPreset::FastEffects);
    motion.set_target(1.0);
    motion
}

/// The pose a screen enters from, and the pivot, for a change.
fn entry_pose(cause: NavCause, back: bool, rtl: bool, reduced: bool) -> Option<TransformPose> {
    let slide = |from_end: bool| {
        let end = if rtl { -SLIDE_DP } else { SLIDE_DP };
        TransformPose {
            translation: [if from_end { end } else { -end }, 0.0],
            opacity: ENTRY_OPACITY,
            ..Default::default()
        }
    };
    let pose = match cause {
        NavCause::Update => return None,
        _ if reduced => TransformPose {
            opacity: ENTRY_OPACITY,
            ..Default::default()
        },
        NavCause::Push | NavCause::Present => slide(true),
        NavCause::Pop | NavCause::Dismiss => slide(false),
        NavCause::Traverse => slide(!back),
        NavCause::SwitchTab | NavCause::Replace | NavCause::Reset | NavCause::Restore => {
            TransformPose {
                scale: [FADE_SCALE, FADE_SCALE],
                opacity: ENTRY_OPACITY,
                ..Default::default()
            }
        }
    };
    Some(pose)
}

fn frame_style(modal: bool) -> FlexDivStyle {
    let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
    style.flex_shrink = 0.0;
    if modal {
        style = style.with_position(LayoutPosition::Absolute).with_inset(
            CssValue::Dp(0.0),
            CssValue::Dp(0.0),
            CssValue::Dp(0.0),
            CssValue::Dp(0.0),
        );
    } else {
        style.flex_grow = 1.0;
    }
    style
}

/// The screen inside a frame of the view.
fn screen_in(frame: &mut Box<dyn Widget>, wrapped: bool) -> Option<&mut Box<dyn Widget>> {
    if wrapped {
        frame.children_mut().first_mut()
    } else {
        Some(frame)
    }
}

/// Takes the screen out of a wrapper of the view.
fn unwrap_frame(mut frame: Box<dyn Widget>) -> Box<dyn Widget> {
    match frame.children_mut().first_mut() {
        Some(slot) => std::mem::replace(slot, Box::new(FlexContainer::col())),
        None => frame,
    }
}

/// The library's "page not found": a title, a sentence with the address and
/// a button that ends it ([`Router::dismiss_not_found`]), in `locale`; and
/// the title, which the screen reader hears.
fn default_not_found<R: Routable, Ctx: 'static>(
    address: &str,
    locale: Locale,
    router: &Router<R, Ctx>,
) -> (Box<dyn Widget>, Option<String>) {
    let strings = iron_engine_ui::locale::UiStrings::of(locale);
    let mut page = FlexContainer::col();
    page.style = frame_style(false).with_gap(12.0).with_padding_all(24.0);
    page.add_child(Md3Text::new(strings.route_not_found_title).with_role(TypeRole::HeadlineSmall));
    page.add_child(Md3Text::new(fill(strings.route_not_found_body, &[address])));
    let router = router.clone();
    page.add_child(
        Md3Button::new(strings.route_not_found_action, ButtonVariant::Tonal).with_on_click(
            move || {
                router.dismiss_not_found();
            },
        ),
    );
    (
        Box::new(page),
        Some(strings.route_not_found_title.to_owned()),
    )
}

/// Whether `widget` is `id` or holds it.
fn holds(widget: &dyn Widget, id: WidgetId) -> bool {
    widget.id() == id
        || widget
            .children()
            .iter()
            .any(|child| holds(child.as_ref(), id))
}

/// The first widget of `widget`'s subtree that takes keyboard focus.
fn first_focusable(widget: &dyn Widget) -> Option<WidgetId> {
    if widget.is_focusable() {
        return Some(widget.id());
    }
    widget
        .children()
        .iter()
        .find_map(|child| first_focusable(child.as_ref()))
}

/// The label of the first heading of `widget`'s subtree.
fn first_heading(widget: &dyn Widget) -> Option<String> {
    let own = widget
        .accessibility_node(LayoutRect::default())
        .filter(|node| node.role == AccessibilityRole::Heading)
        .and_then(|node| node.label)
        .filter(|label| !label.trim().is_empty());
    own.or_else(|| {
        widget
            .children()
            .iter()
            .find_map(|child| first_heading(child.as_ref()))
    })
}

impl<R: Routable, Ctx: 'static> RouterView<R, Ctx> {
    /// How many hidden screens a view keeps alive unless
    /// [`RouterView::with_hidden_limit`] says otherwise.
    ///
    /// Measured (`tests/ui_memory.rs`, resident memory on Windows): a hidden
    /// screen costs about 4.7 KiB per widget: 50 KiB for 6 widgets, 165 KiB
    /// for 30, 570 KiB for 120. Unlimited, 50 pushed screens hold 8 MiB of
    /// the typical one and 1000 hold 160 MiB. 16 covers the five tabs of a
    /// bottom bar and about ten screens stacked on them, and bounds the
    /// hidden screens to 2.6 MiB of the typical screen and 9 MiB of a heavy
    /// one. Past it the oldest are built again when they show.
    pub const DEFAULT_HIDDEN_LIMIT: usize = 16;

    /// A view of `router` whose screens `screen` builds.
    pub fn new(router: Router<R, Ctx>, screen: impl Fn(&R) -> Box<dyn Widget> + 'static) -> Self {
        let mut stage = FlexContainer::col();
        stage.style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_position(LayoutPosition::Relative);
        stage.style.flex_shrink = 0.0;
        stage.style.flex_grow = 1.0;
        let mut view = Self {
            router,
            owner: Owner::new(),
            screen: Box::new(screen),
            on_update: None,
            title: None,
            not_found_page: None,
            not_found_shown: None,
            suspended: Vec::new(),
            locale: Locale::default(),
            stage,
            visible: Vec::new(),
            mounted: Vec::new(),
            key: 0,
            motion: false,
            transition: None,
            running: None,
            leaving: None,
            stage_rect: Cell::new(LayoutRect::default()),
            gesture_reach: 1.0,
            reduced: false,
            rtl: false,
            keep_hidden: Self::DEFAULT_HIDDEN_LIMIT,
            scrolls: Rc::default(),
            gesture: false,
            started: false,
            wake: None,
            shows: 0,
            async_screens: None,
            pending: None,
            load_error: None,
        };
        view.key = Self::hash_key(&"iron-router");
        view
    }

    fn hash_key(key: &impl Hash) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        hasher.finish()
    }

    /// Called when an entry keeps its screen but changes route
    /// ([`NavAction::Update`](crate::NavAction::Update), or the timeline):
    /// the screen follows the new route. Without it the screen is built
    /// again.
    pub fn with_update(mut self, update: impl Fn(&R, &mut dyn Widget) + 'static) -> Self {
        self.on_update = Some(Box::new(update));
        self
    }

    /// The title of the screen of a route: the screen reader hears
    /// it when the screen comes up after a navigation. Without it the title
    /// is the page title the router writes to the browser history
    /// ([`crate::web::BrowserRouting::with_title`]) and, failing that, the
    /// first heading of the screen; a screen with none is not announced.
    pub fn with_title(mut self, title: impl Fn(&R) -> String + 'static) -> Self {
        self.title = Some(Box::new(title));
        self
    }

    /// Screens whose data loads off the UI thread. For the routes `when`
    /// accepts, `load` runs on a worker and `screen` builds the screen with
    /// what it returned; the other routes keep the builder of
    /// [`RouterView::new`]. The load starts when the screen is first shown
    /// (a screen kept under another does not load), or ahead with
    /// [`Router::prefetch`]. While it runs the screen shows
    /// [`with_pending`](Self::with_pending), but only for a load that takes
    /// longer than a moment; an `Err` (or a panic) shows
    /// [`with_load_error`](Self::with_load_error). A navigation that drops
    /// the entry drops its load.
    ///
    /// One group of async screens per view: a second call replaces the
    /// first. On `wasm32` without threads the load runs on the UI thread.
    pub fn with_async_screen<T, E>(
        mut self,
        when: impl Fn(&R) -> bool + 'static,
        load: impl Fn(&R) -> Result<T, E> + Send + Sync + 'static,
        screen: impl Fn(&R, T) -> Box<dyn Widget> + 'static,
    ) -> Self
    where
        R: Send + Sync,
        T: Send + 'static,
        E: std::fmt::Display,
    {
        self.async_screens = Some(AsyncScreens::new(when, load, screen));
        self
    }

    /// What an async screen shows while its data loads. Without it the
    /// screen stays empty until the data comes.
    pub fn with_pending(mut self, pending: impl Fn(&R) -> Box<dyn Widget> + 'static) -> Self {
        self.pending = Some(Rc::new(pending));
        self
    }

    /// What an async screen shows when its load failed: the route, the
    /// message and a [`DeferRetry`](iron_engine_ui::widgets::DeferRetry)
    /// that loads again. Without it the view shows the library's own page:
    /// a title, the message and a button that loads again.
    pub fn with_load_error(
        mut self,
        error: impl Fn(&R, &str, iron_engine_ui::widgets::DeferRetry) -> Box<dyn Widget> + 'static,
    ) -> Self {
        self.load_error = Some(Rc::new(error));
        self
    }

    /// How many loads asked for ahead ([`Router::prefetch`]) wait for
    /// their screen.
    pub fn prefetched(&self) -> usize {
        self.async_screens.as_ref().map_or(0, |a| (a.waiting)())
    }

    /// The page shown in place of the screens when the page address matches
    /// no route ([`Router::not_found`]): `page` gets the address as
    /// the browser has it and builds the widget. The app's page leaves with
    /// [`Router::dismiss_not_found`] or any navigation. Without it the view
    /// shows the library's own page: a title, one sentence with the address
    /// and a button to the app's start, in the locale of the layout context.
    pub fn with_not_found(mut self, page: impl Fn(&str) -> Box<dyn Widget> + 'static) -> Self {
        self.not_found_page = Some(Box::new(page));
        self
    }

    /// Screens that appear enter with motion (off by default).
    pub fn with_motion(mut self, motion: bool) -> Self {
        self.motion = motion;
        self
    }

    /// [`RouterView::with_motion`] on a mounted view; `false` also turns the
    /// transitions of [`RouterView::with_transition`] off.
    pub fn set_motion(&mut self, motion: bool) {
        self.motion = motion;
    }

    /// Screens change with `transition`, which draws the one that leaves
    /// together with the one that arrives, and the system back gesture moves
    /// it by hand. Takes the place of [`RouterView::with_motion`], which
    /// moves the arriving screen only.
    pub fn with_transition(self, transition: ScreenTransition) -> Self {
        self.with_transition_for(move |_| transition.clone())
    }

    /// [`RouterView::with_transition`] by route: the transition of the screen
    /// on top, asked when its entry is mounted.
    pub fn with_transition_for(
        mut self,
        transition: impl Fn(&R) -> ScreenTransition + 'static,
    ) -> Self {
        self.transition = Some(Box::new(transition));
        self.motion = true;
        self
    }

    /// Whether two screens are on their way, by themselves or by a gesture.
    pub fn is_in_transition(&self) -> bool {
        self.running.is_some()
    }

    /// How many hidden screens stay alive ([`RouterView::DEFAULT_HIDDEN_LIMIT`]
    /// by default; `usize::MAX` for no limit). Beyond it, the least recently
    /// shown are dropped and built again when they show.
    pub fn with_hidden_limit(mut self, count: usize) -> Self {
        self.keep_hidden = count;
        self
    }

    /// Provides `value` to every screen of the view: screen code
    /// reads it with `use_context`. A value of the same type replaces the
    /// previous one.
    pub fn with_context<T: 'static>(self, value: T) -> Self {
        self.owner.provide(value);
        self
    }

    /// The owner the entries' owners descend from, to provide context after
    /// the view is built or to own state shared by its screens.
    pub fn owner(&self) -> &Owner {
        &self.owner
    }

    /// The key of the `keyed` scope of the screens (default
    /// `"iron-router"`). Two views in one window need different keys.
    pub fn with_key(mut self, key: impl Hash) -> Self {
        self.key = Self::hash_key(&key);
        self
    }

    /// The router this view shows.
    pub fn router(&self) -> &Router<R, Ctx> {
        &self.router
    }

    /// Entries in the tree, bottom first.
    pub fn visible_entries(&self) -> &[EntryId] {
        &self.visible
    }

    /// Entries with a screen, in the tree or hidden.
    pub fn mounted_count(&self) -> usize {
        self.mounted.len()
    }

    /// Scroll states kept for the entries ([`entry_scroll`]): diagnostics
    /// and tests.
    pub fn kept_scrolls(&self) -> usize {
        self.scrolls.borrow().len()
    }

    /// The widget id of an entry's screen, while it is mounted.
    pub fn screen_id(&self, entry: EntryId) -> Option<WidgetId> {
        self.mounted
            .iter()
            .find(|m| m.entry == entry)
            .map(|m| m.screen_id)
    }

    /// The screen of a mounted entry, in the tree or hidden.
    pub fn screen_mut(&mut self, entry: EntryId) -> Option<&mut (dyn Widget + 'static)> {
        let below = self.ghost_below();
        if self
            .running
            .as_ref()
            .is_some_and(|r| r.ghost == Some(entry))
        {
            let frame = if below {
                self.stage.children.first_mut()
            } else {
                self.stage.children.last_mut()
            };
            return screen_in(frame?, true).map(|screen| screen.as_mut());
        }
        let mounted = self.mounted.iter_mut().find(|m| m.entry == entry)?;
        let wrapped = mounted.wrapped;
        let frame = match mounted.parked.as_mut() {
            Some(frame) => frame,
            None => {
                let index = self.visible.iter().position(|id| *id == entry)?;
                let index = index + usize::from(below);
                let frames = if self.not_found_shown.is_some() {
                    &mut self.suspended
                } else {
                    &mut self.stage.children
                };
                frames.get_mut(index)?
            }
        };
        screen_in(frame, wrapped).map(|screen| screen.as_mut())
    }

    /// The screen on top (the top modal, else the top of the active
    /// stack), after [`RouterView::sync`].
    pub fn top_screen_mut(&mut self) -> Option<&mut (dyn Widget + 'static)> {
        let top = *self.visible.last()?;
        self.screen_mut(top)
    }

    /// The screen of an entry: an embedded web page, or the app's.
    /// `scope` is the entry's owner, when the screen has one.
    fn build(&self, entry: &Entry<R>, scope: Option<&Owner>) -> Box<dyn Widget> {
        let screen = &self.screen;
        let router = &self.router;
        let key = (self.key, entry.id().get());
        keyed(key, || {
            #[cfg(feature = "webview")]
            if let Some(page) = router.embed(entry) {
                return page;
            }
            let _ = router;
            let route = entry.route();
            match self.async_screens.as_ref().filter(|a| (a.when)(route)) {
                Some(parts) => {
                    // What the app's screen creates when its data comes
                    // belongs to the entry, like a screen built now.
                    let content = Rc::new(scope.map_or_else(Owner::new, Owner::child));
                    if scope.is_some() {
                        let keep = Rc::clone(&content);
                        on_cleanup(move || drop(keep));
                    }
                    (parts.build)(
                        route,
                        ScreenEnv {
                            content,
                            key,
                            pending: self.pending.as_ref(),
                            error: self.load_error.as_ref(),
                            locale: self.locale,
                        },
                    )
                }
                None => screen(route),
            }
        })
    }

    /// A fresh owner for `entry`, providing its route and id.
    fn entry_scope(&self, entry: &Entry<R>) -> Owner {
        let scope = self.owner.child();
        scope.provide(entry.route().clone());
        scope.provide(entry.id());
        scope.provide(ScrollScope {
            entry: entry.id(),
            kept: Rc::clone(&self.scrolls),
        });
        scope
    }

    fn mount(&mut self, entry: &Entry<R>) {
        let scope = self.entry_scope(entry);
        let mut widget = scope.run(|| self.build(entry, Some(&scope)));
        if let Some(wake) = &self.wake {
            widget.set_wakeup_notifier(wake.clone());
        }
        if self.reduced {
            widget.set_reduced_motion(true);
        }
        let transition = self
            .transition
            .as_ref()
            .map_or(ScreenTransition::None, |of| of(entry.route()));
        self.mounted.push(Mounted {
            entry: entry.id(),
            transition,
            screen_id: widget.id(),
            parked: Some(widget),
            wrapped: false,
            motion: None,
            scope,
            shown_at: 0,
            focus_origin: None,
        });
    }

    /// Drops an entry. The screen named by `keep` waits in `leaving`, for the
    /// transition that shows it go.
    fn unmount(&mut self, entry: EntryId, keep: Option<EntryId>) {
        let mut frame = None;
        if let Some(index) = self.visible.iter().position(|id| *id == entry) {
            self.visible.remove(index);
            if index < self.stage.children.len() {
                frame = Some(self.stage.children.remove(index));
            }
        }
        let Some(index) = self.mounted.iter().position(|m| m.entry == entry) else {
            return;
        };
        let mut gone = self.mounted.remove(index);
        if keep == Some(entry) {
            gone.parked = gone.parked.take().or(frame);
            self.leaving = Some(gone);
        }
    }

    /// Whether the stage starts with a screen the state does not show.
    fn ghost_below(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|r| r.ghost.is_some() && r.ghost == r.under)
    }

    /// The frame of a screen in the stage, the leaving one included.
    fn frame_mut(&mut self, entry: EntryId) -> Option<&mut ScreenFrame> {
        let ghost = self.running.as_ref().and_then(|r| r.ghost);
        let below = self.ghost_below();
        let frame = if ghost == Some(entry) {
            if below {
                self.stage.children.first_mut()
            } else {
                self.stage.children.last_mut()
            }
        } else {
            let index = self.visible.iter().position(|id| *id == entry)?;
            self.stage.children.get_mut(index + usize::from(below))
        };
        frame?.as_any_mut().downcast_mut()
    }

    /// Draws the screens where the transition is now.
    fn pose_screens(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        // The frames are found by the ghost of `running`: it goes back first.
        let (stage, rtl, reduced) = (self.stage_rect.get(), self.rtl, self.reduced);
        let mut poses = Vec::with_capacity(2);
        running.apply(stage, rtl, reduced, &mut poses);
        self.running = Some(running);
        for pose in poses {
            if let Some(frame) = self.frame_mut(pose.entry) {
                frame.set(pose, stage.width);
            }
        }
        self.stage.mark_dirty(Dirty::PAINT | Dirty::TICK);
    }

    /// Puts the screen `entry`, hidden or removed, in the stage for the time
    /// of the transition that `running` holds.
    fn add_ghost(&mut self, entry: EntryId, below: bool) -> bool {
        let leaving = self.leaving.as_mut().filter(|m| m.entry == entry);
        let mounted = match leaving {
            Some(mounted) => mounted,
            None => match self.mounted.iter_mut().find(|m| m.entry == entry) {
                Some(mounted) => mounted,
                None => return false,
            },
        };
        let Some(frame) = mounted.parked.take() else {
            return false;
        };
        let wrapped = std::mem::replace(&mut mounted.wrapped, true);
        let screen = if wrapped { unwrap_frame(frame) } else { frame };
        let frame = Box::new(ScreenFrame::new(screen, frame_style(true)));
        if below {
            self.stage.children.insert(0, frame);
        } else {
            self.stage.children.push(frame);
        }
        true
    }

    /// Ends the transition: the screen that left goes back to the hidden
    /// ones, or is dropped, and the others rest. Returns the screen that was
    /// on top and where the transition was.
    fn end_transition(&mut self) -> Option<(EntryId, InteractiveTransition)> {
        let running = self.running.as_ref()?;
        let (ghost, below) = (running.ghost, self.ghost_below());
        let (over, under) = (running.over, running.under);
        for entry in [Some(over), under].into_iter().flatten() {
            if let Some(frame) = self.frame_mut(entry) {
                settle(frame);
            }
        }
        if let Some(entry) = ghost {
            let frame = if below {
                (!self.stage.children.is_empty()).then(|| self.stage.children.remove(0))
            } else {
                self.stage.children.pop()
            };
            if let Some(mounted) = self.mounted.iter_mut().find(|m| m.entry == entry) {
                mounted.parked = frame.map(unwrap_frame);
                mounted.wrapped = false;
            }
        }
        self.leaving = None;
        self.stage.mark_dirty(Dirty::ALL);
        self.running.take().map(|r| (r.over, r.reveal))
    }

    /// Starts the transition from the screen `old` to the screen `new`, the
    /// top of the state now.
    fn start_transition(
        &mut self,
        old: EntryId,
        new: EntryId,
        (cause, back): (NavCause, bool),
        before: Option<(EntryId, InteractiveTransition)>,
        modal: bool,
    ) {
        let (closes, lateral) = match cause {
            NavCause::Update => return,
            NavCause::Push | NavCause::Present => (false, false),
            NavCause::Pop | NavCause::Dismiss => (true, false),
            NavCause::Traverse => (back, false),
            NavCause::SwitchTab | NavCause::Replace | NavCause::Reset | NavCause::Restore => {
                (false, true)
            }
        };
        let (over, under) = if closes { (old, new) } else { (new, old) };
        let Some(mut style) = self
            .mounted
            .iter()
            .chain(self.leaving.as_ref())
            .find(|m| m.entry == over)
            .map(|m| m.transition.clone())
        else {
            return;
        };
        if style == ScreenTransition::None {
            return;
        }
        if modal && style == ScreenTransition::Slide {
            style = ScreenTransition::Sheet;
        }
        let ghost = (!self.visible.contains(&old)).then_some(old);
        if ghost.is_some() && !self.add_ghost(old, old == under) {
            return;
        }
        // The same screen on its way in or out turns around where it is.
        let mut reveal = match before {
            Some((screen, reveal)) if screen == over => reveal,
            _ => Running::spring(if closes { 1.0 } else { 0.0 }),
        };
        reveal.set_reduced_motion(self.reduced);
        reveal.set_target(if closes { 0.0 } else { 1.0 });
        self.running = Some(Running::new(
            style,
            over,
            Some(under),
            ghost,
            reveal,
            (lateral, modal),
        ));
        self.pose_screens();
    }

    /// The back gesture takes the screens by hand, from `progress` 0 to 1.
    fn hold_back(&mut self, progress: f32) {
        if let Some(running) = &mut self.running {
            let mut reveal = Running::spring(1.0 - progress.clamp(0.0, 1.0) * self.gesture_reach);
            reveal.set_reduced_motion(self.reduced);
            running.reveal = reveal;
            self.pose_screens();
        }
    }

    /// Prepares the screens for a gesture that would close `from` and show
    /// `to`.
    fn begin_hold(&mut self, gesture: &BackGesture<R>) {
        if self.transition.is_none() || !self.motion {
            return;
        }
        self.end_transition();
        let Some(to) = &gesture.to else {
            return;
        };
        let (over, under) = (gesture.from.id(), to.id());
        if self.screen_id(under).is_none() {
            self.mount(to);
        }
        let Some(style) = self
            .mounted
            .iter()
            .find(|m| m.entry == over)
            .map(|m| m.transition.clone())
        else {
            return;
        };
        let modal = self.visible.len() > 1;
        let style = match style {
            ScreenTransition::None => return,
            ScreenTransition::Slide if modal => ScreenTransition::Sheet,
            style => style,
        };
        let ghost = (!self.visible.contains(&under)).then_some(under);
        if ghost.is_some() && !self.add_ghost(under, true) {
            return;
        }
        // A guard may refuse this back: the screen gives way only a little.
        self.gesture_reach = if gesture.guarded { GUARDED_REACH } else { 1.0 };
        self.running = Some(Running::new(
            style,
            over,
            Some(under),
            ghost,
            Running::spring(1.0),
            (false, modal),
        ));
        self.stage.mark_dirty(Dirty::ALL);
    }

    /// Lets go of the screens without a back: the one on top returns.
    fn release_hold(&mut self) {
        if let Some(running) = &mut self.running {
            running.reveal.set_target(1.0);
            self.stage.mark_dirty(Dirty::TICK);
        }
    }

    fn clear(&mut self) {
        self.stage.children.clear();
        self.visible.clear();
        self.mounted.clear();
    }

    fn update_screen(&mut self, entry: &Entry<R>) {
        if let Some(mounted) = self.mounted.iter().find(|m| m.entry == entry.id()) {
            mounted.scope.provide(entry.route().clone());
        }
        if let Some(update) = self.on_update.take() {
            if let Some(screen) = self.screen_mut(entry.id()) {
                update(entry.route(), screen);
            }
            self.on_update = Some(update);
            return;
        }
        // Built again: what the old screen created goes first.
        let built = match self.mounted.iter().find(|m| m.entry == entry.id()) {
            Some(mounted) => {
                mounted.scope.clear();
                mounted.scope.provide(entry.route().clone());
                mounted.scope.provide(entry.id());
                mounted
                    .scope
                    .run(|| self.build(entry, Some(&mounted.scope)))
            }
            None => self.build(entry, None),
        };
        let id = built.id();
        let Some(mounted) = self.mounted.iter_mut().find(|m| m.entry == entry.id()) else {
            return;
        };
        mounted.screen_id = id;
        let wrapped = mounted.wrapped;
        let frames = if self.not_found_shown.is_some() {
            &mut self.suspended
        } else {
            &mut self.stage.children
        };
        let frame = match mounted.parked.as_mut() {
            Some(frame) => Some(frame),
            None => self
                .visible
                .iter()
                .position(|known| *known == entry.id())
                .and_then(|index| frames.get_mut(index)),
        };
        if let Some(slot) = frame.and_then(|frame| screen_in(frame, wrapped)) {
            *slot = built;
        }
    }

    /// Wraps `screen` in a transform of the view: positioned for a modal,
    /// and with the entry motion of `pose`.
    fn wrap(
        &self,
        screen: Box<dyn Widget>,
        pose: Option<TransformPose>,
        fade: bool,
        modal: bool,
    ) -> (Box<dyn Widget>, Option<Owner>) {
        if self.transition.is_some() {
            let mut frame = ScreenFrame::new(screen, frame_style(modal));
            if let Some(wake) = &self.wake {
                frame.set_wakeup_notifier(wake.clone());
            }
            if self.reduced {
                frame.set_reduced_motion(true);
            }
            return (Box::new(frame), None);
        }
        let mut frame = Md3Transform::new(Affine2::IDENTITY, FlexContainer::col())
            .with_layout_style(frame_style(modal));
        if let Some(slot) = frame.children_mut().first_mut() {
            *slot = screen;
        }
        let mut owner = None;
        if let Some(from) = pose {
            let motion = Owner::new();
            let controller = motion.run(entry_motion);
            frame = frame
                .with_pivot(if fade { [0.5, 0.0] } else { [0.0, 0.0] })
                .with_motion(controller, from, TransformPose::default());
            owner = Some(motion);
        }
        if let Some(wake) = &self.wake {
            frame.set_wakeup_notifier(wake.clone());
        }
        if self.reduced {
            frame.set_reduced_motion(true);
        }
        (Box::new(frame), owner)
    }

    /// Applies what the router changed since the last call: drains the
    /// handle, then mounts, unmounts, hides and shows. `layout` calls it;
    /// an app that fills screens before its layout calls it first.
    pub fn sync(&mut self) {
        self.router.drain();
        for route in self.router.take_prefetch() {
            if let Some(parts) = self.async_screens.as_ref().filter(|a| (a.when)(&route)) {
                (parts.prefetch)(&route, self.wake.as_ref());
            }
        }
        let (changes, mut rebuild) = self.router.take_changes();
        if !self.started {
            rebuild = true;
        }
        if changes.is_empty() && !rebuild {
            self.sync_not_found();
            return;
        }
        // The screens go back to the stage before they change, and a
        // transition still running ends where it is.
        self.end_not_found();
        let before_transition = self.end_transition();
        // Where focus is, before the change hides or drops it.
        let was_started = self.started;
        let old_top = self.visible.last().copied();
        let old_modal = self.visible.len() > 1;
        self.remember_focus(old_top);
        let in_transition = self.transition.is_some() && self.motion && self.started;
        let keep = old_top.filter(|_| in_transition);
        let animate = self.motion && self.started && !in_transition;
        if rebuild {
            self.clear();
        }
        let mut fresh: Vec<EntryId> = Vec::new();
        let mut transition: Option<(NavCause, bool)> = None;
        for change in changes {
            if change.rebuild {
                self.clear();
                fresh.clear();
            }
            for entry in &change.diff.removed {
                self.unmount(entry.id(), keep);
            }
            for entry in &change.diff.created {
                if self.screen_id(entry.id()).is_none() {
                    self.mount(entry);
                    fresh.push(entry.id());
                }
            }
            for entry in &change.diff.updated {
                if self.screen_id(entry.id()).is_some() && !fresh.contains(&entry.id()) {
                    self.update_screen(entry);
                }
            }
            transition = Some((change.diff.cause, change.back));
        }
        let Some((visible, live, modals)) = self.router.read(|nav| {
            let state = nav.state();
            let visible: Vec<Entry<R>> = state.visible().into_iter().cloned().collect();
            let live: Vec<EntryId> = state.entries().map(Entry::id).collect();
            let modals: Vec<EntryId> = state.modals().iter().map(Entry::id).collect();
            (visible, live, modals)
        }) else {
            return;
        };
        // Scroll states stay while Back or Forward can show their entry.
        if !self.scrolls.borrow().is_empty() {
            let router = &self.router;
            self.scrolls.borrow_mut().retain(|(id, _, _)| {
                live.contains(id)
                    || router
                        .read(|nav| nav.state().remembers(*id))
                        .unwrap_or(true)
            });
        }
        // Whatever the state no longer has goes (a missed diff, a restore).
        let gone: Vec<EntryId> = self
            .mounted
            .iter()
            .map(|m| m.entry)
            .filter(|id| !live.contains(id))
            .collect();
        for id in gone {
            self.unmount(id, keep);
        }
        // The stage goes back to the mounted list, then is laid out again in
        // the order of the state.
        let before = std::mem::take(&mut self.visible);
        let frames: Vec<Box<dyn Widget>> = std::mem::take(&mut self.stage.children);
        for (id, frame) in before.iter().zip(frames) {
            if let Some(mounted) = self.mounted.iter_mut().find(|m| m.entry == *id) {
                mounted.parked = Some(frame);
            }
        }
        for entry in &visible {
            if self.screen_id(entry.id()).is_none() {
                self.mount(entry);
            }
            let newly = !before.contains(&entry.id());
            let modal = modals.contains(&entry.id());
            let pose = match transition {
                Some((cause, back)) if animate && newly => {
                    entry_pose(cause, back, self.rtl, self.reduced)
                }
                _ => None,
            };
            let fade = matches!(
                transition,
                Some((
                    NavCause::SwitchTab | NavCause::Replace | NavCause::Reset | NavCause::Restore,
                    _
                ))
            ) && !self.reduced;
            let Some(index) = self.mounted.iter().position(|m| m.entry == entry.id()) else {
                continue;
            };
            let (frame, wrapped) = {
                let Some(mounted) = self.mounted.get_mut(index) else {
                    continue;
                };
                let Some(frame) = mounted.parked.take() else {
                    continue;
                };
                (frame, mounted.wrapped)
            };
            let frame = if newly || (modal && !wrapped) {
                let screen = if wrapped { unwrap_frame(frame) } else { frame };
                if pose.is_some() || modal || self.transition.is_some() {
                    let (frame, owner) = self.wrap(screen, pose, fade, modal);
                    if let Some(mounted) = self.mounted.get_mut(index) {
                        mounted.wrapped = true;
                        if owner.is_some() {
                            mounted.motion = owner;
                        }
                    }
                    frame
                } else {
                    if let Some(mounted) = self.mounted.get_mut(index) {
                        mounted.wrapped = false;
                        mounted.motion = None;
                    }
                    screen
                }
            } else {
                frame
            };
            if newly {
                self.shows += 1;
                if let Some(mounted) = self.mounted.get_mut(index) {
                    mounted.shown_at = self.shows;
                }
            }
            self.stage.children.push(frame);
            self.visible.push(entry.id());
        }
        // Hidden entries wait bare, without the view's transform.
        for mounted in &mut self.mounted {
            if mounted.wrapped {
                if let Some(frame) = mounted.parked.take() {
                    mounted.parked = Some(unwrap_frame(frame));
                    mounted.wrapped = false;
                    mounted.motion = None;
                }
            }
        }
        let new_top = self.visible.last().copied();
        match (old_top, new_top, transition) {
            (Some(old), Some(new), Some(change)) if in_transition && old != new => {
                let top = if modals.contains(&new) {
                    true
                } else {
                    old_modal && matches!(change.0, NavCause::Dismiss)
                };
                self.start_transition(old, new, change, before_transition, top);
            }
            _ => self.leaving = None,
        }
        self.evict();
        // A screen that comes up gets the focus and its title is
        // read. The first screen of the view does neither: a launch does
        // not steal the focus.
        if was_started && new_top != old_top {
            if let (Some(entry), Some(top)) = (new_top, visible.last()) {
                self.arrive(entry, top.route());
            }
        }
        self.started = true;
        self.gesture = false;
        self.stage.mark_dirty(Dirty::ALL);
        self.sync_not_found();
    }

    /// The screens give way to the "page not found" while the
    /// router has an address no route reads, and come back after it.
    fn sync_not_found(&mut self) {
        let missing = self.router.not_found();
        let shown = self.not_found_shown.as_ref();
        let wanted = missing.as_ref().map(|address| (address, self.locale));
        if shown.map(|(address, locale)| (address, *locale)) == wanted {
            return;
        }
        // The page takes the place of every frame, a leaving one included.
        self.end_transition();
        self.end_not_found();
        let Some(address) = missing else {
            return;
        };
        let (page, heading) = match &self.not_found_page {
            Some(page) => {
                let page = page(&address);
                let heading = first_heading(&*page);
                (page, heading)
            }
            None => default_not_found(&address, self.locale, &self.router),
        };
        let focus = first_focusable(&*page);
        self.suspended = std::mem::take(&mut self.stage.children);
        self.stage.children.push(page);
        self.not_found_shown = Some((address, self.locale));
        self.stage.mark_dirty(Dirty::ALL);
        if let Some(focus) = focus {
            request_focus_after_layout(focus);
        }
        if let Some(heading) = heading {
            announce(heading, AccessibleLive::Polite);
        }
    }

    /// Puts the screens back in the stage, in the place of the page.
    fn end_not_found(&mut self) {
        if self.not_found_shown.take().is_some() {
            self.stage.children = std::mem::take(&mut self.suspended);
            self.stage.mark_dirty(Dirty::ALL);
        }
    }

    /// Keeps the widget of the screen on top that has focus, for the way
    /// back.
    fn remember_focus(&mut self, top: Option<EntryId>) {
        let (Some(top), Some(focus)) = (top, focused_widget_now()) else {
            return;
        };
        let inside = self
            .screen_mut(top)
            .is_some_and(|screen| holds(&*screen, focus));
        if inside {
            if let Some(mounted) = self.mounted.iter_mut().find(|m| m.entry == top) {
                mounted.focus_origin = Some(focus);
            }
        }
    }

    /// The screen of `entry` (showing `route`) came up after a navigation:
    /// focus goes to where it was on the way back, else to the first
    /// focusable widget, and the title is announced politely.
    fn arrive(&mut self, entry: EntryId, route: &R) {
        let origin = self
            .mounted
            .iter_mut()
            .find(|m| m.entry == entry)
            .and_then(|m| m.focus_origin.take());
        let Some(screen) = self.screen_mut(entry) else {
            return;
        };
        let target = origin
            .filter(|id| holds(&*screen, *id))
            .or_else(|| first_focusable(&*screen));
        let heading = first_heading(&*screen);
        if let Some(target) = target {
            request_focus_after_layout(target);
        }
        let title = match &self.title {
            Some(title) => Some(title(route)),
            None => self.router.title_of(route).or(heading),
        };
        if let Some(title) = title {
            announce(title, AccessibleLive::Polite);
        }
    }

    /// Drops the least recently shown hidden screens beyond the budget.
    fn evict(&mut self) {
        let mut hidden: Vec<(u64, EntryId)> = self
            .mounted
            .iter()
            .filter(|m| m.parked.is_some())
            .map(|m| (m.shown_at, m.entry))
            .collect();
        if hidden.len() <= self.keep_hidden {
            return;
        }
        hidden.sort_unstable();
        let extra = hidden.len() - self.keep_hidden;
        for (_, entry) in hidden.into_iter().take(extra) {
            self.unmount(entry, None);
        }
    }

    /// Runs `outcome` and says whether the view took the input.
    fn took(outcome: &NavOutcome<R>) -> bool {
        matches!(
            outcome,
            NavOutcome::Changed(_)
                | NavOutcome::Pending(_)
                | NavOutcome::Blocked { .. }
                | NavOutcome::RedirectLoop { .. }
        )
    }
}

impl<R: Routable, Ctx: 'static> Widget for RouterView<R, Ctx> {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        self.stage.dirty_flags()
    }
    fn retained_layout(&self) -> bool {
        self.stage.retained_layout()
    }
    /// Not clean while the router has changes or commands for the view.
    fn layout_clean(&self) -> bool {
        self.stage.layout_clean() && !self.router.has_work()
    }
    fn tick_idle(&self) -> bool {
        self.running.as_ref().is_none_or(|r| !r.reveal.is_active()) && self.stage.tick_idle()
    }
    fn tick(&mut self, dt: f32) -> bool {
        let active = tick_child(&mut self.stage, dt);
        let Some(running) = &mut self.running else {
            return active;
        };
        if !running.reveal.is_active() {
            // Held by a gesture.
            return active;
        }
        if running.reveal.tick(dt) {
            self.pose_screens();
        } else {
            self.end_transition();
        }
        true
    }
    /// A screen on its way starts and ends outside the stage.
    fn clips_children(&self) -> bool {
        self.running.is_some() || self.stage.clips_children()
    }
    fn id(&self) -> WidgetId {
        self.stage.id()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.rtl = ctx.direction == TextDirection::Rtl;
        self.locale = ctx.locale;
        if self.stage_rect.get().width <= 0.0 {
            // Not painted yet: the window stands in for the stage.
            let (width, height) = (ctx.viewport_width, ctx.viewport_height);
            self.stage_rect
                .set(LayoutRect::new(0.0, 0.0, width, height));
        }
        if let Some(reduced) = engine.reduced_motion {
            self.reduced = reduced;
        }
        self.sync();
        if let Some(running) = &mut self.running {
            running.reveal.set_motion(&ctx.motion);
        }
        self.stage.laid_out(engine, ctx)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.stage_rect.set(rect);
        self.stage.render(rect, clip, theme, out);
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.stage.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.stage.children_mut()
    }
    fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
        EventResponse::Ignored
    }
    fn set_wakeup_notifier(&mut self, wake: Wake) {
        self.router.set_waker(wake.clone());
        for mounted in &mut self.mounted {
            if let Some(frame) = mounted.parked.as_mut() {
                frame.set_wakeup_notifier(wake.clone());
            }
        }
        self.stage.set_wakeup_notifier(wake.clone());
        if let Some(parts) = &self.async_screens {
            (parts.host)(&wake);
        }
        self.wake = Some(wake);
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        for mounted in &mut self.mounted {
            if let Some(frame) = mounted.parked.as_mut() {
                frame.set_reduced_motion(reduced);
            }
        }
        self.stage.set_reduced_motion(reduced);
    }
    /// Modals inside the screens first; then an embedded page with its own
    /// history; then the router's back gesture.
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        if self.stage.predictive_back(progress) {
            return true;
        }
        #[cfg(feature = "webview")]
        if progress.is_some() && !self.gesture && self.router.page_can_go_back() {
            return true;
        }
        match progress {
            Some(progress) if self.gesture => {
                self.hold_back(progress);
                true
            }
            Some(progress) => {
                let gesture = self.router.begin_back();
                self.gesture = gesture.is_some();
                if let Some(gesture) = &gesture {
                    self.begin_hold(gesture);
                    self.hold_back(progress);
                }
                self.gesture
            }
            None if self.gesture => {
                self.gesture = false;
                self.router.cancel();
                self.release_hold();
                true
            }
            None => false,
        }
    }
    /// Modals inside the screens first; then the gesture commits, or the
    /// router goes back. `false` when back would leave the app.
    fn dismiss_active_modal(&mut self) -> bool {
        if self.stage.dismiss_active_modal() {
            return true;
        }
        // An embedded page goes back in its own history first.
        #[cfg(feature = "webview")]
        if self.router.page_back() {
            if std::mem::take(&mut self.gesture) {
                self.router.cancel();
                self.release_hold();
            }
            return true;
        }
        let outcome = if std::mem::take(&mut self.gesture) {
            let outcome = self.router.commit();
            if !matches!(outcome, NavOutcome::Changed(_)) {
                self.release_hold();
            }
            outcome
        } else {
            self.router.back()
        };
        Self::took(&outcome)
    }
    /// The screens first; then Alt+Left and Alt+Right walk the timeline.
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        let response = self.stage.handle_global_shortcut(event, boxes);
        if response != EventResponse::Ignored {
            return response;
        }
        // The browser Back and Forward keys, which the desktop host
        // also sends for the side mouse buttons, walk it the same way.
        let browser = match event.kind {
            DomEventKind::KeyDown { key_code, .. } => KeyCode::from_vk(key_code),
            _ => None,
        };
        // An embedded page on top moves in its own history first;
        // then it took the key.
        let outcome = if KeyChord::new(KeyCode::ArrowLeft).alt().matches(event)
            || browser == Some(KeyCode::BrowserBack)
        {
            #[cfg(feature = "webview")]
            if self.router.page_back() {
                return EventResponse::Handled;
            }
            self.router.history_back()
        } else if KeyChord::new(KeyCode::ArrowRight).alt().matches(event)
            || browser == Some(KeyCode::BrowserForward)
        {
            #[cfg(feature = "webview")]
            if self.router.page_forward() {
                return EventResponse::Handled;
            }
            self.router.history_forward()
        } else {
            return EventResponse::Ignored;
        };
        if Self::took(&outcome) {
            EventResponse::Handled
        } else {
            EventResponse::Ignored
        }
    }
}
