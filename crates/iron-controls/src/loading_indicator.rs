//! # Material 3 Expressive Loading Indicator
//!
//! A shape that transforms (morphs) and rotates, for short waits. A 48 dp
//! container and a 38 dp indicator; without a container the indicator uses `primary`,
//! with a container (`Contained`) it uses `on_primary_container` over
//! `primary_container`. Compose's indeterminate sequence: SoftBurst,
//! Cookie9Sided, Pentagon, Pill, Sunny, Cookie4Sided and Oval, one morph every
//! 650 ms by spring (damping 0.6, stiffness 200) with 90° of rotation per
//! morph. The determinate version goes from the circle to the SoftBurst with the progress.
//!
//! Documented deviations: the shapes are radial approximations (not Compose's
//! `RoundedPolygon`) and the global rotation is locked to the cycle (450°
//! every 4.55 s instead of 360° every 4.666 s) so that the cycle repeats
//! identical frames: each frame becomes an entry in the icon atlas, and the
//! set is limited to 168 paths (24 steps per morph).

use std::cell::Cell;

use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::visibility::PaintVisibility;
use iron_engine_core::locale::{Locale, UiStrings};
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleRange};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::widget_kit::expressive_support::{centered, shape};

/// Container size of the loading indicator (dp) in the built-in look. The
/// component itself uses the theme's `loading` group.
pub const LOADING_CONTAINER_DP: f32 = 48.0;
/// Size of the morphing shape (dp) in the built-in look.
pub const LOADING_ACTIVE_DP: f32 = 38.0;
/// Seconds per shape morph.
pub const LOADING_MORPH_SECONDS: f32 = 0.65;

const SHAPE_COUNT: usize = 7;
const STEPS_PER_MORPH: usize = 24;
const SAMPLES: usize = 96;
const CYCLE: f32 = LOADING_MORPH_SECONDS * SHAPE_COUNT as f32;

/// Shapes of the indeterminate sequence, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadingShape {
    /// Circle shape.
    Circle,
    /// Soft burst shape.
    SoftBurst,
    /// Nine-sided cookie shape.
    Cookie9Sided,
    /// Pentagon shape.
    Pentagon,
    /// Pill shape.
    Pill,
    /// Sunny shape.
    Sunny,
    /// Four-sided cookie shape.
    Cookie4Sided,
    /// Oval shape.
    Oval,
}

/// Order in which the shapes morph.
pub const LOADING_SEQUENCE: [LoadingShape; SHAPE_COUNT] = [
    LoadingShape::SoftBurst,
    LoadingShape::Cookie9Sided,
    LoadingShape::Pentagon,
    LoadingShape::Pill,
    LoadingShape::Sunny,
    LoadingShape::Cookie4Sided,
    LoadingShape::Oval,
];

fn lobes(theta: f32, n: f32, depth: f32, sharpness: f32) -> f32 {
    let c = 0.5 + 0.5 * (n * theta).cos();
    1.0 - depth * (1.0 - c.powf(sharpness))
}

fn superellipse(theta: f32, b: f32, p: f32, rotation: f32) -> f32 {
    let t = theta - rotation;
    let v = t.cos().abs().powf(p) + (t.sin().abs() / b).powf(p);
    v.powf(-1.0 / p)
}

impl LoadingShape {
    /// Unnormalized radius at `theta` (radians, 0 pointing up).
    fn raw_radius(self, theta: f32) -> f32 {
        use std::f32::consts::{FRAC_PI_4, PI, TAU};
        match self {
            Self::Circle => 1.0,
            Self::SoftBurst => lobes(theta, 10.0, 0.18, 2.0),
            Self::Cookie9Sided => lobes(theta, 9.0, 0.1, 1.0),
            Self::Pentagon => {
                let n = 5.0;
                let sector = TAU / n;
                let phi = theta.rem_euclid(sector) - sector * 0.5;
                let polygon = (PI / n).cos() / phi.cos();
                0.7 * polygon + 0.3 * lobes(theta, n, 0.19, 1.0)
            }
            Self::Pill => superellipse(theta, 0.58, 4.0, FRAC_PI_4),
            Self::Sunny => lobes(theta, 8.0, 0.14, 1.6),
            Self::Cookie4Sided => lobes(theta, 4.0, 0.12, 1.0),
            Self::Oval => superellipse(theta, 0.72, 2.0, FRAC_PI_4),
        }
    }

    /// Radii at the shared sample angles, normalized to a maximum of 1.
    pub fn radii(self) -> [f32; SAMPLES] {
        let mut out = [0.0; SAMPLES];
        for (i, r) in out.iter_mut().enumerate() {
            *r = self.raw_radius(i as f32 / SAMPLES as f32 * std::f32::consts::TAU);
        }
        let max = out.iter().copied().fold(f32::EPSILON, f32::max);
        for r in &mut out {
            *r /= max;
        }
        out
    }
}

/// Step response of the Compose morph spring (damping 0.6, stiffness 200).
fn morph_spring(t: f32) -> f32 {
    let zeta = 0.6_f32;
    let omega = 200.0_f32.sqrt();
    let wd = omega * (1.0 - zeta * zeta).sqrt();
    let decay = (-zeta * omega * t).exp();
    1.0 - decay * ((wd * t).cos() + zeta / (1.0 - zeta * zeta).sqrt() * (wd * t).sin())
}

/// SVG path (24×24 box) of `from` morphed to `to`, rotated by `degrees`.
fn morph_path(from: LoadingShape, to: LoadingShape, blend: f32, degrees: f32) -> String {
    use std::fmt::Write;
    let (a, b) = (from.radii(), to.radii());
    let rotation = degrees.to_radians();
    let mut path = String::with_capacity(SAMPLES * 16);
    for (i, (&ra, &rb)) in a.iter().zip(b.iter()).enumerate().take(SAMPLES) {
        let r = (ra + (rb - ra) * blend).max(0.2) * 11.75;
        let theta = i as f32 / SAMPLES as f32 * std::f32::consts::TAU + rotation;
        let x = 12.0 + r * theta.sin();
        let y = 12.0 - r * theta.cos();
        let _ = write!(path, "{}{x:.2} {y:.2}", if i == 0 { "M" } else { "L" });
    }
    path.push('Z');
    path
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
/// Visual variant of the loading indicator.
pub enum LoadingIndicatorVariant {
    /// Shape only, in `primary`.
    #[default]
    Uncontained,
    /// Shape on a round `primary_container` container.
    Contained,
}

/// Morphing loading indicator. Indeterminate by default; see
/// [`Md3LoadingIndicator::determinate`].
#[derive(Debug, Clone)]
pub struct Md3LoadingIndicator {
    /// Widget identifier.
    pub id: WidgetId,
    /// Accessible label.
    pub label: String,
    // The variant is private and changed through `set_variant`,
    // which marks: the paint is retained by marks alone.
    variant: LoadingIndicatorVariant,
    progress: Option<f32>,
    reduced: bool,
    visibility: PaintVisibility,
    clock: f32,
    frame: Option<usize>,
    path: Arc<str>,
    shared: Option<Rc<Cell<bool>>>,
    /// Marks and retained-layout annotation (leaf).
    retained: Retained,
    strings: &'static UiStrings,
    /// Metrics of the last layout; the sizes of the container and of the
    /// shape come from the theme.
    metrics: UiMetrics,
}

impl Md3LoadingIndicator {
    /// Indeterminate indicator; `label` is the accessible name.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        let mut indicator = Self {
            id: WidgetId::next(),
            label: label.into(),
            variant: LoadingIndicatorVariant::Uncontained,
            progress: None,
            reduced: false,
            visibility: PaintVisibility::optimistic(),
            clock: 0.0,
            frame: None,
            path: Arc::from(""),
            shared: None,
            retained: Retained::new(),
            strings: UiStrings::of(Locale::default()),
            metrics: UiMetrics::default(),
        };
        indicator.refresh_path();
        indicator
    }

    with_id_builder!();

    /// Determinate indicator: circle → SoftBurst as `progress` goes 0 → 1.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn determinate(label: impl Into<String>, progress: f32) -> Self {
        let mut indicator = Self::new(label);
        indicator.set_progress(progress);
        indicator
    }

    /// Sets the visual variant.
    pub fn with_variant(mut self, variant: LoadingIndicatorVariant) -> Self {
        self.set_variant(variant);
        self
    }

    /// Visual variant.
    pub fn variant(&self) -> LoadingIndicatorVariant {
        self.variant
    }

    /// A new visual variant (repaints the indicator).
    pub fn set_variant(&mut self, variant: LoadingIndicatorVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Shared run flag: the animation advances only while it is `true`
    /// (for example, while a request is in flight).
    pub fn with_running_flag(mut self, running: Rc<Cell<bool>>) -> Self {
        self.shared = Some(running);
        self
    }

    /// Programmatic determinate value (clamped; NaN ignored).
    pub fn set_progress(&mut self, progress: f32) {
        if progress.is_finite() {
            self.progress = Some(progress.clamp(0.0, 1.0));
            self.refresh_path();
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Switches to indeterminate progress.
    pub fn set_indeterminate(&mut self) {
        self.progress = None;
        self.refresh_path();
        self.retained.mark(Dirty::PAINT);
    }

    /// Progress from 0.0 to 1.0, or `None` when indeterminate.
    pub fn progress(&self) -> Option<f32> {
        self.progress
    }

    /// Index of the current indeterminate frame (0..168) or the determinate step.
    pub fn frame(&self) -> Option<usize> {
        self.frame
    }

    /// SVG path being painted (24×24 box).
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether the shape is currently animating.
    pub fn is_animating(&self) -> bool {
        self.progress.is_none()
            && !self.reduced
            && self.visibility.is_visible()
            && self.shared.as_ref().is_none_or(|flag| flag.get())
    }

    fn refresh_path(&mut self) {
        let (frame, path) = match self.progress {
            Some(p) => {
                let step = (p * 100.0).round() as usize;
                let blend = step as f32 / 100.0;
                // Circle rotated by 18° (360/20) as in Compose, turning with progress.
                (
                    1000 + step,
                    morph_path(
                        LoadingShape::Circle,
                        LoadingShape::SoftBurst,
                        blend,
                        18.0 + blend * 180.0,
                    ),
                )
            }
            None if self.reduced => (
                2000,
                morph_path(LoadingShape::SoftBurst, LoadingShape::SoftBurst, 0.0, 0.0),
            ),
            None => {
                let index = (self.clock / LOADING_MORPH_SECONDS).floor() as usize % SHAPE_COUNT;
                let shape_at = |i: usize| {
                    LOADING_SEQUENCE
                        .get(i % SHAPE_COUNT)
                        .copied()
                        .unwrap_or(LoadingShape::Circle)
                };
                let local = self.clock - index as f32 * LOADING_MORPH_SECONDS;
                let step = ((local / LOADING_MORPH_SECONDS) * STEPS_PER_MORPH as f32)
                    .floor()
                    .min(STEPS_PER_MORPH as f32 - 1.0) as usize;
                let frame = index * STEPS_PER_MORPH + step;
                if self.frame == Some(frame) {
                    return;
                }
                let t = step as f32 / STEPS_PER_MORPH as f32 * LOADING_MORPH_SECONDS;
                let blend = morph_spring(t);
                let clock = index as f32 * LOADING_MORPH_SECONDS + t;
                let degrees = index as f32 * 90.0 + 90.0 * blend + 450.0 * clock / CYCLE;
                (
                    frame,
                    morph_path(shape_at(index), shape_at(index + 1), blend, degrees),
                )
            }
        };
        if self.frame != Some(frame) {
            self.frame = Some(frame);
            self.path = Arc::from(path);
        }
    }

    fn colors(&self, theme: &ThemeManager) -> (Argb, Argb) {
        let s = theme.scheme();
        match self.variant {
            LoadingIndicatorVariant::Uncontained => (Argb::TRANSPARENT, s.primary),
            LoadingIndicatorVariant::Contained => (s.primary_container, s.on_primary_container),
        }
    }
}

impl Widget for Md3LoadingIndicator {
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

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.visibility.set_wakeup(wake);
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

    /// `label` is public but only read by the accessibility tree; what is
    /// drawn changes through setters that mark.
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// Determinate does not animate (not even by `tick`); indeterminate animates without stopping.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.progress.is_some()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        if self.metrics != ctx.ui_metrics {
            self.metrics = ctx.ui_metrics;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let container = self.metrics.components().loading.container;
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(container))
            .with_height(CssValue::Dp(container));
        style.min_width = CssValue::Dp(container);
        style.min_height = CssValue::Dp(container);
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
        self.visibility.note(rect, clip);
        let (container, _) = self.colors(theme);
        if container.a() > 0 {
            let side = self.metrics.components().loading.container;
            let c = centered(rect, side, side);
            out.push(shape(
                c,
                clip,
                [side * 0.5; 4],
                container,
                Argb::TRANSPARENT,
                0.0,
            ));
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let (_, color) = self.colors(theme);
        let active = self.metrics.components().loading.active;
        let size = active as u32;
        out.push(TextDrawCommand::vector_path(
            self.path.clone(),
            rect.x + (rect.width - active) * 0.5,
            rect.y + (rect.height - active) * 0.5,
            size,
            color.to_linear_f32_rgba(),
            clip.intersect(rect).to_array(),
        ));
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced != reduced {
            self.reduced = reduced;
            self.frame = None;
            self.refresh_path();
            self.retained.mark(Dirty::PAINT);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0.0 || !self.is_animating() {
            return false;
        }
        self.clock = (self.clock + dt) % CYCLE;
        self.refresh_path();
        self.retained.mark(Dirty::PAINT);
        true
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let node = AccessibleNode::new(self.id, AccessibilityRole::ProgressBar, rect)
            .with_label(self.label.clone());
        Some(match self.progress {
            Some(p) => node
                .with_value(format!("{:.0}%", p * 100.0))
                .with_range(AccessibleRange::new(f64::from(p) * 100.0, 0.0, 100.0)),
            None => node.with_value(self.strings.loading),
        })
    }
}
