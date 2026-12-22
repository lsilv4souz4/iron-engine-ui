//! `Md3ScrollToTop`, the "back to top" button of a long page.
//!
//! An [`Md3Fab`] that appears with a spring once the offset of a
//! [`ScrollState`] shared with the view passes the threshold (400 dp by
//! default) and that, when activated, asks the view to go to `(0, 0)`.
//!
//! No timer. The button reads the `ScrollState` in the frame's `tick`: the
//! host only calls `tick` once per frame, and a frame happens every time the
//! view scrolls (scrolling is paint). It is told when the offset crosses the
//! threshold, so that its `tick` runs then wherever it is. `tick` returns
//! `true` only while
//! the spring is moving; at rest it returns `false` and no frame is requested by it.
//! The back-to-top request is applied on the view's next measure, which with
//! scrolling is never "clean" for the retained layout, so the click triggers the
//! next measure.
use std::cell::Cell;
use std::rc::Rc;

use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::transform::Affine2;
use md3_design::motion::{SpringPreset, SpringSolver};

use crate::widgets::actions::Md3Fab;
use crate::widgets::scroll::ScrollState;

/// Up arrow (Material Symbols, `arrow_upward`), as an SVG path.
const ARROW_UP: &str = "M20 12l-1.41-1.41L13 16.17V4h-2v12.17l-5.58-5.59L4 12l8 8 8-8z";
/// Default offset, in dp, from which the button appears.
pub const DEFAULT_THRESHOLD: f32 = 400.0;
/// Scale of the hidden button; it grows to 1.0 with the spring.
const HIDDEN_SCALE: f32 = 0.6;

/// "Back to top" button that appears with a spring after the scroll threshold.
pub struct Md3ScrollToTop {
    content: Vec<Box<dyn Widget>>,
    state: ScrollState,
    threshold: Rc<Cell<f32>>,
    /// Told when the offset crosses the threshold: the button may be in the
    /// content that scrolls, which is not asked again just because it moved.
    _crossed: Rc<dyn Fn()>,
    spring: SpringSolver,
    reduced: bool,
    /// Text table of the last layout (pt-BR before the first one).
    strings: &'static UiStrings,
    /// Retained layout (collapsed or measuring the FAB).
    retained: RetainedContainer,
    /// Whether the last layout was the collapsed (0x0) one.
    laid_collapsed: bool,
}

impl std::fmt::Debug for Md3ScrollToTop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ScrollToTop")
            .field("threshold", &self.threshold.get())
            .field("progress", &self.progress())
            .finish_non_exhaustive()
    }
}

impl Md3ScrollToTop {
    /// `state` is the same state given to the view with `with_state`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(state: ScrollState) -> Self {
        let target = state.clone();
        let strings = UiStrings::of(Locale::default());
        let fab = Md3Fab::regular(ARROW_UP, strings.back_to_top)
            .with_on_click(move || target.request_scroll_to(0.0, 0.0));
        let retained = RetainedContainer::new();
        let threshold = Rc::new(Cell::new(DEFAULT_THRESHOLD));
        let crossed: Rc<dyn Fn()> = {
            let (flags, threshold) = (retained.flags().clone(), threshold.clone());
            // `true` so that the first scroll always tells: the page may be
            // scrolled already.
            let (state, past) = (state.clone(), Cell::new(true));
            Rc::new(move || {
                let now = state.offset() > threshold.get();
                if past.replace(now) != now {
                    flags.mark(Dirty::TICK);
                }
            })
        };
        state.observe(&crossed);
        Self {
            content: vec![Box::new(fab)],
            state,
            threshold,
            _crossed: crossed,
            spring: SpringSolver::new(0.0, SpringPreset::DefaultSpatial),
            reduced: false,
            strings,
            retained,
            laid_collapsed: true,
        }
    }

    /// Vertical offset, in dp, from which the button appears.
    pub fn with_threshold(self, px: f32) -> Self {
        if px.is_finite() && px >= 0.0 {
            self.threshold.set(px);
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        self
    }

    /// Offset threshold, in dp, from which the button appears.
    pub fn threshold(&self) -> f32 {
        self.threshold.get()
    }

    /// `true` when the button is (almost) fully visible and activatable.
    pub fn is_shown(&self) -> bool {
        self.spring.position > 0.5
    }

    /// Entry progress (0 hidden, 1 visible).
    pub fn progress(&self) -> f32 {
        self.spring.position.clamp(0.0, 1.0)
    }

    /// Accessible name of the button: the locale text of the last layout (pt-BR before the first one).
    pub fn label(&self) -> &'static str {
        self.strings.back_to_top
    }

    /// Hidden and at rest: takes no space in the layout.
    pub fn is_collapsed(&self) -> bool {
        self.progress() <= 0.0 && self.target() == 0.0
    }

    fn target(&self) -> f32 {
        if self.state.offset() > self.threshold.get() {
            1.0
        } else {
            0.0
        }
    }
}

impl Md3ScrollToTop {
    /// The spring is at rest on the target the offset asks for.
    fn at_rest(&self) -> bool {
        (self.spring.position - self.spring.target).abs() < 1e-4
            && self.spring.velocity.abs() < 1e-4
            && (self.spring.target - self.target()).abs() < 1e-4
    }
}

impl Widget for Md3ScrollToTop {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    /// Collapsed, the button is a bare node (the FAB is not laid out).
    fn layout_clean(&self) -> bool {
        if self.laid_collapsed && self.is_collapsed() {
            self.retained.is_clean()
        } else {
            self.retained.clean(&self.content)
        }
    }
    /// Idle only when the spring
    /// rests on the target the current offset asks for.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
            && self.at_rest()
            && self.is_collapsed() == self.laid_collapsed
            && self
                .content
                .iter()
                .all(|child| child.dirty_flags().is_some() && child.tick_idle())
    }

    fn id(&self) -> WidgetId {
        self.content.first().map_or(WidgetId(0), |child| child.id())
    }

    /// Hidden and still, the button takes no space (0×0 node, no
    /// child in layout or paint); while it appears or disappears, it measures the FAB.
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        iron_controls::widget_kit::expressive_support::sync_spring(
            &mut self.spring,
            SpringPreset::DefaultSpatial,
            &ctx.motion,
        );
        // The FAB label follows the locale; the child is rewritten only when the text changes.
        let strings = ctx.strings();
        if self.strings.back_to_top != strings.back_to_top {
            self.strings = strings;
            if let Some(fab) = self
                .content
                .first_mut()
                .and_then(|child| child.as_any_mut().downcast_mut::<Md3Fab>())
            {
                fab.label = strings.back_to_top.to_owned();
            }
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
        let collapsed = self.is_collapsed();
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(0.0))
            .with_height(CssValue::Dp(0.0));
        style.flex_shrink = 0.0;
        let key = RetainedContainer::children_key(&self.content) ^ u64::from(collapsed);
        let reusable = if collapsed {
            self.retained.is_clean()
        } else {
            self.retained.clean(&self.content)
        };
        if reusable && collapsed == self.laid_collapsed {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        self.laid_collapsed = collapsed;
        let start = engine.slot_cursor();
        let node = if collapsed {
            engine
                .create_flex_node(&style, ctx)
                .unwrap_or_else(|_| engine.fallback_leaf_node())
        } else {
            match self.content.first_mut() {
                Some(child) => child.laid_out(engine, ctx),
                None => engine.fallback_leaf_node(),
            }
        };
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    /// Hidden and still, the FAB is not laid out, so it is not a
    /// child either: the tree walks (focus, accessibility, hit test) would
    /// otherwise reach a focusable button with no box.
    fn children(&self) -> &[Box<dyn Widget>] {
        if self.is_collapsed() {
            &[]
        } else {
            &self.content
        }
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        if self.is_collapsed() {
            &mut []
        } else {
            &mut self.content
        }
    }

    /// The button paints only the child (the Md3Fab), with the spring's scale and opacity.
    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn paint_transform(&self, rect: LayoutRect) -> Affine2 {
        let s = HIDDEN_SCALE + (1.0 - HIDDEN_SCALE) * self.progress();
        Affine2::scale(s, s).around(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)
    }

    fn paint_opacity(&self) -> f32 {
        self.progress()
    }

    fn is_focusable(&self) -> bool {
        self.is_shown()
            && self
                .content
                .first()
                .is_some_and(|child| child.is_focusable())
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if !self.is_shown() {
            return EventResponse::Ignored;
        }
        self.content
            .first_mut()
            .map_or(EventResponse::Ignored, |child| {
                child.handle_event(event, rect)
            })
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        if !self.is_shown() {
            return None;
        }
        self.content
            .first()
            .and_then(|child| child.accessibility_node(rect))
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        self.retained.mark(Dirty::PAINT);
        if let Some(child) = self.content.first_mut() {
            child.set_reduced_motion(reduced);
        }
    }

    /// Reads the offset and advances the spring. Returns `true` only while it is moving.
    fn tick(&mut self, dt: f32) -> bool {
        let target = self.target();
        self.spring.set_target(target);
        let moving = if self.reduced {
            self.spring.position = target;
            false
        } else {
            self.spring.step(dt)
        };
        if self.is_collapsed() != self.laid_collapsed {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let child = iron_engine_core::core::dirty::tick_children(&mut self.content, dt);
        moving || child
    }
}
