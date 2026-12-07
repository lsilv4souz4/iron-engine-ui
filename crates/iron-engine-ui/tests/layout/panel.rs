//! Panel, fieldset and expansion panel over the accordion expansion
//! engine: same animation and same clipping of collapsed content, with the
//! semantics of each component.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;

const CONTENT_H: f32 = 80.0;

fn block() -> FlexContainer {
    FlexContainer::new(FlexDivStyle::col().with_height(CssValue::Dp(CONTENT_H)))
}

fn run(root: &mut Box<dyn Widget>) -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    for _ in 0..600 {
        let active = root.tick(FRAME);
        frames.push(Frame::draw(root, 400.0, 600.0));
        if !active {
            return Ok(frames);
        }
    }
    Err("did not settle in 600 frames".into())
}

fn node<'a>(q: &'a A11yQuery, role: AccessibilityRole, label: &str) -> Option<&'a AccessibleNode> {
    q.by_role(role)
        .into_iter()
        .find(|n| n.label.as_deref() == Some(label))
}

/// Toggles through the keyboard host path (focus the header, Enter) and
/// runs the animation; returns the frames.
fn toggle(root: &mut Box<dyn Widget>, header: WidgetId) -> Result<Vec<Frame>, String> {
    let frame = Frame::draw(root, 400.0, 600.0);
    let mut manager = InteractionManager::new();
    manager.set_keyboard_focus(Some(header), root, &frame.boxes);
    if manager.focused_widget != Some(header) {
        return Err("the header did not receive focus".into());
    }
    manager.dispatch_keyboard_event(&key(ENTER), root, &frame.hits, &frame.boxes);
    run(root)
}

#[test]
fn expansion_panel_animates_like_the_accordion() -> Result<(), String> {
    let (count, sink) = counter();
    let mut root: Box<dyn Widget> = Box::new(
        Md3ExpansionPanel::new("Delivery", block())
            .with_supporting_text("Arrives tomorrow")
            .with_on_toggle(move |_| sink.set(sink.get() + 1)),
    );
    let frame = Frame::draw(&mut root, 400.0, 600.0);
    let p = root
        .downcast_ref::<Md3ExpansionPanel>()
        .ok_or("root is not Md3ExpansionPanel")?;
    let (id, header, body) = (p.id(), p.header_id(), p.body_id());
    assert!(!p.is_expanded(), "closed by default");
    assert!(!frame.boxes.contains_key(&body));
    let closed_h = frame.boxes[&id].height;
    assert!(
        (closed_h - 80.0).abs() < 0.01,
        "two-line header: {closed_h}"
    );
    // Elevated card surface.
    assert!(frame.instances.iter().any(|i| i.shadow_data != [0.0; 4]));

    let frames = toggle(&mut root, header)?;
    assert_eq!(count.get(), 1);
    assert!(frames.len() > 3, "animates");
    let expected = CONTENT_H + 24.0;
    let mid = frames[2].boxes[&id].height;
    assert!(
        mid > closed_h && mid < closed_h + expected,
        "intermediate {mid}"
    );
    let last = frames.last().ok_or("no frames")?;
    assert!((last.boxes[&body].height - expected).abs() < 0.01);
    assert!((last.boxes[&id].height - (closed_h + expected)).abs() < 0.01);
    assert!(!root.tick(FRAME));

    let q = A11yQuery::of_frame(root.as_ref(), last);
    q.assert_tree_valid()?;
    let group = q.tree.nodes.get(&id).ok_or("card group")?;
    assert_eq!(
        (group.role, group.label.as_deref()),
        (AccessibilityRole::Group, Some("Delivery"))
    );
    let button = node(&q, AccessibilityRole::Button, "Delivery").ok_or("button")?;
    assert_eq!(button.expanded, Some(true));
    assert_eq!(button.controls, vec![body]);
    assert_eq!(button.description.as_deref(), Some("Arrives tomorrow"));
    Ok(())
}

#[test]
fn panel_is_a_titled_group_with_actions_and_optional_toggle() -> Result<(), String> {
    let (clicks, sink) = counter();
    let mut root: Box<dyn Widget> = Box::new(
        Md3Panel::new("Summary", Md3Text::new("Three items")).with_action(
            Md3Button::new("Edit", ButtonVariant::Text)
                .with_on_click(move || sink.set(sink.get() + 1)),
        ),
    );
    let frame = Frame::draw(&mut root, 400.0, 600.0);
    let p = root
        .downcast_ref::<Md3Panel>()
        .ok_or("root is not Md3Panel")?;
    let (id, header, body) = (p.id(), p.header_id(), p.body_id());
    assert!(p.is_expanded(), "without a toggle it stays open");
    assert!(frame.boxes.contains_key(&body));
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    assert_eq!(
        node(&q, AccessibilityRole::Group, "Summary").map(|n| n.id),
        Some(id)
    );
    let title = node(&q, AccessibilityRole::Heading, "Summary").ok_or("title")?;
    assert_eq!(title.level, Some(3));
    assert!(q
        .by_role(AccessibilityRole::Button)
        .iter()
        .all(|n| n.expanded.is_none()));
    // The header is not a tab stop; the action is, and sits inside the header.
    assert!(!frame.hits.iter().any(|h| h.id == header && h.is_focusable));
    let action = frame
        .hits
        .iter()
        .find(|h| h.is_focusable)
        .ok_or("focusable action")?;
    let hb = frame.boxes[&header];
    assert!(hb.contains_point(action.rect.x + 1.0, action.rect.y + 1.0));
    let (x, y) = center(action.rect);
    let (target, rect) = (action.id, action.rect);
    for event in [
        DomEvent::pointer_down(x, y, 0),
        DomEvent::pointer_up(x, y, 0),
        DomEvent::click(x, y),
    ] {
        root.dispatch_event_to_target(target, &event, rect);
    }
    assert_eq!(clicks.get(), 1, "the action receives the click");
    assert!(root
        .downcast_ref::<Md3Panel>()
        .is_some_and(|p| p.is_expanded()));

    // With a toggle, the header collapses the body like an accordion item.
    let mut root: Box<dyn Widget> = Box::new(Md3Panel::new("Filters", block()).with_toggle(true));
    let header = root
        .downcast_ref::<Md3Panel>()
        .map(|p| p.header_id())
        .ok_or("panel")?;
    let frames = toggle(&mut root, header)?;
    let p = root.downcast_ref::<Md3Panel>().ok_or("panel")?;
    assert!(!p.is_expanded());
    let last = frames.last().ok_or("no frames")?;
    assert!(!last.boxes.contains_key(&p.body_id()));
    let q = A11yQuery::of_frame(root.as_ref(), last);
    assert_eq!(
        node(&q, AccessibilityRole::Button, "Filters").and_then(|n| n.expanded),
        Some(false)
    );
    Ok(())
}

#[test]
fn fieldset_is_a_group_named_by_its_legend() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3Fieldset::new("Address", Md3Text::new("A Street, 10")));
    let frame = Frame::draw(&mut root, 400.0, 600.0);
    let f = root
        .downcast_ref::<Md3Fieldset>()
        .ok_or("root is not Md3Fieldset")?;
    let (id, header) = (f.id(), f.header_id());
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let group = q.tree.nodes.get(&id).ok_or("fieldset node")?;
    assert_eq!(group.role, AccessibilityRole::Group);
    assert_eq!(group.label.as_deref(), Some("Address"));
    assert!(
        !q.tree.nodes.contains_key(&header),
        "the legend names the group"
    );
    // Outline below the legend (border only, transparent fill).
    assert!(frame
        .instances
        .iter()
        .any(|i| i.border_width() >= 1.0 && i.bg_color[3] == 0.0));

    // Optional toggle: the legend becomes a button that hides the content.
    let mut root: Box<dyn Widget> =
        Box::new(Md3Fieldset::new("Delivery", block()).with_toggle(true));
    let (header, body) = root
        .downcast_ref::<Md3Fieldset>()
        .map(|f| (f.header_id(), f.body_id()))
        .ok_or("fieldset")?;
    let frames = toggle(&mut root, header)?;
    let last = frames.last().ok_or("no frames")?;
    assert!(!last.boxes.contains_key(&body));
    let q = A11yQuery::of_frame(root.as_ref(), last);
    let button = node(&q, AccessibilityRole::Button, "Delivery").ok_or("button")?;
    assert_eq!(button.expanded, Some(false));
    assert!(
        !q.tree.nodes.contains_key(&body),
        "content is out of the semantics"
    );
    assert!(!root.tick(FRAME));
    Ok(())
}

#[test]
fn bound_signal_and_reduced_motion() -> Result<(), String> {
    let open = Signal::new(false);
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    let mut root: Box<dyn Widget> =
        Box::new(Md3ExpansionPanel::new("Signal", block()).with_expanded(open));
    Frame::draw_with(&mut root, 400.0, 600.0, &theme);
    open.set(true);
    root.tick(FRAME);
    let frame = Frame::draw_with(&mut root, 400.0, 600.0, &theme);
    let p = root.downcast_ref::<Md3ExpansionPanel>().ok_or("panel")?;
    assert!(p.is_expanded());
    assert!(!p.is_animating(), "reduced motion jumps");
    assert!((frame.boxes[&p.body_id()].height - (CONTENT_H + 24.0)).abs() < 0.01);
    Ok(())
}

#[test]
fn matrix_and_idle() -> Result<(), String> {
    for case in matrix() {
        for open in [false, true] {
            let what = format!("open={open} {case:?}");
            let mut widgets: Vec<Box<dyn Widget>> = vec![
                Box::new(
                    Md3Panel::new("P", block())
                        .with_toggle(true)
                        .with_expanded(open)
                        .with_action(Md3Button::new("A", ButtonVariant::Text)),
                ),
                Box::new(
                    Md3Fieldset::new("F", block())
                        .with_toggle(true)
                        .with_expanded(open),
                ),
                Box::new(
                    Md3ExpansionPanel::new("E", block())
                        .with_supporting_text("S")
                        .with_expanded(open),
                ),
                Box::new(Md3Fieldset::new("Fixed", block()).with_disabled(true)),
            ];
            for w in &mut widgets {
                let r = layout(w.as_mut(), 400.0, case.metrics)?;
                let min = 40.0 + case.density.vertical_adjustment();
                assert!(r.height >= min - 0.01, "{what}: {}", r.height);
                A11yQuery::of_widget(w.as_ref(), r)
                    .assert_tree_valid()
                    .map_err(|e| format!("{what}: {e}"))?;
                assert_idle(w.as_mut(), r).map_err(|e| format!("{what}: {e}"))?;
            }
        }
    }
    Ok(())
}
