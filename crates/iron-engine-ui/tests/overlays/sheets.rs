//! Bottom and side sheets and
//! modal dialog. Escape closes modal sheets, `Dialog` role only on modal and
//! idleness after settling.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3BottomSheet, Md3Button, Md3Modal, Md3SideSheet, ModalController, SheetController, SheetState,
};

const W: f32 = 400.0;
const H: f32 = 600.0;

fn rect() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, W, H)
}

fn focus(w: &mut dyn Widget) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), rect());
}

fn base() -> Md3Button {
    Md3Button::new("Background", ButtonVariant::Outlined)
}

#[test]
fn modal_bottom_sheet_escape_hides_and_standard_keeps_base() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Partial);
    let mut sheet = Md3BottomSheet::modal(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        controller.clone(),
    );
    std_layout(&mut sheet, W)?;
    focus(&mut sheet);
    sheet.handle_event(&key(ESCAPE), rect());
    assert_eq!(
        controller.state(),
        SheetState::Hidden,
        "Escape closes the modal sheet"
    );

    let standard_controller = SheetController::with_state(SheetState::Partial);
    let standard = Md3BottomSheet::standard(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        standard_controller.clone(),
    );
    assert!(!standard.is_modal(), "the default sheet is not modal");
    Ok(())
}

/// Motion trace: opening a hidden modal sheet slides it up through
/// intermediate heights. The layout of the click used to snap it to the
/// target (the "first measurement" rule ran on every opening).
#[test]
fn hidden_bottom_sheet_opens_through_intermediate_heights() -> Result<(), String> {
    let controller = SheetController::new();
    let mut sheet = Md3BottomSheet::modal(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        controller.clone(),
    );
    std_layout(&mut sheet, W)?;
    assert_eq!(sheet.current_height(), 0.0);
    controller.show();
    std_layout(&mut sheet, W)?;
    assert_eq!(sheet.current_height(), 0.0, "the layout does not snap");
    let mut heights = Vec::new();
    for _ in 0..120 {
        let active = sheet.tick(1.0 / 60.0);
        heights.push(sheet.current_height());
        if !active {
            break;
        }
    }
    let target = heights.last().copied().unwrap_or(0.0);
    assert!(target > 100.0, "settles open: {target}");
    let between = heights
        .iter()
        .filter(|h| **h > 0.0 && **h < target * 0.98)
        .count();
    assert!(between >= 5, "{between} intermediate frames");
    let max_step = heights
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(heights.first().copied().unwrap_or(0.0), f32::max);
    assert!(
        max_step < target * 0.3,
        "largest step {max_step} of {target}"
    );
    Ok(())
}

/// A sheet created open still starts settled (no animation on its first layout).
#[test]
fn bottom_sheet_created_open_starts_settled() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Partial);
    let mut sheet = Md3BottomSheet::modal(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        controller,
    );
    std_layout(&mut sheet, W)?;
    let h = sheet.current_height();
    assert!(h > 100.0, "{h}");
    assert!(!sheet.tick(1.0 / 60.0), "already at rest");
    Ok(())
}

#[test]
fn bottom_sheet_modal_has_dialog_role_and_title_label() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Partial);
    let mut sheet = Md3BottomSheet::modal(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        controller,
    )
    .with_title("Options");
    let r = std_layout(&mut sheet, W)?;
    let q = A11yQuery::of_widget(&sheet, r);
    let dialog = q
        .by_role(AccessibilityRole::Dialog)
        .first()
        .copied()
        .ok_or("modal sheet has no Dialog role")?;
    assert_eq!(dialog.label.as_deref(), Some("Options"));
    Ok(())
}

#[test]
fn side_sheet_modal_escape_closes_and_exposes_close_button() -> Result<(), String> {
    let controller = SheetController::with_state(SheetState::Expanded);
    let mut sheet = Md3SideSheet::modal(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        controller.clone(),
    )
    .with_title("Details")
    .with_close_button(true);
    let r = std_layout(&mut sheet, W)?;
    let q = A11yQuery::of_widget(&sheet, r);
    assert!(
        !q.by_role(AccessibilityRole::Dialog).is_empty(),
        "modal side sheet is a Dialog"
    );
    assert!(
        q.by_role(AccessibilityRole::Button)
            .iter()
            .any(|n| n.label.is_some()),
        "close button is labeled"
    );
    focus(&mut sheet);
    sheet.handle_event(&key(ESCAPE), rect());
    assert_eq!(controller.state(), SheetState::Hidden);
    Ok(())
}

#[test]
fn modal_dialog_opens_with_dialog_role_and_closes_by_controller() -> Result<(), String> {
    let controller = ModalController::new();
    let mut modal = Md3Modal::new(
        base(),
        Md3Button::new("Confirm", ButtonVariant::Filled),
        controller.clone(),
    )
    .with_title("Delete item");
    controller.open();
    let r = std_layout(&mut modal, W)?;
    assert!(modal.is_visible(), "open shows the dialog");
    let q = A11yQuery::of_widget(&modal, r);
    let dialog = q
        .by_role(AccessibilityRole::Dialog)
        .first()
        .copied()
        .ok_or("dialog has no Dialog role")?;
    assert_eq!(dialog.label.as_deref(), Some("Delete item"));
    controller.close();
    assert!(!controller.is_open());
    Ok(())
}

#[test]
fn sheets_and_modal_are_idle_once_settled() -> Result<(), String> {
    let mut bottom = Md3BottomSheet::standard(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        SheetController::with_state(SheetState::Hidden),
    );
    assert_idle(&mut bottom, rect())?;
    let mut side = Md3SideSheet::standard(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        SheetController::with_state(SheetState::Hidden),
    );
    assert_idle(&mut side, rect())
}

/// A standard sheet lies over the end of its page: assistive technology
/// reads the page, then the handle, then the content, and an action on the
/// handle still reaches the sheet.
#[test]
fn standard_sheet_reads_the_page_before_its_handle() -> Result<(), String> {
    use iron_engine_ui::core::accessibility::{AccessibilityTree, AccessibilityTreeBuild};
    let controller = SheetController::with_state(SheetState::Partial);
    let mut sheet = Md3BottomSheet::standard(
        base(),
        Md3Button::new("Content", ButtonVariant::Filled),
        controller.clone(),
    );
    std_layout(&mut sheet, W)?;
    let tree = AccessibilityTree::build_from_tree(&sheet, &Default::default());
    let mut order = Vec::new();
    let mut open = vec![sheet.id()];
    while let Some(id) = open.pop() {
        if let Some(node) = tree.nodes.get(&id) {
            if node.role == AccessibilityRole::Button {
                order.push(id);
            }
        }
        open.extend(tree.children.get(&id).into_iter().flatten().rev());
    }
    let handle = sheet.handle_id();
    assert_eq!(order.len(), 3, "{order:?}");
    assert_eq!(order[1], handle);
    assert_eq!(
        tree.nodes[&order[0]].label.as_deref(),
        Some("Background"),
        "the page comes first"
    );
    assert_eq!(tree.virtual_owners.get(&handle), Some(&sheet.id()));
    sheet.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target: handle,
            activate: true,
        }),
        rect(),
    );
    assert_ne!(controller.state(), SheetState::Partial);
    Ok(())
}
