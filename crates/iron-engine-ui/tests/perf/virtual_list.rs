//! Cost of `VirtualList` / `Md3VirtualList`
//! (bounded id map, cheap Ctrl+A, scroll anchoring with variable
//! heights and `invalidate` that preserves the mounted rows).

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ItemExtent, ListSelection, Md3VirtualList, VirtualItemProvider, VirtualList,
};

const ROW: f32 = 56.0;

struct Rows {
    len: usize,
    built: Rc<Cell<u64>>,
    /// Real height of the odd items (variable mode); even ones are 40.
    tall: Option<f32>,
}

impl VirtualItemProvider for Rows {
    fn len(&self) -> usize {
        self.len
    }
    fn key(&self, index: usize) -> u64 {
        index as u64 * 3 + 11
    }
    fn estimate_height(&self, _: usize) -> f32 {
        40.0
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        self.built.set(self.built.get() + 1);
        let mut row = FlexContainer::col().with_child(Md3Text::new(format!("Item {index}")));
        let h = match self.tall {
            Some(tall) if index % 2 == 1 => tall,
            Some(_) => 40.0,
            None => ROW,
        };
        row.style.height = CssValue::Dp(h);
        Box::new(row)
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Item {index}")
    }
}

fn rows(len: usize, tall: Option<f32>) -> (Rows, Rc<Cell<u64>>) {
    let built = Rc::new(Cell::new(0));
    (
        Rows {
            len,
            built: built.clone(),
            tall,
        },
        built,
    )
}

fn vl(root: &dyn Widget) -> Result<&VirtualList, String> {
    root.as_any()
        .downcast_ref::<VirtualList>()
        .ok_or_else(|| "not a VirtualList".to_string())
}

fn vl_mut(root: &mut Box<dyn Widget>) -> Result<&mut VirtualList, String> {
    root.as_any_mut()
        .downcast_mut::<VirtualList>()
        .ok_or_else(|| "not a VirtualList".to_string())
}

#[test]
fn settled_variable_list_is_idle() -> Result<(), String> {
    let (provider, built) = rows(10_000, Some(90.0));
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Variable).with_height(300.0));
    let mut frame = Frame::draw(&mut root, 360.0, 300.0);
    for _ in 0..4 {
        frame = Frame::draw(&mut root, 360.0, 300.0);
    }
    let b = built.get();
    let ids = WidgetId::allocated();
    for _ in 0..30 {
        Frame::draw(&mut root, 360.0, 300.0);
    }
    assert_eq!(built.get(), b, "no builds while settled");
    assert_eq!(WidgetId::allocated(), ids, "no ids while settled");
    assert_eq!(vl(root.as_ref())?.height_corrections(), 0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("list box")?;
    assert_idle(root.as_mut(), rect)
}

#[test]
fn id_map_is_bounded_after_scrolling_ten_thousand_rows() -> Result<(), String> {
    let (provider, _) = rows(20_000, None);
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    Frame::draw(&mut root, 360.0, 400.0);
    let first_key = vl(root.as_ref())?.item_key(1);
    assert!(vl(root.as_ref())?.virtual_id(first_key).is_some());
    for i in 1..=10_000 {
        vl_mut(&mut root)?.scroll_to(i as f32 * ROW);
    }
    Frame::draw(&mut root, 360.0, 400.0);
    let list = vl(root.as_ref())?;
    // Row 1 (unmounted, unfocused) no longer holds an id; row 0 keeps one
    // only because it holds the roving focus...
    assert_eq!(list.virtual_id(first_key), None, "id map kept row 1");
    // ...and no row far outside the window does either.
    let leaked = (0..9_000)
        .filter(|i| list.virtual_id(list.item_key(*i)).is_some())
        .count();
    assert!(leaked <= 1, "{leaked} stale ids");
    // Mounted rows are still published.
    let r = list.mounted_range();
    for i in r {
        assert!(list.virtual_id(list.item_key(i)).is_some());
    }
    Ok(())
}

#[test]
fn accessibility_activation_resolves_published_ids() -> Result<(), String> {
    let (provider, _) = rows(20_000, None);
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    let frame = Frame::draw(&mut root, 360.0, 400.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("list box")?;
    vl_mut(&mut root)?.scroll_to(ROW * 5_000.0);
    Frame::draw(&mut root, 360.0, 400.0);
    let list = vl(root.as_ref())?;
    let target = list
        .virtual_id(list.item_key(5_001))
        .ok_or("row 5001 published")?;
    let id = root.id();
    let ev = DomEvent::new(DomEventKind::AccessibilityItem {
        target,
        activate: true,
    });
    assert_eq!(
        root.dispatch_event_to_target(id, &ev, rect),
        EventResponse::Consumed
    );
    assert_eq!(vl(root.as_ref())?.selected(), Some(5_001));
    Ok(())
}

#[test]
fn scroll_stays_anchored_when_heights_above_are_measured() -> Result<(), String> {
    let (provider, _) = rows(10_000, Some(90.0));
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Variable).with_height(300.0));
    Frame::draw(&mut root, 360.0, 300.0);
    let k = 5_000;
    let off = vl(root.as_ref())?.offset_of(k);
    vl_mut(&mut root)?.scroll_to(off);
    let before = vl(root.as_ref())?.item_rect(k).y;
    for _ in 0..5 {
        Frame::draw(&mut root, 360.0, 300.0);
        let y = vl(root.as_ref())?.item_rect(k).y;
        assert!((y - before).abs() < 0.5, "item {k} moved {before} -> {y}");
    }
    Ok(())
}

#[test]
fn invalidate_keeps_mounted_rows() -> Result<(), String> {
    let (provider, built) = rows(1_000, None);
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    Frame::draw(&mut root, 360.0, 400.0);
    vl_mut(&mut root)?.scroll_to(ROW * 3.0);
    Frame::draw(&mut root, 360.0, 400.0);
    let b = built.get();
    let list = vl(root.as_ref())?;
    let (mounted, range) = (list.mounted_count(), list.mounted_range());
    let id = list.virtual_id(list.item_key(5));
    let y = list.item_rect(5).y;
    vl_mut(&mut root)?.invalidate();
    Frame::draw(&mut root, 360.0, 400.0);
    let list = vl(root.as_ref())?;
    // Content is rebound (same key may carry new data): exactly one build
    // per mounted row, while window, ids and positions are kept.
    assert_eq!(built.get(), b + mounted as u64, "content not refreshed");
    assert_eq!(list.mounted_range(), range);
    assert_eq!(list.virtual_id(list.item_key(5)), id);
    assert_eq!(list.item_rect(5).y, y);
    Ok(())
}

#[test]
fn invalidate_keeps_measured_heights_and_position() -> Result<(), String> {
    let (provider, _) = rows(10_000, Some(90.0));
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Variable).with_height(300.0));
    for _ in 0..3 {
        Frame::draw(&mut root, 360.0, 300.0);
    }
    let before = vl(root.as_ref())?.item_rect(3).y;
    vl_mut(&mut root)?.invalidate();
    let after = vl(root.as_ref())?.item_rect(3).y;
    assert!((after - before).abs() < 0.5, "{before} -> {after}");
    Ok(())
}

/// The wall-clock budget runs only with `IRON_TIME_BUDGETS` set; by default the test asserts the work.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn select_all_on_ten_million_items_is_cheap() -> Result<(), String> {
    const BIG: usize = 10_000_000;
    let mut root: Box<dyn Widget> = Box::new(
        Md3VirtualList::from_labels(BIG, |i| format!("Item {i}"))
            .with_selection(ListSelection::Multi)
            .with_height(400.0),
    );
    let frame = Frame::draw(&mut root, 360.0, 400.0);
    let target = root
        .as_any()
        .downcast_ref::<Md3VirtualList>()
        .ok_or("md3")?
        .list_id();
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let ctrl_a = DomEvent::new(DomEventKind::KeyDown {
        key_code: KeyCode::A.vk(),
        shift: false,
        ctrl: true,
        alt: false,
    });
    let start = std::time::Instant::now();
    root.dispatch_event_to_target(target, &ctrl_a, rect);
    Frame::draw(&mut root, 360.0, 400.0);
    let took = start.elapsed();
    // Wall-clock bound only with IRON_TIME_BUDGETS; the selection
    // itself is asserted below.
    if time_budgets() {
        assert!(took.as_millis() < 200, "Ctrl+A took {took:?}");
    }
    let md3 = root
        .as_any()
        .downcast_ref::<Md3VirtualList>()
        .ok_or("md3")?;
    let list = md3.list().ok_or("inner")?;
    assert!(list.is_selected(0) && list.is_selected(BIG - 1));
    Ok(())
}

/// Rows far smaller than their estimate need more corrections than
/// one frame allows (`MAX_HEIGHT_CORRECTIONS_PER_FRAME`, 2); each one mounts
/// rows not measured yet. The frames after the capped one go on correcting:
/// in the end every mounted row counts its measured height, the window
/// fills the viewport and the list is idle.
#[test]
fn corrections_past_the_frame_cap_go_on_in_the_next_frames() -> Result<(), String> {
    struct Tiny;
    impl VirtualItemProvider for Tiny {
        fn len(&self) -> usize {
            10_000
        }
        fn key(&self, index: usize) -> u64 {
            index as u64
        }
        fn estimate_height(&self, _: usize) -> f32 {
            40.0
        }
        fn build(&mut self, index: usize) -> Box<dyn Widget> {
            let mut row = FlexContainer::col().with_child(Md3Text::new(format!("{index}")));
            row.style.height = CssValue::Dp(4.0);
            row.style.min_height = CssValue::Dp(4.0);
            row.style.max_height = CssValue::Dp(4.0);
            Box::new(row)
        }
        fn accessibility_summary(&self, index: usize) -> String {
            format!("{index}")
        }
    }
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(Tiny, ItemExtent::Variable).with_height(300.0));
    Frame::draw(&mut root, 360.0, 300.0);
    assert_eq!(
        vl(root.as_ref())?.height_corrections(),
        2,
        "the first frame hits the cap"
    );
    let mut frames = 0;
    while vl(root.as_ref())?.height_corrections() > 0 {
        Frame::draw(&mut root, 360.0, 300.0);
        frames += 1;
        assert!(frames < 60, "the corrections end");
    }
    let list = vl(root.as_ref())?;
    let range = list.mounted_range();
    for i in range.clone() {
        let h = list.offset_of(i + 1) - list.offset_of(i);
        assert!((h - 4.0).abs() < 0.01, "row {i} counts {h} dp");
    }
    assert!(
        list.offset_of(range.end) >= 300.0,
        "the window fills the view"
    );
    let frame = Frame::draw(&mut root, 360.0, 300.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("list box")?;
    assert_idle(root.as_mut(), rect)
}

/// A fixed-height list of 52 dp rows keeps every
/// row at its own position when it is long: the offset of row `i` maps back
/// to `i` when the pointer is at the middle of that row. No widget is built
/// (a fixed extent needs no measurement). Positions are read in
/// `f64` (`offset_of_precise`, `index_at_precise`); the `f32` ones round
/// past 2^24 dp.
fn fixed_rows_map_back_to_their_index(len: usize, samples: &[usize]) -> Result<(), String> {
    const ROW_DP: f64 = 52.0;
    let (provider, _built) = rows(len, None);
    let list = VirtualList::new(provider, ItemExtent::Fixed(ROW_DP as f32));
    for &i in samples {
        let top = list.offset_of_precise(i);
        let bottom = list.offset_of_precise(i + 1);
        assert_eq!(bottom - top, ROW_DP, "row {i} is 52 dp tall");
        let middle = top + ROW_DP * 0.5;
        assert_eq!(
            list.index_at_precise(middle),
            i,
            "the middle of row {i} is row {i}"
        );
    }
    Ok(())
}

#[test]
fn a_million_rows_of_52_dp_map_each_position_to_its_own_row() -> Result<(), String> {
    fixed_rows_map_back_to_their_index(1_000_000, &[0, 1, 1_000, 500_001, 999_998, 999_999])
}

/// In `f32`, above 2^28 dp the spacing is
/// 32 dp and row 9 999 999 was 64 dp tall. Positions are `f64` now (what
/// is drawn and hit at that length: `tests/grid/large_offsets_r70.rs`).
#[test]
fn ten_million_rows_of_52_dp_map_each_position_to_its_own_row() -> Result<(), String> {
    fixed_rows_map_back_to_their_index(10_000_000, &[9_999_999, 9_999_998, 9_999_001, 5_000_001])
}

#[test]
fn fifty_million_rows_of_52_dp_map_each_position_to_its_own_row() -> Result<(), String> {
    fixed_rows_map_back_to_their_index(50_000_000, &[49_999_999, 49_999_998, 33_333_333])
}
