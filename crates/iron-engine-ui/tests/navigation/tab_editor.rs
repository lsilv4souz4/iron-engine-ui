//! Editor tabs in `Md3Tabs`: compact density (36 dp, small
//! indicator), closable tabs and tabs with changes (dot in place of the X when not
//! hovered), close by click, keyboard (Delete, Ctrl+W) and accessibility
//! action, 48 dp target on the X, items bound to a `Signal`.

use crate::support;
use iron_engine_ui::layout::engine::LayoutBoxes;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::TabsDensity;

const CLOSE: &str = md3_icons::Md3IconPaths::CLOSE;

fn items() -> Vec<TabItem> {
    vec![
        TabItem::new("a.rs").with_closable(true).with_dirty(true),
        TabItem::new("b.rs").with_closable(true),
        TabItem::new("c.rs"),
    ]
}

type CloseLog = Rc<RefCell<Vec<usize>>>;

fn closed() -> (CloseLog, impl Fn(usize) + 'static) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    (log, move |i| seen.borrow_mut().push(i))
}

fn editor_tabs(density: TabsDensity) -> (Md3Tabs, CloseLog) {
    let (log, on_close) = closed();
    let tabs = Md3Tabs::new("Files", items(), TabsVariant::Primary)
        .with_density(density)
        .with_on_close(on_close);
    (tabs, log)
}

fn ctrl_key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: true,
        alt: false,
    })
}

fn close_icons(text: &[TextDrawCommand], within: LayoutRect) -> usize {
    text.iter()
        .filter(|c| {
            c.icon_path == Some(CLOSE) && within.contains_point(c.x + 1.0, c.baseline_y + 1.0)
        })
        .count()
}

fn has_dot(prims: &[GpuPrimitiveInstance], color: [f32; 4], within: LayoutRect) -> bool {
    prims
        .iter()
        .any(|p| p.bg_color == color && within.contains_point(p.bounds[0] + 1.0, p.bounds[1] + 1.0))
}

#[test]
fn compact_density_is_36_dp_with_a_small_indicator() -> Result<(), String> {
    let (mut tabs, _) = editor_tabs(TabsDensity::Compact);
    let rect = std_layout(&mut tabs, 600.0)?;
    let dock = UiMetrics::default().components().dock.tab_bar_height;
    assert_eq!(rect.height, dock, "height of the docking tabs");
    let ind = tabs.indicator_rect(rect).ok_or("no indicator")?;
    assert!(ind.height <= 3.0, "small indicator: {}", ind.height);
    // The default stays the same.
    let mut standard = Md3Tabs::new("Files", items(), TabsVariant::Primary);
    let r = std_layout(&mut standard, 600.0)?;
    assert!(r.height >= 48.0);
    assert_eq!(standard.density(), TabsDensity::Standard);
    assert!(!tabs.tick(FRAME), "idle");
    Ok(())
}

#[test]
fn dirty_dot_replaces_the_x_until_the_tab_is_hovered() -> Result<(), String> {
    let theme = ThemeManager::default();
    let (mut tabs, _) = editor_tabs(TabsDensity::Compact);
    let rect = std_layout(&mut tabs, 600.0)?;
    let rects = tabs.tab_rects(rect);
    let dot = theme.scheme().tertiary.to_linear_f32_rgba();
    let (prims, text) = paint_with(&tabs, rect, &theme);
    // a.rs: selected and modified, no hover: dot, no X.
    assert_eq!(close_icons(&text, rects[0]), 0);
    assert!(has_dot(&prims, dot, rects[0]), "dot for a modified tab");
    // b.rs: closable, no hover and not selected: no X. c.rs never has an X.
    assert_eq!(
        close_icons(&text, rects[1]) + close_icons(&text, rects[2]),
        0
    );
    // Hover on a.rs: the X replaces the dot.
    let r0 = rects[0];
    tabs.handle_event(&DomEvent::pointer_move(r0.x + 4.0, r0.y + 4.0), rect);
    let (prims, text) = paint_with(&tabs, rect, &theme);
    assert_eq!(close_icons(&text, rects[0]), 1);
    assert!(!has_dot(&prims, dot, rects[0]), "the X replaces the dot");
    // Hover on c.rs (not closable): no X.
    let r2 = rects[2];
    tabs.handle_event(&DomEvent::pointer_move(r2.x + 4.0, r2.y + 4.0), rect);
    let (_, text) = paint_with(&tabs, rect, &theme);
    assert_eq!(close_icons(&text, rects[2]), 0);
    Ok(())
}

#[test]
fn tabs_close_by_click_keyboard_and_accessibility_action() -> Result<(), String> {
    let (mut tabs, log) = editor_tabs(TabsDensity::Standard);
    let rect = std_layout(&mut tabs, 600.0)?;
    // Click on the X of b.rs (with hover).
    let rects = tabs.tab_rects(rect);
    tabs.handle_event(
        &DomEvent::pointer_move(rects[1].x + 4.0, rects[1].y + 4.0),
        rect,
    );
    let x = tabs.close_rect(rect, 1).ok_or("b.rs has no X")?;
    let (cx, cy) = center(x);
    tabs.handle_event(&DomEvent::pointer_move(cx, cy), rect);
    click(&mut tabs, rect, cx, cy);
    assert_eq!(*log.borrow(), [1], "clicking the X closes");
    assert_eq!(tabs.selected(), 0, "closing does not select");
    // Keyboard: Delete and Ctrl+W on the focused tab.
    tabs.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    tabs.handle_event(&key(46), rect);
    tabs.handle_event(&ctrl_key(87), rect);
    assert_eq!(*log.borrow(), [1, 0, 0]);
    // c.rs is not closable.
    tabs.handle_event(&key(RIGHT), rect);
    tabs.handle_event(&key(RIGHT), rect);
    assert_eq!(tabs.focused_index(), 2);
    tabs.handle_event(&key(46), rect);
    assert_eq!(log.borrow().len(), 3, "a non-closable tab ignores Delete");
    // Accessibility: the "Close b.rs" button and the activate action.
    let nodes = tabs.virtual_accessibility_nodes(rect);
    let close = nodes
        .iter()
        .find(|n| n.label.as_deref() == Some("Close b.rs"))
        .ok_or("no Close b.rs button")?;
    assert_eq!(close.role, AccessibilityRole::Button);
    assert!(!nodes
        .iter()
        .any(|n| n.label.as_deref() == Some("Close c.rs")));
    let dirty = nodes
        .iter()
        .find(|n| n.label.as_deref() == Some("a.rs"))
        .ok_or("tab a.rs")?;
    assert_eq!(dirty.description.as_deref(), Some("Modified"));
    let target = close.id;
    tabs.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target,
            activate: true,
        }),
        rect,
    );
    assert_eq!(
        log.borrow().last(),
        Some(&1),
        "the accessibility action closes"
    );
    A11yQuery::of_widget(&tabs, rect).assert_tree_valid()?;
    Ok(())
}

type Drawn = (Vec<WidgetHitBox>, LayoutBoxes);

fn draw(root: &mut Box<dyn Widget>) -> Drawn {
    draw_at(root, 600.0)
}

/// A window past the compact size class.
fn draw_wide(root: &mut Box<dyn Widget>) -> Drawn {
    draw_at(root, 900.0)
}

fn draw_at(root: &mut Box<dyn Widget>, width: f32) -> Drawn {
    let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(width, 400.0),
        &ThemeManager::default(),
        width,
        400.0,
        &mut RenderOutput::new(
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
            &mut hits,
            &mut boxes,
        ),
    );
    (hits, boxes)
}

/// The X is a 48 dp target even in the compact 36 dp tabs: the part outside the
/// row enters as an extra touch box.
#[test]
fn close_target_is_48_dp_even_in_compact_density() -> Result<(), String> {
    let (tabs, log) = editor_tabs(TabsDensity::Compact);
    let id = tabs.id;
    let mut col = FlexContainer::col();
    col.style.padding_top = CssValue::Dp(40.0);
    col.style.width = CssValue::Percent(100.0);
    let mut root: Box<dyn Widget> = Box::new(col.with_child(tabs));
    let (hits, boxes) = draw(&mut root);
    let rect = boxes.get(&id).copied().ok_or("tabs box")?;
    let target = |root: &dyn Widget| {
        iron_engine_ui::core::widget::find_widget(root, id)
            .and_then(|w| w.as_any().downcast_ref::<Md3Tabs>())
            .and_then(|t| t.close_rect(rect, 0))
    };
    // Without hover, a.rs (modified) shows the dot; hover turns it into an X.
    let mut manager = InteractionManager::new();
    let inside = LogicalPoint::new(rect.x + 8.0, rect.y + 8.0);
    manager.on_cursor_moved(inside, &hits, &mut root, &boxes);
    let (hits, boxes) = draw(&mut root);
    let r0 = target(root.as_ref()).ok_or("target of the X")?;
    assert!(r0.width >= 48.0 && r0.height >= 48.0, "target {r0:?}");
    assert!(r0.y < rect.y, "the target goes past the 36 dp row");
    let probe = LogicalPoint::new(r0.x + r0.width * 0.5, rect.y - 3.0);
    let hit = InteractionManager::hit_test(&hits, probe).ok_or("nothing above the row")?;
    assert_eq!(
        hit.id, id,
        "the extra strip of the target belongs to the tabs"
    );
    manager.on_pointer_down(probe, 0, &hits, &mut root, &boxes);
    manager.on_pointer_up(probe, 0, &hits, &mut root, &boxes);
    assert_eq!(
        *log.borrow(),
        [0],
        "a touch outside the row, inside the target, closes"
    );
    Ok(())
}

#[test]
fn items_bound_to_a_signal_follow_it_in_place() -> Result<(), String> {
    let list = Signal::new(items());
    let mut tabs = Md3Tabs::new("Files", Vec::new(), TabsVariant::Secondary)
        .with_items_signal(list)
        .with_selected(1);
    let id = tabs.id;
    std_layout(&mut tabs, 600.0)?;
    assert_eq!(tabs.tabs().len(), 3);
    let b_id = tabs.tab_ids()[1];
    assert!(tabs.layout_clean(), "no change, clean layout");
    // The app closes a.rs by removing it from the list: the selection follows b.rs.
    list.set(items().into_iter().skip(1).collect());
    assert!(!tabs.layout_clean(), "the signal change marks the layout");
    std_layout(&mut tabs, 600.0)?;
    assert_eq!(tabs.id, id, "same widget");
    let labels: Vec<_> = tabs.tabs().iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, ["b.rs", "c.rs"]);
    assert_eq!(tabs.selected(), 0, "the selection follows b.rs");
    assert_eq!(tabs.tab_ids()[0], b_id, "stable id of the tab that stayed");
    settle(&mut tabs).ok_or("does not settle")?;
    assert!(!tabs.tick(FRAME), "idle at rest");
    Ok(())
}

/// Compact (editor) tabs take a touch target in a touch window, as the
/// docking bar does; with a pointer they keep 36 dp.
#[test]
fn compact_tabs_take_48_dp_in_a_touch_window() -> Result<(), String> {
    let (mut tabs, _) = editor_tabs(TabsDensity::Compact);
    let pointer = layout(&mut tabs, 900.0, UiMetrics::default())?;
    assert!(pointer.height < 48.0, "pointer {}", pointer.height);
    let (mut tabs, _) = editor_tabs(TabsDensity::Compact);
    let touch = layout(&mut tabs, 400.0, UiMetrics::default())?;
    assert!(touch.height >= 48.0, "touch {}", touch.height);
    Ok(())
}

/// The host gives the 36 dp row to a finger 6 dp past each edge; the press
/// there is the tab's. A mouse has to be on the row.
#[test]
fn a_finger_next_to_a_compact_row_selects_the_tab() -> Result<(), String> {
    let selected_by = |touch: bool, below: bool| -> Result<usize, String> {
        let (tabs, _) = editor_tabs(TabsDensity::Compact);
        let id = tabs.id;
        let mut col = FlexContainer::col();
        col.style.padding_top = CssValue::Dp(40.0);
        col.style.width = CssValue::Percent(100.0);
        // A finger in a wide window: the row keeps its 36 dp.
        let mut root: Box<dyn Widget> = Box::new(col.with_child(tabs));
        let (hits, boxes) = draw_wide(&mut root);
        let rect = boxes.get(&id).copied().ok_or("tabs box")?;
        assert_eq!(rect.height, 36.0);
        let tabs = |root: &dyn Widget| {
            iron_engine_ui::core::widget::find_widget(root, id)
                .and_then(|w| w.as_any().downcast_ref::<Md3Tabs>())
                .map(|t| (t.selected(), t.tab_rects(rect)))
        };
        let (_, rects) = tabs(root.as_ref()).ok_or("tabs")?;
        let y = if below {
            rect.y + rect.height + 3.0
        } else {
            rect.y - 3.0
        };
        let point = LogicalPoint::new(rects[2].x + 10.0, y);
        let mut manager = InteractionManager::new();
        manager.touch_input = touch;
        manager.on_pointer_down(point, 0, &hits, &mut root, &boxes);
        manager.on_pointer_up(point, 0, &hits, &mut root, &boxes);
        iron_engine_ui::js::events::set_pointer_is_touch(false);
        Ok(tabs(root.as_ref()).ok_or("tabs")?.0)
    };
    for below in [false, true] {
        assert_eq!(selected_by(true, below)?, 2, "finger, below: {below}");
        assert_eq!(selected_by(false, below)?, 0, "mouse, below: {below}");
    }
    Ok(())
}
