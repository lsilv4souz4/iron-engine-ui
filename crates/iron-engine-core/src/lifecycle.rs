//! Backend-independent visibility and animation clock for each native window.
#[derive(Debug, Clone)]
/// Tracks suspension, occlusion, minimization and size of one native window, plus its animation clock.
pub struct NativeWindowLifecycle {
    suspended: bool,
    occluded: bool,
    minimized: bool,
    visible: bool,
    width: u32,
    height: u32,
    fresh_clock: bool,
}
impl NativeWindowLifecycle {
    /// Creates the lifecycle state for a window of the given size in pixels.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            suspended: false,
            occluded: false,
            minimized: false,
            visible: true,
            width,
            height,
            fresh_clock: true,
        }
    }
    /// Returns true when the window is visible, not suspended, not occluded, not minimized and has a non-empty size.
    pub fn is_active(&self) -> bool {
        !self.suspended
            && !self.occluded
            && !self.minimized
            && self.visible
            && self.width > 0
            && self.height > 0
    }
    /// Marks the animation clock to restart on the next frame.
    pub fn reset_clock(&mut self) {
        self.fresh_clock = true;
    }
    /// Returns true while the window is suspended.
    pub fn is_suspended(&self) -> bool {
        self.suspended
    }
    /// Suspends the window and restarts its animation clock.
    pub fn suspend(&mut self) {
        self.suspended = true;
        self.fresh_clock = true;
    }
    /// Resumes a suspended window.
    pub fn resume(&mut self) {
        if self.suspended {
            self.fresh_clock = true;
        }
        self.suspended = false;
    }
    /// Sets whether the window is fully covered by other windows.
    pub fn set_occluded(&mut self, occluded: bool) {
        if self.occluded != occluded {
            self.fresh_clock = true;
        }
        self.occluded = occluded;
    }
    /// Unsupported native queries return None and preserve the last known state.
    pub fn update_visibility(&mut self, minimized: Option<bool>, visible: Option<bool>) {
        if let Some(value) = minimized {
            if value != self.minimized {
                self.fresh_clock = true;
            }
            self.minimized = value;
        }
        if let Some(value) = visible {
            if value != self.visible {
                self.fresh_clock = true;
            }
            self.visible = value;
        }
    }
    /// Updates the window size in pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        if (self.width == 0 || self.height == 0) && width > 0 && height > 0 {
            self.fresh_clock = true;
        }
        self.width = width;
        self.height = height;
    }
    /// None pauses time. First active tick resumes at a normal frame interval.
    pub fn animation_delta(&mut self, elapsed: f32) -> Option<f32> {
        self.animation_delta_at_refresh(elapsed, None)
    }
    /// First tick follows the reported monitor interval instead of assuming 60 Hz.
    pub fn animation_delta_at_refresh(
        &mut self,
        elapsed: f32,
        millihertz: Option<u32>,
    ) -> Option<f32> {
        if !self.is_active() {
            return None;
        }
        Some(if std::mem::take(&mut self.fresh_clock) {
            crate::pacing::refresh_interval(millihertz).as_secs_f32()
        } else {
            if elapsed.is_finite() {
                elapsed.clamp(0.0, 0.05)
            } else {
                0.0
            }
        })
    }
}
