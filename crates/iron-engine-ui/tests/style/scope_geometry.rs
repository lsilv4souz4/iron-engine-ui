//! What a widget paints inside a `ThemeScope` takes the corner geometry of
//! the scope: the base paint, the raised paint and the overlay, with and
//! without a paint cache (the window's theme only fills what is unset).

use crate::support::Frame;
use iron_engine_ui::design::theme_override::ThemeOverride;
use iron_engine_ui::design::ThemeManager;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::CornerGeometry;

#[derive(Debug)]
struct Probe(WidgetId);

impl Probe {
    fn dot(r: LayoutRect, c: LayoutRect) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            bounds: r.to_array(),
            clip_bounds: c.to_array(),
            bg_color: [1.0; 4],
            corner_radii: [4.0; 4],
            ..Default::default()
        }
    }
}

impl Widget for Probe {
    fn id(&self) -> WidgetId {
        self.0
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        let style = FlexDivStyle::col()
            .with_width(CssValue::Px(40.0))
            .with_height(CssValue::Px(20.0));
        e.create_flex_node(&style, c)
            .unwrap_or(iron_engine_ui::layout::NodeId::PLACEHOLDER)
    }
    fn render(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        _: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        out.push(Self::dot(r, c));
    }
    fn render_raised(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        _: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        out.push(Self::dot(r, c));
    }
    fn render_overlay(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        _: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        out.push(Self::dot(r, c));
    }
}

fn flags(frame: &Frame) -> (Vec<f32>, Vec<f32>) {
    let of = |v: &[GpuPrimitiveInstance]| v.iter().map(|p| p.corner_geometry_flag()).collect();
    (of(&frame.instances), of(&frame.overlay_instances))
}

#[test]
fn base_raised_and_overlay_paint_take_the_corner_geometry_of_the_scope() {
    let app = ThemeManager::default();
    let scope = ThemeScope::new(
        ThemeOverride::default().with_shape_family(CornerGeometry::Continuous),
        Probe(WidgetId::next()),
    );
    let mut root: Box<dyn Widget> = Box::new(scope);
    let (base, overlay) = flags(&Frame::draw_with(&mut root, 200.0, 100.0, &app));
    let continuous = CornerGeometry::Continuous.shader_flag();
    assert_eq!(base, vec![continuous; 2], "render and render_raised");
    assert_eq!(overlay, vec![continuous]);

    let mut outside: Box<dyn Widget> = Box::new(Probe(WidgetId::next()));
    let (base, overlay) = flags(&Frame::draw_with(&mut outside, 200.0, 100.0, &app));
    let circular = CornerGeometry::Circular.shader_flag();
    assert_eq!((base, overlay), (vec![circular; 2], vec![circular]));
}
