//! Dialogs and bottom sheets.
//!
//! * A dialog opened from inside a modal sheet, while sitting deeper in the
//!   tree, takes the pointer (its buttons, the scrim), Escape and the focus.
//! * A dialog too small for its content grows to the content within the
//!   window instead of scrolling it behind a frame.
//! * A plain column handed to `Md3Modal` gets the Material 3 dialog spacing.
//! * The bottom sheet moves with a drag on the handle and on the body, even
//!   over a list that takes presses; a tap still clicks the item.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::support;
use crate::support::widgets::hit_at;
use support::*;

use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    ListItem, Md3BottomSheet, Md3List, Md3Modal, ModalController, SheetController, SheetState,
};
use std::cell::Cell;
use std::rc::Rc;

const W: f32 = 800.0;
const H: f32 = 600.0;

/// Ticks and draws until the tree rests.
fn settle(root: &mut Box<dyn Widget>) -> Frame {
    Frame::draw(root, W, H);
    for _ in 0..600 {
        if !root.tick(FRAME) {
            break;
        }
        Frame::draw(root, W, H);
    }
    Frame::draw(root, W, H)
}

/// A point just inside the glyphs of the overlay text `text`.
fn text_at(f: &Frame, text: &str) -> (f32, f32) {
    let t = f
        .overlay_text
        .iter()
        .find(|t| t.text.as_ref() == text)
        .unwrap_or_else(|| panic!("text {text} on the overlay"));
    (t.x + 4.0, t.baseline_y - 4.0)
}

struct Pointer {
    manager: InteractionManager,
}

impl Pointer {
    fn new(touch: bool) -> Self {
        let mut manager = InteractionManager::new();
        manager.touch_input = touch;
        Self { manager }
    }
    fn down(&mut self, root: &mut Box<dyn Widget>, f: &Frame, x: f32, y: f32) {
        self.manager
            .on_pointer_down(LogicalPoint::new(x, y), 0, &f.hits, root, &f.boxes);
    }
    fn moved(&mut self, root: &mut Box<dyn Widget>, f: &Frame, x: f32, y: f32) {
        self.manager
            .on_cursor_moved(LogicalPoint::new(x, y), &f.hits, root, &f.boxes);
    }
    fn up(&mut self, root: &mut Box<dyn Widget>, f: &Frame, x: f32, y: f32) {
        self.manager
            .on_pointer_up(LogicalPoint::new(x, y), 0, &f.hits, root, &f.boxes);
    }
    fn click(&mut self, root: &mut Box<dyn Widget>, f: &Frame, x: f32, y: f32) {
        self.down(root, f, x, y);
        self.up(root, f, x, y);
    }
    /// Presses at (x, y) and moves the pointer `dy` dp down in steps (negative: up).
    fn drag(&mut self, root: &mut Box<dyn Widget>, f: &Frame, x: f32, y: f32, dy: f32) {
        self.down(root, f, x, y);
        for i in 1..=10 {
            self.moved(root, f, x, y + dy * i as f32 / 10.0);
            root.tick(FRAME);
        }
    }
    fn key(&mut self, root: &mut Box<dyn Widget>, f: &Frame, code: u32) {
        self.manager
            .dispatch_keyboard_event(&key(code), root, &f.hits, &f.boxes);
    }
    fn focus(&mut self, root: &mut Box<dyn Widget>, f: &Frame) -> Option<WidgetId> {
        self.manager
            .reconcile_keyboard_focus(root, &f.hits, &f.boxes);
        self.manager.focused_widget
    }
}

fn center_of(f: &Frame, id: WidgetId) -> (f32, f32) {
    let r = f.boxes[&id];
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

// ------------------------------------------------------------------ stacking

struct Stack {
    root: Box<dyn Widget>,
    sheet: SheetController,
    confirm: ModalController,
    cancel: WidgetId,
    delete: WidgetId,
}

/// A modal sheet whose "Delete…" opens a confirmation dialog that wraps the
/// page under the sheet (deeper in the tree, opened later).
fn stack() -> Stack {
    let sheet = SheetController::new();
    let confirm = ModalController::new();
    let page = Md3Button::new("Page", ButtonVariant::Outlined);
    let cancel = Md3Button::new("Cancel", ButtonVariant::Text);
    let delete = Md3Button::new("Delete", ButtonVariant::Filled);
    let (cancel_id, delete_id) = (cancel.id, delete.id);
    let (c1, c2) = (confirm.clone(), confirm.clone());
    let question = FlexContainer::col()
        .with_child(Md3Text::new("Delete this item? This cannot be undone."))
        .with_child(
            FlexContainer::row()
                .with_child(cancel.with_on_click(move || c1.close()))
                .with_child(delete.with_on_click(move || c2.close())),
        );
    let dialog = Md3Modal::new(page, question, confirm.clone())
        .with_title("Delete item")
        .with_size(320.0, 200.0)
        .with_animated_reveal(false);
    let ask = confirm.clone();
    let actions = FlexContainer::col()
        .with_child(
            Md3Button::new("Delete…", ButtonVariant::Text).with_on_click(move || ask.open()),
        )
        .with_child(Md3Button::new("Share", ButtonVariant::Text));
    let root: Box<dyn Widget> =
        Box::new(Md3BottomSheet::modal(dialog, actions, sheet.clone()).with_title("Actions"));
    Stack {
        root,
        sheet,
        confirm,
        cancel: cancel_id,
        delete: delete_id,
    }
}

#[test]
fn a_dialog_opened_inside_a_modal_sheet_takes_presses_scrim_escape_and_focus() {
    let mut s = stack();
    s.sheet.show();
    settle(&mut s.root);
    s.confirm.open();
    let f = settle(&mut s.root);
    let mut p = Pointer::new(false);
    // Focus lands in the dialog, not in the sheet.
    let focused = p.focus(&mut s.root, &f);
    assert_eq!(
        focused,
        Some(s.cancel),
        "focus goes to the dialog's first action"
    );
    // Its buttons take the press.
    let (x, y) = center_of(&f, s.cancel);
    assert_eq!(
        hit_at(&f, x, y),
        Some(s.cancel),
        "the dialog's button is hit"
    );
    p.click(&mut s.root, &f, x, y);
    assert!(!s.confirm.is_open(), "Cancel closed the dialog");
    assert!(s.sheet.is_open(), "the sheet stayed open");
    // The scrim of the dialog closes it, not the sheet.
    s.confirm.open();
    let f = settle(&mut s.root);
    p.click(&mut s.root, &f, 8.0, 8.0);
    assert!(!s.confirm.is_open(), "a click outside closed the dialog");
    assert!(
        s.sheet.is_open(),
        "the sheet stayed open after the scrim click"
    );
    // Escape closes the dialog first; a second one closes the sheet.
    s.confirm.open();
    let f = settle(&mut s.root);
    p.key(&mut s.root, &f, ESCAPE);
    assert!(!s.confirm.is_open(), "Escape closed the dialog");
    assert!(s.sheet.is_open(), "the sheet stayed open after Escape");
    let f = settle(&mut s.root);
    p.key(&mut s.root, &f, ESCAPE);
    assert!(!s.sheet.is_open(), "the second Escape closed the sheet");
    // The other action is reachable too.
    s.sheet.show();
    settle(&mut s.root);
    s.confirm.open();
    let f = settle(&mut s.root);
    let (x, y) = center_of(&f, s.delete);
    p.click(&mut s.root, &f, x, y);
    assert!(!s.confirm.is_open(), "Delete closed the dialog");
}

// ---------------------------------------------------------------- dialog size

fn spacer(height: f32) -> FlexContainer {
    FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(100.0))
            .with_height(CssValue::Dp(height)),
    )
}

/// Dialog `width` × `height` with a spacer of `content` dp and a button after it.
fn sized_dialog(width: f32, height: f32, content: f32) -> (Box<dyn Widget>, WidgetId) {
    let ok = Md3Button::new("Ok", ButtonVariant::Filled);
    let ok_id = ok.id;
    let controller = ModalController::new();
    controller.open();
    let modal = Md3Modal::new(
        Md3Text::new("Base"),
        FlexContainer::col()
            .with_child(spacer(content))
            .with_child(ok),
        controller,
    )
    .with_size(width, height)
    .with_animated_reveal(false);
    (Box::new(modal), ok_id)
}

fn dialog_height(root: &dyn Widget) -> f32 {
    root.as_any()
        .downcast_ref::<Md3Modal>()
        .expect("modal")
        .dialog_height()
}

#[test]
fn a_dialog_too_small_for_its_content_grows_within_the_window() {
    let (mut root, ok) = sized_dialog(320.0, 200.0, 300.0);
    let f = settle(&mut root);
    let h = dialog_height(root.as_ref());
    assert!(
        h > 300.0,
        "the dialog grew past its 200 dp to fit 300 dp of content: {h}"
    );
    assert!(h <= H - 32.0, "and stays inside the window: {h}");
    // The button is drawn whole inside the dialog and takes a press there.
    let dialog_bottom = (H + h) / 2.0;
    let r = f.boxes[&ok];
    assert!(
        r.y + r.height <= dialog_bottom + 0.5,
        "button {r:?} is inside the dialog (bottom {dialog_bottom})"
    );
    let (x, y) = center_of(&f, ok);
    assert_eq!(hit_at(&f, x, y), Some(ok), "the button is reachable");
    // Content taller than the window: the dialog stops at the window.
    let (mut root, _) = sized_dialog(320.0, 200.0, 1000.0);
    settle(&mut root);
    let h = dialog_height(root.as_ref());
    assert!((h - (H - 32.0)).abs() < 0.5, "capped at the window: {h}");
    // Short content keeps the asked height.
    let (mut root, _) = sized_dialog(320.0, 200.0, 20.0);
    settle(&mut root);
    let h = dialog_height(root.as_ref());
    assert!((h - 200.0).abs() < 0.5, "short content keeps 200 dp: {h}");
}

// ------------------------------------------------------------------- spacing

#[test]
fn a_plain_column_in_a_dialog_gets_the_material_dialog_spacing() {
    let title = Md3Text::heading("Title");
    let field = Md3TextField::new("Name");
    let done = Md3Button::new("Finish", ButtonVariant::Filled);
    let (title_id, field_id, done_id) = (title.id(), field.id(), done.id);
    let controller = ModalController::new();
    controller.open();
    let modal = Md3Modal::new(
        Md3Text::new("Base"),
        FlexContainer::col()
            .with_child(title)
            .with_child(field)
            .with_child(done),
        controller,
    )
    .with_size(480.0, 300.0)
    .with_animated_reveal(false);
    let mut root: Box<dyn Widget> = Box::new(modal);
    let f = settle(&mut root);
    let dialog_x = (W - 480.0) / 2.0;
    let (t, fi, d) = (f.boxes[&title_id], f.boxes[&field_id], f.boxes[&done_id]);
    assert!((t.x - (dialog_x + 24.0)).abs() < 0.5, "24 dp inset: {t:?}");
    assert!(
        fi.y - (t.y + t.height) >= 16.0 - 0.5,
        "16 dp between blocks: {t:?} {fi:?}"
    );
    assert!(
        d.y - (fi.y + fi.height) >= 16.0 - 0.5,
        "16 dp before the action: {fi:?} {d:?}"
    );
    assert!(
        (d.x + d.width - (dialog_x + 480.0 - 24.0)).abs() < 0.5,
        "the action is aligned to the end: {d:?}"
    );
    // A column with a style of its own is left alone.
    let a = Md3Text::new("A");
    let b = Md3Text::new("B");
    let (a_id, b_id) = (a.id(), b.id());
    let controller = ModalController::new();
    controller.open();
    let modal = Md3Modal::new(
        Md3Text::new("Base"),
        FlexContainer::new(FlexDivStyle::col().with_gap(4.0))
            .with_child(a)
            .with_child(b),
        controller,
    )
    .with_size(480.0, 300.0)
    .with_animated_reveal(false);
    let mut root: Box<dyn Widget> = Box::new(modal);
    let f = settle(&mut root);
    let (a, b) = (f.boxes[&a_id], f.boxes[&b_id]);
    assert!(
        (a.x - (dialog_x + 16.0)).abs() < 0.5,
        "own style keeps the 16 dp inset: {a:?}"
    );
    assert!(
        (b.y - (a.y + a.height) - 4.0).abs() < 0.5,
        "own gap kept: {a:?} {b:?}"
    );
}

// ------------------------------------------------------------------ dragging

struct Sheet {
    root: Box<dyn Widget>,
    controller: SheetController,
    list: WidgetId,
    clicks: Rc<Cell<u32>>,
}

/// Modal sheet over a page, with forty list items (taller than the sheet).
fn list_sheet() -> Sheet {
    let controller = SheetController::new();
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    let list = Md3List::new(
        "Songs",
        (1..=40)
            .map(|i| ListItem::new(format!("Track {i}")))
            .collect(),
    )
    .with_on_click(move |_| count.set(count.get() + 1));
    let list_id = list.id();
    let root: Box<dyn Widget> = Box::new(Md3BottomSheet::modal(
        Md3Text::new("Page"),
        list,
        controller.clone(),
    ));
    Sheet {
        root,
        controller,
        list: list_id,
        clicks,
    }
}

fn sheet_of(root: &dyn Widget) -> &Md3BottomSheet {
    root.as_any()
        .downcast_ref::<Md3BottomSheet>()
        .expect("sheet")
}

fn viewport() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

fn drag_tests(touch: bool) {
    // Handle: pulling up grows the sheet while the pointer moves and lands on
    // Expanded on release.
    let mut s = list_sheet();
    s.controller.show();
    let f = settle(&mut s.root);
    let partial = sheet_of(s.root.as_ref()).current_height();
    let handle = sheet_of(s.root.as_ref()).handle_rect(viewport());
    let (hx, hy) = (
        handle.x + handle.width / 2.0,
        handle.y + handle.height / 2.0,
    );
    let mut p = Pointer::new(touch);
    p.drag(&mut s.root, &f, hx, hy, -200.0);
    let during = sheet_of(s.root.as_ref()).current_height();
    assert!(
        during > partial + 100.0,
        "touch {touch}: the handle moved the sheet: {partial} -> {during}"
    );
    p.up(&mut s.root, &f, hx, hy - 200.0);
    settle(&mut s.root);
    assert_eq!(
        s.controller.state(),
        SheetState::Expanded,
        "touch {touch}: handle drag up"
    );

    // Body over a list item (which takes the press): the sheet still moves.
    let mut s = list_sheet();
    s.controller.show();
    let f = settle(&mut s.root);
    let partial = sheet_of(s.root.as_ref()).current_height();
    let (ix, iy) = text_at(&f, "Track 3");
    assert_eq!(
        hit_at(&f, ix, iy),
        Some(s.list),
        "the list is under the pointer"
    );
    let mut p = Pointer::new(touch);
    p.drag(&mut s.root, &f, ix, iy, -200.0);
    let during = sheet_of(s.root.as_ref()).current_height();
    assert!(
        during > partial + 100.0,
        "touch {touch}: the body moved the sheet: {partial} -> {during}"
    );
    p.up(&mut s.root, &f, ix, iy - 200.0);
    settle(&mut s.root);
    assert_eq!(
        s.controller.state(),
        SheetState::Expanded,
        "touch {touch}: body drag up"
    );
    assert_eq!(s.clicks.get(), 0, "touch {touch}: a drag is not a click");

    // At the top of the list, pulling down lowers the sheet.
    let f = settle(&mut s.root);
    let expanded = sheet_of(s.root.as_ref()).current_height();
    let (ix, iy) = text_at(&f, "Track 2");
    p.drag(&mut s.root, &f, ix, iy, 150.0);
    let during = sheet_of(s.root.as_ref()).current_height();
    assert!(
        during < expanded - 100.0,
        "touch {touch}: pulling down lowered the sheet: {expanded} -> {during}"
    );
    p.up(&mut s.root, &f, ix, iy + 150.0);
    settle(&mut s.root);
    assert_eq!(
        s.controller.state(),
        SheetState::Partial,
        "touch {touch}: body drag down"
    );

    // A tap on an item still clicks it.
    let f = settle(&mut s.root);
    let (ix, iy) = text_at(&f, "Track 1");
    p.click(&mut s.root, &f, ix, iy);
    assert_eq!(s.clicks.get(), 1, "touch {touch}: a tap clicks the item");
}

#[test]
fn the_bottom_sheet_moves_with_a_pointer_drag_on_the_handle_and_on_the_list() {
    drag_tests(false);
}

#[test]
fn the_bottom_sheet_moves_with_a_touch_drag_on_the_handle_and_on_the_list() {
    drag_tests(true);
}

/// A standard sheet created at Peek steps through its detents with the arrows.
#[test]
fn a_standard_sheet_steps_through_its_detents_with_the_arrow_keys() {
    let controller = SheetController::with_state(SheetState::Peek);
    let sheet = Md3BottomSheet::standard(
        Md3Text::new("Page"),
        Md3Text::new("Details"),
        controller.clone(),
    );
    let id = sheet.id();
    let mut root: Box<dyn Widget> = Box::new(sheet);
    let f = settle(&mut root);
    let mut p = Pointer::new(false);
    p.manager.set_keyboard_focus(Some(id), &mut root, &f.boxes);
    p.key(&mut root, &f, UP);
    assert_eq!(controller.state(), SheetState::Partial);
    p.key(&mut root, &f, UP);
    assert_eq!(controller.state(), SheetState::Expanded);
    p.key(&mut root, &f, DOWN);
    assert_eq!(controller.state(), SheetState::Partial);
}

/// Height of the first widget in the tree that is a `Md3Text` with `text`.
fn page_height(f: &Frame, root: &dyn Widget, text: &str) -> f32 {
    fn find(w: &dyn Widget, text: &str) -> Option<WidgetId> {
        if let Some(t) = w.as_any().downcast_ref::<Md3Text>() {
            if t.text() == text {
                return Some(t.id());
            }
        }
        w.children().iter().find_map(|c| find(c.as_ref(), text))
    }
    let id = find(root, text).expect("page text");
    let tall = f.boxes.get(&id).expect("page box");
    tall.y + tall.height
}

/// A standard sheet is permanent UI at the foot of the window,
/// so the content under it ends above its handle instead of hiding behind it
/// (the last buttons of a page were unreachable in a short window).
#[test]
fn a_standard_sheet_reserves_its_handle_so_the_page_does_not_end_behind_it() {
    let tail = |sheet: Md3BottomSheet| -> (f32, f32) {
        let mut root: Box<dyn Widget> = Box::new(sheet);
        let f = settle(&mut root);
        let panel = sheet_of(root.as_ref()).panel_rect(viewport());
        (page_height(&f, root.as_ref(), "End of page"), panel.y)
    };
    let page = || {
        let mut col = FlexContainer::col();
        col.style.height = CssValue::Percent(100.0);
        col.style.justify_content = Some(iron_engine_ui::layout::JustifyContent::FlexEnd);
        col.add_child(Md3Text::new("End of page"));
        col
    };
    let standard = Md3BottomSheet::standard(
        page(),
        Md3Text::new("Details"),
        SheetController::with_state(SheetState::Peek),
    );
    let (page_end, handle_top) = tail(standard);
    assert!(
        page_end <= handle_top + 0.5,
        "the page ends at {page_end}, the sheet starts at {handle_top}"
    );
    // A modal sheet is closed until opened: the page keeps the whole window.
    let modal = Md3BottomSheet::modal(page(), Md3Text::new("Details"), SheetController::new());
    let (page_end, _) = tail(modal);
    assert!(
        page_end > H - 40.0,
        "the page of a closed modal sheet ends at {page_end}"
    );
}

/// Keyboard reveal under a standard sheet at its peek: the control reached
/// by keyboard ends above the handle, not behind it.
#[test]
fn keyboard_reveal_under_a_standard_sheet_stops_above_its_handle() {
    for state in [SheetState::Peek, SheetState::Partial] {
        reveal_above(state);
    }
}

fn reveal_above(state: SheetState) {
    let mut col = FlexContainer::col();
    let mut last = WidgetId::next();
    let mut first = None;
    for n in 0..30 {
        let b = Md3Button::new(format!("Action {n}"), ButtonVariant::Filled);
        last = b.id();
        first.get_or_insert(last);
        col.add_child(b);
    }
    let scroll = ScrollState::new();
    let sheet = Md3BottomSheet::standard(
        Md3ScrollView::new(col).with_state(scroll.clone()),
        Md3Text::new("Details"),
        SheetController::with_state(state),
    );
    let mut root: Box<dyn Widget> = Box::new(sheet);
    let f = settle(&mut root);
    let first = first.unwrap_or(last);
    assert!(f.boxes[&last].y > H, "the last button starts off screen");
    // The covered room is an inset past the content, not content: the size
    // the state reports (progress bars, "load more") stays the content's.
    let (content_h, inset) = (scroll.content().1, scroll.end_inset());
    if state == SheetState::Partial {
        assert!(inset > 0.0, "{state:?}: the sheet covers the foot");
    }
    assert!(
        (content_h - (f.boxes[&last].y + f.boxes[&last].height - f.boxes[&first].y)).abs() < 1.0,
        "{state:?}: content {content_h} is the buttons' height"
    );
    assert!((scroll.max_offset().1 - (content_h + inset - scroll.viewport().1)).abs() < 0.5);
    assert!(root.request_keyboard_reveal(last));
    let f = settle(&mut root);
    let panel = sheet_of(root.as_ref()).panel_rect(viewport());
    let b = f.boxes[&last];
    assert!(
        b.y + b.height <= panel.y + 0.5,
        "{state:?}: the button ends at {}, the sheet starts at {}",
        b.y + b.height,
        panel.y
    );
}
