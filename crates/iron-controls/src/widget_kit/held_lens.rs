//! The handle of a control that turns into a clear lens while it is held.
//!
//! A profile asks for it with `HeldHandle::Lens`. The control draws its
//! handle as always; while the lens is up, `HeldLens::paint_handle` takes
//! that shape out of the picture, puts the lens in its place over what is
//! under it, and lays the handle over the lens as it fades.
use std::cell::Cell;

use iron_engine_core::core::animation::SpringTrack;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::paint::append_paint;
use iron_engine_core::scene::{MaterialStyle, PaintCommand};
use md3_design::color::ContrastLevel;
use md3_design::motion::SpringPreset;
use md3_design::{HeldHandle, MotionTokens};

/// How much wider and taller than the handle the lens is.
const GROWTH: [f32; 2] = [1.55, 1.3];
/// Height the lengths of the lens preset are for, dp.
const PRESET_HEIGHT: f32 = 32.0;
/// Largest stretch of the lens as it speeds up.
const STRETCH: f32 = 0.16;
/// Change of speed that gives most of the stretch, dp per second.
const STRETCH_SPEED: f32 = 450.0;
/// Time constants of the two speeds whose difference is the stretch, seconds.
const FAST: f32 = 0.03;
const SLOW: f32 = 0.12;

/// Lift, stretch and paint of a handle that turns into a lens.
#[derive(Debug, Clone, PartialEq)]
pub struct HeldLens {
    enabled: bool,
    reduced: bool,
    lift: SpringTrack,
    /// Where the handle was painted last, along the track.
    painted: Cell<Option<f32>>,
    seen: Option<f32>,
    fast: f32,
    slow: f32,
}

impl Default for HeldLens {
    fn default() -> Self {
        Self {
            enabled: false,
            reduced: false,
            lift: SpringTrack::new(0.0, SpringPreset::FastSpatial),
            painted: Cell::new(None),
            seen: None,
            fast: 0.0,
            slow: 0.0,
        }
    }
}

impl HeldLens {
    /// Takes the choice of the profile and the springs of the theme. Call it
    /// from `layout`.
    pub fn sync(&mut self, handle: HeldHandle, motion: &MotionTokens) {
        self.enabled = handle == HeldHandle::Lens;
        self.lift.set_motion(motion);
        if !self.enabled {
            self.rest();
        }
    }

    /// Whether the profile asks for the lens.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// With reduced motion the lens is there at once and never stretches.
    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
    }

    /// Advances it, `held` while the handle is. `true` while something still
    /// moves: the control repaints.
    pub fn tick(&mut self, dt: f32, held: bool) -> bool {
        if !self.enabled {
            return false;
        }
        let target = if held { 1.0 } else { 0.0 };
        if self.reduced {
            let changed = self.lift.value() != target;
            self.rest();
            self.lift.snap_to(target);
            return changed;
        }
        self.lift.set_target(target);
        let lifting = self.lift.is_active();
        self.lift.tick(dt);
        if !self.is_up() {
            self.rest();
            return lifting;
        }
        if dt > 0.0 {
            let at = self.painted.get();
            let speed = match (self.seen, at) {
                (Some(before), Some(now)) => (now - before) / dt,
                _ => 0.0,
            };
            self.seen = at;
            self.fast += (speed - self.fast) * (1.0 - (-dt / FAST).exp());
            self.slow += (speed - self.slow) * (1.0 - (-dt / SLOW).exp());
        }
        lifting || self.fast.abs().max(self.slow.abs()) > 4.0
    }

    /// Whether the lens shows: the control needs its paint in order.
    pub fn is_up(&self) -> bool {
        self.enabled && (self.lift.value() > 0.004 || self.lift.is_active())
    }

    fn rest(&mut self) {
        self.lift.snap_to(0.0);
        self.painted.set(None);
        self.seen = None;
        self.fast = 0.0;
        self.slow = 0.0;
    }

    /// How much longer (above zero) or shorter the lens is as it speeds up
    /// or slows down.
    fn stretch(&self) -> f32 {
        STRETCH * ((self.fast.abs() - self.slow.abs()) / STRETCH_SPEED).tanh()
    }

    fn lift_amount(&self, theme: &ThemeManager) -> f32 {
        if theme.reduced_transparency() || theme.contrast() == ContrastLevel::High {
            0.0
        } else {
            self.lift.value().clamp(0.0, 1.25)
        }
    }

    /// The box of the lens over the handle `handle`, or `None` while it is
    /// down or the theme asks for opaque surfaces. `along` is the axis the
    /// handle moves on: 0 is horizontal, 1 vertical.
    pub fn lens_rect(
        &self,
        handle: LayoutRect,
        along: usize,
        theme: &ThemeManager,
    ) -> Option<LayoutRect> {
        let lift = self.lift_amount(theme);
        if !self.is_up() || lift <= 0.0 {
            return None;
        }
        let stretch = 1.0 + self.stretch();
        let [long, short] = GROWTH.map(|g| 1.0 + (g - 1.0) * lift);
        let (w, h) = if along == 0 {
            (long * stretch, short / stretch)
        } else {
            (short / stretch, long * stretch)
        };
        let (w, h) = (handle.width * w, handle.height * h);
        Some(LayoutRect::new(
            handle.x + (handle.width - w) * 0.5,
            handle.y + (handle.height - h) * 0.5,
            w,
            h,
        ))
    }

    /// The lens over the handle `handle`.
    pub fn lens(
        &self,
        handle: LayoutRect,
        along: usize,
        clip: LayoutRect,
        theme: &ThemeManager,
    ) -> Option<PaintCommand> {
        self.painted.set(Some(if along == 0 {
            handle.x + handle.width * 0.5
        } else {
            handle.y + handle.height * 0.5
        }));
        let rect = self.lens_rect(handle, along, theme)?;
        let lift = self.lift_amount(theme).min(1.0);
        let side = rect.width.min(rect.height);
        let size = (side / PRESET_HEIGHT).clamp(0.25, 1.5);
        let mut style = MaterialStyle::lens(theme);
        style.corner_radius = side * 0.5;
        let glass = &mut style.glass;
        glass.lens *= size * lift;
        glass.lens_width *= size;
        glass.shadow.radius *= size;
        glass.shadow.offset_y *= size;
        for strength in [
            &mut glass.specular,
            &mut glass.edge_shade,
            &mut glass.volume,
            &mut glass.shadow.opacity,
        ] {
            *strength *= lift;
        }
        Some(PaintCommand::Material {
            rect,
            clip,
            style,
            union: None,
        })
    }

    /// Paints `primitives` and `text` with the lens in the place of the
    /// primitive `handle`, which fades over it.
    pub fn paint_handle(
        &self,
        handle: usize,
        along: usize,
        clip: LayoutRect,
        theme: &ThemeManager,
        (primitives, text): (&[GpuPrimitiveInstance], &[TextDrawCommand]),
        out: &mut Vec<PaintCommand>,
    ) {
        let parts = primitives
            .split_at_checked(handle)
            .and_then(|(under, rest)| Some((under, rest.split_first()?)));
        let Some((under, (knob, over))) = parts else {
            append_paint(out, primitives, text);
            return;
        };
        let [x, y, w, h] = knob.bounds;
        let bounds = LayoutRect::new(x, y, w, h);
        let Some(lens) = self.lens(bounds, along, clip, theme) else {
            append_paint(out, primitives, text);
            return;
        };
        append_paint(out, under, &[]);
        let mut knob = *knob;
        if let PaintCommand::Material { rect, .. } = &lens {
            knob.bounds = rect.to_array();
            knob.corner_radii = [rect.width.min(rect.height) * 0.5; 4];
        }
        out.push(lens);
        let left = (1.0 - 1.35 * self.lift_amount(theme)).max(0.0).powf(1.2);
        if left > 0.0 {
            for color in [
                &mut knob.bg_color,
                &mut knob.state_color,
                &mut knob.border_color,
                &mut knob.shadow_data,
                &mut knob.shadow_key,
            ] {
                color[3] *= left;
            }
            append_paint(out, &[knob], &[]);
        }
        append_paint(out, over, text);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const HANDLE: LayoutRect = LayoutRect::new(100.0, 20.0, 26.0, 26.0);
    const CLIP: LayoutRect = LayoutRect::new(0.0, 0.0, 400.0, 100.0);

    fn lens() -> HeldLens {
        let mut lens = HeldLens::default();
        lens.sync(HeldHandle::Lens, &MotionTokens::default());
        lens
    }

    fn settle(lens: &mut HeldLens, held: bool) -> usize {
        (0..600)
            .find(|_| !lens.tick(1.0 / 60.0, held))
            .expect("it settles")
    }

    fn paint(lens: &HeldLens, theme: &ThemeManager) -> Vec<PaintCommand> {
        let shape = |x: f32| GpuPrimitiveInstance {
            bounds: [x, 20.0, 26.0, 26.0],
            bg_color: [1.0; 4],
            ..Default::default()
        };
        let mut out = Vec::new();
        let all = [shape(0.0), shape(100.0), shape(200.0)];
        lens.paint_handle(1, 0, CLIP, theme, (&all, &[]), &mut out);
        out
    }

    #[test]
    fn it_lifts_while_held_and_comes_to_rest() {
        let mut lens = lens();
        assert!(!lens.tick(0.016, false) && !lens.is_up());
        settle(&mut lens, true);
        assert!(lens.is_up());
        let theme = ThemeManager::default();
        let rect = lens.lens_rect(HANDLE, 0, &theme).expect("lens");
        assert!(rect.width > HANDLE.width * 1.5 && rect.height > HANDLE.height * 1.25);
        settle(&mut lens, false);
        assert!(!lens.is_up() && lens.lens_rect(HANDLE, 0, &theme).is_none());
    }

    #[test]
    fn the_lens_takes_the_place_of_the_handle_only() {
        let theme = ThemeManager::default();
        let mut lens = lens();
        assert_eq!(paint(&lens, &theme).len(), 1);
        settle(&mut lens, true);
        let out = paint(&lens, &theme);
        assert_eq!(out.len(), 3, "under, lens, over");
        let PaintCommand::Material { style, .. } = &out[1] else {
            panic!("the lens is in the middle");
        };
        assert!(style.valid() && style.radius == 0.0);
    }

    #[test]
    fn an_opaque_theme_keeps_the_solid_handle() {
        let mut theme = ThemeManager::default();
        theme.set_reduced_transparency(true);
        let mut lens = lens();
        settle(&mut lens, true);
        assert!(paint(&lens, &theme)
            .iter()
            .all(|c| !matches!(c, PaintCommand::Material { .. })));
    }

    #[test]
    fn it_stretches_as_it_speeds_up_and_keeps_its_area() {
        let theme = ThemeManager::default();
        let mut lens = lens();
        settle(&mut lens, true);
        let still = lens.lens_rect(HANDLE, 0, &theme).expect("lens");
        let mut handle = HANDLE;
        for _ in 0..4 {
            handle.x += 14.0;
            lens.lens(handle, 0, CLIP, &theme);
            lens.tick(1.0 / 60.0, true);
        }
        let moving = lens.lens_rect(handle, 0, &theme).expect("lens");
        assert!(moving.width > still.width + 1.0, "{moving:?} {still:?}");
        let area = |r: LayoutRect| r.width * r.height;
        assert!((area(moving) / area(still) - 1.0).abs() < 0.01);
        settle(&mut lens, true);
    }

    #[test]
    fn reduced_motion_shows_it_at_once() {
        let mut lens = lens();
        lens.set_reduced_motion(true);
        assert!(lens.tick(0.016, true) && lens.is_up());
        assert!(!lens.tick(0.016, true));
        assert!(lens.tick(0.016, false) && !lens.is_up());
    }
}
