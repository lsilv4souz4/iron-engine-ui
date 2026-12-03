//! `ObserveHud`: closed it is invisible and idle; open it shows the observer's
//! snapshot, refreshes only after `refresh_ms` of ticks and goes idle again
//! when closed.

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_runtime::observe::{
    Area, FrameRecord, Issue, ObserveConfig, Observer, QueueSample, Severity,
};
use iron_engine_ui::core::diagnostics::{UiDiagnostics, WorkCounters};
use iron_engine_ui::prelude::*;

use super::support::{self, Frame};

const W: f32 = 600.0;
const H: f32 = 400.0;

fn observer() -> Observer {
    Observer::new(ObserveConfig {
        enabled: true,
        logical_cores: 4,
        ..ObserveConfig::default()
    })
}

fn feed(observer: &Observer, issue_code: &'static str) {
    for i in 0..5 {
        let start = f64::from(i) * 16.0;
        observer.frame(FrameRecord {
            start_ms: start,
            end_ms: start + 10.0,
            cause: "input",
            ..FrameRecord::default()
        });
    }
    observer.queue(QueueSample {
        name: "io_queue_x",
        now_ms: 100.0,
        depth: 2,
        capacity: Some(8),
        max_workers: 2,
        ..QueueSample::default()
    });
    observer.issue(Issue {
        at_ms: 120.0,
        severity: Severity::Warn,
        area: Area::Other,
        code: issue_code,
        message: "something happened".to_owned(),
    });
}

fn overlay(hud: ObserveHud) -> (Frame, String) {
    let mut root: Box<dyn Widget> = Box::new(hud);
    let frame = Frame::draw(&mut root, W, H);
    let text = frame
        .overlay_text
        .iter()
        .map(|t| t.text.as_str().to_owned())
        .collect::<Vec<_>>()
        .join("\n");
    (frame, text)
}

fn draw_text(root: &mut Box<dyn Widget>) -> (Frame, String) {
    let frame = Frame::draw(root, W, H);
    let text = frame
        .overlay_text
        .iter()
        .map(|t| t.text.as_str().to_owned())
        .collect::<Vec<_>>()
        .join("\n");
    (frame, text)
}

#[test]
fn a_closed_hud_paints_nothing_and_does_not_tick() {
    let (frame, text) = overlay(ObserveHud::new(observer()));
    assert!(frame.overlay_instances.is_empty());
    assert!(frame.instances.is_empty());
    assert!(frame.text.is_empty());
    assert!(text.is_empty());

    let mut hud = ObserveHud::new(observer());
    assert!(!hud.is_open());
    assert!(!hud.tick(0.016));
    // Absolute 1 dp anchor: it adds nothing to the parent flow.
    let laid = support::std_layout(&mut hud, W);
    assert!(laid.is_ok(), "{laid:?}");
    let rect = laid.unwrap_or_default();
    assert!(rect.width <= 1.0 && rect.height <= 1.0, "{rect:?}");
}

#[test]
fn an_open_hud_shows_the_snapshot() {
    let observer = observer();
    feed(&observer, "hud_issue_one");
    let hud = ObserveHud::new(observer);
    let handle = hud.handle();
    let mut root: Box<dyn Widget> = Box::new(hud);
    handle.set_open(true);
    assert!(root.tick(0.016), "an open HUD keeps ticking");
    let (frame, text) = draw_text(&mut root);
    assert!(!frame.overlay_instances.is_empty(), "panel drawn");
    for needle in [
        "Observe", "CPU", "GPU", "Frames", "Actions", "Queues", "Issues",
    ] {
        assert!(text.contains(needle), "{needle} missing in:\n{text}");
    }
    assert!(text.contains("io_queue_x"), "queue name in:\n{text}");
    assert!(text.contains("2/8"), "depth/capacity in:\n{text}");
    assert!(text.contains("hud_issue_one"), "issue code in:\n{text}");
    assert!(text.contains("of 4 cores"), "core count in:\n{text}");
}

#[test]
fn it_refreshes_only_after_the_refresh_interval() {
    let observer = observer();
    feed(&observer, "hud_issue_one");
    let hud = ObserveHud::new(observer.clone()).with_refresh_ms(250.0);
    let handle = hud.handle();
    let mut root: Box<dyn Widget> = Box::new(hud);
    handle.set_open(true);
    root.tick(0.016);
    observer.issue(Issue {
        at_ms: 500.0,
        severity: Severity::Error,
        area: Area::Other,
        code: "hud_issue_two",
        message: "later".to_owned(),
    });
    for _ in 0..10 {
        root.tick(0.016); // 160 ms after the first read
    }
    let (_, text) = draw_text(&mut root);
    assert!(
        !text.contains("hud_issue_two"),
        "refreshed too early:\n{text}"
    );
    for _ in 0..7 {
        root.tick(0.016); // 272 ms in total
    }
    let (_, text) = draw_text(&mut root);
    assert!(text.contains("hud_issue_two"), "never refreshed:\n{text}");
}

#[test]
fn escape_closes_and_a_closed_hud_stops_ticking() {
    let hud = ObserveHud::new(observer());
    let handle = hud.handle();
    let mut root: Box<dyn Widget> = Box::new(hud);
    let boxes = std::collections::HashMap::new();
    let escape = support::key(27);
    assert_eq!(
        root.handle_global_shortcut(&escape, &boxes),
        EventResponse::Ignored,
        "Escape is not taken while closed"
    );
    handle.toggle();
    assert!(root.tick(0.016));
    assert_eq!(
        root.handle_global_shortcut(&escape, &boxes),
        EventResponse::Consumed
    );
    assert!(!handle.is_open());
    assert!(!root.tick(0.016));
    let (frame, text) = draw_text(&mut root);
    assert!(frame.overlay_instances.is_empty() && text.is_empty());
}

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(64);
        let app = WinitApp::new("observe hud", W as u32, H as u32)
            .with_diagnostics(diagnostics.clone())
            .with_root(root);
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        host.settle();
        host
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    fn settle(&mut self) {
        for _ in 0..80 {
            self.frame();
            if !self.step() {
                break;
            }
        }
        self.frame();
        self.step();
    }
    fn counters(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn assert_idle(&mut self, what: &str) {
        let before = self.counters();
        for _ in 0..30 {
            assert!(!self.step(), "{what} keeps the host busy");
        }
        assert_eq!(
            self.counters().since(before).performed(),
            WorkCounters::default(),
            "idle steps of {what}"
        );
    }
}

#[test]
fn the_host_is_idle_while_closed_busy_while_open_and_idle_again_after() {
    let hud = ObserveHud::new(observer());
    let handle = hud.handle();
    let mut host = Host::new(hud);
    host.assert_idle("a closed HUD");

    handle.set_open(true);
    host.frame();
    assert!(host.step(), "an open HUD is the only periodic work");
    host.frame();
    assert!(host.step());

    handle.set_open(false);
    host.frame();
    host.step();
    host.settle();
    host.assert_idle("a closed-again HUD");
}
