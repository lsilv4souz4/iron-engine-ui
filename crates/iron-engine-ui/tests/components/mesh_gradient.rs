//! `Md3MeshGradient`: what it records, how it moves and when it rests.
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use std::collections::HashMap;

fn flat(value: u8) -> MeshGradient {
    MeshGradient::new(3, vec![Argb::from_rgb(value, value, value); 9])
}

/// Paints the tree; the identity of the scene of its gradient.
fn draw(root: &mut Box<dyn Widget>) -> (u64, u64) {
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
    let at = scene
        .iter()
        .position(|c| matches!(c, PaintCommand::Vector { .. }))
        .expect("the gradient");
    let text = scene
        .iter()
        .position(|c| matches!(c, PaintCommand::Paint { text, .. } if !text.is_empty()));
    assert!(text.is_some_and(|text| text > at), "behind its content");
    match &scene[at] {
        PaintCommand::Vector { scene, .. } => (scene.id(), scene.generation()),
        _ => panic!("a vector"),
    }
}

fn shown(root: &dyn Widget) -> MeshGradient {
    root.as_any()
        .downcast_ref::<Md3MeshGradient>()
        .expect("the component")
        .shown()
}

#[test]
fn a_new_gradient_glides_in_and_reuses_the_buffers() {
    let mesh = Signal::new(flat(0));
    let mut root: Box<dyn Widget> = Box::new(Md3MeshGradient::new(mesh, Md3Text::new("Content")));
    let first = draw(&mut root);
    assert_eq!(draw(&mut root), first, "recorded once");
    assert!(!root.tick(1.0 / 60.0), "at rest");

    mesh.set(flat(200));
    for _ in 0..4 {
        root.tick(1.0 / 60.0);
    }
    let between = shown(root.as_ref()).points()[4].color.r();
    assert!(between > 0 && between < 200, "{between}");
    let moving = draw(&mut root);
    assert!(
        moving.0 == first.0 && moving.1 > first.1,
        "{first:?} {moving:?}"
    );
    (0..600)
        .position(|_| !root.tick(1.0 / 60.0))
        .expect("it rests");
    assert_eq!(shown(root.as_ref()), flat(200));
}

#[test]
fn the_drift_moves_the_inner_points_only_and_reduced_motion_stops_it() {
    let component = Md3MeshGradient::new(flat(90), Md3Text::new("Content")).with_drift(1.0);
    let mut root: Box<dyn Widget> = Box::new(component);
    assert!(!root.tick(0.5), "not on the screen yet");
    draw(&mut root);
    assert!(root.tick(0.5));
    let (still, moved) = (flat(90), shown(root.as_ref()));
    for (i, (a, b)) in still.points().iter().zip(moved.points()).enumerate() {
        assert_eq!(a.position == b.position, i % 2 == 0 && i != 4, "point {i}");
    }
    root.set_reduced_motion(true);
    assert_eq!(shown(root.as_ref()), still);
    root.tick(0.5);
    assert!(!root.tick(0.5));
}
