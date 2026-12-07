//! "Keyframes and cascade": a ball with stops and a 5x5 grid in stagger.
use super::stage::{action, animated_block, track};
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section, Playground};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const ORIGINS: [(&str, StaggerFrom); 5] = [
    ("From start", StaggerFrom::Start),
    ("From end", StaggerFrom::End),
    ("From center", StaggerFrom::Center),
    ("From edges", StaggerFrom::Edges),
    ("Random order", StaggerFrom::Random(7)),
];

fn grid_of(props: &[MotionProps]) -> FlexContainer {
    let mut grid = wrap_row(6.0);
    grid.style = grid
        .style
        .with_width(CssValue::Dp(5.0 * 40.0 + 4.0 * 6.0 + 2.0));
    for item in props {
        grid.add_child(animated_block(
            item,
            40.0,
            40.0,
            iron_engine_ui::design::app_style::FillRole::Secondary,
        ));
    }
    grid
}

fn play_grid(scope: &MotionScope, props: &[MotionProps], from: StaggerFrom, each: f32) {
    scope.clear_finished();
    let delays = Stagger::each(each)
        .with_from(from)
        .with_grid(5)
        .delays(props.len());
    for (item, delay) in props.iter().zip(delays) {
        for value in [&item.scale_x, &item.scale_y] {
            scope.add(
                value
                    .from_to(0.2, 1.0)
                    .with_duration(0.4)
                    .with_delay(delay)
                    .with_ease(Ease::back_out()),
            );
        }
        scope.add(
            item.opacity
                .from_to(0.2, 1.0)
                .with_duration(0.4)
                .with_delay(delay),
        );
    }
}

pub fn build_keyframes_demo() -> Box<dyn Widget> {
    let scope = MotionScope::new();
    let ball = MotionProps::new();
    let player = scope.clone();
    let target = ball.y.signal();
    let bounce = action(tr("Bounce"), move || {
        player.clear_finished();
        let stops = Keyframes::percent([
            (0.0, 0.0f32),
            (30.0, 60.0),
            (55.0, 8.0),
            (80.0, 60.0),
            (100.0, 0.0),
        ])
        .with_ease_each(Ease::sine_in_out());
        player.add(
            Tween::keyframes(stops)
                .with_duration(1.2)
                .with_target(move |value: &f32| target.set(*value)),
        );
    });
    let props: Vec<MotionProps> = (0..25).map(|_| MotionProps::new()).collect();
    let grid = grid_of(&props);
    let mut buttons = wrap_row(8.0);
    for (name, from) in ORIGINS {
        let player = scope.clone();
        let props = props.clone();
        buttons.add_child(action(tr(name), move || {
            play_grid(&player, &props, from, 0.06)
        }));
    }
    let mut page = column(16.0);
    let mut stage = column(8.0);
    stage.add_child(bounce);
    stage.add_child(track(
        100.0,
        animated_block(
            &ball,
            40.0,
            40.0,
            iron_engine_ui::design::app_style::FillRole::Primary,
        ),
    ));
    page.add_child(section(
        tr("Keyframes"),
        tr("Stops in percent with a curve on each segment."),
        stage,
    ));
    let mut cascade = column(8.0);
    cascade.add_child(buttons);
    cascade.add_child(grid);
    page.add_child(section(
        tr("Cascade on a grid"),
        tr("The delay comes from the distance to the origin."),
        cascade,
    ));
    Box::new(scope.view(page))
}

pub fn build_keyframes_playground() -> Box<dyn Widget> {
    let origin = Signal::new(2usize);
    let each = Signal::new(0.06f32);
    let key = move || {
        (
            origin.try_get().unwrap_or(0),
            each.try_get().unwrap_or(0.06),
        )
    };
    let names = ORIGINS.map(|(name, _)| tr(name));
    Playground::new(key, |&(index, each)| {
        let from = ORIGINS.get(index).map_or(StaggerFrom::Start, |o| o.1);
        let scope = MotionScope::new();
        let props: Vec<MotionProps> = (0..25).map(|_| MotionProps::new()).collect();
        let mut col = column(12.0);
        col.add_child(grid_of(&props));
        let player = scope.clone();
        col.add_child(action(tr("Play"), move || play_grid(&player, &props, from, each)));
        Box::new(scope.view(col))
    })
    .select(tr("Origin"), &names, origin)
    .slider(tr("Delay per step (s)"), 0.0, 0.2, each)
    .code(move || {
        let (index, each) = key();
        let name = ["Start", "End", "Center", "Edges", "Random(7)"]
            .get(index)
            .copied()
            .unwrap_or("Start");
        format!(
            "let delays = Stagger::each({each:.2}).with_from(StaggerFrom::{name}).with_grid(5).delays(25);"
        )
    })
    .build()
}

pub const PAGE: Page = Page::new(
    "anim_keyframes",
    build_keyframes_demo,
    GallerySection::Animations,
    "Choreography",
    "Keyframes and cascade",
    "Stops with their own curve and a 5×5 grid that enters in a cascade from several origins.",
    "let stops = Keyframes::percent([(0.0, 0.0f32), (30.0, 60.0), (100.0, 0.0)]);\nscope.add(Tween::keyframes(stops).with_duration(1.2).with_target(move |v: &f32| y.set(*v)));\nlet delays = Stagger::each(0.06).with_from(StaggerFrom::Center).with_grid(5).delays(25);",
)
.with_playground(build_keyframes_playground);
