//! Bezier curve editor — bounded dragging, keyboard, commit and
//! accessibility.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3BezierEditor;

type Log = Rc<RefCell<Vec<[f32; 4]>>>;

fn editor() -> (Md3BezierEditor, Log, Log) {
    let changes: Log = Rc::default();
    let commits: Log = Rc::default();
    let (c, m) = (changes.clone(), commits.clone());
    let e = Md3BezierEditor::new("Curve")
        .with_value(0.25, 0.1, 0.25, 1.0)
        .with_on_change(move |b| c.borrow_mut().push([b.x1, b.y1, b.x2, b.y2]))
        .with_on_commit(move |b| m.borrow_mut().push([b.x1, b.y1, b.x2, b.y2]));
    (e, changes, commits)
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
}

fn shift_key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: true,
        ctrl: false,
        alt: false,
    })
}

#[test]
fn dragging_a_handle_maps_the_pointer_to_values_and_commits_once() -> Result<(), String> {
    let (mut e, changes, commits) = editor();
    let r = std_layout(&mut e, 600.0)?;
    let (hx, hy) = e.handle_center(r, 0);
    e.handle_event(&DomEvent::pointer_down(hx, hy, 0), r);
    assert!(e.is_dragging());
    let target = e.point_of(r, 0.6, 0.8);
    e.handle_event(
        &DomEvent::pointer_move((hx + target.0) * 0.5, (hy + target.1) * 0.5),
        r,
    );
    e.handle_event(&DomEvent::pointer_move(target.0, target.1), r);
    e.handle_event(&DomEvent::pointer_up(target.0, target.1, 0), r);
    assert!(close(e.value(), [0.6, 0.8, 0.25, 1.0]), "{:?}", e.value());
    assert_eq!(changes.borrow().len(), 2, "on_change per distinct value");
    assert_eq!(commits.borrow().len(), 1, "on_commit once on release");
    assert!(close(commits.borrow()[0], e.value()));
    Ok(())
}

#[test]
fn grabbing_off_centre_does_not_jump() -> Result<(), String> {
    let (mut e, changes, _) = editor();
    let r = std_layout(&mut e, 600.0)?;
    let (hx, hy) = e.handle_center(r, 1);
    e.handle_event(&DomEvent::pointer_down(hx + 10.0, hy - 6.0, 0), r);
    e.handle_event(&DomEvent::pointer_move(hx + 10.0, hy - 6.0), r);
    assert!(changes.borrow().is_empty(), "no jump: {:?}", e.value());
    Ok(())
}

#[test]
fn time_is_clamped_to_unit_and_progress_to_the_range() -> Result<(), String> {
    let (mut e, _, _) = editor();
    let r = std_layout(&mut e, 600.0)?;
    let (hx, hy) = e.handle_center(r, 1);
    e.handle_event(&DomEvent::pointer_down(hx, hy, 0), r);
    e.handle_event(
        &DomEvent::pointer_move(r.x + r.width + 500.0, r.y - 500.0),
        r,
    );
    e.handle_event(&DomEvent::pointer_up(0.0, 0.0, 0), r);
    let [_, _, x2, y2] = e.value();
    assert_eq!((x2, y2), (1.0, 1.5), "default range is -0.5..1.5");

    let mut narrow = Md3BezierEditor::new("Curve").with_y_range(0.0, 1.2);
    let r = std_layout(&mut narrow, 600.0)?;
    let (hx, hy) = narrow.handle_center(r, 0);
    narrow.handle_event(&DomEvent::pointer_down(hx, hy, 0), r);
    narrow.handle_event(
        &DomEvent::pointer_move(r.x - 500.0, r.y + r.height + 500.0),
        r,
    );
    let [x1, y1, _, _] = narrow.value();
    assert_eq!((x1, y1), (0.0, 0.0));
    // The range always contains 0..1, even when a smaller one is asked.
    assert_eq!(
        Md3BezierEditor::new("c").with_y_range(0.2, 0.8).y_range(),
        (0.0, 1.0)
    );
    Ok(())
}

#[test]
fn arrows_move_the_focused_handle_and_shift_moves_ten_times() -> Result<(), String> {
    let (mut e, _, commits) = editor();
    let r = std_layout(&mut e, 600.0)?;
    let ids = e.handle_ids();
    let focus = DomEvent::new(DomEventKind::Focus);
    e.dispatch_event_to_target(ids[1], &focus, r);
    e.dispatch_event_to_target(ids[1], &key(LEFT), r);
    e.dispatch_event_to_target(ids[1], &key(DOWN), r);
    assert!(close(e.value(), [0.25, 0.1, 0.24, 0.99]), "{:?}", e.value());
    e.dispatch_event_to_target(ids[0], &shift_key(RIGHT), r);
    e.dispatch_event_to_target(ids[0], &shift_key(UP), r);
    assert!(close(e.value(), [0.35, 0.2, 0.24, 0.99]), "{:?}", e.value());
    assert_eq!(commits.borrow().len(), 4, "each key that changes commits");
    // At the edge, the key changes nothing and does not commit.
    for _ in 0..200 {
        e.dispatch_event_to_target(ids[0], &shift_key(LEFT), r);
    }
    assert_eq!(e.value()[0], 0.0);
    let before = commits.borrow().len();
    e.dispatch_event_to_target(ids[0], &key(LEFT), r);
    assert_eq!(commits.borrow().len(), before);
    Ok(())
}

#[test]
fn handles_are_focusable_sliders_with_readable_values() -> Result<(), String> {
    let (mut e, _, _) = editor();
    let r = std_layout(&mut e, 600.0)?;
    let nodes = e.virtual_accessibility_nodes(r);
    assert_eq!(nodes.len(), 2);
    assert!(nodes.iter().all(|n| n.role == AccessibilityRole::Slider));
    assert_eq!(nodes[0].label.as_deref(), Some("Handle 1"));
    assert_eq!(nodes[0].value.as_deref(), Some("time 25%, progress 10%"));
    assert_eq!(nodes[1].label.as_deref(), Some("Handle 2"));
    // Touch target of at least 48 dp.
    let hit = e.handle_hit_rect(r, 0);
    assert!(hit.width >= 48.0 && hit.height >= 48.0, "{hit:?}");
    Ok(())
}

/// The lines and the curve are a vector scene; replayed on the CPU, the
/// curve's colour shows up on the curve's midpoint and not far from it.
/// `BEZIER_PNG=1` also writes `target/bezier-editor.png` to look at.
#[test]
fn ordered_paint_draws_the_curve_pixels() -> Result<(), String> {
    use iron_engine_ui::core::theme::ThemeManager;
    use iron_engine_ui::render::{Canvas2D, PaintCommand};
    let (mut e, _, _) = editor();
    let r = std_layout(&mut e, 600.0)?;
    let theme = ThemeManager::default();
    let mut prims = Vec::new();
    e.render(r, r, &theme, &mut prims);
    assert_eq!(prims.len(), 2, "one primitive per handle");
    let mut out = Vec::new();
    e.ordered_paint(r, r, &theme, &prims, &[], false, &mut out);
    let scene = out
        .iter()
        .find_map(|c| match c {
            PaintCommand::Vector { scene, .. } => Some(scene.clone()),
            _ => None,
        })
        .ok_or("no vector command")?;
    let mut canvas = Canvas2D::new(r.width, r.height, 1.0);
    canvas.replay(scene.scene());
    let local = LayoutRect::new(0.0, 0.0, r.width, r.height);
    let curve = e.curve();
    // Curve point at t = 0.5 (Bezier formula with P0 = (0,0), P3 = (1,1)).
    let bx = 0.375 * curve.x1 + 0.375 * curve.x2 + 0.125;
    let by = 0.375 * curve.y1 + 0.375 * curve.y2 + 0.125;
    let (px, py) = e.point_of(local, bx, by);
    let primary = theme.scheme().primary;
    // Some pixel within 1 dp of the point has the curve color (the edge is smoothed).
    let near = |x: f32, y: f32| {
        (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
            .any(|(dx, dy)| {
                canvas
                    .pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32)
                    .is_some_and(|[r0, g0, b0, _]| {
                        (i32::from(r0) - i32::from(primary.r())).abs() < 40
                            && (i32::from(g0) - i32::from(primary.g())).abs() < 40
                            && (i32::from(b0) - i32::from(primary.b())).abs() < 40
                    })
            })
    };
    #[cfg(feature = "image-png")]
    if std::env::var_os("BEZIER_PNG").is_some() {
        let (w, h) = canvas.size_px();
        let png = iron_engine_ui::image::encode_png_rgba(w, h, canvas.pixels())
            .map_err(|e| format!("{e:?}"))?;
        std::fs::write("../../target/bezier-editor.png", png).map_err(|e| e.to_string())?;
    }
    let at = canvas.pixel(px as u32, py as u32);
    assert!(
        near(px, py),
        "curve colour at its midpoint ({px}, {py}): {at:?}"
    );
    assert!(
        !near(px + 30.0, py - 60.0),
        "background away from the curve"
    );
    Ok(())
}

#[test]
fn disabled_editor_ignores_input_and_settles() -> Result<(), String> {
    let mut e = Md3BezierEditor::new("Curve").with_disabled(true);
    let r = std_layout(&mut e, 600.0)?;
    let before = e.value();
    let (hx, hy) = e.handle_center(r, 0);
    e.handle_event(&DomEvent::pointer_down(hx, hy, 0), r);
    e.handle_event(&DomEvent::pointer_move(hx + 40.0, hy), r);
    e.handle_event(&key(RIGHT), r);
    assert_eq!(e.value(), before);
    assert!(!e.tick(FRAME), "idle widget does not ask for frames");
    Ok(())
}

// ---- Motion preview and presets ----

#[test]
fn the_preview_dot_runs_along_the_curve_and_loops() -> Result<(), String> {
    let mut e = Md3BezierEditor::new("Curve")
        .with_value(0.42, 0.0, 0.58, 1.0)
        .with_preview(true);
    let r = std_layout(&mut e, 600.0)?;
    let mut out = Vec::new();
    e.render(r, r, &ThemeManager::default(), &mut out);
    assert!(e.is_previewing());
    assert_eq!(e.preview_point(), Some((0.0, 0.0)));
    assert!(e.tick(0.3), "the preview asks for the next frame");
    let (t, y) = e.preview_point().ok_or("no preview")?;
    assert!((t - 0.25).abs() < 1e-3, "{t}");
    assert!(
        (y - e.curve().evaluate(0.25)).abs() < 1e-5,
        "the dot is on the curve"
    );
    // The track for the marker sits right of the square.
    assert!(e.plot_rect(r).x + e.plot_rect(r).width + 30.0 <= r.x + r.width + 1e-3);
    // At the end of the move (1,2 s) it holds at 1, then starts again.
    for _ in 0..3 {
        e.tick(0.3);
    }
    assert_eq!(
        e.preview_point().map(|p| p.0),
        Some(1.0),
        "holds at the end"
    );
    for _ in 0..3 {
        e.tick(0.3);
    }
    let (t, _) = e.preview_point().ok_or("no preview")?;
    assert!(t < 0.3, "looped: {t}");
    Ok(())
}

#[test]
fn the_preview_asks_for_no_frames_when_off_reduced_disabled_or_hidden() -> Result<(), String> {
    let mut off = Md3BezierEditor::new("Curve");
    std_layout(&mut off, 600.0)?;
    assert!(!off.tick(FRAME) && off.preview_point().is_none());

    let mut reduced = Md3BezierEditor::new("Curve").with_preview(true);
    std_layout(&mut reduced, 600.0)?;
    reduced.set_reduced_motion(true);
    assert!(!reduced.is_previewing() && !reduced.tick(FRAME));
    assert!(
        reduced.preview_point().is_none(),
        "no dot with reduced motion"
    );

    let mut disabled = Md3BezierEditor::new("Curve")
        .with_preview(true)
        .with_disabled(true);
    std_layout(&mut disabled, 600.0)?;
    assert!(!disabled.tick(FRAME));

    // Painted with an empty clip (scrolled out) inside a paint pass.
    let mut hidden = Md3BezierEditor::new("Curve").with_preview(true);
    let r = std_layout(&mut hidden, 600.0)?;
    iron_engine_ui::core::visibility::begin_paint_pass(u64::MAX - 7);
    hidden.render(
        r,
        LayoutRect::new(0.0, 0.0, 0.0, 0.0),
        &ThemeManager::default(),
        &mut Vec::new(),
    );
    iron_engine_ui::core::visibility::end_paint_pass();
    assert!(
        !hidden.is_previewing() && !hidden.tick(FRAME),
        "off screen: no frames"
    );
    Ok(())
}

fn presets() -> Vec<(String, md3_design::motion::CubicBezier)> {
    vec![
        (
            "Linear".into(),
            md3_design::motion::CubicBezier::new(0.0, 0.0, 1.0, 1.0),
        ),
        (
            "Suave".into(),
            md3_design::motion::CubicBezier::new(0.42, 0.0, 0.58, 1.0),
        ),
        (
            "Acelerar".into(),
            md3_design::motion::CubicBezier::new(0.42, 0.0, 1.0, 1.0),
        ),
        (
            "Frear".into(),
            md3_design::motion::CubicBezier::new(0.0, 0.0, 0.58, 1.0),
        ),
    ]
}

#[test]
fn clicking_a_preset_applies_it_commits_and_marks_it() -> Result<(), String> {
    let (e, changes, commits) = editor();
    let mut e = e.with_presets(presets());
    let r = std_layout(&mut e, 600.0)?;
    assert_eq!(e.selected_preset(), None);
    let ids = e.preset_ids().to_vec();
    let tile = e.preset_rect(r, 2);
    assert!(
        tile.width >= 48.0 && tile.height >= 48.0,
        "touch target: {tile:?}"
    );
    assert!(
        tile.y >= e.plot_rect(r).y + e.plot_rect(r).height,
        "below the square"
    );
    let (cx, cy) = (tile.x + tile.width / 2.0, tile.y + tile.height / 2.0);
    e.dispatch_event_to_target(ids[2], &DomEvent::pointer_down(cx, cy, 0), r);
    e.dispatch_event_to_target(ids[2], &DomEvent::pointer_up(cx, cy, 0), r);
    assert!(
        commits.borrow().is_empty(),
        "applied on the click, not the release"
    );
    e.dispatch_event_to_target(ids[2], &DomEvent::click(cx, cy), r);
    assert!(close(e.value(), [0.42, 0.0, 1.0, 1.0]), "{:?}", e.value());
    assert_eq!(commits.borrow().len(), 1);
    assert_eq!(changes.borrow().len(), 1);
    assert_eq!(e.selected_preset(), Some(2));

    // Keyboard: Enter on the focused tile.
    e.dispatch_event_to_target(ids[3], &DomEvent::new(DomEventKind::Focus), r);
    e.dispatch_event_to_target(ids[3], &key(13), r);
    assert_eq!(e.selected_preset(), Some(3));
    assert_eq!(commits.borrow().len(), 2);

    // Read as radio buttons, the chosen one selected.
    let nodes = e.virtual_accessibility_nodes(r);
    let tiles: Vec<_> = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::RadioButton)
        .collect();
    assert_eq!(tiles.len(), 4);
    assert_eq!(tiles[3].label.as_deref(), Some("Frear"));
    assert_eq!(
        (tiles[3].selected, tiles[2].selected),
        (Some(true), Some(false))
    );
    Ok(())
}

#[test]
fn a_disabled_editor_ignores_preset_clicks() -> Result<(), String> {
    let (e, _, commits) = editor();
    let mut e = e.with_presets(presets()).with_disabled(true);
    let r = std_layout(&mut e, 600.0)?;
    let id = e.preset_ids()[1];
    let tile = e.preset_rect(r, 1);
    e.dispatch_event_to_target(id, &DomEvent::click(tile.x + 4.0, tile.y + 4.0), r);
    assert!(commits.borrow().is_empty());
    assert_eq!(e.selected_preset(), None);
    Ok(())
}

#[test]
fn a_signal_turns_the_preview_on_and_off() -> Result<(), String> {
    let on = Signal::new(false);
    let mut e = Md3BezierEditor::new("Curve").with_preview(on);
    let narrow = std_layout(&mut e, 600.0)?;
    assert!(!e.tick(FRAME) && e.preview_point().is_none());
    on.set(true);
    let wide = std_layout(&mut e, 600.0)?;
    assert!(wide.width > narrow.width, "the track widens the editor");
    assert!(e.tick(FRAME), "previewing once switched on");
    on.set(false);
    assert!(!e.tick(FRAME) && e.preview_point().is_none());
    Ok(())
}

/// Gallery check: under a host, a preview switched on keeps asking for frames
/// and the dot moves (the widget-level tests drive `tick` by hand).
#[test]
fn under_a_host_the_preview_animates_when_switched_on() -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    use iron_engine_ui::time::Instant;
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;
    let on = Signal::new(false);
    let mut app = WinitApp::new("bezier editor", 800, 900)
        .with_root(Md3BezierEditor::new("Curve").with_preview(on));
    app.set_reduced_motion(false);
    let mut now = Instant::now();
    let mut frame = |app: &mut WinitApp| {
        now += Duration::from_millis(16);
        let animating = app.step_frame_with_now(now).1;
        assert!(app.build_main_scene(800, 900));
        animating
    };
    for _ in 0..5 {
        frame(&mut app);
    }
    assert!(!frame(&mut app), "off: idle");
    on.set(true);
    app.drain_pending_tasks();
    let animating: Vec<bool> = (0..10).map(|_| frame(&mut app)).collect();
    assert!(
        animating.iter().filter(|a| **a).count() >= 8,
        "switched on, it animates: {animating:?}"
    );
    Ok(())
}

/// Gallery check: the preview switched on while the editor is scrolled out of
/// view stays quiet, and starts once the editor is scrolled back in.
#[test]
fn a_preview_switched_on_off_screen_starts_when_scrolled_in() -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    use iron_engine_ui::time::Instant;
    use iron_engine_ui::widgets::Md3ScrollView;
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;
    let on = Signal::new(false);
    let mut spacer = FlexContainer::col();
    spacer.style.height = iron_engine_ui::css::values::CssValue::Dp(1500.0);
    spacer.style.flex_shrink = 0.0;
    let column = FlexContainer::col()
        .with_child(spacer)
        .with_child(Md3BezierEditor::new("Curve").with_preview(on));
    let mut app = WinitApp::new("bezier editor", 800, 600).with_root(Md3ScrollView::new(column));
    app.set_reduced_motion(false);
    let mut now = Instant::now();
    let mut frame = |app: &mut WinitApp| {
        now += Duration::from_millis(16);
        let animating = app.step_frame_with_now(now).1;
        assert!(app.build_main_scene(800, 600));
        animating
    };
    for _ in 0..5 {
        frame(&mut app);
    }
    on.set(true);
    app.drain_pending_tasks();
    let hidden: Vec<bool> = (0..6).map(|_| frame(&mut app)).collect();
    assert!(!hidden[5], "off screen: quiet {hidden:?}");
    app.root_widget_mut()
        .and_then(|r| r.as_any_mut().downcast_mut::<Md3ScrollView>())
        .ok_or("scroll view")?
        .scroll_to(1400.0);
    app.drain_pending_tasks();
    let shown: Vec<bool> = (0..10).map(|_| frame(&mut app)).collect();
    assert!(
        shown.iter().filter(|a| **a).count() >= 8,
        "scrolled in, it animates: {shown:?}"
    );
    Ok(())
}

/// Manual test 3 found it: a screen reader (or MCP) activating a preset tile
/// reaches the editor as `AccessibilityItem`; it must apply the preset.
#[test]
fn a_screen_reader_activates_a_preset() -> Result<(), String> {
    let (e, _, commits) = editor();
    let mut e = e.with_presets(presets());
    let r = std_layout(&mut e, 600.0)?;
    let ids = e.preset_ids().to_vec();
    let focus = DomEvent::new(DomEventKind::AccessibilityItem {
        target: ids[1],
        activate: false,
    });
    assert_ne!(e.handle_event(&focus, r), EventResponse::Ignored);
    assert!(commits.borrow().is_empty(), "focus alone applies nothing");
    let activate = DomEvent::new(DomEventKind::AccessibilityItem {
        target: ids[1],
        activate: true,
    });
    assert_ne!(e.handle_event(&activate, r), EventResponse::Ignored);
    assert_eq!(e.selected_preset(), Some(1));
    assert_eq!(commits.borrow().len(), 1);
    Ok(())
}

/// The same through a host, the way MCP and the native screen-reader bridge
/// deliver it (`SemanticAction::Click` on the tile's virtual node).
#[test]
fn a_host_click_action_on_a_preset_applies_it() -> Result<(), String> {
    use iron_engine_ui::core::accessibility::SemanticAction;
    #[cfg(target_arch = "wasm32")]
    use iron_engine_ui::time::Instant;
    use std::time::Duration;
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Instant;
    let (e, _, commits) = editor();
    let e = e.with_presets(presets());
    let ids = e.preset_ids().to_vec();
    let mut app = WinitApp::new("bezier editor", 800, 900).with_root(e);
    let now = Instant::now();
    for i in 1..4 {
        app.step_frame_with_now(now + Duration::from_millis(16 * i));
        assert!(app.build_main_scene(800, 900));
    }
    assert!(
        app.dispatch_semantic_action(&SemanticAction::Click(ids[3])),
        "refused"
    );
    assert_eq!(commits.borrow().len(), 1);
    Ok(())
}
