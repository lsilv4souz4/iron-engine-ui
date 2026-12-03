//! the icons at the start and at the end of a label, shared by the
//! button-like widgets (`Md3Button`, `Md3ToggleButton`, and through the
//! button, `Md3MenuButton`), so their room and their drawing are the same.

use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::layout::engine::LayoutRect;

/// Side of the icons, in dp.
pub const LABEL_ICON_DP: u32 = 18;
/// Room one icon takes beside the label: the icon and an 8 dp gap.
pub const LABEL_ICON_SLOT_DP: f32 = 26.0;

/// The icons around a label: one before it, one after it, both optional.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct LabelIcons {
    /// Icon before the label.
    pub leading: Option<&'static str>,
    /// Icon after the label.
    pub trailing: Option<&'static str>,
}

impl LabelIcons {
    /// Whether there is an icon on either side.
    pub fn any(self) -> bool {
        self.leading.is_some() || self.trailing.is_some()
    }

    /// Room of the leading icon and its gap (0 without one).
    pub fn leading_space(self) -> f32 {
        if self.leading.is_some() {
            LABEL_ICON_SLOT_DP
        } else {
            0.0
        }
    }

    /// Room of the trailing icon and its gap (0 without one).
    pub fn trailing_space(self) -> f32 {
        if self.trailing.is_some() {
            LABEL_ICON_SLOT_DP
        } else {
            0.0
        }
    }

    /// Room both icons take beside the label.
    pub fn space(self) -> f32 {
        self.leading_space() + self.trailing_space()
    }

    /// Side padding of the content: 16 dp with an icon, 24 dp with the label alone.
    pub fn padding(self) -> f32 {
        if self.any() {
            16.0
        } else {
            24.0
        }
    }

    /// Draws the icons around a label `text_width` wide whose content (the
    /// leading icon, or the label without one) starts at `start_x`, centred
    /// on the height of `rect`. The label itself is drawn by the caller at
    /// `start_x + self.leading_space()`.
    pub fn paint(
        self,
        start_x: f32,
        text_width: f32,
        rect: LayoutRect,
        color: [f32; 4],
        clip: [f32; 4],
        out: &mut Vec<TextDrawCommand>,
    ) {
        let y = rect.y + (rect.height - LABEL_ICON_DP as f32) * 0.5;
        if let Some(icon) = self.leading {
            out.push(TextDrawCommand::icon(
                icon,
                start_x,
                y,
                LABEL_ICON_DP,
                color,
                clip,
            ));
        }
        if let Some(icon) = self.trailing {
            let gap = LABEL_ICON_SLOT_DP - LABEL_ICON_DP as f32;
            out.push(TextDrawCommand::icon(
                icon,
                start_x + self.leading_space() + text_width + gap,
                y,
                LABEL_ICON_DP,
                color,
                clip,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rooms_and_padding() {
        let none = LabelIcons::default();
        assert!(!none.any());
        assert_eq!((none.space(), none.padding()), (0.0, 24.0));
        let both = LabelIcons {
            leading: Some("a"),
            trailing: Some("b"),
        };
        assert_eq!((both.leading_space(), both.trailing_space()), (26.0, 26.0));
        assert_eq!((both.space(), both.padding()), (52.0, 16.0));
    }

    #[test]
    fn paints_each_icon_on_its_side() {
        let icons = LabelIcons {
            leading: Some("a"),
            trailing: Some("b"),
        };
        let rect = LayoutRect::new(0.0, 0.0, 200.0, 40.0);
        let mut out = Vec::new();
        icons.paint(20.0, 60.0, rect, [1.0; 4], rect.to_array(), &mut out);
        let xs: Vec<f32> = out.iter().map(|c| c.x).collect();
        // Leading at the start; trailing after the label and the 8 dp gap.
        assert_eq!(xs, vec![20.0, 20.0 + 26.0 + 60.0 + 8.0]);
        assert_eq!(out.first().and_then(|c| c.icon_path), Some("a"));
        assert_eq!(out.get(1).and_then(|c| c.icon_path), Some("b"));
    }
}
