//! How the device is held: the gravity sensor (or, without one, the
//! accelerometer) through the NDK, on a thread of its own that sleeps
//! between samples and ends with the readings.

use crate::AndroidPlatform;
use iron_platform::{MotionReadings, MotionSensor, PlatformResult, WakeFn};

/// Android axes (x to the right, y up, z out of the screen; the sensor
/// measures what holds the device, so upright reads +y) as a pull in the
/// axes of [`Gravity`](iron_platform::Gravity).
pub(crate) fn pull([x, y, z]: [f32; 3]) -> [f32; 3] {
    [-x, y, z]
}

impl MotionSensor for AndroidPlatform {
    fn watch_gravity(&self, wake: WakeFn) -> PlatformResult<Box<dyn MotionReadings>> {
        watch_native(wake)
    }
}

#[cfg(not(target_os = "android"))]
fn watch_native(_wake: WakeFn) -> PlatformResult<Box<dyn MotionReadings>> {
    Err(crate::off_android("motion sensors"))
}

#[cfg(target_os = "android")]
fn watch_native(wake: WakeFn) -> PlatformResult<Box<dyn MotionReadings>> {
    Ok(Box::new(crate::sensor::SensorThread::start(wake)?))
}

/// `Display.getRotation` of the activity: quarter turns.
#[cfg(target_os = "android")]
pub(crate) fn screen_rotation() -> PlatformResult<i32> {
    crate::native::with_window_activity("screen rotation", |env, activity| {
        let manager = env
            .call_method(
                activity,
                "getWindowManager",
                "()Landroid/view/WindowManager;",
                &[],
            )?
            .l()?;
        let display = env
            .call_method(
                &manager,
                "getDefaultDisplay",
                "()Landroid/view/Display;",
                &[],
            )?
            .l()?;
        env.call_method(&display, "getRotation", "()I", &[])?.i()
    })
}

#[cfg(test)]
mod tests {
    use super::pull;

    #[test]
    fn readings_become_the_pull_of_the_earth() {
        assert_eq!(pull([0.0, 9.8, 0.0]), [-0.0, 9.8, 0.0], "upright");
        assert_eq!(pull([0.0, 0.0, 9.8])[2], 9.8, "on a table, face up");
        // Its right side down, what holds it points to its left.
        assert_eq!(pull([-9.8, 0.0, 0.0])[0], 9.8);
    }
}
