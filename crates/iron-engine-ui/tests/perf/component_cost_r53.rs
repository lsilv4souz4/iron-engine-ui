//! Cost of a mark beside 200 components whose drawn
//! fields became private. After any mark, the containers ask every
//! child whether it is clean; a component with a paint key recomputed it on
//! each of those questions. The page is a button followed by 200 of one
//! kind in a scroll view at 1280 x 800; medians of 120 frames, release: a
//! frame at rest and a hover over the button (in and out). Time is noisy, so
//! it is asserted only when `IRON_TIME_BUDGETS` is set (the battery's serial
//! step); run it in release:
//! `cargo test --release -p iron-engine-ui --test perf component_neighbour_cost_table -- --nocapture`.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3CircularProgress, Md3ContextMenu, Md3FileDropZone, Md3LinearProgress, Md3LoadingIndicator,
    Md3MenuItem, Md3ScrollView, Md3Select, Md3Tooltip,
};
use std::time::{Duration, Instant};

const W: u32 = 1280;
const H: u32 = 800;
const COUNT: usize = 200;
const FRAMES: u32 = 120;

type Make = fn() -> Box<dyn Widget>;

fn kinds() -> Vec<(&'static str, Make)> {
    vec![
        ("Md3Text", || Box::new(Md3Text::new("Row"))),
        ("Md3LinearProgress", || {
            Box::new(Md3LinearProgress::determined(0.4))
        }),
        ("Md3CircularProgress", || {
            Box::new(Md3CircularProgress::determined(0.4))
        }),
        ("Md3FileDropZone", || Box::new(Md3FileDropZone::default())),
        ("Md3LoadingIndicator", || {
            Box::new(Md3LoadingIndicator::determinate("Loading", 0.5))
        }),
        ("Md3Tooltip", || Box::new(Md3Tooltip::new("Hint"))),
        ("Md3ContextMenu", || {
            Box::new(Md3ContextMenu::new(vec![Md3MenuItem::new("a", "Open")]))
        }),
        ("Md3Select", || {
            Box::new(Md3Select::new("Color", ["Blue", "Green"]))
        }),
        ("Md3TextField", || Box::new(Md3TextField::new("Name"))),
        ("Md3Button", || {
            Box::new(Md3Button::new("Save", ButtonVariant::Filled))
        }),
    ]
}

fn frame(app: &mut WinitApp, now: &mut Instant) -> f64 {
    *now += Duration::from_millis(16);
    let started = Instant::now();
    app.drain_pending_tasks();
    app.step_frame_with_now(*now);
    assert!(app.build_main_scene(W, H));
    started.elapsed().as_secs_f64() * 1e6
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or_default()
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn component_neighbour_cost_table() {
    println!(
        "{:<20} {:>9} {:>14}",
        "component (us)", "rest", "neighbour hover"
    );
    let mut over = Vec::new();
    for (name, make) in kinds() {
        let button = Md3Button::new("Neighbour", ButtonVariant::Filled);
        let id = button.id();
        let mut col = FlexContainer::col();
        col.add_child(button);
        for _ in 0..COUNT {
            col.add_child_box(make());
        }
        let mut app = WinitApp::new("component cost", W, H).with_root(Md3ScrollView::new(col));
        let mut now = Instant::now();
        for _ in 0..30 {
            frame(&mut app, &mut now);
        }
        let rect = app.widget_rect(id).unwrap_or_default();
        let inside = LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let outside = LogicalPoint::new(1200.0, 780.0);
        let (mut rest, mut hover) = (Vec::new(), Vec::new());
        for _ in 0..FRAMES {
            rest.push(frame(&mut app, &mut now));
        }
        for i in 0..FRAMES {
            let started = Instant::now();
            app.pointer_moved(if i % 2 == 0 { inside } else { outside });
            let event = started.elapsed().as_secs_f64() * 1e6;
            hover.push(event + frame(&mut app, &mut now));
            for _ in 0..8 {
                frame(&mut app, &mut now);
            }
        }
        let (rest, hover) = (median(rest), median(hover));
        println!("{name:<20} {rest:>9.1} {hover:>14.1}");
        // A frame at rest costs about 1 us and a hover over the neighbour
        // button 16 to 21 us (the slowest, the loading indicator) (release,
        // Windows); the limits leave room for a slower run.
        if rest >= 5.0 {
            over.push(format!("{name}: frame at rest {rest:.1} us (limit 5)"));
        }
        if hover >= 52.0 {
            over.push(format!("{name}: hover {hover:.1} us (limit 52)"));
        }
    }
    if crate::support::time_budgets() {
        assert!(over.is_empty(), "over budget: {over:#?}");
    }
}
