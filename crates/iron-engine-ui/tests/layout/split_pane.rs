//! N-pane split pane (`Md3SplitPane`). Dragging respects the minimum
//! and maximum of the neighbors; keyboard per the APG window splitter (8 px, Shift 1 px,
//! Enter collapses and restores, Home/End); proportions persist; semantic
//! tree with a `Splitter` per divider; metrics matrix; rest.

use crate::support;
use crate::support::widgets::close;
use crate::support::widgets::focus;
use crate::support::widgets::shift_key;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3SplitPane, SplitPaneAxis};

fn panes(n: usize) -> Vec<Box<dyn Widget>> {
    (0..n)
        .map(|_| Box::new(FlexContainer::col()) as Box<dyn Widget>)
        .collect()
}

fn three() -> Md3SplitPane {
    Md3SplitPane::new("Editor", SplitPaneAxis::Horizontal, panes(3))
        .with_pane_labels(&["Arquivos", "Código", "Output"])
}

fn drag(w: &mut dyn Widget, r: LayoutRect, from: (f32, f32), to: (f32, f32)) {
    w.handle_event(&DomEvent::pointer_down(from.0, from.1, 0), r);
    w.handle_event(&DomEvent::pointer_move(to.0, to.1), r);
    w.handle_event(&DomEvent::pointer_up(to.0, to.1, 0), r);
}

#[test]
fn equal_ratios_and_8_dp_grab_strips() -> Result<(), String> {
    let mut s = three();
    let r = std_layout(&mut s, 800.0)?;
    // 800 − 2 dividers of 4 dp = 792 → 264 per pane.
    let sizes = s.pane_sizes(r);
    assert!(sizes.iter().all(|w| close(*w, 264.0)), "{sizes:?}");
    let grabs = s.grab_rects(r);
    assert_eq!(grabs.len(), 2);
    assert!(grabs.iter().all(|g| close(g.width, 8.0)));
    let line = s.handle_rects(r)[0];
    assert!(close(grabs[0].x + 4.0, line.x + line.width * 0.5));
    Ok(())
}

#[test]
fn drag_respects_min_and_max_of_both_neighbours() -> Result<(), String> {
    let log = Rc::new(RefCell::new(0));
    let counter = log.clone();
    let mut s = three()
        .with_pane_limits(0, 100.0, 400.0)
        .with_pane_limits(1, 120.0, f32::INFINITY)
        .with_on_change(move |_| *counter.borrow_mut() += 1);
    let r = std_layout(&mut s, 800.0)?;
    let (x, y) = center(s.grab_rects(r)[0]);
    drag(&mut s, r, (x, y), (x - 500.0, y));
    let sizes = s.pane_sizes(r);
    assert!(close(sizes[0], 100.0), "minimum of pane 0: {sizes:?}");
    assert!(close(sizes[1], 428.0));
    assert!(close(sizes[2], 264.0), "the third does not change");
    let (x, y) = center(s.grab_rects(r)[0]);
    drag(&mut s, r, (x, y), (x + 900.0, y));
    let sizes = s.pane_sizes(r);
    // The maximum of pane 0 (400) fits before the minimum of pane 1 (528 − 120 = 408).
    assert!(close(sizes[0], 400.0), "maximum of pane 0: {sizes:?}");
    let (x, y) = center(s.grab_rects(r)[1]);
    drag(&mut s, r, (x, y), (x - 900.0, y));
    let sizes = s.pane_sizes(r);
    assert!(close(sizes[1], 120.0), "minimum of pane 1: {sizes:?}");
    assert!(*log.borrow() >= 3);
    // A touch outside the strips does not drag.
    assert_eq!(
        s.handle_event(&DomEvent::pointer_down(r.x + 10.0, y, 0), r),
        EventResponse::Ignored
    );
    Ok(())
}

#[test]
fn keyboard_follows_the_apg_window_splitter() -> Result<(), String> {
    let mut s = three().with_pane_limits(0, 100.0, 300.0);
    let r = std_layout(&mut s, 800.0)?;
    focus(&mut s, r);
    s.handle_event(&key(RIGHT), r);
    assert!(close(s.pane_sizes(r)[0], 272.0), "arrow: 8 px");
    s.handle_event(&shift_key(LEFT), r);
    assert!(close(s.pane_sizes(r)[0], 271.0), "Shift: 1 px");
    s.handle_event(&key(HOME), r);
    assert!(close(s.pane_sizes(r)[0], 100.0), "Home: minimum");
    s.handle_event(&key(END), r);
    assert!(close(s.pane_sizes(r)[0], 300.0), "End: maximum");
    assert_eq!(
        s.handle_event(&key(UP), r),
        EventResponse::Ignored,
        "the horizontal axis does not use Up/Down"
    );
    // F6 moves to the next divider.
    s.handle_event(&KeyDsl::press("F6")?, r);
    assert_eq!(s.active_handle(), 1);
    let before = s.pane_sizes(r);
    s.handle_event(&key(LEFT), r);
    let after = s.pane_sizes(r);
    assert!(close(after[0], before[0]));
    assert!(close(after[1], before[1] - 8.0));
    s.handle_event(&shift_key(117), r);
    assert_eq!(s.active_handle(), 0, "Shift+F6 goes back");
    // Vertical: Up/Down.
    let mut v = Md3SplitPane::new("Stack", SplitPaneAxis::Vertical, panes(2));
    let r = std_layout(&mut v, 400.0)?;
    let h0 = v.pane_sizes(r)[0];
    focus(&mut v, r);
    v.handle_event(&key(DOWN), r);
    assert!(close(v.pane_sizes(r)[0], h0 + 8.0));
    assert_eq!(v.handle_event(&key(RIGHT), r), EventResponse::Ignored);
    Ok(())
}

#[test]
fn enter_collapses_and_restores_the_preceding_pane() -> Result<(), String> {
    let mut s = three();
    let r = std_layout(&mut s, 800.0)?;
    focus(&mut s, r);
    s.handle_event(&key(RIGHT), r);
    s.handle_event(&key(ENTER), r);
    let sizes = s.pane_sizes(r);
    assert!(s.is_collapsed(0));
    assert!(close(sizes[0], 0.0), "{sizes:?}");
    assert!(close(sizes[1], 528.0), "{sizes:?}");
    s.handle_event(&key(ENTER), r);
    assert!(!s.is_collapsed(0));
    let sizes = s.pane_sizes(r);
    assert!(close(sizes[0], 272.0), "restores: {sizes:?}");
    assert!(close(sizes[1], 256.0));
    // When collapsed, the arrow that grows it reopens it.
    s.handle_event(&key(ENTER), r);
    s.handle_event(&key(RIGHT), r);
    assert!(!s.is_collapsed(0));
    Ok(())
}

#[test]
fn ratios_persist_and_restore() -> Result<(), String> {
    let saved = Rc::new(RefCell::new(Vec::new()));
    let sink = saved.clone();
    let mut s = three().with_on_change(move |r| *sink.borrow_mut() = r.to_vec());
    let r = std_layout(&mut s, 800.0)?;
    focus(&mut s, r);
    for _ in 0..4 {
        s.handle_event(&key(RIGHT), r);
    }
    let ratios = saved.borrow().clone();
    assert_eq!(ratios, s.ratios());
    assert!(close(ratios.iter().sum::<f32>(), 1.0));
    let mut restored = three().with_ratios(&ratios);
    let r2 = std_layout(&mut restored, 800.0)?;
    let (a, b) = (s.pane_sizes(r), restored.pane_sizes(r2));
    assert!(a.iter().zip(&b).all(|(x, y)| close(*x, *y)), "{a:?} {b:?}");
    assert!(close(a[0], 296.0));
    // Invalid proportions are ignored.
    let bad = three().with_ratios(&[1.0, 2.0]);
    assert!(bad.ratios().iter().all(|x| close(*x, 1.0 / 3.0)));
    // `with_ratios` normalizes.
    let n = three().with_ratios(&[2.0, 1.0, 1.0]);
    assert!(close(n.ratios()[0], 0.5));
    Ok(())
}

#[test]
fn layout_engine_places_panes_like_pane_rects() -> Result<(), String> {
    let s = three().with_ratios(&[0.2, 0.5, 0.3]);
    let ids: Vec<_> = s.children().iter().map(|c| c.id()).collect();
    let mut root: Box<dyn Widget> = Box::new(s);
    let frame = Frame::draw(&mut root, 1000.0, 600.0);
    let rect = *frame.boxes.get(&root.id()).ok_or("no split box")?;
    let split = root.as_any().downcast_ref::<Md3SplitPane>().ok_or("type")?;
    let mine = split.pane_rects(rect);
    for (id, want) in ids.iter().zip(&mine) {
        let got = frame.boxes.get(id).ok_or("no pane box")?;
        assert!((got.x - want.x).abs() < 1.0 && (got.width - want.width).abs() < 1.0);
    }
    // The capture strips are the split's hit boxes (focusable).
    let grabs: Vec<_> = frame.hits.iter().filter(|h| h.id == root.id()).collect();
    assert_eq!(grabs.len(), 2);
    assert!(grabs.iter().all(|h| h.is_focusable));
    Ok(())
}

#[test]
fn accessibility_has_a_splitter_per_handle_with_percentage() -> Result<(), String> {
    let mut s = three();
    let r = std_layout(&mut s, 800.0)?;
    focus(&mut s, r);
    let q = A11yQuery::of_widget(&s, r);
    q.assert_tree_valid()?;
    let splitters = q.by_role(AccessibilityRole::Splitter);
    assert_eq!(splitters.len(), 2);
    assert_eq!(splitters[0].value.as_deref(), Some("33%"));
    assert_eq!(
        splitters[0].label.as_deref(),
        Some("Splitter between Arquivos and Código")
    );
    assert!(splitters[0].range.is_some());
    assert_eq!(splitters[0].controls, vec![s.children()[0].id()]);
    let active = q.active_descendant_of(s.id()).ok_or("no active divider")?;
    assert_eq!(active.id, s.handle_ids()[0]);
    s.handle_event(&key(END), r);
    let q = A11yQuery::of_widget(&s, r);
    let v = q.by_role(AccessibilityRole::Splitter)[0].value.clone();
    assert_eq!(v.as_deref(), Some("57%"), "264 + 264 − 80 = 448 of 792");
    Ok(())
}

#[test]
fn matrix_sizes_fill_the_area_and_respect_minimums() -> Result<(), String> {
    for case in matrix() {
        let mut s = three().with_pane_limits(2, 150.0, 300.0);
        let r = layout(&mut s, 900.0, case.metrics)?;
        let sizes = s.pane_sizes(r);
        let line = s.handle_rects(r)[0].width;
        let total: f32 = sizes.iter().sum::<f32>() + 2.0 * line;
        assert!(close(total, r.width), "{case:?}: {total}");
        focus(&mut s, r);
        s.handle_event(&KeyDsl::press("F6")?, r);
        for _ in 0..80 {
            s.handle_event(&key(RIGHT), r);
        }
        let sizes = s.pane_sizes(r);
        assert!(sizes[2] >= 150.0 - 0.05, "{case:?}: {sizes:?}");
        assert!(s.grab_rects(r).iter().all(|g| g.width >= 8.0 - 0.01));
    }
    Ok(())
}

#[test]
fn split_pane_is_idle_after_drag_and_keys() -> Result<(), String> {
    let mut s = three();
    let r = std_layout(&mut s, 800.0)?;
    assert_idle(&mut s, r)?;
    let (x, y) = center(s.grab_rects(r)[0]);
    drag(&mut s, r, (x, y), (x + 40.0, y));
    focus(&mut s, r);
    s.handle_event(&key(ENTER), r);
    assert_idle(&mut s, r)?;
    Ok(())
}
