//! The keyed view and the deferred block take part in the retained
//! contract. Before, a `DynamicView` was never clean (it had no marks), and a
//! `Md3Deferred` not yet mounted was laid out on every pass even far out of
//! sight, so every frame of a page holding one laid the whole page out again
//! and repainted.
//!
//! Each widget alone settles to frames the paint cache skips whole; and every
//! change it handles (a source change, a mount, a background job ready, a
//! block coming into view) is on the next frames exactly as a twin window
//! that paints everything from scratch every frame draws it. The twin keeps
//! its marks away from the live window's caches (see `retained_twin`), so a
//! change that marks nothing fails here.
use iron_engine_ui::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::retained_twin::Twin;

fn column() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0).with_gap(12.0);
    col
}

/// A view keyed by `page` (capped at 3): key 2 builds two rows, the others
/// one. `builds` counts the builds.
fn view_page(page: Signal<u32>, builds: Rc<Cell<u32>>) -> (FlexContainer, WidgetId) {
    let view = DynamicView::new(
        move || page.get().min(3),
        move |key: &u32| {
            builds.set(builds.get() + 1);
            let mut rows: Vec<Box<dyn Widget>> =
                vec![Box::new(Md3Text::new(format!("R50 page {key}")))];
            if *key == 2 {
                rows.push(Box::new(Md3Text::new("R50 line extra")));
            }
            rows
        },
    )
    .with_name("R50-14");
    let id = view.id();
    let mut col = column();
    col.add_child(view);
    col.add_child(Md3Text::new("R50 below the view"));
    (col, id)
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_keyed_view_at_rest_skips_its_frames() {
    let mut twin = Twin::new(|| view_page(Signal::new(0), Rc::new(Cell::new(0))));
    twin.assert_rests("keyed view");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_keyed_view_shows_a_source_change_on_the_next_frame() {
    let pages = RefCell::new(Vec::new());
    let builds = RefCell::new(Vec::new());
    let mut twin = Twin::new(|| {
        let page = Signal::new(0_u32);
        let count = Rc::new(Cell::new(0));
        pages.borrow_mut().push(page);
        builds.borrow_mut().push(count.clone());
        view_page(page, count)
    });
    let pages = pages.into_inner();
    let builds = builds.into_inner();
    let built = || builds.first().map(|b| b.get()).unwrap_or_default();
    twin.assert_rests("keyed view before the change");
    for (page, shown) in [(1, "R50 page 1"), (2, "R50 line extra"), (5, "R50 page 3")] {
        twin.outside(&pages, |p| p.set(page));
        twin.frames(1);
        assert!(
            twin.live_shows(shown),
            "page {page}: the view was not rebuilt on the next frame"
        );
        twin.compare(&format!("page {page} (next frame)"));
        twin.assert_same(&format!("page {page}"));
        twin.assert_rests(&format!("keyed view on page {page}"));
    }
    // A read changes, the key does not (still 3): no rebuild, still at rest.
    let before = built();
    twin.outside(&pages, |p| p.set(7));
    twin.assert_same("same key");
    assert_eq!(built(), before, "an unchanged key rebuilt the view");
    twin.assert_rests("keyed view after an unchanged key");
}

/// A key that reads no signal is never told of a change: the view reads it
/// again on every pass (outside the contract), and a change still shows.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_key_that_reads_no_signal_still_shows_its_change() {
    let buttons = RefCell::new(Vec::new());
    let build = || {
        let cell = Rc::new(Cell::new(0_u32));
        let read = cell.clone();
        let view = DynamicView::new(
            move || read.get(),
            |n: &u32| vec![Box::new(Md3Text::new(format!("R50 cell {n}"))) as Box<dyn Widget>],
        );
        let id = view.id();
        let bump = Md3Button::new("R50 add", ButtonVariant::Tonal)
            .with_on_click(move || cell.set(cell.get() + 1));
        buttons.borrow_mut().push(bump.id);
        let mut col = column();
        col.add_child(view);
        col.add_child(bump);
        (col, id)
    };
    let mut twin = Twin::new(build);
    let button = buttons.borrow().first().copied();
    let at = twin.center_of(button);
    twin.click(at);
    twin.frames(1);
    assert!(
        twin.live_shows("R50 cell 1"),
        "the plain key was not read again"
    );
    twin.compare("plain key (next frame)");
    twin.assert_same("plain key");
}

/// A spacer `spacer` dp tall, then a deferred block (staggered or not).
fn deferred_page(spacer: f32, staggered: bool) -> (FlexContainer, WidgetId) {
    let mut gap = Md3Surface::default();
    gap.flex_style = gap
        .flex_style
        .clone()
        .with_height(CssValue::Dp(spacer))
        .with_width(CssValue::Dp(100.0));
    gap.flex_style.flex_shrink = 0.0;
    let block = Md3Deferred::new(|| Box::new(Md3Text::new("R50 mounted")) as Box<dyn Widget>)
        .with_staggered(staggered)
        .with_placeholder_height(80.0);
    let id = block.id();
    let mut col = column();
    col.add_child(gap);
    col.add_child(block);
    col.add_child(Md3Text::new("R50 below the block"));
    (col, id)
}

fn mounted(app: &WinitApp) -> Vec<bool> {
    let mut found = Vec::new();
    if let Some(root) = app.root_widget() {
        iron_engine_ui::core::widget::walk_semantic(root, &mut |w| {
            if let Some(block) = w.downcast_ref::<Md3Deferred>() {
                found.push(block.is_mounted());
            }
        });
    }
    found
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_deferred_block_out_of_sight_rests_unmounted() {
    let mut twin = Twin::new(|| deferred_page(900.0, false));
    twin.assert_rests("deferred block out of sight");
    assert_eq!(mounted(&twin.live), [false], "nothing asked for the block");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_mounted_deferred_block_rests() {
    for staggered in [false, true] {
        let mut twin = Twin::new(|| deferred_page(20.0, staggered));
        assert!(twin.live_shows("R50 mounted"), "visible at once: mounted");
        twin.compare(&format!("mounted (staggered {staggered})"));
        twin.assert_rests(&format!("mounted block (staggered {staggered})"));
    }
}

/// The spacer shrinks and the block comes into view: painting it asks for
/// the mount, which the next frames show as a fresh window does.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_deferred_block_mounts_when_it_comes_into_view() {
    for staggered in [false, true] {
        let mut twin = Twin::new(|| deferred_page(900.0, staggered));
        twin.assert_rests("out of sight");
        twin.change_first::<Md3Surface>(|s| {
            s.flex_style = s.flex_style.clone().with_height(CssValue::Dp(20.0));
        });
        // One frame paints the placeholder in view (and asks), the next
        // mounts it.
        twin.frames(2);
        assert!(
            twin.live_shows("R50 mounted"),
            "staggered {staggered}: the block in view did not mount"
        );
        twin.compare(&format!("in view (staggered {staggered}, next frames)"));
        twin.assert_same(&format!("in view (staggered {staggered})"));
        assert_eq!(mounted(&twin.live), [true]);
        twin.assert_rests(&format!("mounted in view (staggered {staggered})"));
    }
}

/// Several staggered blocks in view mount one per frame, and then rest.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn staggered_blocks_in_view_all_mount_and_rest() {
    let build = || {
        let mut col = column();
        // The placeholders take the column's width: give it one.
        col.style.width = CssValue::Dp(400.0);
        let mut first = None;
        for i in 0..3 {
            let block = Md3Deferred::new(move || {
                Box::new(Md3Text::new(format!("R50 block {i}"))) as Box<dyn Widget>
            })
            .with_staggered(true)
            .with_placeholder_height(40.0);
            first.get_or_insert(block.id());
            col.add_child(block);
        }
        let id = first.unwrap_or_else(|| col.id());
        (col, id)
    };
    let mut twin = Twin::new(build);
    assert_eq!(mounted(&twin.live), [true, true, true]);
    twin.compare("staggered blocks");
    twin.assert_rests("staggered blocks mounted");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_background_block_shows_its_data_once_ready_and_rests() {
    let build = || {
        let block = Md3Deferred::background(
            || (1..=100_u32).sum::<u32>(),
            |sum| Box::new(Md3Text::new(format!("R50 background {sum}"))) as Box<dyn Widget>,
        )
        .with_placeholder_height(60.0);
        let id = block.id();
        let mut col = column();
        col.add_child(block);
        col.add_child(Md3Text::new("R50 below the background"));
        (col, id)
    };
    let mut twin = Twin::new(build);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while mounted(&twin.live) != [true] || mounted(&twin.fresh) != [true] {
        assert!(
            std::time::Instant::now() < deadline,
            "the background job never mounted"
        );
        std::thread::sleep(Duration::from_millis(2));
        twin.frames(1);
    }
    twin.frames(1);
    assert!(twin.live_shows("R50 background 5050"));
    twin.compare("background data mounted");
    twin.assert_rests("background block mounted");
}
