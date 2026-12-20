//! System preferences (accessibility and colors) applied to the theme.

use super::*;

/// Text scale factor (`1.0` = 100%) as the whole percentage the theme keeps
/// in [`SystemUiPreferences::text_scale_percent`](iron_engine_core::core::theme::SystemUiPreferences):
/// rounded to the nearest percent and clamped to 50..=300. `None` for a
/// factor that is not finite or not positive (the system gave nothing usable).
pub fn text_scale_percent(scale: f32) -> Option<u16> {
    (scale.is_finite() && scale > 0.0).then(|| (scale * 100.0).round().clamp(50.0, 300.0) as u16)
}

/// The one translation from the platform's [`iron_platform::SystemPreferences`]
/// to the theme's [`SystemUiPreferences`](iron_engine_core::core::theme::SystemUiPreferences):
/// `reduced_motion` is inverted into `animations`, `text_scale` goes through
/// [`text_scale_percent`]. Color scheme and accent are not accessibility
/// preferences and are not carried (the host applies them on its own policy).
pub fn ui_preferences_from_system(
    preferences: &iron_platform::SystemPreferences,
) -> iron_engine_core::core::theme::SystemUiPreferences {
    iron_engine_core::core::theme::SystemUiPreferences {
        high_contrast: preferences.high_contrast,
        animations: preferences.reduced_motion.map(|reduced| !reduced),
        transparency: preferences.transparency,
        text_scale_percent: preferences.text_scale.and_then(text_scale_percent),
    }
}

/// Applies native preferences to the theme. Accessibility (contrast, motion,
/// transparency and text size) is followed by default; the accent color only
/// when the application opted into following the system colors. Returns
/// whether anything changed.
pub(crate) fn apply_system_preferences(
    theme: &mut ThemeManager,
    preferences: Option<&iron_platform::SystemPreferences>,
    accessibility: bool,
    color_scheme: bool,
) -> bool {
    let Some(p) = preferences else {
        return false;
    };
    let mut changed = false;
    if accessibility {
        changed |= theme.set_system_preferences(ui_preferences_from_system(p));
    }
    if color_scheme {
        if let Some([r, g, b]) = p.accent {
            let seed = md3_design::color::Argb::from_rgb(r, g, b);
            if theme.seed_color() != seed {
                theme.set_seed_color(seed);
                changed = true;
            }
        }
    }
    changed
}

impl WinitApp {
    /// Accessibility preferences are followed by default; application color
    /// choices remain explicit unless color_scheme is enabled as well.
    pub fn with_system_preferences(mut self, accessibility: bool, color_scheme: bool) -> Self {
        self.follow_system_accessibility = accessibility;
        self.follow_system_color_scheme = color_scheme;
        self
    }

    /// Returns whether accessibility and color scheme follow the system, as (accessibility, color_scheme).
    pub fn system_preferences_policy(&self) -> (bool, bool) {
        (
            self.follow_system_accessibility,
            self.follow_system_color_scheme,
        )
    }

    /// Re-reads the system preferences.
    pub fn refresh_system_preferences(&mut self) {
        self.preferences_dirty
            .store(false, std::sync::atomic::Ordering::Release);
        // Platforms without preferences (stubs) answer Unsupported: leave the
        // application's own theme untouched instead of guessing.
        let platform = crate::platform::shared().preferences.read().ok();
        let window_dark = self
            .window
            .as_ref()
            .and_then(|w| w.theme())
            .map(|t| t == winit::window::Theme::Dark);
        let mut changed = apply_system_preferences(
            &mut self.theme_manager,
            platform.as_ref(),
            self.follow_system_accessibility,
            self.follow_system_color_scheme,
        );
        // What a test forced stays over what the system says.
        if let Some(forced) = self.test_preferences {
            changed |= self.theme_manager.set_system_preferences(forced);
        }
        if self.follow_system_color_scheme {
            if let Some(dark) = window_dark {
                if self.theme_manager.is_dark() != dark {
                    self.theme_manager.set_dark_mode(dark);
                    changed = true;
                }
            }
        }
        if changed {
            self.redraw_invalidated = true;
            self.telemetry_theme();
            for window in self
                .window
                .iter()
                .chain(self.secondary_windows.values().map(|s| &s.window))
            {
                request_redraw(window, &self.diagnostics);
            }
        }
    }
}

/// System areas of `window` in dp `[top, right, bottom, left]`, when the
/// platform reports them (Android); `Ok(None)` where it does not, `Err` when
/// it could not now (on Android, before the window is on screen).
pub(crate) fn read_safe_area(
    services: &crate::platform::PlatformServices,
    window: crate::platform::NativeWindowHandle,
    scale: f32,
) -> Result<Option<[f32; 4]>, crate::platform::PlatformError> {
    if !services.window.capabilities().safe_area {
        return Ok(None);
    }
    let insets = services.window.safe_area(window)?.to_logical(scale);
    Ok(Some([insets.top, insets.right, insets.bottom, insets.left]))
}

/// Height in dp of the on-screen keyboard of `window`, where the platform
/// reports it (Android 11+); `Ok(None)` where it does not, `Err` when it could
/// not now.
pub(crate) fn read_keyboard_inset(
    services: &crate::platform::PlatformServices,
    window: crate::platform::NativeWindowHandle,
    scale: f32,
) -> Result<Option<f32>, crate::platform::PlatformError> {
    if !services.window.capabilities().safe_area {
        return Ok(None);
    }
    match services.window.keyboard_inset(window) {
        Ok(px) if scale.is_finite() && scale > 0.0 => Ok(Some(px / scale)),
        Ok(px) => Ok(Some(px)),
        Err(error) if error.is_unsupported() => Ok(None),
        Err(error) => Err(error),
    }
}

/// How long the keyboard height is watched after the text input opens
/// or closes (the keyboard slides meanwhile). Time, not loop turns: while
/// something animates the loop turns far faster than the frames, and a
/// count ran out before the keyboard rose (a sheet still opening stayed
/// behind it). Three seconds: a keyboard app started cold (Gboard on the
/// API 37 emulator) showed 1.55 s after the tap.
pub(crate) const KEYBOARD_WATCH: std::time::Duration = std::time::Duration::from_millis(3000);

/// At most one read of the keyboard height per frame while watching.
pub(crate) const KEYBOARD_READ_EVERY: std::time::Duration = std::time::Duration::from_millis(16);

/// With the keyboard up and no watch running, its height is checked
/// this often, without a frame unless it changed. Back hides the keyboard
/// with the field still focused and Android tells native code nothing (the
/// `NativeActivity` sends neither `ContentRectChanged` nor `InsetsChanged`
/// for the keyboard: checked on the API 37 emulator). Limitation: this
/// check is work while the keyboard is up; it stops once the app reports
/// inset changes itself (`notify_insets_changed`).
pub(crate) const KEYBOARD_CHECK_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// When the loop must wake next for the keyboard height: while a watch
/// runs, at the next read ([`KEYBOARD_READ_EVERY`] after the last one);
/// otherwise, with the keyboard up, at the next check
/// ([`KEYBOARD_CHECK_EVERY`]); with it down and no watch, never.
///
/// The watch wakes the loop by this deadline, not by a redraw: a
/// read that finds the same height draws nothing.
pub(crate) fn keyboard_check_at(
    watching: bool,
    up: bool,
    read: Option<crate::HostInstant>,
    now: crate::HostInstant,
) -> Option<crate::HostInstant> {
    if watching {
        return Some(read.map_or(now, |at| at + KEYBOARD_READ_EVERY));
    }
    up.then(|| read.map_or(now, |at| at + KEYBOARD_CHECK_EVERY))
}

/// What the host does about the keyboard height at a loop turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyboardStep {
    /// Not watching (or the watch ended): nothing to do.
    Idle,
    /// Watching, read this frame already: ask for the next frame.
    Wait,
    /// Watching and due: read the height, then ask for the next frame.
    Read,
}

/// The step at `now` for a watch started at `watch`, last read at `read`.
pub(crate) fn keyboard_step(
    watch: Option<crate::HostInstant>,
    read: Option<crate::HostInstant>,
    now: crate::HostInstant,
) -> KeyboardStep {
    match watch {
        Some(since) if now.saturating_duration_since(since) <= KEYBOARD_WATCH => match read {
            Some(at) if now.saturating_duration_since(at) < KEYBOARD_READ_EVERY => {
                KeyboardStep::Wait
            }
            _ => KeyboardStep::Read,
        },
        _ => KeyboardStep::Idle,
    }
}

/// How many loop iterations a failed read is retried (each asks for
/// one frame), so a window not yet on screen still gets its areas.
pub(crate) const SAFE_AREA_RETRIES: u8 = 30;

impl WinitApp {
    /// Lays the root out clear of the system areas (status bar,
    /// gesture bar, camera cutout), in dp `[top, right, bottom, left]`. The
    /// host reads them itself where the platform reports them (see
    /// [`refresh_safe_area`](Self::refresh_safe_area)); an app with its own
    /// source can set them here.
    pub fn set_safe_area(&mut self, insets: [f32; 4]) {
        let before = self.layout_engine.safe_area();
        self.layout_engine.set_safe_area(insets);
        if self.layout_engine.safe_area() != before {
            self.redraw_invalidated = true;
            if let Some(window) = &self.window {
                request_redraw(window, &self.diagnostics);
            }
        }
    }

    /// Keeps the clock and icons of the system bars readable over the theme.
    /// Only where the system draws over the window, once it is on screen
    /// (that is when the safe areas are known).
    pub(super) fn sync_system_bars(&mut self) {
        let dark = self.theme_manager.is_dark();
        if self.system_bars_over == Some(dark) || self.layout_engine.safe_area() == [0.0; 4] {
            return;
        }
        self.system_bars_over = Some(dark);
        let window = crate::platform::main_window().unwrap_or_default();
        match crate::platform::shared()
            .window
            .set_system_bars_over(window, dark)
        {
            Ok(()) | Err(iron_platform::PlatformError::Unsupported { .. }) => {}
            Err(error) => crate::log::log_warn!("[iron-engine-ui] system bars: {error}"),
        }
    }

    /// Lets the app's content go to the edges of the main window, under the
    /// system bars (status bar, gesture bar, camera cutout), where it blurs
    /// and fades so the clock and the icons stay readable. Widgets that must
    /// not go there take their distance from the environment, as
    /// `env(safe-area-inset-top)`: the first and last rows of a scroll view,
    /// a bar at an edge. Off by default: the root is laid out clear of the
    /// bars. No effect where the system draws over nothing (desktops).
    pub fn with_content_under_system_bars(mut self, under: bool) -> Self {
        self.layout_engine.set_covers_safe_area(under);
        self
    }

    /// Height in dp of the on-screen keyboard over the bottom of the
    /// window (0 when hidden). Widgets that must stay above it (the bottom
    /// sheet) read it at every layout and move without a rebuild. The host
    /// reads it itself where the platform reports it (Android 11+); an app
    /// with its own source, or a test, can set it here.
    pub fn set_keyboard_inset(&mut self, height: f32) {
        let before = self.layout_engine.keyboard_inset();
        self.layout_engine.set_keyboard_inset(height);
        if self.layout_engine.keyboard_inset() != before {
            crate::log::log_info!(
                "[iron-engine-ui] keyboard inset: {:.0} dp",
                self.layout_engine.keyboard_inset()
            );
            self.redraw_invalidated = true;
            if let Some(window) = &self.window {
                request_redraw(window, &self.diagnostics);
            }
        }
    }

    /// The keyboard height of [`set_keyboard_inset`](Self::set_keyboard_inset).
    pub fn keyboard_inset(&self) -> f32 {
        self.layout_engine.keyboard_inset()
    }

    /// System areas the root is laid out clear of, in dp.
    pub fn safe_area(&self) -> [f32; 4] {
        self.layout_engine.safe_area()
    }

    /// Re-reads the system areas and preferences after a
    /// window event that may carry a system change (focus back, new size or
    /// scale, the activity resumed). Android and iOS tell native code about neither,
    /// so its platform is asked to look again first. Returns `false` when the
    /// platform has the areas but could not read them now (the host retries).
    pub fn refresh_safe_area(&mut self) -> bool {
        crate::platform::notify_system_changed();
        let services = crate::platform::shared();
        let window = crate::platform::main_window().unwrap_or_default();
        match read_safe_area(services, window, self.scale_factor) {
            Ok(Some(insets)) => {
                self.set_safe_area(insets);
                true
            }
            Ok(None) => true,
            Err(error) => {
                if self.safe_area_retries == 0 {
                    crate::log::log_warn!("[iron-engine-ui] safe area: {error}; retrying");
                }
                false
            }
        }
    }

    /// Rereads the areas when an event marked them stale; a failed
    /// read is retried on the next iterations (one frame each), up to
    /// [`SAFE_AREA_RETRIES`].
    /// After the text input opens or closes, or another event that may
    /// move the keyboard, reads its height for [`KEYBOARD_WATCH`], once per
    /// frame. Where the platform does not report it, nothing is read again.
    pub(super) fn service_keyboard(&mut self) {
        let now = crate::HostInstant::now();
        let open = matches!(self.ime_area, Some(Some(_)));
        if open != self.keyboard_ime_open {
            self.keyboard_ime_open = open;
            self.keyboard_watch = Some(now);
        }
        let step = keyboard_step(self.keyboard_watch, self.keyboard_read, now);
        if step == KeyboardStep::Idle {
            self.keyboard_watch = None;
            // The keyboard is still up: check it now and then (Back may
            // have hidden it without telling anyone).
            if self
                .keyboard_check_deadline(now)
                .is_some_and(|at| at <= now)
            {
                self.keyboard_read = Some(now);
                self.read_keyboard();
            }
            return;
        }
        if step == KeyboardStep::Read {
            self.keyboard_read = Some(now);
            if !self.read_keyboard() {
                self.keyboard_watch = None;
                self.keyboard_read = None;
            }
        }
        // The next read is a loop deadline (`keyboard_check_deadline`);
        // a height that changed redraws through `set_keyboard_inset`.
    }

    /// Reads the keyboard height once and applies it. `false` where the
    /// platform does not report it.
    fn read_keyboard(&mut self) -> bool {
        let services = crate::platform::shared();
        let window = crate::platform::main_window().unwrap_or_default();
        match read_keyboard_inset(services, window, self.scale_factor) {
            Ok(Some(height)) => {
                self.keyboard_reported = true;
                self.set_keyboard_inset(height);
                true
            }
            Ok(None) => false,
            Err(_) => true,
        }
    }

    /// When the loop must wake to check a keyboard that is up, where
    /// the platform reports it (an app that sets the height itself is not
    /// checked).
    pub(super) fn keyboard_check_deadline(
        &self,
        now: crate::HostInstant,
    ) -> Option<crate::HostInstant> {
        // A watch runs whatever was reported: the first read is what tells.
        // An app with its own insets listener reports every change itself.
        let up = self.keyboard_reported
            && self.keyboard_inset() > 0.0
            && !crate::platform::has_insets_bridge();
        keyboard_check_at(self.keyboard_watch.is_some(), up, self.keyboard_read, now)
    }

    /// An event that may move the keyboard (a touch, a key, a new size):
    /// read its height again for a moment.
    pub(super) fn watch_keyboard(&mut self) {
        self.keyboard_watch = Some(crate::HostInstant::now());
    }

    pub(super) fn service_safe_area(&mut self) {
        if !std::mem::take(&mut self.safe_area_stale) {
            return;
        }
        if self.refresh_safe_area() {
            self.safe_area_retries = 0;
        } else if self.safe_area_retries < SAFE_AREA_RETRIES {
            self.safe_area_retries += 1;
            self.safe_area_stale = true;
            if let Some(window) = &self.window {
                request_redraw(window, &self.diagnostics);
            }
        } else {
            crate::log::log_warn!("[iron-engine-ui] safe area: gave up after retries");
            self.safe_area_retries = 0;
        }
    }
}

#[cfg(test)]
#[path = "tests/system_preferences.rs"]
mod system_preferences_tests;
