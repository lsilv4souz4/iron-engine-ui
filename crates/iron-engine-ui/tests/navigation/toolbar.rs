//! Generic toolbar (`Md3Toolbar`). Measured overflow into a menu,
//! APG roving focus (one Tab stop; arrows, Home and End), activation
//! by keyboard and by the menu, semantic tree and rest.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Toolbar, ToolbarItem, ToolbarSlot};

const ICONS: [&str; 12] = [
    "undo",
    "redo",
    "content_cut",
    "content_copy",
    "content_paste",
    "format_bold",
    "format_italic",
    "format_underlined",
    "format_align_left",
    "format_align_center",
    "format_align_right",
    "delete",
];

fn twelve() -> Md3Toolbar {
    Md3Toolbar::new("Editing").with_items(
        ToolbarSlot::Start,
        ICONS
            .iter()
            .enumerate()
            .map(|(i, icon)| ToolbarItem::icon(icon, format!("Action {i}")))
            .collect(),
    )
}

fn log<T: 'static>() -> (Rc<RefCell<Vec<T>>>, impl Fn(T) + 'static) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    (log, move |v| sink.borrow_mut().push(v))
}

#[test]
fn twelve_items_in_400_px_overflow_as_measured() -> Result<(), String> {
    let mut t = twelve();
    let r = std_layout(&mut t, 400.0)?;
    assert_eq!(r.width, 400.0);
    assert_eq!(r.height, 64.0);
    // 8 dp of padding, 48 dp icons with 4 dp between them and the 48 dp "more"
    // button: 16 + 6·48 + 6·4 + 48 = 376 ≤ 400 < 428 (seven items).
    let a = t.arrange(r);
    assert_eq!(a.visible, 6);
    assert_eq!(t.overflow_items(400.0), (6..12).collect::<Vec<_>>());
    let over = a.overflow.ok_or("no overflow button")?;
    assert!((over.x + over.width - (r.x + r.width - 8.0)).abs() < 0.01);
    assert!(a.rects.iter().all(|i| i.x + i.width <= over.x));
    // Wide: nothing overflows; narrow: at least the button remains.
    assert!(t.overflow_items(1200.0).is_empty());
    assert_eq!(t.overflow_items(64.0).len(), 12, "only the overflow button");
    Ok(())
}

#[test]
fn slots_place_start_center_and_end_when_everything_fits() -> Result<(), String> {
    let mut t = Md3Toolbar::new("Document")
        .with_item(ToolbarSlot::End, ToolbarItem::icon("share", "Share"))
        .with_item(ToolbarSlot::Start, ToolbarItem::icon("menu", "Menu"))
        .with_item(ToolbarSlot::Center, ToolbarItem::button("Title"))
        .with_item(ToolbarSlot::Start, ToolbarItem::separator());
    let r = std_layout(&mut t, 800.0)?;
    let a = t.arrange(r);
    assert!(a.overflow.is_none());
    let labels: Vec<_> = t.items().iter().map(|i| i.label.clone()).collect();
    assert_eq!(labels, ["Menu", "", "Title", "Share"]);
    assert!((a.rects[0].x - 8.0).abs() < 0.01, "start on the left");
    let end = a.rects[3];
    assert!((end.x + end.width - 792.0).abs() < 0.01, "end on the right");
    let c = a.rects[2];
    assert!(
        ((c.x + c.width * 0.5) - 400.0).abs() < 0.5,
        "center is centered"
    );
    assert!(c.width >= 48.0);
    Ok(())
}

#[test]
fn roving_focus_arrows_home_end_skip_separators_and_disabled() -> Result<(), String> {
    let mut t = Md3Toolbar::new("Formatting").with_items(
        ToolbarSlot::Start,
        vec![
            ToolbarItem::icon("format_bold", "Bold"),
            ToolbarItem::separator(),
            ToolbarItem::icon("format_italic", "Italic").with_disabled(true),
            ToolbarItem::toggle("format_underlined", "Underline", false),
            ToolbarItem::button("Clear"),
        ],
    );
    let r = std_layout(&mut t, 800.0)?;
    focus(&mut t, r);
    assert_eq!(t.focus_index(), 0);
    t.handle_event(&key(RIGHT), r);
    assert_eq!(t.focus_index(), 3, "skips separator and disabled");
    t.handle_event(&key(RIGHT), r);
    assert_eq!(t.focus_index(), 4);
    t.handle_event(&key(RIGHT), r);
    assert_eq!(t.focus_index(), 0, "wraps around");
    t.handle_event(&key(LEFT), r);
    assert_eq!(t.focus_index(), 4);
    t.handle_event(&key(HOME), r);
    assert_eq!(t.focus_index(), 0);
    t.handle_event(&key(END), r);
    assert_eq!(t.focus_index(), 4);
    assert_eq!(
        t.handle_event(&key(UP), r),
        EventResponse::Ignored,
        "the vertical axis stays with the host"
    );
    Ok(())
}

#[test]
fn keyboard_and_pointer_activate_buttons_and_toggles() -> Result<(), String> {
    let (actions, on_action) = log::<usize>();
    let toggles = Rc::new(RefCell::new(Vec::new()));
    let sink = toggles.clone();
    let mut t = Md3Toolbar::new("Formatting")
        .with_items(
            ToolbarSlot::Start,
            vec![
                ToolbarItem::icon("undo", "Undo"),
                ToolbarItem::toggle("format_bold", "Bold", false),
            ],
        )
        .with_on_action(on_action)
        .with_on_toggle(move |i, on| sink.borrow_mut().push((i, on)));
    let r = std_layout(&mut t, 600.0)?;
    focus(&mut t, r);
    t.handle_event(&key(ENTER), r);
    t.handle_event(&key(RIGHT), r);
    t.handle_event(&key(SPACE), r);
    assert_eq!(*actions.borrow(), [0]);
    assert_eq!(*toggles.borrow(), [(1, true)]);
    assert_eq!(t.items()[1].toggled(), Some(true));
    let (x, y) = center(t.arrange(r).rects[0]);
    click(&mut t, r, x, y);
    assert_eq!(*actions.borrow(), [0, 0]);
    Ok(())
}

#[test]
fn overflow_button_is_reached_by_arrows_and_opens_menu() -> Result<(), String> {
    let (actions, on_action) = log::<usize>();
    let mut t = twelve().with_on_action(on_action);
    let r = std_layout(&mut t, 400.0)?;
    let viewport = LayoutRect::new(0.0, 0.0, 400.0, 800.0);
    let theme = ThemeManager::default();
    let mut prims = Vec::new();
    t.render_overlay(r, viewport, &theme, &mut prims);
    focus(&mut t, r);
    t.handle_event(&key(END), r);
    assert_eq!(t.focus_index(), 12, "End goes to the overflow button");
    t.handle_event(&key(RIGHT), r);
    assert_eq!(t.focus_index(), 0, "wraps around");
    t.handle_event(&key(LEFT), r);
    assert_eq!(t.focus_index(), 12);
    t.handle_event(&key(ENTER), r);
    assert!(t.is_overflow_open(), "Enter opens the menu");
    assert!(t.has_open_popup());
    // Enter picks the first menu item: item 6 (the first overflowed one).
    t.render_overlay(r, viewport, &theme, &mut prims);
    t.handle_event(&key(ENTER), r);
    assert!(!t.is_overflow_open());
    assert_eq!(*actions.borrow(), [6]);
    assert_eq!(t.focus_index(), 12, "focus returns to the overflow button");
    // Escape closes without choosing.
    t.handle_event(&key(DOWN), r);
    assert!(t.is_overflow_open(), "Down also opens");
    t.handle_event(&key(ESCAPE), r);
    assert!(!t.is_overflow_open());
    assert_eq!(actions.borrow().len(), 1);
    // Clicking the button opens the menu.
    let over = t.arrange(r).overflow.ok_or("no overflow")?;
    let (x, y) = center(over);
    click(&mut t, r, x, y);
    assert!(t.is_overflow_open(), "click opens the menu");
    Ok(())
}

#[test]
fn accessibility_tree_has_toolbar_one_tab_stop_and_active_descendant() -> Result<(), String> {
    let mut t = twelve();
    let r = std_layout(&mut t, 400.0)?;
    focus(&mut t, r);
    t.handle_event(&key(RIGHT), r);
    let q = A11yQuery::of_widget(&t, r);
    q.assert_tree_valid()?;
    let bars = q.by_role(AccessibilityRole::Toolbar);
    assert_eq!(bars.len(), 1);
    assert_eq!(bars[0].label.as_deref(), Some("Editing"));
    assert!(t.is_focusable(), "the toolbar is the only Tab stop");
    let active = q
        .active_descendant_of(t.id())
        .ok_or("no active descendant")?;
    assert_eq!(active.label.as_deref(), Some("Action 1"));
    // Six visible buttons + the overflow button (with the popup collapsed).
    let buttons = q.by_role(AccessibilityRole::Button);
    assert_eq!(buttons.len(), 7);
    let more = q.by_label("More options").ok_or("no overflow button")?;
    assert_eq!(more.id, t.overflow_id());
    t.handle_event(&key(END), r);
    let q = A11yQuery::of_widget(&t, r);
    let active = q
        .active_descendant_of(t.id())
        .ok_or("no active descendant")?;
    assert_eq!(active.id, t.overflow_id());
    // A toggle exposes `toggled`.
    let mut f = Md3Toolbar::new("F").with_item(
        ToolbarSlot::Start,
        ToolbarItem::toggle("format_bold", "Bold", true),
    );
    let r = std_layout(&mut f, 400.0)?;
    let q = A11yQuery::of_widget(&f, r);
    q.assert_tree_valid()?;
    assert!(q.by_label("Bold").is_some_and(|n| n.toggled.is_some()));
    Ok(())
}

#[test]
fn matrix_keeps_items_inside_and_overflow_consistent() -> Result<(), String> {
    for case in matrix() {
        let mut t = twelve().with_item(ToolbarSlot::End, ToolbarItem::button("Save"));
        let r = layout(&mut t, 400.0, case.metrics)?;
        let a = t.arrange(r);
        for item in &a.rects {
            assert!(
                item.x >= r.x && item.x + item.width <= r.x + r.width + 0.01,
                "{case:?}"
            );
            assert!(item.width >= 48.0 || item.width <= 1.0, "{case:?}");
        }
        let over = a.overflow.ok_or("no overflow")?;
        assert!(a.rects.iter().all(|i| i.x + i.width <= over.x + 0.01));
        assert_eq!(
            a.visible + t.overflow_items(r.width).len(),
            t.items().len(),
            "{case:?}"
        );
    }
    Ok(())
}

#[test]
fn toolbar_is_idle_at_rest_and_after_menu() -> Result<(), String> {
    let mut t = twelve();
    let r = std_layout(&mut t, 400.0)?;
    assert_idle(&mut t, r)?;
    focus(&mut t, r);
    t.handle_event(&key(END), r);
    t.handle_event(&key(ENTER), r);
    t.handle_event(&key(ESCAPE), r);
    assert_idle(&mut t, r)?;
    Ok(())
}

#[test]
fn toolbar_in_a_frame_paints_container_and_overflow_menu() -> Result<(), String> {
    let mut root: Box<dyn Widget> = Box::new(twelve());
    let frame = Frame::draw(&mut root, 400.0, 600.0);
    assert!(!frame.instances.is_empty());
    assert_eq!(
        frame.text.len(),
        7,
        "six visible icons and the overflow icon"
    );
    Ok(())
}
