//! How a panel over the page comes in and leaves.
use crate::animate::SharedElement;
use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::Affine2;

/// How much of its size a panel that appears in place starts with.
const START_SCALE: f32 = 0.94;
/// The least of its size it has over an element of the page.
const LEAST_SCALE: f32 = 0.2;

/// The entrance of a dialog or a sheet; it leaves the same way. Under reduced
/// motion the last two only fade.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub enum PanelEntrance {
    /// The one of the component: a sheet slides from its edge and a dialog
    /// fades.
    #[default]
    Own,
    /// It fades in where it stays, growing a little.
    InPlace,
    /// It comes out of an element of the page, a button or a card, with a
    /// cross fade between the two. Give the same handle to the
    /// [`Md3Animated`](crate::animate::Md3Animated) around the element. While
    /// it is not on the screen this is [`InPlace`](Self::InPlace).
    From(SharedElement),
}

impl PanelEntrance {
    /// The component moves the panel itself.
    pub fn is_own(&self) -> bool {
        matches!(self, Self::Own)
    }

    /// Where the panel is and how opaque, `progress` (0 to 1) into its
    /// entrance. `panel` is its final place.
    pub fn pose(&self, panel: LayoutRect, progress: f32, reduced_motion: bool) -> (Affine2, f32) {
        let t = progress.clamp(0.0, 1.0);
        if reduced_motion || self.is_own() || t >= 1.0 || panel.width < 1.0 || panel.height < 1.0 {
            return (Affine2::IDENTITY, t);
        }
        let (x, y) = (panel.x + panel.width / 2.0, panel.y + panel.height / 2.0);
        let element = match self {
            Self::From(element) => element.place().filter(|place| !place.is_empty()),
            _ => None,
        };
        let Some(place) = element else {
            let scale = START_SCALE + (1.0 - START_SCALE) * t;
            return (Affine2::scale(scale, scale).around(x, y), t);
        };
        // Its whole width or height over the element, whichever is larger.
        let start = (place.width / panel.width)
            .max(place.height / panel.height)
            .clamp(LEAST_SCALE, 1.0);
        let scale = start + (1.0 - start) * t;
        let (dx, dy) = (
            place.x + place.width / 2.0 - x,
            place.y + place.height / 2.0 - y,
        );
        let matrix = Affine2::scale(scale, scale)
            .around(x, y)
            .then(Affine2::translation(dx * (1.0 - t), dy * (1.0 - t)));
        // Opaque half way there, so the page does not show through it.
        (matrix, (t * 2.0).min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: LayoutRect = LayoutRect::new(100.0, 100.0, 200.0, 100.0);

    #[test]
    fn in_place_it_grows_around_its_center() {
        let entrance = PanelEntrance::InPlace;
        let (matrix, opacity) = entrance.pose(PANEL, 0.5, false);
        assert_eq!(opacity, 0.5);
        let half = matrix.bounds(PANEL);
        assert!((half.width - 194.0).abs() < 0.01 && (half.x - 103.0).abs() < 0.01);
        assert_eq!(entrance.pose(PANEL, 1.0, false), (Affine2::IDENTITY, 1.0));
        assert_eq!(entrance.pose(PANEL, 0.5, true), (Affine2::IDENTITY, 0.5));
        // An element that was never on the screen.
        let lost = PanelEntrance::From(SharedElement::new());
        assert_eq!(lost.pose(PANEL, 0.5, false), (matrix, 0.5));
    }
}
