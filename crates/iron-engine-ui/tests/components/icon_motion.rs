//! `Md3IconMotion`: each effect in the middle and at the end, what starts it,
//! what stays put, and reduced motion.
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use iron_engine_ui::core::widget::{RenderOutput, TextDrawCommand};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use std::collections::HashMap;

const HEART: &str = "M4 4h16v16h-16z";
const STAR: &str = "M2 2h20v20h-20z";

fn draw_with(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Vec<PaintCommand> {
    let (mut p, mut t, mut op, mut ot, mut h) = Default::default();
    let (mut scene, mut overlay, mut boxes) = (Vec::new(), Vec::new(), HashMap::new());
    let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut h, &mut boxes);
    out.scene = Some(&mut scene);
    out.overlay_scene = Some(&mut overlay);
    let ctx = CssContext::new(400.0, 300.0);
    let mut engine = LayoutEngine::new();
    render_widget_tree(root, &mut engine, &ctx, theme, 400.0, 300.0, &mut out);
    scene
}

fn draw(root: &mut Box<dyn Widget>) -> Vec<PaintCommand> {
    draw_with(root, &ThemeManager::default())
}

/// What one icon looks like: matrix, opacity (with its color's), command.
type Seen = (Affine2, f32, TextDrawCommand);

fn icons(scene: &[PaintCommand]) -> Vec<Seen> {
    fn walk(scene: &[PaintCommand], matrix: Affine2, alpha: f32, out: &mut Vec<Seen>) {
        for command in scene {
            match command {
                PaintCommand::Paint { text, .. } => out.extend(
                    text.iter()
                        .filter(|c| c.vector_data().is_some() || c.material_symbol.is_some())
                        .map(|c| (matrix, alpha * c.color[3], c.clone())),
                ),
                PaintCommand::Transform {
                    matrix,
                    opacity,
                    commands,
                    ..
                } => walk(commands, *matrix, alpha * opacity, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(scene, Affine2::IDENTITY, 1.0, &mut out);
    out
}

fn strokes(scene: &[PaintCommand]) -> usize {
    scene
        .iter()
        .filter(|c| matches!(c, PaintCommand::Vector { .. }))
        .count()
}

/// Advances `seconds` in frames.
fn play(root: &mut Box<dyn Widget>, seconds: f32) {
    for _ in 0..(seconds * 100.0).round() as u32 {
        root.tick(0.01);
    }
}

fn icon() -> Md3Icon {
    Md3Icon::from_path(HEART)
}

fn boxed(widget: impl Widget + 'static) -> Box<dyn Widget> {
    Box::new(widget)
}

#[test]
fn every_effect_leaves_the_rest_pose_and_comes_back_to_it() {
    let effects = [
        IconEffect::Bounce,
        IconEffect::Pulse,
        IconEffect::Wiggle,
        IconEffect::Rotate,
        IconEffect::Breathe,
        IconEffect::Sweep,
    ];
    for effect in effects {
        let hits = Signal::new(0);
        let mut root = boxed(Md3IconMotion::new(icon(), effect).on_change(move || hits.get()));
        let rest = draw(&mut root);
        assert!(!root.requires_ordered_paint(), "{effect:?} at rest");
        assert_eq!(icons(&rest).len(), 1);
        hits.set(1);
        play(&mut root, effect.seconds() * 0.3);
        assert!(root.requires_ordered_paint(), "{effect:?} runs");
        let moved = draw(&mut root);
        assert_ne!(moved, rest, "{effect:?} shows");
        let (matrix, alpha, _) = icons(&moved)[0].clone();
        let changed = match effect {
            IconEffect::Bounce => matrix.0[5] < -2.0,
            IconEffect::Wiggle | IconEffect::Rotate => matrix.0[1].abs() > 0.02,
            IconEffect::Breathe => matrix.0[0] > 1.05,
            IconEffect::Pulse => alpha < 0.8,
            _ => alpha < 0.5 && icons(&moved).len() == 2,
        };
        assert!(changed, "{effect:?}: {matrix:?} {alpha}");
        play(&mut root, effect.seconds());
        assert_eq!(draw(&mut root), rest, "{effect:?} ends where it began");
        assert!(!root.tick(0.01), "{effect:?} rests");
    }
}

#[test]
fn only_the_icon_moves_and_the_button_stays() {
    let mut root = boxed(Md3IconMotion::new(
        Md3IconButton::new(HEART, "Like"),
        IconEffect::Bounce,
    ));
    draw(&mut root);
    play(&mut root, 0.15);
    let scene = draw(&mut root);
    let (matrix, ..) = icons(&scene)[0].clone();
    assert!(matrix.0[5] < -2.0, "the icon is up: {matrix:?}");
    for command in &scene {
        if let PaintCommand::Transform { commands, .. } = command {
            for inner in commands {
                assert!(
                    matches!(inner, PaintCommand::Paint { primitives, .. } if primitives.is_empty())
                );
            }
        }
    }
}

#[test]
fn a_condition_repeats_the_effect_and_the_last_run_finishes() {
    let busy = Signal::new(true);
    let mut root =
        boxed(Md3IconMotion::new(icon(), IconEffect::Rotate).while_active(move || busy.get()));
    let seconds = IconEffect::Rotate.seconds();
    draw(&mut root);
    play(&mut root, seconds * 2.5);
    assert!(root.requires_ordered_paint(), "still turning");
    busy.set(false);
    play(&mut root, 0.1);
    assert!(root.requires_ordered_paint(), "the turn is completed");
    play(&mut root, seconds);
    assert!(!root.requires_ordered_paint() && !root.tick(0.01));
}

#[test]
fn replace_shows_the_old_icon_leaving_and_the_new_one_arriving() {
    let selected = Signal::new(false);
    let mut button = Md3IconButton::new(HEART, "Like").with_selected(selected);
    button.selected_icon = Some(STAR);
    let mut root =
        boxed(Md3IconMotion::new(button, IconEffect::Replace).on_change(move || selected.get()));
    draw(&mut root);
    selected.set(true);
    play(&mut root, 0.12);
    let seen = icons(&draw(&mut root));
    let paths: Vec<_> = seen.iter().filter_map(|(.., c)| c.vector_data()).collect();
    assert_eq!(paths, [HEART, STAR]);
    play(&mut root, 1.0);
    let seen = icons(&draw(&mut root));
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].2.vector_data(), Some(STAR));
}

#[test]
fn draw_follows_the_state_and_leaves_nothing_when_off() {
    let on = Signal::new(false);
    let mut root =
        boxed(Md3IconMotion::new(icon(), IconEffect::Draw).while_active(move || on.get()));
    assert!(icons(&draw(&mut root)).is_empty(), "undrawn at rest");
    on.set(true);
    play(&mut root, IconEffect::Draw.seconds() * 0.5);
    let half = draw(&mut root);
    assert_eq!(
        (strokes(&half), icons(&half).len()),
        (1, 0),
        "the line only"
    );
    play(&mut root, 1.0);
    let whole = draw(&mut root);
    assert_eq!((strokes(&whole), icons(&whole).len()), (0, 1));
    on.set(false);
    play(&mut root, 2.0);
    assert!(icons(&draw(&mut root)).is_empty() && !root.tick(0.01));
}

#[test]
fn fill_moves_the_axis_of_a_symbol_in_few_steps_on_the_flat_path() {
    let on = Signal::new(false);
    let symbol = md3_icons::find_symbol("favorite").expect("symbol");
    let mut root = boxed(
        Md3IconMotion::new(Md3Icon::from_symbol(symbol), IconEffect::Fill)
            .while_active(move || on.get()),
    );
    let fill = |root: &mut Box<dyn Widget>| {
        icons(&draw(root))[0]
            .2
            .effects
            .variations
            .get(b"FILL")
            .expect("axis")
    };
    assert_eq!(fill(&mut root), 0.0);
    on.set(true);
    let mut seen = Vec::new();
    for _ in 0..100 {
        root.tick(0.005);
        assert!(!root.requires_ordered_paint());
        seen.push(fill(&mut root));
    }
    seen.dedup();
    assert_eq!(seen.last(), Some(&1.0));
    assert!(seen.len() <= 9, "few rasters: {seen:?}");
}

#[test]
fn reduced_motion_is_one_short_fade_that_does_not_repeat() {
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    let hits = Signal::new(0);
    let mut root =
        boxed(Md3IconMotion::new(icon(), IconEffect::Rotate).on_change(move || hits.get()));
    draw_with(&mut root, &theme);
    hits.set(1);
    play(&mut root, 0.1);
    let (matrix, alpha, _) = icons(&draw_with(&mut root, &theme))[0].clone();
    assert_eq!(&matrix.0[..4], &[1.0, 0.0, 0.0, 1.0]);
    assert!(alpha < 1.0);
    play(&mut root, 0.5);
    assert!(!root.tick(0.01));
}

#[test]
fn an_animated_weight_stops_at_a_known_number_of_places() {
    use iron_engine_ui::text::opentype::FontVariations;
    let (a, b) = (
        FontVariations::new().weight(400.0),
        FontVariations::new().weight(800.0).width(90.0),
    );
    let mut seen: Vec<_> = (0..=300)
        .map(|i| a.interpolate(&b, i as f32 / 300.0))
        .collect();
    assert_eq!((seen[0], seen[300]), (a, b));
    assert_eq!(seen[150].get(b"wght"), Some(600.0));
    seen.dedup();
    assert!(seen.len() <= 17, "{}", seen.len());
}
