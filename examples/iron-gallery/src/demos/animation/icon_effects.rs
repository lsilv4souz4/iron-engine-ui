//! "Animated icons": one effect per button, states that fill or draw an icon,
//! and text whose weight moves.
use super::stage::action;
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::layout::AlignItems;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::text::opentype::FontVariations;
use md3_icons::Md3IconPaths;

const EFFECTS: [(IconEffect, &str, &str); 6] = [
    (IconEffect::Bounce, "Bounce", Md3IconPaths::FAVORITE),
    (IconEffect::Pulse, "Pulse", Md3IconPaths::INFO),
    (IconEffect::Wiggle, "Wiggle", Md3IconPaths::EDIT),
    (IconEffect::Rotate, "Rotate", Md3IconPaths::SETTINGS),
    (IconEffect::Breathe, "Breathe", Md3IconPaths::HOME),
    (IconEffect::Sweep, "Light up", Md3IconPaths::SHARE),
];

fn icon(path: &'static str) -> Md3Icon {
    Md3Icon::from_path(path).with_size(40.0)
}

fn cell(view: impl Widget + 'static, button: Md3Button) -> FlexContainer {
    let mut col = column(12.0);
    col.style = col
        .style
        .with_width(CssValue::Dp(148.0))
        .with_align_items(AlignItems::Center);
    col.with_child(view).with_child(button)
}

pub fn build_icon_effects_demo() -> Box<dyn Widget> {
    let mut once = wrap_row(16.0);
    for (effect, name, path) in EFFECTS {
        let plays = Signal::new(0u32);
        let view = Md3IconMotion::new(icon(path), effect).on_change(move || plays.get());
        once.add_child(cell(
            view,
            action(tr(name), move || plays.set(plays.get() + 1)),
        ));
    }

    let on = Signal::new(true);
    let shown = move || on.get();
    let mut states = wrap_row(16.0);
    states.add_child(cell(
        Md3IconMotion::new(icon(Md3IconPaths::FAVORITE), IconEffect::Draw).while_active(shown),
        action(tr("Draw"), move || on.set(!on.get())),
    ));
    if let Some(symbol) = md3_icons::find_symbol("favorite") {
        states.add_child(cell(
            Md3IconMotion::new(
                Md3Icon::from_symbol(symbol).with_size(40.0),
                IconEffect::Fill,
            )
            .while_active(shown),
            action(tr("Fill"), move || on.set(!on.get())),
        ));
    }
    let saved = Signal::new(false);
    let mut save = Md3IconButton::new(Md3IconPaths::FAVORITE, tr("Favorite")).with_selected(saved);
    save.selected_icon = Some(Md3IconPaths::CHECK);
    states.add_child(cell(
        Md3IconMotion::new(save, IconEffect::Replace).on_change(move || saved.get()),
        action(tr("Change into"), move || saved.set(!saved.get())),
    ));
    let busy = Signal::new(false);
    states.add_child(cell(
        Md3IconMotion::new(icon(Md3IconPaths::SETTINGS), IconEffect::Rotate)
            .while_active(move || busy.get()),
        action(tr("Keep turning"), move || busy.set(!busy.get())),
    ));

    let scope = MotionScope::new();
    let axes = Signal::new(FontVariations::new().weight(400.0));
    let heavy = Signal::new(false);
    let player = scope.clone();
    let mut weight = column(12.0);
    weight.add_child(action(tr("Change the weight"), move || {
        heavy.set(!heavy.get());
        let end = if heavy.get() { 800.0 } else { 400.0 };
        player.clear_finished();
        player.add(
            Tween::from_to(axes.get(), FontVariations::new().weight(end))
                .with_duration(0.4)
                .with_ease(Ease::emphasized())
                .with_target(move |value: &FontVariations| axes.set(*value)),
        );
    }));
    weight.add_child(
        Md3Text::new(tr("The weight of this line moves"))
            .with_font_size(24, 32.0)
            .with_font_variations(axes),
    );

    let sent = Signal::new(0u32);
    let phases = [
        Phase::new().with_duration(0.35),
        Phase::new().with_scale(0.8).with_duration(0.12),
        Phase::new()
            .with_offset(0.0, -24.0)
            .with_scale(1.2)
            .with_rotation(-0.2),
    ];
    let mut told = wrap_row(16.0);
    told.add_child(cell(
        Md3PhaseMotion::new(icon(Md3IconPaths::SHARE), phases).on_change(move || sent.get()),
        action(tr("Send"), move || sent.set(sent.get() + 1)),
    ));

    let mut page = column(16.0);
    page.add_child(section(
        tr("One run per change"),
        tr("The icon moves; its button, label and touch area stay put."),
        once,
    ));
    page.add_child(section(
        tr("While a state lasts"),
        tr("Draw and fill follow the state; turning repeats until it ends."),
        states,
    ));
    page.add_child(section(
        tr("Motion in phases"),
        tr("Pulls back, jumps and lands: a list of phases for any component."),
        told,
    ));
    page.add_child(section(tr("Font axes"), "", weight));
    Box::new(scope.view(page))
}

pub const PAGE: Page = Page::new(
    "anim_icons",
    build_icon_effects_demo,
    GallerySection::Animations,
    "Choreography",
    "Animated icons",
    "Icons that bounce, turn, light up, fill, draw themselves or change into another.",
    "let likes = Signal::new(0);\nlet heart = Md3IconMotion::new(Md3Icon::from_path(HEART), IconEffect::Bounce)\n    .on_change(move || likes.get());\n\nlet sync = Md3IconMotion::new(Md3Icon::from_path(SYNC), IconEffect::Rotate)\n    .while_active(move || syncing.get());",
);
