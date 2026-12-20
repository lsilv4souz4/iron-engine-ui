//! "Text in motion": words that rise, a typewriter and a scramble.
use super::stage::action;
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::text::TextStroke;

const ROLE: TypeRole = TypeRole::TitleLarge;

fn line(text: &str, by: SplitBy) -> TextSplitter {
    TextSplitter::new(text, by).with_role(ROLE)
}

pub fn build_text_demo() -> Box<dyn Widget> {
    let scope = MotionScope::new();

    let words = line(tr("Each word rises in its turn"), SplitBy::Words);
    let player = scope.clone();
    let split = words.clone();
    let rise = action(tr("Rise"), move || {
        player.clear_finished();
        for (i, piece) in split.piece_props().iter().enumerate() {
            let delay = i as f32 * 0.07;
            player.add(piece.y.from(24.0).with_duration(0.4).with_delay(delay));
            player.add(piece.opacity.from(0.0).with_duration(0.4).with_delay(delay));
        }
    });

    let typed = line(tr("The typewriter does not reflow"), SplitBy::Letters);
    let player = scope.clone();
    let splitter = typed.clone();
    let write = action(tr("Write"), move || {
        player.clear_finished();
        player.add(Typewriter::new(&splitter).with_speed(30.0).tween());
    });

    let scrambled = line(tr("Letters that settle into place"), SplitBy::Letters);
    let player = scope.clone();
    let splitter = scrambled.clone();
    let scramble = action(tr("Scramble"), move || {
        player.clear_finished();
        player.add(TextScramble::new(&splitter).with_seed(7).tween());
    });

    let points = Signal::new(198i64);
    let mut counter = column(8.0);
    let mut buttons = wrap_row(8.0);
    for (label, by) in [("+1", 1), ("+25", 25), ("-1", -1)] {
        buttons.add_child(action(label, move || points.set(points.get() + by)));
    }
    counter.add_child(buttons);
    counter.add_child(Md3NumberMotion::new(
        Md3Text::new(Prop::derived(move || points.get().to_string()))
            .with_role(TypeRole::DisplayMedium),
        move || points.get(),
    ));

    let stops = [
        (0.0, Argb::from_rgb(0xff, 0x6a, 0x3d)),
        (0.5, Argb::from_rgb(0xc2, 0x3a, 0xd6)),
        (1.0, Argb::from_rgb(0x2f, 0x6b, 0xff)),
    ];
    let mut painted = column(8.0);
    painted.add_child(
        Md3Text::new(tr("Painted with a gradient"))
            .with_role(TypeRole::DisplaySmall)
            .with_gradient(Gradient::linear(90.0, stops)),
    );
    painted.add_child(
        Md3Text::new(tr("Only the outline"))
            .with_role(TypeRole::DisplaySmall)
            .with_color(Argb(0))
            .with_stroke(TextStroke::new(1.0, stops[2].1.to_linear_f32_rgba())),
    );

    let mut page = column(16.0);
    page.add_child(section(
        tr("Rolling numbers"),
        tr("Only the digits that changed roll, up or down with the value."),
        counter,
    ));
    page.add_child(section(
        tr("Outline and gradient"),
        tr("Any text, in all its lines."),
        painted,
    ));
    for (title, note, view, button) in [
        (
            tr("Words"),
            tr("The screen reader gets the whole sentence, once."),
            words.view(),
            rise,
        ),
        (
            tr("Typewriter"),
            tr("The text is in its final layout from the start."),
            typed.view(),
            write,
        ),
        (
            tr("Scramble"),
            tr("The same seed gives the same letters."),
            scrambled.view(),
            scramble,
        ),
    ] {
        let mut col = column(8.0);
        col.add_child(button);
        col.add_child(view);
        page.add_child(section(title, note, col));
    }
    Box::new(scope.view(page))
}

pub const PAGE: Page = Page::new(
    "anim_text",
    build_text_demo,
    GallerySection::Animations,
    "Choreography",
    "Text in motion",
    "Words in a cascade, typewriter and scramble, with no reflow and no repeats in the screen reader.",
    "let divisao = TextSplitter::new(\"Hello again\", SplitBy::Words);\nlet title = split.view();\nfor (i, piece) in split.piece_props().iter().enumerate() {\n    scope.add(piece.y.from(24.0).with_duration(0.4).with_delay(i as f32 * 0.07));\n}\nscope.add(Typewriter::new(&split).with_speed(30.0).tween());",
);
