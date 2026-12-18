//! Measurement of the tab drag cost.
//!
//! The tests print medians and always assert that the probe really ran the
//! drag path (a bench that does not reach the drag is invalid). Times are
//! unstable across machines, so they are asserted only when
//! `IRON_TIME_BUDGETS` is set (the serial test step).
//! Release only: `cargo test --release -p iron-engine-ui --test docking drag_cost -- --nocapture`.

use iron_engine_core::docking::{
    DockCommand, DockZone, NodeIndex, PanelId, SplitAxis, WorkspaceModel,
};
use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::WidgetId;
use iron_engine_ui::core::widget::{render_widget_tree, EventResponse, RenderOutput, Widget};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::docking::{DockSplitView, DockWorkspaceView, PanelMetadata, PanelRegistry};
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_ui::widgets::actions::{ButtonVariant, Md3Button};
use std::collections::HashMap;
use std::error::Error;
use std::time::Instant;

type TestResult = Result<(), Box<dyn Error>>;

const GROUPS: usize = 4;
const MOVES: usize = 200;
const WARMUP_RUNS: usize = 1;
const MEASURED_RUNS: usize = 5;

fn group_of(ws: &WorkspaceModel, panel: &PanelId) -> Result<NodeIndex, Box<dyn Error>> {
    let group = ws
        .root
        .as_ref()
        .and_then(|root| root.find_panel_group(panel))
        .ok_or("panel must belong to a group")?;
    Ok(group.id)
}

/// Builds a workspace with `GROUPS` tab groups and `per_group` tabs each.
/// Returns the view (not yet boxed) and the first panel of group 0.
fn scene(per_group: usize) -> Result<(DockWorkspaceView, PanelId), Box<dyn Error>> {
    let mut ws = WorkspaceModel::new();
    let mut reg = PanelRegistry::new();
    let mut first_of: Vec<PanelId> = Vec::new();
    for g in 0..GROUPS {
        for t in 0..per_group {
            let id = PanelId::new(format!("p{g}-{t}"));
            reg.register(
                PanelMetadata::new(id.clone(), format!("Panel {g}-{t}")),
                Box::new(Md3Button::new("x", ButtonVariant::Text)),
            );
            let (target, zone) = if t == 0 {
                match first_of.first() {
                    // Group 0 is the first one; the others split off it to the right.
                    None => (None, DockZone::CenterTab),
                    Some(anchor) => (Some(group_of(&ws, anchor)?), DockZone::Right),
                }
            } else {
                let anchor = first_of.get(g).ok_or("group anchor must exist")?;
                (Some(group_of(&ws, anchor)?), DockZone::CenterTab)
            };
            ws.apply(DockCommand::DockPanel {
                source_panel: id.clone(),
                target_group: target,
                zone,
            })
            .map_err(|_| format!("docking {id:?} must succeed"))?;
            if t == 0 {
                first_of.push(id);
            }
        }
    }
    let source = first_of.first().ok_or("scene needs panels")?.clone();
    let second = first_of.get(1).ok_or("scene needs two groups")?;
    assert_ne!(
        group_of(&ws, &source)?,
        group_of(&ws, second)?,
        "scene must have distinct groups"
    );
    Ok((DockWorkspaceView::new(ws, reg), source))
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// One frame: renders the whole tree and the drag preview the host paints
/// over it, and returns (text commands, overlay instances, hit boxes, boxes).
fn frame(
    root: &mut Box<dyn Widget>,
    layout: &mut LayoutEngine,
    theme: &ThemeManager,
) -> (
    usize,
    usize,
    Vec<WidgetHitBox>,
    HashMap<WidgetId, LayoutRect>,
) {
    let ctx = CssContext::new(1280.0, 720.0);
    let mut instances = Vec::new();
    let mut text_commands = Vec::new();
    let mut overlay_instances = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hit_boxes = Vec::new();
    let mut box_map = std::collections::HashMap::new();
    let mut output = RenderOutput::new(
        &mut instances,
        &mut text_commands,
        &mut overlay_instances,
        &mut overlay_text,
        &mut hit_boxes,
        &mut box_map,
    );
    render_widget_tree(root, layout, &ctx, theme, 1280.0, 720.0, &mut output);
    InteractionManager::paint_drag_preview(
        root.as_ref(),
        &box_map,
        theme,
        LayoutRect::new(0.0, 0.0, 1280.0, 720.0),
        &mut overlay_instances,
        &mut overlay_text,
    );
    (
        text_commands.len(),
        overlay_instances.len(),
        hit_boxes,
        box_map,
    )
}

/// Times one run for a given tab count: MOVES pointer moves, then MOVES frames.
/// Returns (microseconds per pointer move, microseconds per frame, text commands, overlay instances).
fn run_once(per_group: usize) -> Result<(f64, f64, usize, usize), Box<dyn Error>> {
    let (mut view, source) = scene(per_group)?;
    if !view.start_panel_drag(&source, LogicalPoint::new(100.0, 20.0)) {
        return Err("the panel drag must start".into());
    }
    let ws_rect = LayoutRect::new(0.0, 0.0, 1280.0, 720.0);
    let mut root: Box<dyn Widget> = Box::new(view);
    let mut layout = LayoutEngine::new();
    let theme = ThemeManager::default();
    let mut manager = InteractionManager::new();

    // Populates the group rects and the layout before the timed loops.
    let (_, _, hits, boxes) = frame(&mut root, &mut layout, &theme);

    // A move: the source's pointer move, and the drag session asking the
    // widget under the pointer (the workspace answers with the zone).
    let start = Instant::now();
    for i in 0..MOVES {
        let x = 100.0 + (i as f32) * 5.0;
        let event = DomEvent::pointer_move(x, 300.0);
        let _ = root.handle_event(&event, ws_rect);
        manager.drag_over(LogicalPoint::new(x, 300.0), &hits, &mut root, &boxes);
    }
    let moves_us = start.elapsed().as_secs_f64() * 1e6 / MOVES as f64;

    let start = Instant::now();
    let mut last = (0, 0);
    for _ in 0..MOVES {
        let (text, overlay, _, _) = frame(&mut root, &mut layout, &theme);
        last = (text, overlay);
    }
    let frame_us = start.elapsed().as_secs_f64() * 1e6 / MOVES as f64;
    // The session ends with the run.
    iron_engine_ui::core::drag_drop::release_unrouted_drag(root.id());
    Ok((moves_us, frame_us, last.0, last.1))
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn drag_cost_r62_prints_medians_for_four_groups() -> TestResult {
    for per_group in [25usize, 50, 100, 200] {
        let mut moves = Vec::new();
        let mut frames = Vec::new();
        let (mut text, mut overlay) = (0, 0);
        for run in 0..(WARMUP_RUNS + MEASURED_RUNS) {
            let (m, f, t, o) = run_once(per_group)?;
            if run >= WARMUP_RUNS {
                moves.push(m);
                frames.push(f);
            }
            text = t;
            overlay = o;
        }
        // Validity: the frame really drew tab titles and the drag preview
        // (the zone under the pointer and the chip, painted by the session).
        assert!(text > 0, "frame must draw tab text");
        assert!(overlay > 0, "drag overlay must be drawn during the drag");
        let (moves, frames) = (median(moves), median(frames));
        println!(
            "drag_cost groups={GROUPS} tabs_per_group={per_group} moves={MOVES} \
             median_us_per_move={moves:.2} median_us_per_frame={frames:.2} text_cmds={text} overlay_instances={overlay}",
        );
        if crate::support::time_budgets() {
            // A move costs about 0.9 to 1.2 us and a frame about 43 us (25
            // tabs a group), 82 us (50), 170 us (100) and 364 us (200; 76%
            // spread between runs) in a release build; the limits leave room
            // for a slower run.
            let frame_max = match per_group {
                25 => 110.0,
                50 => 205.0,
                100 => 430.0,
                _ => 1_000.0,
            };
            assert!(moves < 3.0, "{per_group} tabs: {moves:.2} us a move");
            assert!(
                frames < frame_max,
                "{per_group} tabs: {frames:.2} us a frame"
            );
        }
    }
    Ok(())
}

/// Measures the divider drag: one PointerMove per step, median of the measured runs.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn divider_cost_r62_prints_medians() -> TestResult {
    let total = LayoutRect::new(0.0, 0.0, 1000.0, 600.0);
    let mut per_move = Vec::new();
    for run in 0..(WARMUP_RUNS + MEASURED_RUNS) {
        let mut split = DockSplitView::new(
            SplitAxis::Horizontal,
            Box::new(Md3Button::new("L", ButtonVariant::Filled)),
            Box::new(Md3Button::new("R", ButtonVariant::Tonal)),
        )
        .with_ratio(0.3);
        let splitter = split.compute_splitter_rect(total);
        let down = DomEvent::pointer_down(splitter.x + 1.0, 300.0, 0);
        assert_eq!(split.handle_event(&down, total), EventResponse::Consumed);
        let start = Instant::now();
        for i in 0..MOVES {
            let x = splitter.x + 1.0 + (i as f32) * 3.0;
            let _ = split.handle_event(&DomEvent::pointer_move(x, 300.0), total);
        }
        let us = start.elapsed().as_secs_f64() * 1e6 / MOVES as f64;
        // Validity: the divider really moved, so each move reached the ratio update.
        assert!(split.ratio > 0.3, "divider must move with the pointer");
        if run >= WARMUP_RUNS {
            per_move.push(us);
        }
    }
    let per_move = median(per_move);
    println!("divider_cost moves={MOVES} median_us_per_move={per_move:.2}");
    if crate::support::time_budgets() {
        // About 0.01 us a move in a release build; the limit leaves room
        // for a slower run.
        assert!(per_move < 0.05, "{per_move:.3} us a move");
    }
    Ok(())
}
