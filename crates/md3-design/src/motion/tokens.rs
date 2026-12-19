//! Motion tokens: the named durations and easing curves of Material 3, and
//! the [`MotionSpec`] a theme carries to change them and to tune the springs.
// Indices are enum discriminants or positions in fixed-size tables of the same
// length, in range by construction.
#![allow(clippy::indexing_slicing)]

use super::{CubicBezier, SpringPreset, MIN_DAMPING_RATIO, REDUCED_MOTION_FADE};

/// A named duration of the Material 3 motion scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DurationToken {
    /// 50 ms.
    Short1,
    /// 100 ms.
    Short2,
    /// 150 ms.
    Short3,
    /// 200 ms.
    Short4,
    /// 250 ms.
    Medium1,
    /// 300 ms.
    Medium2,
    /// 350 ms.
    Medium3,
    /// 400 ms.
    Medium4,
    /// 450 ms.
    Long1,
    /// 500 ms.
    Long2,
    /// 550 ms.
    Long3,
    /// 600 ms.
    Long4,
    /// 700 ms.
    ExtraLong1,
    /// 800 ms.
    ExtraLong2,
    /// 900 ms.
    ExtraLong3,
    /// 1000 ms.
    ExtraLong4,
}

impl DurationToken {
    /// Every token, shortest first.
    pub const ALL: [Self; 16] = [
        Self::Short1,
        Self::Short2,
        Self::Short3,
        Self::Short4,
        Self::Medium1,
        Self::Medium2,
        Self::Medium3,
        Self::Medium4,
        Self::Long1,
        Self::Long2,
        Self::Long3,
        Self::Long4,
        Self::ExtraLong1,
        Self::ExtraLong2,
        Self::ExtraLong3,
        Self::ExtraLong4,
    ];

    /// The Material 3 value, in milliseconds.
    pub const fn default_millis(self) -> u16 {
        match self {
            Self::Short1 => 50,
            Self::Short2 => 100,
            Self::Short3 => 150,
            Self::Short4 => 200,
            Self::Medium1 => 250,
            Self::Medium2 => 300,
            Self::Medium3 => 350,
            Self::Medium4 => 400,
            Self::Long1 => 450,
            Self::Long2 => 500,
            Self::Long3 => 550,
            Self::Long4 => 600,
            Self::ExtraLong1 => 700,
            Self::ExtraLong2 => 800,
            Self::ExtraLong3 => 900,
            Self::ExtraLong4 => 1000,
        }
    }

    /// The Material 3 value, in seconds.
    pub const fn default_seconds(self) -> f32 {
        self.default_millis() as f32 / 1000.0
    }

    /// The token name as it ends the CSS variable
    /// `--md-sys-motion-duration-<name>` (`"short1"`, `"extra-long4"`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Short1 => "short1",
            Self::Short2 => "short2",
            Self::Short3 => "short3",
            Self::Short4 => "short4",
            Self::Medium1 => "medium1",
            Self::Medium2 => "medium2",
            Self::Medium3 => "medium3",
            Self::Medium4 => "medium4",
            Self::Long1 => "long1",
            Self::Long2 => "long2",
            Self::Long3 => "long3",
            Self::Long4 => "long4",
            Self::ExtraLong1 => "extra-long1",
            Self::ExtraLong2 => "extra-long2",
            Self::ExtraLong3 => "extra-long3",
            Self::ExtraLong4 => "extra-long4",
        }
    }
}

/// A named easing curve of Material 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EasingToken {
    /// Most transitions: starts fast, ends slowly.
    Emphasized,
    /// Something entering the screen.
    EmphasizedDecelerate,
    /// Something leaving the screen.
    EmphasizedAccelerate,
    /// Small, utility transitions.
    Standard,
    /// A small element entering.
    StandardDecelerate,
    /// A small element leaving.
    StandardAccelerate,
    /// Constant speed.
    Linear,
}

impl EasingToken {
    /// Every token.
    pub const ALL: [Self; 7] = [
        Self::Emphasized,
        Self::EmphasizedDecelerate,
        Self::EmphasizedAccelerate,
        Self::Standard,
        Self::StandardDecelerate,
        Self::StandardAccelerate,
        Self::Linear,
    ];

    /// The Material 3 curve.
    pub const fn default_curve(self) -> CubicBezier {
        match self {
            Self::Emphasized => CubicBezier::emphasized(),
            Self::EmphasizedDecelerate => CubicBezier::emphasized_decelerate(),
            Self::EmphasizedAccelerate => CubicBezier::emphasized_accelerate(),
            Self::Standard => CubicBezier::standard(),
            Self::StandardDecelerate => CubicBezier::standard_decelerate(),
            Self::StandardAccelerate => CubicBezier::standard_accelerate(),
            Self::Linear => CubicBezier::new(0.0, 0.0, 1.0, 1.0),
        }
    }

    /// The token name as it ends the CSS variable
    /// `--md-sys-motion-easing-<name>` (`"emphasized-decelerate"`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Emphasized => "emphasized",
            Self::EmphasizedDecelerate => "emphasized-decelerate",
            Self::EmphasizedAccelerate => "emphasized-accelerate",
            Self::Standard => "standard",
            Self::StandardDecelerate => "standard-decelerate",
            Self::StandardAccelerate => "standard-accelerate",
            Self::Linear => "linear",
        }
    }
}

const DURATIONS: usize = DurationToken::ALL.len();
const EASINGS: usize = EasingToken::ALL.len();
const SPRINGS: usize = SpringPreset::ALL.len();

/// Bit of the first easing, of the first spring, of the duration scale and of
/// the reduced-motion fade in [`MotionSpec::set`]; the durations take the
/// low bits.
const EASING_BIT: usize = DURATIONS;
const SPRING_BIT: usize = EASING_BIT + EASINGS;
const SCALE_BIT: usize = SPRING_BIT + SPRINGS;
const FADE_BIT: usize = SCALE_BIT + 1;

/// Longest duration a token or the reduced-motion fade accepts, in seconds.
const MAX_DURATION: f32 = 60.0;
/// Largest duration scale.
const MAX_DURATION_SCALE: f32 = 10.0;

/// The motion of a theme: the duration and easing tokens, a factor over every
/// duration, the springs of the presets the application tuned, and how long
/// the reduced-motion fade lasts.
///
/// The default is the Material 3 table. Each `with_*` changes one entry and
/// remembers that it was set, so [`Self::merged`] (used by `ThemeOverride`)
/// lays only the entries a subtree changed over the inherited ones: a subtree
/// can set an entry back to its Material 3 value over a parent that changed
/// it. A value that is not finite is ignored.
///
/// A theme keeps its spec [`normalized`](Self::normalized): an entry that
/// holds the Material 3 value counts as not set, so setting a value a theme
/// already has changes nothing.
///
/// ```
/// use md3_design::motion::{CubicBezier, DurationToken, EasingToken, MotionSpec, SpringPreset};
///
/// let spec = MotionSpec::default()
///     .with_duration(DurationToken::Medium2, 0.24)
///     .with_easing(EasingToken::Standard, CubicBezier::new(0.4, 0.0, 0.2, 1.0))
///     .with_spring(SpringPreset::FastSpatial, 1000.0, 0.8)
///     .with_duration_scale(0.5);
/// assert_eq!(spec.duration(DurationToken::Medium2), 0.12);
/// assert_eq!(spec.duration(DurationToken::Short2), 0.05);
/// assert_eq!(spec.spring(SpringPreset::FastSpatial), Some((1000.0, 0.8)));
/// assert_eq!(spec.spring(SpringPreset::SlowSpatial), None);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct MotionSpec {
    /// Which entries were set. An entry that was not set holds its default
    /// (zeros for a spring), so two specs with the same entries compare
    /// equal, and two specs with nothing set are equal without reading the
    /// tables.
    set: u32,
    /// Seconds per [`DurationToken`], before the scale.
    durations: [f32; DURATIONS],
    easings: [CubicBezier; EASINGS],
    /// Stiffness and damping ratio per [`SpringPreset`]; read only when set.
    springs: [(f32, f32); SPRINGS],
    duration_scale: f32,
    reduced_fade: f32,
}

/// Two specs are equal when they set the same entries to the same values.
/// An entry that is not set always holds its default, so two specs with
/// nothing set (the usual case, compared on every layout pass through
/// `CssContext`) are equal by the mask alone.
impl PartialEq for MotionSpec {
    fn eq(&self, other: &Self) -> bool {
        self.set == other.set
            && (self.set == 0
                || (self.durations == other.durations
                    && self.easings == other.easings
                    && self.springs == other.springs
                    && self.duration_scale == other.duration_scale
                    && self.reduced_fade == other.reduced_fade))
    }
}

impl Default for MotionSpec {
    fn default() -> Self {
        Self::MATERIAL3
    }
}

impl MotionSpec {
    /// The Material 3 table: nothing set.
    pub const MATERIAL3: Self = {
        let mut durations = [0.0; DURATIONS];
        let mut i = 0;
        while i < DURATIONS {
            durations[i] = DurationToken::ALL[i].default_seconds();
            i += 1;
        }
        let mut easings = [CubicBezier::new(0.0, 0.0, 1.0, 1.0); EASINGS];
        let mut i = 0;
        while i < EASINGS {
            easings[i] = EasingToken::ALL[i].default_curve();
            i += 1;
        }
        Self {
            set: 0,
            durations,
            easings,
            springs: [(0.0, 0.0); SPRINGS],
            duration_scale: 1.0,
            reduced_fade: REDUCED_MOTION_FADE,
        }
    };

    fn is_set(&self, bit: usize) -> bool {
        self.set & (1 << bit) != 0
    }

    /// Same spec with `token` lasting `seconds` (before the scale), limited
    /// to `0..=60`.
    #[must_use]
    pub fn with_duration(mut self, token: DurationToken, seconds: f32) -> Self {
        if seconds.is_finite() {
            let index = token as usize;
            self.durations[index] = seconds.clamp(0.0, MAX_DURATION);
            self.set |= 1 << index;
        }
        self
    }

    /// Same spec with `curve` as `token`. The horizontal control points are
    /// limited to `0..=1`, as a timing curve needs.
    #[must_use]
    pub fn with_easing(mut self, token: EasingToken, curve: CubicBezier) -> Self {
        if [curve.x1, curve.y1, curve.x2, curve.y2]
            .iter()
            .all(|v| v.is_finite())
        {
            let index = token as usize;
            self.easings[index] = CubicBezier::new(
                curve.x1.clamp(0.0, 1.0),
                curve.y1,
                curve.x2.clamp(0.0, 1.0),
                curve.y2,
            );
            self.set |= 1 << (EASING_BIT + index);
        }
        self
    }

    /// Same spec with the spring of `preset` tuned, in both motion schemes:
    /// `stiffness` above zero, `damping_ratio` at least
    /// [`MIN_DAMPING_RATIO`] (1 is critically damped: no overshoot).
    #[must_use]
    pub fn with_spring(mut self, preset: SpringPreset, stiffness: f32, damping_ratio: f32) -> Self {
        if stiffness.is_finite() && stiffness > 0.0 && damping_ratio.is_finite() {
            let index = preset as usize;
            self.springs[index] = (stiffness, damping_ratio.max(MIN_DAMPING_RATIO));
            self.set |= 1 << (SPRING_BIT + index);
        }
        self
    }

    /// Same spec with the spring of `preset` back to the one of the scheme.
    #[must_use]
    pub fn without_spring(mut self, preset: SpringPreset) -> Self {
        let index = preset as usize;
        self.springs[index] = (0.0, 0.0);
        self.set &= !(1 << (SPRING_BIT + index));
        self
    }

    /// Same spec with every token duration multiplied by `scale`, limited to
    /// `0..=10` (`0.5` runs twice as fast, `0` makes the token durations
    /// instant). Springs and the reduced-motion fade are not scaled.
    #[must_use]
    pub fn with_duration_scale(mut self, scale: f32) -> Self {
        if scale.is_finite() {
            self.duration_scale = scale.clamp(0.0, MAX_DURATION_SCALE);
            self.set |= 1 << SCALE_BIT;
        }
        self
    }

    /// Same spec with the fade of reduced motion lasting `seconds`, limited
    /// to `0..=60` (`0` lands at once).
    #[must_use]
    pub fn with_reduced_fade(mut self, seconds: f32) -> Self {
        if seconds.is_finite() {
            self.reduced_fade = seconds.clamp(0.0, MAX_DURATION);
            self.set |= 1 << FADE_BIT;
        }
        self
    }

    /// Seconds `token` lasts, the duration scale applied.
    pub fn duration(&self, token: DurationToken) -> f32 {
        self.base_duration(token) * self.duration_scale
    }

    /// Seconds `token` lasts before the duration scale.
    pub fn base_duration(&self, token: DurationToken) -> f32 {
        self.durations[token as usize]
    }

    /// The curve of `token`.
    pub fn easing(&self, token: EasingToken) -> CubicBezier {
        self.easings[token as usize]
    }

    /// Stiffness and damping ratio set for `preset`; `None` when the spring
    /// is the one of the motion scheme.
    pub fn spring(&self, preset: SpringPreset) -> Option<(f32, f32)> {
        let index = preset as usize;
        self.is_set(SPRING_BIT + index).then(|| self.springs[index])
    }

    /// Factor over every token duration (1 by default).
    pub fn duration_scale(&self) -> f32 {
        self.duration_scale
    }

    /// Seconds the fade of reduced motion lasts
    /// ([`REDUCED_MOTION_FADE`] by default).
    pub fn reduced_fade(&self) -> f32 {
        self.reduced_fade
    }

    /// `true` when nothing was set: the Material 3 table.
    pub fn is_default(&self) -> bool {
        self.set == 0
    }

    /// Same spec with every entry that holds its Material 3 value counted as
    /// not set (a tuned spring stays set: its default is the motion scheme's,
    /// taken back with [`Self::without_spring`]). The form a theme stores:
    /// two normalized specs are equal exactly when they resolve to the same
    /// motion.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        if self.set == 0 {
            return self;
        }
        for (index, token) in DurationToken::ALL.into_iter().enumerate() {
            if self.durations[index] == token.default_seconds() {
                self.set &= !(1 << index);
            }
        }
        for (index, token) in EasingToken::ALL.into_iter().enumerate() {
            if self.easings[index] == token.default_curve() {
                self.set &= !(1 << (EASING_BIT + index));
            }
        }
        if self.duration_scale == 1.0 {
            self.set &= !(1 << SCALE_BIT);
        }
        if self.reduced_fade == REDUCED_MOTION_FADE {
            self.set &= !(1 << FADE_BIT);
        }
        self
    }

    /// This spec with the entries set in `over` on top.
    #[must_use]
    pub fn merged(mut self, over: &Self) -> Self {
        for (index, seconds) in over.durations.iter().enumerate() {
            if over.is_set(index) {
                self.durations[index] = *seconds;
            }
        }
        for (index, curve) in over.easings.iter().enumerate() {
            if over.is_set(EASING_BIT + index) {
                self.easings[index] = *curve;
            }
        }
        for (index, spring) in over.springs.iter().enumerate() {
            if over.is_set(SPRING_BIT + index) {
                self.springs[index] = *spring;
            }
        }
        if over.is_set(SCALE_BIT) {
            self.duration_scale = over.duration_scale;
        }
        if over.is_set(FADE_BIT) {
            self.reduced_fade = over.reduced_fade;
        }
        self.set |= over.set;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tables are indexed by discriminant: `ALL` lists every variant in
    /// declaration order, and the bit ranges do not overlap.
    #[test]
    fn tokens_index_their_tables_in_declaration_order() {
        for (index, token) in DurationToken::ALL.into_iter().enumerate() {
            assert_eq!(token as usize, index);
        }
        for (index, token) in EasingToken::ALL.into_iter().enumerate() {
            assert_eq!(token as usize, index);
        }
        for (index, preset) in SpringPreset::ALL.into_iter().enumerate() {
            assert_eq!(preset as usize, index);
        }
        assert!(FADE_BIT < u32::BITS as usize);
    }

    /// The invariant the comparison by mask rests on: an entry whose bit is
    /// clear holds its default.
    fn unset_entries_hold_defaults(spec: &MotionSpec) -> bool {
        let base = MotionSpec::MATERIAL3;
        (0..DURATIONS).all(|i| spec.is_set(i) || spec.durations[i] == base.durations[i])
            && (0..EASINGS)
                .all(|i| spec.is_set(EASING_BIT + i) || spec.easings[i] == base.easings[i])
            && (0..SPRINGS)
                .all(|i| spec.is_set(SPRING_BIT + i) || spec.springs[i] == base.springs[i])
            && (spec.is_set(SCALE_BIT) || spec.duration_scale == base.duration_scale)
            && (spec.is_set(FADE_BIT) || spec.reduced_fade == base.reduced_fade)
    }

    #[test]
    fn an_entry_that_is_not_set_always_holds_its_default() {
        let curve = CubicBezier::new(0.4, 0.0, 0.2, 1.0);
        let tuned = MotionSpec::default()
            .with_duration(DurationToken::Short1, 0.07)
            .with_easing(EasingToken::Standard, curve)
            .with_spring(SpringPreset::FastSpatial, 900.0, 0.7)
            .with_duration_scale(2.0)
            .with_reduced_fade(0.1);
        let back = tuned
            .with_duration(DurationToken::Short1, 0.05)
            .with_easing(EasingToken::Standard, EasingToken::Standard.default_curve())
            .with_duration_scale(1.0)
            .with_reduced_fade(REDUCED_MOTION_FADE);
        let specs = [
            MotionSpec::default(),
            tuned,
            tuned.without_spring(SpringPreset::FastSpatial),
            tuned.normalized(),
            back,
            back.normalized(),
            back.without_spring(SpringPreset::FastSpatial).normalized(),
            MotionSpec::default().merged(&tuned),
            tuned.merged(&back).normalized(),
            // Rejected values set nothing.
            MotionSpec::default()
                .with_duration(DurationToken::Long1, f32::NAN)
                .with_duration_scale(f32::INFINITY)
                .with_reduced_fade(f32::NAN)
                .with_spring(SpringPreset::SlowSpatial, -1.0, 1.0)
                .with_easing(
                    EasingToken::Linear,
                    CubicBezier::new(f32::NAN, 0.0, 1.0, 1.0),
                ),
        ];
        for spec in &specs {
            assert!(unset_entries_hold_defaults(spec), "{spec:?}");
        }
        assert!(specs[9].is_default());
    }

    #[test]
    fn specs_compare_by_what_they_set() {
        let a = MotionSpec::default().with_duration(DurationToken::Short1, 0.07);
        assert_eq!(MotionSpec::default(), MotionSpec::MATERIAL3);
        assert_eq!(a, a.with_duration(DurationToken::Short1, 0.07));
        assert_ne!(a, MotionSpec::default());
        assert_ne!(a, a.with_duration(DurationToken::Short1, 0.08));
        assert_ne!(a, a.with_duration_scale(2.0));
        assert_ne!(
            a.with_spring(SpringPreset::FastSpatial, 900.0, 0.7),
            a.with_spring(SpringPreset::FastSpatial, 900.0, 0.8)
        );
        assert_ne!(a.with_reduced_fade(0.1), a.with_reduced_fade(0.2));
        let curve = CubicBezier::new(0.4, 0.0, 0.2, 1.0);
        assert_ne!(
            a.with_easing(EasingToken::Standard, curve),
            a.with_easing(EasingToken::Linear, curve)
        );
    }

    #[test]
    fn normalizing_forgets_the_entries_that_hold_the_material_values() {
        // Set to the default: a patch that still lays the default over a
        // parent, and nothing once normalized.
        let explicit = MotionSpec::default()
            .with_duration_scale(1.0)
            .with_duration(DurationToken::Medium2, 0.3)
            .with_easing(
                EasingToken::Emphasized,
                EasingToken::Emphasized.default_curve(),
            )
            .with_reduced_fade(REDUCED_MOTION_FADE);
        assert!(!explicit.is_default());
        assert!(explicit.normalized().is_default());
        assert_eq!(explicit.normalized(), MotionSpec::default());
        let parent = MotionSpec::default().with_duration_scale(2.0);
        assert_eq!(parent.merged(&explicit).duration_scale(), 1.0);
        assert!(parent.merged(&explicit).normalized().is_default());
        // What differs stays, a tuned spring too.
        let tuned = explicit
            .with_duration(DurationToken::Short1, 0.07)
            .with_spring(SpringPreset::FastSpatial, 900.0, 0.7);
        let normalized = tuned.normalized();
        assert_eq!(normalized.base_duration(DurationToken::Short1), 0.07);
        assert_eq!(
            normalized.spring(SpringPreset::FastSpatial),
            Some((900.0, 0.7))
        );
        assert_eq!(
            normalized,
            MotionSpec::default()
                .with_duration(DurationToken::Short1, 0.07)
                .with_spring(SpringPreset::FastSpatial, 900.0, 0.7)
        );
    }

    #[test]
    fn merging_lays_only_the_set_entries_over() {
        let base = MotionSpec::default()
            .with_duration(DurationToken::Short1, 0.07)
            .with_spring(SpringPreset::FastSpatial, 900.0, 0.7)
            .with_duration_scale(2.0);
        let over = MotionSpec::default()
            .with_duration(DurationToken::Long1, 0.4)
            .with_spring(SpringPreset::SlowSpatial, 100.0, 1.0)
            .with_reduced_fade(0.1);
        let merged = base.merged(&over);
        assert_eq!(merged.base_duration(DurationToken::Short1), 0.07);
        assert_eq!(merged.base_duration(DurationToken::Long1), 0.4);
        assert_eq!(merged.spring(SpringPreset::FastSpatial), Some((900.0, 0.7)));
        assert_eq!(merged.spring(SpringPreset::SlowSpatial), Some((100.0, 1.0)));
        assert_eq!(merged.duration_scale(), 2.0);
        assert_eq!(merged.reduced_fade(), 0.1);
        assert_eq!(base.merged(&MotionSpec::default()), base);
        assert_eq!(
            base.without_spring(SpringPreset::FastSpatial)
                .spring(SpringPreset::FastSpatial),
            None
        );
    }
}
