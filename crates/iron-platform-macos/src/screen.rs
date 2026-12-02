//! Conversion between AppKit points (origin at the bottom left of the main
//! screen) and physical pixels with the origin at the top, the space winit uses
//! for window positions and the host uses for the pointer.

/// A screen: frame in points (origin at the bottom) and scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Screen {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) scale: f64,
}

impl Screen {
    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

fn usable(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Scale of the screen that contains the point (in points); the main one's if none.
fn scale_at(screens: &[Screen], x: f64, y: f64) -> f64 {
    screens
        .iter()
        .find(|s| s.contains(x, y))
        .or_else(|| screens.first())
        .map_or(1.0, |s| usable(s.scale))
}

/// AppKit point -> physical pixels with the origin at the top of the main screen.
pub(crate) fn to_physical(screens: &[Screen], x: f64, y: f64) -> Option<[i32; 2]> {
    let primary = screens.first()?;
    let scale = scale_at(screens, x, y);
    let px = (x * scale).round();
    let py = ((primary.height - y) * scale).round();
    (px.is_finite() && py.is_finite() && px.abs() < 1e9 && py.abs() < 1e9)
        .then_some([px as i32, py as i32])
}

/// Inverse of [`to_physical`]: finds the screen whose physical rectangle contains the
/// point and converts with its scale.
pub(crate) fn to_points(screens: &[Screen], point: [i32; 2]) -> Option<(f64, f64)> {
    let primary = screens.first()?;
    let (px, py) = (f64::from(point[0]), f64::from(point[1]));
    let candidate = |s: &Screen| {
        let scale = usable(s.scale);
        (px / scale, primary.height - py / scale)
    };
    let hit = screens.iter().find(|s| {
        let (x, y) = candidate(s);
        s.contains(x, y)
    });
    Some(candidate(hit.unwrap_or(primary)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retina_primary() -> Screen {
        Screen {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 832.0,
            scale: 2.0,
        }
    }

    #[test]
    fn primary_screen_flips_y_and_scales() {
        let screens = [retina_primary()];
        // The top-left corner in points (y = height) is pixel (0, 0).
        assert_eq!(to_physical(&screens, 0.0, 832.0), Some([0, 0]));
        assert_eq!(to_physical(&screens, 100.0, 732.0), Some([200, 200]));
        assert_eq!(to_points(&screens, [200, 200]), Some((100.0, 732.0)));
    }

    #[test]
    fn a_1x_screen_to_the_right_uses_its_own_scale() {
        let screens = [
            retina_primary(),
            Screen {
                x: 1280.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
                scale: 1.0,
            },
        ];
        assert_eq!(to_physical(&screens, 1300.0, 832.0), Some([1300, 0]));
        assert_eq!(to_points(&screens, [1300, 0]), Some((1300.0, 832.0)));
    }

    #[test]
    fn no_screen_means_no_answer_and_bad_scale_falls_back() {
        assert_eq!(to_physical(&[], 1.0, 1.0), None);
        let odd = [Screen {
            scale: f64::NAN,
            ..retina_primary()
        }];
        assert_eq!(to_physical(&odd, 10.0, 832.0), Some([10, 0]));
    }
}
