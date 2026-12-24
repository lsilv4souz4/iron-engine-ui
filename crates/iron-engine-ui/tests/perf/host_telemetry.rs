//! Windowless host telemetry. The same path as real events
//! (`pointer_moved`, `pointer_button`, `step_frame_with_now`,
//! `build_main_scene`) feeds the `TelemetryRecorder`.
use crate::support::widgets::center;
use iron_engine_ui::window::HostInstant as Instant;
use iron_engine_ui::{
    core::{
        accessibility::AccessibilityRole,
        telemetry::{FrameCause, InputKind, TelemetryRecorder},
    },
    prelude::{motion::MotionController, *},
};
use std::{cell::Cell, rc::Rc, time::Duration};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

struct Host {
    app: WinitApp,
    telemetry: TelemetryRecorder,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let telemetry = TelemetryRecorder::new("test", "0");
        let app = WinitApp::new("Telemetry", WIDTH, HEIGHT)
            .with_root(root)
            .with_telemetry(telemetry.clone());
        let mut host = Self {
            app,
            telemetry,
            now: Instant::now(),
        };
        for _ in 0..200 {
            host.frame();
            if !host.step() {
                break;
            }
        }
        host.frame();
        host.step();
        host
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(WIDTH, HEIGHT), "layout rejected");
    }
}

fn buttons() -> (FlexContainer, WidgetId, WidgetId, Rc<Cell<u32>>) {
    let clicks = Rc::new(Cell::new(0));
    let counter = clicks.clone();
    let mut root = FlexContainer::col();
    let button = Md3Button::new("Save", ButtonVariant::Filled)
        .with_on_click(move || counter.set(counter.get() + 1));
    let disabled = Md3Button::new("Delete", ButtonVariant::Filled).with_disabled(true);
    let (button_id, disabled_id) = (button.id, disabled.id);
    root.add_child(button);
    root.add_child(disabled);
    (root, button_id, disabled_id, clicks)
}

#[test]
fn a_click_records_the_button_and_an_input_frame() -> Result<(), String> {
    let (root, button, _, clicks) = buttons();
    let mut host = Host::new(root);
    host.telemetry.record_navigation("botoes");
    let rect = host.app.widget_rect(button).ok_or("button not laid out")?;
    host.app.pointer_moved(center(rect));
    host.app.pointer_button(true, 0);
    host.app.pointer_button(false, 0);
    assert_eq!(clicks.get(), 1);
    host.step();
    let input_frames = host.telemetry.frames_by_cause(FrameCause::Input);
    host.frame();
    assert_eq!(
        host.telemetry.frames_by_cause(FrameCause::Input),
        input_frames + 1
    );
    let events = host.telemetry.events();
    let down = events
        .iter()
        .find(|e| matches!(e.kind, InputKind::PointerDown { button: 0 }))
        .ok_or("no pointer down")?;
    let target = down.target.as_ref().ok_or("no target")?;
    assert_eq!(target.type_name, "Md3Button");
    assert_eq!(target.role, Some(AccessibilityRole::Button));
    assert_eq!(target.label.as_deref(), Some("Save"));
    assert!(down.handled);
    assert!(down.frame, "the click's frame was not linked");
    assert!(down.latency_ms.is_some());
    assert!(!down.dead_click);
    let json = host.telemetry.to_json();
    assert!(json.starts_with("{\n  \"schema\": \"iron-telemetry/1\""));
    assert!(json.contains("\"type\": \"Md3Button\""));
    assert!(json.contains("\"role\": \"Button\""));
    Ok(())
}

#[test]
fn clicks_on_disabled_or_empty_areas_are_usability_signals() -> Result<(), String> {
    let (root, _, disabled, clicks) = buttons();
    let mut host = Host::new(root);
    host.telemetry.record_navigation("botoes");
    let rect = host
        .app
        .widget_rect(disabled)
        .ok_or("button not laid out")?;
    host.app.pointer_moved(center(rect));
    host.app.pointer_button(true, 0);
    host.app.pointer_button(false, 0);
    // Empty area at the bottom of the window.
    host.app.pointer_moved(LogicalPoint::new(700.0, 580.0));
    host.app.pointer_button(true, 0);
    host.app.pointer_button(false, 0);
    assert_eq!(clicks.get(), 0);
    let events = host.telemetry.events();
    assert!(events.iter().any(|e| e.disabled_click));
    assert!(events.iter().any(|e| e.dead_click));
    let ids: Vec<String> = host
        .telemetry
        .findings()
        .into_iter()
        .map(|f| f.id)
        .collect();
    assert!(
        ids.contains(&"ux.disabled_clicks:botoes".to_owned()),
        "{ids:?}"
    );
    assert!(ids.contains(&"ux.dead_clicks:botoes".to_owned()), "{ids:?}");
    Ok(())
}

#[test]
fn an_idle_host_records_nothing() {
    let (root, ..) = buttons();
    let mut host = Host::new(root);
    let records = host.telemetry.record_count();
    let frames = host.telemetry.frame_count();
    for _ in 0..120 {
        assert!(!host.step(), "settled tree kept animating");
    }
    assert_eq!(host.telemetry.record_count(), records);
    assert_eq!(host.telemetry.frame_count(), frames);
    assert!(frames >= 1, "the settle frames were recorded");
}

/// A transform fades what is on the screen without touching its content: each
/// of its frames is a new picture.
#[test]
fn a_fading_transform_is_a_visible_rest_frame() {
    let motion = MotionController::default();
    let (content, ..) = buttons();
    let moving = Md3Transform::new(Default::default(), content).with_motion(
        motion.clone(),
        TransformPose {
            opacity: 0.2,
            ..Default::default()
        },
        // Short of 1, where the spring would go past what can be shown.
        TransformPose {
            opacity: 0.6,
            ..Default::default()
        },
    );
    let mut host = Host::new(moving);
    host.telemetry.reset_measurements();
    motion.set_target(1.0);
    for _ in 0..200 {
        if !host.step() {
            break;
        }
        host.frame();
    }
    host.frame();
    let count = |name: &str| {
        let json = host.telemetry.to_json();
        json.split(&format!("\"{name}\": "))
            .nth(1)
            .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|n| n.parse::<u64>().ok())
    };
    let (visible, idle) = (count("rest_frames_visible"), count("rest_frames_idle"));
    assert!(visible.is_some_and(|n| n > 3), "{visible:?}");
    // The frame that follows the last tick may repeat the final pose.
    assert!(idle.is_some_and(|n| n <= 1), "{idle:?}");
}

#[test]
fn keyboard_focus_traversal_is_recorded_without_keys() {
    let (root, button, ..) = buttons();
    let mut host = Host::new(root);
    host.telemetry.record_navigation("botoes");
    assert!(host.app.inject_key(9, false) || host.app.inject_key(9, false));
    host.frame();
    let events = host.telemetry.events();
    assert!(events.iter().any(
        |e| matches!(e.kind, InputKind::FocusChange { by_keyboard: true })
            && e.target.as_ref().map(|t| t.id) == Some(button.0)
    ));
    let json = host.telemetry.to_json();
    assert!(json.contains("\"key_category\": \"navigation\""));
    assert!(json.contains("\"tab_presses\": 1") || json.contains("\"tab_presses\": 2"));
}

// ---- Rules version 3 (corrections) -------------------------------

impl Host {
    /// Draws and ticks until nothing animates any more.
    fn settle(&mut self) {
        for _ in 0..400 {
            self.frame();
            if !self.step() {
                break;
            }
        }
    }
    fn finding(&self, id: &str) -> bool {
        self.telemetry.findings().iter().any(|f| f.id == id)
    }
}

fn group() -> (FlexContainer, WidgetId) {
    let group = Md3ButtonGroup::new(
        "Alignment",
        vec![
            ButtonGroupItem::text("Left"),
            ButtonGroupItem::text("Center"),
            ButtonGroupItem::text("Right"),
        ],
        ButtonGroupVariant::Connected,
    );
    let id = group.id;
    let mut root = FlexContainer::col();
    root.add_child(group);
    (root, id)
}

/// Moves across the three segments of the group in `id`, settling after each
/// move; returns how many moves asked for a frame.
fn sweep_segments(host: &mut Host, id: WidgetId) -> Result<usize, String> {
    let rect = host.app.widget_rect(id).ok_or("group not laid out")?;
    let mut changed = 0;
    for i in 0..3 {
        let x = rect.x + rect.width * (i as f32 + 0.5) / 3.0;
        if host
            .app
            .pointer_moved(LogicalPoint::new(x, rect.y + rect.height / 2.0))
        {
            changed += 1;
        }
        host.settle();
    }
    Ok(changed)
}

#[test]
fn hovering_button_group_segments_paints_every_hover_frame() -> Result<(), String> {
    let (root, id) = group();
    let mut host = Host::new(root);
    host.telemetry.record_navigation("grupos");
    let before = host.telemetry.frames_by_cause(FrameCause::Input);
    let changed = sweep_segments(&mut host, id)?;
    assert!(changed >= 2, "segment hover changes asked for frames");
    assert!(host.telemetry.frames_by_cause(FrameCause::Input) > before);
    assert!(
        !host.finding("perf.hover_frames_without_paint:grupos"),
        "a segment hover that changed the state layer was flagged as no paint: {}",
        host.telemetry.to_json()
    );
    Ok(())
}

#[test]
fn hover_frames_inside_a_material_surface_are_painted() -> Result<(), String> {
    let (content, id) = group();
    let root = Md3Material::new(MaterialStyle::default(), content).with_theme_surface();
    let mut host = Host::new(root);
    host.telemetry.record_navigation("materiais");
    let changed = sweep_segments(&mut host, id)?;
    assert!(changed >= 2);
    assert!(
        !host.finding("perf.hover_frames_without_paint:materiais"),
        "hover frames of an ordered scene were flagged as no paint"
    );
    Ok(())
}

#[test]
fn a_select_that_opens_on_release_is_not_a_dead_click() -> Result<(), String> {
    let select = Md3Select::new("Fruit", ["Apple", "Pear"]);
    let id = select.id;
    let mut root = FlexContainer::col();
    root.add_child(select);
    let mut host = Host::new(root);
    host.telemetry.record_navigation("selecao");
    let rect = host.app.widget_rect(id).ok_or("select not laid out")?;
    host.app.pointer_moved(center(rect));
    host.app.pointer_button(true, 0);
    let up = host.app.pointer_button(false, 0);
    assert_ne!(up, EventResponse::Ignored, "the select opens on release");
    let events = host.telemetry.events();
    assert!(events.iter().all(|e| !e.dead_click), "{events:?}");
    assert!(!host.finding("ux.dead_clicks:selecao"));
    Ok(())
}

#[test]
fn a_click_on_empty_background_is_dead() {
    let (root, ..) = buttons();
    let mut host = Host::new(root);
    host.telemetry.record_navigation("botoes");
    host.app.pointer_moved(LogicalPoint::new(700.0, 580.0));
    host.app.pointer_button(true, 0);
    host.app.pointer_button(false, 0);
    let dead: Vec<_> = host
        .telemetry
        .events()
        .into_iter()
        .filter(|e| e.dead_click)
        .collect();
    assert_eq!(dead.len(), 1);
    assert!(matches!(dead[0].kind, InputKind::PointerDown { button: 0 }));
    // A press dragged away and released elsewhere is no click at all.
    host.app.pointer_button(true, 0);
    host.app.pointer_moved(LogicalPoint::new(600.0, 500.0));
    host.app.pointer_button(false, 0);
    assert_eq!(
        host.telemetry
            .events()
            .iter()
            .filter(|e| e.dead_click)
            .count(),
        1
    );
}

#[test]
fn leaving_the_window_closes_the_hover_span() -> Result<(), String> {
    let (root, button, ..) = buttons();
    let mut host = Host::new(root);
    let rect = host.app.widget_rect(button).ok_or("button not laid out")?;
    host.app.pointer_moved(center(rect));
    host.settle();
    assert!(host.telemetry.to_json().contains("\"hover_spans\": 0"));
    host.app.pointer_left();
    assert!(
        host.telemetry.to_json().contains("\"hover_spans\": 1"),
        "CursorLeft did not close the hover span"
    );
    // Entering again opens a new span on the same button.
    host.app.pointer_moved(center(rect));
    host.app.pointer_left();
    assert!(host.telemetry.to_json().contains("\"hover_spans\": 2"));
    Ok(())
}

/// A dead click and a rage burst through the host's own input path
/// keep full records with the widgets under the pointer, and a compact
/// export that trims every raw event still carries them.
#[test]
fn dead_clicks_and_rage_bursts_keep_evidence_with_the_hit_chain() -> Result<(), String> {
    use iron_engine_ui::core::telemetry::EvidenceKind;
    let (root, button, disabled, _) = buttons();
    let mut host = Host::new(root);
    host.telemetry.record_navigation("botoes");
    // Three quick clicks on the disabled button: nothing handles them.
    let rect = host.app.widget_rect(button).ok_or("button not laid out")?;
    let off = host
        .app
        .widget_rect(disabled)
        .ok_or("button not laid out")?;
    for dx in [0.0, 4.0, 8.0] {
        let at = center(off);
        host.app.pointer_moved(LogicalPoint::new(at.x + dx, at.y));
        host.app.pointer_button(true, 0);
        host.app.pointer_button(false, 0);
    }
    let evidence = host.telemetry.evidence();
    let dead = evidence
        .iter()
        .filter(|e| e.kind == EvidenceKind::DeadClick)
        .count();
    let burst = evidence
        .iter()
        .find(|e| e.kind == EvidenceKind::RageBurst)
        .ok_or("no rage burst evidence")?;
    assert_eq!(dead, 3);
    assert_eq!(burst.clicks.len(), 3);
    assert_eq!(burst.page, evidence[0].page);
    for click in &burst.clicks {
        assert!(click.dead);
        assert!(!click.down_chain.is_empty(), "no widget under the pointer");
        assert_eq!(click.down_chain[0].type_name, "Md3Button");
        assert_eq!(click.down_chain[0].label.as_deref(), Some("Delete"));
        assert_eq!(click.down_chain, click.up_chain);
        assert!(click.down.disabled_click);
    }
    // A click on the button is not evidence.
    host.app.pointer_moved(center(rect));
    host.app.pointer_button(true, 0);
    host.app.pointer_button(false, 0);
    assert_eq!(host.telemetry.evidence().len(), evidence.len());
    let compact = host.telemetry.to_json_within(Some(0), 1);
    assert!(compact.contains("\"events_exported\":0"));
    assert_eq!(compact.matches("\"kind\":\"rage_burst\"").count(), 1);
    assert_eq!(compact.matches("\"kind\":\"dead_click\"").count(), 3);
    Ok(())
}
