//! How the device is held, from `CMMotionManager`. The system fuses the
//! sensors; a thread asks it for the gravity a few times a second.

use crate::IosPlatform;
use iron_platform::{MotionReadings, MotionSensor, PlatformResult, WakeFn};

/// Core Motion axes (x to the right, y up, z out of the screen) in those of
/// [`Gravity`](iron_platform::Gravity).
pub(crate) fn pull([x, y, z]: [f64; 3]) -> [f32; 3] {
    [x as f32, -y as f32, -z as f32]
}

/// Quarter turns of a `UIInterfaceOrientation`, as
/// [`on_rotated_screen`](iron_platform::motion::on_rotated_screen) counts them.
pub(crate) fn quarters(orientation: isize) -> i32 {
    match orientation {
        // Landscape right: the device turned counterclockwise.
        3 => 1,
        2 => 2,
        4 => 3,
        _ => 0,
    }
}

impl MotionSensor for IosPlatform {
    fn watch_gravity(&self, wake: WakeFn) -> PlatformResult<Box<dyn MotionReadings>> {
        watch_native(wake)
    }
}

#[cfg(not(target_os = "ios"))]
fn watch_native(_wake: WakeFn) -> PlatformResult<Box<dyn MotionReadings>> {
    Err(crate::off_ios("motion sensors"))
}

#[cfg(target_os = "ios")]
fn watch_native(wake: WakeFn) -> PlatformResult<Box<dyn MotionReadings>> {
    Ok(Box::new(crate::native::motion::MotionThread::start(wake)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_and_orientations_are_those_of_the_contract() {
        assert_eq!(pull([0.0, -1.0, 0.0])[1], 1.0, "upright");
        assert_eq!(pull([0.0, 0.0, -1.0])[2], 1.0, "on a table, face up");
        // Its left side down, the picture stays upright.
        let left_down = pull([-1.0, 0.0, 0.0]);
        let seen = iron_platform::motion::on_rotated_screen(left_down, quarters(3));
        assert_eq!(seen[1], 1.0);
        assert_eq!((quarters(1), quarters(0)), (0, 0));
    }
}
