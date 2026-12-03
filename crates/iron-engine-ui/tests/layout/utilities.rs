//! In-place editing (`Md3Inplace`), scroll to top (`Md3ScrollToTop`) and
//! deferred mounting (`Md3Deferred`).
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::interaction::take_focus_request;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3Deferred, Md3Inplace, Md3ScrollToTop, Md3ScrollView, ScrollState,
};

const ENTER: u32 = 13;
const ESCAPE: u32 = 27;

fn text_of(w: &Md3Inplace) -> String {
    w.text().to_string()
}

/// Builds an Inplace with a record of confirmations.
fn inplace(text: &str) -> (Md3Inplace, Rc<RefCell<Vec<String>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let w = Md3Inplace::new(text).with_on_commit(move |v| sink.borrow_mut().push(v.to_string()));
    (w, log)
}

#[test]
fn inplace_click_enters_edit_commit_on_enter_and_returns_focus() -> Result<(), String> {
    let (mut w, log) = inplace("Report");
    let rect = std_layout(&mut w, 400.0)?;
    let display = w.active_id();

    let (x, y) = center(rect);
    click(&mut w, rect, x, y);
    assert!(w.is_editing(), "a click opens the field");
    let field = w.active_id();
    assert_ne!(field, display);
    assert_eq!(take_focus_request(), Some(field), "focus goes to the field");

    focus(&mut w, rect);
    KeyDsl::send(&mut w, rect, &KeyDsl::type_text("!"));
    assert_eq!(text_of(&w), "Report", "the text only commits on Enter");
    KeyDsl::send(&mut w, rect, &[key(ENTER)]);

    assert!(!w.is_editing());
    assert_eq!(text_of(&w), "Report!");
    assert_eq!(*log.borrow(), vec!["Report!".to_string()]);
    assert_eq!(
        take_focus_request(),
        Some(w.active_id()),
        "focus returns to the display"
    );
    Ok(())
}

#[test]
fn inplace_escape_cancels_and_restores_the_text() -> Result<(), String> {
    let (mut w, log) = inplace("Draft");
    let rect = std_layout(&mut w, 400.0)?;
    let (x, y) = center(rect);
    click(&mut w, rect, x, y);
    focus(&mut w, rect);
    KeyDsl::send(&mut w, rect, &KeyDsl::type_text("xyz"));

    KeyDsl::send(&mut w, rect, &[key(ESCAPE)]);
    assert!(!w.is_editing(), "Esc leaves the editor");
    assert_eq!(text_of(&w), "Draft", "the previous text comes back");
    assert!(log.borrow().is_empty(), "a cancel does not commit");
    assert_eq!(take_focus_request(), Some(w.active_id()));
    Ok(())
}

#[test]
fn inplace_display_is_a_button_named_edit() -> Result<(), String> {
    let (mut w, _log) = inplace("Título");
    let rect = std_layout(&mut w, 400.0)?;
    let query = A11yQuery::of_widget(&w, rect);
    query.assert_tree_valid()?;
    let node = query
        .by_label("Edit Título")
        .ok_or("no button named \"Edit Título\"")?;
    assert_eq!(node.role, AccessibilityRole::Button);
    assert!(node.is_focusable);
    Ok(())
}

#[test]
fn inplace_matrix_is_idle_in_both_modes() -> Result<(), String> {
    for case in matrix() {
        let (mut w, _log) = inplace("Test text");
        let rect = layout(&mut w, 360.0, case.metrics)?;
        assert_idle(&mut w, rect)?;

        let (x, y) = center(rect);
        click(&mut w, rect, x, y);
        let rect = layout(&mut w, 360.0, case.metrics)?;
        assert_idle(&mut w, rect)?;
    }
    Ok(())
}

/// A page with a 2000 dp scrollable view, the button and the column.
fn scroll_page(state: &ScrollState) -> Box<dyn Widget> {
    let mut long = FlexContainer::col();
    long.style.height = CssValue::Dp(2000.0);
    let view = Md3ScrollView::new(long).with_state(state.clone());
    let mut page = FlexContainer::col();
    // The page has a fixed height (300 dp, the `Frame::draw` frame) so the view
    // scrolls; without it the view would take the content height and not scroll.
    page.style.width = CssValue::Percent(100.0);
    page.style.height = CssValue::Dp(300.0);
    page.add_child(view);
    page.add_child(Md3ScrollToTop::new(state.clone()));
    Box::new(page)
}

fn scroll_view_mut(root: &mut Box<dyn Widget>) -> Result<&mut Md3ScrollView, String> {
    root.children_mut()[0]
        .as_any_mut()
        .downcast_mut::<Md3ScrollView>()
        .ok_or_else(|| "first child is not the scroll view".to_string())
}

fn top_button(root: &dyn Widget) -> Result<&Md3ScrollToTop, String> {
    root.children()[1]
        .as_any()
        .downcast_ref::<Md3ScrollToTop>()
        .ok_or_else(|| "second child is not the button".to_string())
}

/// Frames until settled (the host calls `tick` on every frame).
fn frames_until_idle(root: &mut Box<dyn Widget>) -> Result<(), String> {
    for _ in 0..240 {
        Frame::draw(root, 400.0, 300.0);
        if !root.tick(FRAME) {
            return Ok(());
        }
    }
    Err("the page does not settle".into())
}

#[test]
fn scroll_to_top_appears_after_the_threshold_and_resets_the_offset() -> Result<(), String> {
    let state = ScrollState::new();
    let mut root = scroll_page(&state);
    let _ = Frame::draw(&mut root, 400.0, 300.0);
    assert!(!top_button(root.as_ref())?.is_shown());

    // Below the threshold (400 dp): it stays hidden.
    scroll_view_mut(&mut root)?.scroll_to(200.0);
    frames_until_idle(&mut root)?;
    assert!(
        !top_button(root.as_ref())?.is_shown(),
        "200 dp is below the threshold"
    );

    scroll_view_mut(&mut root)?.scroll_to(900.0);
    frames_until_idle(&mut root)?;
    assert!(
        top_button(root.as_ref())?.is_shown(),
        "900 dp is past the threshold"
    );

    // Clicking the button requests the top; the view applies it on the next frame.
    let frame = Frame::draw(&mut root, 400.0, 300.0);
    let rect = *frame
        .boxes
        .get(&top_button(root.as_ref())?.id())
        .ok_or("the button has no box")?;
    let (x, y) = center(rect);
    let button = root.children_mut()[1].as_mut();
    click(button, rect, x, y);
    assert_eq!(
        state.offset(),
        900.0,
        "the request waits for the next layout"
    );

    frames_until_idle(&mut root)?;
    assert_eq!(scroll_view_mut(&mut root)?.scroll_offset(), 0.0);
    assert_eq!(state.offset(), 0.0);
    assert!(
        !top_button(root.as_ref())?.is_shown(),
        "back at the top, it hides again"
    );
    Ok(())
}

#[test]
fn scroll_to_top_threshold_is_configurable() -> Result<(), String> {
    let state = ScrollState::new();
    let button = Md3ScrollToTop::new(state.clone()).with_threshold(100.0);
    assert_eq!(button.threshold(), 100.0);
    assert_eq!(Md3ScrollToTop::new(state).threshold(), 400.0);
    Ok(())
}

#[test]
fn scroll_to_top_matrix_is_idle() -> Result<(), String> {
    for case in matrix() {
        let state = ScrollState::new();
        let mut button = Md3ScrollToTop::new(state);
        let rect = layout(&mut button, 120.0, case.metrics)?;
        assert_idle(&mut button, rect)?;
    }
    Ok(())
}

fn deferred_page(built: Rc<Cell<u32>>) -> Box<dyn Widget> {
    let mut spacer = FlexContainer::col();
    spacer.style.height = CssValue::Dp(2000.0);
    let deferred = Md3Deferred::new(move || {
        built.set(built.get() + 1);
        let mut col = FlexContainer::col();
        col.style.height = CssValue::Dp(500.0);
        Box::new(col)
    })
    .with_placeholder_height(120.0);
    let mut body = FlexContainer::col();
    body.add_child(spacer);
    body.add_child(deferred);
    let mut view = Md3ScrollView::new(body);
    view.style.width = CssValue::Percent(100.0);
    Box::new(view)
}

#[test]
fn deferred_child_is_built_once_and_only_after_scrolling_into_view() -> Result<(), String> {
    let built = Rc::new(Cell::new(0));
    let mut root = deferred_page(built.clone());
    frames_until_idle(&mut root)?;
    assert_eq!(built.get(), 0, "below the fold: nothing is built");

    scroll_view_mut_root(&mut root)?.scroll_to(1900.0);
    frames_until_idle(&mut root)?;
    assert_eq!(
        built.get(),
        1,
        "built as soon as it intersects the viewport"
    );

    // Scrolling again and repainting does not mount it again.
    scroll_view_mut_root(&mut root)?.scroll_to(0.0);
    frames_until_idle(&mut root)?;
    scroll_view_mut_root(&mut root)?.scroll_to(1900.0);
    frames_until_idle(&mut root)?;
    assert_eq!(built.get(), 1, "the factory runs exactly once");
    Ok(())
}

fn scroll_view_mut_root(root: &mut Box<dyn Widget>) -> Result<&mut Md3ScrollView, String> {
    root.as_any_mut()
        .downcast_mut::<Md3ScrollView>()
        .ok_or_else(|| "root is not the scroll view".to_string())
}

#[test]
fn deferred_matrix_is_idle_before_and_after_mounting() -> Result<(), String> {
    for case in matrix() {
        // Before entering the viewport: not mounted and at rest.
        let mut waiting = deferred_page(Rc::new(Cell::new(0)));
        let rect = layout(waiting.as_mut(), 360.0, case.metrics)?;
        assert_idle(waiting.as_mut(), rect)?;

        // After scrolling to it: mounted once and at rest.
        let built = Rc::new(Cell::new(0));
        let mut root = deferred_page(built.clone());
        // One frame before scrolling: the view only knows the viewport after it.
        Frame::draw(&mut root, 400.0, 300.0);
        scroll_view_mut_root(&mut root)?.scroll_to(1900.0);
        frames_until_idle(&mut root)?;
        assert_eq!(built.get(), 1);
        let rect = layout(root.as_mut(), 360.0, case.metrics)?;
        assert_idle(root.as_mut(), rect)?;
    }
    Ok(())
}

#[test]
fn deferred_placeholder_is_not_exposed_to_accessibility() -> Result<(), String> {
    let built = Rc::new(Cell::new(0));
    let mut root = deferred_page(built);
    let frame = Frame::draw(&mut root, 400.0, 300.0);
    let query = A11yQuery::of_frame(root.as_ref(), &frame);
    query.assert_tree_valid()?;
    // The scroll view itself is a group with scroll state; the
    // placeholder adds no group of its own.
    assert!(query
        .by_role(AccessibilityRole::Group)
        .iter()
        .all(|n| n.scroll.is_some()));
    Ok(())
}

/// A wrapper that shares its child's id and layout node (`Md3Inplace`) is
/// walked as one widget: the child keeps its own box (not its first
/// child's) and the shared id is no duplicate.
#[test]
fn a_wrapper_sharing_its_childs_node_keeps_the_childs_box() -> Result<(), String> {
    let (mut w, _) = inplace("Report");
    let rect = std_layout(&mut w, 400.0)?;
    let (x, y) = center(rect);
    click(&mut w, rect, x, y);
    assert!(w.is_editing());
    let field = w.active_id();
    let mut col = FlexContainer::col();
    col.add_child(w);
    let mut root: Box<dyn Widget> = Box::new(col);
    iron_engine_runtime::observe::clear_faults();
    let frame = Frame::draw(&mut root, 400.0, 300.0);
    let duplicate = iron_engine_runtime::observe::faults()
        .into_iter()
        .any(|f| f.kind == "duplicate_widget_id" && f.message.contains(&format!(" {},", field.0)));
    assert!(!duplicate, "the wrapper and its field are one widget");
    let field_box = frame
        .boxes
        .get(&field)
        .copied()
        .ok_or("no box for the field")?;
    assert!(
        field_box.height >= 40.0 && field_box.width >= 300.0,
        "the field has its own box, not its first child's: {field_box:?}"
    );
    Ok(())
}
