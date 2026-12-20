//! Windows filled with a material of the system (`with_window_material`).
//!
//! The window is created transparent, the platform fills it
//! (`NativeWindowQueries::set_window_material`) and its frames carry how much
//! of the theme's background covers the material. When any of them cannot, or
//! the user asked for less transparency, the window is the solid one of always.

use super::*;
use crate::platform::{OsFamily, WindowMaterial};

/// How much of the material the theme's background covers. Text keeps the
/// contrast of the theme over any wallpaper.
fn cover(material: WindowMaterial) -> f32 {
    match material {
        WindowMaterial::Wallpaper => 0.5,
        WindowMaterial::WallpaperStrong => 0.4,
        WindowMaterial::Blurred => 0.7,
        _ => 1.0,
    }
}

/// What is behind the content of one window.
#[derive(Debug, Default)]
pub(crate) struct WindowBackdrop {
    /// `Solid` when the system has no materials.
    material: WindowMaterial,
    dark: bool,
}

impl WindowBackdrop {
    /// Attributes of a window that will have `material`.
    pub(super) fn attributes(
        material: WindowMaterial,
        attributes: winit::window::WindowAttributes,
    ) -> winit::window::WindowAttributes {
        let offered = matches!(
            crate::platform::shared().family,
            OsFamily::Windows | OsFamily::MacOs
        );
        if material == WindowMaterial::Solid || !offered {
            return attributes;
        }
        attributes.with_system_material()
    }

    /// Asks the system for `material` in a window created for it.
    pub(super) fn attach(material: WindowMaterial, window: &Window, dark: bool) -> Self {
        if material == WindowMaterial::Solid {
            return Self::default();
        }
        let set = crate::native_queries::window_handle(window)
            .ok_or_else(|| "the window has no native handle".to_owned())
            .and_then(|handle| {
                crate::platform::shared()
                    .window
                    .set_window_material(handle, material, dark)
                    .map_err(|error| error.to_string())
            });
        match set {
            Ok(()) => Self { material, dark },
            Err(error) => {
                log_info!("[iron-engine-ui] Window material not available: {error}");
                Self::default()
            }
        }
    }

    /// The window's frames must carry alpha.
    pub(super) fn is_see_through(&self) -> bool {
        self.material != WindowMaterial::Solid
    }

    /// Linear color behind the next frame, not premultiplied, with the
    /// material kept in the version of the theme.
    pub(super) fn color(
        &mut self,
        window: &Window,
        surface: &WindowSurface,
        theme: &ThemeManager,
    ) -> [f32; 4] {
        if self.is_see_through() && self.dark != theme.is_dark() {
            *self = Self::attach(self.material, window, theme.is_dark());
        }
        let shown = if surface.is_see_through() {
            self.material
        } else {
            WindowMaterial::Solid
        };
        background(shown, theme)
    }
}

fn background(material: WindowMaterial, theme: &ThemeManager) -> [f32; 4] {
    let [r, g, b, a] = theme.scheme().surface.to_linear_f32_rgba();
    if theme.style_filter().solid {
        return [r, g, b, a];
    }
    [r, g, b, a * cover(material)]
}

impl WinitApp {
    /// Fills the app's windows with a material of the system instead of the
    /// theme's background color: a tint of the wallpaper, or a blur of what is
    /// behind. The theme's background still covers part of it, so text keeps
    /// its contrast. Off by default, with no cost then.
    ///
    /// Offered on Windows 11 22H2 and later and on macOS; elsewhere, with
    /// reduced transparency or high contrast, windows stay solid. Set it
    /// before the window is created. Menus and other popup windows keep their
    /// own surface.
    pub fn with_window_material(mut self, material: WindowMaterial) -> Self {
        self.window_material = material;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_material_lets_the_desktop_through() {
        let mut theme = ThemeManager::default();
        assert_eq!(background(WindowMaterial::Solid, &theme)[3], 1.0);
        for material in [
            WindowMaterial::Wallpaper,
            WindowMaterial::WallpaperStrong,
            WindowMaterial::Blurred,
        ] {
            let alpha = background(material, &theme)[3];
            assert!((0.3..0.9).contains(&alpha), "{material:?}: {alpha}");
        }
        theme.set_reduced_transparency(true);
        assert_eq!(background(WindowMaterial::Blurred, &theme)[3], 1.0);
    }

    #[test]
    fn a_window_without_material_is_created_as_always() {
        let solid = WindowBackdrop::attributes(WindowMaterial::Solid, Window::default_attributes());
        assert!(!solid.transparent);
        assert!(!WindowBackdrop::default().is_see_through());
    }
}
