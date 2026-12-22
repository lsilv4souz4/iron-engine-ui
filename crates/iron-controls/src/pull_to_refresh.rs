//! Pull to refresh.
//!
//! [`Md3PullToRefresh`] goes around a view that scrolls (a scroll view, a
//! virtual list) and shares its [`ScrollState`]. Pulling the content below
//! its start with a finger or a trackpad brings an indicator in; letting go
//! past the threshold refreshes, letting go before it does nothing.
use std::cell::Cell;
use std::rc::Rc;

use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::prop::Watch;
use iron_engine_core::core::scroll_controller::ScrollState;
use iron_engine_core::core::widget::{tick_child, EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::{FlexDivStyle, LayoutPosition};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::{LayoutEngine, LayoutRect, NodeId};
use iron_engine_core::locale::{Locale, UiStrings};

use crate::animate::{Md3Animated, MotionProps};
use crate::loading_indicator::{LoadingIndicatorVariant, Md3LoadingIndicator};

/// Distance a pull has to reach, in dp on screen.
const THRESHOLD_DP: f32 = 72.0;
/// Room the content leaves for the indicator while it refreshes.
const HOLD_DP: f32 = 64.0;
/// Height of the indicator.
const INDICATOR_DP: f32 = 48.0;

/// A scrolling view whose content refreshes when pulled down.
///
/// `refreshing` is the state: the component turns it on when the user asks,
/// the app turns it off when the data is there, and turning it on from the app
/// shows the indicator too. F5 does the same as the gesture, for whoever has
/// no touch.
///
/// ```ignore
/// let scroll = ScrollState::new();
/// let refreshing = Signal::new(false);
/// Md3PullToRefresh::new(
///     Md3ScrollView::new(messages).with_state(scroll.clone()),
///     scroll,
///     refreshing,
/// )
/// .on_refresh(move || load_messages(refreshing))
/// ```
pub struct Md3PullToRefresh {
    inner: FlexContainer,
    scroll: ScrollState,
    refreshing: Signal<bool>,
    on_refresh: Option<Box<dyn FnMut()>>,
    threshold: f32,
    label: Option<String>,
    strings: &'static UiStrings,
    props: MotionProps,
    running: Rc<Cell<bool>>,
    /// The value of `refreshing` the component last acted on.
    was_refreshing: bool,
    watch: Watch,
    wake: Rc<std::cell::RefCell<Option<iron_engine_core::core::prop::HostWake>>>,
    /// Marks the component when the view moves.
    _moved: Rc<dyn Fn()>,
}

impl std::fmt::Debug for Md3PullToRefresh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3PullToRefresh")
            .field("pull", &self.scroll.pull())
            .field("refreshing", &self.was_refreshing)
            .finish_non_exhaustive()
    }
}

impl Md3PullToRefresh {
    /// `content` is the view that scrolls; `scroll` is the state it was given
    /// with `with_state`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(
        content: impl Widget + 'static,
        scroll: ScrollState,
        refreshing: Signal<bool>,
    ) -> Self {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_flex_grow(1.0);
        style.min_height = CssValue::Dp(0.0);
        let inner = FlexContainer::new(style).with_child(content);
        scroll.accept_pull(true);
        let flags = inner.dirty_flags().cloned().unwrap_or_default();
        let wake: Rc<std::cell::RefCell<Option<iron_engine_core::core::prop::HostWake>>> =
            Rc::default();
        let moved: Rc<dyn Fn()> = {
            let (flags, wake) = (flags.clone(), wake.clone());
            Rc::new(move || {
                flags.mark(Dirty::TICK);
                if let Some(wake) = wake.borrow().as_ref() {
                    wake();
                }
            })
        };
        scroll.observe(&moved);
        Self {
            inner,
            scroll,
            refreshing,
            on_refresh: None,
            threshold: THRESHOLD_DP,
            label: None,
            strings: UiStrings::of(Locale::default()),
            props: MotionProps::new(),
            running: Rc::default(),
            was_refreshing: false,
            watch: Watch::new(move || {
                refreshing.get();
            })
            .marking(flags, Dirty::TICK),
            wake,
            _moved: moved,
        }
    }

    /// Called when the user asks for a refresh, with `refreshing` already on.
    #[must_use]
    pub fn on_refresh(mut self, run: impl FnMut() + 'static) -> Self {
        self.on_refresh = Some(Box::new(run));
        self
    }

    /// How far the content has to be pulled, in dp on screen (72 by default).
    #[must_use]
    pub fn with_threshold(mut self, distance: f32) -> Self {
        if distance.is_finite() && distance > 0.0 {
            self.threshold = distance;
        }
        self
    }

    /// Accessible name of the indicator.
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the style of the wrapper (builder).
    #[must_use]
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.inner.style = style;
        self
    }

    /// Whether the indicator is on screen.
    pub fn is_indicator_visible(&self) -> bool {
        self.inner.children.len() > 1
    }

    /// Asks for a refresh, as the gesture does. Nothing while one is going on.
    pub fn refresh(&mut self) {
        if self.refreshing.get_untracked() {
            return;
        }
        self.refreshing.set(true);
        if let Some(run) = &mut self.on_refresh {
            run();
        }
        self.inner.mark_dirty(Dirty::TICK);
    }

    fn show_indicator(&mut self, visible: bool) {
        if visible == self.is_indicator_visible() {
            return;
        }
        if !visible {
            self.inner.children.remove(0);
        } else {
            let mut style = FlexDivStyle::center()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Dp(INDICATOR_DP));
            style.position = LayoutPosition::Absolute;
            let mut indicator = Md3Animated::new(
                self.props.clone(),
                Md3LoadingIndicator::new(self.label.as_deref().unwrap_or(self.strings.loading))
                    .with_variant(LoadingIndicatorVariant::Contained)
                    .with_running_flag(self.running.clone()),
            );
            indicator.set_layout_style(style);
            if let Some(wake) = self.wake.borrow().as_ref() {
                indicator.set_wakeup_notifier(wake.clone());
            }
            // Below the content, which uncovers it.
            self.inner.children.insert(0, Box::new(indicator));
        }
        self.inner.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Follows the pull and the state; `true` when something changed.
    fn advance(&mut self) -> bool {
        self.watch.take();
        if self
            .scroll
            .take_released_pull()
            .is_some_and(|pull| pull >= self.threshold)
        {
            self.refresh();
        }
        let refreshing = self.refreshing.get_untracked();
        if refreshing != self.was_refreshing {
            self.was_refreshing = refreshing;
            self.running.set(refreshing);
            self.scroll
                .hold_pull(if refreshing { HOLD_DP } else { 0.0 });
        }
        let pull = self.scroll.pull();
        let changed = (pull > 0.0) != self.is_indicator_visible();
        self.show_indicator(pull > 0.0);
        if pull > 0.0 {
            let reach = if refreshing { HOLD_DP } else { self.threshold };
            let near = (pull / reach).clamp(0.0, 1.0);
            self.props.y.set((pull - INDICATOR_DP) * 0.5);
            self.props.opacity.set(near);
            self.props.scale_x.set(0.5 + 0.5 * near);
            self.props.scale_y.set(0.5 + 0.5 * near);
            if !refreshing {
                self.props.rotation.set(near * std::f32::consts::PI);
            }
        }
        changed
    }
}

impl Widget for Md3PullToRefresh {
    iron_engine_core::delegate_widget! {
        inner;
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            let response = self.inner.dispatch_event_to_target(target, event, rect);
            let key = match event.kind {
                DomEventKind::KeyDown { key_code, .. } => KeyCode::from_vk(key_code),
                _ => None,
            };
            if response == EventResponse::Ignored
                && key == Some(KeyCode::F5)
                && iron_engine_core::core::widget::find_widget(&self.inner, target).is_some()
            {
                self.refresh();
                return EventResponse::Consumed;
            }
            response
        }
        fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
            self.watch.set_wake(wake.clone());
            *self.wake.borrow_mut() = Some(wake.clone());
            self.inner.set_wakeup_notifier(wake);
        }
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.strings = ctx.strings();
            self.inner.laid_out(engine, ctx)
        }
        fn tick_idle(&self) -> bool {
            !self.watch.is_pending() && self.inner.tick_idle()
        }
        fn tick(&mut self, dt: f32) -> bool {
            let before = self.advance();
            let moving = tick_child(&mut self.inner, dt);
            // The view moved in its own tick: the indicator goes with it.
            let after = self.advance();
            before || moving || after
        }
    }
}
