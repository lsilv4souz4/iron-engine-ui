//! Stepper (`Md3Stepper`) and step indicator (`Md3Steps`): linear
//! mode prevents skipping uncompleted steps, number→check morph and spring
//! connector that settle, reduced motion, semantics (TabList in free
//! mode, List with `current=step` in linear) and rest in the matrix.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleCurrent};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Step;

const W: f32 = 600.0;

fn steps() -> Vec<Step> {
    vec![
        Step::new("Account")
            .with_subtitle("Name and email")
            .with_content(Md3Button::new("Continue", ButtonVariant::Filled)),
        Step::new("Address").with_content(Md3Button::new("Validate", ButtonVariant::Filled)),
        Step::new("Payment").with_content(Md3Button::new("Pay", ButtonVariant::Filled)),
        Step::new("Review"),
    ]
}

fn stepper(mode: StepperMode, orientation: StepperOrientation) -> Md3Stepper {
    Md3Stepper::new("Sign-up", steps())
        .with_mode(mode)
        .with_orientation(orientation)
}

#[test]
fn linear_mode_blocks_jumping_to_unfinished_steps() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let sink = changes.clone();
    let mut s = stepper(StepperMode::Linear, StepperOrientation::Horizontal)
        .with_on_change(move |i| sink.borrow_mut().push(i));
    let rect = std_layout(&mut s, W)?;
    assert!(!s.can_go_to(2));
    assert!(!s.go_to(2), "API cannot jump ahead");
    let headers = s.header_rects(rect);
    let (x, y) = center(headers[3]);
    click(&mut s, rect, x, y);
    assert_eq!(s.active(), 0, "click on an unfinished step is blocked");
    // Keyboard skips unreachable steps.
    assert_eq!(s.handle_event(&key(RIGHT), rect), EventResponse::Consumed);
    assert_eq!(s.focused_index(), 0, "nothing reachable to the right");
    assert!(s.next());
    assert_eq!(s.active(), 1);
    assert_eq!(s.state(0), StepState::Done);
    assert_eq!(s.state(1), StepState::Active);
    assert_eq!(s.state(2), StepState::Pending);
    assert!(s.can_go_to(0) && s.can_go_to(1) && !s.can_go_to(2));
    let (x, y) = center(headers[0]);
    click(&mut s, rect, x, y);
    assert_eq!(s.active(), 0, "a finished step is reachable");
    assert!(s.go_to(1));
    assert!(s.back());
    assert_eq!(s.active(), 0);
    assert_eq!(*changes.borrow(), vec![1, 0, 1, 0]);
    Ok(())
}

#[test]
fn free_mode_reaches_any_step_with_keys_and_clicks() -> Result<(), String> {
    let mut s = stepper(StepperMode::Free, StepperOrientation::Horizontal);
    let rect = std_layout(&mut s, W)?;
    let (x, y) = center(s.header_rects(rect)[3]);
    click(&mut s, rect, x, y);
    assert_eq!(s.active(), 3);
    s.handle_event(&key(HOME), rect);
    assert_eq!(s.focused_index(), 0);
    assert_eq!(s.active(), 3, "arrows only move the focus");
    s.handle_event(&key(RIGHT), rect);
    s.handle_event(&key(ENTER), rect);
    assert_eq!(s.active(), 1);
    Ok(())
}

#[test]
fn finish_callback_and_error_state() -> Result<(), String> {
    let (count, sink) = counter();
    let mut s = stepper(StepperMode::Linear, StepperOrientation::Vertical)
        .with_on_finish(move || sink.set(sink.get() + 1));
    s.set_error(0, true);
    assert_eq!(s.state(0), StepState::Error);
    for _ in 0..4 {
        s.next();
    }
    assert_eq!(s.active(), 3);
    assert_eq!(count.get(), 1, "finish once on the last step");
    assert_eq!(s.state(0), StepState::Done, "next clears the error");
    Ok(())
}

#[test]
fn only_the_active_content_is_laid_out_and_semantic() -> Result<(), String> {
    for orientation in [StepperOrientation::Horizontal, StepperOrientation::Vertical] {
        let s = stepper(StepperMode::Linear, orientation);
        let ids: Vec<WidgetId> = s.children().iter().map(|c| c.id()).collect();
        assert_eq!(ids.len(), 1);
        let mut root: Box<dyn Widget> = Box::new(s);
        let frame = Frame::draw(&mut root, W, 600.0);
        assert!(frame.boxes.contains_key(&ids[0]));
        let q = A11yQuery::of_frame(root.as_ref(), &frame);
        q.assert_tree_valid()?;
        assert_eq!(q.by_label("Continue").map(|n| n.id), Some(ids[0]));
        assert!(q.by_label("Validate").is_none(), "{orientation:?}");
        assert!(q.by_label("Pay").is_none());
        let s = root
            .downcast_mut::<Md3Stepper>()
            .ok_or("downcast stepper")?;
        s.next();
        let mut frame_root = root;
        let frame = Frame::draw(&mut frame_root, W, 600.0);
        let q = A11yQuery::of_frame(frame_root.as_ref(), &frame);
        assert!(q.by_label("Validate").is_some());
        assert!(q.by_label("Continue").is_none());
        // Vertical: the content sits below the active header, indented.
        if orientation == StepperOrientation::Vertical {
            let s = frame_root
                .downcast_ref::<Md3Stepper>()
                .ok_or("downcast stepper")?;
            let rect = *frame.boxes.get(&s.id()).ok_or("stepper box")?;
            let content = q.by_label("Validate").ok_or("content")?.bounds;
            let headers = s.header_rects(rect);
            assert!(content.y >= headers[1].y + headers[1].height - 0.5);
            assert!(headers[2].y >= content.y + content.height - 0.5);
            assert!(content.x > headers[1].x + STEP_CIRCLE_DP);
        }
    }
    Ok(())
}

#[test]
fn accessibility_free_is_tablist_linear_is_list_with_current_step() -> Result<(), String> {
    let mut free = stepper(StepperMode::Free, StepperOrientation::Horizontal);
    let rect = std_layout(&mut free, W)?;
    free.go_to(2);
    let q = A11yQuery::of_widget(&free, rect);
    q.assert_tree_valid()?;
    assert_eq!(q.by_role(AccessibilityRole::TabList).len(), 1);
    let tabs = q.by_role(AccessibilityRole::Tab);
    assert_eq!(tabs.len(), 4);
    assert_eq!(tabs[2].selected, Some(true));
    assert_eq!(tabs[0].description.as_deref(), Some("Name and email"));
    assert_eq!(tabs[3].set_size, Some(4));

    let mut linear = stepper(StepperMode::Linear, StepperOrientation::Vertical);
    let rect = std_layout(&mut linear, W)?;
    linear.next();
    let q = A11yQuery::of_widget(&linear, rect);
    q.assert_tree_valid()?;
    assert!(q.by_role(AccessibilityRole::TabList).is_empty());
    assert_eq!(q.by_role(AccessibilityRole::List).len(), 1);
    let items = q.by_role(AccessibilityRole::ListItem);
    assert_eq!(items.len(), 4);
    assert_eq!(items[1].current, Some(AccessibleCurrent::Step));
    assert!(items.iter().filter(|n| n.current.is_some()).count() == 1);
    assert_eq!(items[0].value.as_deref(), Some("Done"));
    assert_eq!(items[1].value.as_deref(), Some("Current"));
    assert!(items[3].is_disabled, "unreachable step is disabled");
    let owner = q.by_role(AccessibilityRole::List)[0].id;
    let active = q.active_descendant_of(owner).ok_or("descendant")?;
    assert_eq!(active.id, linear.item_ids()[1]);
    Ok(())
}

#[test]
fn check_morph_and_connector_spring_then_settle() -> Result<(), String> {
    let mut s = stepper(StepperMode::Linear, StepperOrientation::Horizontal);
    let rect = std_layout(&mut s, W)?;
    assert_idle(&mut s, rect)?;
    s.next();
    assert!(s.tick(FRAME));
    let (c, f) = (s.check_progress(0), s.connector_progress(0));
    assert!(c > 0.0 && c < 1.0, "check morphing: {c}");
    assert!(f > 0.0 && f < 1.0, "connector filling: {f}");
    // Mid-morph both the number and the check are drawn.
    let (_, text) = paint(&s, rect);
    assert!(text.iter().any(|t| t.icon_path.is_some()));
    settle(&mut s).ok_or("never settles")?;
    assert!((s.check_progress(0) - 1.0).abs() < 0.001);
    assert!((s.connector_progress(0) - 1.0).abs() < 0.001);
    assert_eq!(s.check_progress(1), 0.0);
    assert_idle(&mut s, rect)?;
    Ok(())
}

#[test]
fn reduced_motion_snaps_morph_and_connector() -> Result<(), String> {
    let mut s = stepper(StepperMode::Linear, StepperOrientation::Vertical);
    let rect = std_layout(&mut s, W)?;
    s.set_reduced_motion(true);
    s.next();
    assert_eq!(s.check_progress(0), 1.0);
    assert_eq!(s.connector_progress(0), 1.0);
    assert!(!s.tick(FRAME), "nothing to animate");
    assert_idle(&mut s, rect)?;
    Ok(())
}

#[test]
fn steps_indicator_is_not_interactive() -> Result<(), String> {
    let mut steps =
        Md3Steps::new("Progress", vec!["Shipping", "Processing", "Delivery"]).with_active(1);
    let rect = std_layout(&mut steps, W)?;
    assert!(!steps.is_focusable());
    assert_eq!(steps.state(0), StepState::Done);
    assert_eq!(
        steps.check_progress(0),
        1.0,
        "initial state is not animated"
    );
    assert_eq!(
        steps.handle_event(&key(RIGHT), rect),
        EventResponse::Ignored
    );
    assert!(steps.children().is_empty());
    let q = A11yQuery::of_widget(&steps, rect);
    q.assert_tree_valid()?;
    let items = q.by_role(AccessibilityRole::ListItem);
    assert_eq!(items.len(), 3);
    assert_eq!(items[1].current, Some(AccessibleCurrent::Step));
    assert!(items.iter().all(|n| !n.is_focusable));
    assert!(steps.next());
    assert_eq!(steps.active(), 2);
    assert_idle(&mut steps, rect)?;
    Ok(())
}

#[test]
fn matrix_stepper_is_valid_and_idle() -> Result<(), String> {
    for case in matrix() {
        for mode in [StepperMode::Linear, StepperMode::Free] {
            for orientation in [StepperOrientation::Horizontal, StepperOrientation::Vertical] {
                let mut s = stepper(mode, orientation);
                s.next();
                let what = format!("{mode:?} {orientation:?} {case:?}");
                let rect = layout(&mut s, W, case.metrics)?;
                let touch = case.metrics.components().touch_target;
                let headers = s.header_rects(rect);
                assert!(
                    headers.iter().all(|h| h.height >= touch - 0.01),
                    "{what}: touch target"
                );
                let title = case.metrics.type_style(TypeRole::LabelLarge).line_height;
                assert!(headers[0].height >= title, "{what}: title fits");
                assert!(
                    rect.height
                        >= headers[0].height
                            * if orientation == StepperOrientation::Vertical {
                                4.0
                            } else {
                                1.0
                            }
                            - 0.5,
                    "{what}"
                );
                let (_, text) = paint(&s, rect);
                assert!(text.len() >= 4, "{what}: titles and marks");
                A11yQuery::of_widget(&s, rect)
                    .assert_tree_valid()
                    .map_err(|e| format!("{what}: {e}"))?;
                assert_idle(&mut s, rect).map_err(|e| format!("{what}: {e}"))?;
            }
        }
        let mut steps = Md3Steps::new("P", vec!["A", "B", "C"]).with_active(1);
        let rect = layout(&mut steps, W, case.metrics)?;
        assert_idle(&mut steps, rect).map_err(|e| format!("steps {case:?}: {e}"))?;
    }
    Ok(())
}
