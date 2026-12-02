//! Star rating (`Md3Rating`): precision, APG slider keyboard,
//! `on_change` only for user input, read-only, accessibility
//! and rest in the metrics matrix.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;

/// Width of one star (48 dp default touch target).
const CELL: f32 = 48.0;

fn recorder() -> (Rc<RefCell<Vec<f32>>>, impl Fn(f32) + 'static) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    (log, move |v| sink.borrow_mut().push(v))
}

/// Test rectangle: five 48 dp stars starting at `x = 0`.
fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, CELL * 5.0, CELL)
}

#[test]
fn click_middle_of_third_star_with_half_precision_gives_two_and_a_half() -> Result<(), String> {
    let (log, sink) = recorder();
    let mut r = Md3Rating::new("Rating", 0.0)
        .with_precision(RatingPrecision::Half)
        .with_on_change(sink);
    let r_box = std_layout(&mut r, 320.0)?;
    let (x, y) = (r_box.x + CELL * 2.5, r_box.y + r_box.height * 0.5);
    assert_eq!(click(&mut r, r_box, x, y), EventResponse::Consumed);
    assert_eq!(r.value(), 2.5);
    assert_eq!(*log.borrow(), vec![2.5]);
    // Right half of the same star is the whole star.
    let (x, y) = (r_box.x + CELL * 2.75, r_box.y + r_box.height * 0.5);
    click(&mut r, r_box, x, y);
    assert_eq!(r.value(), 3.0);
    // Left half of the fourth star.
    let (x, y) = (r_box.x + CELL * 3.1, r_box.y + r_box.height * 0.5);
    click(&mut r, r_box, x, y);
    assert_eq!(r.value(), 3.5);
    assert_eq!(*log.borrow(), vec![2.5, 3.0, 3.5]);
    Ok(())
}

#[test]
fn whole_precision_rounds_clicks_to_whole_stars() -> Result<(), String> {
    let mut r = Md3Rating::new("Rating", 0.0);
    let r_box = std_layout(&mut r, 320.0)?;
    let x = r_box.x + CELL * 2.5;
    click(&mut r, r_box, x, r_box.y + 10.0);
    assert_eq!(r.value(), 3.0);
    let x = r_box.x + CELL * 0.2;
    click(&mut r, r_box, x, r_box.y + 10.0);
    assert_eq!(r.value(), 1.0);
    Ok(())
}

#[test]
fn drag_updates_value_while_pressed() -> Result<(), String> {
    let (log, sink) = recorder();
    let mut r = Md3Rating::new("Rating", 0.0).with_on_change(sink);
    let b = std_layout(&mut r, 320.0)?;
    r.handle_event(&DomEvent::pointer_down(b.x + CELL * 0.5, b.y + 5.0, 0), b);
    r.handle_event(&DomEvent::pointer_move(b.x + CELL * 4.5, b.y + 5.0), b);
    assert!(r.is_dragging());
    assert_eq!(r.value(), 5.0);
    r.handle_event(&DomEvent::pointer_up(b.x + CELL * 4.5, b.y + 5.0, 0), b);
    assert!(!r.is_dragging());
    assert_eq!(*log.borrow(), vec![1.0, 5.0]);
    Ok(())
}

#[test]
fn keyboard_follows_apg_slider_for_whole_stars() -> Result<(), String> {
    let (log, sink) = recorder();
    let mut r = Md3Rating::new("Rating", 0.0).with_on_change(sink);
    let b = std_layout(&mut r, 320.0)?;
    for (k, expected) in [
        (RIGHT, 1.0),
        (UP, 2.0),
        (END, 5.0),
        (LEFT, 4.0),
        (HOME, 0.0),
        (PAGE_UP, 1.0),
        (PAGE_DOWN, 0.0),
        (DOWN, 0.0),
    ] {
        assert_eq!(
            r.handle_event(&key(k), b),
            EventResponse::Consumed,
            "key {k}"
        );
        assert_eq!(r.value(), expected, "key {k}");
    }
    // Limits do not notify: nothing changes at 0.
    assert_eq!(r.handle_event(&key(LEFT), b), EventResponse::Consumed);
    assert_eq!(*log.borrow(), vec![1.0, 2.0, 5.0, 4.0, 0.0, 1.0, 0.0]);
    Ok(())
}

#[test]
fn keyboard_steps_by_half_star_with_half_precision() -> Result<(), String> {
    let mut r = Md3Rating::new("Rating", 2.0)
        .with_precision(RatingPrecision::Half)
        .with_max(4);
    let b = std_layout(&mut r, 320.0)?;
    r.handle_event(&key(RIGHT), b);
    assert_eq!(r.value(), 2.5);
    r.handle_event(&key(UP), b);
    assert_eq!(r.value(), 3.0);
    r.handle_event(&key(PAGE_UP), b);
    assert_eq!(r.value(), 4.0);
    r.handle_event(&key(RIGHT), b);
    assert_eq!(r.value(), 4.0, "clamped at max");
    r.handle_event(&key(DOWN), b);
    assert_eq!(r.value(), 3.5);
    Ok(())
}

#[test]
fn on_change_fires_only_for_user_input() -> Result<(), String> {
    let (log, sink) = recorder();
    let signal = Signal::new(1.0_f32);
    let mut r = Md3Rating::new("Bound", signal).with_on_change(sink);
    let b = std_layout(&mut r, 320.0)?;
    r.set_value(3.0);
    assert_eq!(r.value(), 3.0);
    signal.set(4.0);
    r.tick(FRAME);
    assert_eq!(r.value(), 4.0);
    assert!(log.borrow().is_empty(), "programmatic changes are silent");
    // The user's change is written back to the signal and notified once.
    r.handle_event(&key(RIGHT), b);
    assert_eq!(signal.get(), 5.0);
    assert_eq!(*log.borrow(), vec![5.0]);
    // Assistive technology sets the value.
    r.handle_event(
        &DomEvent::new(DomEventKind::AccessibilitySetValue("2".into())),
        b,
    );
    assert_eq!(r.value(), 2.0);
    assert_eq!(*log.borrow(), vec![5.0, 2.0]);
    Ok(())
}

#[test]
fn readonly_and_disabled_ignore_pointer_and_keys() -> Result<(), String> {
    for (name, mut r) in [
        (
            "somente leitura",
            Md3Rating::new("Average", 2.0).with_readonly(true),
        ),
        (
            "desabilitada",
            Md3Rating::new("Average", 2.0).with_disabled(true),
        ),
    ] {
        let (log, sink) = recorder();
        r = r.with_on_change(sink);
        let b = std_layout(&mut r, 320.0)?;
        let x = b.x + CELL * 4.5;
        let y = b.y + 5.0;
        click(&mut r, b, x, y);
        assert_eq!(r.value(), 2.0, "{name}: click ignored");
        assert_eq!(
            r.handle_event(&key(RIGHT), b),
            EventResponse::Ignored,
            "{name}"
        );
        assert_eq!(
            r.handle_event(&key(END), b),
            EventResponse::Ignored,
            "{name}"
        );
        r.handle_event(
            &DomEvent::new(DomEventKind::AccessibilitySetValue("5".into())),
            b,
        );
        assert_eq!(r.value(), 2.0, "{name}: assistive set ignored");
        assert!(log.borrow().is_empty(), "{name}");
    }
    // Readonly stays focusable (it can be read); disabled does not.
    assert!(Md3Rating::new("R", 1.0).with_readonly(true).is_focusable());
    assert!(!Md3Rating::new("D", 1.0).with_disabled(true).is_focusable());
    Ok(())
}

#[test]
fn accessibility_is_a_slider_with_star_text() -> Result<(), String> {
    let r = Md3Rating::new("Rating", 3.0);
    let b = rect();
    let q = A11yQuery::of_widget(&r, b);
    q.assert_tree_valid()?;
    let node = q.by_role(AccessibilityRole::Slider);
    let node = node.first().ok_or("slider")?;
    assert_eq!(node.label.as_deref(), Some("Rating"));
    assert_eq!(node.value.as_deref(), Some("3 of 5 stars"));
    let range = node.range.ok_or("range")?;
    assert_eq!((range.value, range.min, range.max), (3.0, 0.0, 5.0));
    assert_eq!(range.step, Some(1.0));

    let half = Md3Rating::new("Filme", 2.5).with_precision(RatingPrecision::Half);
    let q = A11yQuery::of_widget(&half, b);
    let node = q.by_role(AccessibilityRole::Slider);
    let node = node.first().ok_or("slider")?;
    assert_eq!(node.value.as_deref(), Some("2.5 of 5 stars"));
    assert_eq!(node.range.ok_or("range")?.step, Some(0.5));
    Ok(())
}

#[test]
fn stars_spring_then_settle_to_idle() -> Result<(), String> {
    let mut r = Md3Rating::new("Rating", 0.0);
    let b = std_layout(&mut r, 320.0)?;
    click(&mut r, b, b.x + CELL * 2.5, b.y + 5.0);
    assert!(r.tick(FRAME), "the new stars are moving");
    let frames = settle(&mut r).ok_or("did not settle")?;
    assert!(frames > 0);
    assert_idle(&mut r, b)?;
    Ok(())
}

#[test]
fn reduced_motion_snaps_without_ticking() -> Result<(), String> {
    let mut r = Md3Rating::new("Rating", 0.0);
    let b = std_layout(&mut r, 320.0)?;
    r.set_reduced_motion(true);
    click(&mut r, b, b.x + CELL * 2.5, b.y + 5.0);
    assert_eq!(r.value(), 3.0);
    assert!(!r.tick(FRAME), "reduced motion has nothing to animate");
    Ok(())
}

#[test]
fn matrix_states_are_idle_and_have_accessible_targets() -> Result<(), String> {
    let states = || {
        vec![
            ("empty", Md3Rating::new("Av", 0.0)),
            (
                "meia",
                Md3Rating::new("Av", 2.5).with_precision(RatingPrecision::Half),
            ),
            ("full", Md3Rating::new("Av", 5.0)),
            (
                "somente leitura",
                Md3Rating::new("Av", 4.0).with_readonly(true),
            ),
            (
                "desabilitada",
                Md3Rating::new("Av", 1.0).with_disabled(true),
            ),
        ]
    };
    for case in matrix() {
        for (name, rating) in states() {
            let mut r = rating;
            let b = layout(&mut r, 320.0, case.metrics)?;
            let what = format!("{name} {case:?}");
            let touch = case.metrics.components().touch_target;
            assert!(b.width / 5.0 >= touch - 0.01, "{what}: alvo de toque");
            let (_, text) = paint(&r, b);
            assert_eq!(text.len(), 5 + r.value().ceil() as usize, "{what}");
            A11yQuery::of_widget(&r, b)
                .assert_tree_valid()
                .map_err(|e| format!("{what}: {e}"))?;
            assert_idle(&mut r, b).map_err(|e| format!("{what}: {e}"))?;
        }
    }
    Ok(())
}
