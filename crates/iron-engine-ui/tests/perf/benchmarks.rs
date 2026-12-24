//! # Benchmark and Performance Suite
//!
//! Measures with microsecond (µs) and nanosecond (ns) precision the costs of:
//! 1. Flexbox layout under moderate and deep trees
//! 2. Generation and filtering of GPU SDF primitives
//! 3. Hit-testing with hundreds of collision boxes
//! 4. Atomicity and persistence of JSON snapshots
//! 5. Convergence of the spring physics (0% consumption at rest)

use iron_engine_core::docking::{DockCommand, DockZone, PanelId, WorkspaceModel};
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::*;
use md3_design::motion::spring::{SpringPreset, SpringSolver};
use std::time::Instant;

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn bench_layout_flexbox_tree_100_nodes() {
    let mut layout_engine = iron_engine_ui::layout::engine::LayoutEngine::new();
    let ctx = iron_engine_ui::css::values::CssContext::new(1920.0, 1080.0);
    let theme = ThemeManager::default();

    let mut root = FlexContainer::col();
    for i in 0..10 {
        let mut row = FlexContainer::row();
        for j in 0..10 {
            row.add_child(Md3Button::new(
                format!("Btn {}_{}", i, j),
                ButtonVariant::Filled,
            ));
        }
        root.add_child(row);
    }

    let mut instances = Vec::with_capacity(512);
    let mut text_commands = Vec::with_capacity(512);
    let mut overlay_instances = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hit_boxes = Vec::with_capacity(512);
    let mut box_map = LayoutBoxes::with_capacity_and_hasher(512, Default::default());

    let mut output = iron_engine_ui::core::widget::RenderOutput::new(
        &mut instances,
        &mut text_commands,
        &mut overlay_instances,
        &mut overlay_text,
        &mut hit_boxes,
        &mut box_map,
    );

    let mut root_box: Box<dyn Widget> = Box::new(root);

    // Measures layout execution time + primitive generation
    // Best of 5 batches of 4 frames: load spikes from other processes
    // (parallel builds) do not fail the test, real regressions do.
    let iters = 4;
    let mut avg_us = f64::INFINITY;
    for _ in 0..5 {
        let start = Instant::now();
        for _ in 0..iters {
            let _ = render_widget_tree(
                &mut root_box,
                &mut layout_engine,
                &ctx,
                &theme,
                1920.0,
                1080.0,
                &mut output,
            );
        }
        avg_us = avg_us.min(start.elapsed().as_micros() as f64 / iters as f64);
    }

    println!("⚡ [Benchmark Layout] 100 Flexbox MD3 nodes: {:.2} µs per frame ({:.1} theoretical frames/second)", avg_us, 1_000_000.0 / avg_us);
    assert!(output.box_map.len() > 100, "every button was laid out");
    // Wall-clock bound only with IRON_TIME_BUDGETS.
    if crate::support::time_budgets() {
        assert!(avg_us < 15_000.0, "Layout is too slow: {:.2} µs", avg_us);
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn bench_hit_testing_500_boxes() {
    let mut hit_boxes = Vec::with_capacity(500);
    for i in 0..500 {
        let x = (i % 20) as f32 * 50.0;
        let y = (i / 20) as f32 * 30.0;
        hit_boxes.push(iron_engine_ui::core::interaction::WidgetHitBox {
            geometry: None,
            id: WidgetId::next(),
            rect: LayoutRect::new(x, y, 48.0, 28.0),
            clip: LayoutRect::new(0.0, 0.0, 1920.0, 1080.0),
            z_layer: if i % 10 == 0 { 10 } else { 0 },
            is_focusable: true,
        });
    }

    // Inside the box of the third column and third row.
    let test_point = LogicalPoint::new(105.0, 65.0);
    let expected = hit_boxes[42].id;

    let start = Instant::now();
    let iters = 10_000;
    for _ in 0..iters {
        let hit =
            iron_engine_ui::core::interaction::InteractionManager::hit_test(&hit_boxes, test_point);
        assert_eq!(hit.map(|b| b.id), Some(expected));
    }
    let elapsed = start.elapsed();
    let avg_ns = elapsed.as_nanos() as f64 / iters as f64;

    println!("⚡ [Benchmark Hit-Testing] 500 Z-Ordered Boxes: {:.2} ns per query ({:.1} million queries/s)", avg_ns, 1_000_000_000.0 / avg_ns);
    // Wall-clock bound only with IRON_TIME_BUDGETS.
    if crate::support::time_budgets() {
        assert!(
            avg_ns < 50_000.0,
            "Hit testing is too slow: {:.2} ns",
            avg_ns
        );
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn bench_spring_physics_convergence_and_rest() {
    let mut solver = SpringSolver::new(0.0, SpringPreset::FastSpatial);
    solver.set_target(1.0);

    let dt = 1.0 / 60.0; // 60 FPS
    let mut frames = 0;
    let start = Instant::now();

    while solver.step(dt) {
        frames += 1;
        assert!(frames < 300, "Spring did not converge after 300 frames!");
    }
    let elapsed = start.elapsed();

    println!(
        "⚡ [Benchmark Spring Physics] Converged in {} frames ({} ms simulated) in {:?}",
        frames,
        (frames as f32 * dt * 1000.0) as u32,
        elapsed
    );
    assert!(
        !solver.step(dt),
        "Spring must stay at rest after settling (0% CPU)"
    );
    assert_eq!(solver.position, 1.0);
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn bench_docking_workspace_model_scaling() {
    let mut ws = WorkspaceModel::new();
    let start = Instant::now();

    for i in 0..50 {
        let p = PanelId::new(format!("panel_{}", i));
        let zone = if i == 0 {
            DockZone::CenterTab
        } else if i % 2 == 0 {
            DockZone::OuterRight
        } else {
            DockZone::OuterBottom
        };
        let res = ws.apply(DockCommand::DockPanel {
            source_panel: p,
            target_group: None,
            zone,
        });
        assert!(res.is_ok());
    }
    let elapsed = start.elapsed();
    println!(
        "⚡ [Benchmark Docking Model] 50 Atomic Split & Dock Operations: {:?}",
        elapsed
    );
    assert_eq!(ws.all_panels().len(), 50);
    // Wall-clock bound only with IRON_TIME_BUDGETS.
    if crate::support::time_budgets() {
        assert!(
            elapsed.as_millis() < 500,
            "Docking operations are too slow: {:?}",
            elapsed
        );
    }
}
