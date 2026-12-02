//! MD3 Carousel Keyline and Item Compression Engine (Multi-Browse & Hero)

#[derive(Debug, Clone, Copy, PartialEq)]
/// Position, width and radius of a carousel item.
pub struct CarouselItemKeyline {
    /// Horizontal position of the item in the carousel.
    pub position_x: f32,
    /// Width of the item after compression at the edges.
    pub width: f32,
    /// Corner radius, in dp.
    pub corner_radius: f32,
    /// Tells whether the item is in focus, that is, near the center.
    pub is_focal: bool,
}

#[derive(Debug, Clone, Copy, Default)]
/// Carousel keyline calculation engine.
pub struct CarouselEngine;

impl CarouselEngine {
    /// Computes the width and shape of each item based on the horizontal offset of the carousel
    pub fn calculate_keylines(
        viewport_width: f32,
        item_index: usize,
        scroll_offset: f32,
        base_item_width: f32,
        spacing: f32,
    ) -> CarouselItemKeyline {
        let nominal_x = item_index as f32 * (base_item_width + spacing) - scroll_offset;
        let center_x = nominal_x + base_item_width / 2.0;
        let viewport_center = viewport_width / 2.0;

        // Distance from the viewport center (0.0 = exactly at the center)
        let dist_from_center = (center_x - viewport_center).abs();
        // An empty viewport has no center to compress toward.
        let max_dist = (viewport_width / 2.0).max(f32::EPSILON);
        let factor = (1.0 - (dist_from_center / max_dist).clamp(0.0, 1.0)).powf(1.5);

        // Smooth compression at the edges (multi-browse squish). The edge width
        // never exceeds the focal width, even for items narrower than 48 dp.
        let min_width = (base_item_width * 0.4).max(48.0).min(base_item_width);
        let actual_width = min_width + (base_item_width - min_width) * factor;

        CarouselItemKeyline {
            position_x: nominal_x,
            width: actual_width,
            corner_radius: 28.0,
            is_focal: factor > 0.8,
        }
    }
}
