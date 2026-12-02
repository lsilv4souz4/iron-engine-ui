//! Clipping of occluded rectangles (MDI) used by the docking target.

use super::*;

/// Subtracts the occluder rectangle `occ` from the clip rectangle `r`, returning the remaining visible sub-regions.
pub(super) fn subtract_rect(r: LayoutRect, occ: LayoutRect) -> Vec<LayoutRect> {
    let inter = r.intersect(occ);
    if inter.is_empty() {
        return vec![r];
    }

    // If the occluder fully covers rectangle r, nothing is left
    if occ.x <= r.x
        && occ.y <= r.y
        && occ.x + occ.width >= r.x + r.width
        && occ.y + occ.height >= r.y + r.height
    {
        return Vec::new();
    }

    let mut result = Vec::new();

    // 1. Top slice (above the occluder)
    if occ.y > r.y {
        let top_h = occ.y - r.y;
        if top_h > 0.0 {
            result.push(LayoutRect::new(r.x, r.y, r.width, top_h));
        }
    }

    // 2. Bottom slice (below the occluder)
    let occ_bottom = occ.y + occ.height;
    let r_bottom = r.y + r.height;
    if occ_bottom < r_bottom {
        let bot_y = occ_bottom.max(r.y);
        let bot_h = r_bottom - bot_y;
        if bot_h > 0.0 {
            result.push(LayoutRect::new(r.x, bot_y, r.width, bot_h));
        }
    }

    // Height of the overlapping vertical region between r and occ
    let clamp_y_top = r.y.max(occ.y);
    let clamp_y_bot = r_bottom.min(occ_bottom);
    let mid_h = (clamp_y_bot - clamp_y_top).max(0.0);

    if mid_h > 0.0 {
        // 3. Left slice (to the left of the occluder)
        if occ.x > r.x {
            let left_w = occ.x - r.x;
            if left_w > 0.0 {
                result.push(LayoutRect::new(r.x, clamp_y_top, left_w, mid_h));
            }
        }

        // 4. Right slice (to the right of the occluder)
        let occ_right = occ.x + occ.width;
        let r_right = r.x + r.width;
        if occ_right < r_right {
            let right_x = occ_right.max(r.x);
            let right_w = r_right - right_x;
            if right_w > 0.0 {
                result.push(LayoutRect::new(right_x, clamp_y_top, right_w, mid_h));
            }
        }
    }

    result
}
