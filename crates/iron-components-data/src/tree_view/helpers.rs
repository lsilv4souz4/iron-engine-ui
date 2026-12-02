//! Tree helper functions: checkbox aggregation, loading spinner arc and prefix search.

use super::*;

pub(super) fn aggregate(states: impl Iterator<Item = CheckState>) -> CheckState {
    let (mut any_on, mut any_off, mut any) = (false, false, false);
    for state in states {
        any = true;
        match state {
            CheckState::Checked => any_on = true,
            CheckState::Unchecked => any_off = true,
            CheckState::Indeterminate => return CheckState::Indeterminate,
        }
    }
    match (any, any_on, any_off) {
        (false, _, _) => CheckState::Unchecked,
        (_, true, false) => CheckState::Checked,
        (_, false, _) => CheckState::Unchecked,
        _ => CheckState::Indeterminate,
    }
}

/// Partial ring (270°) for the loading indicator, rotated by `phase`.
pub(crate) fn spinner_path(phase: f32) -> String {
    const STEPS: usize = 12;
    let sweep = std::f32::consts::PI * 1.5;
    let point = |r: f32, t: f32| {
        let a = phase + sweep * t;
        (12.0 + r * a.cos(), 12.0 + r * a.sin())
    };
    let mut path = String::with_capacity(STEPS * 28);
    for i in 0..=STEPS {
        let (x, y) = point(9.0, i as f32 / STEPS as f32);
        let _ = write!(path, "{}{x:.2} {y:.2}", if i == 0 { 'M' } else { 'L' });
    }
    for i in (0..=STEPS).rev() {
        let (x, y) = point(6.5, i as f32 / STEPS as f32);
        let _ = write!(path, "L{x:.2} {y:.2}");
    }
    path.push('Z');
    path
}
