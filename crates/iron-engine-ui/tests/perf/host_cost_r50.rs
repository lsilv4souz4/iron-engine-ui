//! Cost of the host around one frame, on a page of 1,000
//! rows (a text, a button and, in the first row, a text field) inside a
//! scroll view: the event handler, the tree visit (`step_frame_with_now`)
//! and the scene (`build_main_scene`), for each kind of input. Time is noisy,
//! so the total of each scenario is asserted only when `IRON_TIME_BUDGETS` is
//! set (the battery's serial step); run it in release:
//! `cargo test --release -p iron-engine-ui --test perf host_cost_table -- --nocapture`.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3ScrollView, Md3TextField};
use std::time::{Duration, Instant};

const W: u32 = 1280;
const H: u32 = 800;
const ROWS: usize = 1000;
const FRAMES: u32 = 200;

fn page() -> Md3ScrollView {
    let mut col = FlexContainer::col();
    col.add_child(Md3TextField::new("Name"));
    for i in 0..ROWS {
        let mut row = FlexContainer::row();
        row.add_child(Md3Text::new(format!("Row {i}")));
        row.add_child(Md3Button::new("Edit", ButtonVariant::Text));
        col.add_child(row);
    }
    Md3ScrollView::new(col)
}

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new() -> Self {
        let mut host = Self {
            app: WinitApp::new("host cost", W, H).with_root(page()),
            now: Instant::now(),
        };
        for _ in 0..30 {
            host.frame();
        }
        host
    }
    /// One frame as the window makes it: the tree visit, then the scene.
    /// Returns (visit, scene) in microseconds.
    fn frame(&mut self) -> (f64, f64) {
        self.now += Duration::from_millis(16);
        let started = Instant::now();
        self.app.drain_pending_tasks();
        self.app.step_frame_with_now(self.now);
        let visited = Instant::now();
        assert!(self.app.build_main_scene(W, H));
        let done = Instant::now();
        (
            (visited - started).as_secs_f64() * 1e6,
            (done - visited).as_secs_f64() * 1e6,
        )
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or_default()
}

/// `event` runs once per frame, then the frame; medians of event, visit,
/// scene. `settle` frames after each event let animations finish.
fn measure(name: &str, settle: u32, mut event: impl FnMut(&mut WinitApp, u32)) -> f64 {
    let mut host = Host::new();
    let (mut events, mut visits, mut scenes) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..FRAMES {
        let started = Instant::now();
        event(&mut host.app, i);
        events.push(started.elapsed().as_secs_f64() * 1e6);
        let (visit, scene) = host.frame();
        visits.push(visit);
        scenes.push(scene);
        for _ in 0..settle {
            host.frame();
        }
    }
    let (e, v, s) = (median(events), median(visits), median(scenes));
    println!("{name:<40} {e:>9.1} {v:>9.1} {s:>9.1} {:>9.1}", e + v + s);
    e + v + s
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn host_cost_table() {
    println!(
        "{:<40} {:>9} {:>9} {:>9} {:>9}",
        "scenario (us, median)", "event", "visit", "scene", "total"
    );
    let rest = measure("rest (no event)", 0, |_, _| {});
    let idle_move = measure("pointer over an area with no reaction", 0, |app, i| {
        app.pointer_moved(LogicalPoint::new(900.0 + (i % 2) as f32, 400.0));
    });
    let hover = measure("pointer enters and leaves a button", 0, |app, i| {
        let x = if i % 2 == 0 { 140.0 } else { 900.0 };
        app.pointer_moved(LogicalPoint::new(x, 300.0));
    });
    let wheel = measure("wheel (one step)", 0, |app, i| {
        let dy = if i % 2 == 0 { -40.0 } else { 40.0 };
        app.inject_wheel(LogicalPoint::new(40.0, 400.0), 0.0, dy);
    });
    let tab = measure("Tab key (focus moves)", 0, |app, _| {
        app.inject_key_with(9, false, false, false);
    });
    let click = measure("click on a button", 8, |app, _| {
        app.pointer_moved(LogicalPoint::new(140.0, 300.0));
        app.pointer_button(true, 0);
        app.pointer_button(false, 0);
    });
    if crate::support::time_budgets() {
        // The totals are about 7.6 us (rest), 9.2 us (pointer over nothing),
        // 193 us (hover in and out of a button), 516 us (wheel step), 914 us (Tab)
        // and 219 us (click) (release, Windows); the limits leave room for a
        // slower run.
        assert!(rest < 20.0, "rest {rest:.1} us");
        assert!(idle_move < 25.0, "pointer over nothing {idle_move:.1} us");
        assert!(hover < 490.0, "hover in and out of a button {hover:.1} us");
        assert!(wheel < 1_300.0, "wheel step {wheel:.1} us");
        assert!(tab < 2_300.0, "Tab {tab:.1} us");
        assert!(click < 550.0, "click {click:.1} us");
    }
}
