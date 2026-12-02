//! A variable-height list of 10 million rows. Measures what the
//! fixed-height measures left out: building the list, scrolling
//! near the top (where each measured row corrects the estimate of every row
//! below it) and inserting at the top, and checks that the last row is drawn
//! where the list says it ends. Release only: the numbers are the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::support;
use support::*;

use iron_engine_ui::core::graph::ListPatch;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::{ItemExtent, VirtualItemProvider, VirtualList};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const W: f32 = 360.0;
const H: f32 = 400.0;
const TEN_MILLION: usize = 10_000_000;

/// Rows estimated at 40 dp; odd rows are really 90 dp tall, even ones 40.
struct Rows {
    len: usize,
    /// Estimates of 40, 50 and 60 dp in turn instead of 40 for all.
    varied: bool,
}

fn real_height(index: usize) -> f32 {
    if index % 2 == 1 {
        90.0
    } else {
        40.0
    }
}

impl VirtualItemProvider for Rows {
    fn len(&self) -> usize {
        self.len
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn estimate_height(&self, index: usize) -> f32 {
        if self.varied {
            40.0 + (index % 3) as f32 * 10.0
        } else {
            40.0
        }
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let mut row = FlexContainer::col().with_child(Md3Text::new(format!("Item {index}")));
        row.style.height = CssValue::Dp(real_height(index));
        Box::new(row)
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Item {index}")
    }
}

fn vl(root: &dyn Widget) -> &VirtualList {
    root.as_any()
        .downcast_ref::<VirtualList>()
        .expect("a VirtualList")
}

fn vl_mut(root: &mut Box<dyn Widget>) -> &mut VirtualList {
    root.as_any_mut()
        .downcast_mut::<VirtualList>()
        .expect("a VirtualList")
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

/// What the measures found, printed and checked against the budgets.
#[derive(Debug)]
struct Costs {
    build_ms: f64,
    varied_build_ms: f64,
    scroll_frame_ms: f64,
    insert_ms: f64,
}

fn list(varied: bool) -> Box<dyn Widget> {
    Box::new(
        VirtualList::new(
            Rows {
                len: TEN_MILLION,
                varied,
            },
            ItemExtent::Variable,
        )
        .with_height(H),
    )
}

fn measure() -> Costs {
    let started = Instant::now();
    let mut varied = list(true);
    Frame::draw(&mut varied, W, H);
    let varied_build_ms = ms(started);
    drop(varied);
    let started = Instant::now();
    let mut root = list(false);
    Frame::draw(&mut root, W, H);
    let build_ms = ms(started);
    // Scrolling near the top: every frame mounts rows whose real height
    // differs from the estimate, and each correction moves every row below.
    let mut frames = Vec::new();
    for _ in 0..30 {
        vl_mut(&mut root).scroll_by(150.0);
        let t = Instant::now();
        Frame::draw(&mut root, W, H);
        frames.push(ms(t));
    }
    let scroll_frame_ms = median(frames);
    let t = Instant::now();
    vl_mut(&mut root).apply_changes(&[ListPatch::Insert { index: 0, count: 1 }]);
    let insert_ms = ms(t);
    Costs {
        build_ms,
        varied_build_ms,
        scroll_frame_ms,
        insert_ms,
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn a_variable_list_of_ten_million_rows_builds_scrolls_and_inserts_in_budget() {
    let costs = (0..3).map(|_| measure()).collect::<Vec<_>>();
    let pick = |f: fn(&Costs) -> f64| median(costs.iter().map(f).collect());
    let build = pick(|c| c.build_ms);
    let varied = pick(|c| c.varied_build_ms);
    let scroll = pick(|c| c.scroll_frame_ms);
    let insert = pick(|c| c.insert_ms);
    eprintln!("10M variable: build {build:.1} ms (varied estimates {varied:.1} ms), scroll frame {scroll:.2} ms, insert {insert:.2} ms");
    assert!(scroll < 4.0, "a scroll frame near the top: {scroll:.2} ms");
    assert!(insert < 4.0, "an insert at the top: {insert:.2} ms");
    // Failed before (45 ms: an array of heights and one of sums
    // for every row); rows with the same estimate now share one entry.
    assert!(build < 20.0, "building the list: {build:.1} ms");
    // Failed before (about 63 ms: the running sums of every row were
    // written too); about 30 ms now: only the heights are, and a block's
    // sums wait for the first question about it.
    assert!(
        varied < 45.0,
        "building the list of varied estimates: {varied:.1} ms"
    );
    // Failed before (about 8.5 and 30 ms: one call through the
    // list's `dyn` provider per row); about 3 and 24 ms now: one call per
    // block of 2,048 rows. With IRON_TIME_BUDGETS only (the serial step).
    if time_budgets() {
        assert!(build < 6.0, "building the list: {build:.1} ms");
        assert!(
            varied < 28.0,
            "building the list of varied estimates: {varied:.1} ms"
        );
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn the_last_of_ten_million_variable_rows_is_drawn_where_the_list_ends() {
    last_row_at_the_end(TEN_MILLION);
}

#[test]
fn the_last_of_a_thousand_variable_rows_is_drawn_where_the_list_ends() {
    last_row_at_the_end(1_000);
}

fn last_row_at_the_end(len: usize) {
    let mut root: Box<dyn Widget> = Box::new(
        VirtualList::new(Rows { len, varied: false }, ItemExtent::Variable).with_height(H),
    );
    Frame::draw(&mut root, W, H);
    let end = vl(root.as_ref()).total_height_precise();
    vl_mut(&mut root).scroll_to_precise(end);
    let mut frame = Frame::draw(&mut root, W, H);
    for _ in 0..8 {
        frame = Frame::draw(&mut root, W, H);
    }
    let list = vl(root.as_ref());
    let last = len - 1;
    assert!(
        list.mounted_range().contains(&last),
        "{:?}",
        list.mounted_range()
    );
    let rows = root.children()[0].children();
    let row = rows.last().expect("a mounted row");
    let drawn = frame.boxes[&row.id()];
    let list_box = frame.boxes[&root.id()];
    assert_eq!(
        drawn.height,
        real_height(last),
        "the last row's real height"
    );
    assert!(
        (drawn.y + drawn.height - (list_box.y + list_box.height)).abs() < 0.5,
        "the last row ends at the list's bottom: {drawn:?} in {list_box:?}"
    );
    let total = list.total_height_precise();
    let top = list.offset_of_precise(last);
    assert_eq!(
        top + f64::from(real_height(last)),
        total,
        "the offsets add up exactly"
    );
}
