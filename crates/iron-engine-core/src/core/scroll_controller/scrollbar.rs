//! The scrollbar's look ([`ScrollbarStyle`]), its painting
//! ([`paint_scrollbars`]) and its pointer behavior ([`ScrollbarInteraction`]:
//! hover, thumb drag, track paging, auto-hide).
//!
//! The default style draws exactly what scroll views drew before snap and overscroll support: a
//! 4 dp overlay thumb, 2 dp from the edge, in `outline` at alpha 150, always
//! visible while there is something to scroll.

use std::time::Duration;

use md3_design::color::Argb;

use super::{ScrollAxis, ScrollBehavior, ScrollController, SnapSource};
use crate::core::conductor::{current_main_handle, Clock, TaskHandle};
use crate::core::theme::ThemeManager;
use crate::layout::engine::LayoutRect;
use crate::scene::instance::GpuPrimitiveInstance;

/// How a scrollbar takes its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrollbarMode {
    /// Drawn over the content, which keeps the whole viewport (the default;
    /// macOS, iOS, Android and GTK overlay scrollbars).
    #[default]
    Overlay,
    /// A stable gutter of [`ScrollbarStyle::gutter`] dp is reserved beside
    /// the content and the track is drawn (Windows classic scrollbars, CSS
    /// `scrollbar-gutter: stable`).
    Classic,
    /// No scrollbar is drawn; the view still scrolls.
    Hidden,
}

/// Look of a scroll view's scrollbars. Colors left `None` follow the theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollbarStyle {
    /// Overlay, classic or hidden.
    pub mode: ScrollbarMode,
    /// Thumb thickness in dp.
    pub thickness: f32,
    /// Gap between the thumb and the viewport edge, in dp.
    pub margin: f32,
    /// Shortest thumb, in dp.
    pub min_length: f32,
    /// Corner radius of the thumb and the track, in dp.
    pub radius: f32,
    /// Thumb color; `None`: `outline` at alpha 150.
    pub thumb: Option<Argb>,
    /// Thumb color under the pointer; `None`: the thumb color.
    pub thumb_hover: Option<Argb>,
    /// Thumb color while dragged; `None`: the hover color.
    pub thumb_active: Option<Argb>,
    /// Track color; `None`: no track in overlay mode,
    /// `surface_container_highest` in classic mode.
    pub track: Option<Argb>,
    /// Hides the scrollbar this long after the last scroll or hover, with a
    /// short fade (instant with reduced motion); `None` (the default): always
    /// visible while there is something to scroll.
    pub auto_hide: Option<Duration>,
}

impl Default for ScrollbarStyle {
    fn default() -> Self {
        Self {
            mode: ScrollbarMode::Overlay,
            thickness: 4.0,
            margin: 2.0,
            min_length: super::SCROLL_THUMB_MIN_DP,
            radius: 2.0,
            thumb: None,
            thumb_hover: None,
            thumb_active: None,
            track: None,
            auto_hide: None,
        }
    }
}

/// Duration of the auto-hide fade.
pub const SCROLLBAR_FADE: Duration = Duration::from_millis(150);
/// Width of the zone that grabs a thin overlay thumb, in dp.
pub const THUMB_GRAB_DP: f32 = 12.0;

impl ScrollbarStyle {
    /// Space reserved beside the content on a scrolling axis: thickness plus
    /// both margins in [`ScrollbarMode::Classic`], 0 otherwise.
    pub fn gutter(&self) -> f32 {
        if self.mode == ScrollbarMode::Classic {
            finite(self.thickness) + 2.0 * finite(self.margin)
        } else {
            0.0
        }
    }
    fn draws_track(&self) -> bool {
        self.mode == ScrollbarMode::Classic || self.track.is_some()
    }
    /// Whether hovering a thumb changes how it looks (a hover color other
    /// than the thumb's). When not, a hover change needs no new frame.
    pub fn hover_shows(&self) -> bool {
        self.thumb_hover.is_some_and(|h| Some(h) != self.thumb)
    }
    /// (`x`, `y`) lies in a zone where a thumb of `track` could be under
    /// the pointer (the lanes, at least [`THUMB_GRAB_DP`] wide): a cheap test
    /// before the exact [`ScrollbarInteraction::hit`].
    pub fn near(&self, track: LayoutRect, x: f32, y: f32) -> bool {
        if self.mode == ScrollbarMode::Hidden || !track.contains_point(x, y) {
            return false;
        }
        let v = self.lane(ScrollAxis::Vertical, track);
        let h = self.lane(ScrollAxis::Horizontal, track);
        x >= track.x + track.width - v.width.max(THUMB_GRAB_DP)
            || y >= track.y + track.height - h.height.max(THUMB_GRAB_DP)
    }
    /// The strip along the edge of `track` where the scrollbar of `axis`
    /// lives (thumb plus margins).
    pub fn lane(&self, axis: ScrollAxis, track: LayoutRect) -> LayoutRect {
        let across = finite(self.thickness) + 2.0 * finite(self.margin);
        match axis {
            ScrollAxis::Vertical => LayoutRect::new(
                track.x + track.width - across,
                track.y,
                across,
                track.height,
            ),
            ScrollAxis::Horizontal => LayoutRect::new(
                track.x,
                track.y + track.height - across,
                track.width,
                across,
            ),
        }
    }
}

fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

/// Part of a scrollbar under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollbarPart {
    /// The thumb.
    Thumb,
    /// The track before the thumb.
    TrackBefore,
    /// The track after the thumb.
    TrackAfter,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ThumbDrag {
    axis: ScrollAxis,
    pointer: f32,
    /// The offset when the drag started, in `f64`.
    offset: f64,
}

/// Pointer state of a scroll view's scrollbars: hover, thumb drag, track
/// paging and the auto-hide fade.
#[derive(Debug)]
pub struct ScrollbarInteraction {
    hover: Option<ScrollAxis>,
    drag: Option<ThumbDrag>,
    /// The press that started a drag must not click what lies under it.
    suppress_click: bool,
    opacity: f32,
    shown_at: Duration,
    waited: f32,
    armed: bool,
    timer: Option<TaskHandle>,
}

impl Default for ScrollbarInteraction {
    fn default() -> Self {
        Self {
            hover: None,
            drag: None,
            suppress_click: false,
            opacity: 1.0,
            shown_at: Duration::ZERO,
            waited: 0.0,
            armed: false,
            timer: None,
        }
    }
}

/// Host wakeup handed to widgets (`Widget::set_wakeup_notifier`).
pub type ScrollWake = std::sync::Arc<dyn Fn() + Send + Sync>;

impl ScrollbarInteraction {
    /// A thumb is being dragged.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }
    /// Axis whose thumb is under the pointer.
    pub fn hovered(&self) -> Option<ScrollAxis> {
        self.hover
    }
    /// Current auto-hide opacity (1 without auto-hide).
    pub fn opacity(&self) -> f32 {
        self.opacity
    }
    /// An auto-hide scrollbar is showing and will hide: its widget must not
    /// be skipped as idle when the hide timer wakes the host.
    pub fn waiting(&self) -> bool {
        self.opacity > 0.0 && (self.timer.is_some() || self.opacity < 1.0)
    }

    /// The scrollbar part under (`x`, `y`), if any.
    pub fn hit(
        controller: &ScrollController,
        track: LayoutRect,
        style: &ScrollbarStyle,
        x: f32,
        y: f32,
    ) -> Option<(ScrollAxis, ScrollbarPart)> {
        if style.mode == ScrollbarMode::Hidden {
            return None;
        }
        for axis in [ScrollAxis::Vertical, ScrollAxis::Horizontal] {
            let Some(thumb) = controller.thumb_styled(axis, track, style) else {
                continue;
            };
            let lane = style.lane(axis, track);
            let grab = match axis {
                ScrollAxis::Vertical => {
                    let w = lane.width.max(THUMB_GRAB_DP);
                    LayoutRect::new(track.x + track.width - w, thumb.y, w, thumb.height)
                }
                ScrollAxis::Horizontal => {
                    let h = lane.height.max(THUMB_GRAB_DP);
                    LayoutRect::new(thumb.x, track.y + track.height - h, thumb.width, h)
                }
            };
            if grab.contains_point(x, y) {
                return Some((axis, ScrollbarPart::Thumb));
            }
            if style.draws_track() && lane.contains_point(x, y) {
                let before = match axis {
                    ScrollAxis::Vertical => y < thumb.y,
                    ScrollAxis::Horizontal => x < thumb.x,
                };
                let part = if before {
                    ScrollbarPart::TrackBefore
                } else {
                    ScrollbarPart::TrackAfter
                };
                return Some((axis, part));
            }
        }
        None
    }

    /// Pointer moved to (`x`, `y`): drags the thumb or updates the hover.
    /// Returns whether the look or the offset changed.
    pub fn pointer_move(
        &mut self,
        controller: &mut ScrollController,
        track: LayoutRect,
        style: &ScrollbarStyle,
        x: f32,
        y: f32,
    ) -> bool {
        if let Some(drag) = self.drag {
            let Some(travel) = controller.thumb_travel(drag.axis, track, style) else {
                return false;
            };
            let (mx, my) = controller.max_offset_precise();
            let (pointer, max) = match drag.axis {
                ScrollAxis::Vertical => (y, my),
                ScrollAxis::Horizontal => (x, mx),
            };
            let moved = f64::from(pointer - drag.pointer);
            let target = drag.offset + moved * max / f64::from(travel);
            let (ox, oy) = controller.offset_precise();
            return match drag.axis {
                ScrollAxis::Vertical => controller.scroll_to_precise(ox, target),
                ScrollAxis::Horizontal => controller.scroll_to_precise(target, oy),
            };
        }
        let hover = Self::hit(controller, track, style, x, y)
            .filter(|(_, part)| *part == ScrollbarPart::Thumb)
            .map(|(axis, _)| axis);
        if hover != self.hover {
            self.hover = hover;
            return true;
        }
        false
    }

    /// Primary press at (`x`, `y`). On the thumb it starts a drag; on a
    /// drawn track it pages toward the press. Returns whether the press
    /// belongs to the scrollbar (the caller consumes it and takes capture).
    #[allow(clippy::too_many_arguments)]
    pub fn pointer_down(
        &mut self,
        controller: &mut ScrollController,
        track: LayoutRect,
        style: &ScrollbarStyle,
        x: f32,
        y: f32,
        snap: &dyn SnapSource,
    ) -> bool {
        let Some((axis, part)) = Self::hit(controller, track, style, x, y) else {
            return false;
        };
        self.suppress_click = true;
        let (ox, oy) = controller.offset_precise();
        match part {
            ScrollbarPart::Thumb => {
                controller.stop();
                self.drag = Some(ThumbDrag {
                    axis,
                    pointer: if axis == ScrollAxis::Vertical { y } else { x },
                    offset: if axis == ScrollAxis::Vertical { oy } else { ox },
                });
            }
            ScrollbarPart::TrackBefore | ScrollbarPart::TrackAfter => {
                let (vw, vh) = controller.viewport();
                let sign = if part == ScrollbarPart::TrackBefore {
                    -1.0
                } else {
                    1.0
                };
                let page = super::SCROLL_PAGE_FRACTION * sign;
                let (tx, ty) = match axis {
                    ScrollAxis::Vertical => (ox, oy + f64::from(vh * page)),
                    ScrollAxis::Horizontal => (ox + f64::from(vw * page), oy),
                };
                controller.scroll_to_with_precise(tx, ty, ScrollBehavior::Smooth, snap);
            }
        }
        true
    }

    /// Primary release: ends a drag. Returns whether one was in progress.
    pub fn pointer_up(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// The click that follows a press on the scrollbar: `true` once, and the
    /// caller swallows it.
    pub fn take_click(&mut self) -> bool {
        std::mem::take(&mut self.suppress_click)
    }

    /// Whether [`take_click`](Self::take_click) would return `true`,
    /// without taking it (a cheap test before a costlier one).
    pub fn click_pending(&self) -> bool {
        self.suppress_click
    }

    /// Pointer left the view: no hover. Returns whether it was hovering.
    pub fn leave(&mut self) -> bool {
        self.hover.take().is_some()
    }

    /// Something scrolled or the pointer is over the view: with auto-hide,
    /// the scrollbar shows at once and its hide timer starts again (a single
    /// host timer that only wakes the host; no frames while waiting).
    pub fn show(&mut self, style: &ScrollbarStyle, wake: Option<&ScrollWake>) -> bool {
        let Some(delay) = style.auto_hide else {
            return false;
        };
        let changed = self.opacity < 1.0;
        self.opacity = 1.0;
        self.shown_at = Clock::current().now();
        self.waited = 0.0;
        self.timer = match (current_main_handle(), wake.cloned()) {
            (Some(handle), Some(wake)) => handle.run_after(delay, move |_| wake()).ok(),
            _ => None,
        };
        self.armed = self.timer.is_some();
        changed
    }

    /// Advances the auto-hide clock and fade. Returns whether it still needs
    /// frames (only while fading, or while waiting without a host timer).
    pub fn tick(&mut self, dt: f32, style: &ScrollbarStyle, reduced_motion: bool) -> bool {
        let Some(delay) = style.auto_hide else {
            self.opacity = 1.0;
            return false;
        };
        if self.opacity <= 0.0 {
            return false;
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        if self.hover.is_some() || self.drag.is_some() {
            self.shown_at = Clock::current().now();
            self.waited = 0.0;
            return false;
        }
        if self.opacity >= 1.0 {
            self.waited += dt;
            let elapsed = Clock::current().now().saturating_sub(self.shown_at);
            if elapsed < delay && self.waited < delay.as_secs_f32() {
                return !self.armed;
            }
            if reduced_motion {
                self.opacity = 0.0;
                return false;
            }
            // The first fade step starts now.
            self.opacity = 1.0 - f32::EPSILON;
            return true;
        }
        if reduced_motion {
            self.opacity = 0.0;
            return false;
        }
        self.opacity = (self.opacity - dt / SCROLLBAR_FADE.as_secs_f32()).max(0.0);
        self.opacity > 0.0
    }
}

/// Paints the scrollbars of `controller` over the viewport `track` (in
/// order: vertical, then horizontal), clipped by `clip ∩ track`. Nothing is
/// drawn when that is empty: a container out of sight stays one whose old
/// paint can be moved without visiting it.
pub fn paint_scrollbars(
    controller: &ScrollController,
    track: LayoutRect,
    clip: LayoutRect,
    theme: &ThemeManager,
    style: &ScrollbarStyle,
    interaction: &ScrollbarInteraction,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    if style.mode == ScrollbarMode::Hidden || interaction.opacity <= 0.0 {
        return;
    }
    let clip = clip.intersect(track);
    if clip.is_empty() {
        return;
    }
    let scheme = theme.scheme();
    let fade = |color: Argb| {
        let alpha = (f32::from(color.a()) * interaction.opacity.clamp(0.0, 1.0)).round() as u8;
        color.with_alpha(alpha).to_linear_f32_rgba()
    };
    let radius = finite(style.radius);
    for axis in [ScrollAxis::Vertical, ScrollAxis::Horizontal] {
        let Some(thumb) = controller.thumb_styled(axis, track, style) else {
            continue;
        };
        if style.draws_track() {
            let color = style.track.unwrap_or(scheme.surface_container_highest);
            out.push(GpuPrimitiveInstance {
                bounds: style.lane(axis, track).to_array(),
                clip_bounds: clip.to_array(),
                corner_radii: [radius; 4],
                bg_color: fade(color),
                ..Default::default()
            });
        }
        let base = style.thumb.unwrap_or(scheme.outline.with_alpha(150));
        let hover = style.thumb_hover.unwrap_or(base);
        let color = if interaction.drag.is_some_and(|d| d.axis == axis) {
            style.thumb_active.unwrap_or(hover)
        } else if interaction.hover == Some(axis) {
            hover
        } else {
            base
        };
        out.push(GpuPrimitiveInstance {
            bounds: thumb.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: [radius; 4],
            bg_color: fade(color),
            ..Default::default()
        });
    }
}
