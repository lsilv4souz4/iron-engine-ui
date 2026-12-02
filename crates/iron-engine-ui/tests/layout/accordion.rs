//! Accordion and disclosure (`Md3Accordion`, `Md3Disclosure`): animated height
//! that settles on the measured height, collapsed content out of layout and of
//! the semantics, APG keyboard between headers, exclusive mode, matrix and rest.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;

const CONTENT_H: f32 = 120.0;
/// Bottom padding of an accordion body (top 0, bottom 16).
const BODY_PAD: f32 = 16.0;

fn block(height: f32) -> FlexContainer {
    FlexContainer::new(FlexDivStyle::col().with_height(CssValue::Dp(height)))
}

fn button<'a>(
    q: &'a A11yQuery,
    label: &str,
) -> Option<&'a iron_engine_ui::core::accessibility::AccessibleNode> {
    q.by_role(AccessibilityRole::Button)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(label))
}

fn faq() -> Md3Accordion {
    Md3Accordion::new(vec![
        AccordionItem::new("Shipping", block(CONTENT_H)),
        AccordionItem::new("Returns", Md3Text::new("Within 30 days"))
            .with_supporting_text("Return policy"),
        AccordionItem::new("Blocked", block(40.0)).with_disabled(true),
        AccordionItem::new("Payment", block(60.0)).with_leading_icon("payments"),
    ])
}

fn acc(root: &dyn Widget) -> Result<&Md3Accordion, String> {
    root.downcast_ref::<Md3Accordion>()
        .ok_or_else(|| "root is not Md3Accordion".to_string())
}

fn acc_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3Accordion, String> {
    root.downcast_mut::<Md3Accordion>()
        .ok_or_else(|| "root is not Md3Accordion".to_string())
}

/// Ticks and draws a full frame until the tree rests; returns each frame.
fn run(root: &mut Box<dyn Widget>) -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    for _ in 0..600 {
        let active = root.tick(FRAME);
        frames.push(Frame::draw(root, 400.0, 900.0));
        if !active {
            return Ok(frames);
        }
    }
    Err("did not settle in 600 frames".into())
}

fn enter(root: &mut Box<dyn Widget>, frame: &Frame, header: WidgetId) -> EventResponse {
    let rect = frame.boxes.get(&header).copied().unwrap_or_default();
    root.dispatch_event_to_target(header, &key(ENTER), rect)
}

#[test]
fn opening_animates_and_settles_on_the_measured_height() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(faq());
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let (header, body) = (
        acc(root.as_ref())?.header_ids()[0],
        acc(root.as_ref())?.body_ids()[0],
    );
    let header_h = frame.boxes[&header].height;
    assert!(
        (header_h - 56.0).abs() < 0.01,
        "single-line header: {header_h}"
    );
    assert!(
        !frame.boxes.contains_key(&body),
        "closed body is out of the layout"
    );

    assert_eq!(enter(&mut root, &frame, header), EventResponse::Consumed);
    assert!(acc(root.as_ref())?.is_expanded(0));
    let frames = run(&mut root)?;
    assert!(
        frames.len() > 3,
        "the opening animates ({} frames)",
        frames.len()
    );
    let expected = CONTENT_H + BODY_PAD;
    // Section height (header + body) grows between the two ends.
    let section_h = |f: &Frame| {
        let top = f.boxes[&header].y;
        let next = f.boxes[&acc(root.as_ref())
            .map(|a| a.header_ids()[1])
            .unwrap_or(header)]
            .y;
        next - top
    };
    let middle = section_h(&frames[2]);
    assert!(
        middle > header_h && middle < header_h + expected,
        "intermediate height {middle}"
    );
    let last = frames.last().ok_or("no frames")?;
    assert!((last.boxes[&body].height - expected).abs() < 0.01);
    assert!((section_h(last) - (header_h + expected)).abs() < 0.01);
    let a = acc(root.as_ref())?;
    assert!((a.content_height(0) - expected).abs() < 0.01);
    assert!(!a.is_animating());
    assert!(!root.tick(FRAME), "tick is false after opening");

    // Closing animates back and removes the body.
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    enter(&mut root, &frame, header);
    let frames = run(&mut root)?;
    let last = frames.last().ok_or("no frames")?;
    assert!(!last.boxes.contains_key(&body));
    assert!(!root.tick(FRAME));
    Ok(())
}

#[test]
fn reduced_motion_snaps() -> Result<(), String> {
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    let mut root: Box<dyn Widget> = Box::new(faq());
    let frame = Frame::draw_with(&mut root, 400.0, 900.0, &theme);
    let header = acc(root.as_ref())?.header_ids()[0];
    enter(&mut root, &frame, header);
    assert!(
        !acc(root.as_ref())?.is_animating(),
        "jumps without a spring"
    );
    let frame = Frame::draw_with(&mut root, 400.0, 900.0, &theme);
    let body = acc(root.as_ref())?.body_ids()[0];
    assert!((frame.boxes[&body].height - (CONTENT_H + BODY_PAD)).abs() < 0.01);
    assert!(
        !root.tick(FRAME) || !root.tick(FRAME),
        "rests within 2 frames"
    );
    Ok(())
}

#[test]
fn collapsed_content_is_absent_from_the_accessibility_tree() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3Accordion::new(vec![
            AccordionItem::new("Shipping", Md3Text::new("Delivery time")),
            AccordionItem::new("Returns", Md3Text::new("Thirty days")),
        ])
        .with_expanded(vec![false, true]),
    );
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let a = acc(root.as_ref())?;
    let buttons = q.by_role(AccessibilityRole::Button);
    assert_eq!(buttons.len(), 2);
    let first = button(&q, "Shipping").ok_or("Shipping header")?;
    assert_eq!(first.role, AccessibilityRole::Button);
    assert_eq!(first.expanded, Some(false));
    assert_eq!(first.controls, vec![a.body_ids()[0]]);
    assert!(
        !q.tree
            .nodes
            .values()
            .any(|n| n.label.as_deref() == Some("Delivery time")
                || n.value.as_deref() == Some("Delivery time")),
        "collapsed content does not appear"
    );
    assert!(!q.tree.nodes.contains_key(&a.body_ids()[0]));
    // The open section exposes its body as a group named by the title.
    let second = button(&q, "Returns").ok_or("Returns header")?;
    assert_eq!(second.expanded, Some(true));
    let body = q.tree.nodes.get(&a.body_ids()[1]).ok_or("open body")?;
    assert_eq!(body.role, AccessibilityRole::Group);
    assert_eq!(body.label.as_deref(), Some("Returns"));
    assert!(q
        .tree
        .nodes
        .values()
        .any(|n| n.label.as_deref() == Some("Thirty days")
            || n.value.as_deref() == Some("Thirty days")));
    Ok(())
}

#[test]
fn apg_keys_move_focus_between_headers_and_toggle() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(faq());
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let ids = acc(root.as_ref())?.header_ids().to_vec();
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(ids[0]), &mut root, &frame.boxes);
    let mut press = |root: &mut Box<dyn Widget>, code: u32| {
        manager.dispatch_keyboard_event(&key(code), root, &frame.hits, &frame.boxes);
        manager.focused_widget
    };
    assert_eq!(press(&mut root, DOWN), Some(ids[1]));
    // The disabled header (2) is skipped.
    assert_eq!(press(&mut root, DOWN), Some(ids[3]));
    // Down wraps to the first.
    assert_eq!(press(&mut root, DOWN), Some(ids[0]));
    assert_eq!(press(&mut root, UP), Some(ids[3]));
    assert_eq!(press(&mut root, HOME), Some(ids[0]));
    assert_eq!(press(&mut root, END), Some(ids[3]));
    // Enter and Space toggle the focused header.
    press(&mut root, ENTER);
    assert!(acc(root.as_ref())?.is_expanded(3));
    press(&mut root, SPACE);
    assert!(!acc(root.as_ref())?.is_expanded(3));
    // The focused header is the focused node.
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    assert_eq!(q.focused().map(|n| n.id), Some(ids[3]));
    // Disabled header: not focusable, does not toggle.
    assert!(!frame.hits.iter().any(|h| h.id == ids[2] && h.is_focusable));
    Ok(())
}

#[test]
fn several_open_by_default_and_exclusive_mode() -> Result<(), String> {
    // P-37: independent sections by default.
    let mut root: Box<dyn Widget> = Box::new(faq());
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let ids = acc(root.as_ref())?.header_ids().to_vec();
    enter(&mut root, &frame, ids[0]);
    enter(&mut root, &frame, ids[1]);
    assert_eq!(
        acc(root.as_ref())?.expanded(),
        vec![true, true, false, false]
    );

    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let mut root: Box<dyn Widget> = Box::new(
        faq()
            .with_expanded(vec![true, true, false, false])
            .with_exclusive(true)
            .with_on_toggle(move |i, open| sink.borrow_mut().push((i, open))),
    );
    assert_eq!(
        acc(root.as_ref())?.expanded(),
        vec![true, false, false, false]
    );
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let ids = acc(root.as_ref())?.header_ids().to_vec();
    enter(&mut root, &frame, ids[3]);
    assert_eq!(
        acc(root.as_ref())?.expanded(),
        vec![false, false, false, true]
    );
    assert_eq!(*log.borrow(), vec![(3, true), (0, false)]);
    // A disabled section never toggles.
    enter(&mut root, &frame, ids[2]);
    assert_eq!(
        acc(root.as_ref())?.expanded(),
        vec![false, false, false, true]
    );
    // Programmatic changes keep exclusivity and do not call back.
    acc_mut(&mut root)?.set_expanded(1, true);
    assert_eq!(
        acc(root.as_ref())?.expanded(),
        vec![false, true, false, false]
    );
    assert_eq!(log.borrow().len(), 2);
    run(&mut root)?;
    assert!(!root.tick(FRAME));
    Ok(())
}

#[test]
fn signal_binding_is_two_way() -> Result<(), String> {
    let signal = Signal::new(vec![false, false, false, false]);
    let mut root: Box<dyn Widget> = Box::new(faq().with_expanded(signal));
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let ids = acc(root.as_ref())?.header_ids().to_vec();
    enter(&mut root, &frame, ids[1]);
    assert_eq!(signal.get(), vec![false, true, false, false]);
    signal.set(vec![true, false, false, false]);
    run(&mut root)?;
    assert_eq!(
        acc(root.as_ref())?.expanded(),
        vec![true, false, false, false]
    );
    Ok(())
}

#[test]
fn chevron_turns_by_spring() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(faq());
    let frame = Frame::draw(&mut root, 400.0, 900.0);
    let header = acc(root.as_ref())?.header_ids()[0];
    let chevron = |f: &Frame| {
        f.text
            .iter()
            .find(|t| t.owned_icon_path.is_some())
            .and_then(|t| t.owned_icon_path.as_ref().map(|p| p.to_string()))
            .unwrap_or_default()
    };
    let closed = chevron(&frame);
    enter(&mut root, &frame, header);
    let frames = run(&mut root)?;
    let paths: Vec<String> = frames.iter().map(chevron).collect();
    let open = paths.last().cloned().unwrap_or_default();
    assert_ne!(closed, open, "the chevron rotates");
    let distinct: std::collections::HashSet<_> = paths.iter().collect();
    assert!(
        distinct.len() > 3,
        "morphs over several frames, does not switch at once"
    );
    Ok(())
}

#[test]
fn disclosure_toggles_with_apg_button_semantics() -> Result<(), String> {
    let (count, sink) = counter();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Disclosure::new("Details", Md3Text::new("More information"))
            .with_on_toggle(move |_| sink.set(sink.get() + 1)),
    );
    let frame = Frame::draw(&mut root, 400.0, 600.0);
    let d = root
        .downcast_ref::<Md3Disclosure>()
        .ok_or("root is not Md3Disclosure")?;
    let (header, body) = (d.header_id(), d.body_id());
    assert!(!d.is_expanded());
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    let node = button(&q, "Details").ok_or("button")?;
    assert_eq!(node.role, AccessibilityRole::Button);
    assert_eq!(node.expanded, Some(false));
    assert_eq!(node.controls, vec![body]);
    let rect = frame.boxes[&header];
    let (x, y) = center(rect);
    root.dispatch_event_to_target(header, &DomEvent::click(x, y), rect);
    assert_eq!(count.get(), 1);
    let frames = run(&mut root)?;
    let last = frames.last().ok_or("no frames")?;
    assert!(last.boxes.contains_key(&body));
    let q = A11yQuery::of_frame(root.as_ref(), last);
    assert_eq!(button(&q, "Details").and_then(|n| n.expanded), Some(true));
    q.assert_tree_valid()?;
    // Arrow keys are not part of a lone disclosure.
    assert_eq!(
        root.dispatch_event_to_target(header, &key(DOWN), rect),
        EventResponse::Ignored
    );
    Ok(())
}

#[test]
fn matrix_and_idle() -> Result<(), String> {
    for case in matrix() {
        for open in [false, true] {
            let what = format!("open={open} {case:?}");
            let mut a = faq().with_expanded(vec![open, open, false, open]);
            let r = layout(&mut a, 400.0, case.metrics)?;
            let min = 56.0 + case.density.vertical_adjustment();
            assert!(r.height >= 4.0 * min - 0.01, "{what}: {}", r.height);
            A11yQuery::of_widget(&a, r)
                .assert_tree_valid()
                .map_err(|e| format!("{what}: {e}"))?;
            assert_idle(&mut a, r).map_err(|e| format!("{what}: {e}"))?;
            let mut d = Md3Disclosure::new("D", block(30.0)).with_expanded(open);
            let r = layout(&mut d, 400.0, case.metrics)?;
            assert_idle(&mut d, r).map_err(|e| format!("{what}: {e}"))?;
        }
    }
    Ok(())
}

/// New gallery: hovering a header fades the state layer in with a bounded
/// number of frames that each paint something new; the fade is repainted
/// while it runs (the header marks itself dirty) and no frame repeats the
/// previous one once the 8-bit alpha reached the target's.
#[test]
fn header_hover_fades_in_without_repeating_frames() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(faq());
    let frames = run(&mut root)?;
    let first = frames.last().ok_or("no frame")?;
    let header = acc(root.as_ref())?.header_ids()[0];
    let rect = first.boxes.get(&header).copied().ok_or("no box")?;
    let (x, y) = center(rect);
    root.dispatch_event_to_target(header, &DomEvent::pointer_move(x, y), rect);
    let frames = run(&mut root)?;
    assert!(
        (2..=12).contains(&frames.len()),
        "fade frames: {}",
        frames.len()
    );
    let mut previous: Option<Vec<GpuPrimitiveInstance>> = None;
    for frame in &frames {
        if let Some(p) = &previous {
            assert_ne!(p, &frame.instances, "a frame repeated the previous one");
        }
        previous = Some(frame.instances.clone());
    }
    assert!(!root.tick(FRAME), "the header rests after the fade");
    // The pointer moving inside the header changes nothing.
    assert_eq!(
        root.dispatch_event_to_target(header, &DomEvent::pointer_move(x + 4.0, y), rect),
        EventResponse::Ignored
    );
    Ok(())
}
