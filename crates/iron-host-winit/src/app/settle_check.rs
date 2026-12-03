//! The settled-frame check, for test drivers.
//!
//! A window at rest draws one frame for an event and then nothing: whatever
//! that frame got wrong stays on the screen. A test that steps several frames
//! after its input never sees it, because a later frame repairs the picture
//! (a table header one wheel notch behind its rows until the next
//! frame). With the check on, the host draws every such frame a second time,
//! from scratch (no paint cache, every widget visited), and compares what the
//! two frames draw. A difference while nothing animates means the first frame
//! was not the settled picture, and is kept as a `frame_not_settled` fault.
//! The first frame after rest that asks for one more (a discrete change) is
//! compared with that next frame instead, when it comes to rest: a picture
//! that is wrong for one frame is a flicker on the screen.
//!
//! Off by default and free when off. On, each frame of a window at rest costs
//! one more frame.

use super::*;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::scene::GpuPrimitiveInstance;

/// What a frame of the main window drew, to compare with its redraw.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct FrameSnapshot {
    instances: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    overlay_instances: Vec<GpuPrimitiveInstance>,
    overlay_text: Vec<TextDrawCommand>,
}

impl FrameSnapshot {
    /// The first thing `later` draws differently, in words; `None` when the
    /// two frames are the same.
    fn difference(&self, later: &Self) -> Option<String> {
        text_difference("text", &self.text, &later.text)
            .or_else(|| text_difference("overlay text", &self.overlay_text, &later.overlay_text))
            .or_else(|| shape_difference("shape", &self.instances, &later.instances))
            .or_else(|| {
                shape_difference(
                    "overlay shape",
                    &self.overlay_instances,
                    &later.overlay_instances,
                )
            })
    }
}

fn text_difference(
    what: &str,
    first: &[TextDrawCommand],
    redrawn: &[TextDrawCommand],
) -> Option<String> {
    let moved = first.iter().zip(redrawn).find(|(a, b)| a != b);
    if let Some((a, b)) = moved {
        return Some(format!(
            "{what} {:?} at ({:.1}, {:.1}) is {:?} at ({:.1}, {:.1}) when the frame is drawn again",
            a.text.as_ref(),
            a.x,
            a.baseline_y,
            b.text.as_ref(),
            b.x,
            b.baseline_y
        ));
    }
    (first.len() != redrawn.len()).then(|| {
        format!(
            "{} {what} commands, {} when the frame is drawn again",
            first.len(),
            redrawn.len()
        )
    })
}

fn shape_difference(
    what: &str,
    first: &[GpuPrimitiveInstance],
    redrawn: &[GpuPrimitiveInstance],
) -> Option<String> {
    let moved = first
        .iter()
        .zip(redrawn)
        .enumerate()
        .find(|(_, (a, b))| a != b);
    if let Some((index, (a, b))) = moved {
        return Some(format!(
            "{what} {index} at {:?} is at {:?} when the frame is drawn again",
            a.bounds, b.bounds
        ));
    }
    (first.len() != redrawn.len()).then(|| {
        format!(
            "{} {what}s, {} when the frame is drawn again",
            first.len(),
            redrawn.len()
        )
    })
}

/// What changes a picture from outside the frame: textures written by any
/// thread that some widget watches (a decoded image, a video frame). It is
/// not the marks counter: the marks of the frame under check itself are what
/// the check looks for.
fn external_changes() -> u64 {
    iron_engine_core::scene::texture::watched_texture_updates()
}

impl WinitApp {
    /// Turns the settled-frame check on or off (see the module): with it on,
    /// every frame the main window draws while nothing animates is drawn a
    /// second time from scratch, and a difference between the two is recorded
    /// as a `frame_not_settled` fault (`iron_engine_runtime::observe::faults`).
    pub fn set_settle_check(&mut self, on: bool) {
        self.settle_check_on = on;
        self.settle_check = None;
        self.settle_was_rest = !self.is_animating();
    }

    /// Whether the settled-frame check is on.
    pub fn settle_check(&self) -> bool {
        self.settle_check_on
    }

    fn frame_snapshot(&self) -> FrameSnapshot {
        FrameSnapshot {
            instances: self.instances.clone(),
            text: self.text_commands.clone(),
            overlay_instances: self.overlay_instances.clone(),
            overlay_text: self.overlay_text.clone(),
        }
    }

    /// An event reached the window (a key, a wheel, a hover change): what it
    /// changes shows on the next frame by right, so a frame waiting to be
    /// compared is forgotten.
    pub(super) fn settle_check_note_input(&mut self) {
        self.settle_check = None;
    }

    /// Before the tree is visited for a frame: a texture written since the
    /// frame under check (a decoded image, a video frame) makes the next frame
    /// differ by right, so that check is dropped and the next frame is checked
    /// instead. Events and jobs drop it through `settle_check_note_input`.
    pub(super) fn settle_check_before_step(&mut self) {
        if let Some((_, changes)) = &self.settle_check {
            if *changes != external_changes() {
                self.settle_check = None;
            }
        }
    }

    /// After a frame of the main window: arms the check (asks for the redraw
    /// from scratch, or waits for the frame the host owes anyway) or, on the
    /// frame after, compares.
    pub(super) fn settle_check_after_scene(&mut self) {
        if !self.settle_check_on {
            return;
        }
        // A frame the paint cache skipped drew nothing new (the
        // previous frame is still the picture), so there is nothing to check
        // and no redraw from scratch to ask for.
        let skipped = self.paint_cache.stats().frames_skipped;
        if std::mem::replace(&mut self.settle_skipped, skipped) != skipped {
            return;
        }
        // A press or drag in progress redraws by design.
        let pointer_idle = matches!(
            self.interaction_manager.pointer_state,
            iron_engine_core::core::interaction::PointerState::Idle
        );
        let animating = self.is_animating();
        let was_rest = std::mem::replace(&mut self.settle_was_rest, !animating);
        if !pointer_idle {
            self.settle_check = None;
            return;
        }
        let pending = self.settle_check.take();
        if animating {
            // The first frame after rest that asks for one more (a discrete
            // change reports one active tick): the host draws the next frame
            // by itself, and if that one is at rest the two must match. A
            // frame in the middle of an animation is not compared.
            if was_rest && pending.is_none() {
                self.settle_check = Some((self.frame_snapshot(), external_changes()));
            }
            return;
        }
        let now = self.frame_snapshot();
        match pending {
            None => {
                self.paint_cache.invalidate();
                // Before the snapshot is kept: asking for a visit drops a
                // pending check, as an event does.
                self.request_tick_all();
                self.settle_check = Some((now, external_changes()));
                self.redraw_invalidated = true;
                if let Some(window) = &self.window {
                    request_redraw(window.as_ref(), &self.diagnostics);
                }
            }
            Some((first, changes)) => {
                // An image decoded or a texture written on another thread
                // while this frame was made shows on it by right. So does a
                // result a widget adopts while it paints (a finished image
                // decode) whose wake is still in the queue: that wake asks
                // for the frame that shows it.
                if changes != external_changes() || self.main_handle().pending() > 0 {
                    return;
                }
                if let Some(difference) = first.difference(&now) {
                    iron_engine_runtime::observe::record_fault(
                        "frame_not_settled",
                        format!(
                            "a frame drawn for an event was not the settled picture: {difference}"
                        ),
                    );
                }
            }
        }
    }
}
