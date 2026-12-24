//! "Component transforms": translation, scale, rotation and group opacity moved by a spring.
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("widget_transforms",build_transform_demo,GallerySection::Animations,"Physics and curves","Animated transforms","An interruptible spring on a button, a field and group opacity.","let view = Md3Transform::new(Affine2::IDENTITY, form)\n    .with_motion(controller, TransformPose::default(), target);").with_playground(build_transform_playground);

pub fn build_transform_demo() -> Box<dyn Widget> {
    let motion = MotionController::default();
    // The click counter is a graph signal; the DynamicView below reads it in
    // its key, so a click wakes the host with no polling or flags.
    let owner = Owner::new();
    let clicks = owner.run(|| Signal::new(0u32));
    let card = Md3Card::new(CardVariant::Filled)
        .with_child(Md3Text::new(tr("Real components in motion")))
        .with_child(Md3TextField::new(tr("Type here")))
        .with_child(
            Md3Button::new(tr("Test action"), ButtonVariant::Filled)
                .with_on_click(move || clicks.update(|count| *count += 1)),
        );
    let mut controls = wrap_row(8.0);
    let target = motion.clone();
    controls.add_child(
        Md3Button::new(tr("Reverse target"), ButtonVariant::Tonal)
            .with_on_click(move || target.reverse()),
    );
    let reduced = motion.clone();
    controls.add_child(
        Md3Button::new(tr("Reduced motion"), ButtonVariant::Outlined)
            .with_on_click(move || reduced.set_reduced_motion(!reduced.settings().reduced_motion)),
    );
    let mut stage = FlexContainer::col();
    stage.style = stage
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(300.0));
    stage.style.flex_shrink = 0.0;
    let mut style = FlexDivStyle::col().with_width(CssValue::Dp(280.0));
    style.max_width = CssValue::Percent(85.0);
    style.flex_shrink = 0.0;
    stage.add_child(
        Md3Transform::new(Affine2::IDENTITY, card)
            .with_layout_style(style)
            .with_motion(
                motion.clone(),
                TransformPose {
                    translation: [8.0, 8.0],
                    ..Default::default()
                },
                TransformPose {
                    translation: [40.0, 30.0],
                    scale: [0.9, 0.9],
                    rotation: 0.08,
                    opacity: 0.7,
                    ..Default::default()
                },
            ),
    );
    let mode = motion.clone();
    let status = DynamicView::new(
        move || {
            (
                clicks.try_get().unwrap_or(0),
                mode.settings().reduced_motion,
            )
        },
        |(clicks, reduced)| {
            let text = if is_pt() {
                format!("Ações: {clicks} · movimento reduzido: {reduced}")
            } else {
                format!("Actions: {clicks} · reduced motion: {reduced}")
            };
            vec![Box::new(Md3Text::new(text)) as Box<dyn Widget>]
        },
    );
    let page = crate::template::column(crate::template::GAP_PAGE).with_child(Md3Text::new(tr("Translation, scale, rotation and group opacity. Interrupt the spring, use Tab and keep typing.")))
        .with_child(section(tr("Controls"), "", controls))
        .with_child(section(tr("Components in motion"), "", stage))
        .with_child(section(tr("State"), "", status));
    // The page keeps the owner (and so the counter) alive; unmounting drops both.
    Box::new(StateObserver::new(page, move |_| {
        let _owned = &owner;
    }))
}

/// Transform playground: rotation and scale of the component.
pub fn build_transform_playground() -> Box<dyn Widget> {
    let rotation = Signal::new(0.0f32);
    let scale = Signal::new(100.0f32);
    let key = move || {
        (
            rotation.try_get().unwrap_or(0.0),
            scale.try_get().unwrap_or(100.0),
        )
    };
    Playground::new(key, |&(degrees, percent)| {
        let factor = percent / 100.0;
        let matrix = Affine2::scale(factor, factor).then(Affine2::rotation(degrees.to_radians()));
        let card = Md3Card::new(CardVariant::Filled)
            .with_child(Md3Text::new(tr("Transformed component")));
        Box::new(Md3Transform::new(matrix, card))
    })
    .slider(tr("Rotation (°)"), -45.0, 45.0, rotation)
    .slider(tr("Scale (%)"), 50.0, 150.0, scale)
    .code(move || {
        let (degrees, percent) = key();
        format!(
            "let view = Md3Transform::new(\n    Affine2::scale({:.2}, {:.2}).then(Affine2::rotation({:.4})),\n    card,\n);",
            percent / 100.0,
            percent / 100.0,
            degrees.to_radians()
        )
    })
    .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn transform_playground_builds_and_lays_out() {
        let mut root = build_transform_playground();
        let mut frame = Frame::default();
        frame.draw(&mut root);
        assert!(frame.text.iter().any(|t| t.text == "Properties"));
    }
}
