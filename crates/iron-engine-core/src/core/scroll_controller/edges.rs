//! Content that blurs and fades as it scrolls under the edge of its view,
//! so a bar laid over it stays readable without a hard cut.
use super::ScrollController;
use crate::core::theme::ThemeManager;
use crate::layout::LayoutRect;
use crate::scene::material::{MaterialEdge, MaterialRamp, MaterialStyle};
use crate::scene::PaintCommand;
use md3_design::shape::CornerGeometry;

/// How the content ends at an edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollEdgeStyle {
    /// Blurs and fades little by little towards the edge.
    #[default]
    Soft,
    /// An even band, with a clear end: for dense content such as tables.
    Hard,
}

/// The edge effect of a scroll view: where it is and how deep it goes.
///
/// It only shows where content is hidden beyond the edge: nothing is drawn at
/// the start of the content, and it grows with the first scrolled pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollEdgeEffect {
    /// Look of the band.
    pub style: ScrollEdgeStyle,
    /// Depth of the band at the start (top, or left when the view only
    /// scrolls sideways), dp: the height of the bar over the content.
    pub start: f32,
    /// Depth of the band at the end, dp.
    pub end: f32,
}

impl Default for ScrollEdgeEffect {
    fn default() -> Self {
        Self::soft(48.0)
    }
}

/// Blur of the band at its edge, dp.
const EDGE_BLUR: f32 = 12.0;
/// Share of the surface color in the band at its edge.
const EDGE_TINT: f32 = 0.72;

impl ScrollEdgeEffect {
    /// A soft band of `depth` dp at both ends.
    pub fn soft(depth: f32) -> Self {
        Self {
            style: ScrollEdgeStyle::Soft,
            start: depth,
            end: depth,
        }
    }

    /// An even band of `depth` dp at both ends.
    pub fn hard(depth: f32) -> Self {
        Self {
            style: ScrollEdgeStyle::Hard,
            ..Self::soft(depth)
        }
    }

    /// Depth of the band at the start, dp; zero draws none.
    pub fn with_start(mut self, depth: f32) -> Self {
        self.start = depth;
        self
    }

    /// Depth of the band at the end, dp; zero draws none.
    pub fn with_end(mut self, depth: f32) -> Self {
        self.end = depth;
        self
    }

    /// The effect of an area: its `own`, or a soft band with the depth the
    /// theme asks for ([`CssContext::scroll_edges`](crate::css::values::CssContext::scroll_edges)).
    pub fn resolve(own: Option<Self>, theme_depth: f32) -> Option<Self> {
        own.or_else(|| (theme_depth > 0.0).then(|| Self::soft(theme_depth)))
    }

    /// Draws the bands over the content of `controller`, painted in `view`.
    /// Nothing with reduced transparency or high contrast, where bars are
    /// opaque and nothing shows through them.
    pub fn paint(
        self,
        controller: &ScrollController,
        view: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<PaintCommand>,
    ) {
        let opaque = theme.reduced_transparency()
            || theme.contrast() == md3_design::color::ContrastLevel::High;
        if opaque || view.intersect(clip).is_empty() {
            return;
        }
        let (x, y) = controller.offset();
        let (end_x, end_y) = controller.max_offset();
        let sides = if controller.vertical() {
            [
                (MaterialEdge::Top, self.start, y),
                (MaterialEdge::Bottom, self.end, end_y - y),
            ]
        } else {
            [
                (MaterialEdge::Left, self.start, x),
                (MaterialEdge::Right, self.end, end_x - x),
            ]
        };
        for (edge, depth, hidden) in sides {
            // Fully there once half the band is hidden behind the edge.
            let strength =
                (hidden / (depth * 0.5).max(1.0)).clamp(0.0, 1.0) * theme.glass_intensity();
            if !depth.is_finite() || depth <= 0.0 || strength.is_nan() || strength <= 0.0 {
                continue;
            }
            let (w, h) = (depth.min(view.width), depth.min(view.height));
            let LayoutRect {
                x,
                y,
                width,
                height,
            } = view;
            let rect = match edge {
                MaterialEdge::Top => LayoutRect::new(x, y, width, h),
                MaterialEdge::Bottom => LayoutRect::new(x, y + height - h, width, h),
                MaterialEdge::Left => LayoutRect::new(x, y, w, height),
                MaterialEdge::Right => LayoutRect::new(x + width - w, y, w, height),
            };
            let ramp = (self.style == ScrollEdgeStyle::Soft).then(|| MaterialRamp::from_edge(edge));
            out.push(band(rect, clip.intersect(view), ramp, strength, theme));
        }
    }
}

fn band(
    rect: LayoutRect,
    clip: LayoutRect,
    ramp: Option<MaterialRamp>,
    strength: f32,
    theme: &ThemeManager,
) -> PaintCommand {
    let [r, g, b, _] = theme.scheme().surface.to_linear_f32_rgba();
    PaintCommand::Material {
        rect,
        clip,
        style: MaterialStyle {
            radius: EDGE_BLUR * strength,
            corner_radius: 0.0,
            geometry: CornerGeometry::Circular,
            tint: [r, g, b, EDGE_TINT * strength],
            fallback: [r, g, b],
            ramp,
            ..MaterialStyle::default()
        },
        union: None,
    }
}

/// The bands under the bars the system draws over a `width` x `height` dp
/// window whose content goes to its edges. `insets` are those bars, in dp
/// `[top, right, bottom, left]`. The content under them blurs and fades, so
/// the clock and the icons stay readable. With reduced transparency or high
/// contrast the bands are plain surface color.
pub fn system_bar_bands(
    insets: [f32; 4],
    [width, height]: [f32; 2],
    theme: &ThemeManager,
) -> Vec<PaintCommand> {
    let [top, right, bottom, left] = insets;
    let window = LayoutRect::new(0.0, 0.0, width, height);
    let solid = theme.style_filter().solid;
    [
        (MaterialEdge::Top, LayoutRect::new(0.0, 0.0, width, top)),
        (
            MaterialEdge::Right,
            LayoutRect::new(width - right, 0.0, right, height),
        ),
        (
            MaterialEdge::Bottom,
            LayoutRect::new(0.0, height - bottom, width, bottom),
        ),
        (MaterialEdge::Left, LayoutRect::new(0.0, 0.0, left, height)),
    ]
    .into_iter()
    .filter(|(_, rect)| rect.width > 0.0 && rect.height > 0.0)
    .map(|(edge, rect)| {
        let mut band = band(
            rect,
            window,
            (!solid).then(|| MaterialRamp::from_edge(edge)),
            theme.glass_intensity().clamp(0.0, 1.0),
            theme,
        );
        if let (PaintCommand::Material { style, .. }, true) = (&mut band, solid) {
            style.reduced_transparency = true;
        }
        band
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_bars_get_a_band_each_and_a_plain_one_without_transparency() {
        let mut theme = ThemeManager::default();
        let insets = [24.0, 0.0, 48.0, 0.0];
        let rects = |theme: &ThemeManager| -> Vec<(LayoutRect, bool, bool)> {
            system_bar_bands(insets, [400.0, 800.0], theme)
                .iter()
                .filter_map(|c| match c {
                    PaintCommand::Material { rect, style, .. } => {
                        Some((*rect, style.ramp.is_some(), style.reduced_transparency))
                    }
                    _ => None,
                })
                .collect()
        };
        let top = LayoutRect::new(0.0, 0.0, 400.0, 24.0);
        let bottom = LayoutRect::new(0.0, 752.0, 400.0, 48.0);
        assert_eq!(rects(&theme), [(top, true, false), (bottom, true, false)]);
        theme.set_reduced_transparency(true);
        assert_eq!(rects(&theme), [(top, false, true), (bottom, false, true)]);
        assert!(system_bar_bands([0.0; 4], [400.0, 800.0], &theme).is_empty());
    }

    fn bands(offset: f32, effect: ScrollEdgeEffect) -> Vec<(LayoutRect, f32, bool)> {
        let mut scroll = ScrollController::new();
        scroll.set_extents((200.0, 300.0), (200.0, 1000.0));
        scroll.scroll_to(0.0, offset);
        let view = LayoutRect::new(10.0, 20.0, 200.0, 300.0);
        let mut out = Vec::new();
        effect.paint(&scroll, view, view, &ThemeManager::default(), &mut out);
        out.iter()
            .filter_map(|c| match c {
                PaintCommand::Material { rect, style, .. } => {
                    assert!(style.valid());
                    Some((*rect, style.radius, style.ramp.is_some()))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_an_edge_with_hidden_content_has_a_band() {
        let soft = ScrollEdgeEffect::soft(40.0);
        let bottom = (LayoutRect::new(10.0, 280.0, 200.0, 40.0), EDGE_BLUR, true);
        let top = (LayoutRect::new(10.0, 20.0, 200.0, 40.0), EDGE_BLUR, true);
        assert_eq!(bands(0.0, soft), [bottom]);
        assert_eq!(bands(300.0, soft), [top, bottom]);
        assert_eq!(bands(700.0, soft), [top]);
        // It grows with the first pixels instead of popping in.
        assert_eq!(bands(10.0, soft)[0].1, EDGE_BLUR * 0.5);
        assert_eq!(bands(300.0, soft.with_end(0.0)), [top]);
        assert!(bands(300.0, ScrollEdgeEffect::hard(40.0))
            .iter()
            .all(|b| !b.2));
    }
}
