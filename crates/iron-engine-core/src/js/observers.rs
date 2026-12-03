//! # Modern Web Observers: ResizeObserver and IntersectionObserver
//!
//! Connected directly to the layout node tree to monitor
//! changes in element dimensions and visibility in the viewport.

/// Notification emitted by the ResizeObserver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResizeObserverEntry {
    pub node_id: u64,
    pub width: f32,
    pub height: f32,
}

/// Registration and visibility computation by the IntersectionObserver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IntersectionObserverEntry {
    pub node_id: u64,
    pub is_intersecting: bool,
    pub intersection_ratio: f32, // 0.0..=1.0
}

impl IntersectionObserverEntry {
    /// Computes the intersection ratio between the element box and the parent scroll/viewport box.
    pub fn compute(
        node_id: u64,
        elem_top: f32,
        elem_bottom: f32,
        view_top: f32,
        view_bottom: f32,
    ) -> Self {
        let elem_height = (elem_bottom - elem_top).max(1e-5);
        let overlap_top = elem_top.max(view_top);
        let overlap_bottom = elem_bottom.min(view_bottom);
        let overlap = (overlap_bottom - overlap_top).max(0.0);

        let ratio = (overlap / elem_height).clamp(0.0, 1.0);
        Self {
            node_id,
            is_intersecting: ratio > 0.0,
            intersection_ratio: ratio,
        }
    }
}
