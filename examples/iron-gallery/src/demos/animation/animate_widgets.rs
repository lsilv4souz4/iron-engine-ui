//! "Animated components": properties of a real card and a button's color.
use super::stage::action;
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

fn toggle(scope: &MotionScope, value: &MotionValue<f32>, rest: f32, moved: f32) {
    scope.clear_finished();
    let end = if value.get() == moved { rest } else { moved };
    scope.add(
        value
            .to(end)
            .with_duration(0.4)
            .with_ease(Ease::cubic_out()),
    );
}

pub fn build_animate_demo() -> Box<dyn Widget> {
    let scope = MotionScope::new();
    let props = MotionProps::new();
    props.width.signal().set(200.0);
    let card = Md3Animated::new(
        props.clone(),
        Md3Card::new(CardVariant::Filled)
            .with_child(Md3Text::new(tr("A real card")))
            .with_child(Md3Button::new(tr("Still clickable"), ButtonVariant::Filled)),
    )
    .with_layout_style(FlexDivStyle::col().with_flex_shrink(0.0));
    let color = MotionValue::new(Argb::from_rgb(103, 80, 164));
    let painted = Md3Button::new(tr("Only the background changes"), ButtonVariant::Filled)
        .with_container_color(&color);

    let mut buttons = wrap_row(8.0);
    let add = |buttons: &mut FlexContainer, name: &str, run: Box<dyn Fn()>| {
        buttons.add_child(action(name, run));
    };
    for (name, value, rest, moved) in [
        ("Move", props.x.clone(), 0.0, 120.0),
        ("Rotate", props.rotation.clone(), 0.0, 0.4),
        ("Scale", props.scale_x.clone(), 1.0, 0.7),
        ("Fade", props.opacity.clone(), 1.0, 0.3),
        ("Width (layout)", props.width.clone(), 200.0, 320.0),
    ] {
        let player = scope.clone();
        add(
            &mut buttons,
            tr(name),
            Box::new(move || toggle(&player, &value, rest, moved)),
        );
    }
    let player = scope.clone();
    let reveal = props.reveal.clone();
    add(
        &mut buttons,
        tr("Reveal"),
        Box::new(move || {
            player.clear_finished();
            player.add(
                reveal
                    .from_to([0.0, 0.0, 1.0, 0.0], [0.0; 4])
                    .with_duration(0.6),
            );
        }),
    );
    let player = scope.clone();
    let filter = props.filter.clone();
    add(
        &mut buttons,
        tr("Blur"),
        Box::new(move || {
            player.clear_finished();
            let end = if filter.get().blur > 0.0 { 0.0 } else { 6.0 };
            player.add(
                filter
                    .to(MotionFilter {
                        blur: end,
                        ..MotionFilter::default()
                    })
                    .with_duration(0.4),
            );
        }),
    );
    let player = scope.clone();
    let tint = color.clone();
    add(
        &mut buttons,
        tr("Change color"),
        Box::new(move || {
            player.clear_finished();
            let teal = Argb::from_rgb(0, 106, 106);
            let purple = Argb::from_rgb(103, 80, 164);
            let end = if tint.get() == teal { purple } else { teal };
            player.add(tint.to(end).with_duration(0.3));
        }),
    );
    let player = scope.clone();
    add(
        &mut buttons,
        tr("Undo all"),
        Box::new(move || player.revert()),
    );

    let mut page = column(16.0);
    page.add_child(section(
        tr("Properties bound to signals"),
        tr("Position, scale, rotation and opacity only repaint; width lays out again."),
        buttons,
    ));
    let mut stage = column(16.0);
    stage.style = stage.style.with_height(CssValue::Dp(200.0));
    stage.add_child(card);
    stage.add_child(painted);
    page.add_child(stage);
    Box::new(scope.view(page))
}

pub const PAGE: Page = Page::new(
    "anim_components",
    build_animate_demo,
    GallerySection::Animations,
    "Choreography",
    "Animated components",
    "Position, scale, size, clip, filter and color on real components, with a scope that undoes them.",
    "let props = MotionProps::new();\nlet card = Md3Animated::new(props.clone(), content);\nlet color = MotionValue::new(Argb::from_rgb(103, 80, 164));\nlet button = Md3Button::new(\"Save\", ButtonVariant::Filled).with_container_color(&color);\nlet scope = MotionScope::new();\nscope.add(props.x.to(120.0).with_duration(0.4));\nscope.add(color.to(Argb::from_rgb(0, 106, 106)).with_duration(0.3));",
);
