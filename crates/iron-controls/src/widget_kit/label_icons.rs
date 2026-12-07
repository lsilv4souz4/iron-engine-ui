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
    ///
    /// Each icon is an SVG path (`Md3IconPaths::*`) or a Material Symbol
    /// name (`"arrow_drop_down"`), by the one rule of
    /// [`resolve_icon`](super::icon_lookup::resolve_icon): a name was taken
    /// as path data and drew nothing (IMM-V3).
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
        let gap = LABEL_ICON_SLOT_DP - LABEL_ICON_DP as f32;
        let slots = [
            (self.leading, start_x),
            (
                self.trailing,
                start_x + self.leading_space() + text_width + gap,
            ),
        ];
        for (icon, x) in slots {
            let Some(icon) = icon else { continue };
            let source = super::icon_lookup::resolve_icon("button", icon, "the icon is not drawn");
            out.extend(source.command(x, y, LABEL_ICON_DP, color, clip));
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
        use md3_icons::Md3IconPaths;
        let icons = LabelIcons {
            leading: Some(Md3IconPaths::SEARCH),
            trailing: Some(Md3IconPaths::ADD),
        };
        let rect = LayoutRect::new(0.0, 0.0, 200.0, 40.0);
        let mut out = Vec::new();
        icons.paint(20.0, 60.0, rect, [1.0; 4], rect.to_array(), &mut out);
        let xs: Vec<f32> = out.iter().map(|c| c.x).collect();
        // Leading at the start; trailing after the label and the 8 dp gap.
        assert_eq!(xs, vec![20.0, 20.0 + 26.0 + 60.0 + 8.0]);
        assert_eq!(
            out.first().and_then(|c| c.icon_path),
            Some(Md3IconPaths::SEARCH)
        );
        assert_eq!(
            out.get(1).and_then(|c| c.icon_path),
            Some(Md3IconPaths::ADD)
        );
    }

    /// A string that is neither path data nor a symbol name draws nothing:
    /// it is never handed to the atlas as path data.
    #[test]
    fn unknown_icon_draws_nothing() {
        let icons = LabelIcons {
            leading: Some("label_icons_no_such_icon"),
            trailing: None,
        };
        let rect = LayoutRect::new(0.0, 0.0, 200.0, 40.0);
        let mut out = Vec::new();
        icons.paint(20.0, 60.0, rect, [1.0; 4], rect.to_array(), &mut out);
        assert!(out.is_empty());
    }
}

#[cfg(test)]
mod style_tests {
    use super::*;
    use md3_icons::MaterialSymbolStyle;

    /// IMM-V3: an app that ships only a Rounded font gets its symbol names
    /// drawn in Rounded (they were asked for in Outlined and showed nothing).
    /// This test binary embeds no symbol font: the Rounded one is
    /// registered as an app registers its subset.
    #[test]
    fn names_draw_in_the_style_the_app_ships() {
        let _ = MaterialSymbolStyle::Rounded.register_font(include_bytes!(
            "../../../md3-icons-rounded/assets/Rounded.ttf"
        ));
        if MaterialSymbolStyle::Outlined.is_available() {
            return; // a build with the Outlined feature keeps Outlined
        }
        let icons = LabelIcons {
            leading: Some("dashboard"),
            trailing: Some("arrow_drop_down"),
        };
        let rect = LayoutRect::new(0.0, 0.0, 200.0, 40.0);
        let mut out = Vec::new();
        icons.paint(16.0, 60.0, rect, [1.0; 4], rect.to_array(), &mut out);
        let cp = |n| md3_icons::find_symbol(n).map(|s| s.codepoint);
        let drawn: Vec<_> = out.iter().filter_map(|c| c.material_symbol).collect();
        assert_eq!(
            drawn,
            vec![
                (
                    cp("dashboard").unwrap_or_default(),
                    MaterialSymbolStyle::Rounded
                ),
                (
                    cp("arrow_drop_down").unwrap_or_default(),
                    MaterialSymbolStyle::Rounded
                ),
            ]
        );
    }
}
