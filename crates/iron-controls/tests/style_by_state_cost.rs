//! Cost of painting and ticking the controls that take a style by state, with
//! no state patch anywhere. Run by hand, in release:
//! `cargo test --release -p iron-controls --test style_by_state_cost -- --ignored --nocapture`

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    clippy::print_stdout
)]

use std::hint::black_box;
use std::time::Instant;

use iron_controls::actions::{ButtonVariant, Md3Button, Md3Fab};
use iron_controls::icon_button::Md3IconButton;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::testing::render;

const ROUNDS: usize = 15;
const ITERATIONS: u32 = 400_000;

fn measure(name: &str, mut root: Box<dyn Widget>) {
    let theme = ThemeManager::default();
    let id = root.id();
    let rect = *render(&mut root, &theme).boxes.get(&id).expect("box");
    root.handle_event(&DomEvent::pointer_move(rect.x + 4.0, rect.y + 4.0), rect);
    for _ in 0..240 {
        root.tick(0.016);
    }
    let (mut out, mut text) = (Vec::with_capacity(8), Vec::with_capacity(8));
    let (mut paint, mut tick) = (f64::MAX, f64::MAX);
    for _ in 0..ROUNDS {
        let start = Instant::now();
        for _ in 0..ITERATIONS {
            out.clear();
            text.clear();
            root.render(rect, rect, &theme, &mut out);
            root.render_text(rect, rect, &theme, &mut text);
            black_box((&out, &text));
        }
        paint = paint.min(start.elapsed().as_nanos() as f64 / f64::from(ITERATIONS));
        let start = Instant::now();
        for _ in 0..ITERATIONS {
            black_box(root.tick(black_box(0.016)));
        }
        tick = tick.min(start.elapsed().as_nanos() as f64 / f64::from(ITERATIONS));
    }
    println!("COST {name}: paint {paint:.1} ns, tick {tick:.1} ns");
}

fn measure_resolve() {
    use iron_controls::widget_kit::style::{paint_surface, resolve, StyleOverride};
    use iron_engine_core::layout::engine::LayoutRect;
    use md3_design::app_style::StyleSlot;
    let theme = ThemeManager::default();
    let local = StyleOverride::NONE;
    let rect = LayoutRect::new(0.0, 0.0, 56.0, 56.0);
    let (mut a, mut b) = (f64::MAX, f64::MAX);
    for _ in 0..ROUNDS {
        let start = Instant::now();
        for _ in 0..ITERATIONS {
            black_box(resolve(
                black_box(&theme),
                StyleSlot::Fab,
                black_box(&local),
                56.0,
            ));
        }
        a = a.min(start.elapsed().as_nanos() as f64 / f64::from(ITERATIONS));
        let slot = resolve(&theme, StyleSlot::Fab, &local, 56.0);
        let start = Instant::now();
        for _ in 0..ITERATIONS {
            black_box(paint_surface(&theme, black_box(&slot), rect, rect, 1.0));
        }
        b = b.min(start.elapsed().as_nanos() as f64 / f64::from(ITERATIONS));
    }
    println!("COST resolve {a:.1} ns, paint_surface {b:.1} ns");
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn cost_with_no_state_patch() {
    measure_resolve();
    measure(
        "button",
        Box::new(Md3Button::new("Save", ButtonVariant::Filled)),
    );
    measure(
        "icon button",
        Box::new(Md3IconButton::new("M0 0h24v24H0z", "Add")),
    );
    measure("fab", Box::new(Md3Fab::regular("M0 0h24v24H0z", "Add")));
}
