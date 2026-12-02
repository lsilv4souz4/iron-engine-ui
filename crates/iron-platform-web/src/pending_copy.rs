//! Expiring slot for text the app copied and the page has not yet written to
//! the system clipboard. Pure (the caller supplies the clock), so it is tested
//! on every target; the browser module owns the one global instance.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

/// How long a copy may wait for the browser's `copy`/`cut` event. The event
/// fires inside the same key press, so anything older is stale and must not be
/// delivered to a later, unrelated `copy` event.
pub(crate) const PENDING_COPY_TTL_MS: f64 = 500.0;

#[derive(Debug, Default)]
pub(crate) struct PendingCopy {
    slot: Option<(String, f64)>,
}

impl PendingCopy {
    pub(crate) const fn new() -> Self {
        Self { slot: None }
    }

    /// Remembers `text`, copied at `now_ms` (a monotonic clock in milliseconds).
    pub(crate) fn set(&mut self, text: &str, now_ms: f64) {
        self.slot = Some((text.to_owned(), now_ms));
    }

    /// The pending text if it is still fresh at `now_ms`. Always empties the
    /// slot, so a stale entry is dropped instead of lingering.
    pub(crate) fn take(&mut self, now_ms: f64) -> Option<String> {
        let (text, at) = self.slot.take()?;
        // A clock that went backwards counts as stale too.
        let age = now_ms - at;
        (0.0..=PENDING_COPY_TTL_MS).contains(&age).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_copy_is_delivered_once() {
        let mut pending = PendingCopy::new();
        pending.set("texto", 1000.0);
        assert_eq!(pending.take(1100.0).as_deref(), Some("texto"));
        assert_eq!(pending.take(1100.0), None);
    }

    #[test]
    fn stale_copy_is_never_delivered_to_a_later_event() {
        let mut pending = PendingCopy::new();
        pending.set("antigo", 1000.0);
        // A user-made Ctrl+C much later must not receive the old text.
        assert_eq!(pending.take(1000.0 + PENDING_COPY_TTL_MS + 1.0), None);
        assert_eq!(pending.take(1000.0), None, "the stale entry was dropped");
        // A clock that moved backwards is stale as well.
        pending.set("x", 5000.0);
        assert_eq!(pending.take(4000.0), None);
    }

    #[test]
    fn the_newest_copy_wins() {
        let mut pending = PendingCopy::new();
        pending.set("a", 0.0);
        pending.set("b", 10.0);
        assert_eq!(pending.take(20.0).as_deref(), Some("b"));
    }
}
