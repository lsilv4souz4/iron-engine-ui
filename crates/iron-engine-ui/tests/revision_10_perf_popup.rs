//! `PopupHost` no longer clones the popup (with all its items)
//! twice per paint while it is visible.
//!
//! Counting through a global allocator, in the same mold as `alloc_per_frame.rs`: only the
//! thread that opened the measurement counts, so parallel tests do not mix.
//! Correct painting costs one placed copy drawn by reference; the
//! old one cost one extra copy inside `render_popup` (and another in the text).
#![allow(unsafe_code)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_ui::{
    layout::LayoutRect,
    prelude::*,
    widgets::{Md3Button, Md3ContextMenu, Md3MenuItem, PopupHost},
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::atomic::{AtomicU64, Ordering},
};

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

struct Counting;

fn note() {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

// SAFETY: every method forwards its arguments unchanged to `System`, which upholds
// the `GlobalAlloc` contract; the counter is an atomic and the flag is a
// const-initialised thread local, so counting itself never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc(layout)
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc_zeroed(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Allocations requested on this thread while `f` runs.
fn allocations<R>(f: impl FnOnce() -> R) -> (R, u64) {
    let a0 = ALLOCATIONS.load(Ordering::Relaxed);
    COUNTING.with(|c| c.set(true));
    let result = f();
    COUNTING.with(|c| c.set(false));
    (result, ALLOCATIONS.load(Ordering::Relaxed) - a0)
}

const ITEMS: usize = 200;

fn many_items() -> Vec<Md3MenuItem> {
    (0..ITEMS)
        .map(|i| Md3MenuItem::new(format!("item{i}"), format!("Item numero {i}")))
        .collect()
}

#[test]
fn open_popup_paint_does_not_clone_the_menu_per_pass() {
    let theme = ThemeManager::default();
    let anchor = LayoutRect::new(20.0, 20.0, 100.0, 40.0);
    let viewport = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let mut host = PopupHost::new(
        Md3Button::new("Abrir", ButtonVariant::Filled),
        Md3ContextMenu::new(many_items()),
    );
    host.open();

    // Cost of one clone of the menu (all items), the unit the paint is measured in.
    let (_, one_clone) = allocations(|| host.popup().clone());
    assert!(
        one_clone > 0,
        "the menu clone must allocate for the test to mean anything"
    );
    let slack = one_clone / 4;

    let mut out = Vec::with_capacity(1 << 16);
    let mut text = Vec::with_capacity(1 << 16);
    // Warm up so lazy caches do not count against the measurements.
    host.paint_popup(anchor, viewport, &theme, &mut out);
    host.paint_popup_text(anchor, viewport, &theme, &mut text);
    out.clear();
    text.clear();

    // Cost of the work a paint must do: one placed copy, drawn from a reference.
    let (placed, placing) = allocations(|| host.placed(anchor, viewport));
    assert!(placed.is_open());
    // The bounds the paint passes as `rect`, then the draw itself (which
    // computes the bounds again, inside `Widget::render`).
    let (bounds, bounds_cost) = allocations(|| placed.bounds());
    let ((), drawing) = allocations(|| {
        Widget::render(&placed, bounds, viewport, &theme, &mut out);
    });
    out.clear();
    let ((), drawing_text) = allocations(|| {
        Widget::render_text(&placed, bounds, viewport, &theme, &mut text);
    });
    text.clear();

    // Ideal paint: one placed copy, drawn from a reference. The old code added a
    // full menu clone on top of that (inside `render_popup`), one per text too.
    let ideal = placing + bounds_cost + drawing;
    let ((), paint) = allocations(|| host.paint_popup(anchor, viewport, &theme, &mut out));
    assert!(
        paint <= ideal + slack,
        "paint_popup allocated {paint}; ideal {ideal} (placed {placing}, bounds {bounds_cost}, draw {drawing}; one clone = {one_clone})"
    );

    let ideal_text = placing + bounds_cost + drawing_text;
    let ((), paint_text) =
        allocations(|| host.paint_popup_text(anchor, viewport, &theme, &mut text));
    assert!(
        paint_text <= ideal_text + slack,
        "paint_popup_text allocated {paint_text}; ideal {ideal_text} (one clone = {one_clone})"
    );
}
