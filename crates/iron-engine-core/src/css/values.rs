//! # CSS Values, Units & Math Functions (Level 4)
//!
//! Support for dynamic units (`px`, `dp`, `rem`, `em`, `%`, `vw`, `vh`, `vmin`, `vmax`,
//! and the viewport units of CSS Values 4: `svh`/`lvh`/`dvh`, `svw`/`lvw`/`dvw`),
//! environment values (`env(safe-area-inset-*)`, `env(keyboard-inset-height)`)
//! and math functions (`calc` with `+ - * /`, `min`, `max`, `clamp`) compiled
//! to layout lengths. [`CssValue::parse`] reads them from CSS text.
//!
//! ## Viewports and the environment
//!
//! The *environment* ([`CssEnv`]) is what the system covers: the safe areas
//! (status bar, gesture bar, cutout) and the on-screen keyboard. The host
//! feeds it to the [`LayoutEngine`](crate::layout::LayoutEngine)
//! (`set_safe_area`, `set_keyboard_inset`) and
//! [`render_widget_tree`](crate::core::widget::render_widget_tree) copies it
//! into [`CssContext`] every frame.
//!
//! - **large** viewport (`lvh`, `lvw`, and the classic `vh`, `vw`): the whole
//!   window, as if the keyboard and system bars were hidden;
//! - **small** viewport (`svh`, `svw`): the window minus the system bars and
//!   the keyboard *as when shown* ([`CssEnv::keyboard_shown_height`]): stable
//!   while the keyboard opens and closes;
//! - **dynamic** viewport (`dvh`, `dvw`): the window minus what covers it
//!   right now (the bars and the keyboard at its current height).
//!
//! The keyboard covers the bottom from the window edge, gesture bar
//! included: the bottom taken is the larger of the bottom safe area and the
//! keyboard.
//!
//! Zero work at rest: a widget whose layout read the environment (a viewport
//! unit, `env()` or [`CssContext::env`]) is laid out again when it changes; the
//! others keep their retained layout (see `LayoutMemo`).

pub use super::value_parse::CssParseError;
use md3_design::tokens::WindowSizeClass;

/// Evaluation context for resolving relative CSS units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CssContext {
    /// UI metrics (font and touch scale) used to resolve units.
    pub ui_metrics: crate::core::metrics::UiMetrics,
    /// Viewport width in dp.
    pub viewport_width: f32,
    /// Viewport height in dp.
    pub viewport_height: f32,
    /// Base root font size (`rem`) in dp.
    pub root_font_size: f32,
    /// Parent element font size (`em`) in dp.
    pub parent_font_size: f32,
    /// Text and layout direction (LTR by default). The renderer copies it
    /// from [`ThemeManager::text_direction`](crate::core::theme::ThemeManager::text_direction).
    pub direction: crate::core::theme::TextDirection,
    /// Interface locale (en-US by default), copied from the theme.
    pub locale: crate::locale::Locale,
    /// Physical pixels per dp of the window being laid out (1.0 by
    /// default; the hosts set the window scale factor). Widgets that raster
    /// (`Canvas2D`, chart surfaces) multiply their size by it to stay sharp on
    /// HiDPI. During paint the same value is [`frame_scale_factor`].
    pub scale_factor: f32,
    /// Slots whose material is glass, copied from
    /// [`ThemeManager::glass_slots`](crate::core::theme::ThemeManager::glass_slots).
    /// Bars, menus, sheets and floating buttons read it in `layout`
    /// through [`Self::is_glass`].
    pub glass_slots: md3_design::SlotSet,
    /// Depth of the band at the edges of the scrolling areas, in dp, copied
    /// from [`ThemeManager::scroll_edges`](crate::core::theme::ThemeManager::scroll_edges).
    pub scroll_edges: f32,
    /// Central state-layer opacities, copied from
    /// [`ThemeManager::state_layers`](crate::core::theme::ThemeManager::state_layers).
    /// Widgets that compute their state layer outside `render` (animation
    /// targets set in `tick` or on events) cache it in `layout`.
    pub state_layers: md3_design::tokens::StateLayerOpacity,
    /// Slots the theme styles per interaction state, copied from
    /// [`ThemeManager::styled_state_slots`](crate::core::theme::ThemeManager::styled_state_slots).
    /// A component reads it in `layout` to know whether its state changes
    /// animate a style change.
    pub styled_states: md3_design::SlotSet,
    /// Motion of the theme (spring scheme, duration and easing tokens, tuned
    /// springs, reduced motion), copied from
    /// [`ThemeManager::motion`](crate::core::theme::ThemeManager::motion).
    /// A component reads it in `layout` and hands it to its animations
    /// (`InteractiveTransition::set_motion`, `SpringTrack::set_motion`), so
    /// a `ThemeScope` changes the motion of its subtree.
    pub motion: md3_design::MotionTokens,
    /// The state layer switch and the press ripple of the theme, copied from
    /// [`ThemeManager::interaction_effects`](crate::core::theme::ThemeManager::interaction_effects).
    /// A pressable component reads the ripple in `layout`; the state layer
    /// switch is already applied to [`Self::state_layers`].
    pub effects: md3_design::tokens::InteractionEffects,
    /// Safe areas and keyboard (CSS `env()`); read through
    /// [`Self::env`], which records the read so retained layouts know they
    /// depend on it.
    env: CssEnv,
}

/// The environment of the window (CSS `env()`): what the system
/// draws over it, in dp. See the module docs for how the viewport units use it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CssEnv {
    /// `env(safe-area-inset-top/right/bottom/left)`: `[top, right, bottom, left]`.
    pub safe_area: [f32; 4],
    /// `env(keyboard-inset-height)`: height of the on-screen keyboard over
    /// the window bottom, from the window edge; 0 when hidden.
    pub keyboard_height: f32,
    /// Height the keyboard takes when shown, for the small viewport units:
    /// the tallest reported since the window last changed size (0 until it
    /// has been shown once), never below [`Self::keyboard_height`].
    pub keyboard_shown_height: f32,
}

/// A named environment value of `env()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CssEnvVar {
    /// `env(safe-area-inset-top)`.
    SafeAreaInsetTop,
    /// `env(safe-area-inset-right)`.
    SafeAreaInsetRight,
    /// `env(safe-area-inset-bottom)`.
    SafeAreaInsetBottom,
    /// `env(safe-area-inset-left)`.
    SafeAreaInsetLeft,
    /// `env(keyboard-inset-height)`.
    KeyboardInsetHeight,
}

impl CssEnvVar {
    /// The variable named `name` in CSS (`"safe-area-inset-top"`, ...),
    /// ASCII case-insensitive.
    pub fn from_name(name: &str) -> Option<Self> {
        const NAMES: [(&str, CssEnvVar); 5] = [
            ("safe-area-inset-top", CssEnvVar::SafeAreaInsetTop),
            ("safe-area-inset-right", CssEnvVar::SafeAreaInsetRight),
            ("safe-area-inset-bottom", CssEnvVar::SafeAreaInsetBottom),
            ("safe-area-inset-left", CssEnvVar::SafeAreaInsetLeft),
            ("keyboard-inset-height", CssEnvVar::KeyboardInsetHeight),
        ];
        NAMES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| *v)
    }
}

fn sanitize(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

impl CssEnv {
    /// Environment with these safe areas (`[top, right, bottom, left]`) and
    /// keyboard height; the shown height starts at the current one.
    /// Negative or non-finite values count as zero.
    pub fn new(safe_area: [f32; 4], keyboard_height: f32) -> Self {
        let keyboard_height = sanitize(keyboard_height);
        Self {
            safe_area: safe_area.map(sanitize),
            keyboard_height,
            keyboard_shown_height: keyboard_height,
        }
    }
    /// Same environment with the keyboard height when shown (for `svh`).
    pub fn with_keyboard_shown_height(mut self, height: f32) -> Self {
        self.keyboard_shown_height = sanitize(height);
        self
    }
    /// Value of `var` in dp.
    pub fn value(&self, var: CssEnvVar) -> f32 {
        let [top, right, bottom, left] = self.safe_area;
        match var {
            CssEnvVar::SafeAreaInsetTop => top,
            CssEnvVar::SafeAreaInsetRight => right,
            CssEnvVar::SafeAreaInsetBottom => bottom,
            CssEnvVar::SafeAreaInsetLeft => left,
            CssEnvVar::KeyboardInsetHeight => self.keyboard_height,
        }
    }
    /// What the system takes off the window height now (bars and keyboard).
    pub fn dynamic_height_inset(&self) -> f32 {
        self.safe_area[0] + self.safe_area[2].max(self.keyboard_height)
    }
    /// What it takes off the height with the keyboard shown.
    pub fn small_height_inset(&self) -> f32 {
        let keyboard = self.keyboard_shown_height.max(self.keyboard_height);
        self.safe_area[0] + self.safe_area[2].max(keyboard)
    }
    /// What it takes off the width (left and right bars, cutouts).
    pub fn width_inset(&self) -> f32 {
        self.safe_area[1] + self.safe_area[3]
    }
}

iron_thread_store::thread_store! {
    static FRAME_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// Environment reads on this thread (monotonic), for the
    /// retained layouts' dependency check.
    static ENV_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times this thread read a [`CssContext`]'s environment
/// (monotonic). A layout that saw it grow depends on the environment.
pub fn env_reads() -> u64 {
    ENV_READS.with(std::cell::Cell::get)
}

fn note_env_read() {
    ENV_READS.with(|r| r.set(r.get().wrapping_add(1)));
}

/// Scale factor of the frame being laid out and painted on this thread
/// (set by `render_widget_tree` from [`CssContext::scale_factor`]). For
/// `render`/`ordered_paint` code that has no `CssContext`.
pub fn frame_scale_factor() -> f32 {
    FRAME_SCALE.with(std::cell::Cell::get)
}

/// Sets [`frame_scale_factor`] (hosts and `render_widget_tree`).
pub fn set_frame_scale_factor(scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        FRAME_SCALE.with(|s| s.set(scale));
    }
}

impl Default for CssContext {
    fn default() -> Self {
        Self {
            ui_metrics: Default::default(),
            viewport_width: 1280.0,
            viewport_height: 800.0,
            root_font_size: 16.0,
            parent_font_size: 16.0,
            direction: Default::default(),
            locale: Default::default(),
            scale_factor: 1.0,
            glass_slots: md3_design::SlotSet::EMPTY,
            scroll_edges: 0.0,
            state_layers: md3_design::tokens::StateLayerOpacity::DEFAULT,
            styled_states: md3_design::SlotSet::EMPTY,
            motion: md3_design::MotionTokens::default(),
            effects: md3_design::tokens::InteractionEffects::DEFAULT,
            env: CssEnv::default(),
        }
    }
}

impl CssContext {
    /// Creates a context with the given viewport and default values for the rest.
    pub fn new(viewport_width: f32, viewport_height: f32) -> Self {
        let w = viewport_width.max(1.0);
        let h = viewport_height.max(1.0);
        Self {
            ui_metrics: Default::default(),
            viewport_width: w,
            viewport_height: h,
            root_font_size: 16.0,
            parent_font_size: 16.0,
            direction: Default::default(),
            locale: Default::default(),
            scale_factor: 1.0,
            glass_slots: md3_design::SlotSet::EMPTY,
            scroll_edges: 0.0,
            state_layers: md3_design::tokens::StateLayerOpacity::DEFAULT,
            styled_states: md3_design::SlotSet::EMPTY,
            motion: md3_design::MotionTokens::default(),
            effects: md3_design::tokens::InteractionEffects::DEFAULT,
            env: CssEnv::default(),
        }
    }

    /// The environment (safe areas, keyboard). Reading it marks the
    /// layout in progress as dependent on it, so a change lays it out again.
    pub fn env(&self) -> CssEnv {
        note_env_read();
        self.env
    }
    /// Same context with the environment `env`.
    pub fn with_env(mut self, env: CssEnv) -> Self {
        self.env = env;
        self
    }
    /// Same context with another viewport size.
    pub fn with_viewport(mut self, width: f32, height: f32) -> Self {
        let (w, h) = (width.max(1.0), height.max(1.0));
        self.viewport_width = w;
        self.viewport_height = h;
        self
    }
    /// Equal in everything but the environment, and in that too when
    /// `with_env` (retained layouts that read it).
    ///
    /// Runs for every clean retained widget on every layout pass, so it
    /// compares the two contexts in place, field by field, the small fields
    /// first (the motion tokens are the largest and come last).
    pub fn same_as(&self, other: &Self, with_env: bool) -> bool {
        // Every field is named: a new one does not compile until it is
        // compared here.
        let Self {
            ui_metrics,
            viewport_width,
            viewport_height,
            root_font_size,
            parent_font_size,
            direction,
            locale,
            scale_factor,
            glass_slots,
            scroll_edges,
            state_layers,
            styled_states,
            motion,
            effects,
            env,
        } = self;
        *viewport_width == other.viewport_width
            && *viewport_height == other.viewport_height
            && *root_font_size == other.root_font_size
            && *parent_font_size == other.parent_font_size
            && *scale_factor == other.scale_factor
            && *direction == other.direction
            && *locale == other.locale
            && *glass_slots == other.glass_slots
            && *scroll_edges == other.scroll_edges
            && *styled_states == other.styled_states
            && *state_layers == other.state_layers
            && *effects == other.effects
            && *ui_metrics == other.ui_metrics
            && *motion == other.motion
            && (!with_env || *env == other.env)
    }

    /// MD3 window size class derived from the viewport width.
    pub fn window_size_class(&self) -> WindowSizeClass {
        WindowSizeClass::from_width(self.viewport_width)
    }
    /// M3 window size class (Compact < 600 dp, Medium
    /// 600–839, Expanded 840–1199, Large 1200–1599, ExtraLarge ≥ 1600),
    /// computed from the width of the current layout's viewport. It is a pure function
    /// of the width: it keeps no state and creates no work at rest.
    pub fn size_class(&self) -> WindowSizeClass {
        self.window_size_class()
    }
    /// Smallest side of a touch target in the current class (48 dp in
    /// `Compact`, 0 in the others).
    pub fn min_touch_target(&self) -> f32 {
        self.size_class().min_touch_target()
    }
    /// `size` raised to the minimum touch target of the current class.
    pub fn touch_target(&self, size: f32) -> f32 {
        self.size_class().touch_target(size)
    }
    /// `true` when the direction is RTL.
    pub fn is_rtl(&self) -> bool {
        self.direction.is_rtl()
    }
    /// Sets the slots that paint glass.
    pub fn with_glass_slots(mut self, slots: md3_design::SlotSet) -> Self {
        self.glass_slots = slots;
        self
    }
    /// Sets the depth of the band at the edges of the scrolling areas.
    pub fn with_scroll_edges(mut self, depth: f32) -> Self {
        self.scroll_edges = depth;
        self
    }
    /// Sets the central state-layer opacities.
    pub fn with_state_layers(
        mut self,
        state_layers: md3_design::tokens::StateLayerOpacity,
    ) -> Self {
        self.state_layers = state_layers;
        self
    }
    /// Sets the motion of the theme.
    pub fn with_motion(mut self, motion: md3_design::MotionTokens) -> Self {
        self.motion = motion;
        self
    }
    /// Sets the state layer switch and the press ripple of the theme.
    pub fn with_effects(mut self, effects: md3_design::tokens::InteractionEffects) -> Self {
        self.effects = effects;
        self
    }
    /// Sets the slots the theme styles per interaction state.
    pub fn with_styled_states(mut self, slots: md3_design::SlotSet) -> Self {
        self.styled_states = slots;
        self
    }
    /// Central state-layer opacities of the theme.
    pub fn state_layers(&self) -> md3_design::tokens::StateLayerOpacity {
        self.state_layers
    }
    /// `true` when `slot` paints glass (its material in the theme, after
    /// reduced transparency and high contrast).
    pub fn is_glass(&self, slot: md3_design::StyleSlot) -> bool {
        self.glass_slots.contains(slot)
    }
    /// Sets the direction.
    pub fn with_direction(mut self, direction: crate::core::theme::TextDirection) -> Self {
        self.direction = direction;
        self
    }
    /// Changes the locale.
    pub fn with_locale(mut self, locale: crate::locale::Locale) -> Self {
        self.locale = locale;
        self
    }
    /// The widgets' fixed texts in the context's locale.
    pub fn strings(&self) -> &'static crate::locale::UiStrings {
        crate::locale::UiStrings::of(self.locale)
    }
    /// The window scale factor (physical pixels per dp); ignored unless
    /// finite and positive.
    pub fn with_scale_factor(mut self, scale: f32) -> Self {
        if scale.is_finite() && scale > 0.0 {
            self.scale_factor = scale;
        }
        self
    }

    /// Sets the context's UI metrics.
    pub fn with_ui_metrics(mut self, metrics: crate::core::metrics::UiMetrics) -> Self {
        let ratio = metrics.text_scale() / self.ui_metrics.text_scale();
        self.root_font_size *= ratio;
        self.parent_font_size *= ratio;
        self.ui_metrics = metrics;
        self
    }
}

/// CSS units and values with support for math expressions.
#[allow(clippy::box_collection)] // Two words in a `Vec` too many, see the size below.
#[derive(Debug, Clone, PartialEq)]
pub enum CssValue {
    /// Automatic value, resolved by the layout.
    Auto,
    /// Physical or logical pixels without scaling (`px`).
    Px(f32),
    /// Density-independent pixels (`dp`).
    Dp(f32),
    /// Multiple of the root font size (`rem`).
    Rem(f32),
    /// Multiple of the element's font size (`em`).
    Em(f32),
    /// Percentage of the layout's reference value.
    Percent(f32),
    /// Percentage of the viewport width (`vw`).
    Vw(f32),
    /// Percentage of the viewport height (`vh`).
    Vh(f32),
    /// Percentage of the viewport's smaller side (`vmin`).
    Vmin(f32),
    /// Percentage of the viewport's larger side (`vmax`).
    Vmax(f32),
    /// Percentage of the small viewport height (`svh`): system bars and the
    /// keyboard shown.
    Svh(f32),
    /// Percentage of the large viewport height (`lvh`): the whole window,
    /// same as `vh`.
    Lvh(f32),
    /// Percentage of the dynamic viewport height (`dvh`): what the bars and
    /// the keyboard leave right now.
    Dvh(f32),
    /// Percentage of the small viewport width (`svw`): without the side bars.
    Svw(f32),
    /// Percentage of the large viewport width (`lvw`), same as `vw`.
    Lvw(f32),
    /// Percentage of the dynamic viewport width (`dvw`).
    Dvw(f32),
    /// An environment value (`env()`).
    Env(CssEnvVar),
    /// A value times a number (`calc(2 * 16px)`). A length times a length is
    /// not a length: [`CssValue::parse`] rejects it.
    Mul(Box<CssValue>, f32),
    /// A value divided by a number (`calc(100% / 3)`). Division by zero
    /// resolves to 0 (CSS would give an infinite length, which a layout
    /// cannot use); any non-finite result does too.
    Div(Box<CssValue>, f32),
    /// Smallest value among the given expressions (`min()`); built by
    /// [`CssValue::min_of`].
    Min(Box<Vec<CssValue>>),
    /// Largest value among the given expressions (`max()`); built by
    /// [`CssValue::max_of`].
    Max(Box<Vec<CssValue>>),
    /// Value clamped between a minimum and a maximum (`clamp()`), as
    /// `[min, preferred, max]`; built by [`CssValue::clamp`].
    Clamp(Box<[CssValue; 3]>),
    /// Sum of two expressions (`calc()`); built by [`CssValue::sum`].
    Add(Box<[CssValue; 2]>),
    /// Subtraction of two expressions (`calc()`); built by
    /// [`CssValue::difference`].
    Sub(Box<[CssValue; 2]>),
}

// A style holds about 35 of these and every widget a style: a formula, which
// few values are, goes to the heap so that the plain ones stay this small.
const _: () = assert!(std::mem::size_of::<CssValue>() <= 16);

impl CssValue {
    /// `min(values)`.
    pub fn min_of(values: Vec<Self>) -> Self {
        Self::Min(Box::new(values))
    }

    /// `max(values)`.
    pub fn max_of(values: Vec<Self>) -> Self {
        Self::Max(Box::new(values))
    }

    /// `clamp(min, preferred, max)`.
    pub fn clamp(min: Self, preferred: Self, max: Self) -> Self {
        Self::Clamp(Box::new([min, preferred, max]))
    }

    /// `calc(a + b)`.
    pub fn sum(a: Self, b: Self) -> Self {
        Self::Add(Box::new([a, b]))
    }

    /// `calc(a - b)`.
    pub fn difference(a: Self, b: Self) -> Self {
        Self::Sub(Box::new([a, b]))
    }

    /// Evaluates the CSS value in absolute pixels given the context.
    /// A result that is not finite (an out-of-range literal, an overflowing
    /// sum) counts as unresolved, like `auto`, so it never reaches layout.
    pub fn resolve_px(&self, ctx: &CssContext) -> Option<f32> {
        self.resolve_raw(ctx).filter(|v| v.is_finite())
    }

    fn resolve_raw(&self, ctx: &CssContext) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Px(val) | Self::Dp(val) => Some(*val),
            Self::Rem(val) => Some(val * ctx.root_font_size),
            Self::Em(val) => Some(val * ctx.parent_font_size),
            // A percentage has no base here (the parent's size is
            // only known to the layout engine); `to_length` keeps it.
            Self::Percent(_) => None,
            Self::Vw(val) => Some(ctx.viewport_width * (val / 100.0)),
            Self::Vh(val) => Some(ctx.viewport_height * (val / 100.0)),
            Self::Vmin(val) => {
                let min_dim = ctx.viewport_width.min(ctx.viewport_height);
                Some(min_dim * (val / 100.0))
            }
            Self::Vmax(val) => {
                let max_dim = ctx.viewport_width.max(ctx.viewport_height);
                Some(max_dim * (val / 100.0))
            }
            Self::Lvh(val) => Some(ctx.viewport_height * (val / 100.0)),
            Self::Lvw(val) => Some(ctx.viewport_width * (val / 100.0)),
            Self::Svh(val) => {
                let h = (ctx.viewport_height - ctx.env().small_height_inset()).max(0.0);
                Some(h * (val / 100.0))
            }
            Self::Dvh(val) => {
                let h = (ctx.viewport_height - ctx.env().dynamic_height_inset()).max(0.0);
                Some(h * (val / 100.0))
            }
            Self::Svw(val) | Self::Dvw(val) => {
                let w = (ctx.viewport_width - ctx.env().width_inset()).max(0.0);
                Some(w * (val / 100.0))
            }
            Self::Env(var) => Some(ctx.env().value(*var)),
            Self::Mul(a, n) => {
                let v = a.resolve_px(ctx)? * n;
                Some(if v.is_finite() { v } else { 0.0 })
            }
            Self::Div(a, n) => {
                let v = a.resolve_px(ctx)? / n;
                Some(if v.is_finite() { v } else { 0.0 })
            }
            // Every argument must resolve; skipping one (a
            // percentage) would silently compare the others only.
            Self::Min(items) => items
                .iter()
                .map(|item| item.resolve_px(ctx))
                .try_fold(None, |acc: Option<f32>, v| {
                    v.map(|v| Some(acc.map_or(v, |m| m.min(v))))
                })
                .flatten(),
            Self::Max(items) => items
                .iter()
                .map(|item| item.resolve_px(ctx))
                .try_fold(None, |acc: Option<f32>, v| {
                    v.map(|v| Some(acc.map_or(v, |m| m.max(v))))
                })
                .flatten(),
            Self::Clamp(items) => {
                let [min, preferred, max] = items.as_ref();
                let min_v = min.resolve_px(ctx)?;
                let pref_v = preferred.resolve_px(ctx)?;
                let max_v = max.resolve_px(ctx)?;
                // CSS: max(MIN, min(VAL, MAX)); MIN wins over a smaller MAX.
                Some(pref_v.min(max_v).max(min_v))
            }
            Self::Add(items) => {
                let [a, b] = items.as_ref();
                let va = a.resolve_px(ctx)?;
                let vb = b.resolve_px(ctx)?;
                Some(va + vb)
            }
            Self::Sub(items) => {
                let [a, b] = items.as_ref();
                let va = a.resolve_px(ctx)?;
                let vb = b.resolve_px(ctx)?;
                Some(va - vb)
            }
        }
    }

    /// `true` when a percentage appears anywhere in the value.
    pub fn contains_percent(&self) -> bool {
        match self {
            Self::Percent(_) => true,
            Self::Mul(a, _) | Self::Div(a, _) => a.contains_percent(),
            Self::Add(items) | Self::Sub(items) => items.iter().any(Self::contains_percent),
            Self::Min(items) | Self::Max(items) => items.iter().any(Self::contains_percent),
            Self::Clamp(items) => items.iter().any(Self::contains_percent),
            _ => false,
        }
    }

    /// `true` when a term that is not a percentage appears in the
    /// value (`16px` in `calc(100% - 16px)`).
    pub fn contains_non_percent(&self) -> bool {
        match self {
            Self::Auto | Self::Percent(_) => false,
            Self::Mul(a, _) | Self::Div(a, _) => a.contains_non_percent(),
            Self::Add(items) | Self::Sub(items) => items.iter().any(Self::contains_non_percent),
            Self::Min(items) | Self::Max(items) => items.iter().any(Self::contains_non_percent),
            Self::Clamp(items) => items.iter().any(Self::contains_non_percent),
            _ => true,
        }
    }

    /// The value as `(percent, points)`, a percentage of the parent
    /// plus points, or `None` when it cannot be resolved (`auto`, or `min()`,
    /// `max()` and `clamp()` with a percentage, which are not linear).
    /// Sums, differences, products and quotients by a number stay linear.
    fn linear(&self, ctx: &CssContext) -> Option<(f32, f32)> {
        let finite = |(p, x): (f32, f32)| {
            if p.is_finite() && x.is_finite() {
                (p, x)
            } else {
                (0.0, 0.0)
            }
        };
        match self {
            Self::Auto => None,
            Self::Percent(p) => p.is_finite().then_some((*p, 0.0)),
            Self::Mul(a, n) => a.linear(ctx).map(|(p, x)| finite((p * n, x * n))),
            Self::Div(a, n) => a.linear(ctx).map(|(p, x)| finite((p / n, x / n))),
            Self::Add(items) => {
                let [a, b] = items.as_ref();
                let ((pa, xa), (pb, xb)) = (a.linear(ctx)?, b.linear(ctx)?);
                Some((pa + pb, xa + xb)).filter(|(p, x)| p.is_finite() && x.is_finite())
            }
            Self::Sub(items) => {
                let [a, b] = items.as_ref();
                let ((pa, xa), (pb, xb)) = (a.linear(ctx)?, b.linear(ctx)?);
                Some((pa - pb, xa - xb)).filter(|(p, x)| p.is_finite() && x.is_finite())
            }
            _ if self.contains_percent() => None,
            _ => self.resolve_px(ctx).map(|v| (0.0, v)),
        }
    }

    /// Converts to a layout [`Length`](crate::layout::Length): `auto`, a
    /// percentage (also `calc(100% / 3)`, any `calc()` of percentages only),
    /// or points. A percentage always resolves against the parent in the
    /// layout engine, never against the window. A value that mixes a
    /// percentage with another unit (`calc(100% - 16px)`) or compares one
    /// (`min(100%, 300px)`) has no form the engine takes: the parser refuses
    /// it, and a hand-built one becomes `auto`, like any unresolved value.
    pub fn to_length(&self, ctx: &CssContext) -> crate::layout::Length {
        Self::length_of(self.linear(ctx)).unwrap_or(crate::layout::Length::Auto)
    }

    /// Like [`Self::to_length`] for properties without `auto` (padding,
    /// gaps): `auto` and values that cannot be resolved become zero.
    pub fn to_length_or_zero(&self, ctx: &CssContext) -> crate::layout::Length {
        Self::length_of(self.linear(ctx)).unwrap_or(crate::layout::Length::Points(0.0))
    }

    fn length_of(linear: Option<(f32, f32)>) -> Option<crate::layout::Length> {
        use crate::layout::Length;
        match linear? {
            (p, 0.0) if p != 0.0 => Some(Length::Percent(p)),
            (0.0, x) => Some(Length::Points(x)),
            _ => None,
        }
    }
}
