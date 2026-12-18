//! Easing curves: the classic Penner family, CSS `steps()` and `linear()`,
//! curves read from a path, and a few character curves (jitter, slow middle,
//! wiggle, tuned bounce). The Material 3 curves and springs stay available and
//! remain the default of every API that does not name a curve.

use super::spring::{SpringPreset, SpringSolver};
use super::CubicBezier;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::fmt;
use std::sync::Arc;

/// Anything that maps normalized time to eased progress.
///
/// Implemented for [`Ease`], [`CubicBezier`] and `Fn(f32) -> f32` closures; wrap
/// one with [`Ease::custom`] to use it wherever an [`Ease`] is taken.
pub trait EaseCurve: Send + Sync {
    /// Eased progress at `t`; `t` is already within `0.0..=1.0` when called
    /// through [`Ease::sample`]. The result may leave `0.0..=1.0` (overshoot).
    fn sample(&self, t: f32) -> f32;
}

impl<F: Fn(f32) -> f32 + Send + Sync> EaseCurve for F {
    fn sample(&self, t: f32) -> f32 {
        self(t)
    }
}

impl EaseCurve for CubicBezier {
    fn sample(&self, t: f32) -> f32 {
        self.evaluate(t)
    }
}

impl EaseCurve for Ease {
    fn sample(&self, t: f32) -> f32 {
        Ease::sample(self, t)
    }
}

/// Which end of the motion a curve shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EaseMode {
    /// Slow start.
    In,
    /// Slow end.
    Out,
    /// Slow start and slow end.
    InOut,
}

/// Where the jumps of [`Ease::steps_with`] fall; the terms of CSS `steps()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepPosition {
    /// The first jump happens at the very start.
    JumpStart,
    /// The last jump happens at the very end (the CSS default).
    JumpEnd,
    /// No jump at either end: both end values are held for a full step.
    JumpNone,
    /// A jump at both ends.
    JumpBoth,
}

/// Where the noise of [`Ease::jitter`] fades away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JitterTaper {
    /// Same strength along the whole curve.
    None,
    /// Weak at the start, full strength at the end.
    In,
    /// Full strength at the start, weak at the end.
    Out,
    /// Weak at both ends.
    Both,
}

/// How the amplitude of [`Ease::wiggle`] evolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WiggleShape {
    /// Strong at the start, dying out.
    Decay,
    /// Grows, then dies out.
    InOut,
    /// Builds up, then ends quickly.
    Anticipate,
    /// Same amplitude on every swing.
    Uniform,
    /// Every swing has its own amplitude, derived from the seed.
    Random(u64),
}

/// Why a path could not become a curve.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EasePathError {
    /// The path has no points.
    Empty,
    /// A command or number could not be read; holds the offending text.
    Malformed(String),
    /// The path does not move along the x axis, so it maps no time.
    NoHorizontalExtent,
}

impl fmt::Display for EasePathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "the easing path is empty"),
            Self::Malformed(text) => write!(f, "malformed easing path near `{text}`"),
            Self::NoHorizontalExtent => write!(f, "the easing path has no horizontal extent"),
        }
    }
}

impl std::error::Error for EasePathError {}

/// An easing curve, cheap to clone.
///
/// ```
/// use md3_design::motion::Ease;
///
/// assert_eq!(Ease::quad_in().sample(0.5), 0.25);
/// assert_eq!(Ease::steps(2).sample(0.5), 0.5);
/// ```
#[derive(Clone)]
pub struct Ease(Repr);

#[derive(Clone)]
enum Repr {
    Linear,
    Power(i32, EaseMode),
    Sine(EaseMode),
    Expo(EaseMode),
    Circ(EaseMode),
    Back(EaseMode, f32),
    Elastic(EaseMode, f32, f32),
    Bounce(EaseMode),
    Bezier(CubicBezier),
    Steps(u32, StepPosition),
    Table(Arc<Table>),
    SlowMiddle {
        edge: f32,
        power: f32,
    },
    ExponentialScale {
        start: f32,
        end: f32,
        inner: Arc<Ease>,
    },
    Wiggle(u32, WiggleShape),
    Custom(Arc<dyn EaseCurve>),
}

impl fmt::Debug for Ease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match &self.0 {
            Repr::Linear => "linear",
            Repr::Power(..) => "power",
            Repr::Sine(_) => "sine",
            Repr::Expo(_) => "expo",
            Repr::Circ(_) => "circ",
            Repr::Back(..) => "back",
            Repr::Elastic(..) => "elastic",
            Repr::Bounce(_) => "bounce",
            Repr::Bezier(_) => "cubic_bezier",
            Repr::Steps(..) => "steps",
            Repr::Table(_) => "table",
            Repr::SlowMiddle { .. } => "slow_middle",
            Repr::ExponentialScale { .. } => "exponential_scale",
            Repr::Wiggle(..) => "wiggle",
            Repr::Custom(_) => "custom",
        };
        write!(f, "Ease({name})")
    }
}

impl Default for Ease {
    /// The Material 3 emphasized curve.
    fn default() -> Self {
        Self::emphasized()
    }
}

impl From<CubicBezier> for Ease {
    fn from(curve: CubicBezier) -> Self {
        Self(Repr::Bezier(curve))
    }
}

macro_rules! triplet {
    ($($family:literal: $in:ident, $out:ident, $in_out:ident => |$mode:ident| $build:expr;)*) => {
        $(
            #[doc = concat!("The ", $family, " curve, slow at the start.")]
            pub fn $in() -> Self {
                let $mode = EaseMode::In;
                $build
            }
            #[doc = concat!("The ", $family, " curve, slow at the end.")]
            pub fn $out() -> Self {
                let $mode = EaseMode::Out;
                $build
            }
            #[doc = concat!("The ", $family, " curve, slow at both ends.")]
            pub fn $in_out() -> Self {
                let $mode = EaseMode::InOut;
                $build
            }
        )*
    };
}

macro_rules! material {
    ($($name:ident),*) => {
        $(
            #[doc = concat!("The Material 3 `", stringify!($name), "` curve.")]
            pub fn $name() -> Self {
                Self(Repr::Bezier(CubicBezier::$name()))
            }
        )*
    };
}

const BACK_OVERSHOOT: f32 = 1.70158;
const ELASTIC_PERIOD: f32 = 0.3;
const ELASTIC_IN_OUT_PERIOD: f32 = 0.45;

impl Ease {
    /// No easing: progress equals time.
    pub fn linear() -> Self {
        Self(Repr::Linear)
    }

    triplet! {
        "quadratic": quad_in, quad_out, quad_in_out => |m| Self(Repr::Power(2, m));
        "cubic": cubic_in, cubic_out, cubic_in_out => |m| Self(Repr::Power(3, m));
        "quartic": quart_in, quart_out, quart_in_out => |m| Self(Repr::Power(4, m));
        "quintic": quint_in, quint_out, quint_in_out => |m| Self(Repr::Power(5, m));
        "sine": sine_in, sine_out, sine_in_out => |m| Self(Repr::Sine(m));
        "exponential": expo_in, expo_out, expo_in_out => |m| Self(Repr::Expo(m));
        "circular": circ_in, circ_out, circ_in_out => |m| Self(Repr::Circ(m));
        "back": back_in, back_out, back_in_out => |m| Self::back_with(m, BACK_OVERSHOOT);
        "elastic": elastic_in, elastic_out, elastic_in_out => |m| Self::elastic_with(
            m,
            1.0,
            if m == EaseMode::InOut { ELASTIC_IN_OUT_PERIOD } else { ELASTIC_PERIOD },
        );
        "bounce": bounce_in, bounce_out, bounce_in_out => |m| Self(Repr::Bounce(m));
    }

    material!(
        emphasized,
        emphasized_decelerate,
        emphasized_accelerate,
        standard,
        standard_decelerate,
        standard_accelerate
    );

    /// A back curve with its own overshoot (`1.70158` is the classic value).
    pub fn back_with(mode: EaseMode, overshoot: f32) -> Self {
        Self(Repr::Back(mode, finite_or(overshoot, BACK_OVERSHOOT)))
    }

    /// An elastic curve with its own amplitude (at least 1) and period.
    pub fn elastic_with(mode: EaseMode, amplitude: f32, period: f32) -> Self {
        let period = finite_or(period, ELASTIC_PERIOD).max(1e-3);
        Self(Repr::Elastic(
            mode,
            finite_or(amplitude, 1.0).max(1.0),
            period,
        ))
    }

    /// A cubic Bézier, as in CSS `cubic-bezier()`.
    pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self(Repr::Bezier(CubicBezier::new(x1, y1, x2, y2)))
    }

    /// `steps` equal jumps, as CSS `steps(n)` (the last jump at the very end).
    pub fn steps(steps: u32) -> Self {
        Self::steps_with(steps, StepPosition::JumpEnd)
    }

    /// `steps` jumps placed as in CSS `steps(n, <position>)`.
    pub fn steps_with(steps: u32, position: StepPosition) -> Self {
        let minimum = if position == StepPosition::JumpNone {
            2
        } else {
            1
        };
        Self(Repr::Steps(steps.max(minimum), position))
    }

    /// CSS `linear()` with evenly spaced stops.
    pub fn piecewise_linear(outputs: impl IntoIterator<Item = f32>) -> Self {
        Self::piecewise_linear_at(outputs.into_iter().map(|v| (v, None)))
    }

    /// CSS `linear()`: each stop is an output and an optional input in
    /// `0.0..=1.0`. Missing inputs follow the CSS rules: the first is 0, the
    /// last is at least 1, the rest are spread evenly between their neighbors,
    /// and an input below an earlier one is raised to it.
    pub fn piecewise_linear_at(stops: impl IntoIterator<Item = (f32, Option<f32>)>) -> Self {
        Self(Repr::Table(Arc::new(Table::from_css_stops(
            stops.into_iter().collect(),
        ))))
    }

    /// A curve read from a path in the unit square, in the syntax of the SVG
    /// `d` attribute (`M L H V C Q Z`, absolute or relative). The x axis is
    /// time and is rescaled to `0.0..=1.0`; the y axis is kept, so the curve
    /// may overshoot. A path that goes backwards in x is made monotonic.
    pub fn from_path(path: &str) -> Result<Self, EasePathError> {
        Ok(Self(Repr::Table(Arc::new(parse_path(path)?))))
    }

    /// Shaken version of `template`, reproducible from `seed`. `strength` is
    /// the noise in the range 0 to 1, over `points` (at least 1) jitter points;
    /// `clamp` keeps the result within `0.0..=1.0`.
    pub fn jitter(
        template: Ease,
        strength: f32,
        points: u32,
        taper: JitterTaper,
        clamp: bool,
        seed: u64,
    ) -> Self {
        const NOISE_SCALE: f32 = 0.4;
        let points = points.clamp(1, 4096);
        let strength = finite_or(strength, 1.0).clamp(0.0, 1.0) * NOISE_SCALE;
        let mut table = Vec::with_capacity(points as usize + 2);
        table.push((0.0, template.sample(0.0)));
        for i in 1..=points {
            let x = i as f32 / (points + 1) as f32;
            let fade = match taper {
                JitterTaper::None => 1.0,
                JitterTaper::In => x,
                JitterTaper::Out => 1.0 - x,
                JitterTaper::Both => 1.0 - (2.0 * x - 1.0).abs(),
            };
            let noise = (seeded_unit(seed, u64::from(i)) * 2.0 - 1.0) * strength * fade;
            let y = template.sample(x) + noise;
            table.push((x, if clamp { y.clamp(0.0, 1.0) } else { y }));
        }
        table.push((1.0, template.sample(1.0)));
        Self(Repr::Table(Arc::new(Table(table))))
    }

    /// Fast in, nearly constant through the middle, fast out. `linear_ratio`
    /// is the share of the duration in the middle band and `power` how flat
    /// that band is (0 is plain linear, 1 stands still).
    pub fn slow_middle(linear_ratio: f32, power: f32) -> Self {
        let ratio = finite_or(linear_ratio, 0.7).clamp(0.0, 1.0);
        let power = if ratio < 1.0 {
            finite_or(power, 0.7).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self(Repr::SlowMiddle {
            edge: (1.0 - ratio) * 0.5,
            power,
        })
    }

    /// Makes a tween of a scale from `start` to `end` look perceptually even
    /// when `inner` is linear. Non-positive or equal scales fall back to `inner`.
    pub fn exponential_scale(start: f32, end: f32, inner: Ease) -> Self {
        let valid = start.is_finite()
            && end.is_finite()
            && start > 0.0
            && end > 0.0
            && (start - end).abs() > f32::EPSILON;
        if !valid {
            return inner;
        }
        Self(Repr::ExponentialScale {
            start,
            end,
            inner: Arc::new(inner),
        })
    }

    /// `count` swings around the start value, ending where it began. A tween
    /// using it oscillates between its start and end and comes back to rest
    /// at its start.
    pub fn wiggle(count: u32, shape: WiggleShape) -> Self {
        Self(Repr::Wiggle(count.max(1), shape))
    }

    /// A bounce with its own `strength` (0 to 1; higher rebounds higher and
    /// bounces more). With `end_at_start` the curve leaps from the start value
    /// and bounces back down to it, ending at 0.
    pub fn tuned_bounce(strength: f32, end_at_start: bool) -> Self {
        Self(Repr::Table(Arc::new(Table::bounce(
            finite_or(strength, 0.7).clamp(0.01, 0.95),
            end_at_start,
        ))))
    }

    /// The motion of a Material 3 spring going from 0 to 1, stretched over the
    /// duration of the tween.
    pub fn spring(preset: SpringPreset) -> Self {
        let (stiffness, damping_ratio) = preset.params();
        Self::spring_with(stiffness, damping_ratio)
    }

    /// The motion of a spring with an explicit stiffness and damping ratio
    /// going from 0 to 1, stretched over the duration of the tween. For the
    /// spring a theme resolves for a preset, see
    /// [`MotionTokens::spring_ease`](crate::MotionTokens::spring_ease).
    pub fn spring_with(stiffness: f32, damping_ratio: f32) -> Self {
        Self(Repr::Table(Arc::new(Table::spring(
            stiffness,
            damping_ratio,
        ))))
    }

    /// Wraps any [`EaseCurve`], such as a closure.
    pub fn custom(curve: impl EaseCurve + 'static) -> Self {
        Self(Repr::Custom(Arc::new(curve)))
    }

    /// Eased progress at `t`. `t` is clamped to `0.0..=1.0` and NaN reads as 0.
    /// The result may leave that range for curves that overshoot.
    ///
    /// The curves that go from 0 to 1 return exactly 0 at `t = 0` and exactly
    /// 1 at `t = 1`, whatever their parameters, so an animation lands on its
    /// exact end value. (Steps, tables, paths, wiggles and custom curves end
    /// where they are defined to.)
    pub fn sample(&self, t: f32) -> f32 {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        match &self.0 {
            Repr::Linear => t,
            Repr::Power(exponent, mode) => {
                between_ends(t, || by_in(*mode, t, |p| p.powi(*exponent)))
            }
            Repr::Sine(mode) => between_ends(t, || {
                by_in(*mode, t, |p| {
                    if p >= 1.0 {
                        1.0
                    } else {
                        1.0 - (p * FRAC_PI_2).cos()
                    }
                })
            }),
            Repr::Expo(mode) => between_ends(t, || {
                by_in(*mode, t, |p| {
                    if p <= 0.0 {
                        0.0
                    } else {
                        2f32.powf(10.0 * (p - 1.0))
                    }
                })
            }),
            Repr::Circ(mode) => between_ends(t, || {
                by_in(*mode, t, |p| 1.0 - (1.0 - p * p).max(0.0).sqrt())
            }),
            Repr::Back(mode, overshoot) => between_ends(t, || {
                by_out(*mode, t, |p| {
                    let q = p - 1.0;
                    q * q * ((overshoot + 1.0) * q + overshoot) + 1.0
                })
            }),
            Repr::Elastic(mode, amplitude, period) => between_ends(t, || {
                let phase = period / TAU * (1.0 / amplitude).asin();
                let frequency = TAU / period;
                by_out(*mode, t, |p| {
                    if p >= 1.0 {
                        1.0
                    } else {
                        amplitude * 2f32.powf(-10.0 * p) * ((p - phase) * frequency).sin() + 1.0
                    }
                })
            }),
            Repr::Bounce(mode) => {
                between_ends(t, || by_in(*mode, t, |p| 1.0 - bounce_out(1.0 - p)))
            }
            // `evaluate` has the exact ends itself.
            Repr::Bezier(curve) => curve.evaluate(t),
            Repr::Steps(steps, position) => sample_steps(t, *steps, *position),
            Repr::Table(table) => table.sample(t),
            Repr::SlowMiddle { edge, power } => {
                between_ends(t, || sample_slow_middle(t, *edge, *power))
            }
            Repr::ExponentialScale { start, end, inner } => {
                // The ends of the inner curve are the ends of the scale: the
                // power and the division would miss them by a rounding.
                let ratio = inner.sample(t);
                if ratio == 0.0 {
                    0.0
                } else if ratio == 1.0 {
                    1.0
                } else {
                    (start * (end / start).powf(ratio) - start) / (end - start)
                }
            }
            Repr::Wiggle(count, shape) => sample_wiggle(t, *count, *shape),
            Repr::Custom(curve) => curve.sample(t),
        }
    }
}

/// `inside()` for `t` strictly between the ends, and the exact ends of a
/// curve that goes from 0 to 1: the formulas of some families (back, elastic,
/// the slow middle) miss them by a rounding that depends on their parameters.
fn between_ends(t: f32, inside: impl FnOnce() -> f32) -> f32 {
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        inside()
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

/// Deterministic value in `0.0..1.0` for one slot of a seeded sequence.
pub(super) fn seeded_unit(seed: u64, index: u64) -> f32 {
    let mut z = seed.wrapping_add(index.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

/// Builds all three modes from a slow-start curve.
fn by_in(mode: EaseMode, t: f32, ease_in: impl Fn(f32) -> f32) -> f32 {
    match mode {
        EaseMode::In => ease_in(t),
        EaseMode::Out => 1.0 - ease_in(1.0 - t),
        EaseMode::InOut => {
            if t < 0.5 {
                ease_in(t * 2.0) * 0.5
            } else {
                1.0 - ease_in((1.0 - t) * 2.0) * 0.5
            }
        }
    }
}

/// Builds all three modes from a slow-end curve.
fn by_out(mode: EaseMode, t: f32, ease_out: impl Fn(f32) -> f32) -> f32 {
    match mode {
        EaseMode::Out => ease_out(t),
        EaseMode::In => 1.0 - ease_out(1.0 - t),
        EaseMode::InOut => {
            if t < 0.5 {
                (1.0 - ease_out(1.0 - t * 2.0)) * 0.5
            } else {
                0.5 + ease_out((t - 0.5) * 2.0) * 0.5
            }
        }
    }
}

fn bounce_out(t: f32) -> f32 {
    const N: f32 = 7.5625;
    const D: f32 = 2.75;
    if t < 1.0 / D {
        N * t * t
    } else if t < 2.0 / D {
        let p = t - 1.5 / D;
        N * p * p + 0.75
    } else if t < 2.5 / D {
        let p = t - 2.25 / D;
        N * p * p + 0.9375
    } else {
        let p = t - 2.625 / D;
        N * p * p + 0.984375
    }
}

fn sample_steps(t: f32, steps: u32, position: StepPosition) -> f32 {
    let mut current = (t * steps as f32).floor();
    if matches!(position, StepPosition::JumpStart | StepPosition::JumpBoth) {
        current += 1.0;
    }
    let jumps = match position {
        StepPosition::JumpStart | StepPosition::JumpEnd => steps,
        StepPosition::JumpNone => steps - 1,
        StepPosition::JumpBoth => steps + 1,
    } as f32;
    current.clamp(0.0, jumps) / jumps
}

fn sample_slow_middle(p: f32, edge: f32, power: f32) -> f32 {
    let r = p + (0.5 - p) * power;
    if p < edge {
        let s = 1.0 - p / edge;
        r - s * s * s * s * r
    } else if p > 1.0 - edge {
        let s = (p - (1.0 - edge)) / edge;
        r + (p - r) * s * s * s * s
    } else {
        r
    }
}

fn sample_wiggle(t: f32, count: u32, shape: WiggleShape) -> f32 {
    if t <= 0.0 || t >= 1.0 {
        return 0.0;
    }
    let swings = t * count as f32;
    let amplitude = match shape {
        WiggleShape::Decay => (1.0 - t) * (1.0 - t),
        WiggleShape::InOut => (PI * t).sin(),
        WiggleShape::Anticipate => {
            if t < 0.8 {
                let p = t / 0.8;
                p * p
            } else {
                (1.0 - t) / 0.2
            }
        }
        WiggleShape::Uniform => 1.0,
        // Each half swing starts and ends at zero, so a new amplitude per half
        // swing keeps the curve continuous.
        WiggleShape::Random(seed) => 0.3 + 0.7 * seeded_unit(seed, (swings * 2.0).floor() as u64),
    };
    amplitude * (TAU * swings).sin()
}

/// Points of a piecewise-linear curve, sorted by input.
#[derive(Debug)]
struct Table(Vec<(f32, f32)>);

impl Table {
    /// Resolves stops by the CSS `linear()` rules.
    fn from_css_stops(mut stops: Vec<(f32, Option<f32>)>) -> Self {
        if stops.len() < 2 {
            let value = stops.first().map_or(0.0, |s| s.0);
            return Self(vec![(0.0, value), (1.0, value)]);
        }
        if let Some(first) = stops.first_mut() {
            first.1 = Some(first.1.unwrap_or(0.0));
        }
        let largest = stops.iter().filter_map(|s| s.1).fold(1.0f32, f32::max);
        if let Some(last) = stops.last_mut() {
            last.1 = Some(last.1.unwrap_or(largest));
        }
        // Raise inputs below an earlier input.
        let mut highest = f32::NEG_INFINITY;
        for stop in &mut stops {
            if let Some(input) = stop.1.as_mut() {
                *input = input.max(highest);
                highest = *input;
            }
        }
        // Spread the runs of missing inputs evenly between their neighbors.
        let mut resolved = Vec::with_capacity(stops.len());
        let mut run: Vec<f32> = Vec::new();
        let mut previous = 0.0f32;
        for (output, input) in stops {
            match input {
                None => run.push(output),
                Some(input) => {
                    let gaps = run.len() + 1;
                    for (i, pending) in run.drain(..).enumerate() {
                        let x = previous + (input - previous) * (i + 1) as f32 / gaps as f32;
                        resolved.push((x, pending));
                    }
                    resolved.push((input, output));
                    previous = input;
                }
            }
        }
        Self(resolved)
    }

    fn bounce(strength: f32, end_at_start: bool) -> Self {
        const ARC_POINTS: u32 = 24;
        const SMALLEST_HEIGHT: f32 = 0.002;
        let mut points = vec![(0.0f32, 0.0f32)];
        let mut x = 0.0f32;
        // Arc: `height` above the floor, walking u from -1 to 1 over `2 * half`.
        // A curve ending at 1 starts at the apex of the first arc, u = 0.
        let floor_y = |height: f32, u: f32| {
            let above = height * (1.0 - u * u);
            if end_at_start {
                above
            } else {
                1.0 - above
            }
        };
        let mut height = 1.0f32;
        let mut half = 1.0f32;
        let mut first = true;
        while height > SMALLEST_HEIGHT {
            let skip = first && !end_at_start;
            let origin = x;
            let width = if skip { half } else { half * 2.0 };
            for i in 1..=ARC_POINTS {
                let p = i as f32 / ARC_POINTS as f32;
                let u = if skip { p } else { 2.0 * p - 1.0 };
                points.push((origin + p * width, floor_y(height, u)));
            }
            x += width;
            first = false;
            height *= strength * strength;
            half *= strength;
        }
        let total = x.max(f32::EPSILON);
        for point in &mut points {
            point.0 /= total;
        }
        if let Some(last) = points.last_mut() {
            *last = (1.0, if end_at_start { 0.0 } else { 1.0 });
        }
        Self(points)
    }

    fn spring(stiffness: f32, damping_ratio: f32) -> Self {
        const DT: f32 = 1.0 / 240.0;
        const MAX_STEPS: u32 = 240 * 20;
        let mut solver = SpringSolver::with_params(0.0, stiffness, damping_ratio);
        solver.set_target(1.0);
        let mut samples = vec![0.0f32];
        for _ in 0..MAX_STEPS {
            let moving = solver.step(DT);
            samples.push(solver.position);
            if !moving {
                break;
            }
        }
        if let Some(last) = samples.last_mut() {
            *last = 1.0;
        }
        let span = (samples.len() - 1).max(1) as f32;
        Self(
            samples
                .into_iter()
                .enumerate()
                .map(|(i, y)| (i as f32 / span, y))
                .collect(),
        )
    }

    /// The sampling algorithm of CSS `linear()`, including its extrapolation.
    fn sample(&self, t: f32) -> f32 {
        let points = &self.0;
        let after = points.partition_point(|p| p.0 <= t);
        let a_index = after.saturating_sub(1).min(points.len().saturating_sub(2));
        let (Some(a), Some(b)) = (points.get(a_index), points.get(a_index + 1)) else {
            return points.first().map_or(t, |p| p.1);
        };
        if a.0 == b.0 {
            return b.1;
        }
        a.1 + (t - a.0) / (b.0 - a.0) * (b.1 - a.1)
    }
}

fn parse_path(path: &str) -> Result<Table, EasePathError> {
    const CURVE_SEGMENTS: u32 = 48;
    let mut reader = PathReader { text: path, at: 0 };
    let mut points: Vec<(f32, f32)> = Vec::new();
    let mut current = (0.0f32, 0.0f32);
    let mut command: Option<char> = None;
    loop {
        reader.skip_separators();
        let Some(next) = reader.peek() else { break };
        if next.is_ascii_alphabetic() {
            reader.bump();
            command = Some(next);
            if matches!(next, 'Z' | 'z') {
                command = None;
                continue;
            }
        }
        let Some(letter) = command else {
            return Err(reader.malformed());
        };
        let relative = letter.is_ascii_lowercase();
        let base = if relative { current } else { (0.0, 0.0) };
        match letter.to_ascii_uppercase() {
            'M' | 'L' => {
                let p = reader.point(base)?;
                points.push(p);
                current = p;
                if letter.eq_ignore_ascii_case(&'M') {
                    command = Some(if relative { 'l' } else { 'L' });
                }
            }
            'H' => {
                current.0 = base.0 + reader.number()?;
                points.push(current);
            }
            'V' => {
                current.1 = base.1 + reader.number()?;
                points.push(current);
            }
            'C' => {
                let c1 = reader.point(base)?;
                let c2 = reader.point(base)?;
                let end = reader.point(base)?;
                let start = current;
                for i in 1..=CURVE_SEGMENTS {
                    let t = i as f32 / CURVE_SEGMENTS as f32;
                    let u = 1.0 - t;
                    let along = |a: f32, b: f32, c: f32, d: f32| {
                        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
                    };
                    points.push((
                        along(start.0, c1.0, c2.0, end.0),
                        along(start.1, c1.1, c2.1, end.1),
                    ));
                }
                current = end;
            }
            'Q' => {
                let c = reader.point(base)?;
                let end = reader.point(base)?;
                let start = current;
                for i in 1..=CURVE_SEGMENTS {
                    let t = i as f32 / CURVE_SEGMENTS as f32;
                    let u = 1.0 - t;
                    let along = |a: f32, b: f32, d: f32| u * u * a + 2.0 * u * t * b + t * t * d;
                    points.push((along(start.0, c.0, end.0), along(start.1, c.1, end.1)));
                }
                current = end;
            }
            _ => return Err(EasePathError::Malformed(letter.to_string())),
        }
    }
    let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) else {
        return Err(EasePathError::Empty);
    };
    let span = last.0 - first.0;
    if span <= f32::EPSILON || !span.is_finite() {
        return Err(EasePathError::NoHorizontalExtent);
    }
    let mut highest = 0.0f32;
    for point in &mut points {
        point.0 = ((point.0 - first.0) / span).max(highest);
        highest = point.0;
    }
    Ok(Table(points))
}

struct PathReader<'a> {
    text: &'a str,
    at: usize,
}

impl PathReader<'_> {
    fn rest(&self) -> &str {
        self.text.get(self.at..).unwrap_or("")
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) {
        if let Some(c) = self.peek() {
            self.at += c.len_utf8();
        }
    }

    fn skip_separators(&mut self) {
        while self.peek().is_some_and(|c| c.is_whitespace() || c == ',') {
            self.bump();
        }
    }

    fn malformed(&self) -> EasePathError {
        EasePathError::Malformed(self.rest().chars().take(12).collect())
    }

    fn number(&mut self) -> Result<f32, EasePathError> {
        self.skip_separators();
        let rest = self.rest();
        let mut end = 0;
        let mut previous = '\0';
        for (i, c) in rest.char_indices() {
            let sign_allowed = i == 0 || matches!(previous, 'e' | 'E');
            let accepted = c.is_ascii_digit()
                || matches!(c, '.' | 'e' | 'E')
                || (sign_allowed && matches!(c, '+' | '-'));
            if !accepted {
                break;
            }
            end = i + c.len_utf8();
            previous = c;
        }
        let value = rest
            .get(..end)
            .and_then(|text| text.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .ok_or_else(|| self.malformed())?;
        self.at += end;
        Ok(value)
    }

    fn point(&mut self, base: (f32, f32)) -> Result<(f32, f32), EasePathError> {
        let x = self.number()?;
        let y = self.number()?;
        Ok((base.0 + x, base.1 + y))
    }
}
