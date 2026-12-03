//! Keyed collections — `ListSignal` and `MapSignal`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_core::core::graph::{
    batch, live_node_count, Changes, Computed, Effect, ListPatch, ListSignal, MapPatch, MapSignal,
    Owner, CHANGE_LOG_CAPACITY,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
struct Row {
    id: u64,
    text: String,
}

fn rows(n: u64) -> ListSignal<Row> {
    ListSignal::new(
        (0..n)
            .map(|id| Row {
                id,
                text: format!("line {id}"),
            })
            .collect(),
        |r: &Row| r.id,
    )
}

/// 20 "rows on screen" observe their own key, one observer the structure,
/// one the whole list.
struct Screen {
    _owner: Owner,
    row_runs: Rc<RefCell<Vec<u32>>>,
    structure_runs: Rc<Cell<u32>>,
    all_runs: Rc<Cell<u32>>,
}

fn screen(list: &ListSignal<Row>, keys: std::ops::Range<u64>) -> Screen {
    let owner = Owner::new();
    let row_runs = Rc::new(RefCell::new(vec![0_u32; keys.clone().count()]));
    let structure_runs = Rc::new(Cell::new(0));
    let all_runs = Rc::new(Cell::new(0));
    owner.run(|| {
        for (slot, key) in keys.enumerate() {
            let list = list.clone();
            let runs = row_runs.clone();
            Effect::new(move || {
                let _ = list.with_key(key, |r| r.text.len());
                runs.borrow_mut()[slot] += 1;
            });
        }
        let l = list.clone();
        let s = structure_runs.clone();
        Effect::new(move || {
            let _ = l.len();
            s.set(s.get() + 1);
        });
        let l = list.clone();
        let a = all_runs.clone();
        Effect::new(move || {
            let _ = l.with(<[Row]>::len);
            a.set(a.get() + 1);
        });
    });
    Screen {
        _owner: owner,
        row_runs,
        structure_runs,
        all_runs,
    }
}

impl Screen {
    fn reset(&self) {
        self.row_runs.borrow_mut().iter_mut().for_each(|r| *r = 0);
        self.structure_runs.set(0);
        self.all_runs.set(0);
    }
    fn woke_rows(&self) -> Vec<usize> {
        self.row_runs
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .map(|(i, _)| i)
            .collect()
    }
}

#[test]
fn changing_one_item_of_ten_thousand_wakes_only_its_reader() {
    let list = rows(10_000);
    let view = screen(&list, 100..120);
    assert_eq!(list.tracked_keys(), 20, "one node per key on screen");
    view.reset();
    assert!(list.update_key(105, |r| r.text = "new".into()));
    assert_eq!(view.woke_rows(), [5], "only key 105's row");
    assert_eq!(view.structure_runs.get(), 0, "the structure did not change");
    assert_eq!(view.all_runs.get(), 1);
    // An item nobody shows: no row wakes.
    view.reset();
    list.update_key(9_000, |r| r.text.push('!'));
    assert!(view.woke_rows().is_empty());
}

#[test]
fn inserting_at_the_front_wakes_the_structure_not_the_items() {
    let list = rows(1_000);
    let view = screen(&list, 0..20);
    let revision = list.revision();
    view.reset();
    list.insert(
        0,
        Row {
            id: 5_000,
            text: "first".into(),
        },
    );
    assert!(
        view.woke_rows().is_empty(),
        "positions moved, items did not"
    );
    assert_eq!(view.structure_runs.get(), 1);
    assert_eq!(list.index_of(0), Some(1));
    let (_, changes) = list.changes_since(revision);
    assert_eq!(
        changes,
        Changes::Patches(vec![ListPatch::Insert { index: 0, count: 1 }])
    );
}

#[test]
fn removing_an_item_wakes_its_reader_and_frees_its_node() {
    let list = rows(100);
    let view = screen(&list, 0..5);
    let seen = Rc::new(Cell::new(Some(0)));
    let s = seen.clone();
    let l = list.clone();
    let _e = Effect::new(move || s.set(l.with_key(3, |r| r.id)));
    assert_eq!(seen.get(), Some(3));
    view.reset();
    let removed = list.remove_key(3).unwrap();
    assert_eq!(removed.id, 3);
    assert_eq!(seen.get(), None, "the reader sees it gone");
    assert_eq!(view.woke_rows(), [3]);
    assert_eq!(list.len(), 99);
    // Coming back wakes the readers of that key again.
    list.push(removed);
    assert_eq!(seen.get(), Some(3));
}

#[test]
fn the_change_log_replays_in_order_and_resets_when_too_far_behind() {
    let list = rows(10);
    let start = list.revision();
    list.push(Row {
        id: 10,
        text: String::new(),
    });
    list.update(2, |r| r.text.clear());
    list.move_item(0, 5);
    list.remove(1);
    let (now, changes) = list.changes_since(start);
    assert_eq!(now, start + 4);
    assert_eq!(
        changes,
        Changes::Patches(vec![
            ListPatch::Insert {
                index: 10,
                count: 1
            },
            ListPatch::Update { index: 2, key: 2 },
            ListPatch::Move { from: 0, to: 5 },
            ListPatch::Remove { index: 1, count: 1 },
        ])
    );
    assert_eq!(list.changes_since(now).1, Changes::Patches(vec![]));
    // Further behind than the log keeps: reset.
    for _ in 0..=CHANGE_LOG_CAPACITY {
        list.update(0, |r| r.text.push('x'));
    }
    assert_eq!(list.changes_since(now).1, Changes::Reset);
    // Replacing the list is a reset too.
    let at = list.revision();
    list.set(Vec::new());
    assert_eq!(list.changes_since(at).1, Changes::Reset);
}

#[test]
fn changing_a_key_in_update_is_published_as_a_reset() {
    let list = rows(3);
    let at = list.revision();
    list.update(1, |r| r.id = 99);
    assert_eq!(list.changes_since(at).1, Changes::Reset);
    assert_eq!(list.index_of(99), Some(1));
    assert_eq!(list.index_of(1), None);
}

#[test]
fn nodes_of_keys_nobody_reads_are_pruned() {
    let list = rows(1_000);
    {
        let _view = screen(&list, 0..200);
        assert_eq!(list.tracked_keys(), 200);
    }
    // The readers went away; new reads prune the idle nodes.
    let _later = screen(&list, 500..520);
    assert!(
        list.tracked_keys() <= 220 && list.tracked_keys() < 250,
        "{}",
        list.tracked_keys()
    );
    let _more = screen(&list, 600..700);
    assert!(list.tracked_keys() <= 120 + 64, "{}", list.tracked_keys());
}

#[test]
fn a_dropped_list_frees_its_nodes() {
    let before = live_node_count();
    {
        let list = rows(50);
        let _view = screen(&list, 0..10);
    }
    assert_eq!(live_node_count(), before);
}

#[test]
fn reentrant_changes_are_refused_not_a_panic() {
    let list = rows(3);
    let l = list.clone();
    let inner = Rc::new(Cell::new(true));
    let i = inner.clone();
    list.with(|_| i.set(l.update(0, |r| r.text.clear())));
    assert!(!inner.get(), "updating while reading is refused");
    assert!(list.update(0, |r| r.text.clear()));
}

#[test]
fn batched_changes_wake_once() {
    let list = rows(10);
    let view = screen(&list, 0..2);
    view.reset();
    batch(|| {
        list.update_key(0, |r| r.text.push('a'));
        list.update_key(0, |r| r.text.push('b'));
        list.push(Row {
            id: 77,
            text: String::new(),
        });
    });
    assert_eq!(view.woke_rows(), [0]);
    assert_eq!(view.row_runs.borrow()[0], 1);
    assert_eq!(view.structure_runs.get(), 1);
}

#[test]
fn map_signal_wakes_by_key_and_by_structure() {
    let map: MapSignal<String, u32> = MapSignal::new();
    map.insert("a".into(), 1);
    map.insert("b".into(), 2);
    let m = map.clone();
    let a = Computed::new(move || m.get(&"a".to_owned()).unwrap_or(0));
    let m = map.clone();
    let size = Computed::new(move || m.len());
    let a_runs = Rc::new(Cell::new(0));
    let r = a_runs.clone();
    let _e = Effect::new(move || {
        a.get();
        r.set(r.get() + 1);
    });
    assert_eq!((a.get(), size.get()), (1, 2));
    let at = map.revision();
    map.update(&"b".into(), |v| *v = 20);
    map.insert("c".into(), 3);
    assert_eq!(a_runs.get(), 1, "other keys do not wake the reader of a");
    assert_eq!(size.get(), 3);
    map.insert("a".into(), 10);
    assert_eq!((a.get(), a_runs.get()), (10, 2));
    map.remove(&"a".into());
    assert_eq!(a.get(), 0);
    let (_, changes) = map.changes_since(at);
    assert_eq!(
        changes,
        Changes::Patches(vec![
            MapPatch::Update("b".into()),
            MapPatch::Insert("c".into()),
            MapPatch::Update("a".into()),
            MapPatch::Remove("a".into()),
        ])
    );
    map.clear();
    assert_eq!(size.get(), 0);
    assert_eq!(map.changes_since(at).1, Changes::Reset);
}
