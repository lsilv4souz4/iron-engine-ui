//! "Text in motion": words that rise, a typewriter and a scramble.
use super::stage::action;
use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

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

    let mut page = column(16.0);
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
