//! How one screen gives way to the next: both are drawn while it lasts, and
//! the back gesture moves the same transition by hand.

use std::sync::Arc;

use iron_engine_ui::core::animation::InteractiveTransition;
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::{EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_ui::css::flexbox::FlexDivStyle;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::prelude::motion::{Path2D, SharedElement, SpringPreset};
use iron_engine_ui::prelude::{Affine2, BoxMask, GroupEffects, Md3Transform};

use crate::state::EntryId;

/// How far the screen below moves while another slides over it, as a part of
/// its width.
const PARALLAX: f32 = 0.28;
/// Scale of the screen below a raised sheet.
const SHEET_BELOW: f32 = 0.94;
/// Scale a screen starts from when it fades in.
const FADE_SCALE: f32 = 0.98;
/// Corner of a screen that has just left its thumbnail, in dp.
const ZOOM_CORNER: f32 = 16.0;

/// How a screen of a [`RouterView`](super::RouterView) arrives and leaves.
///
/// The screen on top decides for both directions: it goes back the way it
/// came. Tab switches, replacements and resets have no direction and always
/// fade. Under reduced motion every transition is a short fade.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub enum ScreenTransition {
    /// Changes at once.
    None,
    /// Slides in from the end edge over the previous screen, which moves a
    /// little the same way. A modal rises instead, as a [`Self::Sheet`].
    #[default]
    Slide,
    /// Fades in over the previous screen.
    Fade,
    /// Rises from the bottom edge; the screen below steps back, unless it
    /// stays in sight under a modal.
    Sheet,
    /// Grows out of an element of the previous screen, the
    /// [`Md3Animated`](iron_engine_ui::prelude::motion::Md3Animated) that
    /// carries this handle, and returns to it. Fades when that element was
    /// never on screen.
    Zoom(SharedElement),
}

/// The drawn state of one screen of a transition.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    matrix: Affine2,
    opacity: f32,
    /// The part of the screen's height that shows, and its corner, in dp of
    /// the screen: a zoom starts with the shape of the thumbnail.
    window: Option<[f32; 2]>,
}

const REST: Pose = Pose {
    matrix: Affine2::IDENTITY,
    opacity: 1.0,
    window: None,
};

/// The pose of one entry's screen.
#[derive(Debug)]
pub(super) struct ScreenPose {
    pub(super) entry: EntryId,
    pose: Pose,
    leaving: bool,
    opaque: bool,
}

/// One screen of the stage: paints the background of the theme below the
/// screen while it moves (screens are usually transparent), and ignores the
/// pointer while it is the one leaving.
#[derive(Debug)]
pub(super) struct ScreenFrame {
    inner: Md3Transform,
    opaque: bool,
    leaving: bool,
    window: Option<Arc<GroupEffects>>,
}

impl ScreenFrame {
    pub(super) fn new(screen: Box<dyn Widget>, style: FlexDivStyle) -> Self {
        let mut inner =
            Md3Transform::new(Affine2::IDENTITY, FlexContainer::col()).with_layout_style(style);
        if let Some(slot) = inner.children_mut().first_mut() {
            *slot = screen;
        }
        Self {
            inner,
            opaque: false,
            leaving: false,
            window: None,
        }
    }

    pub(super) fn set(&mut self, at: ScreenPose, width: f32) {
        self.place(at.pose, width, at.opaque, at.leaving);
    }

    fn place(&mut self, pose: Pose, width: f32, opaque: bool, leaving: bool) {
        self.inner.transform = pose.matrix;
        self.inner.opacity = pose.opacity;
        self.window = pose.window.map(|[height, corner]| {
            Arc::new(GroupEffects {
                mask: Some(BoxMask::path(&window(width, height, corner))),
                ..GroupEffects::default()
            })
        });
        self.opaque = opaque;
        self.leaving = leaving;
        self.inner
            .mark_dirty(iron_engine_ui::core::dirty::Dirty::PAINT);
    }
}

impl Widget for ScreenFrame {
    iron_engine_ui::delegate_widget! {
        inner;
        fn render(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            if self.opaque {
                out.push(GpuPrimitiveInstance {
                    bounds: [rect.x, rect.y, rect.width, rect.height],
                    clip_bounds: [clip.x, clip.y, clip.width, clip.height],
                    bg_color: theme.scheme().background.to_linear_f32_rgba(),
                    ..Default::default()
                });
            }
        }
        fn paint_effects(&self) -> Option<&Arc<GroupEffects>> {
            self.window.as_ref()
        }
        fn requires_ordered_paint(&self) -> bool {
            self.window.is_some() || self.inner.requires_ordered_paint()
        }
        fn dispatch_event_to_target(
            &mut self,
            target: WidgetId,
            event: &DomEvent,
            rect: LayoutRect,
        ) -> EventResponse {
            if self.leaving {
                return EventResponse::Ignored;
            }
            self.inner.dispatch_event_to_target(target, event, rect)
        }
    }
}

/// A transition between two screens, from its first frame to its last.
#[derive(Debug)]
pub(super) struct Running {
    style: ScreenTransition,
    /// The screen on top and the one below it.
    pub(super) over: EntryId,
    pub(super) under: Option<EntryId>,
    /// The screen that the state does not show: kept in the stage until the
    /// end, first or last in it.
    pub(super) ghost: Option<EntryId>,
    /// 0: only the screen below shows; 1: only the one on top.
    pub(super) reveal: InteractiveTransition,
    /// The place of the thumbnail a zoom started from, in the window.
    from: Option<LayoutRect>,
    lateral: bool,
    /// The one on top may leave the other in sight, also at rest: it has no
    /// background of its own and the one below stays as it is.
    modal: bool,
}

impl Running {
    pub(super) fn new(
        style: ScreenTransition,
        over: EntryId,
        under: Option<EntryId>,
        ghost: Option<EntryId>,
        reveal: InteractiveTransition,
        (lateral, modal): (bool, bool),
    ) -> Self {
        let from = match &style {
            ScreenTransition::Zoom(element) => element.place(),
            _ => None,
        };
        Self {
            style,
            over,
            under,
            ghost,
            reveal,
            from,
            lateral,
            modal,
        }
    }

    /// The spring of a transition that starts at `value`.
    pub(super) fn spring(value: f32) -> InteractiveTransition {
        InteractiveTransition::new(value, SpringPreset::DefaultSpatial)
    }

    /// The poses now: the screen on top, then the one below.
    fn poses(&self, stage: LayoutRect, rtl: bool, reduced: bool) -> (Pose, Pose) {
        let q = self.reveal.value();
        let shift = |x: f32, y: f32| Pose {
            matrix: Affine2::translation(x, y),
            ..REST
        };
        // Scaled around the middle of the top edge.
        let scaled = |scale: f32, opacity: f32| Pose {
            matrix: Affine2::scale(scale, scale).around(stage.x + stage.width / 2.0, stage.y),
            opacity,
            window: None,
        };
        let fade = (
            scaled(
                if reduced || !self.lateral {
                    1.0
                } else {
                    FADE_SCALE + (1.0 - FADE_SCALE) * q
                },
                q,
            ),
            REST,
        );
        if reduced || self.lateral {
            return fade;
        }
        let end = if rtl { -stage.width } else { stage.width };
        match &self.style {
            ScreenTransition::None | ScreenTransition::Fade => fade,
            ScreenTransition::Slide => {
                (shift(end * (1.0 - q), 0.0), shift(-end * PARALLAX * q, 0.0))
            }
            ScreenTransition::Sheet => (
                shift(0.0, stage.height * (1.0 - q)),
                scaled(1.0 - (1.0 - SHEET_BELOW) * q, 1.0),
            ),
            ScreenTransition::Zoom(_) => {
                let Some(from) = self
                    .from
                    .filter(|r| r.width > 0.0 && r.height > 0.0 && stage.width > 0.0)
                else {
                    return fade;
                };
                // The window grows from the thumbnail to the whole stage; the
                // screen inside keeps its proportions, so text never warps.
                let mix = |a: f32, b: f32| a + (b - a) * q;
                let scale = mix(from.width, stage.width) / stage.width;
                let (x, y) = (mix(from.x, stage.x), mix(from.y, stage.y));
                let height = mix(from.height, stage.height);
                let over = Pose {
                    matrix: Affine2([
                        scale,
                        0.0,
                        0.0,
                        scale,
                        x - stage.x * scale,
                        y - stage.y * scale,
                    ]),
                    // The thumbnail shows through only at the very start.
                    opacity: (q * 5.0).clamp(0.0, 1.0),
                    window: Some([height / scale, ZOOM_CORNER * (1.0 - q) / scale]),
                };
                (over, scaled(1.0 - (1.0 - SHEET_BELOW) * q, 1.0))
            }
        }
    }

    /// Where each of the two screens is now.
    pub(super) fn apply(
        &self,
        stage: LayoutRect,
        rtl: bool,
        reduced: bool,
        out: &mut Vec<ScreenPose>,
    ) {
        let (over, mut under) = self.poses(stage, rtl, reduced);
        if self.modal {
            under = REST;
        }
        let mut put = |entry, pose| {
            out.push(ScreenPose {
                entry,
                pose,
                leaving: self.ghost == Some(entry),
                opaque: !self.modal,
            });
        };
        put(self.over, over);
        if let Some(entry) = self.under {
            put(entry, under);
        }
    }
}

/// A box of `width` x `height` with rounded corners, from the origin.
fn window(width: f32, height: f32, corner: f32) -> Path2D {
    let r = corner.min(width / 2.0).min(height / 2.0).max(0.0);
    let mut path = Path2D::new();
    path.move_to(r, 0.0)
        .line_to(width - r, 0.0)
        .quad_to(width, 0.0, width, r)
        .line_to(width, height - r)
        .quad_to(width, height, width - r, height)
        .line_to(r, height)
        .quad_to(0.0, height, 0.0, height - r)
        .line_to(0.0, r)
        .quad_to(0.0, 0.0, r, 0.0)
        .close();
    path
}

/// Puts a screen back to rest.
pub(super) fn settle(frame: &mut ScreenFrame) {
    frame.place(REST, 0.0, false, false);
}
