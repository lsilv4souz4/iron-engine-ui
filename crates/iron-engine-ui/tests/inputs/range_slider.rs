//! Range slider (two thumbs), vertical slider and `on_release`.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::locale::{Locale, NumberFormat};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3RangeSlider, Md3Slider, SliderOrientation};

fn log<T: 'static>() -> (Rc<RefCell<Vec<T>>>, impl Fn(T) + 'static) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    (log, move |v| sink.borrow_mut().push(v))
}

fn drag(w: &mut dyn Widget, r: LayoutRect, points: &[(f32, f32)]) {
    let Some(((x0, y0), rest)) = points.split_first() else {
        return;
    };
    w.handle_event(&DomEvent::pointer_down(*x0, *y0, 0), r);
    let mut last = (*x0, *y0);
    for (x, y) in rest {
        w.handle_event(&DomEvent::pointer_move(*x, *y), r);
        last = (*x, *y);
    }
    w.handle_event(&DomEvent::pointer_up(last.0, last.1, 0), r);
}

fn at(r: LayoutRect, t: f32) -> f32 {
    // Same travel as the track: inset by half the 16 dp track.
    r.x + 8.0 + (r.width - 16.0) * t
}

#[test]
fn slider_on_release_fires_once_per_drag_and_per_key_commit() -> Result<(), String> {
    let (changes, on_change) = log::<f32>();
    let (releases, on_release) = log::<f32>();
    let mut s = Md3Slider::new("Volume", 0.0, 100.0, 0.0)
        .with_on_change(on_change)
        .with_on_release(on_release);
    let r = std_layout(&mut s, 400.0)?;
    let cy = r.y + r.height * 0.5;
    drag(
        &mut s,
        r,
        &[(at(r, 0.1), cy), (at(r, 0.3), cy), (at(r, 0.5), cy)],
    );
    assert!(changes.borrow().len() >= 3, "on_change per value");
    assert_eq!(releases.borrow().len(), 1, "on_release once per drag");
    assert!((releases.borrow()[0] - 50.0).abs() < 0.5);
    s.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    s.handle_event(&key(RIGHT), r);
    assert_eq!(releases.borrow().len(), 2, "keyboard commit releases");
    s.handle_event(&key(HOME), r);
    s.handle_event(&key(HOME), r);
    assert_eq!(releases.borrow().len(), 3, "no release without a change");
    Ok(())
}

#[test]
fn vertical_slider_up_increases_and_bottom_is_min() -> Result<(), String> {
    let mut s = Md3Slider::new("Ganho", 0.0, 10.0, 5.0)
        .with_steps(9)
        .with_orientation(SliderOrientation::Vertical);
    let r = std_layout(&mut s, 400.0)?;
    assert!(r.height > r.width, "axes swap: {r:?}");
    s.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    s.handle_event(&key(UP), r);
    assert_eq!(s.value(), 6.0);
    s.handle_event(&key(DOWN), r);
    s.handle_event(&key(DOWN), r);
    assert_eq!(s.value(), 4.0);
    // Pointer near the bottom gives the minimum, near the top the maximum.
    let cx = r.x + r.width * 0.5;
    drag(&mut s, r, &[(cx, r.y + r.height - 1.0)]);
    assert_eq!(s.value(), 0.0);
    drag(&mut s, r, &[(cx, r.y + 1.0)]);
    assert_eq!(s.value(), 10.0);
    // The handle is at the top and the label beside it while dragging.
    let (hx, hy) = s.handle_center(r);
    assert!((hx - cx).abs() < 0.01 && hy < r.y + r.height * 0.5);
    s.handle_event(&DomEvent::pointer_down(cx, r.y + 1.0, 0), r);
    let label = s.value_label_rect(r);
    assert!(label.x >= r.x + r.width * 0.5, "label beside: {label:?}");
    assert!(label.y < hy && label.y + label.height > hy);
    s.handle_event(&DomEvent::pointer_up(cx, r.y + 1.0, 0), r);
    Ok(())
}

#[test]
fn horizontal_slider_unchanged_by_default() -> Result<(), String> {
    let mut s = Md3Slider::new("V", 0.0, 100.0, 40.0);
    assert_eq!(s.orientation(), SliderOrientation::Horizontal);
    let r = std_layout(&mut s, 400.0)?;
    assert!(r.width > r.height);
    let (hx, _) = s.handle_center(r);
    assert!((hx - s.handle_x(r)).abs() < 0.01);
    Ok(())
}

#[test]
fn range_handles_never_cross() -> Result<(), String> {
    let (changes, on_change) = log::<(f32, f32)>();
    let mut s = Md3RangeSlider::new("Price", 0.0, 100.0, (20.0, 60.0)).with_on_change(on_change);
    let r = std_layout(&mut s, 400.0)?;
    let cy = r.y + r.height * 0.5;
    // Grab the start handle and push it past the end one: it stops there.
    drag(&mut s, r, &[(at(r, 0.21), cy), (at(r, 0.9), cy)]);
    assert_eq!(s.values(), (60.0, 60.0));
    assert!(changes.borrow().iter().all(|(a, b)| a <= b));
    // Keyboard on the end handle cannot go below the start one either.
    let mut s = Md3RangeSlider::new("Faixa", 0.0, 100.0, (40.0, 50.0))
        .with_steps(9)
        .with_min_distance(10.0);
    let r = std_layout(&mut s, 400.0)?;
    let ids = s.thumb_ids();
    s.dispatch_event_to_target(ids[1], &DomEvent::new(DomEventKind::Focus), r);
    assert_eq!(s.active_thumb(), 1);
    s.dispatch_event_to_target(ids[1], &key(LEFT), r);
    assert_eq!(s.values(), (40.0, 50.0), "min distance holds");
    s.dispatch_event_to_target(ids[1], &key(HOME), r);
    assert_eq!(s.values(), (40.0, 50.0));
    s.dispatch_event_to_target(ids[1], &key(END), r);
    assert_eq!(s.values(), (40.0, 100.0));
    s.dispatch_event_to_target(ids[0], &DomEvent::new(DomEventKind::Focus), r);
    s.dispatch_event_to_target(ids[0], &key(END), r);
    assert_eq!(s.values(), (90.0, 100.0), "End stops before the other");
    s.dispatch_event_to_target(ids[0], &key(UP), r);
    assert_eq!(s.values(), (90.0, 100.0));
    s.dispatch_event_to_target(ids[0], &key(PAGE_DOWN), r);
    assert_eq!(s.values(), (80.0, 100.0));
    s.dispatch_event_to_target(ids[0], &key(HOME), r);
    assert_eq!(s.values(), (0.0, 100.0));
    // Reversed input is ordered, distance enforced.
    let s = Md3RangeSlider::new("X", 0.0, 10.0, (8.0, 2.0));
    assert_eq!(s.values(), (2.0, 8.0));
    let s = Md3RangeSlider::new("X", 0.0, 10.0, (5.0, 5.0)).with_min_distance(3.0);
    assert_eq!(s.values(), (5.0, 8.0));
    Ok(())
}

#[test]
fn range_on_release_once_per_drag_and_pointer_picks_nearest() -> Result<(), String> {
    let (releases, on_release) = log::<(f32, f32)>();
    let mut s = Md3RangeSlider::new("Ano", 0.0, 100.0, (20.0, 80.0)).with_on_release(on_release);
    let r = std_layout(&mut s, 400.0)?;
    let cy = r.y + r.height * 0.5;
    drag(
        &mut s,
        r,
        &[(at(r, 0.7), cy), (at(r, 0.75), cy), (at(r, 0.7), cy)],
    );
    assert_eq!(s.active_thumb(), 1, "nearest is the end handle");
    assert_eq!(releases.borrow().len(), 1);
    assert!((s.values().1 - 70.0).abs() < 0.5 && s.values().0 == 20.0);
    drag(&mut s, r, &[(at(r, 0.1), cy), (at(r, 0.3), cy)]);
    assert_eq!(s.active_thumb(), 0);
    assert_eq!(releases.borrow().len(), 2);
    assert!(!s.is_dragging());
    // Keyboard commit releases once per change.
    s.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    s.handle_event(&key(RIGHT), r);
    assert_eq!(releases.borrow().len(), 3);
    // Hit boxes split at the midpoint: each half belongs to its handle.
    let mid = (s.thumb_center(r, 0).0 + s.thumb_center(r, 1).0) * 0.5;
    let left = s.thumb_hit_rect(r, 0);
    let right = s.thumb_hit_rect(r, 1);
    assert!((left.x + left.width - mid).abs() < 0.01 && (right.x - mid).abs() < 0.01);
    Ok(())
}

#[test]
fn range_vertical_keys_and_pointer() -> Result<(), String> {
    let mut s = Md3RangeSlider::new("Level", 0.0, 10.0, (2.0, 8.0))
        .with_steps(9)
        .with_orientation(SliderOrientation::Vertical);
    let r = std_layout(&mut s, 400.0)?;
    assert!(r.height > r.width);
    let ids = s.thumb_ids();
    s.dispatch_event_to_target(ids[1], &DomEvent::new(DomEventKind::Focus), r);
    s.dispatch_event_to_target(ids[1], &key(UP), r);
    assert_eq!(s.values(), (2.0, 9.0), "Up increases");
    s.dispatch_event_to_target(ids[1], &key(DOWN), r);
    assert_eq!(s.values(), (2.0, 8.0));
    // The end handle sits above the start one.
    assert!(s.thumb_center(r, 1).1 < s.thumb_center(r, 0).1);
    let cx = r.x + r.width * 0.5;
    drag(&mut s, r, &[(cx, r.y + r.height - 2.0)]);
    assert_eq!(s.active_thumb(), 0);
    assert_eq!(s.values(), (0.0, 8.0));
    Ok(())
}

#[test]
fn range_a11y_two_slider_nodes_with_number_format() -> Result<(), String> {
    let mut s = Md3RangeSlider::new("Price", 0.0, 2000.0, (250.5, 1500.0))
        .with_number_format(NumberFormat::for_locale(Locale::PtBr).with_fraction_digits(2, 2))
        .with_thumb_labels("From", "To");
    let r = std_layout(&mut s, 400.0)?;
    let ids = s.thumb_ids();
    s.dispatch_event_to_target(ids[1], &DomEvent::new(DomEventKind::Focus), r);
    let q = A11yQuery::of_widget(&s, r);
    q.assert_tree_valid()?;
    let sliders = q.by_role(AccessibilityRole::Slider);
    assert_eq!(sliders.len(), 2);
    let start = q.by_label("From").ok_or("start node")?;
    let end = q.by_label("To").ok_or("end node")?;
    assert_eq!(start.value.as_deref(), Some("250,50"));
    assert_eq!(end.value.as_deref(), Some("1.500,00"));
    assert!(start.is_focusable && end.is_focusable);
    assert!(end.is_focused && !start.is_focused);
    // Each handle's range stops at the other.
    let sr = start.range.as_ref().ok_or("start range")?;
    let er = end.range.as_ref().ok_or("end range")?;
    assert_eq!((sr.min, sr.max), (0.0, 1500.0));
    assert_eq!((er.min, er.max), (250.5, 2000.0));
    assert_eq!(q.by_role(AccessibilityRole::Group).len(), 1);
    // Default labels.
    let mut d = Md3RangeSlider::new("Faixa", 0.0, 1.0, (0.2, 0.4));
    let r = std_layout(&mut d, 300.0)?;
    let q = A11yQuery::of_widget(&d, r);
    assert!(q.by_label("Minimum").is_some() && q.by_label("Maximum").is_some());
    Ok(())
}

#[test]
fn range_tab_visits_both_handles_in_a_frame() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(Md3RangeSlider::new("R", 0.0, 100.0, (10.0, 90.0)));
    let frame = Frame::draw(&mut root, 400.0, 200.0);
    let s = root
        .as_any()
        .downcast_ref::<Md3RangeSlider>()
        .ok_or("downcast")?;
    let ids = s.thumb_ids();
    let focusable: Vec<_> = frame
        .hits
        .iter()
        .filter(|h| h.is_focusable)
        .map(|h| h.id)
        .collect();
    assert_eq!(focusable, ids.to_vec());
    assert!(frame.boxes.contains_key(&ids[0]) && frame.boxes.contains_key(&ids[1]));
    Ok(())
}

#[test]
fn matrix_and_idle() -> Result<(), String> {
    for case in matrix() {
        for orientation in [SliderOrientation::Horizontal, SliderOrientation::Vertical] {
            for (name, steps, disabled) in
                [("cont", 0, false), ("disc", 4, false), ("des", 0, true)]
            {
                let what = format!("{name} {orientation:?} {case:?}");
                let mut s = Md3RangeSlider::new("R", 0.0, 100.0, (25.0, 75.0))
                    .with_steps(steps)
                    .with_disabled(disabled)
                    .with_orientation(orientation);
                let r = layout(&mut s, 360.0, case.metrics)?;
                let thickness = r.width.min(r.height);
                assert!(
                    thickness >= case.metrics.components().touch_target - 0.01,
                    "{what}"
                );
                let (prims, _) = paint(&s, r);
                assert!(prims.len() >= 5, "{what}: track and handles");
                for thumb in 0..2 {
                    let (x, y) = s.thumb_center(r, thumb);
                    assert!(r.contains_point(x, y), "{what}");
                }
                A11yQuery::of_widget(&s, r)
                    .assert_tree_valid()
                    .map_err(|e| format!("{what}: {e}"))?;
                assert_idle(&mut s, r).map_err(|e| format!("{what}: {e}"))?;
                let mut v = Md3Slider::new("V", 0.0, 1.0, 0.5)
                    .with_steps(steps)
                    .with_orientation(orientation);
                let r = layout(&mut v, 360.0, case.metrics)?;
                assert_idle(&mut v, r).map_err(|e| format!("{what}: {e}"))?;
            }
        }
    }
    Ok(())
}

#[test]
fn range_signal_two_way() -> Result<(), String> {
    let signal = iron_engine_ui::core::graph::Signal::new((10.0_f32, 20.0_f32));
    let mut s = Md3RangeSlider::new("S", 0.0, 100.0, signal);
    let r = std_layout(&mut s, 400.0)?;
    s.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    s.handle_event(&key(END), r);
    assert_eq!(signal.get(), (20.0, 20.0));
    Ok(())
}
