//! `Md3VirtualList`, `Md3VirtualGrid` and `Md3ScrollView::with_axes`
//! (Shift+wheel horizontally).
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Axes, ItemHeight, ListSelection, Md3ScrollView, Md3VirtualGrid, Md3VirtualList,
};

const N: usize = 100_000;
const W: f32 = 800.0;
const H: f32 = 400.0;

const FRUITS: [&str; 6] = ["Abacate", "Banana", "Caju", "Damasco", "Figo", "Goiaba"];

fn label(i: usize) -> String {
    format!("{} {i}", FRUITS[i % FRUITS.len()])
}

fn list_of(root: &dyn Widget) -> Result<&Md3VirtualList, String> {
    root.as_any()
        .downcast_ref::<Md3VirtualList>()
        .ok_or_else(|| "not a Md3VirtualList".to_string())
}

fn grid_of(root: &dyn Widget) -> Result<&Md3VirtualGrid, String> {
    root.as_any()
        .downcast_ref::<Md3VirtualGrid>()
        .ok_or_else(|| "not a Md3VirtualGrid".to_string())
}

fn key_mod(code: KeyCode, shift: bool, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code.vk(),
        shift,
        ctrl,
        alt: false,
    })
}

fn send(root: &mut Box<dyn Widget>, target: WidgetId, rect: LayoutRect, event: &DomEvent) {
    root.dispatch_event_to_target(target, event, rect);
}

fn virtual_list() -> Box<dyn Widget> {
    Box::new(
        Md3VirtualList::from_labels(N, label)
            .with_label("Frutas")
            .with_height(H),
    )
}

#[test]
fn a_hundred_thousand_items_publish_at_most_forty_nodes() -> Result<(), String> {
    let mut root = virtual_list();
    let frame = Frame::draw(&mut root, W, H);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let nodes = a11y.tree.node_count();
    let list = list_of(root.as_ref())?.list().ok_or("inner list")?;
    eprintln!(
        "list of {N} items, {} mounted, {nodes} accessibility nodes, {} boxes",
        list.mounted_count(),
        frame.boxes.len()
    );
    assert!(nodes <= 40, "{nodes} nodes");
    assert!(frame.boxes.len() <= 40, "{} caixas", frame.boxes.len());
    let options = a11y.by_role(AccessibilityRole::ListBoxOption);
    assert!(!options.is_empty());
    assert!(options.iter().all(|o| o.set_size == Some(N)));
    assert!(frame.text.iter().any(|t| t.text == "Abacate 0"));
    Ok(())
}

#[test]
fn page_down_moves_one_page_without_jumping() -> Result<(), String> {
    let mut root = virtual_list();
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let target = list_of(root.as_ref())?.list_id();
    send(&mut root, target, rect, &DomEvent::new(DomEventKind::Focus));
    send(&mut root, target, rect, &key(KeyCode::PageDown.vk()));
    let list = list_of(root.as_ref())?.list().ok_or("inner list")?;
    let page = (H / 56.0) as usize;
    assert_eq!(list.focus_index(), page);
    let offset = list.controller().offset_y();
    assert!(offset > 0.0 && offset <= H, "rolou {offset}");
    // The focused row is fully visible, at the bottom edge.
    let r = list.item_rect(page);
    let vp = list.viewport();
    assert!(r.y >= vp.y && r.y + r.height <= vp.y + vp.height + 0.5);
    // Second page continues from there, again by one page.
    send(&mut root, target, rect, &key(KeyCode::PageDown.vk()));
    let list = list_of(root.as_ref())?.list().ok_or("inner list")?;
    assert_eq!(list.focus_index(), 2 * page);
    assert!(list.controller().offset_y() - offset <= H);
    send(&mut root, target, rect, &key(KeyCode::End.vk()));
    let list = list_of(root.as_ref())?.list().ok_or("inner list")?;
    assert_eq!(list.focus_index(), N - 1);
    assert!(list.mounted_range().contains(&(N - 1)));
    Ok(())
}

#[test]
fn type_ahead_and_multi_selection() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let sink = changes.clone();
    let mut root: Box<dyn Widget> = Box::new(
        Md3VirtualList::from_labels(N, label)
            .with_label("Frutas")
            .with_height(H)
            .with_selection(ListSelection::Multi)
            .with_on_change(move |s| sink.borrow_mut().push(s.indices())),
    );
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let target = list_of(root.as_ref())?.list_id();
    send(&mut root, target, rect, &DomEvent::new(DomEventKind::Focus));
    for e in KeyDsl::type_text("d") {
        send(&mut root, target, rect, &e);
    }
    let focus = list_of(root.as_ref())?.list().ok_or("inner")?.focus_index();
    assert_eq!(focus, 3, "Damasco 3");
    // "dd" (repeated) cycles to the next D.
    for e in KeyDsl::type_text("d") {
        send(&mut root, target, rect, &e);
    }
    assert_eq!(
        list_of(root.as_ref())?.list().ok_or("inner")?.focus_index(),
        9
    );
    // Space toggles, Shift+Down extends from the anchor.
    send(&mut root, target, rect, &key(KeyCode::Space.vk()));
    send(
        &mut root,
        target,
        rect,
        &key_mod(KeyCode::ArrowDown, true, false),
    );
    send(
        &mut root,
        target,
        rect,
        &key_mod(KeyCode::ArrowDown, true, false),
    );
    assert_eq!(list_of(root.as_ref())?.selected_indices(), vec![9, 10, 11]);
    assert_eq!(changes.borrow().last().cloned(), Some(vec![9, 10, 11]));
    let frame = Frame::draw(&mut root, W, H);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let selected: Vec<_> = a11y
        .by_role(AccessibilityRole::ListBoxOption)
        .into_iter()
        .filter(|n| n.selected == Some(true))
        .collect();
    assert_eq!(selected.len(), 3);
    let listbox = a11y.by_role(AccessibilityRole::ListBox);
    assert!(listbox.iter().any(|n| n.multiselectable));
    // Ctrl+A selects every item.
    send(&mut root, target, rect, &key_mod(KeyCode::A, false, true));
    assert_eq!(list_of(root.as_ref())?.selected_indices().len(), N);
    Ok(())
}

#[test]
fn estimated_heights_and_single_selection() -> Result<(), String> {
    struct Items;
    impl iron_engine_ui::widgets::VirtualItemProvider for Items {
        fn len(&self) -> usize {
            1000
        }
        fn key(&self, index: usize) -> u64 {
            index as u64
        }
        fn build(&mut self, index: usize) -> Box<dyn Widget> {
            let mut row = FlexContainer::col().with_child(Md3Text::new(format!("Linha {index}")));
            row.style.height = CssValue::Dp(if index.is_multiple_of(2) { 40.0 } else { 72.0 });
            Box::new(row)
        }
        fn accessibility_summary(&self, index: usize) -> String {
            format!("Linha {index}")
        }
    }
    let mut root: Box<dyn Widget> = Box::new(
        Md3VirtualList::new(Items, ItemHeight::Estimated(40.0))
            .with_label("Linhas")
            .with_height(300.0)
            .with_selection(ListSelection::Single),
    );
    Frame::draw(&mut root, W, 300.0);
    Frame::draw(&mut root, W, 300.0);
    let list = list_of(root.as_ref())?.list().ok_or("inner")?;
    assert_eq!(list.offset_of(2), 112.0, "measured 40 + 72");
    let frame = Frame::draw(&mut root, W, 300.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let target = list_of(root.as_ref())?.list_id();
    send(&mut root, target, rect, &DomEvent::new(DomEventKind::Focus));
    send(&mut root, target, rect, &key(KeyCode::Enter.vk()));
    send(&mut root, target, rect, &key(KeyCode::ArrowDown.vk()));
    send(&mut root, target, rect, &key(KeyCode::Enter.vk()));
    assert_eq!(list_of(root.as_ref())?.selected_indices(), vec![1]);
    Ok(())
}

fn catalog(min: f32) -> Box<dyn Widget> {
    Box::new(
        Md3VirtualGrid::from_labels(N, 120.0, min, |i| format!("Produto {i}"))
            .with_label("Catalog")
            .with_height(H)
            .with_selection(ListSelection::Single),
    )
}

#[test]
fn virtual_grid_mounts_a_window_and_counts_columns_by_width() -> Result<(), String> {
    let mut root = catalog(160.0);
    let frame = Frame::draw(&mut root, W, H);
    let frame2 = Frame::draw(&mut root, W, H);
    let grid = grid_of(root.as_ref())?;
    assert_eq!(grid.columns(), 5);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame2);
    a11y.assert_tree_valid()?;
    let nodes = a11y.tree.node_count();
    eprintln!(
        "grid of {N} items, {} columns, {} items mounted, {nodes} nodes, {} boxes",
        grid.columns(),
        grid.mounted_items().len(),
        frame2.boxes.len()
    );
    assert!(nodes <= 40, "{nodes} nodes");
    let cells = a11y.by_role(AccessibilityRole::GridCell);
    assert!(!cells.is_empty());
    assert!(cells
        .iter()
        .any(|c| c.row_index == Some(1) && c.column_index == Some(2)));
    assert!(grid.mounted_items().len() < 100);
    drop(frame);
    // Narrower: two columns.
    Frame::draw(&mut root, 400.0, H);
    Frame::draw(&mut root, 400.0, H);
    assert_eq!(grid_of(root.as_ref())?.columns(), 2);
    Ok(())
}

#[test]
fn virtual_grid_keyboard_is_two_dimensional() -> Result<(), String> {
    let mut root = catalog(160.0);
    Frame::draw(&mut root, W, H);
    let frame = Frame::draw(&mut root, W, H);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    let focus = |root: &dyn Widget| grid_of(root).map(|g| g.focus_index());
    send(&mut root, id, rect, &DomEvent::new(DomEventKind::Focus));
    send(&mut root, id, rect, &key(KeyCode::ArrowRight.vk()));
    assert_eq!(focus(root.as_ref())?, 1);
    send(&mut root, id, rect, &key(KeyCode::ArrowDown.vk()));
    assert_eq!(focus(root.as_ref())?, 6);
    send(&mut root, id, rect, &key(KeyCode::End.vk()));
    assert_eq!(focus(root.as_ref())?, 9, "end of the row");
    send(&mut root, id, rect, &key(KeyCode::Home.vk()));
    assert_eq!(focus(root.as_ref())?, 5);
    send(&mut root, id, rect, &key(KeyCode::PageDown.vk()));
    assert_eq!(
        focus(root.as_ref())?,
        5 + 3 * 5,
        "three rows of 120 dp per page"
    );
    send(&mut root, id, rect, &key_mod(KeyCode::End, false, true));
    assert_eq!(focus(root.as_ref())?, N - 1);
    let grid = grid_of(root.as_ref())?;
    assert!(grid.mounted_items().contains(&(N - 1)));
    send(&mut root, id, rect, &key(KeyCode::Space.vk()));
    assert_eq!(grid_of(root.as_ref())?.selected_indices(), vec![N - 1]);
    let frame = Frame::draw(&mut root, W, H);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    let active = a11y.active_descendant_of(id).ok_or("active cell")?;
    assert_eq!(active.role, AccessibilityRole::GridCell);
    assert_eq!(active.label.as_deref(), Some("Produto 99999"));
    assert_eq!(active.pos_in_set, Some(N));
    assert_eq!(active.selected, Some(true));
    send(&mut root, id, rect, &key_mod(KeyCode::Home, false, true));
    assert_eq!(focus(root.as_ref())?, 0);
    Ok(())
}

#[test]
fn scroll_view_axes_and_shift_wheel() -> Result<(), String> {
    let wide = || {
        let mut wide = FlexContainer::row();
        wide.style.width = CssValue::Dp(1000.0);
        wide.style.height = CssValue::Dp(600.0);
        wide
    };
    let wheel = |shift: bool| {
        DomEvent::with_coords(
            DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: -50.0,
            },
            100.0,
            100.0,
        )
        .with_modifiers(false, shift, false)
    };
    let view = |root: &dyn Widget| {
        root.as_any()
            .downcast_ref::<Md3ScrollView>()
            .map(|v| (v.scroll_offset_x(), v.scroll_offset()))
            .ok_or("scroll view")
    };
    // Both: Shift+wheel sideways, plain wheel down.
    let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(wide()).with_axes(Axes::Both));
    let frame = Frame::draw(&mut root, 300.0, 200.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    root.dispatch_event_to_target(id, &wheel(true), rect);
    assert_eq!(view(root.as_ref())?, (50.0, 0.0));
    root.dispatch_event_to_target(id, &wheel(false), rect);
    assert_eq!(view(root.as_ref())?, (50.0, 50.0));
    // Horizontal only: the plain wheel scrolls sideways too.
    let mut root: Box<dyn Widget> =
        Box::new(Md3ScrollView::new(wide()).with_axes(Axes::Horizontal));
    let frame = Frame::draw(&mut root, 300.0, 200.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    root.dispatch_event_to_target(id, &wheel(false), rect);
    assert_eq!(view(root.as_ref())?, (50.0, 0.0));
    // Vertical (default): Shift+wheel does not scroll sideways.
    let mut root: Box<dyn Widget> = Box::new(Md3ScrollView::new(wide()).with_axes(Axes::Vertical));
    let frame = Frame::draw(&mut root, 300.0, 200.0);
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    root.dispatch_event_to_target(id, &wheel(true), rect);
    assert_eq!(view(root.as_ref())?.0, 0.0);
    Ok(())
}

#[test]
fn static_frames_build_nothing_and_settle() -> Result<(), String> {
    for mut root in [virtual_list(), catalog(160.0)] {
        Frame::draw(&mut root, W, H);
        let first = Frame::draw(&mut root, W, H);
        let ids = WidgetId::allocated();
        for _ in 0..30 {
            let frame = Frame::draw(&mut root, W, H);
            assert_eq!(frame.boxes.len(), first.boxes.len());
        }
        assert_eq!(WidgetId::allocated(), ids, "nothing mounted while static");
        let rect = first.boxes.get(&root.id()).copied().ok_or("box")?;
        assert_idle(root.as_mut(), rect)?;
    }
    Ok(())
}

#[test]
fn metrics_matrix_keeps_the_window_small() -> Result<(), String> {
    for case in matrix() {
        let mut theme = ThemeManager::default();
        theme.set_ui_metrics(case.metrics);
        for mut root in [virtual_list(), catalog(160.0)] {
            Frame::draw_with(&mut root, W, H, &theme);
            let frame = Frame::draw_with(&mut root, W, H, &theme);
            let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
            a11y.assert_tree_valid()?;
            assert!(
                a11y.tree.node_count() <= 40,
                "{case:?}: {} nodes",
                a11y.tree.node_count()
            );
            assert!(!frame.text.is_empty(), "{case:?}: no text");
        }
    }
    Ok(())
}

#[test]
fn virtual_grid_releases_items_of_lines_that_leave() -> Result<(), String> {
    use std::collections::HashSet;
    #[derive(Default)]
    struct Log {
        built: HashSet<u64>,
        released: Vec<u64>,
    }
    struct Counted(Rc<RefCell<Log>>);
    impl iron_engine_ui::widgets::VirtualItemProvider for Counted {
        fn len(&self) -> usize {
            1000
        }
        fn key(&self, index: usize) -> u64 {
            index as u64
        }
        fn build(&mut self, index: usize) -> Box<dyn Widget> {
            self.0.borrow_mut().built.insert(index as u64);
            Box::new(Md3Text::new(format!("Item {index}")))
        }
        fn release(&mut self, key: u64, widget: Box<dyn Widget>) {
            assert!(
                widget.as_any().downcast_ref::<Md3Text>().is_some(),
                "devolve o widget do item {key}"
            );
            self.0.borrow_mut().released.push(key);
        }
        fn accessibility_summary(&self, index: usize) -> String {
            format!("Item {index}")
        }
    }
    let log = Rc::new(RefCell::new(Log::default()));
    let mut root: Box<dyn Widget> = Box::new(
        Md3VirtualGrid::new(Counted(log.clone()), 120.0, 160.0)
            .with_label("Itens")
            .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    let frame = Frame::draw(&mut root, W, H);
    let first: HashSet<u64> = grid_of(root.as_ref())?
        .mounted_items()
        .map(|i| i as u64)
        .collect();
    let rect = frame.boxes.get(&root.id()).copied().ok_or("box")?;
    let id = root.id();
    send(&mut root, id, rect, &DomEvent::new(DomEventKind::Focus));
    send(&mut root, id, rect, &key_mod(KeyCode::End, false, true));
    Frame::draw(&mut root, W, H);
    let mounted: HashSet<u64> = grid_of(root.as_ref())?
        .mounted_items()
        .map(|i| i as u64)
        .collect();
    let log = log.borrow();
    let released: HashSet<u64> = log.released.iter().copied().collect();
    assert_eq!(released.len(), log.released.len(), "each item once");
    assert!(
        first.iter().all(|k| released.contains(k)),
        "the initial window returns to the provider"
    );
    assert!(
        released.is_disjoint(&mounted),
        "mounted items are not released"
    );
    let expected: HashSet<u64> = log.built.difference(&mounted).copied().collect();
    assert_eq!(released, expected, "liberados = criados - montados");
    Ok(())
}

/// A list with estimated heights wraps its provider: the item's answer about
/// its activation still reaches the semantic tree.
#[test]
fn an_estimated_list_keeps_which_items_activate() -> Result<(), String> {
    struct Half;
    impl iron_engine_ui::widgets::VirtualItemProvider for Half {
        fn len(&self) -> usize {
            4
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
        fn is_activatable(&self, index: usize) -> bool {
            index.is_multiple_of(2)
        }
    }
    let mut root: Box<dyn Widget> = Box::new(
        iron_engine_ui::widgets::Md3VirtualList::new(
            Half,
            iron_engine_ui::widgets::ItemHeight::Estimated(40.0),
        )
        .with_height(H),
    );
    Frame::draw(&mut root, W, H);
    let frame = Frame::draw(&mut root, W, H);
    use iron_engine_ui::core::accessibility::AccessibilityTreeBuild as _;
    let tree = iron_engine_ui::core::accessibility::AccessibilityTree::build_from_tree(
        root.as_ref(),
        &frame.boxes,
    );
    let activates = |label: &str| {
        tree.nodes
            .values()
            .find(|n| n.label.as_deref() == Some(label))
            .map(|n| n.activatable)
    };
    assert_eq!(activates("Item 0"), Some(true));
    assert_eq!(activates("Item 1"), Some(false));
    Ok(())
}
