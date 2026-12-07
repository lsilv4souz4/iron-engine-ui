//! Paint transforms retain layout allocation, focus IDs and live child state.
use crate::prelude::*;
use iron_engine_core::core::dirty::{Dirty, Retained};
use std::{cell::Cell, collections::HashMap};

#[derive(Debug)]
/// Wraps a child and applies an affine transform, opacity and pivot without changing the layout.
pub struct Md3Transform {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    wake_binding: iron_engine_core::core::reactive::WidgetWakeBinding,
    container: FlexContainer,
    /// Affine transform applied to the content.
    pub transform: iron_engine_core::scene::transform::Affine2,
    /// Content opacity, from 0.0 (invisible) to 1.0 (opaque).
    pub opacity: f32,
    /// Fractional layout pivot; [0.5, 0.5] follows the center on resize.
    pub pivot: [f32; 2],
    animation: Option<TransformAnimation>,
    rect: Cell<LayoutRect>,
    layout_boxes: iron_engine_core::core::widget::SubtreeBoxes,
    /// Retained layout; the container keeps its own record, the transform is paint.
    retained: Retained,
    /// The last `tick` reported the animation or the content still moving.
    animating: bool,
}
impl Md3Transform {
    /// Creates the view with the `transform` transform over the `content` content; opacity 1.0 and pivot at the origin.
    pub fn new(
        transform: iron_engine_core::scene::transform::Affine2,
        content: impl Widget + 'static,
    ) -> Self {
        Self {
            motion_seen: Default::default(),
            wake_binding: Default::default(),
            container: FlexContainer::col().with_child(content),
            transform,
            opacity: 1.0,
            pivot: [0.0; 2],
            animation: None,
            rect: Cell::new(LayoutRect::default()),
            layout_boxes: iron_engine_core::core::widget::SubtreeBoxes::new(),
            retained: Retained::new(),
            animating: false,
        }
    }
    /// Sets the style of the inner container (builder).
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.container.style = style;
        self.retained.mark(Dirty::ALL);
        self
    }
    /// Sets the content opacity (builder).
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self.retained.mark(Dirty::PAINT);
        self
    }
    /// Sets the fractional pivot of the transform, relative to the layout rectangle (builder).
    pub fn with_pivot(mut self, pivot: [f32; 2]) -> Self {
        self.pivot = pivot;
        self.retained.mark(Dirty::PAINT);
        self
    }
    fn matrix_at(&self, rect: LayoutRect) -> Affine2 {
        self.transform.around(
            rect.x + rect.width * self.pivot[0],
            rect.y + rect.height * self.pivot[1],
        )
    }
    /// Interpolate decomposed poses with the existing interruptible spring player.
    pub fn with_motion(
        mut self,
        controller: MotionController,
        from: TransformPose,
        to: TransformPose,
    ) -> Self {
        self.transform = from.matrix();
        self.opacity = from.opacity;
        self.retained.mark(Dirty::PAINT);
        self.animation = Some(TransformAnimation {
            player: MotionPlayer::new(MotionKind::Spring, controller),
            from,
            to,
        });
        self
    }
    /// Advances the motion by `dt` and applies its pose; whether it still moves.
    fn advance_pose(&mut self, dt: f32) -> bool {
        let Some(animation) = &mut self.animation else {
            return false;
        };
        let active = animation.player.tick(dt);
        let pose = animation
            .from
            .interpolate(animation.to, animation.player.value());
        self.transform = pose.matrix();
        self.opacity = pose.opacity;
        active
    }
}
impl Widget for Md3Transform {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.container.layout_clean()
    }
    /// The animation's controller is shared state that changes without a mark.
    fn tick_idle(&self) -> bool {
        !self.animating
            && !self.retained.flags().needs_tick()
            && self
                .animation
                .as_ref()
                .is_none_or(|animation| animation.player.is_synced())
            && self.container.tick_idle()
    }
    /// `transform`, `opacity` and `pivot` are public and change the paint without a mark.
    fn retains_paint(&self) -> bool {
        false
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Some(animation) = &self.animation {
            self.wake_binding
                .bind(animation.player.changes(), wake.clone());
        }
        self.container.set_wakeup_notifier(wake);
    }

    fn requires_ordered_paint(&self) -> bool {
        self.pivot.iter().any(|v| !v.is_finite())
            || self.transform != Affine2::IDENTITY
            || self.opacity != 1.0
            || self.container.requires_ordered_paint()
    }
    fn id(&self) -> WidgetId {
        self.container.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.container.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.container.cursor_at(point, rect)
    }
    fn layout(
        &mut self,
        engine: &mut iron_engine_core::layout::LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // Only a change of the engine's policy is applied here (the
        // tree pushes it too). Under reduced motion a pose asked between the
        // tick and this layout still lands now; only the animation is
        // sampled, the content is not ticked from layout.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        if engine.reduced_motion == Some(true) {
            let before = (self.transform, self.opacity.to_bits());
            let _ = self.advance_pose(0.0);
            if before != (self.transform, self.opacity.to_bits()) {
                self.retained.mark(Dirty::PAINT);
            }
        }
        let node = self.container.layout(engine, ctx);
        self.retained.flags().clear(Dirty::LAYOUT);
        node
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.container.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.container.children_mut()
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn paint_transform(&self, rect: LayoutRect) -> iron_engine_core::scene::transform::Affine2 {
        self.rect.set(rect);
        self.matrix_at(rect)
    }
    fn paint_opacity(&self) -> f32 {
        self.opacity
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        if let Some(animation) = &mut self.animation {
            animation.player.system_reduced_motion = reduced;
        }
        self.container.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let mut active = iron_engine_core::core::widget::tick_child(&mut self.container, dt);
        active |= self.advance_pose(dt);
        self.animating = active;
        active
    }
    fn prepare_layout(&mut self, boxes: &HashMap<WidgetId, LayoutRect>) -> bool {
        // Every layout descendant, not only the semantic ones. A
        // widget such as `Md3DataGrid` reads the boxes of layout children
        // that are not semantic nodes (its header row and body); with the
        // semantic tree alone it never learned where they were and drew
        // nothing.
        self.layout_boxes.collect(&self.container, boxes);
        self.container.prepare_layout(boxes)
    }
    /// The content gets its boxes as laid out, untransformed (the paint maps
    /// them through the matrix), moved with this transform's own box: a
    /// scroll above shifts that box without a new layout.
    ///
    /// Where the box is now comes from `boxes`, which the caller
    /// collected for this frame. It used to be the rectangle of the last
    /// paint: in a frame where a scroll and a layout came together, that was
    /// the place before the scroll, and the content (a grid's header) was
    /// drawn one scroll step behind the rest of the page.
    fn update_layout_boxes(&mut self, boxes: &HashMap<WidgetId, LayoutRect>) {
        self.layout_boxes
            .update_content(self.id(), boxes, self.rect.get(), &mut self.container);
    }
    /// Spatial queries outside the frame (cross-window drop targets) map
    /// points through the inverse of the last painted matrix.
    fn last_paint_transform(&self) -> Option<iron_engine_core::scene::transform::Affine2> {
        Some(self.matrix_at(self.rect.get()))
    }
    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &iron_engine_core::js::events::DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        use iron_engine_core::js::events::DomEventKind;
        // Only events with coordinates need the inverse.
        // Keyboard, focus, blur, cancel and accessible actions go to the
        // content even with a singular matrix (scale 0 in a pop-in), otherwise the
        // focused child never gets Blur and the keyboard is lost.
        let positional = matches!(
            event.kind,
            DomEventKind::PointerDown { .. }
                | DomEventKind::PointerUp { .. }
                | DomEventKind::PointerMove { .. }
                | DomEventKind::Pinch { .. }
                | DomEventKind::Wheel { .. }
                | DomEventKind::Click
                | DomEventKind::DoubleClick
                | DomEventKind::PointerEnter
        );
        // Events arrive after a paint: the painted box is where the content is.
        let inverse = self.matrix_at(self.rect.get()).inverse();
        let Some(inverse) = inverse.filter(|_| !positional || self.opacity > 0.0) else {
            if positional {
                // Singular matrix or invisible content: not interactive to the pointer.
                return EventResponse::Ignored;
            }
            let rect = self
                .layout_boxes
                .at_paint(self.id(), target, self.rect.get(), rect);
            return self.container.dispatch_event_to_target(target, event, rect);
        };
        let mut local = event.clone();
        let [x, y] = inverse.point(event.client_x, event.client_y);
        local.client_x = x;
        local.client_y = y;
        match &mut local.kind {
            DomEventKind::PointerDown { x: ex, y: ey, .. }
            | DomEventKind::PointerUp { x: ex, y: ey, .. }
            | DomEventKind::PointerMove { x: ex, y: ey }
            | DomEventKind::Pinch { x: ex, y: ey, .. } => {
                *ex = x;
                *ey = y;
            }
            DomEventKind::Wheel { delta_x, delta_y } => {
                let [a, b, c, d, _, _] = inverse.0;
                let dx = *delta_x;
                let dy = *delta_y;
                *delta_x = a * dx + c * dy;
                *delta_y = b * dx + d * dy;
            }
            _ => {}
        }
        let rect = self
            .layout_boxes
            .at_paint(self.id(), target, self.rect.get(), rect);
        self.container
            .dispatch_event_to_target(target, &local, rect)
    }
}

#[derive(Debug)]
struct TransformAnimation {
    player: MotionPlayer,
    from: TransformPose,
    to: TransformPose,
}
#[derive(Debug, Clone, Copy, PartialEq)]
/// Intermediate pose of a transform animation: translation, scale, rotation and opacity.
pub struct TransformPose {
    /// Translation in dp on the x and y axes.
    pub translation: [f32; 2],
    /// Scale on the x and y axes.
    pub scale: [f32; 2],
    /// Radians. The chosen angular path is explicit, including full rotations.
    pub rotation: f32,
    /// Opacity of this pose, from 0.0 to 1.0.
    pub opacity: f32,
}
impl Default for TransformPose {
    fn default() -> Self {
        Self {
            translation: [0.0; 2],
            scale: [1.0; 2],
            rotation: 0.0,
            opacity: 1.0,
        }
    }
}
impl md3_design::motion::Interpolate for TransformPose {
    fn interpolate(&self, to: &Self, t: f32) -> Self {
        TransformPose::interpolate(*self, *to, t)
    }
}
impl TransformPose {
    /// Composes the affine matrix of this pose: scale, then rotation, then translation.
    pub fn matrix(self) -> Affine2 {
        Affine2::scale(self.scale[0], self.scale[1])
            .then(Affine2::rotation(self.rotation))
            .then(Affine2::translation(
                self.translation[0],
                self.translation[1],
            ))
    }
    fn interpolate(self, to: Self, t: f32) -> Self {
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Self {
            translation: [
                lerp(self.translation[0], to.translation[0]),
                lerp(self.translation[1], to.translation[1]),
            ],
            scale: [
                lerp(self.scale[0], to.scale[0]),
                lerp(self.scale[1], to.scale[1]),
            ],
            rotation: lerp(self.rotation, to.rotation),
            opacity: lerp(self.opacity, to.opacity).clamp(0.0, 1.0),
        }
    }
}
