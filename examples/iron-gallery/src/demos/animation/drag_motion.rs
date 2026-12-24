//! "Drag and fling": a draggable block with snap and a gesture area.
use super::stage::block;
use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

pub fn build_drag_demo() -> Box<dyn Widget> {
    let props = MotionProps::new();
    let drag = Draggable::new(&props)
        .with_bounds(InertiaBounds::new([0.0, 0.0], [300.0, 120.0]))
        .with_snap(InertiaSnap::Grid([100.0, 60.0]))
        .with_label(tr("Draggable block"));
    let mut arena = FlexContainer::col();
    arena.style = FlexDivStyle::col()
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(190.0))
        .with_flex_shrink(0.0);
    arena.add_child(
        drag.view(block(
            72.0,
            56.0,
            iron_engine_ui::design::app_style::FillRole::Primary,
        ))
        .with_layout_style(
            FlexDivStyle::col()
                .with_width(CssValue::Dp(72.0))
                .with_height(CssValue::Dp(56.0))
                .with_flex_shrink(0.0),
        ),
    );

    let status = Signal::new(tr("Turn the wheel or drag in this area.").to_owned());
    let readout = Md3Text::new(status);
    let (up, down) = (status, status);
    let observer = GestureObserver::new()
        .with_tolerance(10.0)
        .with_on_up(move |_| up.set(tr("Up").to_owned()))
        .with_on_down(move |_| down.set(tr("Down").to_owned()));
    let mut zone_style = FlexDivStyle::col()
        .with_width(CssValue::Dp(320.0))
        .with_height(CssValue::Dp(96.0))
        .with_padding_all(16.0)
        .with_flex_shrink(0.0);
    zone_style.max_width = CssValue::Percent(100.0);
    let mut zone = Md3Card::surface(iron_engine_ui::design::ColorRole::SurfaceContainerHighest)
        .with_layout_style(zone_style);
    zone.add_child(readout);

    let mut page = column(16.0);
    page.add_child(section(
        tr("Drag with snap"),
        tr("Release with force: the block slows down and stops on a cell. The arrow keys also move it."),
        arena,
    ));
    page.add_child(section(
        tr("Unified gestures"),
        tr("Wheel, touch and mouse arrive with the same directions."),
        observer.view(zone),
    ));
    // The observer lives in its widget: the page only reads the status.
    Box::new(page)
}

pub const PAGE: Page = Page::new(
    "anim_drag",
    build_drag_demo,
    GallerySection::Animations,
    "Choreography",
    "Drag and fling",
    "A block with bounds, snap and inertia that also moves by keyboard, plus a gesture area.",
    "let drag = Draggable::new(&props)\n    .with_bounds(InertiaBounds::new([0.0, 0.0], [300.0, 120.0]))\n    .with_snap(InertiaSnap::Grid([100.0, 60.0]))\n    .with_label(\"Block\");\nlet button = drag.view(content);\n\nlet area = GestureObserver::new().with_tolerance(10.0).with_on_up(|_| next()).view(content);",
);
