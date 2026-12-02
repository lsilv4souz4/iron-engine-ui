//! Cost of the common components, the baseline of the
//! iron-controls and iron-components. For each kind, a page of
//! 200 of them in a scroll view at 1280 x 800; medians of 60 frames, release:
//! the first frame (mount, layout, scene), a frame at rest, a hover over the
//! first one (in and out) and a click on it. Time is noisy, so the frame at
//! rest and the hover are asserted only when `IRON_TIME_BUDGETS` is set (the
//! battery's serial step); run it in release:
//! `cargo test --release -p iron-engine-ui --test perf component_cost_table -- --nocapture`.
#![cfg(not(target_arch = "wasm32"))]

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3ScrollView;
use std::time::{Duration, Instant};

const W: u32 = 1280;
const H: u32 = 800;
const COUNT: usize = 200;
const FRAMES: u32 = 60;

type Make = fn(usize) -> Box<dyn Widget>;

fn kinds() -> Vec<(&'static str, Make)> {
    vec![
        ("Md3Text", |i| Box::new(Md3Text::new(format!("Row {i}")))),
        ("Md3Button", |_| {
            Box::new(Md3Button::new("Save", ButtonVariant::Filled))
        }),
        ("Md3IconButton", |_| {
            Box::new(Md3IconButton::new("", "Play"))
        }),
        ("Md3Checkbox", |_| {
            Box::new(Md3Checkbox::new(CheckState::Unchecked))
        }),
        ("Md3Switch", |_| Box::new(Md3Switch::new(false))),
        ("Md3Chip", |_| Box::new(Md3Chip::new("Filter"))),
        ("Md3Slider", |_| {
            Box::new(Md3Slider::new("Volume", 0.0, 100.0, 50.0))
        }),
        ("Md3Rating", |_| Box::new(Md3Rating::new("Note", 3.0))),
        ("Md3ToggleButton", |_| {
            Box::new(Md3ToggleButton::new("Bold", ToggleButtonVariant::Filled))
        }),
        ("Md3TextField", |_| Box::new(Md3TextField::new("Name"))),
        ("Md3Card", |i| {
            let mut card = Md3Card::new(CardVariant::Filled);
            card.add_child(Md3Text::new(format!("Card {i}")));
            Box::new(card)
        }),
    ]
}

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    /// One frame as the window makes it; returns its time in microseconds.
    fn frame(&mut self) -> f64 {
        self.now += Duration::from_millis(16);
        let started = Instant::now();
        self.app.drain_pending_tasks();
        self.app.step_frame_with_now(self.now);
        assert!(self.app.build_main_scene(W, H));
        started.elapsed().as_secs_f64() * 1e6
    }
}

fn page(make: Make) -> (Md3ScrollView, WidgetId) {
    let mut col = FlexContainer::col();
    let mut first = WidgetId(0);
    for i in 0..COUNT {
        let widget = make(i);
        if i == 0 {
            first = widget.id();
        }
        col.add_child_box(widget);
    }
    (Md3ScrollView::new(col), first)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or_default()
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn component_cost_table() {
    println!(
        "{:<18} {:>10} {:>9} {:>9} {:>9}",
        "component (us)", "1st frame", "rest", "hover", "click"
    );
    let mut over = Vec::new();
    for (name, make) in kinds() {
        let mut firsts = Vec::new();
        for _ in 0..5 {
            let (root, _) = page(make);
            let mut host = Host {
                app: WinitApp::new("component cost", W, H).with_root(root),
                now: Instant::now(),
            };
            firsts.push(host.frame());
        }
        let (root, first) = page(make);
        let mut host = Host {
            app: WinitApp::new("component cost", W, H).with_root(root),
            now: Instant::now(),
        };
        for _ in 0..30 {
            host.frame();
        }
        let rect = host.app.widget_rect(first).unwrap_or_default();
        let inside = LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let outside = LogicalPoint::new(1200.0, 780.0);
        let (mut rest, mut hover, mut click) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..FRAMES {
            rest.push(host.frame());
        }
        for i in 0..FRAMES {
            let started = Instant::now();
            host.app
                .pointer_moved(if i % 2 == 0 { inside } else { outside });
            let event = started.elapsed().as_secs_f64() * 1e6;
            hover.push(event + host.frame());
            for _ in 0..8 {
                host.frame();
            }
        }
        for _ in 0..FRAMES {
            host.app.pointer_moved(inside);
            let started = Instant::now();
            host.app.pointer_button(true, 0);
            host.app.pointer_button(false, 0);
            let event = started.elapsed().as_secs_f64() * 1e6;
            click.push(event + host.frame());
            for _ in 0..30 {
                host.frame();
            }
        }
        let (rest, hover) = (median(rest), median(hover));
        println!(
            "{name:<18} {:>10.0} {rest:>9.1} {hover:>9.1} {:>9.1}",
            median(firsts),
            median(click)
        );
        // A frame at rest costs about 1 us (5.3 us for a card) and a hover
        // 15 to 19 us (1.1 us for a text, 2.1 us for a text field, 34 us for a card)
        // (release, Windows); the limits leave room for a slower run.
        let rest_max = if name == "Md3Card" { 14.0 } else { 5.0 };
        let hover_max = match name {
            "Md3Text" => 5.0,
            "Md3TextField" => 6.0,
            "Md3Card" => 86.0,
            _ => 50.0,
        };
        if rest >= rest_max {
            over.push(format!(
                "{name}: frame at rest {rest:.1} us (limit {rest_max})"
            ));
        }
        if hover >= hover_max {
            over.push(format!("{name}: hover {hover:.1} us (limit {hover_max})"));
        }
    }
    if crate::support::time_budgets() {
        assert!(over.is_empty(), "over budget: {over:#?}");
    }
}
