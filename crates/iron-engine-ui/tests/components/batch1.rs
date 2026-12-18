//! Icon button, toggle button, radio, slider, segmented
//! button, tabs and snackbar. Each component is verified for layout/touch
//! target, state change by pointer and keyboard, disabled ignoring
//! input, callbacks firing once, accessibility node and rest.

#[cfg(feature = "native-accessibility")]
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::native_accessibility::AccessKitExt;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{
    AccessibilityRole, AccessibilityTree, AccessibleLive, AccessibleRange, AccessibleToggled,
};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::MIN_TOUCH_TARGET_DP;
use md3_icons::Md3IconPaths;

use crate::support;
use support::*;

// ---------------------------------------------------------------- icon button

#[test]
fn icon_button_sizes_widths_and_minimum_touch_target() -> Result<(), String> {
    let expected = [
        (IconButtonSize::ExtraSmall, 32.0_f32, [28.0_f32, 32.0, 40.0]),
        (IconButtonSize::Small, 40.0, [32.0, 40.0, 52.0]),
        (IconButtonSize::Medium, 56.0, [48.0, 56.0, 72.0]),
        (IconButtonSize::Large, 96.0, [64.0, 96.0, 128.0]),
        (IconButtonSize::ExtraLarge, 136.0, [104.0, 136.0, 184.0]),
    ];
    for (size, height, widths) in expected {
        for (width, container_w) in [
            IconButtonWidth::Narrow,
            IconButtonWidth::Default,
            IconButtonWidth::Wide,
        ]
        .into_iter()
        .zip(widths)
        {
            let mut b = Md3IconButton::new(Md3IconPaths::FAVORITE, "Favorite")
                .with_size(size)
                .with_width(width);
            let rect = std_layout(&mut b, 800.0)?;
            assert_eq!(rect.width, container_w.max(MIN_TOUCH_TARGET_DP));
            assert_eq!(rect.height, height.max(MIN_TOUCH_TARGET_DP));
            let c = b.container_rect(rect);
            assert_eq!((c.width, c.height), (container_w, height));
            assert!((c.x - rect.x) * 2.0 - (rect.width - container_w) < 0.01);
        }
    }
    Ok(())
}

#[test]
fn icon_button_toggles_by_pointer_and_keyboard_with_one_callback_each() -> Result<(), String> {
    let (clicks, c) = counter();
    let states = Rc::new(RefCell::new(Vec::new()));
    let s = states.clone();
    let mut b = Md3IconButton::new(Md3IconPaths::FAVORITE_BORDER, "Favorite")
        .with_variant(IconButtonVariant::Filled)
        .toggleable(Some(Md3IconPaths::FAVORITE))
        .with_on_click(move || c.set(c.get() + 1))
        .with_on_change(move |v| s.borrow_mut().push(v));
    let rect = std_layout(&mut b, 400.0)?;
    let (x, y) = center(rect);
    assert_eq!(click(&mut b, rect, x, y), EventResponse::Consumed);
    assert!(b.is_selected());
    assert_eq!(clicks.get(), 1);
    let (_, text) = paint(&b, rect);
    assert!(text
        .iter()
        .any(|t| t.icon_path == Some(Md3IconPaths::FAVORITE)));
    assert_eq!(b.handle_event(&key(ENTER), rect), EventResponse::Consumed);
    assert_eq!(b.handle_event(&key(SPACE), rect), EventResponse::Consumed);
    assert_eq!(*states.borrow(), vec![true, false, true]);
    assert_eq!(clicks.get(), 3);
    // A click outside the allocation does nothing.
    assert_eq!(
        b.handle_event(&DomEvent::click(rect.x - 5.0, y), rect),
        EventResponse::Ignored
    );
    assert_eq!(clicks.get(), 3);
    let node = b.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Button);
    assert_eq!(node.label.as_deref(), Some("Favorite"));
    assert_eq!(node.toggled, Some(AccessibleToggled::True));
    assert!(node.is_focusable);
    Ok(())
}

#[test]
fn icon_button_shape_morphs_round_to_square_and_settles() -> Result<(), String> {
    let mut b = Md3IconButton::new(Md3IconPaths::ADD, "Add")
        .with_variant(IconButtonVariant::Tonal)
        .with_size(IconButtonSize::Medium)
        .with_expressive_selection(true)
        .toggleable(None);
    let rect = std_layout(&mut b, 400.0)?;
    assert_eq!(
        b.corner_radii(&md3_design::ThemeManager::default())
            .top_left,
        28.0
    );
    b.handle_event(&key(ENTER), rect);
    assert!(b.tick(FRAME), "the morph must animate");
    let mid = b
        .corner_radii(&md3_design::ThemeManager::default())
        .top_left;
    assert!(mid < 28.0 && mid > 0.0);
    assert!(settle(&mut b).is_some(), "icon button never settles");
    assert!(
        (b.corner_radii(&md3_design::ThemeManager::default())
            .top_left
            - 16.0)
            .abs()
            < 0.05
    );
    // Hover/press state layers also return to idle.
    let (x, y) = center(rect);
    b.handle_event(&DomEvent::pointer_move(x, y), rect);
    b.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    assert!(b.is_pressed());
    assert!(b.tick(FRAME));
    b.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
    assert!(settle(&mut b).is_some());
    assert!(!b.tick(FRAME));
    Ok(())
}

#[test]
fn disabled_icon_button_ignores_input_and_is_not_focusable() -> Result<(), String> {
    let (clicks, c) = counter();
    let mut b = Md3IconButton::new(Md3IconPaths::DELETE, "Delete")
        .with_variant(IconButtonVariant::Outlined)
        .with_disabled(true)
        .with_on_click(move || c.set(c.get() + 1));
    let rect = std_layout(&mut b, 400.0)?;
    let (x, y) = center(rect);
    assert_eq!(click(&mut b, rect, x, y), EventResponse::Ignored);
    assert_eq!(b.handle_event(&key(ENTER), rect), EventResponse::Ignored);
    assert_eq!(clicks.get(), 0);
    assert!(!b.is_focusable());
    let node = b.accessibility_node(rect).ok_or("node")?;
    assert!(node.is_disabled && !node.is_focusable);
    assert!(!b.tick(FRAME));
    Ok(())
}

// -------------------------------------------------------------- toggle button

#[test]
fn toggle_button_morphs_on_selection_and_reports_state() -> Result<(), String> {
    let states = Rc::new(RefCell::new(Vec::new()));
    let s = states.clone();
    let mut b = Md3ToggleButton::new("Bold", ToggleButtonVariant::Outlined)
        .with_expressive_selection(true)
        .with_on_change(move |v| s.borrow_mut().push(v));
    let rect = std_layout(&mut b, 400.0)?;
    assert_eq!(rect.height, MIN_TOUCH_TARGET_DP);
    assert!(rect.width >= MIN_TOUCH_TARGET_DP);
    let container = b.container_rect(rect);
    assert_eq!(container.height, 40.0);
    assert_eq!(
        b.corner_radii_for(&md3_design::shape::ShapeTokens::default(), container.height)
            .top_left,
        20.0
    );
    let (x, y) = center(rect);
    click(&mut b, rect, x, y);
    assert!(b.is_selected());
    assert!(settle(&mut b).is_some(), "toggle button never settles");
    assert!(
        (b.corner_radii_for(&md3_design::shape::ShapeTokens::default(), container.height)
            .top_left
            - 12.0)
            .abs()
            < 0.05
    );
    b.handle_event(&key(SPACE), rect);
    assert!(!b.is_selected());
    assert_eq!(*states.borrow(), vec![true, false]);
    let node = b.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Button);
    assert_eq!(node.label.as_deref(), Some("Bold"));
    assert_eq!(node.toggled, Some(AccessibleToggled::False));
    // Programmatic changes are silent.
    b.set_selected(true);
    assert_eq!(states.borrow().len(), 2);
    assert!(settle(&mut b).is_some());
    Ok(())
}

#[test]
fn disabled_toggle_button_ignores_input() -> Result<(), String> {
    let (calls, c) = counter();
    let mut b = Md3ToggleButton::new("Italic", ToggleButtonVariant::Filled)
        .with_disabled(true)
        .with_on_change(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut b, 400.0)?;
    let (x, y) = center(rect);
    click(&mut b, rect, x, y);
    b.handle_event(&key(ENTER), rect);
    assert_eq!(calls.get(), 0);
    assert!(!b.is_selected() && !b.is_focusable());
    assert!(!b.tick(FRAME));
    Ok(())
}

// ---------------------------------------------------------------------- radio

#[test]
fn radio_buttons_in_a_group_keep_a_single_selection() -> Result<(), String> {
    let group = RadioGroupController::new(Some(0));
    let (selects, c) = counter();
    let mut a = Md3RadioButton::new("Light").in_group(&group, 0);
    let mut b = Md3RadioButton::new("Dark")
        .in_group(&group, 1)
        .with_on_select(move || c.set(c.get() + 1));
    let ra = std_layout(&mut a, 400.0)?;
    let rb = std_layout(&mut b, 400.0)?;
    assert_eq!(rb.height, MIN_TOUCH_TARGET_DP);
    assert!(rb.width > MIN_TOUCH_TARGET_DP);
    assert!(a.is_selected() && !b.is_selected());
    let (x, y) = center(rb);
    click(&mut b, rb, x, y);
    assert_eq!(group.selected(), Some(1));
    assert!(!a.is_selected() && b.is_selected());
    click(&mut b, rb, x, y);
    b.handle_event(&key(SPACE), rb);
    assert_eq!(selects.get(), 1, "reselecting must not fire again");
    let node = b.accessibility_node(rb).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::RadioButton);
    // The state is the typed one, as the checkbox's; no English
    // "checked"/"unchecked" text for the screen reader to read in any locale.
    assert_eq!(node.toggled, Some(AccessibleToggled::True));
    assert_eq!(node.value, None);
    assert_eq!(node.selected, Some(true));
    let node = a.accessibility_node(ra).ok_or("node")?;
    assert_eq!(node.toggled, Some(AccessibleToggled::False));
    assert_eq!(node.value, None);
    assert!(settle(&mut a).is_some() && settle(&mut b).is_some());
    Ok(())
}

#[test]
fn radio_group_arrow_keys_move_and_select_with_one_callback_each() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let ch = changes.clone();
    let controller = RadioGroupController::new(Some(0));
    let mut g = Md3RadioGroup::new("Theme", ["System", "Light", "Dark"], controller.clone())
        .with_on_change(move |i| ch.borrow_mut().push(i));
    let rect = std_layout(&mut g, 400.0)?;
    assert_eq!(rect.height, 3.0 * MIN_TOUCH_TARGET_DP);
    g.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    g.handle_event(&key(DOWN), rect);
    g.handle_event(&key(RIGHT), rect);
    g.handle_event(&key(DOWN), rect); // wraps to the first
    g.handle_event(&key(UP), rect); // wraps to the last
    g.handle_event(&key(HOME), rect);
    g.handle_event(&key(END), rect);
    assert_eq!(*changes.borrow(), vec![1, 2, 0, 2, 0, 2]);
    assert_eq!(controller.selected(), Some(2));
    let (x, y) = center(g.option_rect(rect, 1));
    click(&mut g, rect, x, y);
    assert_eq!(g.selected(), Some(1));
    g.handle_event(&key(SPACE), rect);
    assert_eq!(changes.borrow().len(), 7);
    let tree_root: Box<dyn Widget> = Box::new(g);
    let mut boxes = HashMap::new();
    boxes.insert(tree_root.id(), rect);
    let tree = AccessibilityTree::build_from_tree(tree_root.as_ref(), &boxes);
    let options: Vec<_> = tree
        .nodes
        .values()
        .filter(|n| n.role == AccessibilityRole::RadioButton)
        .collect();
    assert_eq!(options.len(), 3);
    assert_eq!(
        options.iter().filter(|n| n.selected == Some(true)).count(),
        1
    );
    let owner = tree.nodes.get(&tree_root.id()).ok_or("owner")?;
    assert_eq!(owner.role, AccessibilityRole::RadioGroup);
    assert_eq!(owner.label.as_deref(), Some("Theme"));
    assert!(owner.active_descendant.is_some());
    Ok(())
}

#[test]
fn disabled_radio_group_ignores_keys_and_settles() -> Result<(), String> {
    let (calls, c) = counter();
    let controller = RadioGroupController::new(Some(0));
    let mut g = Md3RadioGroup::new("Size", ["P", "M"], controller.clone())
        .with_disabled(true)
        .with_on_change(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut g, 400.0)?;
    g.handle_event(&key(DOWN), rect);
    let (x, y) = center(g.option_rect(rect, 1));
    click(&mut g, rect, x, y);
    assert_eq!(calls.get(), 0);
    assert_eq!(controller.selected(), Some(0));
    assert!(!g.is_focusable());
    // A programmatic change animates the dot and then settles.
    controller.select(Some(1));
    assert!(g.tick(FRAME));
    assert!(settle(&mut g).is_some());
    Ok(())
}

// --------------------------------------------------------------------- slider

#[test]
fn slider_keyboard_moves_by_step_page_and_ends() -> Result<(), String> {
    let values = Rc::new(RefCell::new(Vec::new()));
    let v = values.clone();
    let mut s =
        Md3Slider::new("Volume", 0.0, 100.0, 50.0).with_on_change(move |x| v.borrow_mut().push(x));
    let rect = std_layout(&mut s, 400.0)?;
    assert_eq!(rect.width, 400.0);
    assert_eq!(rect.height, MIN_TOUCH_TARGET_DP);
    for code in [RIGHT, UP, LEFT, DOWN, PAGE_UP, PAGE_DOWN, HOME, END, END] {
        assert_eq!(s.handle_event(&key(code), rect), EventResponse::Consumed);
    }
    let got: Vec<i32> = values.borrow().iter().map(|x| x.round() as i32).collect();
    assert_eq!(
        got,
        vec![51, 52, 51, 50, 60, 50, 0, 100],
        "End twice fires once"
    );
    let node = s.accessibility_node(rect).ok_or("node")?;
    assert_eq!(node.role, AccessibilityRole::Slider);
    assert_eq!(node.label.as_deref(), Some("Volume"));
    assert_eq!(node.value.as_deref(), Some("100"));
    assert_eq!(node.range, Some(AccessibleRange::new(100.0, 0.0, 100.0)));
    // The native Decrement action computes one step and arrives as a set-value.
    let down = node.range.ok_or("range")?.stepped(-1.0);
    assert_eq!(down, 99.0);
    assert!(!s.tick(FRAME), "a slider has no idle animation");
    Ok(())
}

#[test]
fn discrete_slider_snaps_and_draws_tick_marks() -> Result<(), String> {
    let mut s = Md3Slider::new("Steps", 0.0, 100.0, 33.0).with_steps(4);
    assert_eq!(s.value(), 40.0);
    let rect = std_layout(&mut s, 400.0)?;
    s.handle_event(&key(RIGHT), rect);
    assert_eq!(s.value(), 60.0);
    s.set_value(1000.0);
    assert_eq!(s.value(), 100.0, "range clamp");
    s.set_value(f32::NAN);
    assert_eq!(s.value(), 100.0);
    s.set_value(40.0);
    let (prims, _) = paint(&s, rect);
    let dots = prims
        .iter()
        .filter(|p| p.bounds[2] == 4.0 && p.bounds[3] == 4.0)
        .count();
    // 6 stops minus the one hidden under the handle.
    assert_eq!(dots, 5);
    let handle = prims
        .iter()
        .find(|p| p.bounds[3] == 44.0)
        .ok_or("handle bar")?;
    assert_eq!(handle.bounds[2], 4.0, "expressive handle is a 4 dp bar");
    Ok(())
}

#[test]
fn slider_drag_uses_pointer_capture_and_shows_the_value_label() -> Result<(), String> {
    let values = Rc::new(RefCell::new(Vec::new()));
    let v = values.clone();
    let slider = Md3Slider::new("Brightness", 0.0, 100.0, 0.0)
        .with_on_change(move |x| v.borrow_mut().push(x));
    let id = slider.id;
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(slider)
            .with_child(Md3Text::new("abaixo")),
    );
    let f = Frame::draw(&mut root, 400.0, 300.0);
    let rect = *f.boxes.get(&id).ok_or("slider box")?;
    let mut im = InteractionManager::new();
    let y = rect.y + rect.height * 0.5;
    let start = LogicalPoint::new(rect.x + 8.0 + (rect.width - 16.0) * 0.25, y);
    im.on_pointer_down(start, 0, &f.hits, &mut root, &f.boxes);
    assert_eq!(root.active_capture_widget(), Some(id));
    let first = values.borrow().last().copied().ok_or("no value on press")?;
    assert!((first - 25.0).abs() < 0.6, "press sets value: {first}");
    // The label is painted while dragging.
    let f2 = Frame::draw(&mut root, 400.0, 300.0);
    assert!(f2.overlay_text.iter().any(|t| t.text == "25"));
    // Moving far outside keeps routing to the captured slider and clamps.
    im.on_cursor_moved(
        LogicalPoint::new(5000.0, 250.0),
        &f.hits,
        &mut root,
        &f.boxes,
    );
    assert_eq!(values.borrow().last().copied(), Some(100.0));
    im.on_pointer_up(
        LogicalPoint::new(5000.0, 250.0),
        0,
        &f.hits,
        &mut root,
        &f.boxes,
    );
    assert_eq!(root.active_capture_widget(), None);
    let f3 = Frame::draw(&mut root, 400.0, 300.0);
    assert!(f3.overlay_text.is_empty(), "label hides after the drag");
    assert_eq!(values.borrow().len(), 2);
    assert!(!root.tick(FRAME));
    Ok(())
}

#[test]
fn disabled_slider_ignores_pointer_and_keys() -> Result<(), String> {
    let (calls, c) = counter();
    let mut s = Md3Slider::new("Locked", 0.0, 1.0, 0.5)
        .with_disabled(true)
        .with_on_change(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut s, 300.0)?;
    s.handle_event(
        &DomEvent::pointer_down(rect.x + 10.0, rect.y + 20.0, 0),
        rect,
    );
    s.handle_event(&key(END), rect);
    assert_eq!(calls.get(), 0);
    assert_eq!(s.value(), 0.5);
    assert!(!s.is_dragging() && !s.is_focusable());
    assert_eq!(s.active_capture_widget(), None);
    Ok(())
}

// ---------------------------------------------------------- segmented button

fn segments(labels: &[&str]) -> Vec<SegmentedButtonSegment> {
    labels
        .iter()
        .map(|l| SegmentedButtonSegment::new(*l))
        .collect()
}

#[test]
fn segmented_button_requires_two_to_five_segments() {
    for n in [0, 1, 6] {
        let labels: Vec<String> = (0..n).map(|i| format!("S{i}")).collect();
        let segs = labels.iter().map(SegmentedButtonSegment::new).collect();
        let err = Md3SegmentedButton::new("x", segs, SegmentedButtonMode::Single).err();
        // A named error that says how many segments were given.
        assert_eq!(err, Some(SegmentedButtonError { segments: n }));
        let err: Box<dyn std::error::Error> = Box::new(SegmentedButtonError { segments: n });
        assert!(err.to_string().contains("2 to 5 segments"));
    }
    for n in 2..=5 {
        let labels: Vec<String> = (0..n).map(|i| format!("S{i}")).collect();
        let segs = labels.iter().map(SegmentedButtonSegment::new).collect();
        assert!(Md3SegmentedButton::new("x", segs, SegmentedButtonMode::Multi).is_ok());
    }
}

#[test]
fn single_select_segmented_button_selects_once_with_check_and_connected_shape() -> Result<(), String>
{
    let changes = Rc::new(RefCell::new(Vec::new()));
    let ch = changes.clone();
    let mut b = Md3SegmentedButton::new(
        "Period",
        segments(&["Day", "Week", "Month"]),
        SegmentedButtonMode::Single,
    )
    .map_err(|e| e.to_string())?
    .with_selected_indices(vec![0])
    .with_on_change(move |s| ch.borrow_mut().push(s.to_vec()));
    let rect = std_layout(&mut b, 800.0)?;
    assert_eq!(rect.height, MIN_TOUCH_TARGET_DP);
    let widths: Vec<f32> = (0..3).map(|i| b.segment_rect(rect, i).width).collect();
    assert!(widths.iter().all(|w| (w - widths[0]).abs() < 0.01));
    let (x, y) = center(b.segment_rect(rect, 2));
    click(&mut b, rect, x, y);
    click(&mut b, rect, x, y);
    assert_eq!(*changes.borrow(), vec![vec![2]]);
    assert_eq!(b.selected_indices(), vec![2]);
    let (prims, text) = paint(&b, rect);
    assert!(text
        .iter()
        .any(|t| t.icon_path == Some(Md3IconPaths::CHECK)));
    let r = 20.0;
    assert_eq!(prims[0].corner_radii, [r, 0.0, 0.0, r]);
    assert_eq!(prims[1].corner_radii, [0.0; 4]);
    assert_eq!(prims[2].corner_radii, [0.0, r, r, 0.0]);
    Ok(())
}

#[test]
fn multi_select_segmented_button_keyboard_and_accessibility() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let ch = changes.clone();
    let mut b = Md3SegmentedButton::new(
        "Style",
        segments(&["N", "I", "S"]),
        SegmentedButtonMode::Multi,
    )
    .map_err(|e| e.to_string())?
    .with_on_change(move |s| ch.borrow_mut().push(s.to_vec()));
    let rect = std_layout(&mut b, 800.0)?;
    b.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    b.handle_event(&key(ENTER), rect);
    b.handle_event(&key(RIGHT), rect);
    b.handle_event(&key(RIGHT), rect);
    b.handle_event(&key(SPACE), rect);
    b.handle_event(&key(HOME), rect);
    b.handle_event(&key(ENTER), rect);
    assert_eq!(*changes.borrow(), vec![vec![0], vec![0, 2], vec![2]]);
    let nodes = b.virtual_accessibility_nodes(rect);
    assert_eq!(nodes.len(), 3);
    assert!(nodes.iter().all(|n| n.role == AccessibilityRole::CheckBox));
    // The state is in `toggled` (no hard-coded English value).
    assert_eq!(nodes[2].value, None);
    assert_eq!(
        nodes[2].toggled,
        Some(iron_engine_ui::core::accessibility::AccessibleToggled::True)
    );
    let owner = b.accessibility_node(rect).ok_or("owner")?;
    assert_eq!(owner.label.as_deref(), Some("Style"));
    // Accessibility activation of a segment toggles it once.
    let target = b.segment_ids()[1];
    b.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target,
            activate: true,
        }),
        rect,
    );
    assert_eq!(b.selected_indices(), vec![1, 2]);
    // An activation leaves a ripple wave that grows and fades (about 375 ms
    // with the theme's defaults); the control then rests by itself.
    assert!(
        (0..30).any(|_| !b.tick(FRAME)),
        "rests once the wave is gone"
    );
    Ok(())
}

#[test]
fn disabled_segmented_button_ignores_input() -> Result<(), String> {
    let (calls, c) = counter();
    let mut b = Md3SegmentedButton::new("x", segments(&["A", "B"]), SegmentedButtonMode::Single)
        .map_err(|e| e.to_string())?
        .with_disabled(true)
        .with_on_change(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut b, 400.0)?;
    let (x, y) = center(b.segment_rect(rect, 1));
    click(&mut b, rect, x, y);
    b.handle_event(&key(ENTER), rect);
    assert_eq!(calls.get(), 0);
    assert!(!b.is_focusable());
    Ok(())
}

// ----------------------------------------------------------------------- tabs

fn tab_items(n: usize) -> Vec<TabItem> {
    (0..n).map(|i| TabItem::new(format!("Tab {i}"))).collect()
}

#[test]
fn tabs_select_by_pointer_and_keys_and_the_indicator_springs() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let ch = changes.clone();
    let mut t = Md3Tabs::new("Sections", tab_items(3), TabsVariant::Primary)
        .with_on_selected(move |i| ch.borrow_mut().push(i));
    let rect = std_layout(&mut t, 600.0)?;
    assert_eq!(rect.height, 48.0);
    assert!(!t.is_scrollable(rect.width));
    let rects = t.tab_rects(rect);
    assert!(rects.iter().all(|r| (r.width - 200.0).abs() < 0.01));
    let (x, y) = center(rects[1]);
    click(&mut t, rect, x, y);
    click(&mut t, rect, x, y);
    assert_eq!(t.selected(), 1);
    assert!(t.tick(FRAME));
    let p = t.indicator_position();
    assert!(p > 0.0 && p < 1.2, "indicator in flight: {p}");
    assert!(settle(&mut t).is_some(), "tabs never settle");
    assert!((t.indicator_position() - 1.0).abs() < 0.01);
    let ind = t.indicator_rect(rect).ok_or("indicator")?;
    assert!(rects[1].x <= ind.x && ind.x + ind.width <= rects[1].x + rects[1].width);
    assert_eq!(ind.height, 3.0);
    for code in [RIGHT, RIGHT, LEFT, HOME, END] {
        t.handle_event(&key(code), rect);
    }
    assert_eq!(*changes.borrow(), vec![1, 2, 0, 2, 0, 2]);
    let owner = t.accessibility_node(rect).ok_or("owner")?;
    assert_eq!(owner.role, AccessibilityRole::TabList);
    let tabs = t.virtual_accessibility_nodes(rect);
    assert!(tabs.iter().all(|n| n.role == AccessibilityRole::Tab));
    assert_eq!(tabs[2].selected, Some(true));
    assert_eq!(owner.active_descendant, Some(tabs[2].id));
    Ok(())
}

#[test]
fn overflowing_tabs_scroll_and_keep_the_selected_tab_visible() -> Result<(), String> {
    let mut t = Md3Tabs::new("Many", tab_items(10), TabsVariant::Secondary);
    let rect = std_layout(&mut t, 300.0)?;
    assert!(t.is_scrollable(rect.width));
    t.handle_event(&key(END), rect);
    assert_eq!(t.selected(), 9);
    assert!(t.scroll_offset() > 0.0);
    let last = t.tab_rects(rect)[9];
    assert!(last.x >= rect.x - 0.01 && last.x + last.width <= rect.x + rect.width + 0.01);
    let before = t.scroll_offset();
    t.handle_event(
        &DomEvent::new(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: -50.0,
        }),
        rect,
    );
    assert!(t.scroll_offset() < before);
    let ind = t.indicator_rect(rect).ok_or("indicator")?;
    assert_eq!(ind.height, 2.0, "secondary indicator");
    assert!(settle(&mut t).is_some());
    Ok(())
}

#[test]
fn disabled_tabs_ignore_input() -> Result<(), String> {
    let (calls, c) = counter();
    let mut t = Md3Tabs::new("x", tab_items(3), TabsVariant::Primary)
        .with_disabled(true)
        .with_on_selected(move |_| c.set(c.get() + 1));
    let rect = std_layout(&mut t, 600.0)?;
    let (x, y) = center(t.tab_rects(rect)[2]);
    click(&mut t, rect, x, y);
    t.handle_event(&key(RIGHT), rect);
    assert_eq!(calls.get(), 0);
    assert_eq!(t.selected(), 0);
    assert!(!t.is_focusable());
    Ok(())
}

// ------------------------------------------------------------------- snackbar

#[test]
fn snackbar_is_idle_and_collapsed_without_messages() -> Result<(), String> {
    let mut s = Md3Snackbar::new(SnackbarController::new());
    let rect = std_layout(&mut s, 400.0)?;
    assert_eq!(rect.height, 0.0);
    assert!(!s.tick(FRAME));
    assert!(s.accessibility_node(rect).is_none());
    assert!(!s.is_hit_testable() && !s.is_focusable());
    Ok(())
}

#[test]
fn snackbar_times_out_once_then_shows_the_queue_and_returns_to_idle() -> Result<(), String> {
    use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
    // The duration is a conductor timer on the virtual clock .
    let rt = TestRuntime::new();
    let mut host = HeadlessHost::new();
    let controller = SnackbarController::new();
    let results = Rc::new(RefCell::new(Vec::new()));
    let r = results.clone();
    controller.set_on_result(move |m, res| r.borrow_mut().push((m.text.clone(), res)));
    let mut s = Md3Snackbar::new(controller.clone());
    controller.show(SnackbarMessage::new("File saved"));
    controller.show(SnackbarMessage::new("Second").with_duration(SnackbarDuration::Long));
    assert_eq!(controller.queued(), 1);
    assert!(s.tick(FRAME));
    let rect = std_layout(&mut s, 400.0)?;
    assert!(rect.height >= MIN_TOUCH_TARGET_DP);
    let node = s.accessibility_node(rect).ok_or("node")?;
    // The message is read through announce(), not a live node.
    // A status, like the info toasts of Md3ToastHost.
    assert_eq!(node.role, AccessibilityRole::Status);
    assert_eq!(node.live, None);
    let said = iron_engine_ui::core::accessibility::take_announcements();
    assert!(said
        .iter()
        .any(|a| a.text == "File saved" && a.live == AccessibleLive::Polite));
    assert_eq!(node.label.as_deref(), Some("File saved"));
    // Once the enter animation settles, nothing ticks while it waits.
    assert!(settle(&mut s).is_some(), "a timed snackbar must rest");
    rt.advance(std::time::Duration::from_millis(3_999));
    let _report = host.drain();
    assert!(results.borrow().is_empty(), "not before four seconds");
    assert!(controller.elapsed() > 3.99);
    // The fourth second times the first message out exactly once.
    rt.advance(std::time::Duration::from_millis(1));
    let _report = host.drain();
    let _report = host.drain();
    assert!(s.tick(FRAME), "the exit starts");
    assert_eq!(
        *results.borrow(),
        vec![("File saved".to_string(), SnackbarResult::TimedOut)]
    );
    assert_eq!(
        controller.current().map(|m| m.text),
        Some("Second".to_string())
    );
    controller.dismiss();
    assert_eq!(results.borrow().len(), 2);
    assert_eq!(results.borrow()[1].1, SnackbarResult::Dismissed);
    let frames = settle(&mut s).ok_or("snackbar never settles")?;
    assert!(frames > 0);
    assert!(s.shown_message().is_none());
    assert_eq!(std_layout(&mut s, 400.0)?.height, 0.0);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs fresh thread-local state; wasm32 runs every test on one thread (passes alone)"
)]
fn snackbar_without_a_host_polls_the_clock_from_tick() {
    use iron_engine_ui::core::conductor::TestRuntime;
    // No conductor on this thread: nobody could wake the widget at the
    // deadline, so (only here) tick keeps checking the clock.
    let rt = TestRuntime::new();
    let controller = SnackbarController::new();
    let timed_out = Rc::new(Cell::new(0));
    let count = timed_out.clone();
    controller.set_on_result(move |_, r| {
        if r == SnackbarResult::TimedOut {
            count.set(count.get() + 1);
        }
    });
    let mut s = Md3Snackbar::new(controller.clone());
    controller.show(SnackbarMessage::new("No host"));
    for _ in 0..30 {
        assert!(s.tick(FRAME));
    }
    rt.advance(std::time::Duration::from_secs(4));
    s.tick(FRAME);
    assert_eq!(timed_out.get(), 1);
    assert!(settle(&mut s).is_some());
    assert_eq!(timed_out.get(), 1);
}

#[test]
fn snackbar_action_and_close_fire_once_and_indefinite_messages_are_idle() -> Result<(), String> {
    let controller = SnackbarController::new();
    let results = Rc::new(RefCell::new(Vec::new()));
    let r = results.clone();
    controller.set_on_result(move |_, res| r.borrow_mut().push(res));
    let mut s = Md3Snackbar::new(controller.clone());
    controller.show(
        SnackbarMessage::new("Item deleted")
            .with_action("Undo")
            .with_dismiss_action(),
    );
    controller.show(SnackbarMessage::new("No action").with_dismiss_action());
    s.tick(FRAME);
    assert!(settle(&mut s).is_some(), "indefinite snackbar must be idle");
    let rect = std_layout(&mut s, 500.0)?;
    assert!(s.is_focusable());
    let nodes = s.virtual_accessibility_nodes(rect);
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].label.as_deref(), Some("Undo"));
    let (x, y) = center(nodes[0].bounds);
    assert_eq!(click(&mut s, rect, x, y), EventResponse::Consumed);
    assert_eq!(*results.borrow(), vec![SnackbarResult::ActionPerformed]);
    // The queued message appears; its close button dismisses it.
    s.tick(FRAME);
    let rect = std_layout(&mut s, 500.0)?;
    let nodes = s.virtual_accessibility_nodes(rect);
    assert_eq!(nodes.len(), 1);
    let (x, y) = center(nodes[0].bounds);
    click(&mut s, rect, x, y);
    click(&mut s, rect, x, y);
    assert_eq!(
        *results.borrow(),
        vec![SnackbarResult::ActionPerformed, SnackbarResult::Dismissed]
    );
    // Escape dismisses a keyboard-focused snackbar.
    controller.show(SnackbarMessage::new("Esc").with_action("Ok"));
    s.tick(FRAME);
    s.handle_event(&key(ESCAPE), rect);
    assert_eq!(results.borrow().last(), Some(&SnackbarResult::Dismissed));
    assert!(settle(&mut s).is_some());
    assert!(!s.tick(FRAME));
    Ok(())
}

#[test]
fn every_new_component_settles_under_reduced_motion() -> Result<(), String> {
    let mut widgets: Vec<Box<dyn Widget>> = vec![
        Box::new(Md3IconButton::new(Md3IconPaths::ADD, "a").toggleable(None)),
        Box::new(Md3ToggleButton::new("b", ToggleButtonVariant::Tonal)),
        Box::new(Md3RadioButton::new("c")),
        Box::new(Md3Tabs::new("d", tab_items(2), TabsVariant::Primary)),
        Box::new(Md3Slider::new("e", 0.0, 1.0, 0.5)),
    ];
    for w in &mut widgets {
        w.set_reduced_motion(true);
        let rect = std_layout(w.as_mut(), 400.0)?;
        w.handle_event(&key(ENTER), rect);
        w.handle_event(&key(RIGHT), rect);
        assert!(!w.tick(FRAME), "reduced motion snaps: {w:?}");
    }
    Ok(())
}

#[cfg(feature = "native-accessibility")]
#[test]
fn native_increment_and_set_value_reach_the_slider() -> Result<(), &'static str> {
    use accesskit::{Action, ActionData, ActionRequest, NodeId, TreeId};
    use iron_engine_ui::core::native_accessibility::dispatch_action;
    let values = Rc::new(RefCell::new(Vec::new()));
    let v = values.clone();
    let slider =
        Md3Slider::new("Volume", 0.0, 10.0, 5.0).with_on_change(move |x| v.borrow_mut().push(x));
    let id = slider.id();
    let mut root: Box<dyn Widget> = Box::new(slider);
    let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        std::collections::HashMap::new(),
    );
    render_widget_tree(
        &mut root,
        &mut iron_engine_ui::layout::LayoutEngine::default(),
        &CssContext::new(400.0, 200.0),
        &ThemeManager::default(),
        400.0,
        200.0,
        &mut iron_engine_ui::core::widget::RenderOutput::new(
            &mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes,
        ),
    );
    let request = |action, data| ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: NodeId(id.0),
        data,
    };
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &boxes);
    let update = tree.to_accesskit(1.0).ok_or("update")?;
    let node = update
        .nodes
        .iter()
        .find(|(n, _)| n.0 == id.0)
        .map(|(_, n)| n)
        .ok_or("node")?;
    assert_eq!(node.numeric_value(), Some(5.0));
    assert_eq!(node.max_numeric_value(), Some(10.0));
    assert!(node.supports_action(Action::Increment));

    let mut manager = InteractionManager::default();
    assert!(dispatch_action(
        &request(Action::Increment, None),
        &mut root,
        &mut manager,
        &hits,
        &boxes
    ));
    assert!(dispatch_action(
        &request(Action::SetValue, Some(ActionData::NumericValue(2.0))),
        &mut root,
        &mut manager,
        &hits,
        &boxes
    ));
    assert_eq!(*values.borrow(), vec![5.1, 2.0]);
    Ok(())
}

// ------------------------------------------------------------ shared helpers

#[test]
fn tabs_semantics_through_a11y_query_and_key_dsl() -> Result<(), String> {
    let mut t = Md3Tabs::new("Sections", tab_items(4), TabsVariant::Primary);
    let rect = std_layout(&mut t, 600.0)?;
    t.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    KeyDsl::send(
        &mut t,
        rect,
        &[KeyDsl::press("Right")?, KeyDsl::press("End")?],
    );
    let q = A11yQuery::of_widget(&t, rect);
    q.assert_tree_valid()?;
    assert_eq!(q.by_role(AccessibilityRole::Tab).len(), 4);
    assert_eq!(q.by_role(AccessibilityRole::TabList).len(), 1);
    let active = q.active_descendant_of(t.id).ok_or("no active descendant")?;
    assert_eq!(active.label.as_deref(), Some("Tab 3"));
    assert_eq!(q.by_label("Sections").map(|n| n.id), Some(t.id));
    assert_idle(&mut t, rect)
}

#[test]
fn every_new_component_lays_out_across_the_metrics_matrix() -> Result<(), String> {
    for case in matrix() {
        let mut widgets: Vec<Box<dyn Widget>> = vec![
            Box::new(Md3Tabs::new("t", tab_items(3), TabsVariant::Primary)),
            Box::new(Md3Slider::new("s", 0.0, 1.0, 0.5)),
            Box::new(Md3IconButton::new(Md3IconPaths::ADD, "Add")),
        ];
        for w in &mut widgets {
            let rect = layout(w.as_mut(), 400.0, case.metrics)?;
            // Compact density trims 8 dp from the 48 dp rows.
            assert!(
                rect.height >= MIN_TOUCH_TARGET_DP - 8.0,
                "{case:?}: {rect:?}"
            );
            assert_idle(w.as_mut(), rect)?;
        }
    }
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn tabs_page_matches_its_snapshot() -> Result<(), String> {
    let mut root: Box<dyn Widget> =
        Box::new(Md3Tabs::new("Sections", tab_items(3), TabsVariant::Primary).with_selected(1));
    settle(root.as_mut());
    let frame = snapshot_page("r8_tabs", &mut root, 480.0, 120.0)?;
    assert!(!frame.instances.is_empty());
    Ok(())
}
