//! # Anchored positioning
//!
//! A single rule for everything that opens attached to a trigger: menu, submenu, tooltip,
//! combobox and popover. [`Anchored::resolve`] takes the anchor rectangle, the
//! desired popup size and the viewport (the area where it may appear) and
//! returns a [`Placement`]: the final rectangle, the side used and whether it
//! was flipped.
//!
//! Rules, in this order:
//!
//! 1. the size is clamped to the viewport (width and, on the side axis, the
//!    preset's `max_height` or the viewport height);
//!    `size_to_anchor` widens the popup to the anchor's width;
//! 2. the popup sits on the requested side, `offset` dp from the anchor, aligned on the
//!    cross axis by `align` (start, center or end; in RTL start and end swap);
//! 3. with `flip`, if it does not fit on the requested side, it goes to the opposite side;
//! 4. the cross axis always stays inside the viewport; with `clamp`, the side
//!    axis does too.
//!
//! The popup keeps [`Anchored::VIEWPORT_MARGIN`] (8 dp) from every viewport
//! edge: the rules above use the viewport inset by it.
//!
//! A viewport with no area on an axis is treated as unknown: nothing is
//! flipped or clamped on it (a popup measured before the first frame).
//!
//! Pure: does not allocate, does not read the clock, no platform `cfg`.

use crate::layout::engine::LayoutRect;

/// Side of the anchor on which the popup opens. `Start`/`End` follow the text
/// direction: in LTR `End` is the right; in RTL, the left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnchorSide {
    /// Above the anchor.
    Top,
    /// Below the anchor.
    Bottom,
    /// Logical start: left in LTR and right in RTL.
    Start,
    /// Logical end: right in LTR and left in RTL.
    End,
}

/// Resolved physical side (after RTL and a flip).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhysicalSide {
    /// Physical top side.
    Top,
    /// Physical bottom side.
    Bottom,
    /// Physical left side.
    Left,
    /// Physical right side.
    Right,
}

impl PhysicalSide {
    /// Returns the opposite side.
    pub fn opposite(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    fn vertical(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

/// Alignment on the cross axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnchorAlign {
    /// Aligned to the start of the anchor.
    Start,
    /// Centered relative to the anchor.
    Center,
    /// Aligned to the end of the anchor.
    End,
}

/// Positioning rule for an anchored popup.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchored {
    /// Preferred side relative to the anchor.
    pub side: AnchorSide,
    /// Alignment along the chosen side.
    pub align: AnchorAlign,
    /// Distance between anchor and popup, in dp.
    pub offset: f32,
    /// Goes to the opposite side when it does not fit on the requested side.
    pub flip: bool,
    /// Also keeps the side axis inside the viewport (the cross axis always stays).
    pub clamp: bool,
    /// The popup is at least as wide as the anchor (combobox).
    pub size_to_anchor: bool,
    /// Height limit in dp; `None` uses the viewport height.
    pub max_height: Option<f32>,
}

/// Result of [`Anchored::resolve`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Final rectangle of the positioned element.
    pub rect: LayoutRect,
    /// Physical side where the element was positioned.
    pub side: PhysicalSide,
    /// Whether the preferred side was flipped to fit on screen.
    pub flipped: bool,
    /// Maximum height the popup may use (larger content scrolls).
    pub max_height: f32,
}

impl Anchored {
    /// Menu from a button or context menu: below, start aligned, 4 dp, flips
    /// and stays entirely inside the viewport (this is the rule of `Md3ContextMenu::place_in`).
    pub const MENU: Anchored = Anchored {
        side: AnchorSide::Bottom,
        align: AnchorAlign::Start,
        offset: 4.0,
        flip: true,
        clamp: true,
        size_to_anchor: false,
        max_height: None,
    };
    /// Tooltip: above and centered, 4 dp, drops below when it does not fit above; only the horizontal
    /// axis is clamped (rule of `Md3TooltipBox`).
    pub const TOOLTIP: Anchored = Anchored {
        side: AnchorSide::Top,
        align: AnchorAlign::Center,
        offset: 4.0,
        flip: true,
        clamp: false,
        size_to_anchor: false,
        max_height: None,
    };
    /// Combobox list: below, at least as wide as the field.
    pub const COMBOBOX: Anchored = Anchored {
        side: AnchorSide::Bottom,
        align: AnchorAlign::Start,
        offset: 4.0,
        flip: true,
        clamp: true,
        size_to_anchor: true,
        max_height: None,
    };
    /// Submenu: beside (end of) the item, top aligned, flush; flips to the
    /// start when it does not fit.
    pub const SUBMENU: Anchored = Anchored {
        side: AnchorSide::End,
        align: AnchorAlign::Start,
        offset: 0.0,
        flip: true,
        clamp: true,
        size_to_anchor: false,
        max_height: None,
    };

    /// Sets the distance between the anchor and the element.
    pub const fn with_offset(mut self, offset: f32) -> Self {
        self.offset = offset;
        self
    }

    /// Sets the preferred side.
    pub const fn with_side(mut self, side: AnchorSide) -> Self {
        self.side = side;
        self
    }

    /// Sets the alignment.
    pub const fn with_align(mut self, align: AnchorAlign) -> Self {
        self.align = align;
        self
    }

    /// Sets the maximum height, if any.
    pub const fn with_max_height(mut self, max_height: Option<f32>) -> Self {
        self.max_height = max_height;
        self
    }

    fn physical(self, rtl: bool) -> PhysicalSide {
        match (self.side, rtl) {
            (AnchorSide::Top, _) => PhysicalSide::Top,
            (AnchorSide::Bottom, _) => PhysicalSide::Bottom,
            (AnchorSide::Start, false) | (AnchorSide::End, true) => PhysicalSide::Left,
            (AnchorSide::End, false) | (AnchorSide::Start, true) => PhysicalSide::Right,
        }
    }

    /// Main-axis position of a popup of extent `size` on `side`.
    fn main_position(self, side: PhysicalSide, anchor: LayoutRect, size: f32) -> f32 {
        match side {
            PhysicalSide::Bottom => anchor.y + anchor.height + self.offset,
            PhysicalSide::Top => anchor.y - size - self.offset,
            PhysicalSide::Right => anchor.x + anchor.width + self.offset,
            PhysicalSide::Left => anchor.x - size - self.offset,
        }
    }

    /// Whether a popup at `pos` on `side` stays inside `viewport` on the far edge.
    fn fits(side: PhysicalSide, pos: f32, size: f32, viewport: LayoutRect) -> bool {
        match side {
            PhysicalSide::Bottom => pos + size <= viewport.y + viewport.height,
            PhysicalSide::Top => pos >= viewport.y,
            PhysicalSide::Right => pos + size <= viewport.x + viewport.width,
            PhysicalSide::Left => pos >= viewport.x,
        }
    }

    /// Distance, in dp, every anchored popup keeps from the viewport edges.
    pub const VIEWPORT_MARGIN: f32 = 8.0;

    /// The part of `viewport` a popup may use: [`Self::VIEWPORT_MARGIN`] in
    /// from each edge. An axis without area stays unknown, and one too small
    /// for both margins is used whole.
    pub fn usable_viewport(viewport: LayoutRect) -> LayoutRect {
        let m = Self::VIEWPORT_MARGIN;
        let inset = |start: f32, extent: f32| {
            if extent > 2.0 * m {
                (start + m, extent - 2.0 * m)
            } else {
                (start, extent)
            }
        };
        let (x, width) = inset(viewport.x, viewport.width);
        let (y, height) = inset(viewport.y, viewport.height);
        LayoutRect::new(x, y, width, height)
    }

    /// Resolves the popup rectangle. `desired` is (width, height) in dp.
    /// The popup stays inside [`Self::usable_viewport`] of `viewport`.
    pub fn resolve(
        &self,
        anchor: LayoutRect,
        desired: (f32, f32),
        viewport: LayoutRect,
        rtl: bool,
    ) -> Placement {
        let viewport = Self::usable_viewport(viewport);
        let finite = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
        // An axis without area is unknown: it limits nothing.
        let view_height = if viewport.height > 0.0 {
            viewport.height
        } else {
            f32::INFINITY
        };
        let max_height = self
            .max_height
            .map_or(view_height, |m| finite(m).min(view_height));
        let mut width = finite(desired.0);
        if self.size_to_anchor {
            width = width.max(finite(anchor.width));
        }
        if viewport.width > 0.0 {
            width = width.min(viewport.width);
        }
        let height = finite(desired.1).min(max_height);

        let preferred = self.physical(rtl);
        let vertical = preferred.vertical();
        let (main_size, main_extent) = if vertical {
            (height, viewport.height)
        } else {
            (width, viewport.width)
        };
        let mut side = preferred;
        let mut main = self.main_position(side, anchor, main_size);
        let mut flipped = false;
        if self.flip && main_extent > 0.0 && !Self::fits(side, main, main_size, viewport) {
            side = side.opposite();
            main = self.main_position(side, anchor, main_size);
            flipped = true;
        }

        // Cross axis: alignment, then always kept inside a known viewport.
        let (anchor_start, anchor_size, cross_size, view_start, view_size) = if vertical {
            (anchor.x, anchor.width, width, viewport.x, viewport.width)
        } else {
            (anchor.y, anchor.height, height, viewport.y, viewport.height)
        };
        // Horizontal cross axis honours RTL; a vertical one runs top to bottom.
        let align = match (self.align, rtl && vertical) {
            (AnchorAlign::Start, true) => AnchorAlign::End,
            (AnchorAlign::End, true) => AnchorAlign::Start,
            (align, _) => align,
        };
        let mut cross = match align {
            AnchorAlign::Start => anchor_start,
            AnchorAlign::Center => anchor_start + (anchor_size - cross_size) * 0.5,
            AnchorAlign::End => anchor_start + anchor_size - cross_size,
        };
        if view_size > 0.0 {
            cross = clamp_span(cross, cross_size, view_start, view_size);
        }
        if self.clamp && main_extent > 0.0 {
            let (start, extent) = if vertical {
                (viewport.y, viewport.height)
            } else {
                (viewport.x, viewport.width)
            };
            main = clamp_span(main, main_size, start, extent);
        }
        let rect = if vertical {
            LayoutRect::new(cross, main, width, height)
        } else {
            LayoutRect::new(main, cross, width, height)
        };
        Placement {
            rect,
            side,
            flipped,
            max_height,
        }
    }
}

/// `pos` limited so `[pos, pos + size]` stays in `[start, start + extent]`;
/// a span larger than the extent sticks to the start. Never panics (NaN-safe).
fn clamp_span(pos: f32, size: f32, start: f32, extent: f32) -> f32 {
    let hi = (start + extent - size).max(start);
    pos.min(hi).max(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: LayoutRect = LayoutRect::new(0.0, 0.0, 400.0, 300.0);

    #[test]
    fn menu_opens_below_and_flips_above_when_it_does_not_fit() {
        let p = Anchored::MENU.resolve(
            LayoutRect::new(10.0, 20.0, 80.0, 40.0),
            (120.0, 100.0),
            VIEW,
            false,
        );
        assert_eq!(p.rect, LayoutRect::new(10.0, 64.0, 120.0, 100.0));
        assert!(!p.flipped);
        let p = Anchored::MENU.resolve(
            LayoutRect::new(10.0, 240.0, 80.0, 40.0),
            (120.0, 100.0),
            VIEW,
            false,
        );
        assert_eq!(p.side, PhysicalSide::Top);
        assert_eq!(p.rect.y, 136.0);
    }

    #[test]
    fn every_popup_keeps_the_viewport_margin() {
        let m = Anchored::VIEWPORT_MARGIN;
        // A combobox at the bottom right, wider and taller than the room.
        let anchor = LayoutRect::new(330.0, 200.0, 70.0, 20.0);
        let p = Anchored::COMBOBOX.with_max_height(Some(500.0)).resolve(
            anchor,
            (100.0, 500.0),
            VIEW,
            false,
        );
        assert!(p.rect.x >= m && p.rect.y >= m, "{:?}", p.rect);
        assert!(p.rect.x + p.rect.width <= VIEW.width - m, "{:?}", p.rect);
        assert!(p.rect.y + p.rect.height <= VIEW.height - m, "{:?}", p.rect);
        assert_eq!(p.max_height, VIEW.height - 2.0 * m);
        // An axis too small for both margins is used whole; one without
        // area stays unknown.
        let tiny = LayoutRect::new(0.0, 0.0, 10.0, 0.0);
        assert_eq!(Anchored::usable_viewport(tiny), tiny);
    }

    #[test]
    fn cross_axis_is_kept_inside_and_rtl_mirrors_start_and_end() {
        let anchor = LayoutRect::new(350.0, 20.0, 40.0, 20.0);
        let p = Anchored::MENU.resolve(anchor, (120.0, 50.0), VIEW, false);
        assert_eq!(p.rect.x, 272.0, "kept 8 dp from the right edge");
        let p = Anchored::MENU.resolve(anchor, (120.0, 50.0), VIEW, true);
        assert_eq!(p.rect.x, 270.0, "RTL aligns the end edges");
        let item = LayoutRect::new(100.0, 50.0, 100.0, 30.0);
        let sub = Anchored::SUBMENU.resolve(item, (80.0, 60.0), VIEW, false);
        assert_eq!((sub.rect.x, sub.rect.y), (200.0, 50.0));
        let sub = Anchored::SUBMENU.resolve(item, (80.0, 60.0), VIEW, true);
        assert_eq!(sub.rect.x, 20.0);
        let edge = LayoutRect::new(300.0, 50.0, 100.0, 30.0);
        let sub = Anchored::SUBMENU.resolve(edge, (80.0, 60.0), VIEW, false);
        assert!(sub.flipped);
        assert_eq!(sub.rect.x, 220.0);
    }

    #[test]
    fn tooltip_centres_above_and_combobox_matches_the_anchor_width() {
        let p = Anchored::TOOLTIP.resolve(
            LayoutRect::new(100.0, 100.0, 40.0, 40.0),
            (60.0, 24.0),
            VIEW,
            false,
        );
        assert_eq!(p.rect, LayoutRect::new(90.0, 72.0, 60.0, 24.0));
        let p = Anchored::TOOLTIP.resolve(
            LayoutRect::new(100.0, 5.0, 40.0, 40.0),
            (60.0, 24.0),
            VIEW,
            false,
        );
        assert_eq!(p.rect.y, 49.0);
        let p = Anchored::COMBOBOX.resolve(
            LayoutRect::new(10.0, 10.0, 200.0, 56.0),
            (90.0, 400.0),
            VIEW,
            false,
        );
        assert_eq!(p.rect.width, 200.0);
        assert_eq!(
            p.rect.height, 284.0,
            "limited to the viewport, inside its margin"
        );
    }

    #[test]
    fn degenerate_inputs_never_panic() {
        let p = Anchored::MENU.resolve(
            LayoutRect::new(f32::NAN, 0.0, 10.0, 10.0),
            (f32::INFINITY, f32::NAN),
            LayoutRect::default(),
            false,
        );
        assert_eq!(p.rect.width, 0.0);
        assert_eq!(p.rect.height, 0.0);
    }
}
