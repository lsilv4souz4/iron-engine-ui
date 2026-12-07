//! "Tied to scroll": a progress bar that follows the scroll and a card that
//! fades in as it enters the viewport. Nothing runs while the scroll is still.
use super::stage::{animated_block, block};
use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const BAR: f32 = 320.0;

pub fn build_scroll_demo() -> Box<dyn Widget> {
    let scope = MotionScope::new();
    let state = ScrollState::new();

    let bar = MotionProps::new();
    bar.width.signal().set(BAR);
    let progress = ScrollTimeline::new(&state).with_animation(
        bar.scale_x
            .from_to(0.0, 1.0)
            .with_duration(1.0)
            .with_ease(Ease::linear()),
    );
    scope.drive(&progress);

    let card = MotionProps::new();
    let target = Md3Animated::new(
        card.clone(),
        block(
            280.0,
            120.0,
            iron_engine_ui::design::app_style::FillRole::Tertiary,
        ),
    )
    .with_layout_style(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(280.0))
            .with_height(CssValue::Dp(120.0))
            .with_flex_shrink(0.0),
    );
    let enter = ViewTimeline::new(&state)
        .with_target(target.id())
        .with_view_range(ViewRange::Entry)
        .with_animation(card.opacity.from_to(0.0, 1.0).with_duration(1.0));
    scope.drive(&enter);

    let mut content = column(16.0);
    content.style = content.style.with_padding_all(16.0);
    content.add_child(Md3Text::new(tr("Scroll this area to move the bar.")));
    content.add_child(block(
        280.0,
        420.0,
        iron_engine_ui::design::app_style::FillRole::ContainerHighest,
    ));
    content.add_child(target);
    content.add_child(block(
        280.0,
        320.0,
        iron_engine_ui::design::app_style::FillRole::ContainerHighest,
    ));
    let mut scroller = Md3ScrollView::new(content).with_state(state);
    scroller.style = FlexDivStyle::col()
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(320.0))
        .with_flex_shrink(0.0);

    let mut stage = column(8.0);
    stage.add_child(
        animated_block(
            &bar,
            BAR,
            8.0,
            iron_engine_ui::design::app_style::FillRole::Primary,
        )
        .with_pivot([0.0, 0.5]),
    );
    stage.add_child(scroller);
    let mut page = column(16.0);
    page.add_child(section(
        tr("Bar and entering the view"),
        tr("The scroll is the clock: when it stops, there is no work."),
        stage,
    ));
    Box::new(scope.view(page))
}

pub const PAGE: Page = Page::new(
    "anim_scroll",
    build_scroll_demo,
    GallerySection::Animations,
    "Choreography",
    "Tied to scroll",
    "The scroll becomes the clock of a progress bar and of a card entering the view.",
    "let state = ScrollState::new();\nlet bar = ScrollTimeline::new(&state)\n    .with_animation(props.scale_x.from_to(0.0, 1.0));\nscope.drive(&bar);\nlet enter = ViewTimeline::new(&state)\n    .with_target(card.id())\n    .with_view_range(ViewRange::Entry)\n    .with_animation(other.opacity.from_to(0.0, 1.0));\nscope.drive(&enter);\nlet area = Md3ScrollView::new(content).with_state(state);",
);
