//! Small pieces shared by the "Choreography" pages: colored blocks, tracks and
//! a leaf that draws a vector path.
use iron_engine_core::scene::paint::{append_paint, PaintCommand};
use iron_engine_ui::core::dirty::Retained;
use iron_engine_ui::css::values::{frame_scale_factor, CssContext};
use iron_engine_ui::layout::{LayoutEngine, LayoutRect, NodeId};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::{
    Canvas2D, CanvasColor, GpuPrimitiveInstance, StrokeStyle, VectorHandle, VectorPaint,
};
use std::cell::RefCell;

/// Name of the color role of a block.
pub type Role = iron_engine_ui::design::app_style::FillRole;

/// A solid rounded block of `width` x `height` dp.
pub fn block(width: f32, height: f32, role: Role) -> Md3Surface {
    let mut surface = Md3Surface::default()
        .with_style(iron_engine_ui::design::app_style::StyleOverride::NONE.fill(role));
    surface.flex_style = FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height))
        .with_flex_shrink(0.0);
    surface
}

/// The block wrapped so `props` moves it.
pub fn animated_block(props: &MotionProps, width: f32, height: f32, role: Role) -> Md3Animated {
    Md3Animated::new(props.clone(), block(width, height, role)).with_layout_style(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height))
            .with_flex_shrink(0.0),
    )
}

/// A row of `height` dp where something can travel.
pub fn track(height: f32, child: impl Widget + 'static) -> FlexContainer {
    let mut row = FlexContainer::row();
    row.style = FlexDivStyle::row()
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(height))
        .with_flex_shrink(0.0);
    row.add_child(child);
    row
}

/// A tonal button that runs `action`.
pub fn action(label: &str, action: impl Fn() + 'static) -> Md3Button {
    Md3Button::new(label, ButtonVariant::Tonal).with_on_click(action)
}

/// Id of the animation registered under `name`.
pub fn animation_id(name: &str) -> Option<u64> {
    list_animations(true)
        .into_iter()
        .find(|info| info.name == name)
        .map(|info| info.id)
}

/// What a [`PathLeaf`] draws at one progress: the path and, optionally, a
/// marker (center and rotation).
pub type PathFrame = (Path2D, Option<[f32; 3]>);

/// Draws a path that depends on a progress signal. A new value only repaints
/// this leaf: nothing is laid out again, and nothing runs at rest.
pub struct PathLeaf {
    id: WidgetId,
    retained: Retained,
    size: [f32; 2],
    progress: f32,
    bind: Bind<f32>,
    draw: Box<dyn Fn(f32) -> PathFrame>,
    scene: RefCell<Option<VectorHandle>>,
}

impl std::fmt::Debug for PathLeaf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PathLeaf")
            .field("progress", &self.progress)
            .finish_non_exhaustive()
    }
}

impl PathLeaf {
    pub fn new(
        size: [f32; 2],
        progress: Signal<f32>,
        draw: impl Fn(f32) -> PathFrame + 'static,
    ) -> Self {
        let retained = Retained::new();
        let bind = Bind::new(Prop::from(progress)).marking(retained.flags().clone(), Dirty::PAINT);
        Self {
            id: WidgetId::next(),
            retained,
            size,
            progress: progress.try_get().unwrap_or(0.0),
            bind,
            draw: Box::new(draw),
            scene: RefCell::new(None),
        }
    }

    fn record(&self, theme: &ThemeManager) -> VectorHandle {
        let scheme = theme.scheme();
        let [width, height] = self.size;
        let mut canvas = Canvas2D::recording(width, height, frame_scale_factor());
        let color = CanvasColor::from_argb(scheme.primary.0);
        let (path, marker) = (self.draw)(self.progress);
        canvas.stroke_path(&path, &StrokeStyle::new(4.0), &VectorPaint::Solid(color));
        if let Some([x, y, rotation]) = marker {
            let (sin, cos) = rotation.sin_cos();
            let point = |ax: f32, ay: f32| (x + ax * cos - ay * sin, y + ax * sin + ay * cos);
            let tip = point(14.0, 0.0);
            let left = point(-8.0, -8.0);
            let right = point(-8.0, 8.0);
            let mut arrow = Path2D::new();
            arrow
                .move_to(tip.0, tip.1)
                .line_to(left.0, left.1)
                .line_to(right.0, right.1)
                .close();
            canvas.fill_path(&arrow, CanvasColor::from_argb(scheme.tertiary.0));
        }
        canvas
            .finish_recording()
            .unwrap_or_else(|| iron_engine_core::scene::VectorScene::new(width, height))
            .into_handle()
    }
}

impl Widget for PathLeaf {
    iron_engine_ui::retained_leaf!(retained);
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.retained.flags().clear(Dirty::LAYOUT);
        let [width, height] = self.size;
        let style = FlexDivStyle::col()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height))
            .with_flex_shrink(0.0);
        engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.bind.set_wake(wake);
    }
    fn tick(&mut self, _dt: f32) -> bool {
        if self.bind.apply(&mut self.progress) {
            *self.scene.borrow_mut() = None;
            self.retained.mark(Dirty::PAINT);
        }
        false
    }
    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn requires_ordered_paint(&self) -> bool {
        true
    }
    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<PaintCommand>,
    ) {
        if !overlay {
            let mut scene = self.scene.borrow_mut();
            let handle = scene.get_or_insert_with(|| self.record(theme));
            if let Some(command) = handle.paint_command(rect, clip) {
                out.push(command);
            }
        }
        append_paint(out, primitives, text);
    }
}
