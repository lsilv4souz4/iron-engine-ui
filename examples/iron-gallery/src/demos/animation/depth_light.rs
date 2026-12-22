//! "Depth and light": perspective, flowing gradients, glow, particles, effects the app wrote and vector files.
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{section, text};
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::design::ColorRole;
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new(
    "depth_light",
    build,
    GallerySection::Animations,
    "Physics and curves",
    "Depth and light",
    "Cards in perspective, a flowing gradient, glow, particles, an effect of the app and a vector file.",
    "let card = Md3HoverTilt::new(card);\nlet card = Md3FlipCard::new(front, back, flipped);\nlet hero = Md3MeshGradient::new(MeshGradient::new(3, colors), title).with_drift(0.6);\nlet done = Md3Particles::new(ParticleStyle::confetti(), button).with_burst(sent);\nlet flag = Md3ShaderEffect::new(&wave, text).with_values(vec![6.0]).with_clock(waving);\nlet check = Md3VectorAnimation::new(&VectorAnimation::parse(json)?);",
);

/// The text bends as a flag in the wind.
const WAVE: &str = "fn effect(at: vec2<f32>) -> vec4<f32> {
    let lift = sin(at.x / 18.0 + value(15) * 4.0) * value(0);
    return layer(at + vec2<f32>(0.0, lift));
}";

const DONE: &str = include_str!("../../../assets/animations/done.json");

/// A row that wraps, its items centered on each line.
fn centered_row(gap: f32) -> FlexContainer {
    let mut row = wrap_row(gap);
    row.style.align_items = Some(iron_engine_ui::layout::AlignItems::Center);
    row
}

fn sized(width: f32, height: f32) -> FlexDivStyle {
    let mut style = FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height))
        .with_padding_all(16.0);
    style.flex_shrink = 0.0;
    style
}

fn card(variant: CardVariant, title: &'static str, body: &'static str) -> Md3Card {
    Md3Card::new(variant)
        .with_child(text(tr(title), TypeRole::TitleMedium))
        .with_child(Md3Text::new(tr(body)))
        .with_layout_style(sized(220.0, 130.0))
}

fn perspective() -> FlexContainer {
    let flipped = Signal::new(false);
    let front = card(
        CardVariant::Filled,
        "Front",
        "The card turns over in perspective.",
    );
    let back = card(
        CardVariant::Outlined,
        "Back",
        "Only the side in view answers.",
    );
    centered_row(24.0)
        .with_child(Md3HoverTilt::new(card(
            CardVariant::Elevated,
            "Lean",
            "It leans towards the pointer.",
        )))
        .with_child(Md3FlipCard::new(front, back, flipped))
        .with_child(
            Md3Button::new(tr("Turn over"), ButtonVariant::Tonal)
                .with_on_click(move || flipped.update(|on| *on = !*on)),
        )
}

/// Two palettes over the same grid, so a change flows between them.
fn mesh(night: bool) -> MeshGradient {
    let colors: [[u8; 3]; 9] = if night {
        [
            [18, 20, 60],
            [44, 32, 110],
            [92, 40, 140],
            [16, 60, 110],
            [70, 60, 170],
            [160, 60, 150],
            [10, 90, 120],
            [40, 120, 170],
            [110, 90, 190],
        ]
    } else {
        [
            // Deep enough for the white title on top to stay readable.
            [214, 96, 40],
            [220, 70, 60],
            [200, 50, 110],
            [205, 110, 30],
            [215, 80, 90],
            [160, 60, 160],
            [40, 130, 110],
            [30, 120, 170],
            [100, 90, 200],
        ]
    };
    let mut mesh = MeshGradient::new(3, colors.map(|[r, g, b]| Argb::from_rgb(r, g, b)).to_vec());
    if let Some(middle) = mesh.point_mut(1, 1) {
        middle.position = if night { [0.36, 0.62] } else { [0.6, 0.38] };
    }
    mesh
}

fn gradient() -> FlexContainer {
    let night = Signal::new(false);
    let title = text(tr("Colors flow between the points"), TypeRole::TitleLarge)
        .with_color(Argb::from_rgb(255, 255, 255));
    let mut style = sized(460.0, 180.0);
    style.max_width = CssValue::Percent(100.0);
    centered_row(24.0)
        .with_child(
            Md3MeshGradient::new(Computed::new(move || mesh(night.get())), title)
                .with_corner_radius(24.0)
                .with_layout_style(style),
        )
        .with_child(
            Md3Button::new(tr("Other colors"), ButtonVariant::Tonal)
                .with_on_click(move || night.update(|on| *on = !*on)),
        )
}

fn light() -> FlexContainer {
    let glow = |color: Argb| {
        let mut lamp = FlexContainer::new(sized(96.0, 96.0));
        lamp.set_box_style(Some(
            BoxStyle::new()
                .background(color)
                .corner_radius(48.0)
                .glow(28.0, color),
        ));
        lamp
    };
    let mut row = centered_row(56.0)
        .with_child(glow(Argb::from_rgb(255, 170, 60)))
        .with_child(glow(Argb::from_rgb(90, 200, 250)))
        .with_child(glow(Argb::from_rgb(210, 110, 255)));
    row.style = row.style.with_padding_all(48.0);
    // Light shows on a dark surface.
    row.set_box_style(Some(
        BoxStyle::new()
            .background(Argb::from_rgb(18, 18, 28))
            .corner_radius(24.0),
    ));
    row
}

fn celebration() -> FlexContainer {
    let (sent, snowing) = (Signal::new(0u32), Signal::new(false));
    let send = Md3Button::new(tr("Send order"), ButtonVariant::Filled)
        .with_on_click(move || sent.update(|count| *count += 1));
    let mut style = sized(300.0, 180.0);
    style.justify_content = Some(iron_engine_ui::layout::JustifyContent::Center);
    style.align_items = Some(iron_engine_ui::layout::AlignItems::Center);
    let snow = Md3Switch::new(false)
        .with_label(tr("Snow"))
        .with_on_change(move |on| snowing.set(on));
    centered_row(24.0)
        .with_child(
            Md3Particles::new(
                ParticleStyle::confetti(),
                FlexContainer::new(style.clone()).with_child(send),
            )
            .with_burst(sent),
        )
        .with_child(
            Md3Particles::new(
                ParticleStyle::snow(),
                FlexContainer::new(style).with_child(snow),
            )
            .with_colors(vec![ColorRole::Primary, ColorRole::Tertiary])
            .with_running(snowing),
        )
}

fn drawn() -> FlexContainer {
    let (waving, again) = (Signal::new(false), Signal::new(true));
    let flag = Md3ShaderEffect::new(
        &EffectShader::new(WAVE),
        text(tr("In the wind"), TypeRole::HeadlineMedium),
    )
    .with_values(Computed::new(move || {
        vec![if waving.get() { 6.0 } else { 0.0 }]
    }))
    .with_reach(6.0)
    .with_clock(waving);
    let mut row = centered_row(24.0).with_child(flag).with_child(
        Md3Button::new(tr("Wave"), ButtonVariant::Tonal)
            .with_on_click(move || waving.update(|on| *on = !*on)),
    );
    match VectorAnimation::parse(DONE) {
        Ok(check) => {
            row.add_child(
                Md3VectorAnimation::new(&check)
                    .with_playing(again)
                    .with_repeat(false)
                    .with_label(tr("Done")),
            );
            row.add_child(
                Md3Button::new(tr("Pause or play again"), ButtonVariant::Tonal)
                    .with_on_click(move || again.update(|on| *on = !*on)),
            );
        }
        Err(error) => row.add_child(Md3Text::new(error.to_string())),
    }
    row
}

pub fn build() -> Box<dyn Widget> {
    Box::new(
        FlexContainer::col()
            .with_child(section(
                tr("Perspective"),
                tr("Move the pointer over the first card."),
                perspective(),
            ))
            .with_child(section(
                tr("Flowing gradient"),
                tr("A grid of colored points. A change of palette flows through it."),
                gradient(),
            ))
            .with_child(section(
                tr("Glow"),
                tr("Light added to what is around, not a tinted shadow."),
                light(),
            ))
            .with_child(section(
                tr("Particles"),
                tr("They take two draw calls and stop by themselves. Reduced motion shows none."),
                celebration(),
            ))
            .with_child(section(
                tr("An effect of the app and a vector file"),
                tr("The effect needs the wgpu renderer; with Direct3D 11 the text stays still."),
                drawn(),
            )),
    )
}
