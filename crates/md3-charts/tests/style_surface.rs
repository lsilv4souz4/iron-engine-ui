#![allow(clippy::expect_used)]
//! The chart container follows the fill and border of its group or slot.

use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::paint::PaintCommand;
use iron_engine_core::testing::{container_of, paint_all};
use md3_charts::{Funnel, Md3Chart, Md3Funnel, Series};
use md3_design::{
    BorderRole, FillRole, MaterialKind, StyleSlot, SurfaceGroup, SurfacePatch, ThemeManager,
};

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 300.0, 200.0)
}

fn prims(theme: &ThemeManager) -> Vec<GpuPrimitiveInstance> {
    let chart = Md3Chart::line(vec![Series::new("a", vec![(0.0, 1.0), (1.0, 2.0)])]);
    paint_all(&chart, rect(), theme)
}

#[test]
fn default_chart_has_no_container_and_the_theme_adds_one() {
    let base = ThemeManager::default();
    assert!(container_of(&prims(&base), rect()).is_none());
    let mut themed = ThemeManager::default();
    themed.set_surface_group(
        SurfaceGroup::Container,
        SurfacePatch::default()
            .with_fill(FillRole::ContainerHigh)
            .with_border(BorderRole::Outline, 2.0),
    );
    let fill = themed.scheme().surface_container_high.to_linear_f32_rgba();
    let p = container_of(&prims(&themed), rect()).expect("container primitive");
    assert_eq!(p.bg_color, fill);
    assert_eq!(p.border_width(), 2.0);
    assert_eq!(
        themed.slot(StyleSlot::Chart, 200.0).material,
        MaterialKind::Solid
    );
}

fn themed_container() -> (ThemeManager, [f32; 4]) {
    let mut themed = ThemeManager::default();
    themed.set_surface_group(
        SurfaceGroup::Container,
        SurfacePatch::default().with_fill(FillRole::ContainerHigh),
    );
    let fill = themed.scheme().surface_container_high.to_linear_f32_rgba();
    (themed, fill)
}

/// The commands of one host frame: primitives, texts, ordered paint.
fn ordered(widget: &dyn Widget, theme: &ThemeManager) -> Vec<PaintCommand> {
    let r = rect();
    let (mut prims, mut text) = (Vec::new(), Vec::new());
    widget.render(r, r, theme, &mut prims);
    widget.render_text(r, r, theme, &mut text);
    let mut out = Vec::new();
    widget.ordered_paint(r, r, theme, &prims, &text, false, &mut out);
    out
}

/// The background must come first: before the plot, never after it.
fn assert_background_first(commands: &[PaintCommand], fill: [f32; 4]) {
    let holds = |c: &PaintCommand| match c {
        PaintCommand::Paint { primitives, .. } => primitives.iter().any(|p| p.bg_color == fill),
        _ => false,
    };
    assert!(
        commands.first().is_some_and(holds),
        "the first command paints the background"
    );
    assert!(
        !commands.iter().skip(1).any(holds),
        "the background is not painted again over the plot"
    );
}

#[test]
fn chart_without_legend_paints_the_slot_background_before_the_plot() {
    let (themed, fill) = themed_container();
    let chart =
        Md3Chart::line(vec![Series::new("a", vec![(0.0, 1.0), (1.0, 2.0)])]).with_legend(false);
    assert_background_first(&ordered(&chart, &themed), fill);
}

#[test]
fn plot_without_legend_paints_the_slot_background_before_the_plot() {
    let (themed, fill) = themed_container();
    let plot = Md3Funnel::new(Funnel::new(vec![
        ("visits".into(), 100.0),
        ("buyers".into(), 20.0),
    ]));
    assert_background_first(&ordered(&plot, &themed), fill);
}
