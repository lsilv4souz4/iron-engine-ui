//! How the device is held, from its motion sensors.

use crate::{PlatformError, PlatformResult, WakeFn};
use std::sync::{Arc, Mutex, PoisonError};

/// Pull of the earth on a device, as a unit vector in the axes of the
/// screen: x to its right, y down, z into it. `[0, 1, 0]` is a device held
/// upright and `[0, 0, 1]` one lying on a table.
pub type Gravity = [f32; 3];

/// Motion sensors of the device. Read only while someone holds the
/// [`MotionReadings`]; a desktop has none.
pub trait MotionSensor: Send + Sync {
    /// Starts the sensor. `wake` is called, on any thread, when the device
    /// was turned; it must only schedule work. Dropping the value stops the
    /// sensor.
    fn watch_gravity(&self, wake: WakeFn) -> PlatformResult<Box<dyn MotionReadings>>;
}

/// A sensor that is on.
pub trait MotionReadings: std::fmt::Debug {
    /// The last reading, already in the axes of the screen as it is rotated
    /// now; `None` before the first one. Called on the UI thread.
    fn gravity(&self) -> Option<Gravity>;
}

/// [`MotionSensor`] of a platform without one.
#[derive(Debug, Clone, Copy)]
pub struct UnsupportedMotion {
    platform: &'static str,
}

impl UnsupportedMotion {
    /// For the platform called `platform` in the errors.
    pub const fn new(platform: &'static str) -> Self {
        Self { platform }
    }
}

impl MotionSensor for UnsupportedMotion {
    fn watch_gravity(&self, _wake: WakeFn) -> PlatformResult<Box<dyn MotionReadings>> {
        Err(PlatformError::unsupported("motion sensors", self.platform))
    }
}

/// How much of each new sample the reading takes.
const FOLLOW: f32 = 0.35;
/// The least turn worth telling, the cosine of 1.5 degrees.
const LEAST_TURN: f32 = 0.999_657;

#[derive(Debug, Default)]
struct Samples {
    smooth: Option<Gravity>,
    told: Option<Gravity>,
}

/// Samples of a sensor, smoothed, shared between the thread that reads it
/// and the UI thread. For the implementations of [`MotionSensor`].
#[derive(Debug, Clone, Default)]
pub struct GravityCell(Arc<Mutex<Samples>>);

fn unit(v: Gravity) -> Option<Gravity> {
    let length = v.iter().map(|c| c * c).sum::<f32>().sqrt();
    (length.is_finite() && length > 1e-3).then(|| v.map(|c| c / length))
}

impl GravityCell {
    /// Takes a sample in any unit; `true` when the device was turned enough
    /// since the last `true` to tell the app.
    pub fn push(&self, sample: Gravity) -> bool {
        let Some(sample) = unit(sample) else {
            return false;
        };
        let mut samples = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let smooth = samples.smooth.map_or(sample, |old| {
            let mixed = [0, 1, 2].map(|axis: usize| {
                let of = |v: Gravity| v.get(axis).copied().unwrap_or_default();
                of(old) + (of(sample) - of(old)) * FOLLOW
            });
            // Opposite samples cancel: start again from the new one.
            unit(mixed).unwrap_or(sample)
        });
        samples.smooth = Some(smooth);
        let turned = samples.told.is_none_or(|told| {
            let cosine: f32 = told.iter().zip(smooth).map(|(a, b)| a * b).sum();
            cosine < LEAST_TURN
        });
        if turned {
            samples.told = Some(smooth);
        }
        turned
    }

    /// The reading last told, in the axes of the samples.
    pub fn get(&self) -> Option<Gravity> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).told
    }
}

/// A reading in the axes of the device turned into those of its screen,
/// which shows the picture for a device turned `quarters` quarter turns
/// counterclockwise (`Display.getRotation` of Android).
pub fn on_rotated_screen([x, y, z]: Gravity, quarters: i32) -> Gravity {
    match quarters.rem_euclid(4) {
        0 => [x, y, z],
        1 => [y, -x, z],
        2 => [-x, -y, z],
        _ => [-y, x, z],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_device_tells_once_and_a_turned_one_follows() {
        let cell = GravityCell::default();
        assert_eq!(cell.get(), None);
        assert!(!cell.push([0.0; 3]) && !cell.push([f32::NAN, 0.0, 1.0]));
        assert!(cell.push([0.0, 9.81, 0.0]));
        assert_eq!(cell.get(), Some([0.0, 1.0, 0.0]));
        // The noise of a hand.
        for noise in [0.02, -0.03, 0.01, 0.04] {
            assert!(!cell.push([noise, 9.81, -noise]));
        }
        let told = (0..20).filter(|_| cell.push([9.81, 0.0, 0.0])).count();
        assert!((4..20).contains(&told), "smoothly, then still: {told}");
        assert!(cell.get().is_some_and(|g| g[0] > 0.99));
    }

    #[test]
    fn upright_is_down_on_the_screen_however_it_is_rotated() {
        // Turned counterclockwise (its left side down) the device puts the
        // picture a quarter turn on, so it stays upright for who looks.
        let left_down = [-1.0, 0.0, 0.0];
        assert_eq!(on_rotated_screen([0.0, 1.0, 0.0], 0), [0.0, 1.0, 0.0]);
        assert_eq!(on_rotated_screen(left_down, 1)[1], 1.0);
        assert_eq!(on_rotated_screen([1.0, 0.0, 0.0], 3)[1], 1.0);
        assert_eq!(on_rotated_screen([0.0, -1.0, 0.0], 2)[1], 1.0);
    }

    #[test]
    fn a_platform_without_sensors_says_so() {
        let sensor = UnsupportedMotion::new("test");
        let result = sensor.watch_gravity(Arc::new(|| {}));
        assert!(result.is_err_and(|e| e.is_unsupported()));
    }
}
