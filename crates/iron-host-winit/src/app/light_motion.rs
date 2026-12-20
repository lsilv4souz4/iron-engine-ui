//! The light on glass that follows how the device is held
//! (`with_light_from_motion`).
use super::*;
use crate::platform::{Gravity, MotionReadings, PlatformServices};
use std::sync::atomic::{AtomicBool, Ordering};

/// Steps the light turns in, degrees: each one repaints the windows.
const STEP: f32 = 3.0;
/// How much of the gravity has to run along the screen for the light to
/// follow it, from not at all to fully. A device lying flat has no up.
const FLAT: f32 = 0.15;
const HELD: f32 = 0.5;

/// Degrees the light turns on the screen so that it stays still in the room.
fn turn_for([x, y, _]: Gravity) -> f32 {
    let along = x.hypot(y);
    let follow = ((along - FLAT) / (HELD - FLAT)).clamp(0.0, 1.0);
    if follow <= 0.0 {
        return 0.0;
    }
    // Upright, the gravity points down the screen: nothing to turn.
    let turn = (-x).atan2(y).to_degrees() * follow;
    (turn / STEP).round() * STEP
}

/// The sensor, on only while it is wanted.
#[derive(Debug, Default)]
pub(crate) struct LightMotion {
    enabled: bool,
    readings: Option<Box<dyn MotionReadings>>,
    moved: Arc<AtomicBool>,
}

impl LightMotion {
    /// Turns the sensor off; the light stays where it is.
    pub(crate) fn stop(&mut self) {
        self.readings = None;
    }
}

impl WinitApp {
    /// The light on glass surfaces stays still in the room while the device
    /// is tilted, read from its motion sensors (Android and iOS; elsewhere
    /// nothing changes). Off by default: while it is on, each few degrees of
    /// tilt repaint the windows. Off too under reduced motion and in the
    /// background.
    pub fn with_light_from_motion(mut self, enabled: bool) -> Self {
        self.light_motion.enabled = enabled;
        self
    }

    /// [`with_light_from_motion`](Self::with_light_from_motion) while the app
    /// runs. `true` when it changed.
    pub(super) fn set_light_motion(&mut self, enabled: bool, services: &PlatformServices) -> bool {
        let before = self.light_motion.enabled;
        self.light_motion.enabled = enabled;
        self.follow_light(services);
        self.light_motion.enabled != before
    }

    /// What another thread left a mark for before waking the host: changed
    /// system preferences, low memory and a turned device. Looked at on every pass of the
    /// loop, not only on the wake: wakes are coalesced with the jobs, and a
    /// drain elsewhere may take the one that was meant for a mark.
    pub(crate) fn service_notices(&mut self, services: &PlatformServices) {
        if self.preferences_dirty.swap(false, Ordering::AcqRel) {
            self.refresh_system_preferences();
        }
        if self.low_memory.notice.swap(false, Ordering::AcqRel) {
            self.release_for_low_memory();
        }
        if !self.lifecycle.is_suspended() {
            self.follow_light(services);
        }
    }

    /// Starts or stops the sensor as needed, and turns the light to its last
    /// reading. The host calls it when it is woken.
    pub(crate) fn follow_light(&mut self, services: &PlatformServices) {
        let wanted = self.light_motion.enabled && !self.theme_manager.reduced_motion();
        if !wanted {
            self.light_motion.stop();
        } else if self.light_motion.readings.is_none() {
            let (moved, wake) = (self.light_motion.moved.clone(), self.main_handle.clone());
            let wake = move || {
                if !moved.swap(true, Ordering::AcqRel) {
                    wake.wake();
                }
            };
            match services.motion.watch_gravity(Arc::new(wake)) {
                Ok(readings) => self.light_motion.readings = Some(readings),
                // No sensor here: it will not appear later.
                Err(error) => {
                    self.light_motion.enabled = false;
                    if !error.is_unsupported() {
                        crate::log::log_warn!(
                            "[iron-engine-ui] The light does not follow the device: {error}"
                        );
                    }
                }
            }
        }
        let moved = self.light_motion.moved.swap(false, Ordering::AcqRel);
        let turn = match &self.light_motion.readings {
            Some(readings) if moved => readings.gravity().map(turn_for),
            Some(_) => None,
            None => Some(0.0),
        };
        if let Some(turn) = turn.filter(|turn| *turn != self.theme_manager.light_turn()) {
            self.theme_manager.set_light_turn(turn);
            self.theme_changed_by_job();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_platform::mock::MockPlatform;

    #[test]
    fn the_light_stays_still_in_the_room() {
        assert_eq!(turn_for([0.0, 1.0, 0.0]), 0.0);
        // Right side down by 30 degrees: the room turns the other way.
        assert_eq!(turn_for([0.5, 0.866, 0.0]), -30.0);
        assert_eq!(turn_for([-1.0, 0.0, 0.0]), 90.0);
        // Lying on a table there is no up.
        assert_eq!(turn_for([0.05, 0.05, 0.99]), 0.0);
        let leaning = turn_for([0.2, 0.0, 0.98]);
        assert!((-45.0..0.0).contains(&leaning), "{leaning}");
    }

    #[test]
    fn a_wake_taken_by_a_drain_does_not_lose_the_turn() {
        let (services, device) = MockPlatform::services();
        let mut app = WinitApp::new("Light", 100, 100).with_light_from_motion(true);
        // Not the motion setting of the computer that runs the test.
        app.theme_manager
            .set_motion_policy(md3_design::MotionPolicy::Full);
        app.service_notices(&services);
        assert_eq!(device.tilt([0.5, 0.866, 0.0]), 1);
        // The jobs are drained, and the wake with them.
        app.drain_pending_tasks();
        app.service_notices(&services);
        assert_eq!(app.theme_manager.light_turn(), -30.0);
        assert_eq!(device.tilt([0.0, 1.0, 0.0]), 1);
        app.service_notices(&services);
        assert_eq!(
            app.theme_manager.light_turn(),
            0.0,
            "and the next one comes"
        );
    }

    #[test]
    fn the_app_turns_it_on_and_off_while_it_runs() {
        let (services, device) = MockPlatform::services();
        let mut app = WinitApp::new("Light", 100, 100);
        app.theme_manager
            .set_motion_policy(md3_design::MotionPolicy::Full);
        assert!(app.set_light_motion(true, &services));
        assert!(!app.set_light_motion(true, &services));
        assert_eq!(device.tilt([0.5, 0.866, 0.0]), 1);
        app.service_notices(&services);
        assert_eq!(app.theme_manager.light_turn(), -30.0);
        assert!(app.set_light_motion(false, &services));
        assert_eq!(app.theme_manager.light_turn(), 0.0);
        assert_eq!(device.tilt([1.0, 0.0, 0.0]), 0, "the sensor is off");
    }

    #[test]
    fn it_follows_the_sensor_only_when_asked_and_without_reduced_motion() {
        let (services, device) = MockPlatform::services();
        let mut app = WinitApp::new("Light", 100, 100);
        app.follow_light(&services);
        assert_eq!(device.tilt([0.5, 0.866, 0.0]), 0, "off by default");

        let mut app = WinitApp::new("Light", 100, 100).with_light_from_motion(true);
        app.follow_light(&services);
        let revision = app.theme_manager.revision();
        assert_eq!(device.tilt([0.5, 0.866, 0.0]), 1);
        app.follow_light(&services);
        assert_eq!(app.theme_manager.light_turn(), -30.0);
        assert_ne!(app.theme_manager.revision(), revision);

        // Less than a step, and a wake for another reason: no repaint.
        let revision = app.theme_manager.revision();
        device.tilt([0.51, 0.86, 0.0]);
        app.follow_light(&services);
        app.follow_light(&services);
        assert_eq!(app.theme_manager.revision(), revision);

        app.theme_manager.set_reduced_motion(true);
        app.follow_light(&services);
        assert_eq!(app.theme_manager.light_turn(), 0.0);
        assert_eq!(device.tilt([1.0, 0.0, 0.0]), 0, "the sensor is off");
    }
}
