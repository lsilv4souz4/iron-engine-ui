//! `Md3Particles`: bursts and sources, over content that keeps working.
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use iron_engine_core::core::widget::tick_child;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use std::collections::HashMap;

/// Paints the tree; what it drew, in order: `true` for vectors.
fn draw(root: &mut Box<dyn Widget>) -> Vec<bool> {
    let (mut p, mut t, mut op, mut ot, mut h) = Default::default();
    let (mut boxes, mut scene, mut overlay) = (HashMap::new(), Vec::new(), Vec::new());
    let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut h, &mut boxes);
    out.scene = Some(&mut scene);
    out.overlay_scene = Some(&mut overlay);
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(400.0, 300.0),
        &ThemeManager::default(),
        400.0,
        300.0,
        &mut out,
    );
    scene
        .iter()
        .filter_map(|command| match command {
            PaintCommand::Vector { .. } => Some(true),
            PaintCommand::Paint { text, .. } if !text.is_empty() => Some(false),
            _ => None,
        })
        .collect()
}

fn alive(root: &dyn Widget) -> usize {
    root.as_any()
        .downcast_ref::<Md3Particles>()
        .expect("the component")
        .alive()
}

/// One frame of the host.
fn tick(root: &mut Box<dyn Widget>, dt: f32) -> bool {
    tick_child(root.as_mut(), dt)
}

#[test]
fn a_new_value_throws_a_burst_over_the_content() {
    let sent = Signal::new(0u32);
    let mut root: Box<dyn Widget> = Box::new(
        Md3Particles::new(ParticleStyle::confetti(), Md3Text::new("Sent")).with_burst(sent),
    );
    assert_eq!(draw(&mut root), [false], "only the content");
    tick(&mut root, 0.016);
    assert!(
        root.tick_idle() && alive(root.as_ref()) == 0,
        "the first value is not news"
    );

    sent.set(1);
    assert!(!root.tick_idle());
    assert!(tick(&mut root, 0.016));
    assert_eq!(alive(root.as_ref()), 120);
    assert_eq!(draw(&mut root), [false, true], "over the content");
    let frames = (0..600)
        .position(|_| !tick(&mut root, 1.0 / 60.0))
        .expect("it ends");
    assert!(frames > 60 && root.tick_idle());
    assert_eq!(draw(&mut root), [false]);

    root.set_reduced_motion(true);
    sent.set(2);
    tick(&mut root, 0.016);
    assert_eq!(alive(root.as_ref()), 0);
    assert!(root.tick_idle());
}

#[test]
fn a_source_runs_while_it_is_on() {
    let on = Signal::new(false);
    let mut root: Box<dyn Widget> =
        Box::new(Md3Particles::new(ParticleStyle::snow(), Md3Text::new("Snow")).with_running(on));
    draw(&mut root);
    tick(&mut root, 0.016);
    assert!(root.tick_idle());
    on.set(true);
    for _ in 0..60 {
        assert!(tick(&mut root, 1.0 / 60.0));
    }
    assert!((22..=25).contains(&alive(root.as_ref())));
    on.set(false);
    (0..700)
        .position(|_| !tick(&mut root, 1.0 / 60.0))
        .expect("the last one falls");
    assert!(root.tick_idle());
}

#[test]
fn the_layer_takes_no_press() {
    let button = || Md3Button::new("Send", ButtonVariant::Filled);
    let particles = Md3Particles::new(ParticleStyle::snow(), button()).with_running(true);
    let [mut alone, mut under]: [Box<dyn Widget>; 2] = [Box::new(button()), Box::new(particles)];
    draw(&mut under);
    tick(&mut under, 0.5);
    assert_eq!(hits(&mut under), hits(&mut alone));
}

/// How many places answer to the pointer.
fn hits(root: &mut Box<dyn Widget>) -> usize {
    let (mut p, mut t, mut op, mut ot, mut h) = Default::default();
    let mut boxes = HashMap::new();
    let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut h, &mut boxes);
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(400.0, 300.0),
        &ThemeManager::default(),
        400.0,
        300.0,
        &mut out,
    );
    h.len()
}
