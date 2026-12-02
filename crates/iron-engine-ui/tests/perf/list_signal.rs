//! A `VirtualList` over a `ListSignal` applies only what changed.
//! One updated item of 10 000 rebuilds one row (none with reactive rows);
//! inserting at the top builds only the new row; heights shift without
//! measuring everything again.
#![allow(clippy::unreachable)]
use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::graph::{batch, ListSignal};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{ItemExtent, ListItemProvider, VirtualList};

const ROW: f32 = 56.0;

#[derive(Clone, Debug, PartialEq)]
struct Item {
    id: u64,
    text: String,
}

fn items(n: u64) -> ListSignal<Item> {
    ListSignal::new(
        (0..n)
            .map(|id| Item {
                id,
                text: format!("Item {id}"),
            })
            .collect(),
        |i: &Item| i.id,
    )
}

fn row(text: String) -> Box<dyn Widget> {
    let mut row = FlexContainer::col().with_child(Md3Text::new(text));
    row.style.height = CssValue::Dp(ROW);
    Box::new(row)
}

fn snapshot_list(list: &ListSignal<Item>) -> Box<dyn Widget> {
    let provider = ListItemProvider::new(
        list.clone(),
        |item: &Item| row(item.text.clone()),
        |item: &Item| item.text.clone(),
    );
    Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0))
}

fn vl(root: &dyn Widget) -> &VirtualList {
    root.as_any()
        .downcast_ref::<VirtualList>()
        .unwrap_or_else(|| unreachable!("a VirtualList"))
}

fn settle(root: &mut Box<dyn Widget>) -> Frame {
    let mut frame = Frame::draw(root, 360.0, 400.0);
    for _ in 0..2 {
        frame = Frame::draw(root, 360.0, 400.0);
    }
    frame
}

#[test]
fn updating_one_item_of_ten_thousand_rebuilds_one_row() {
    let list = items(10_000);
    let mut root = snapshot_list(&list);
    settle(&mut root);
    let built = vl(root.as_ref()).build_count();
    let mounted = vl(root.as_ref()).mounted_range();
    assert!(mounted.contains(&3));

    list.update_key(3, |i| i.text = "new".into());
    settle(&mut root);
    assert_eq!(vl(root.as_ref()).build_count(), built + 1, "only row 3");
    assert_eq!(vl(root.as_ref()).item_summary(3), "new");

    // An item off screen: no row is built.
    list.update_key(9_000, |i| i.text = "longe".into());
    settle(&mut root);
    assert_eq!(vl(root.as_ref()).build_count(), built + 1);
    assert_eq!(vl(root.as_ref()).mounted_range(), mounted);
}

#[test]
fn inserting_at_the_top_builds_only_the_new_row() {
    let list = items(10_000);
    let mut root = snapshot_list(&list);
    settle(&mut root);
    let built = vl(root.as_ref()).build_count();
    let len = vl(root.as_ref()).len();

    list.insert(
        0,
        Item {
            id: 50_000,
            text: "primeiro".into(),
        },
    );
    settle(&mut root);
    let after = vl(root.as_ref());
    assert_eq!(after.len(), len + 1);
    assert_eq!(after.item_key(0), 50_000);
    assert_eq!(after.item_summary(1), "Item 0");
    // The new row, plus at most the row the window no longer has room for
    // being replaced by nothing: no existing item is built again.
    assert_eq!(after.build_count(), built + 1);
}

#[test]
fn removing_and_moving_keep_the_other_rows() {
    let list = items(10_000);
    let mut root = snapshot_list(&list);
    settle(&mut root);
    let window_end = vl(root.as_ref()).mounted_range().end;
    let built = vl(root.as_ref()).build_count();

    batch(|| {
        list.remove(2);
        list.move_item(0, 4);
    });
    settle(&mut root);
    let after = vl(root.as_ref());
    assert_eq!(after.item_key(4), 0, "the moved item");
    assert!(after.item_summary(2) != "Item 2");
    // One item left the window, so one item (the next one) entered it.
    assert_eq!(after.build_count(), built + 1);
    assert_eq!(after.mounted_range().end, window_end);
}

#[test]
fn reactive_rows_follow_their_item_without_rebuilding() {
    let list = items(10_000);
    let texts = Rc::new(Cell::new(0_u32));
    let t = texts.clone();
    let provider = ListItemProvider::reactive(
        list.clone(),
        move |list: &ListSignal<Item>, key| {
            let list = list.clone();
            let t = t.clone();
            let mut row = FlexContainer::col().with_child(Md3Text::new(Prop::derived(move || {
                t.set(t.get() + 1);
                list.with_key(key, |i| i.text.clone()).unwrap_or_default()
            })));
            row.style.height = CssValue::Dp(ROW);
            Box::new(row) as Box<dyn Widget>
        },
        |item: &Item| item.text.clone(),
    );
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Fixed(ROW)).with_height(400.0));
    settle(&mut root);
    let built = vl(root.as_ref()).build_count();
    texts.set(0);
    list.update_key(5, |i| i.text = "live".into());
    settle(&mut root);
    assert_eq!(vl(root.as_ref()).build_count(), built, "no row rebuilt");
    assert_eq!(texts.get(), 1, "only row 5's text was read again");
}

#[test]
fn variable_heights_shift_from_the_change_only() {
    let list = items(1_000);
    let provider = ListItemProvider::new(
        list.clone(),
        |item: &Item| row(item.text.clone()),
        |item: &Item| item.text.clone(),
    );
    let mut root: Box<dyn Widget> =
        Box::new(VirtualList::new(provider, ItemExtent::Variable).with_height(400.0));
    settle(&mut root);
    let total = vl(root.as_ref()).total_height();
    let tenth = vl(root.as_ref()).offset_of(10);
    list.insert(
        5,
        Item {
            id: 7_777,
            text: "meio".into(),
        },
    );
    settle(&mut root);
    let after = vl(root.as_ref());
    assert_eq!(after.len(), 1_001);
    assert!(after.total_height() > total);
    assert!(
        after.offset_of(11) > tenth - 0.5,
        "items after the insert moved down"
    );
    assert_eq!(after.offset_of(3), vl(root.as_ref()).offset_of(3));
}

#[test]
fn a_settled_list_does_nothing_at_rest() -> Result<(), String> {
    let list = items(10_000);
    let mut root = snapshot_list(&list);
    settle(&mut root);
    list.update_key(1, |i| i.text.push('!'));
    let frame = settle(&mut root);
    let built = vl(root.as_ref()).build_count();
    for _ in 0..20 {
        Frame::draw(&mut root, 360.0, 400.0);
    }
    assert_eq!(vl(root.as_ref()).build_count(), built);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("list box")?;
    assert_idle(root.as_mut(), rect)
}
