//! Lists and grids of tens of millions of rows keep every row where
//! it belongs. 52 dp x 10 million rows is 520 million dp, past the 24-bit
//! mantissa of an `f32` (spacing 32 dp from 2^28 dp, 64 dp from 2^29 dp):
//! the scroll offset and the row positions are kept in `f64` and only the
//! distance to the viewport becomes an `f32`. Each test checks what is
//! drawn (layout boxes of the mounted rows), what a click hits and where a
//! keyboard move lands, at the end of the list and in its middle. Each test
//! builds its own widgets: no shared state, no timers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::support;
use support::*;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::core::scroll_controller::{ScrollAlign, ScrollBehavior};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::data_grid::RowProvider;
use iron_engine_ui::widgets::{
    CellValue, Column, ItemExtent, ListSelection, Md3DataGrid, Md3VirtualGrid, Md3VirtualList,
    VirtualItemProvider, VirtualList,
};

const ROW: f32 = 52.0;
const W: f32 = 360.0;
const H: f32 = 400.0;
const TEN_MILLION: usize = 10_000_000;
const FIFTY_MILLION: usize = 50_000_000;

/// `len` rows built on demand (nothing per row is stored).
struct Rows {
    len: usize,
}

impl VirtualItemProvider for Rows {
    fn len(&self) -> usize {
        self.len
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        Box::new(Md3Text::new(format!("Item {index}")))
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Item {index}")
    }
}

fn list(len: usize) -> Box<dyn Widget> {
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(Rows { len }, ItemExtent::Fixed(ROW)).with_height(H));
    Frame::draw(&mut root, W, H);
    root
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

/// The drawn rows: every mounted row's layout box is 52 dp tall, sits
/// exactly 52 dp below the one before and where `item_rect` says.
fn assert_drawn_rows(root: &dyn Widget, frame: &Frame) {
    let list = vl(root);
    let rows = root.children()[0].children();
    let range = list.mounted_range();
    assert_eq!(rows.len(), range.len(), "one row per mounted item");
    let mut previous: Option<LayoutRect> = None;
    for (k, row) in rows.iter().enumerate() {
        let index = range.start + k;
        let drawn = frame.boxes[&row.id()];
        assert_eq!(drawn.height, ROW, "row {index} is drawn {ROW} dp tall");
        assert_eq!(
            drawn.y,
            list.item_rect(index).y,
            "row {index} is drawn where item_rect places it"
        );
        if let Some(p) = previous {
            assert_eq!(
                drawn.y - p.y,
                ROW,
                "row {index} starts {ROW} dp below row {}",
                index - 1
            );
        }
        previous = Some(drawn);
    }
}

/// A click at (`x`, `y`) sent to `target` (the widget that owns the rows).
fn click_at(root: &mut Box<dyn Widget>, target: WidgetId, x: f32, y: f32) {
    let frame = Frame::draw(root, W, H);
    let rect = frame.boxes[&root.id()];
    let event = DomEvent::with_coords(DomEventKind::Click, x, y);
    root.dispatch_event_to_target(target, &event, rect);
}

fn key(root: &mut Box<dyn Widget>, code: KeyCode) {
    let frame = Frame::draw(root, W, H);
    let rect = frame.boxes[&root.id()];
    let id = root.id();
    let event = DomEvent::new(DomEventKind::KeyDown {
        key_code: code.vk(),
        shift: false,
        ctrl: false,
        alt: false,
    });
    root.dispatch_event_to_target(id, &event, rect);
}

fn end_of_list_is_exact(len: usize) {
    let mut root = list(len);
    vl_mut(&mut root).scroll_to_index(len - 1, ScrollAlign::End, ScrollBehavior::Instant);
    let frame = Frame::draw(&mut root, W, H);
    let list = vl(root.as_ref());
    let vp = list.viewport();
    let last = list.item_rect(len - 1);
    let before = list.item_rect(len - 2);
    assert_eq!(
        last.y - before.y,
        ROW,
        "the row before the last is {ROW} dp"
    );
    assert_eq!(
        last.y + last.height,
        vp.y + vp.height,
        "the last row ends at the foot of the viewport"
    );
    assert!(list.mounted_range().contains(&(len - 1)));
    assert_drawn_rows(root.as_ref(), &frame);
}

#[test]
fn ten_million_rows_the_last_row_is_drawn_52_dp_at_the_foot() {
    end_of_list_is_exact(TEN_MILLION);
}

#[test]
fn fifty_million_rows_the_last_row_is_drawn_52_dp_at_the_foot() {
    end_of_list_is_exact(FIFTY_MILLION);
}

#[test]
fn scrolling_to_a_middle_row_puts_it_exactly_at_the_top() {
    for (len, index) in [
        (TEN_MILLION, 5_000_001),
        (TEN_MILLION, 9_876_543),
        (FIFTY_MILLION, 33_333_333),
        (FIFTY_MILLION, FIFTY_MILLION - 9),
    ] {
        let mut root = list(len);
        vl_mut(&mut root).scroll_to_index(index, ScrollAlign::Start, ScrollBehavior::Instant);
        let frame = Frame::draw(&mut root, W, H);
        let list = vl(root.as_ref());
        let vp = list.viewport();
        assert_eq!(
            list.item_rect(index).y,
            vp.y,
            "row {index} of {len} is at the top of the viewport"
        );
        assert_drawn_rows(root.as_ref(), &frame);
    }
}

#[test]
fn a_click_on_each_of_the_last_rows_hits_that_row() {
    for len in [TEN_MILLION, FIFTY_MILLION] {
        let mut root = list(len);
        vl_mut(&mut root).scroll_to_index(len - 1, ScrollAlign::End, ScrollBehavior::Instant);
        for index in (len - 7..len).rev() {
            let r = vl(root.as_ref()).item_rect(index);
            // Near the top and near the foot of the row, not only its middle.
            for dy in [2.0, ROW * 0.5, ROW - 2.0] {
                let id = root.id();
                click_at(&mut root, id, r.x + r.width * 0.5, r.y + dy);
                assert_eq!(
                    vl(root.as_ref()).selected(),
                    Some(index),
                    "a click {dy} dp into row {index} of {len} selects it"
                );
            }
        }
    }
}

#[test]
fn page_down_near_the_end_lands_on_the_last_row_in_view() {
    let len = TEN_MILLION;
    let mut root = list(len);
    vl_mut(&mut root).focus_item(len - 30);
    let mut presses = 0;
    while vl(root.as_ref()).focus_index() != len - 1 {
        key(&mut root, KeyCode::PageDown);
        presses += 1;
        assert!(presses < 10, "PageDown reaches the last row");
        let list = vl(root.as_ref());
        let vp = list.viewport();
        let focus = list.focus_index();
        let r = list.item_rect(focus);
        assert!(
            r.y >= vp.y && r.y + r.height <= vp.y + vp.height,
            "focused row {focus} is wholly in view: {r:?} in {vp:?}"
        );
    }
    let frame = Frame::draw(&mut root, W, H);
    let list = vl(root.as_ref());
    let vp = list.viewport();
    let last = list.item_rect(len - 1);
    assert_eq!(last.y + last.height, vp.y + vp.height);
    assert_drawn_rows(root.as_ref(), &frame);
}

#[test]
fn a_small_wheel_step_near_the_end_moves_the_rows_by_that_step() {
    let len = TEN_MILLION;
    let mut root = list(len);
    let index = len - 100;
    vl_mut(&mut root).scroll_to_index(index, ScrollAlign::Start, ScrollBehavior::Instant);
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes[&root.id()];
    let top = vl(root.as_ref()).item_rect(index).y;
    for step in 1..=3 {
        let mut wheel = DomEvent::new(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -10.0,
        });
        wheel.client_x = rect.x + 10.0;
        wheel.client_y = rect.y + 10.0;
        let id = root.id();
        root.dispatch_event_to_target(id, &wheel, rect);
        let y = vl(root.as_ref()).item_rect(index).y;
        assert_eq!(y, top - 10.0 * step as f32, "wheel step {step} moves 10 dp");
    }
    let frame = Frame::draw(&mut root, W, H);
    assert_drawn_rows(root.as_ref(), &frame);
}

#[test]
fn the_material_virtual_list_click_on_the_last_row_selects_it() {
    let len = TEN_MILLION;
    let mut root: Box<dyn Widget> = Box::new(
        Md3VirtualList::from_labels(len, |i| format!("Item {i}"))
            .with_selection(ListSelection::Single)
            .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    let md3 = root
        .as_any_mut()
        .downcast_mut::<Md3VirtualList>()
        .expect("Md3VirtualList");
    md3.list_mut().expect("inner list").scroll_to_index(
        len - 1,
        ScrollAlign::End,
        ScrollBehavior::Instant,
    );
    for index in [len - 1, len - 2, len - 5] {
        let r = root
            .as_any()
            .downcast_ref::<Md3VirtualList>()
            .and_then(Md3VirtualList::list)
            .expect("inner list")
            .item_rect(index);
        let target = root
            .as_any()
            .downcast_ref::<Md3VirtualList>()
            .expect("Md3VirtualList")
            .list_id();
        click_at(&mut root, target, r.x + r.width * 0.5, r.y + r.height - 3.0);
        let md3 = root
            .as_any()
            .downcast_ref::<Md3VirtualList>()
            .expect("Md3VirtualList");
        assert_eq!(md3.selected_indices(), vec![index], "click on row {index}");
    }
}

fn grid(root: &mut Box<dyn Widget>) -> &mut Md3DataGrid {
    root.as_any_mut()
        .downcast_mut::<Md3DataGrid>()
        .expect("Md3DataGrid")
}

#[test]
fn the_virtual_grid_click_on_the_last_items_focuses_them() {
    // 50 million tiles, 3 per row of 52 dp: 16.7 million rows.
    let len = FIFTY_MILLION;
    let mut root: Box<dyn Widget> = Box::new(
        Md3VirtualGrid::from_labels(len, ROW, 110.0, |i| format!("Item {i}"))
            .with_selection(ListSelection::Single)
            .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    root.as_any_mut()
        .downcast_mut::<Md3VirtualGrid>()
        .expect("grid")
        .focus_item(len - 1);
    let (cols, vp) = {
        let g = root
            .as_any()
            .downcast_ref::<Md3VirtualGrid>()
            .expect("grid");
        (g.columns(), g.list().expect("inner list").viewport())
    };
    assert!(cols > 1, "several tiles per row");
    let rows = len.div_ceil(cols);
    for index in [len - 1, len - 2, len - 1 - cols] {
        let r = root
            .as_any()
            .downcast_ref::<Md3VirtualGrid>()
            .and_then(Md3VirtualGrid::list)
            .expect("inner list")
            .item_rect(index / cols);
        assert_eq!(r.height, ROW);
        let x = vp.x + vp.width / cols as f32 * ((index % cols) as f32 + 0.5);
        let id = root.id();
        click_at(&mut root, id, x, r.y + r.height - 2.0);
        let g = root
            .as_any()
            .downcast_ref::<Md3VirtualGrid>()
            .expect("grid");
        assert_eq!(g.focus_index(), index, "a click on tile {index} focuses it");
    }
    let list = root
        .as_any()
        .downcast_ref::<Md3VirtualGrid>()
        .and_then(Md3VirtualGrid::list)
        .expect("inner list");
    let last = list.item_rect(rows - 1);
    assert_eq!(
        last.y + last.height,
        vp.y + vp.height,
        "the last row ends at the foot"
    );
}

/// A grid provider that stores nothing per row.
struct LazyRows {
    len: usize,
}

impl RowProvider for LazyRows {
    fn len(&self) -> usize {
        self.len
    }
    fn cell(&self, row: usize, column: &str) -> CellValue {
        match column {
            "id" => CellValue::Integer(row as i64),
            _ => CellValue::Text(format!("Linha {row}")),
        }
    }
}

#[test]
fn ten_million_grid_rows_the_last_row_is_52_dp_and_a_click_hits_it() {
    const GW: f32 = 700.0;
    const GH: f32 = 520.0;
    let len = TEN_MILLION;
    let mut root: Box<dyn Widget> = Box::new(
        Md3DataGrid::new(
            vec![Column::new("id", "Id"), Column::new("nome", "Nome")],
            LazyRows { len },
        )
        .with_height(GH),
    );
    Frame::draw(&mut root, GW, GH);
    // Grid row 0 is the header: body row `i` is grid row `i + 1`.
    grid(&mut root).focus_cell_at(len, 1);
    let frame = Frame::draw(&mut root, GW, GH);
    let rect = frame.boxes[&root.id()];
    let body = grid(&mut root).body().expect("grid body");
    let vp = body.viewport();
    let last = body.item_rect(len - 1);
    let before = body.item_rect(len - 2);
    assert_eq!(last.height, ROW, "grid rows are 52 dp");
    assert_eq!(last.y - before.y, ROW, "the row before the last is 52 dp");
    assert_eq!(
        last.y + last.height,
        vp.y + vp.height,
        "the last row ends at the foot"
    );
    // A click near the foot of each of the last rows focuses that row.
    for index in [len - 1, len - 2, len - 4] {
        let r = grid(&mut root).body().expect("grid body").item_rect(index);
        let (x, y) = (r.x + 120.0, r.y + r.height - 3.0);
        let id = root.id();
        for kind in [
            DomEventKind::PointerDown { x, y, button: 0 },
            DomEventKind::PointerUp { x, y, button: 0 },
            DomEventKind::Click,
        ] {
            root.dispatch_event_to_target(id, &DomEvent::with_coords(kind, x, y), rect);
        }
        assert_eq!(
            grid(&mut root).focus_cell().0,
            index + 1,
            "a click on body row {index} focuses it"
        );
    }
}

/// Median of five timed runs after one warm-up; `run` returns microseconds.
#[cfg(not(target_arch = "wasm32"))]
fn median_us(mut run: impl FnMut() -> f64) -> f64 {
    run();
    let mut samples: Vec<f64> = (0..5).map(|_| run()).collect();
    samples.sort_by(f64::total_cmp);
    samples[2]
}

/// Measurement (release; the figures are asserted only when
/// `IRON_TIME_BUDGETS` is set, the battery's serial step): the cost of
/// scrolling a list of 100 000
/// and of 10 million rows. "wheel": 400 wheel steps of 13 dp, each followed
/// by a frame (the window moves every few steps); "jump": 200 jumps to
/// spread rows, each followed by a frame (the whole window remounts);
/// "rest": 1 000 frames with nothing changing. Microseconds per frame.
/// `cargo test --release -p iron-engine-ui --test grid r70_scroll_cost -- --nocapture`
#[test]
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn r70_scroll_cost_table() {
    use std::time::Instant;
    for len in [100_000usize, TEN_MILLION] {
        let wheel = median_us(|| {
            let mut root = list(len);
            vl_mut(&mut root).scroll_to_index(len / 2, ScrollAlign::Start, ScrollBehavior::Instant);
            let frame = Frame::draw(&mut root, W, H);
            let rect = frame.boxes[&root.id()];
            let id = root.id();
            let started = Instant::now();
            for _ in 0..400 {
                let mut wheel = DomEvent::new(DomEventKind::Wheel {
                    delta_x: 0.0,
                    delta_y: -13.0,
                });
                wheel.client_x = rect.x + 10.0;
                wheel.client_y = rect.y + 10.0;
                root.dispatch_event_to_target(id, &wheel, rect);
                Frame::draw(&mut root, W, H);
            }
            started.elapsed().as_secs_f64() * 1e6 / 400.0
        });
        let jump = median_us(|| {
            let mut root = list(len);
            let started = Instant::now();
            for k in 0..200usize {
                let index = (k * 7_919 * 1_000 + 13) % len;
                vl_mut(&mut root).scroll_to_index(
                    index,
                    ScrollAlign::Start,
                    ScrollBehavior::Instant,
                );
                Frame::draw(&mut root, W, H);
            }
            started.elapsed().as_secs_f64() * 1e6 / 200.0
        });
        let rest = median_us(|| {
            let mut root = list(len);
            vl_mut(&mut root).scroll_to_index(len - 1, ScrollAlign::End, ScrollBehavior::Instant);
            Frame::draw(&mut root, W, H);
            let started = Instant::now();
            for _ in 0..1_000 {
                Frame::draw(&mut root, W, H);
            }
            started.elapsed().as_secs_f64() * 1e6 / 1_000.0
        });
        eprintln!(
            "{len} rows: wheel {wheel:.1} us/frame, jump {jump:.1} us/frame, rest {rest:.1} us/frame"
        );
        if crate::support::time_budgets() {
            // About 50 us (wheel), 130 us (jump) and 36 us (rest) a frame, at
            // both sizes in release; the limits leave room for a
            // slower run.
            assert!(wheel < 130.0, "{len} rows, wheel: {wheel:.1} us a frame");
            assert!(jump < 340.0, "{len} rows, jump: {jump:.1} us a frame");
            assert!(rest < 90.0, "{len} rows, rest: {rest:.1} us a frame");
        }
    }
}
