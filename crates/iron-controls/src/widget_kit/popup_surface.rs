//! the look of the floating surfaces, set once by the app in the theme
//! ([`md3_design::PopupSurface`]) and applied here, so menus, popovers,
//! dialogs, the open list of a select and tooltips all follow it the same way.
//!
//! Each surface builds its Material primitive as before and hands it to
//! [`apply`]; without the option in the theme nothing changes.

use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::color::Argb;

/// Paints `surface` with the popup surface of the theme, when the app set
/// one: its background (the fade of the original fill is kept) and its
/// border. Returns whether the theme had one.
pub fn apply(theme: &ThemeManager, surface: &mut GpuPrimitiveInstance) -> bool {
    let Some(look) = theme.popup_surface() else {
        return false;
    };
    let fade = surface.bg_color[3];
    let mut background = look.background.to_linear_f32_rgba();
    background[3] *= fade;
    surface.bg_color = background;
    if let Some(border) = look.border {
        let mut color = border.to_linear_f32_rgba();
        color[3] *= fade;
        surface.border_color = color;
        surface.notch_data[2] = look.border_width;
    }
    true
}

/// The fill of a floating surface drawn as a path (the arrow of a popover):
/// the one of the theme's popup surface, or `default`.
pub fn background(theme: &ThemeManager, default: Argb) -> Argb {
    theme
        .popup_surface()
        .map_or(default, |look| look.background)
}

/// The colour of text written on an inverse surface (a plain tooltip). With a
/// popup surface the tooltip no longer sits on the inverse colour, so its
/// text is the regular `on_surface`.
pub fn text_on_inverse(theme: &ThemeManager, default: Argb) -> Argb {
    if theme.popup_surface().is_some() {
        theme.scheme().on_surface
    } else {
        default
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use md3_design::PopupSurface;

    fn surface() -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            bg_color: [0.2, 0.2, 0.2, 0.5],
            ..Default::default()
        }
    }

    #[test]
    fn nothing_changes_without_the_option() {
        let theme = ThemeManager::default();
        let mut p = surface();
        assert!(!apply(&theme, &mut p));
        assert_eq!(p.bg_color, surface().bg_color);
        assert_eq!(p.notch_data, surface().notch_data);
        let grey = Argb::from_rgb(40, 40, 40);
        assert_eq!(background(&theme, grey), grey);
        assert_eq!(text_on_inverse(&theme, grey), grey);
    }

    #[test]
    fn background_border_and_fade() {
        let graphite = Argb::from_rgb(30, 31, 34);
        let metal = Argb::from_rgb(90, 92, 98);
        let mut theme = ThemeManager::default();
        theme.set_popup_surface(Some(PopupSurface::new(graphite).with_border(metal, 1.5)));
        let mut p = surface();
        assert!(apply(&theme, &mut p));
        let mut expected = graphite.to_linear_f32_rgba();
        expected[3] *= 0.5;
        assert_eq!(p.bg_color, expected, "the fade of the surface is kept");
        assert_eq!(p.notch_data[2], 1.5);
        assert!(p.border_color[3] > 0.0);
        assert_eq!(background(&theme, Argb::from_rgb(1, 2, 3)), graphite);
        assert_eq!(
            text_on_inverse(&theme, Argb::from_rgb(1, 2, 3)),
            theme.scheme().on_surface
        );
    }

    #[test]
    fn without_a_border_the_border_of_the_surface_stays() {
        let mut theme = ThemeManager::default();
        theme.set_popup_surface(Some(PopupSurface::new(Argb::from_rgb(30, 31, 34))));
        let mut p = surface();
        p.border_color = [1.0, 0.0, 0.0, 1.0];
        p.notch_data[2] = 2.0;
        apply(&theme, &mut p);
        assert_eq!(p.border_color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(p.notch_data[2], 2.0);
    }
}
