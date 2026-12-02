//! Motion configuration and demo fixtures; timing, drawing and input live in the library.
use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

fn page_title(number: usize) -> String {
    if is_pt() {
        format!("Página {number}")
    } else {
        format!("Page {number}")
    }
}

fn row() -> FlexContainer {
    let mut row = wrap_row(8.0);
    row.style.flex_shrink = 0.0;
    row
}
fn motion(kind: MotionKind) -> Box<dyn Widget> {
    let state = MotionController::default();
    let mut col = FlexContainer::col();
    col.style.width = CssValue::Percent(100.0);
    col.style.gap_row = CssValue::Dp(12.0);
    col.style.flex_shrink = 0.0;
    let mut actions = row();
    if kind != MotionKind::Ripple {
        let state = state.clone();
        actions.add_child(
            Md3Button::new(tr("Move / reverse target"), ButtonVariant::Filled)
                .with_on_click(move || state.reverse()),
        );
    }
    let pause = state.clone();
    actions.add_child(
        Md3Button::new(tr("Pause / resume"), ButtonVariant::Outlined)
            .with_on_click(move || pause.set_playing(!pause.settings().playing)),
    );
    col.add_child(section(tr("Controls"), "", actions));
    if kind == MotionKind::Spring {
        let mut presets = row();
        for (name, preset) in [
            ("Fast Spatial", SpringPreset::FastSpatial),
            ("Default Spatial", SpringPreset::DefaultSpatial),
            ("Slow Spatial", SpringPreset::SlowSpatial),
            ("Fast Effects", SpringPreset::FastEffects),
            ("Default Effects", SpringPreset::DefaultEffects),
            ("Slow Effects", SpringPreset::SlowEffects),
        ] {
            let read = state.clone();
            let write = state.clone();
            let mut tile = Md3SelectableTile::new(name)
                .with_child(Md3Text::new(name))
                .with_selected_when(move || read.settings().spring == preset)
                .with_on_activate(move || write.set_spring(preset));
            tile.style_mut().width = CssValue::Dp(170.0);
            tile.style_mut().height = CssValue::Dp(64.0);
            presets.add_child(tile);
        }
        col.add_child(section("Presets", "", presets));
    } else if kind == MotionKind::Curve {
        let mut presets = row();
        for (name, curve) in [
            ("Emphasized", MotionCurve::Emphasized),
            ("Decelerate", MotionCurve::EmphasizedDecelerate),
            ("Accelerate", MotionCurve::EmphasizedAccelerate),
            ("Standard", MotionCurve::Standard),
            ("Standard decelerate", MotionCurve::StandardDecelerate),
            ("Standard accelerate", MotionCurve::StandardAccelerate),
        ] {
            let read = state.clone();
            let write = state.clone();
            let mut tile = Md3SelectableTile::new(name)
                .with_child(Md3Text::new(name))
                .with_selected_when(move || read.settings().curve == curve)
                .with_on_activate(move || write.set_curve(curve));
            tile.style_mut().width = CssValue::Dp(170.0);
            tile.style_mut().height = CssValue::Dp(64.0);
            presets.add_child(tile);
        }
        col.add_child(section("Presets", "", presets));
    }
    let mut timing = row();
    let speed = state.clone();
    timing.add_child(
        Md3Button::new(tr("Speed: 0.5 / 1 / 2×"), ButtonVariant::Outlined).with_on_click(
            move || {
                speed.set_speed(if speed.settings().speed == 0.5 {
                    1.0
                } else if speed.settings().speed == 1.0 {
                    2.0
                } else {
                    0.5
                });
            },
        ),
    );
    let reduced = state.clone();
    timing.add_child(
        Md3Button::new(tr("Reduce motion"), ButtonVariant::Outlined)
            .with_on_click(move || reduced.set_reduced_motion(!reduced.settings().reduced_motion)),
    );
    col.add_child(section(tr("Timing"), "", timing));
    if kind != MotionKind::Ripple {
        let mut targets = row();
        for (label, value) in [
            ("Target 0%", 0.0),
            ("Target 25%", 0.25),
            ("Target 50%", 0.5),
            ("Target 100%", 1.0),
        ] {
            let state = state.clone();
            targets.add_child(
                Md3Button::new(tr(label), ButtonVariant::Tonal)
                    .with_on_click(move || state.set_target(value)),
            );
        }
        col.add_child(section(tr("Target"), "", targets));
        if kind != MotionKind::Spring {
            let timing = state.clone();
            col.add_child(
                Md3Button::new(tr("Duration: 0.5 / 1.5 / 3s"), ButtonVariant::Outlined)
                    .with_on_click(move || {
                        timing.set_duration(if timing.settings().duration == 0.5 {
                            1.5
                        } else if timing.settings().duration == 1.5 {
                            3.0
                        } else {
                            0.5
                        });
                    }),
            );
        }
    }
    let status = Md3Text::new("");
    let surface = StateObserver::for_text(Md3MotionView::new(kind, state), &status, |view| {
        view.status()
    });
    col.add_child(section(tr("Surface"), "", surface));
    col.add_child(status);
    Box::new(col)
}
pub fn build_springs_demo() -> Box<dyn Widget> {
    motion(MotionKind::Spring)
}
pub fn build_curves_demo() -> Box<dyn Widget> {
    motion(MotionKind::Curve)
}
pub fn build_ripple_demo() -> Box<dyn Widget> {
    motion(MotionKind::Ripple)
}
pub fn build_morph_demo() -> Box<dyn Widget> {
    motion(MotionKind::Morph)
}
pub fn build_carousel_demo() -> Box<dyn Widget> {
    use iron_engine_ui::widgets::{CarouselController, Md3Carousel, Md3TextField};
    let controller = CarouselController::default();
    let pages = (0..12)
        .map(|index| {
            Box::new(
                FlexContainer::col()
                    .with_child(Md3Text::heading(page_title(index + 1)))
                    .with_child(
                        Md3TextField::new(if is_pt() {
                            format!("Texto preservado da página {}", index + 1)
                        } else {
                            format!("Preserved text of page {}", index + 1)
                        })
                        .with_value(if is_pt() {
                            format!("Conteúdo {}", index + 1)
                        } else {
                            format!("Content {}", index + 1)
                        }),
                    ),
            ) as Box<dyn Widget>
        })
        .collect();
    let mut controls = FlexContainer::row();
    let previous = controller.clone();
    controls.add_child(
        Md3Button::new(tr("Previous"), ButtonVariant::Tonal)
            .with_on_click(move || previous.select(previous.selected().saturating_sub(1))),
    );
    let next = controller.clone();
    controls.add_child(
        Md3Button::new(tr("Next"), ButtonVariant::Tonal)
            .with_on_click(move || next.select((next.selected() + 1).min(11))),
    );
    let mut content = page();
    content.add_child(section(
        tr("Carousel of editable text"),
        tr("Drag horizontally or use the arrow keys. Edit a page and come back to check its state."),
        FlexContainer::col()
            .with_child(controls)
            .with_child(Md3Carousel::new(pages, controller).with_page_width(260.0)),
    ));
    let lazy = CarouselController::default();
    let jump = lazy.clone();
    let home = lazy.clone();
    let mut lazy_body = FlexContainer::col();
    lazy_body.add_child(Md3Text::new(tr("The library builds only the visible region and keeps up to four pages outside it. The app model must keep the data of discarded pages. Pinch on a touch screen adjusts the width; the Windows touchpad depends on the backend.")));
    lazy_body.add_child(
        FlexContainer::row()
            .with_child(
                Md3Button::new(tr("First page"), ButtonVariant::Outlined)
                    .with_on_click(move || home.select(0)),
            )
            .with_child(
                Md3Button::new(tr("Page 100,000"), ButtonVariant::Tonal)
                    .with_on_click(move || jump.select(99_999)),
            ),
    );
    lazy_body.add_child(
        Md3Carousel::lazy(100_000, lazy, |index| {
            Box::new(
                Md3Card::new(CardVariant::Filled)
                    .with_child(Md3Text::heading(format!("Item {}", index + 1)))
                    .with_child(Md3Text::new(tr("Created on demand by the public API."))),
            )
        })
        .with_lazy_cache_capacity(4)
        .with_page_width(260.0)
        .with_pinch_zoom(120.0, 480.0),
    );
    content.add_child(section(
        tr("Lazy catalog · 100 thousand pages"),
        "",
        lazy_body,
    ));
    content.style.width = CssValue::Percent(100.0);
    Box::new(content)
}
/// Carousel playground: number of pages and the width of each one.
pub fn build_carousel_playground() -> Box<dyn Widget> {
    use iron_engine_ui::widgets::{CarouselController, Md3Carousel};
    let count = Signal::new(12.0f32);
    let width = Signal::new(260.0f32);
    let key = move || {
        (
            count.try_get().unwrap_or(12.0),
            width.try_get().unwrap_or(260.0),
        )
    };
    Playground::new(key, |&(count, width)| {
        let pages: Vec<Box<dyn Widget>> = (0..count.round() as usize)
            .map(|index| {
                Box::new(
                    FlexContainer::col()
                        .with_child(Md3Text::heading(page_title(index + 1))),
                ) as Box<dyn Widget>
            })
            .collect();
        Box::new(Md3Carousel::new(pages, CarouselController::default()).with_page_width(width))
    })
    .slider(tr("Pages"), 2.0, 12.0, count)
    .slider(tr("Page width"), 200.0, 360.0, width)
    .code(move || {
        let (count, width) = key();
        format!(
            "let controller = CarouselController::default();\nlet pages: Vec<Box<dyn Widget>> = (0..{}).map(|i| /* page {{i + 1}} */ ...).collect();\nlet view = Md3Carousel::new(pages, controller).with_page_width({width:.0}.0);",
            count.round() as usize
        )
    })
    .build()
}

/// Spring presets of the playground: label, preset value and name in the code.
const SPRING_PRESETS: [(&str, SpringPreset, &str); 6] = [
    ("Fast Spatial", SpringPreset::FastSpatial, "FastSpatial"),
    (
        "Default Spatial",
        SpringPreset::DefaultSpatial,
        "DefaultSpatial",
    ),
    ("Slow Spatial", SpringPreset::SlowSpatial, "SlowSpatial"),
    ("Fast Effects", SpringPreset::FastEffects, "FastEffects"),
    (
        "Default Effects",
        SpringPreset::DefaultEffects,
        "DefaultEffects",
    ),
    ("Slow Effects", SpringPreset::SlowEffects, "SlowEffects"),
];

/// Curves of the playground: label, curve value and name in the code.
const CURVE_PRESETS: [(&str, MotionCurve, &str); 6] = [
    ("Emphasized", MotionCurve::Emphasized, "Emphasized"),
    (
        "Decelerate",
        MotionCurve::EmphasizedDecelerate,
        "EmphasizedDecelerate",
    ),
    (
        "Accelerate",
        MotionCurve::EmphasizedAccelerate,
        "EmphasizedAccelerate",
    ),
    ("Standard", MotionCurve::Standard, "Standard"),
    (
        "Standard decelerate",
        MotionCurve::StandardDecelerate,
        "StandardDecelerate",
    ),
    (
        "Standard accelerate",
        MotionCurve::StandardAccelerate,
        "StandardAccelerate",
    ),
];

/// Springs playground: preset and motion target.
pub fn build_springs_playground() -> Box<dyn Widget> {
    let preset = Signal::new(1usize);
    let target = Signal::new(100.0f32);
    let key = move || {
        (
            preset.try_get().unwrap_or(1),
            target.try_get().unwrap_or(100.0),
        )
    };
    let labels = SPRING_PRESETS.map(|(label, _, _)| label);
    Playground::new(key, |&(index, target)| {
        let motion = MotionController::default();
        if let Some((_, spring, _)) = SPRING_PRESETS.get(index) {
            motion.set_spring(*spring);
        }
        motion.set_target(target / 100.0);
        Box::new(Md3MotionView::new(MotionKind::Spring, motion))
    })
    .select("Preset", &labels, preset)
    .slider(tr("Target (%)"), 0.0, 100.0, target)
    .code(move || {
        let (index, target) = key();
        let name = SPRING_PRESETS.get(index).map_or("DefaultSpatial", |p| p.2);
        format!(
            "let motion = MotionController::default();\nmotion.set_spring(SpringPreset::{name});\nmotion.set_target({:.2});\nlet view = Md3MotionView::new(MotionKind::Spring, motion);",
            target / 100.0
        )
    })
    .build()
}

/// Curves playground: interpolation curve and motion target.
pub fn build_curves_playground() -> Box<dyn Widget> {
    let curve = Signal::new(0usize);
    let target = Signal::new(100.0f32);
    let key = move || {
        (
            curve.try_get().unwrap_or(0),
            target.try_get().unwrap_or(100.0),
        )
    };
    let labels = CURVE_PRESETS.map(|(label, _, _)| label);
    Playground::new(key, |&(index, target)| {
        let motion = MotionController::default();
        if let Some((_, value, _)) = CURVE_PRESETS.get(index) {
            motion.set_curve(*value);
        }
        motion.set_target(target / 100.0);
        Box::new(Md3MotionView::new(MotionKind::Curve, motion))
    })
    .select(tr("Curve"), &labels, curve)
    .slider(tr("Target (%)"), 0.0, 100.0, target)
    .code(move || {
        let (index, target) = key();
        let name = CURVE_PRESETS.get(index).map_or("Emphasized", |p| p.2);
        format!(
            "let motion = MotionController::default();\nmotion.set_curve(MotionCurve::{name});\nmotion.set_target({:.2});\nlet view = Md3MotionView::new(MotionKind::Curve, motion);",
            target / 100.0
        )
    })
    .build()
}

/// Ripple playground: reduced motion on or off.
pub fn build_ripple_playground() -> Box<dyn Widget> {
    let reduced = Signal::new(false);
    let key = move || reduced.try_get().unwrap_or(false);
    Playground::new(key, |&reduced| {
        let motion = MotionController::default();
        motion.set_reduced_motion(reduced);
        Box::new(Md3MotionView::new(MotionKind::Ripple, motion))
    })
    .switch(tr("Reduce motion"), reduced)
    .code(move || {
        format!(
            "let motion = MotionController::default();\nmotion.set_reduced_motion({});\nlet surface = Md3MotionView::new(MotionKind::Ripple, motion);",
            key()
        )
    })
    .build()
}

/// Morph playground: progress of the shape target.
pub fn build_morph_playground() -> Box<dyn Widget> {
    let target = Signal::new(100.0f32);
    let key = move || target.try_get().unwrap_or(100.0);
    Playground::new(key, |&target| {
        let motion = MotionController::default();
        motion.set_target(target / 100.0);
        Box::new(Md3MotionView::new(MotionKind::Morph, motion))
    })
    .slider(tr("Target (%)"), 0.0, 100.0, target)
    .code(move || {
        format!(
            "let motion = MotionController::default();\nmotion.set_target({:.2});\nlet view = Md3MotionView::new(MotionKind::Morph, motion);",
            key() / 100.0
        )
    })
    .build()
}

/// Transitions playground: disabling the real controls.
pub fn build_transitions_playground() -> Box<dyn Widget> {
    let disabled = Signal::new(false);
    let key = move || disabled.try_get().unwrap_or(false);
    Playground::new(key, |&disabled| {
        let mut controls = wrap_row(8.0);
        controls.add_child(
            Md3Switch::new(false)
                .with_label("Switch")
                .with_disabled(disabled),
        );
        controls.add_child(
            Md3Checkbox::new(CheckState::Unchecked)
                .with_label("Checkbox")
                .with_disabled(disabled),
        );
        controls.add_child(
            Md3Button::new(tr("Press"), ButtonVariant::Filled).with_disabled(disabled),
        );
        Box::new(controls)
    })
    .switch(tr("Disabled"), disabled)
    .code(move || {
        let state = key();
        format!(
            "let switch = Md3Switch::new(false).with_disabled({state});\nlet checkbox = Md3Checkbox::new(CheckState::Unchecked).with_disabled({state});\nlet button = Md3Button::new(\"Press\", ButtonVariant::Filled).with_disabled({state});"
        )
    })
    .build()
}

pub fn build_transitions_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Md3Text::new(tr(
        "Interact with the real widgets: switch, checkbox and button.",
    )));
    let mut controls = wrap_row(8.0);
    controls.add_child(Md3Switch::new(false).with_label("Switch"));
    controls.add_child(Md3Checkbox::new(CheckState::Unchecked).with_label("Checkbox"));
    controls.add_child(Md3Button::new(tr("Press"), ButtonVariant::Filled));
    col.add_child(section(tr("Controls"), "", controls));
    Box::new(col)
}
pub const PAGE_SPRINGS: Page = Page::new("springs",build_springs_demo,GallerySection::Animations,"Physics and curves","Springs","Six physical spring presets applied to a motion target.","let motion = MotionController::default();\nmotion.set_spring(SpringPreset::DefaultSpatial);\nmotion.set_target(1.0);\nlet view = Md3MotionView::new(MotionKind::Spring, motion);").with_playground(build_springs_playground);

pub const PAGE_CURVES: Page = Page::new("curves",build_curves_demo,GallerySection::Animations,"Physics and curves","Curves","Interpolation presets in motion, each with its own curve.","let motion = MotionController::default();\nmotion.set_curve(MotionCurve::Emphasized);\nlet view = Md3MotionView::new(MotionKind::Curve, motion);").with_playground(build_curves_playground);

pub const PAGE_RIPPLE: Page = Page::new("ripple",build_ripple_demo,GallerySection::Animations,"States and shapes","Ripple","A touch wave generated by the surface with the Ripple kind of the motion engine.","let motion = MotionController::default();\nlet surface = Md3MotionView::new(MotionKind::Ripple, motion);").with_playground(build_ripple_playground);

pub const PAGE_MORPH: Page = Page::new("morph",build_morph_demo,GallerySection::Animations,"States and shapes","Morph","The engine path is drawn while the progress advances.","let motion = MotionController::default();\nmotion.set_target(1.0);\nlet view = Md3MotionView::new(MotionKind::Morph, motion);").with_playground(build_morph_playground);

pub const PAGE_CAROUSEL: Page = Page::new("carousel",build_carousel_demo,GallerySection::Animations,"States and shapes","Carousel","Keylines computed by the engine during the scroll.","let controller = CarouselController::default();\nlet view = Md3Carousel::new(pages, controller.clone()).with_page_width(260.0);\ncontroller.select(3);").with_playground(build_carousel_playground);

pub const PAGE_TRANSITIONS: Page = Page::new(
    "transitions",
    build_transitions_demo,
    GallerySection::Animations,
    "States and shapes",
    "Interaction states",
    "Switch and checkbox with the transitions between interaction states.",
    "let switch = Md3Switch::new(false);\nlet checkbox = Md3Checkbox::new(CheckState::Unchecked);",
)
.with_playground(build_transitions_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn motion_playgrounds_build_and_lay_out() {
        let builds: [fn() -> Box<dyn Widget>; 5] = [
            build_springs_playground,
            build_curves_playground,
            build_ripple_playground,
            build_morph_playground,
            build_transitions_playground,
        ];
        for build in builds {
            let mut root = build();
            let mut frame = Frame::default();
            frame.draw(&mut root);
            assert!(frame.text.iter().any(|t| t.text == "Properties"));
        }
    }
}
