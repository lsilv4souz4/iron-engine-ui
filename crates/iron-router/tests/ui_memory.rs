#![cfg_attr(
    any(not(feature = "ui"), target_arch = "wasm32"),
    allow(missing_docs)
)]
#![cfg(feature = "ui")]
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! E64.13 (D-D): the memory of hidden screens, measured, and the default
//! limit that follows from it.
//!
//! The process's resident memory (`ProcessMetrics::resident_bytes`, the
//! working set on Windows) is read before and after `COUNT` screens of
//! `WIDGETS` widgets are mounted and hidden, with no limit. The number per
//! screen is printed:
//!
//! ```text
//! IRON_MEM_WIDGETS=120 IRON_MEM_COUNT=300 cargo test -p iron-router \
//!     --features ui --test ui_memory -- --nocapture
//! ```
//!
//! Run each size in its own process: the memory a run frees is reused by
//! the next one, which would undercount it. Where the platform does not
//! tell the resident memory the measurement is skipped; the check of the
//! default limit always runs.

mod common;

use common::Route;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::{ButtonVariant, Md3Button, Md3Text, Md3TextField};
use iron_router::ui::{Router, RouterView};
use iron_router::Navigator;

/// A screen of `widgets` widgets: a title, then buttons and, every fourth,
/// a text field.
fn screen(widgets: usize) -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.add_child(Md3Text::new("A screen of the app"));
    for index in 0..widgets {
        if index % 4 == 3 {
            col.add_child(Md3TextField::new(format!("Field {index}")));
        } else {
            col.add_child(Md3Button::new(
                format!("Button number {index}"),
                ButtonVariant::Tonal,
            ));
        }
    }
    Box::new(col)
}

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn resident() -> Option<u64> {
    iron_engine_ui::platform::shared().process.resident_bytes()
}

fn pushed(widgets: usize, count: usize, limit: usize) -> (RouterView<Route>, Option<u64>) {
    let router = Router::new(Navigator::builder(Route::Cameras, ()).build());
    let mut view =
        RouterView::new(router.clone(), move |_: &Route| screen(widgets)).with_hidden_limit(limit);
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(412.0, 900.0);
    view.layout(&mut engine, &ctx);
    let before = resident();
    for id in 0..count {
        router.push(Route::Camera { id: id as u32 });
        view.layout(&mut engine, &ctx);
    }
    let grown = resident()
        .zip(before)
        .map(|(after, before)| after.saturating_sub(before));
    (view, grown)
}

#[test]
fn hidden_screens_have_a_measured_cost_and_a_default_limit_that_follows() {
    let widgets = env("IRON_MEM_WIDGETS", 30);
    let count = env("IRON_MEM_COUNT", 200);
    let (view, grown) = pushed(widgets, count, usize::MAX);
    assert_eq!(
        view.mounted_count(),
        count + 1,
        "no limit keeps every screen"
    );
    if let Some(grown) = grown {
        eprintln!(
            "{widgets} widgets per screen, {count} screens: {} KiB resident, {} KiB per hidden screen",
            grown / 1024,
            grown / 1024 / count as u64
        );
    }
    drop(view);
    // The default view: 50 screens pushed, the hidden ones bounded.
    let limit = RouterView::<Route>::DEFAULT_HIDDEN_LIMIT;
    assert!(limit < usize::MAX, "the default must be finite");
    let (view, _) = pushed(widgets, 50, limit);
    assert!(
        view.mounted_count() <= limit + 1,
        "50 screens pushed: {} mounted, limit {limit}",
        view.mounted_count()
    );
}
