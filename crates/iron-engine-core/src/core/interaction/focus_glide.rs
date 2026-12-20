//! The focus ring on its way: it closes in on the first component that takes
//! keyboard focus and slides from one to the next.
//!
//! The ring is on screen from the first frame, so the motion never hides
//! where the focus is, and it is over within [`LONGEST`] whatever the springs
//! of the theme.

use crate::layout::engine::LayoutRect;
use crate::scene::instance::GpuPrimitiveInstance;
use md3_design::motion::{SpringPreset, SpringSolver};

use super::*;

/// Longest passage of the ring, in seconds.
const LONGEST: f32 = 0.15;
/// How far outside its place a ring appears, in dp.
const APPEAR_OUTSET: f32 = 5.0;
/// How opaque a ring is on its first frame.
const APPEAR_ALPHA: f32 = 0.45;
/// A ring that moves this far inside the same widget changed items (the next
/// tab, the next day); less is the item itself moving.
const ITEM_JUMP: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    /// `[x, y, width, height]`.
    rect: [f32; 4],
    radii: [f32; 4],
    alpha: f32,
}

fn blend<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    let mut out = b;
    for (out, a) in out.iter_mut().zip(a) {
        *out = a + (*out - a) * t;
    }
    out
}

/// Where the ring is and where it came from.
#[derive(Debug, Clone)]
pub(super) struct FocusGlide {
    id: WidgetId,
    /// The place of the ring in its widget, to tell a change of item from a
    /// widget that moved.
    offset: [f32; 2],
    from: Pose,
    shown: Pose,
    progress: SpringSolver,
    elapsed: f32,
    moving: bool,
}

impl FocusGlide {
    /// The ring of `id`, whose box is `rect`, coming from `last`.
    fn next(
        last: Option<Self>,
        id: WidgetId,
        rect: LayoutRect,
        target: Pose,
        spring: (f32, f32),
    ) -> Self {
        let [x, y, width, height] = target.rect;
        let offset = [x - rect.x, y - rect.y];
        let from = match last {
            Some(mut last) if last.id == id && !last.changed_item(offset) => {
                last.offset = offset;
                last.place(target);
                return last;
            }
            Some(last) => last.shown,
            None => Pose {
                rect: [
                    x - APPEAR_OUTSET,
                    y - APPEAR_OUTSET,
                    width + 2.0 * APPEAR_OUTSET,
                    height + 2.0 * APPEAR_OUTSET,
                ],
                radii: target.radii.map(|r| r + APPEAR_OUTSET),
                alpha: APPEAR_ALPHA,
            },
        };
        let mut progress = SpringSolver::with_params(0.0, spring.0, spring.1);
        progress.set_target(1.0);
        Self {
            id,
            offset,
            from,
            shown: from,
            progress,
            elapsed: 0.0,
            moving: true,
        }
    }

    fn changed_item(&self, offset: [f32; 2]) -> bool {
        self.offset
            .iter()
            .zip(offset)
            .any(|(before, now)| (before - now).abs() > ITEM_JUMP)
    }

    fn place(&mut self, target: Pose) {
        self.shown = if self.moving {
            let t = self.progress.position;
            Pose {
                rect: blend(self.from.rect, target.rect, t),
                radii: blend(self.from.radii, target.radii, t).map(|r| r.max(0.0)),
                alpha: self.from.alpha + (target.alpha - self.from.alpha) * t.clamp(0.0, 1.0),
            }
        } else {
            target
        };
    }

    fn tick(&mut self, dt: f32) -> bool {
        if !self.moving {
            return false;
        }
        self.elapsed += dt.max(0.0);
        self.moving = self.progress.step(dt.max(0.0)) && self.elapsed < LONGEST;
        // The step that arrives still has to be painted.
        true
    }
}

impl InteractionManager {
    /// Whether the focus ring slides from one component to the next (a host
    /// that calls [`tick_focus_ring`](Self::tick_focus_ring) turns it on).
    /// Off, and under the theme's reduced motion, the ring is always in place.
    pub fn set_focus_ring_motion(&mut self, enabled: bool) {
        self.ring_motion = enabled;
        if !enabled {
            self.ring_glide.take();
        }
    }

    /// Moves a ring on its way by `dt` seconds; `true` when the window has to
    /// be painted again for it.
    pub fn tick_focus_ring(&mut self, dt: f32) -> bool {
        self.ring_glide
            .get_mut()
            .as_mut()
            .is_some_and(|glide| glide.tick(dt))
    }

    /// Puts the pieces of the ring just painted (`out`, whose place is final)
    /// where the ring is now. `last` is the ring of the frame before.
    pub(super) fn glide_ring(
        &self,
        last: Option<FocusGlide>,
        id: WidgetId,
        rect: LayoutRect,
        theme: &crate::core::theme::ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
        start: usize,
    ) {
        if !self.ring_motion || theme.reduced_motion() {
            return;
        }
        let Some(&whole) = out.get(start) else {
            return;
        };
        let target = Pose {
            rect: whole.bounds,
            radii: whole.corner_radii,
            alpha: 1.0,
        };
        let mut glide = FocusGlide::next(
            last,
            id,
            rect,
            target,
            theme.spring(SpringPreset::FastSpatial),
        );
        // A ring mostly hidden by a scroll edge or by something over it stays
        // in place: what cuts it belongs there, not along the way.
        let area = |[_, _, width, height]: [f32; 4]| width.max(0.0) * height.max(0.0);
        let seen: f32 = out
            .iter()
            .skip(start)
            .map(|piece| area(piece.clip_bounds))
            .sum();
        if seen < area(whole.bounds) * 0.5 {
            glide.moving = false;
        }
        glide.place(target);
        if glide.moving {
            out.truncate(start);
            let mut moved = whole;
            moved.bounds = glide.shown.rect;
            moved.clip_bounds = glide.shown.rect;
            moved.corner_radii = glide.shown.radii;
            moved.border_color[3] *= glide.shown.alpha;
            out.push(moved);
        }
        self.ring_glide.replace(Some(glide));
    }
}
