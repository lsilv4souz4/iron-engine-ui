//! "Vector paths": drawing a line, following it and morphing a shape.
//! Each stage repaints only while its progress signal changes.
use super::stage::{action, PathLeaf};
use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

const SIZE: [f32; 2] = [320.0, 110.0];

fn wave() -> Path2D {
    let mut path = Path2D::new();
    path.move_to(12.0, 55.0)
        .cubic_to(70.0, -30.0, 110.0, 140.0, 160.0, 55.0)
        .cubic_to(210.0, -30.0, 250.0, 140.0, 308.0, 55.0);
    path
}

fn square() -> Path2D {
    let mut path = Path2D::new();
    path.move_to(120.0, 15.0)
        .line_to(200.0, 15.0)
        .line_to(200.0, 95.0)
        .line_to(120.0, 95.0)
        .close();
    path
}

fn circle() -> Path2D {
    let mut path = Path2D::new();
    path.arc(160.0, 55.0, 45.0, 0.0, std::f32::consts::TAU)
        .close();
    path
}

fn play(scope: &MotionScope, progress: Signal<f32>, seconds: f32, ease: Ease) {
    scope.clear_finished();
    scope.add(
        Tween::from_to(0.0f32, 1.0)
            .with_duration(seconds)
            .with_ease(ease)
            .with_target(move |value: &f32| progress.set(*value)),
    );
}

pub fn build_vector_demo() -> Box<dyn Widget> {
    let scope = MotionScope::new();
    let trimmed = Signal::new(1.0f32);
    let followed = Signal::new(0.0f32);
    let morphed = Signal::new(0.0f32);

    let line = wave();
    let measure = PathMeasure::new(&line);
    let trim_stage = PathLeaf::new(SIZE, trimmed, move |p| {
        let mut out = Path2D::new();
        PathTrim::new(0.0, p).write(&measure, &mut out);
        (out, None)
    });
    let route = MotionPath::new(&line).with_auto_rotate(true);
    let follow_stage = PathLeaf::new(SIZE, followed, move |p| {
        let pose = route.pose_at(p);
        (line.clone(), Some([pose.x, pose.y, pose.rotation]))
    });
    let morph = PathMorph::new(&square(), &circle());
    let morph_stage = PathLeaf::new(SIZE, morphed, move |p| (morph.at(p), None));

    let mut page = column(16.0);
    let mut add =
        |title: &str, note: &str, button: &str, signal: Signal<f32>, ease: Ease, view: PathLeaf| {
            let player = scope.clone();
            let mut col = column(8.0);
            col.add_child(action(button, move || {
                play(&player, signal, 1.2, ease.clone())
            }));
            col.add_child(view);
            page.add_child(section(title, note, col));
        };
    add(
        tr("Trim the stroke"),
        tr("The end of the visible part moves along the length."),
        tr("Draw"),
        trimmed,
        Ease::cubic_in_out(),
        trim_stage,
    );
    add(
        tr("Follow a path"),
        tr("The arrow turns with the tangent of the curve."),
        tr("Travel"),
        followed,
        Ease::sine_in_out(),
        follow_stage,
    );
    add(
        tr("Change shape"),
        tr("The square becomes a circle without crossing itself."),
        tr("Transform"),
        morphed,
        Ease::emphasized(),
        morph_stage,
    );
    Box::new(scope.view(page))
}

pub const PAGE: Page = Page::new(
    "anim_vector",
    build_vector_demo,
    GallerySection::Animations,
    "Choreography",
    "Vector paths",
    "Draw a line step by step, follow a curve with rotation and morph shapes.",
    "let measure = PathMeasure::new(&path);\nlet mut visible = Path2D::new();\nPathTrim::new(0.0, progress).write(&measure, &mut visible);\n\nlet route = MotionPath::new(&path).with_auto_rotate(true);\nlet pose = route.pose_at(progress);\n\nlet morph = PathMorph::new(&square, &circle);\nlet shape = morph.at(progress);",
);
