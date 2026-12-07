//! "Tween and timeline": a timeline with labels that buttons, a slider, the
//! inspector and the MCP tools all drive.
use super::stage::{action, animated_block, animation_id, track};
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

/// Name the timeline has in the inspector and in `animation_list`.
pub const NAME: &str = "gallery-timeline";

fn build_timeline(props: &MotionProps) -> Timeline {
    let mut line = Timeline::new().with_paused(true).with(
        props
            .x
            .from_to(0.0, 240.0)
            .with_duration(2.0)
            .with_ease(Ease::linear()),
        At::Start,
    );
    line = line.with(
        props
            .rotation
            .from_to(0.0, std::f32::consts::TAU)
            .with_duration(1.0)
            .with_ease(Ease::cubic_in_out()),
        At::Time(1.0),
    );
    line.label("start", 0.0);
    line.label("middle", 1.0);
    line.label("end", 2.0);
    line
}

fn with_timeline(run: impl Fn(u64) + 'static) -> impl Fn() + 'static {
    move || {
        if let Some(id) = animation_id(NAME) {
            run(id);
        }
    }
}

pub fn build_timeline_demo() -> Box<dyn Widget> {
    let scope = MotionScope::new();
    let props = MotionProps::new();
    scope.add_named(NAME, build_timeline(&props));

    let x = props.x.signal();
    let readout = Md3Text::new(Prop::derived(move || {
        let value = x.try_get().unwrap_or(0.0).round() as i32;
        if is_pt() {
            format!("Posição: {value}")
        } else {
            format!("Position: {value}")
        }
    }));

    let mut transport = wrap_row(8.0);
    transport.add_child(action(
        tr("Play"),
        with_timeline(|id| {
            let finished = list_animations(true)
                .iter()
                .any(|a| a.id == id && a.time >= a.duration);
            if finished {
                seek_animation(id, 0.0);
            }
            set_animation_paused(id, false);
        }),
    ));
    transport.add_child(action(
        tr("Pause"),
        with_timeline(|id| {
            set_animation_paused(id, true);
        }),
    ));
    // The label keys are ids of the timeline; only the button text is translated.
    for (label, text) in [
        ("start", tr("start")),
        ("middle", tr("middle")),
        ("end", tr("end")),
    ] {
        transport.add_child(action(
            text,
            with_timeline(move |id| {
                seek_animation_label(id, label);
            }),
        ));
    }
    let mut speeds = wrap_row(8.0);
    for (name, speed) in [("0.5x", 0.5), ("1x", 1.0), ("2x", 2.0)] {
        speeds.add_child(action(
            tr(name),
            with_timeline(move |id| {
                set_animation_speed(id, speed);
            }),
        ));
    }
    let scrub = Md3Slider::new(tr("Progress"), 0.0, 2.0, 0.0).with_on_change(move |time| {
        if let Some(id) = animation_id(NAME) {
            set_animation_paused(id, true);
            seek_animation(id, time);
        }
    });

    let mut page = column(16.0);
    page.add_child(section(
        tr("Timeline with labels"),
        tr("Open the inspector (F12, then F9 until Animations) to control the same timeline."),
        track(
            64.0,
            animated_block(
                &props,
                64.0,
                64.0,
                iron_engine_ui::design::app_style::FillRole::Tertiary,
            ),
        ),
    ));
    page.add_child(readout);
    page.add_child(transport);
    page.add_child(speeds);
    page.add_child(scrub);
    Box::new(scope.view(page))
}

pub const PAGE: Page = Page::new(
    "anim_timeline",
    build_timeline_demo,
    GallerySection::Animations,
    "Choreography",
    "Tween and timeline",
    "A sequence with labels, speed and seek, driven by buttons, the inspector or MCP.",
    "let mut line = Timeline::new().with_paused(true)\n    .with(props.x.from_to(0.0, 240.0).with_duration(2.0).with_ease(Ease::linear()), At::Start)\n    .with(props.rotation.from_to(0.0, TAU).with_duration(1.0), At::Time(1.0));\nline.label(\"middle\", 1.0);\nscope.add_named(\"gallery-timeline\", line);\n// Anywhere on the UI thread:\nlet id = list_animations(true).iter().find(|a| a.name == \"gallery-timeline\").map(|a| a.id);\nseek_animation_label(id.unwrap_or(0), \"middle\");",
);
