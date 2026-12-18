//! Decision 11: pointer position carried by the browser's own `wheel`,
//! `pointerdown`/`pointerup` and `click` events.
//!
//! winit 0.30 delivers `MouseWheel` and `MouseInput` without a position, so the
//! host uses the last `CursorMoved`. On the web that position can be stale (a
//! trackpad scroll right after the page loads, the page scrolled under a still
//! cursor, a touch with no movement). The page host records the DOM event's
//! coordinates here, synchronously, in a capture listener that runs before
//! winit's own; the next wheel or button event takes the hint and uses it.
//! A `CursorMoved` clears it, so a hint never overrides a newer move.
//! On the desktop nobody sets a hint and nothing changes.
use iron_engine_core::core::coords::LogicalPoint;
use std::cell::Cell;

iron_thread_store::thread_store! {
    static HINT: Cell<Option<LogicalPoint>> = const { Cell::new(None) };
}

/// Records the pointer position (logical pixels, main window) of a DOM event
/// that winit will deliver without one. Non-finite coordinates are ignored.
pub fn set_pointer_hint(position: LogicalPoint) {
    if position.x.is_finite() && position.y.is_finite() {
        HINT.with(|h| h.set(Some(position)));
    }
}

/// Forgets any recorded hint (a newer `CursorMoved` arrived).
pub(crate) fn clear_pointer_hint() {
    HINT.with(|h| h.set(None));
}

/// Takes the hint, if any; one hint serves one event.
pub(crate) fn take_pointer_hint() -> Option<LogicalPoint> {
    HINT.with(Cell::take)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_is_taken_once_and_cleared_by_moves() {
        clear_pointer_hint();
        assert_eq!(take_pointer_hint(), None);
        set_pointer_hint(LogicalPoint::new(10.0, 20.0));
        assert_eq!(take_pointer_hint(), Some(LogicalPoint::new(10.0, 20.0)));
        assert_eq!(take_pointer_hint(), None);
        set_pointer_hint(LogicalPoint::new(1.0, 2.0));
        clear_pointer_hint();
        assert_eq!(take_pointer_hint(), None);
        set_pointer_hint(LogicalPoint::new(f32::NAN, 2.0));
        assert_eq!(take_pointer_hint(), None);
    }
}
