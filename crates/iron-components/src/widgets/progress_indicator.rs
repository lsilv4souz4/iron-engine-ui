//! # Material 3 Expressive progress indicators
//!
//! `Md3LinearProgressIndicator` and `Md3CircularProgressIndicator`, flat or
//! wavy (amplitude and wavelength), determinate or indeterminate,
//! with a gap between indicator and track and a stop dot at the end of the linear
//! track. Values from the Compose Material 3 tokens (`LinearProgressIndicatorTokens`,
//! `CircularProgressIndicatorTokens`): thickness 4 dp, gap 4 dp, stop dot
//! 4 dp, linear wave 10 dp high (amplitude 3 dp, wavelength
//! 40 dp determinate and 20 dp indeterminate), circle of 40 dp (48 dp
//! wavy, amplitude 1.6 dp, wavelength 15 dp). Indicator in `primary`,
//! track in `secondary_container`.
//!
//! The indeterminate animation (and the wave shift) only runs while the
//! indicator is on screen and, when bound to a `ProgressController`,
//! while the controller is `running`. With reduced motion the
//! indicator shows a static state and `tick` returns `false`.

use std::cell::RefCell;

use iron_engine_core::core::visibility::PaintVisibility;
use iron_engine_core::locale::{Locale, UiStrings};
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;
use md3_design::motion::{CubicBezier, SpringPreset};
use md3_design::{ComponentMetrics, ProgressMetrics};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleRange};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::reactive::DisposableSubscription;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::ExpressiveSpring;
use super::progress::{ProgressController, ProgressSnapshot};

/// Wavelength of the determinate linear, in dp.
pub const LINEAR_DETERMINATE_WAVELENGTH_DP: f32 = 40.0;
/// Wavelength of the indeterminate linear, in dp.
pub const LINEAR_INDETERMINATE_WAVELENGTH_DP: f32 = 20.0;
/// Wave amplitude of the circular, in dp.
pub const CIRCULAR_WAVE_AMPLITUDE_DP: f32 = 1.6;
/// Wavelength of the circular, in dp.
pub const CIRCULAR_WAVELENGTH_DP: f32 = 15.0;

type HostWake = Arc<dyn Fn() + Send + Sync>;

/// Cycle of the indeterminate linear (Compose: 1750 ms).
const LINEAR_CYCLE: f32 = 1.75;
/// Cycle of the indeterminate circular.
const CIRCULAR_CYCLE: f32 = 1.333;
/// Distance between the points that draw curved strokes (dp).
const DOT_SPACING: f32 = 1.25;
const MAX_DOTS: usize = 480;

/// Relative amplitude from Compose: flat near the start and the end.
fn amplitude_for(progress: f32) -> f32 {
    if progress <= 0.1 || progress >= 0.95 {
        0.0
    } else {
        1.0
    }
}

fn eased(curve: CubicBezier, start: f32, duration: f32, t: f32) -> f32 {
    curve.evaluate(((t - start) / duration).clamp(0.0, 1.0))
}

use super::progress_support::{progress_bar, progress_dot as dot};

/// State common to both indicators.
#[derive(Clone)]
struct ProgressCore {
    label: String,
    progress: Option<f32>,
    controller: Option<ProgressController>,
    observed: Option<ProgressSnapshot>,
    wake: Rc<RefCell<Option<HostWake>>>,
    subscription: Option<Rc<DisposableSubscription>>,
    wavy: bool,
    /// Circular indicators keep their own amplitude; linear ones follow the theme.
    circular: bool,
    /// Amplitude set by the app; `None` follows the default of the shape.
    amplitude: Option<f32>,
    wavelength: Option<f32>,
    /// Thickness set by the app; `None` follows the theme.
    thickness: Option<f32>,
    /// Track gap set by the app; `None` follows the theme.
    track_gap: Option<f32>,
    /// Sizes of the theme, as of the last layout.
    theme: ProgressMetrics,
    reduced: bool,
    /// Updated in `render`: the clipped area is non-empty.
    visibility: PaintVisibility,
    displayed: ExpressiveSpring,
    amplitude_motion: ExpressiveSpring,
    clock: f32,
    wave_offset: f32,
    strings: &'static UiStrings,
}

impl std::fmt::Debug for ProgressCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProgressCore")
            .field("label", &self.label)
            .field("progress", &self.progress)
            .field("bound", &self.controller.is_some())
            .field("wavy", &self.wavy)
            .finish_non_exhaustive()
    }
}

impl ProgressCore {
    fn new(label: String, progress: Option<f32>, circular: bool) -> Self {
        let progress = progress.map(|p| {
            if p.is_finite() {
                p.clamp(0.0, 1.0)
            } else {
                0.0
            }
        });
        let shown = progress.unwrap_or(0.0);
        Self {
            label,
            progress,
            controller: None,
            observed: None,
            wake: Rc::new(RefCell::new(None)),
            subscription: None,
            wavy: false,
            circular,
            amplitude: None,
            wavelength: None,
            thickness: None,
            track_gap: None,
            theme: ComponentMetrics::MATERIAL3.progress,
            reduced: false,
            visibility: PaintVisibility::optimistic(),
            displayed: ExpressiveSpring::new(shown, SpringPreset::DefaultEffects, 0.0005),
            amplitude_motion: ExpressiveSpring::new(
                Self::amplitude_target(progress),
                SpringPreset::DefaultEffects,
                0.001,
            ),
            clock: 0.0,
            wave_offset: 0.0,
            strings: UiStrings::of(Locale::default()),
        }
    }

    /// Stroke thickness: the app's, or the theme's.
    fn thickness(&self) -> f32 {
        self.thickness.unwrap_or(self.theme.thickness)
    }

    /// Gap between the active indicator and the track.
    fn track_gap(&self) -> f32 {
        self.track_gap.unwrap_or(self.theme.track_gap)
    }

    /// Maximum wave amplitude in dp.
    fn amplitude(&self) -> f32 {
        match self.amplitude {
            Some(amplitude) => amplitude.clamp(0.0, self.thickness().max(1.0)),
            None if self.circular => CIRCULAR_WAVE_AMPLITUDE_DP,
            None => self.theme.wave_amplitude,
        }
    }

    /// Takes the theme sizes; true when they changed.
    fn follow_theme(&mut self, ctx: &CssContext) -> bool {
        let theme = ctx.ui_metrics.components().progress;
        let changed = self.theme != theme;
        self.theme = theme;
        changed
    }

    fn amplitude_target(progress: Option<f32>) -> f32 {
        progress.map_or(1.0, amplitude_for)
    }

    /// A change of the controller marks the indicator (`flags`), so
    /// a bound indicator can rest: the containers above, which remember an
    /// idle subtree until something is marked, visit it on a change.
    fn bind(&mut self, controller: ProgressController, flags: DirtyFlags) {
        let snapshot = controller.snapshot();
        self.observed = Some(snapshot);
        self.apply(snapshot.value, false);
        let wake = self.wake.clone();
        self.subscription = Some(Rc::new(controller.subscribe_disposable(move || {
            flags.mark(Dirty::PAINT | Dirty::TEXT);
            let callback = wake.borrow().clone();
            if let Some(wake) = callback {
                wake();
            }
        })));
        self.controller = Some(controller);
    }

    /// Programmatic value change (no callbacks exist for indicators).
    fn apply(&mut self, progress: Option<f32>, animate: bool) {
        let progress = progress
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 1.0));
        self.progress = progress;
        if let Some(p) = progress {
            if animate {
                self.displayed.set_target(p);
            } else {
                self.displayed.snap_to(p);
            }
        }
        self.amplitude_motion
            .set_target(Self::amplitude_target(progress));
    }

    /// No `tick` has work: the controller (if any) holds what was
    /// observed, the value is determinate and there is no endless wave.
    fn idle(&self) -> bool {
        self.controller
            .as_ref()
            .is_none_or(|c| self.observed == Some(c.snapshot()))
            && self.progress.is_some()
            && !self.wavy
    }

    fn running(&self) -> bool {
        self.observed.is_none_or(|s| s.running)
    }

    fn animation_allowed(&self) -> bool {
        !self.reduced && self.visibility.is_visible() && self.running()
    }

    fn displayed_progress(&self) -> Option<f32> {
        self.progress
            .map(|_| self.displayed.value().clamp(0.0, 1.0))
    }

    fn amplitude_now(&self) -> f32 {
        if self.wavy {
            self.amplitude() * self.amplitude_motion.value().clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        self.displayed.set_reduced_motion(reduced);
        self.amplitude_motion.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32, wavelength: f32) -> bool {
        let mut changed = false;
        if let Some(controller) = &self.controller {
            let snapshot = controller.snapshot();
            if self.observed != Some(snapshot) {
                self.observed = Some(snapshot);
                self.apply(snapshot.value, true);
                changed = true;
            }
        }
        let moving = self.displayed.tick(dt);
        let amplitude = self.amplitude_motion.tick(dt);
        let valid = dt.is_finite() && dt > 0.0;
        let allowed = valid && self.animation_allowed();
        let cycling = allowed && self.progress.is_none();
        if cycling {
            self.clock = (self.clock + dt) % (LINEAR_CYCLE * CIRCULAR_CYCLE * 1000.0);
        }
        let waving = allowed && self.amplitude_now() > 0.0;
        if waving {
            // The wave travels one wavelength per second, as in Compose.
            self.wave_offset = (self.wave_offset + dt * wavelength) % wavelength.max(1.0);
        }
        changed || moving || amplitude || cycling || waving
    }

    fn mark_painted(&self, rect: LayoutRect, clip: LayoutRect) {
        self.visibility.note(rect, clip);
    }

    fn accessibility_node(&self, id: WidgetId, rect: LayoutRect) -> AccessibleNode {
        let node = AccessibleNode::new(id, AccessibilityRole::ProgressBar, rect)
            .with_label(self.label.clone());
        match self.progress {
            Some(p) => node
                .with_value(format!("{:.0}%", p * 100.0))
                .with_range(AccessibleRange::new(f64::from(p) * 100.0, 0.0, 100.0)),
            None => node.with_value(self.strings.indeterminate),
        }
    }

    fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.visibility.set_wakeup(wake.clone());
        *self.wake.borrow_mut() = Some(wake);
    }
}

macro_rules! progress_builders {
    () => {
        /// Binds the indicator to shared progress state: `value: None` is
        /// indeterminate and the animation runs only while `running`.
        pub fn bound(label: impl Into<String>, controller: ProgressController) -> Self {
            let mut indicator = Self::indeterminate(label);
            let flags = indicator.retained.flags().clone();
            indicator.core.bind(controller, flags);
            indicator
        }

        /// Expressive wavy shape for the active indicator.
        pub fn with_wavy(mut self, wavy: bool) -> Self {
            self.core.wavy = wavy;
            self
        }

        /// Maximum wave amplitude in dp (clamped to 0..=thickness).
        pub fn with_amplitude(mut self, amplitude_dp: f32) -> Self {
            if amplitude_dp.is_finite() {
                self.core.amplitude = Some(amplitude_dp);
            }
            self
        }

        /// Wavelength in dp (minimum 4 dp).
        pub fn with_wavelength(mut self, wavelength_dp: f32) -> Self {
            if wavelength_dp.is_finite() {
                self.core.wavelength = Some(wavelength_dp.max(4.0));
            }
            self
        }

        /// Stroke thickness of indicator and track (1..=16 dp).
        pub fn with_thickness(mut self, thickness_dp: f32) -> Self {
            if thickness_dp.is_finite() {
                self.core.thickness = Some(thickness_dp.clamp(1.0, 16.0));
            }
            self
        }

        /// Gap between the active indicator and the track (0 hides no track).
        pub fn with_track_gap(mut self, gap_dp: f32) -> Self {
            if gap_dp.is_finite() {
                self.core.track_gap = Some(gap_dp.max(0.0));
            }
            self
        }

        /// Programmatic determinate value (clamped, NaN ignored). Animated.
        pub fn set_progress(&mut self, value: f32) {
            if value.is_finite() {
                self.core.apply(Some(value), true);
                self.retained.mark(Dirty::PAINT);
            }
        }

        /// Returns the indicator to indeterminate mode.
        pub fn set_indeterminate(&mut self) {
            self.core.apply(None, true);
            self.retained.mark(Dirty::PAINT);
        }

        /// Target value; `None` while indeterminate.
        pub fn progress(&self) -> Option<f32> {
            self.core.progress
        }

        /// Value being painted (follows the target with a spring).
        pub fn displayed_progress(&self) -> Option<f32> {
            self.core.displayed_progress()
        }

        /// Whether the indicator is wavy.
        pub fn is_wavy(&self) -> bool {
            self.core.wavy
        }

        /// Current wave amplitude in dp (0 when flat or near 0%/100%).
        pub fn current_amplitude(&self) -> f32 {
            self.core.amplitude_now()
        }

        /// Whether the indeterminate cycle or the wave would advance on the next tick.
        pub fn is_animating(&self) -> bool {
            self.core.animation_allowed()
                && (self.core.progress.is_none() || self.core.amplitude_now() > 0.0)
        }
    };
}

/// Ranges of a linear indicator in dp, for tests and custom painting.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LinearProgressGeometry {
    /// Active indicator segments `(x_start, x_end)`.
    pub active: Vec<(f32, f32)>,
    /// Track segments `(x_start, x_end)`, separated from the active ones by the gap.
    pub track: Vec<(f32, f32)>,
    /// Stop indicator at the end of the track (determinate only).
    pub stop: Option<LayoutRect>,
    /// Wave amplitude in dp.
    pub amplitude: f32,
    /// Vertical center of the indicator, in dp.
    pub center_y: f32,
}

/// Linear progress indicator (flat or wavy, determinate or indeterminate).
#[derive(Debug, Clone)]
pub struct Md3LinearProgressIndicator {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    /// Widget identifier.
    pub id: WidgetId,
    core: ProgressCore,
    stop_indicator: bool,
    width: Option<f32>,
    /// Marks and retained layout annotation (leaf).
    retained: Retained,
}

impl Md3LinearProgressIndicator {
    with_id_builder!();
    /// Determinate indicator; `label` is the accessible name.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn determinate(label: impl Into<String>, value: f32) -> Self {
        Self {
            motion_seen: Default::default(),
            id: WidgetId::next(),
            core: ProgressCore::new(label.into(), Some(value), false),
            stop_indicator: true,
            width: None,
            retained: Retained::new(),
        }
    }

    /// Indeterminate linear indicator; `label` is the accessible name.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn indeterminate(label: impl Into<String>) -> Self {
        Self {
            motion_seen: Default::default(),
            id: WidgetId::next(),
            core: ProgressCore::new(label.into(), None, false),
            stop_indicator: true,
            width: None,
            retained: Retained::new(),
        }
    }

    progress_builders!();

    /// Stop indicator at the end of the track (determinate only; default on).
    pub fn with_stop_indicator(mut self, stop: bool) -> Self {
        self.stop_indicator = stop;
        self
    }

    /// Fixed width in dp; by default the indicator fills its parent.
    pub fn with_width(mut self, width_dp: f32) -> Self {
        self.width = (width_dp.is_finite() && width_dp > 0.0).then_some(width_dp);
        self
    }

    fn wavelength(&self) -> f32 {
        self.core
            .wavelength
            .unwrap_or(if self.core.progress.is_some() {
                LINEAR_DETERMINATE_WAVELENGTH_DP
            } else {
                LINEAR_INDETERMINATE_WAVELENGTH_DP
            })
    }

    /// Allocation height: thickness, or the 10 dp wave container.
    pub fn container_height(&self) -> f32 {
        if self.core.wavy {
            self.core
                .theme
                .wavy_height
                .max(self.core.thickness() + 2.0 * self.core.amplitude())
        } else {
            self.core.thickness()
        }
    }

    /// Active fractions of the bar, before the gap is applied.
    fn active_fractions(&self) -> Vec<(f32, f32)> {
        match self.core.displayed_progress() {
            Some(p) => vec![(0.0, p)],
            None if self.core.reduced => vec![(0.0, 0.4)],
            None => {
                let t = (self.core.clock % LINEAR_CYCLE) * 1000.0;
                let head1 = eased(CubicBezier::new(0.2, 0.0, 0.8, 1.0), 0.0, 750.0, t);
                let tail1 = eased(CubicBezier::new(0.4, 0.0, 1.0, 1.0), 333.0, 850.0, t);
                let head2 = eased(CubicBezier::new(0.0, 0.0, 0.65, 1.0), 1000.0, 567.0, t);
                let tail2 = eased(CubicBezier::new(0.1, 0.0, 0.45, 1.0), 1267.0, 533.0, t);
                [(tail1, head1), (tail2, head2)]
                    .into_iter()
                    .filter(|(a, b)| b - a > 0.0005)
                    .collect()
            }
        }
    }

    /// Geometry of the indicator inside `rect`.
    pub fn geometry(&self, rect: LayoutRect) -> LinearProgressGeometry {
        let thickness = self.core.thickness();
        let gap = self.core.track_gap();
        let stop_size = self.core.theme.stop;
        let (x0, w) = (rect.x, rect.width.max(0.0));
        let x1 = x0 + w;
        let active: Vec<(f32, f32)> = self
            .active_fractions()
            .into_iter()
            .map(|(a, b)| (x0 + a * w, x0 + b * w))
            .filter(|(a, b)| b > a)
            .collect();
        // The track fills what the active segments (plus gaps) leave free.
        let mut track = Vec::new();
        let mut cursor = x0;
        for &(a, b) in &active {
            let end = a - gap;
            if end - cursor >= thickness * 0.5 {
                track.push((cursor, end));
            }
            cursor = cursor.max(b + gap);
        }
        if x1 - cursor >= thickness * 0.5 {
            track.push((cursor, x1));
        }
        let center_y = rect.y + rect.height * 0.5;
        let stop = (self.stop_indicator && self.core.progress.is_some())
            .then(|| track.last().copied())
            .flatten()
            .filter(|&(_, end)| (end - x1).abs() < 0.01)
            .filter(|_| stop_size > 0.0)
            .filter(|&(start, end)| end - start >= stop_size)
            .map(|_| {
                let s = stop_size.min(thickness);
                LayoutRect::new(x1 - (thickness + s) * 0.5, center_y - s * 0.5, s, s)
            });
        LinearProgressGeometry {
            active,
            track,
            stop,
            amplitude: self.core.amplitude_now(),
            center_y,
        }
    }
}

impl Widget for Md3LinearProgressIndicator {
    fn ignores_position(&self) -> bool {
        true
    }
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.core.set_wake(wake);
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// Idle when nothing was marked and the core has no work: a bound
    /// controller marks the indicator on a change (before, a bound
    /// indicator was never idle), the value is determinate and there is no
    /// wave (the wave runs endlessly).
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.core.idle()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.core.displayed.set_motion(&ctx.motion);
        self.core.amplitude_motion.set_motion(&ctx.motion);
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        self.core.strings = ctx.strings();
        if self.core.follow_theme(ctx) {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let mut style = FlexDivStyle::row().with_height(CssValue::Dp(self.container_height()));
        style.width = self.width.map_or(CssValue::Percent(100.0), CssValue::Dp);
        style.min_height = CssValue::Dp(self.container_height());
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.core.mark_painted(rect, clip);
        let s = theme.scheme();
        let geometry = self.geometry(rect);
        let t = self.core.thickness();
        let cy = geometry.center_y;
        for &(a, b) in &geometry.track {
            out.push(progress_bar(
                LayoutRect::new(a, cy - t * 0.5, (b - a).max(t * 0.5), t),
                clip,
                t * 0.5,
                s.secondary_container,
            ));
        }
        if let Some(stop) = geometry.stop {
            out.push(progress_bar(stop, clip, stop.width * 0.5, s.primary));
        }
        let amplitude = geometry.amplitude;
        let total: f32 = geometry.active.iter().map(|(a, b)| b - a).sum();
        if amplitude <= 0.01 {
            for &(a, b) in &geometry.active {
                out.push(progress_bar(
                    LayoutRect::new(a, cy - t * 0.5, (b - a).max(t), t),
                    clip,
                    t * 0.5,
                    s.primary,
                ));
            }
            return;
        }
        // Wavy stroke drawn as overlapping round dots along the sine wave.
        let spacing = DOT_SPACING.max(total / MAX_DOTS as f32);
        let wavelength = self.wavelength();
        let k = std::f32::consts::TAU / wavelength;
        for &(a, b) in &geometry.active {
            let (a, b) = (a + t * 0.5, (b - t * 0.5).max(a + t * 0.5));
            let steps = ((b - a) / spacing).ceil().max(1.0) as usize;
            for i in 0..=steps {
                let x = a + (b - a) * i as f32 / steps as f32;
                let y = cy + amplitude * ((x - rect.x - self.core.wave_offset) * k).sin();
                out.push(dot(x, y, t, clip, s.primary));
            }
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.core.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let wavelength = self.wavelength();
        let moving = self.core.tick(dt, wavelength);
        if moving {
            self.retained.mark(Dirty::PAINT);
        }
        moving
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(self.core.accessibility_node(self.id, rect))
    }
}

/// Arcs of a circular indicator, in turns (0 = top, clockwise).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CircularProgressGeometry {
    /// Active arcs `(start, sweep)`.
    pub active: Vec<(f32, f32)>,
    /// Track arcs `(start, sweep)`.
    pub track: Vec<(f32, f32)>,
    /// Radius of the stroke center line (dp).
    pub radius: f32,
    /// Wave amplitude, in dp.
    pub amplitude: f32,
}

/// Circular progress indicator (flat or wavy, determinate or indeterminate).
#[derive(Debug, Clone)]
pub struct Md3CircularProgressIndicator {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    /// Widget identifier.
    pub id: WidgetId,
    core: ProgressCore,
    size: Option<f32>,
    /// Marks and retained layout annotation (leaf).
    retained: Retained,
}

impl Md3CircularProgressIndicator {
    with_id_builder!();
    /// Determinate circular indicator; `label` is the accessible name.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn determinate(label: impl Into<String>, value: f32) -> Self {
        Self {
            motion_seen: Default::default(),
            id: WidgetId::next(),
            core: ProgressCore::new(label.into(), Some(value), true),
            size: None,
            retained: Retained::new(),
        }
    }

    /// Indeterminate circular indicator; `label` is the accessible name.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn indeterminate(label: impl Into<String>) -> Self {
        Self {
            motion_seen: Default::default(),
            id: WidgetId::next(),
            core: ProgressCore::new(label.into(), None, true),
            size: None,
            retained: Retained::new(),
        }
    }

    progress_builders!();

    /// Diameter in dp (default 40, or 48 when wavy).
    pub fn with_size(mut self, size_dp: f32) -> Self {
        self.size = (size_dp.is_finite() && size_dp > 0.0).then_some(size_dp.max(16.0));
        self
    }

    /// Diameter in dp (default 40, or 48 when wavy).
    pub fn diameter(&self) -> f32 {
        self.size.unwrap_or(if self.core.wavy {
            self.core.theme.circular_wavy
        } else {
            self.core.theme.circular
        })
    }

    fn wavelength(&self) -> f32 {
        self.core.wavelength.unwrap_or(CIRCULAR_WAVELENGTH_DP)
    }

    fn radius(&self) -> f32 {
        let max_amp = if self.core.wavy {
            self.core.amplitude()
        } else {
            0.0
        };
        ((self.diameter() - self.core.thickness()) * 0.5 - max_amp).max(1.0)
    }

    fn active_arcs(&self) -> Vec<(f32, f32)> {
        match self.core.displayed_progress() {
            Some(p) => vec![(0.0, p)],
            None if self.core.reduced => vec![(0.0, 0.3)],
            None => {
                let cycle = (self.core.clock / CIRCULAR_CYCLE).floor();
                let p = (self.core.clock % CIRCULAR_CYCLE) / CIRCULAR_CYCLE;
                let curve = CubicBezier::emphasized();
                let head = 0.75 * curve.evaluate((p / 0.5).min(1.0));
                let tail = 0.75 * curve.evaluate(((p - 0.5) / 0.5).max(0.0));
                let base = cycle * 0.75 + self.core.clock * 0.25;
                vec![((base + tail).rem_euclid(1.0), 0.05 + head - tail)]
            }
        }
    }

    /// Geometry of the indicator inside `rect`.
    pub fn geometry(&self, _rect: LayoutRect) -> CircularProgressGeometry {
        let radius = self.radius();
        let gap_turns =
            (self.core.track_gap() + self.core.thickness()) / (std::f32::consts::TAU * radius);
        let active: Vec<_> = self
            .active_arcs()
            .into_iter()
            .filter(|(_, sweep)| *sweep > 0.0005)
            .collect();
        let used: f32 = active.iter().map(|(_, s)| s).sum();
        let track = match active.first() {
            None => vec![(0.0, 1.0)],
            Some(&(start, sweep)) => {
                let remaining = 1.0 - used.min(1.0) - 2.0 * gap_turns;
                if remaining > 0.0 {
                    vec![((start + sweep + gap_turns).rem_euclid(1.0), remaining)]
                } else {
                    Vec::new()
                }
            }
        };
        CircularProgressGeometry {
            active,
            track,
            radius,
            amplitude: self.core.amplitude_now(),
        }
    }
}

impl Widget for Md3CircularProgressIndicator {
    fn ignores_position(&self) -> bool {
        true
    }
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.core.set_wake(wake);
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// Idle when nothing was marked and the core has no work: a bound
    /// controller marks the indicator on a change (before, a bound
    /// indicator was never idle), the value is determinate and there is no
    /// wave (the wave runs endlessly).
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.core.idle()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        self.core.displayed.set_motion(&ctx.motion);
        self.core.amplitude_motion.set_motion(&ctx.motion);
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        self.core.strings = ctx.strings();
        if self.core.follow_theme(ctx) {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let d = self.diameter();
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(d))
            .with_height(CssValue::Dp(d));
        style.min_width = CssValue::Dp(d);
        style.min_height = CssValue::Dp(d);
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.core.mark_painted(rect, clip);
        let s = theme.scheme();
        let g = self.geometry(rect);
        let (cx, cy) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
        let t = self.core.thickness();
        let waves = (std::f32::consts::TAU * g.radius / self.wavelength())
            .round()
            .max(1.0);
        let offset = self.core.wave_offset / self.wavelength();
        let mut arc = |start: f32, sweep: f32, amplitude: f32, color: Argb| {
            let length = sweep * std::f32::consts::TAU * g.radius;
            let steps = (length / DOT_SPACING).ceil().clamp(1.0, MAX_DOTS as f32) as usize;
            for i in 0..=steps {
                let turn = start + sweep * i as f32 / steps as f32;
                let angle = turn * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                let r =
                    g.radius + amplitude * ((turn * waves - offset) * std::f32::consts::TAU).sin();
                out.push(dot(
                    cx + r * angle.cos(),
                    cy + r * angle.sin(),
                    t,
                    clip,
                    color,
                ));
            }
        };
        for &(start, sweep) in &g.track {
            arc(start, sweep, 0.0, s.secondary_container);
        }
        for &(start, sweep) in &g.active {
            arc(start, sweep, g.amplitude, s.primary);
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.core.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let wavelength = self.wavelength();
        let moving = self.core.tick(dt, wavelength);
        if moving {
            self.retained.mark(Dirty::PAINT);
        }
        moving
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(self.core.accessibility_node(self.id, rect))
    }
}
