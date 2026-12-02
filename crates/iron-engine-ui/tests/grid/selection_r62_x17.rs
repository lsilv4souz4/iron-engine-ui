//! A selection never points to a row or item
//! that no longer exists: the virtual list drops the selected items that
//! left the list when its length shrinks. Each test builds its own widgets:
//! no shared state, no timers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use crate::support;
use support::*;

use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{ItemHeight, ListSelection, Md3VirtualList, VirtualItemProvider};

const W: f32 = 800.0;
const H: f32 = 400.0;

fn list_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3VirtualList, String> {
    root.as_any_mut()
        .downcast_mut::<Md3VirtualList>()
        .ok_or_else(|| "not a Md3VirtualList".to_string())
}

/// Provider whose length the test changes from outside, as an app does
/// when its collection shrinks.
struct Shrinking {
    len: Rc<Cell<usize>>,
}

impl VirtualItemProvider for Shrinking {
    fn len(&self) -> usize {
        self.len.get()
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

#[test]
fn the_list_selection_drops_items_that_left_the_list() -> Result<(), String> {
    let len = Rc::new(Cell::new(100));
    let mut root: Box<dyn Widget> = Box::new(
        Md3VirtualList::new(Shrinking { len: len.clone() }, ItemHeight::Fixed(56.0))
            .with_label("Itens")
            .with_height(H)
            .with_selection(ListSelection::Multi),
    );
    let _ = Frame::draw(&mut root, W, H);
    list_mut(&mut root)?.set_selected(&[3, 80]);
    assert_eq!(list_mut(&mut root)?.selected_indices(), vec![3, 80]);

    // The list falls from 100 to 10 items and remounts.
    len.set(10);
    list_mut(&mut root)?
        .list_mut()
        .ok_or("inner list")?
        .invalidate();
    assert_eq!(
        list_mut(&mut root)?.selected_indices(),
        vec![3],
        "item 80 left the list"
    );

    // Growing back does not bring the removed selection back.
    let _ = Frame::draw(&mut root, W, H);
    len.set(100);
    list_mut(&mut root)?
        .list_mut()
        .ok_or("inner list")?
        .invalidate();
    let _ = Frame::draw(&mut root, W, H);
    assert_eq!(list_mut(&mut root)?.selected_indices(), vec![3]);
    Ok(())
}
