//! `Md3ShaderEffect`: the numbers the effect gets, and when its clock runs.
#![allow(clippy::expect_used, clippy::indexing_slicing)]
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use std::collections::HashMap;

/// Paints the tree and returns the numbers the renderer receives.
fn draw(root: &mut Box<dyn Widget>) -> [f32; 16] {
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
    let effect = scene.iter().find_map(|c| match c {
        PaintCommand::Effects { effects, .. } => effects.shader.clone(),
        _ => None,
    });
    effect.expect("the group with the effect").values
}

#[test]
fn the_effect_follows_the_signal_and_the_clock_stops_with_reduced_motion() {
    let shader = EffectShader::new("fn effect(at: vec2<f32>) -> vec4<f32> { return layer(at); }");
    let values = Signal::new(vec![1.0, 2.0]);
    let component = Md3ShaderEffect::new(&shader, Md3Text::new("Wave"))
        .with_values(values)
        .with_clock(true);
    let mut root: Box<dyn Widget> = Box::new(component);
    assert!(!root.tick(0.5), "not on the screen yet");
    assert_eq!(draw(&mut root)[..3], [1.0, 2.0, 0.0]);

    assert!(root.tick(0.5));
    values.set(vec![4.0]);
    assert!(root.tick(0.25));
    let now = draw(&mut root);
    assert_eq!((now[0], now[1], now[15]), (4.0, 0.0, 0.75));

    root.set_reduced_motion(true);
    assert!(!root.tick(0.5));
    values.set(vec![5.0]);
    assert!(root.tick(0.5), "a new value still shows");
    let now = draw(&mut root);
    assert_eq!((now[0], now[15]), (5.0, 0.75));
}
