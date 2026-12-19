//! What a window already shows, to not draw the same frame again: a list row
//! that changed out of view, a spinner scrolled away, a value set to what it
//! was.
//!
//! Hashing a frame costs a few percent of making it, for nothing while
//! something moves in view. The frames looked at become rarer then, and all of
//! them are looked at again once two are equal.

/// Most frames in a row that are drawn without a look.
const LONGEST_REST: u32 = 15;

/// The frame on one window.
#[derive(Debug, Default)]
pub(crate) struct ShownFrame {
    /// Hash of the frame on screen, when it is known.
    digest: Option<u64>,
    /// Frames to draw without a look.
    rest: u32,
    /// Frames the next rest takes.
    next_rest: u32,
}

impl ShownFrame {
    /// Whether the window already shows the frame `digest` gives the hash of
    /// (`None` when it cannot be known from the hash). Otherwise returns what
    /// [`Self::drawn`] takes once it is on screen.
    pub(super) fn look(&mut self, digest: impl FnOnce() -> Option<u64>) -> Look {
        let shown = self.digest.take();
        if self.rest > 0 {
            self.rest -= 1;
            return Look::Draw(None);
        }
        let new = digest();
        if new.is_some() && new == shown {
            self.digest = shown;
            self.next_rest = 0;
            return Look::Same;
        }
        if shown.is_some() && new.is_some() {
            // This one is not worth keeping unless the next is looked at.
            self.next_rest = (self.next_rest * 2 + 1).min(LONGEST_REST);
            self.rest = self.next_rest;
        }
        Look::Draw(new)
    }

    /// The frame looked at is on screen.
    pub(super) fn drawn(&mut self, digest: Option<u64>) {
        self.digest = digest;
    }

    /// What is on screen is not known any more.
    pub(super) fn forget(&mut self) {
        self.digest = None;
    }
}

/// What [`ShownFrame::look`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    /// The window shows it already.
    Same,
    /// To be drawn; its hash, if it was looked at.
    Draw(Option<u64>),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shows `frames` one after the other; how many were looked at and drawn.
    fn show(shown: &mut ShownFrame, frames: impl Iterator<Item = u64>) -> (u32, u32) {
        let (mut looked, mut drawn) = (0, 0);
        for frame in frames {
            let look = shown.look(|| {
                looked += 1;
                Some(frame)
            });
            if let Look::Draw(digest) = look {
                drawn += 1;
                shown.drawn(digest);
            }
        }
        (looked, drawn)
    }

    #[test]
    fn the_same_frame_is_drawn_once() {
        let mut shown = ShownFrame::default();
        assert_eq!(show(&mut shown, [7; 50].into_iter()), (50, 1));
    }

    #[test]
    fn while_everything_moves_few_frames_are_looked_at() {
        let mut shown = ShownFrame::default();
        let (looked, drawn) = show(&mut shown, 0..1000);
        assert_eq!(drawn, 1000);
        assert!(looked < 140, "{looked} looks");
    }

    #[test]
    fn what_stops_moving_is_noticed_and_then_never_drawn() {
        let mut shown = ShownFrame::default();
        show(&mut shown, 0..1000);
        let (_, drawn) = show(&mut shown, [5000; 200].into_iter());
        assert!(drawn <= LONGEST_REST + 2, "{drawn} drawn");
        assert_eq!(show(&mut shown, [5000; 200].into_iter()).1, 0);
    }

    #[test]
    fn a_frame_that_is_not_known_is_always_drawn() {
        let mut shown = ShownFrame::default();
        show(&mut shown, [7; 2].into_iter());
        assert_eq!(shown.look(|| None), Look::Draw(None));
        shown.drawn(None);
        assert_eq!(shown.look(|| Some(7)), Look::Draw(Some(7)));
        shown.drawn(Some(7));
        shown.forget();
        assert_eq!(shown.look(|| Some(7)), Look::Draw(Some(7)));
    }
}
