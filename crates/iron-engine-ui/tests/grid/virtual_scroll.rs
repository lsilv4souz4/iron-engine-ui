//! `ScrollController` in the core, `VirtualList` and the consumers
//! `Md3List::virtualized` and `Md3ScrollView::with_horizontal`.

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::core::scroll_controller;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ItemExtent, Md3List, Md3ScrollView, ScrollState, VirtualItemProvider, VirtualList,
};

const ROW: f32 = 56.0;
const N: usize = 100_000;

#[derive(Clone, Default)]
struct Counters {
    built: Rc<Cell<u64>>,
    released: Rc<Cell<u64>>,
}

struct Numbers {
    len: usize,
    counters: Counters,
    /// Odd items are this tall (variable mode); even ones 40.
    tall: Option<f32>,
}

impl VirtualItemProvider for Numbers {
    fn len(&self) -> usize {
        self.len
    }
    fn key(&self, index: usize) -> u64 {
        index as u64 * 7 + 1
    }
    fn estimate_height(&self, _: usize) -> f32 {
        40.0
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        self.counters.built.set(self.counters.built.get() + 1);
        match self.tall {
            Some(tall) => {
                let mut row =
                    FlexContainer::col().with_child(Md3Text::new(format!("Item {index}")));
                let h = if index % 2 == 1 { tall } else { 40.0 };
                row.style.height = CssValue::Dp(h);
                Box::new(row)
            }
            None => Box::new(Md3Text::new(format!("Item {index}"))),
        }
    }
    fn release(&mut self, _: u64, _: Box<dyn Widget>) {
        self.counters.released.set(self.counters.released.get() + 1);
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Item {index}")
    }
    fn is_disabled(&self, index: usize) -> bool {
        index == 2
    }
}

fn numbers(len: usize) -> (Numbers, Counters) {
    let counters = Counters::default();
    (
        Numbers {
            len,
            counters: counters.clone(),
            tall: None,
        },
        counters,
    )
}

fn list_of(root: &dyn Widget) -> Result<&VirtualList, String> {
    root.as_any()
        .downcast_ref::<VirtualList>()
        .ok_or_else(|| "not a VirtualList".to_string())
}

fn list_mut(root: &mut Box<dyn Widget>) -> Result<&mut VirtualList, String> {
    root.as_any_mut()
        .downcast_mut::<VirtualList>()
        .ok_or_else(|| "not a VirtualList".to_string())
}

fn mounted_bound(view: f32, overscan: usize) -> usize {
    (view / ROW).ceil() as usize + 1 + 2 * overscan
}

#[test]
fn a_hundred_thousand_items_mount_only_the_window() -> Result<(), String> {
    let (provider, counters) = numbers(N);
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    let frame = Frame::draw(&mut root, 360.0, 400.0);
    let list = list_of(root.as_ref())?;
    let bound = mounted_bound(400.0, 3);
    assert!(list.mounted_count() > 0);
    assert!(
        list.mounted_count() <= bound,
        "{} > {bound}",
        list.mounted_count()
    );
    assert_eq!(counters.built.get() as usize, list.mounted_count());
    assert!(
        frame.boxes.len() <= 40,
        "{} layout boxes",
        frame.boxes.len()
    );
    // Every mounted row is laid out (row + its widget) and painted.
    assert!(frame.boxes.len() >= 2 * list.mounted_count());
    assert!(frame.text.iter().any(|t| t.text == "Item 0"));
    eprintln!(
        "{N} items, {} mounted, {} layout boxes",
        list.mounted_count(),
        frame.boxes.len()
    );
    assert_eq!(list.total_height(), N as f32 * ROW);
    assert_eq!(list.controller().max_offset().1, N as f32 * ROW - 400.0);
    Ok(())
}

#[test]
fn scrolling_inside_the_window_builds_nothing_and_rows_are_reused_by_key() -> Result<(), String> {
    let (provider, counters) = numbers(N);
    let mut root: Box<dyn Widget> = Box::new(
        VirtualList::new(provider, ItemExtent::Fixed(ROW))
            .with_height(400.0)
            .with_overscan(3),
    );
    Frame::draw(&mut root, 360.0, 400.0);
    let built = counters.built.get();
    let window = list_of(root.as_ref())?.mounted_range();

    // Inside the same index window: paint shift only.
    list_mut(&mut root)?.scroll_to(20.0);
    assert_eq!(list_of(root.as_ref())?.mounted_range(), window);
    assert_eq!(counters.built.get(), built);
    assert_eq!(root.child_paint_offset(), (-0.0, -20.0));
    let frame = Frame::draw(&mut root, 360.0, 400.0);
    assert_eq!(counters.built.get(), built);
    assert!(frame.boxes.len() <= 40);

    // Past the overscan the window slides: one row further down is exactly
    // one build and one release, every other row reused by key.
    list_mut(&mut root)?.scroll_to(ROW * 10.0 + 20.0);
    let (built, released) = (counters.built.get(), counters.released.get());
    let before = list_of(root.as_ref())?.mounted_range();
    list_mut(&mut root)?.scroll_to(ROW * 11.0 + 20.0);
    let after = list_of(root.as_ref())?.mounted_range();
    assert_eq!(after.start, before.start + 1);
    assert_eq!(after.len(), before.len());
    assert_eq!(counters.built.get(), built + 1);
    assert_eq!(counters.released.get(), released + 1);

    // A jump far away rebuilds at most one window.
    list_mut(&mut root)?.scroll_to(ROW * 50_000.0);
    let list = list_of(root.as_ref())?;
    assert!(list.mounted_range().contains(&50_000));
    assert!(counters.built.get() <= built + 1 + mounted_bound(400.0, 3) as u64);
    assert_eq!(list.mounted_count(), list.mounted_range().len());
    Ok(())
}

#[test]
fn sixty_static_frames_build_mount_and_allocate_nothing() -> Result<(), String> {
    let (provider, counters) = numbers(N);
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    let first = Frame::draw(&mut root, 360.0, 400.0);
    let built = counters.built.get();
    let ids = WidgetId::allocated();
    for _ in 0..60 {
        let frame = Frame::draw(&mut root, 360.0, 400.0);
        assert_eq!(frame.boxes.len(), first.boxes.len());
    }
    assert_eq!(counters.built.get(), built);
    assert_eq!(WidgetId::allocated(), ids, "no widget mounted while static");
    let rect = first.boxes.get(&root.id()).copied().ok_or("list box")?;
    assert_idle(root.as_mut(), rect)
}

#[test]
fn wheel_scrolls_the_list_through_dispatch() -> Result<(), String> {
    let (provider, _) = numbers(N);
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    let frame = Frame::draw(&mut root, 360.0, 400.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("list box")?;
    let id = root.id();
    let wheel = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -120.0,
        },
        100.0,
        100.0,
    );
    assert_eq!(
        root.dispatch_event_to_target(id, &wheel, rect),
        EventResponse::Consumed
    );
    assert_eq!(list_of(root.as_ref())?.controller().offset_y(), 120.0);
    Ok(())
}

#[test]
fn variable_heights_are_corrected_at_most_twice_per_frame() -> Result<(), String> {
    let counters = Counters::default();
    let provider = Numbers {
        len: 1000,
        counters,
        tall: Some(90.0),
    };
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Variable).with_height(300.0));
    Frame::draw(&mut root, 360.0, 300.0);
    let list = list_of(root.as_ref())?;
    assert!(list.height_corrections() <= 2);
    // Items 0..4 are measured: 40 + 90 + 40 + 90.
    assert_eq!(list.offset_of(4), 260.0);
    // Unmeasured items keep the estimate.
    assert_eq!(list.offset_of(1000) - list.offset_of(999), 40.0);
    // Converges: another frame finds nothing left to correct in the window.
    Frame::draw(&mut root, 360.0, 300.0);
    Frame::draw(&mut root, 360.0, 300.0);
    assert_eq!(list_of(root.as_ref())?.height_corrections(), 0);
    Ok(())
}

#[test]
fn roving_focus_reaches_the_end_and_the_focused_item_stays_published() -> Result<(), String> {
    let (provider, _) = numbers(N);
    let mut root: Box<dyn Widget> = Box::new(
        Md3List::virtualized(provider)
            .with_label("Numbers")
            .with_height(400.0),
    );
    let frame = Frame::draw(&mut root, 360.0, 400.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("list box")?;
    root.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    root.handle_event(&key(KeyCode::ArrowDown.vk()), rect);
    root.handle_event(&key(KeyCode::ArrowDown.vk()), rect);
    assert_eq!(
        list_of(root.as_ref())?.focus_index(),
        3,
        "skips the disabled item 2"
    );
    root.handle_event(&key(KeyCode::End.vk()), rect);
    let list = list_of(root.as_ref())?;
    assert_eq!(list.focus_index(), N - 1);
    assert!(
        list.mounted_range().contains(&(N - 1)),
        "End scrolled the item in"
    );
    let key_last = (N as u64 - 1) * 7 + 1;
    let id = list.virtual_id(key_last).ok_or("virtual id")?;

    let a11y = A11yQuery::of_widget(root.as_ref(), rect);
    a11y.assert_tree_valid()?;
    let active = a11y
        .active_descendant_of(root.id())
        .ok_or("active descendant")?;
    assert_eq!(active.id, id);
    assert_eq!(active.pos_in_set, Some(N));
    assert_eq!(active.set_size, Some(N));
    assert_eq!(active.role, AccessibilityRole::ListItem);

    // Back to the top: the focused item is off screen but still published,
    // with the same id.
    list_mut(&mut root)?.scroll_to(0.0);
    let list = list_of(root.as_ref())?;
    assert!(!list.mounted_range().contains(&(N - 1)));
    assert_eq!(list.virtual_id(key_last), Some(id));
    let a11y = A11yQuery::of_widget(root.as_ref(), rect);
    a11y.assert_tree_valid()?;
    assert!(a11y.by_label(&format!("Item {}", N - 1)).is_some());
    assert!(a11y.by_label("Item 0").is_some());
    assert!(a11y.by_role(AccessibilityRole::ListItem).len() <= mounted_bound(400.0, 3) + 1);
    Ok(())
}

#[test]
fn scroll_view_scrolls_sideways_and_keeps_the_scroll_state_path() -> Result<(), String> {
    // Compatibility: the widgets path names the core type.
    let state: scroll_controller::ScrollState = ScrollState::new();
    let mut wide = FlexContainer::row();
    wide.style.width = CssValue::Dp(1000.0);
    wide.style.height = CssValue::Dp(600.0);
    let mut root: Box<dyn Widget> = Box::new(
        Md3ScrollView::new(wide)
            .with_horizontal(true)
            .with_state(state.clone()),
    );
    let frame = Frame::draw(&mut root, 300.0, 200.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("view box")?;
    let view = root
        .as_any()
        .downcast_ref::<Md3ScrollView>()
        .ok_or("scroll view")?;
    assert_eq!(view.controller().max_offset(), (700.0, 400.0));
    // Two thumbs, raised paint of the view: in the base layer, not the
    // overlay, so a sibling painted later covers them (IMM-V7).
    assert!(frame.overlay_instances.is_empty());
    assert!(frame.instances.len() >= 2);

    let id = root.id();
    let shift_wheel = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -50.0,
        },
        100.0,
        100.0,
    )
    .with_modifiers(false, true, false);
    root.dispatch_event_to_target(id, &shift_wheel, rect);
    root.handle_event(&key(KeyCode::ArrowRight.vk()), rect);
    root.handle_event(&key(KeyCode::ArrowDown.vk()), rect);
    let view = root
        .as_any()
        .downcast_ref::<Md3ScrollView>()
        .ok_or("scroll view")?;
    assert_eq!(view.scroll_offset_x(), 90.0);
    assert_eq!(view.scroll_offset(), 40.0);
    assert_eq!((state.offset_x(), state.offset()), (90.0, 40.0));
    assert_eq!(root.child_paint_offset(), (-90.0, -40.0));
    Ok(())
}

// ----------------------------------------------------------------

fn wheel_at(root: &mut Box<dyn Widget>, dy: f32) {
    let id = root.id();
    let event = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: dy,
        },
        100.0,
        100.0,
    );
    root.dispatch_event_to_target(id, &event, LayoutRect::new(0.0, 0.0, 360.0, 400.0));
}

fn settle(root: &mut Box<dyn Widget>) -> usize {
    let mut frames = 0;
    while iron_engine_ui::core::widget::tick_child(root.as_mut(), 1.0 / 60.0) {
        frames += 1;
        assert!(frames < 600, "settles within ten seconds");
    }
    frames
}

#[test]
fn a_virtual_list_stretches_past_its_top_and_its_rows_follow() -> Result<(), String> {
    let (provider, _) = numbers(N);
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    Frame::draw(&mut root, 360.0, 400.0);
    wheel_at(&mut root, 80.0);
    let shift = root.child_paint_offset().1;
    assert!(shift > 10.0, "{shift}");
    let list = list_of(root.as_ref())?;
    assert_eq!(
        list.item_rect(0).y,
        list.viewport().y + shift,
        "rows drawn by the owner (grid selection) follow the stretch"
    );
    assert!(settle(&mut root) > 5);
    assert_eq!(root.child_paint_offset(), (-0.0, -0.0));
    Ok(())
}

#[test]
fn a_snapping_virtual_list_rests_on_an_item_after_a_wheel_notch() -> Result<(), String> {
    use iron_engine_ui::core::scroll_controller::{SnapAlign, SnapAxis, SnapType};
    let (provider, _) = numbers(N);
    let mut root: Box<dyn Widget> = Box::new(
        VirtualList::new(provider, ItemExtent::Fixed(ROW))
            .with_height(400.0)
            .with_snap(SnapType::Mandatory(SnapAxis::Y), SnapAlign::Start),
    );
    Frame::draw(&mut root, 360.0, 400.0);
    wheel_at(&mut root, -20.0);
    assert_eq!(list_of(root.as_ref())?.controller().offset_y(), 20.0);
    settle(&mut root);
    assert_eq!(list_of(root.as_ref())?.controller().offset_y(), ROW);
    Ok(())
}

#[test]
fn a_virtual_list_scrolls_to_an_item_smoothly_and_flings() -> Result<(), String> {
    use iron_engine_ui::core::scroll_controller::{ScrollAlign, ScrollBehavior};
    let (provider, _) = numbers(N);
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    Frame::draw(&mut root, 360.0, 400.0);
    list_mut(&mut root)?.scroll_to_index(500, ScrollAlign::Start, ScrollBehavior::Smooth);
    assert_eq!(list_of(root.as_ref())?.controller().offset_y(), 0.0);
    assert!(settle(&mut root) > 5);
    let list = list_of(root.as_ref())?;
    assert_eq!(list.controller().offset_y(), 500.0 * ROW);
    assert!(list.mounted_range().contains(&500), "the window followed");

    iron_engine_ui::js::events::set_scroll_gesture_active(true);
    wheel_at(&mut root, -30.0);
    iron_engine_ui::js::events::set_scroll_gesture_active(false);
    let id = root.id();
    let end = DomEvent::with_coords(
        DomEventKind::ScrollEnd {
            velocity_x: 0.0,
            velocity_y: -2000.0,
        },
        100.0,
        100.0,
    );
    root.dispatch_event_to_target(id, &end, LayoutRect::new(0.0, 0.0, 360.0, 400.0));
    settle(&mut root);
    let rest = list_of(root.as_ref())?.controller().offset_y();
    assert!(rest > 500.0 * ROW + 900.0, "momentum: {rest}");
    Ok(())
}

/// A provider that gives its estimates a block at a time.
struct Blocks {
    /// Calls of `estimate_height` (one per row before batching).
    singles: Rc<Cell<u64>>,
    /// Calls of `estimate_heights`.
    blocks: Rc<Cell<u64>>,
}

impl VirtualItemProvider for Blocks {
    fn len(&self) -> usize {
        5_000
    }
    fn key(&self, index: usize) -> u64 {
        index as u64
    }
    fn estimate_height(&self, index: usize) -> f32 {
        self.singles.set(self.singles.get() + 1);
        if index.is_multiple_of(2) {
            30.0
        } else {
            50.0
        }
    }
    fn estimate_heights(&self, start: usize, out: &mut [f32]) {
        self.blocks.set(self.blocks.get() + 1);
        for (k, h) in out.iter_mut().enumerate() {
            *h = if (start + k).is_multiple_of(2) {
                30.0
            } else {
                50.0
            };
        }
    }
    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let mut row = FlexContainer::col().with_child(Md3Text::new(format!("Item {index}")));
        row.style.height = CssValue::Dp(if index.is_multiple_of(2) { 30.0 } else { 50.0 });
        Box::new(row)
    }
    fn accessibility_summary(&self, index: usize) -> String {
        format!("Item {index}")
    }
}

/// The list builds its heights from `estimate_heights`, one call
/// per block of rows, and places the rows by them. Failed before: the list
/// asked `estimate_height` once per row (5,000 calls) and never the blocks.
#[test]
fn the_list_asks_its_estimates_a_block_at_a_time() {
    let (singles, blocks) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let list = VirtualList::new(
        Blocks {
            singles: singles.clone(),
            blocks: blocks.clone(),
        },
        ItemExtent::Variable,
    )
    .with_height(400.0);
    let mut root: Box<dyn Widget> = Box::new(list);
    Frame::draw(&mut root, 360.0, 400.0);
    assert_eq!(blocks.get(), 3, "5,000 rows in blocks of 2,048");
    assert_eq!(singles.get(), 0);
    let list = root
        .as_any()
        .downcast_ref::<VirtualList>()
        .map(|l| l.offset_of(4_001));
    // 2,001 rows of 30 and 2,000 of 50 above row 4,001.
    assert_eq!(list, Some(2_001.0 * 30.0 + 2_000.0 * 50.0));
}
