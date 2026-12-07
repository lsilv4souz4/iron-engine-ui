//! "Curve catalog": the same trip with each curve, side by side.
use super::stage::{action, animated_block, track};
use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section, Playground};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const TRIP: f32 = 260.0;

type MakeEase = fn() -> Ease;

const CURVES: [(&str, MakeEase); 10] = [
    ("linear", Ease::linear),
    ("cubic_out", Ease::cubic_out),
    ("quint_in_out", Ease::quint_in_out),
    ("sine_in_out", Ease::sine_in_out),
    ("expo_out", Ease::expo_out),
    ("circ_out", Ease::circ_out),
    ("back_out", Ease::back_out),
    ("elastic_out", Ease::elastic_out),
    ("bounce_out", Ease::bounce_out),
    ("emphasized", Ease::emphasized),
];

fn lane(name: &str, props: &MotionProps) -> FlexContainer {
    let mut lane = column(4.0);
    lane.add_child(Md3Text::new(name));
    lane.add_child(track(
        28.0,
        animated_block(
            props,
            28.0,
            28.0,
            iron_engine_ui::design::app_style::FillRole::Primary,
        ),
    ));
    lane
}

pub fn build_curves_demo() -> Box<dyn Widget> {
    let scope = MotionScope::new();
    let mut lanes = column(8.0);
    let mut all = Vec::new();
    for (name, ease) in CURVES {
        let props = MotionProps::new();
        lanes.add_child(lane(name, &props));
        all.push((props, ease));
    }
    let player = scope.clone();
    let mut page = column(16.0);
    page.add_child(action(tr("Play"), move || {
        player.clear_finished();
        for (props, ease) in &all {
            player.add(
                props
                    .x
                    .from_to(0.0, TRIP)
                    .with_duration(1.2)
                    .with_ease(ease()),
            );
        }
    }));
    page.add_child(section(
        tr("The same trip on each curve"),
        tr("Curves that overshoot go past the end and come back."),
        lanes,
    ));
    Box::new(scope.view(page))
}

pub fn build_curves_playground() -> Box<dyn Widget> {
    let curve = Signal::new(1usize);
    let seconds = Signal::new(1.0f32);
    let key = move || {
        (
            curve.try_get().unwrap_or(0),
            seconds.try_get().unwrap_or(1.0),
        )
    };
    let names = CURVES.map(|(name, _)| name);
    Playground::new(key, |&(index, seconds)| {
        let (name, ease) = CURVES.get(index).copied().unwrap_or(CURVES[0]);
        let scope = MotionScope::new();
        let props = MotionProps::new();
        let mut col = column(12.0);
        col.add_child(lane(name, &props));
        let player = scope.clone();
        col.add_child(action(tr("Play"), move || {
            player.clear_finished();
            player.add(
                props
                    .x
                    .from_to(0.0, TRIP)
                    .with_duration(seconds)
                    .with_ease(ease()),
            );
        }));
        Box::new(scope.view(col))
    })
    .select(tr("Curve"), &names, curve)
    .slider(tr("Duration (s)"), 0.2, 3.0, seconds)
    .code(move || {
        let (index, seconds) = key();
        let name = CURVES.get(index).map_or("linear", |c| c.0);
        format!(
            "scope.add(props.x.from_to(0.0, {TRIP:.0}.0).with_duration({seconds:.1}).with_ease(Ease::{name}()));"
        )
    })
    .build()
}

pub const PAGE: Page = Page::new(
    "anim_curves",
    build_curves_demo,
    GallerySection::Animations,
    "Choreography",
    "Curve catalog",
    "The same trip on ten classic and Material 3 curves, side by side.",
    "let scope = MotionScope::new();\nlet props = MotionProps::new();\nlet view = scope.view(Md3Animated::new(props.clone(), content));\nscope.add(props.x.from_to(0.0, 260.0).with_duration(1.2).with_ease(Ease::bounce_out()));",
)
.with_playground(build_curves_playground);
