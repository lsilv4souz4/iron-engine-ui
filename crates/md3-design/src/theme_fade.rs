//! The passage from one set of theme colors to the next.
//!
//! When the application changes the seed, goes dark or pins a color, the
//! theme already *is* the new one ([`ThemeManager::is_dark`] and the
//! configuration answer at once); only the colors it hands out travel. One
//! animation in the theme reaches every component, whatever paints it.

use crate::color::{ContrastLevel, DynamicScheme};
use crate::motion::{Interpolate, SpringPreset, SpringSolver};
use crate::theme::ThemeManager;

/// Writes every color role of `$out` from the ones of `$a` and `$b`.
macro_rules! blend_roles {
    ($out:ident, $a:ident, $b:ident, $t:ident: $($role:ident)*) => {
        $($out.$role = if $a.$role == $b.$role {
            $b.$role
        } else {
            Interpolate::interpolate(&$a.$role, &$b.$role, $t)
        };)*
    };
}

impl Interpolate for DynamicScheme {
    /// Every color role blended perceptually (OKLCH); the palettes and the
    /// flags are the ones of `to`.
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        let (a, b) = (self, to);
        let mut out = *to;
        blend_roles!(out, a, b, t:
            primary on_primary primary_container on_primary_container inverse_primary
            primary_fixed primary_fixed_dim on_primary_fixed on_primary_fixed_variant
            secondary on_secondary secondary_container on_secondary_container
            secondary_fixed secondary_fixed_dim on_secondary_fixed on_secondary_fixed_variant
            tertiary on_tertiary tertiary_container on_tertiary_container
            tertiary_fixed tertiary_fixed_dim on_tertiary_fixed on_tertiary_fixed_variant
            error on_error error_container on_error_container
            surface on_surface surface_variant on_surface_variant surface_dim surface_bright
            surface_container_lowest surface_container_low surface_container
            surface_container_high surface_container_highest
            inverse_surface inverse_on_surface outline outline_variant
            shadow scrim surface_tint background on_background);
        out
    }
}

/// A change of colors on its way, inside a [`ThemeManager`].
#[derive(Debug, Clone)]
pub(crate) struct ColorFade {
    pub(crate) from: DynamicScheme,
    /// The colors of the configuration.
    pub(crate) to: DynamicScheme,
    pub(crate) spring: SpringSolver,
}

/// Follows a theme from frame to frame and turns each change of its colors
/// into a passage. A host keeps one per theme and calls
/// [`advance`](Self::advance) before it lays out or paints; nothing else has
/// to know that the colors move.
///
/// High contrast and reduced motion change the colors at once, and so does a
/// configuration with
/// [`color_transition`](crate::DesignConfig::color_transition) off.
#[derive(Debug, Clone, Default)]
pub struct ThemeFade {
    shown: Option<Box<DynamicScheme>>,
    revision: u64,
}

impl ThemeFade {
    /// A follower that has seen no theme: the first one it meets is shown as
    /// it is.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `theme` changed since the last [`advance`](Self::advance).
    pub fn is_behind(&self, theme: &ThemeManager) -> bool {
        self.shown.is_none() || self.revision != theme.revision()
    }

    /// Moves the colors of `theme` by `dt` seconds. `true` while they are on
    /// their way, and on the step that arrives.
    pub fn advance(&mut self, theme: &mut ThemeManager, dt: f32) -> bool {
        let behind = self.is_behind(theme);
        if !behind && theme.color_progress().is_none() {
            return false;
        }
        if behind && theme.color_progress().is_none() {
            let seen = self.shown.take();
            if let Some(shown) = seen.filter(|shown| **shown != *theme.scheme()) {
                theme.fade_colors_from(*shown);
            }
        }
        let moving = theme.color_progress().is_some();
        theme.tick_colors(dt);
        self.shown = Some(Box::new(*theme.scheme()));
        self.revision = theme.revision();
        moving
    }
}

impl ThemeManager {
    /// Shows `from` and goes from it to the colors of the configuration as
    /// [`tick_colors`](Self::tick_colors) is called. Does nothing under
    /// reduced motion or high contrast, or with
    /// [`color_transition`](crate::DesignConfig::color_transition) off.
    pub fn fade_colors_from(&mut self, from: DynamicScheme) {
        let to = *self.target_scheme();
        let jump = self.reduced_motion()
            || !self.config().color_transition
            || self.contrast() == ContrastLevel::High
            || from.contrast_level == ContrastLevel::High;
        if jump || from == to {
            self.show_colors(to, None);
            return;
        }
        let (stiffness, damping) = self.spring(SpringPreset::SlowEffects);
        let mut spring = SpringSolver::with_params(0.0, stiffness, damping);
        spring.set_target(1.0);
        self.show_colors(
            from.interpolate(&to, 0.0),
            Some(Box::new(ColorFade { from, to, spring })),
        );
    }

    /// Moves the colors on their way by `dt` seconds; `true` while there is
    /// more to go.
    pub fn tick_colors(&mut self, dt: f32) -> bool {
        let Some(mut fade) = self.take_fade() else {
            return false;
        };
        if fade.spring.step(dt.max(0.0)) {
            let shown = fade.from.interpolate(&fade.to, fade.spring.position);
            self.show_colors(shown, Some(fade));
            true
        } else {
            self.show_colors(fade.to, None);
            false
        }
    }

    /// How far a change of colors is, from 0 to 1; `None` at rest.
    pub fn color_progress(&self) -> Option<f32> {
        Some(self.fade()?.spring.position.clamp(0.0, 1.0))
    }

    /// The colors of the configuration, where [`scheme`](Self::scheme) is
    /// going while a change of colors is on its way.
    pub fn target_scheme(&self) -> &DynamicScheme {
        self.fade().map_or(self.scheme(), |fade| &fade.to)
    }
}

/// The colors of a theme derived from another one (a subtree with its own
/// seed or brightness): when they differ from the parent's they cannot follow
/// its blend, so they take its pace instead.
#[derive(Debug, Clone, Default)]
pub struct DerivedFade {
    from: Option<(Box<DynamicScheme>, f32)>,
}

impl DerivedFade {
    /// Puts in `derived` the colors that go with the progress of `parent`.
    /// `before` is what the derived theme showed last.
    pub fn follow(
        &mut self,
        parent: &ThemeManager,
        derived: &mut ThemeManager,
        before: Option<&DynamicScheme>,
    ) {
        let own = derived.color_progress().is_none();
        let Some(progress) = parent.color_progress().filter(|_| own) else {
            self.from = None;
            return;
        };
        // The first step of a change, or of one that took over another.
        if self.from.as_ref().is_none_or(|(_, at)| progress < *at) {
            self.from = before.map(|shown| (Box::new(*shown), progress));
        }
        if let Some((from, at)) = &mut self.from {
            *at = progress;
            let to = *derived.scheme();
            if **from != to {
                derived.show_colors(from.interpolate(&to, progress), None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Argb;
    use crate::{DesignConfig, ThemeOverride};

    const FRAME: f32 = 1.0 / 60.0;

    fn distance(a: Argb, b: Argb) -> i32 {
        let gap = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
        gap(a.r(), b.r()) + gap(a.g(), b.g()) + gap(a.b(), b.b())
    }

    /// A theme at rest and the one that follows it.
    fn settled() -> (ThemeManager, ThemeFade) {
        let (mut theme, mut fade) = (ThemeManager::default(), ThemeFade::new());
        assert!(!fade.advance(&mut theme, FRAME), "the first theme just is");
        (theme, fade)
    }

    #[test]
    fn going_dark_passes_by_the_middle_and_arrives_exactly() {
        let (mut theme, mut fade) = settled();
        let light = *theme.scheme();
        theme.set_dark_mode(true);
        let dark = *theme.scheme();
        assert!(fade.advance(&mut theme, 0.0));
        assert_eq!(theme.scheme().surface, light.surface, "no flash");
        assert!(theme.is_dark(), "but it is dark already");
        assert_eq!(*theme.target_scheme(), dark);
        let mut middle = None;
        let mut frames = 0;
        while fade.advance(&mut theme, FRAME) {
            frames += 1;
            if middle.is_none() && theme.color_progress().is_some_and(|p| p >= 0.5) {
                middle = Some(theme.scheme().surface);
            }
            assert!(frames < 120, "it ends within two seconds");
        }
        let middle = middle.unwrap_or_default();
        let half = light.surface.interpolate(&dark.surface, 0.5);
        assert!(distance(middle, half) < 120, "{middle:?} {half:?}");
        assert!(distance(middle, light.surface) > 60 && distance(middle, dark.surface) > 60);
        assert_eq!(*theme.scheme(), dark);
        let revision = theme.revision();
        assert!(!fade.advance(&mut theme, FRAME));
        assert_eq!(theme.revision(), revision, "nothing at rest");
    }

    #[test]
    fn a_change_on_the_way_starts_from_what_is_shown() {
        let (mut theme, mut fade) = settled();
        theme.set_dark_mode(true);
        for _ in 0..6 {
            fade.advance(&mut theme, FRAME);
        }
        let shown = theme.scheme().surface;
        // Something else of the theme does not stop the colors.
        theme.set_density(crate::UiDensity::Compact);
        assert_eq!(theme.scheme().surface, shown);
        assert!(theme.color_progress().is_some());
        theme.set_dark_mode(false);
        fade.advance(&mut theme, 0.0);
        assert!(distance(theme.scheme().surface, shown) < 3);
        while fade.advance(&mut theme, FRAME) {}
        assert_eq!(*theme.scheme(), *ThemeManager::default().scheme());
    }

    #[test]
    fn reduced_motion_high_contrast_and_the_switch_change_at_once() {
        let reduced = DesignConfig::default().with_reduced_motion(true);
        let plain = DesignConfig::default().with_contrast(ContrastLevel::High);
        let off = DesignConfig::default().with_color_transition(false);
        for config in [reduced, plain, off] {
            let mut theme = ThemeManager::from_config(config).unwrap_or_default();
            let mut fade = ThemeFade::new();
            fade.advance(&mut theme, FRAME);
            theme.set_dark_mode(true);
            let dark = *theme.scheme();
            assert!(!fade.advance(&mut theme, FRAME));
            assert_eq!(*theme.scheme(), dark);
        }
    }

    #[test]
    fn a_derived_theme_keeps_the_pace_of_its_parent() {
        let (mut theme, mut fade) = settled();
        let own = ThemeOverride::new().with_seed(Argb(0xFF00_8055));
        let before = *theme.derive(&own).scheme();
        theme.set_dark_mode(true);
        let after = *theme.derive(&own).scheme();
        let mut follow = DerivedFade::default();
        let mut shown = before;
        fade.advance(&mut theme, 0.0);
        while fade.advance(&mut theme, FRAME) {
            let mut derived = theme.derive(&own);
            follow.follow(&theme, &mut derived, Some(&shown));
            let step = distance(derived.scheme().surface, shown.surface);
            assert!(step < 150, "no jump: {step}");
            shown = *derived.scheme();
        }
        assert_eq!(theme.derive(&own).scheme().surface, after.surface);
        // With the colors of its parent it has nothing of its own to follow.
        let same = ThemeOverride::new().with_density(crate::UiDensity::Compact);
        theme.set_dark_mode(false);
        fade.advance(&mut theme, FRAME * 3.0);
        assert_eq!(theme.derive(&same).scheme(), theme.scheme());
    }
}
