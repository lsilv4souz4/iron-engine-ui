//! Style by interaction state on the surfaces of this crate (snackbar,
//! toasts, sheets): the panel follows its own slot, and the action areas a
//! surface paints by itself follow the `ToolbarItem` slot. None of them sits
//! under the point the shared contract hovers, so each has its own test on
//! the same terms: no patch, same paint; a patch fades in, settles and goes
//! away.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::notifications::{
    Md3ToastHost, Notification, NotificationController, NotificationDuration,
};
use iron_components::widgets::sheet::{Md3BottomSheet, SheetController, SheetState};
use iron_components::widgets::snackbar::{
    Md3Snackbar, SnackbarController, SnackbarDuration, SnackbarMessage,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::{paint_overlay, render, FRAME_SIZE};
use md3_design::app_style::{FillRole, StateKind, StatePatch, StyleOverride, StyleSlot};
use md3_design::color::Argb;
use state_contract::{linear, Stage};

/// A color no component paints by itself.
const PROBE: Argb = Argb::from_rgb(1, 200, 99);

fn view() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, FRAME_SIZE.0, FRAME_SIZE.1)
}

/// A theme whose `slot` takes the probe color as fill in the state `kind`.
fn probing(slot: StyleSlot, kind: StateKind) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(slot, kind, StatePatch::NONE.fill_color(PROBE));
    theme
}

/// A theme with a state patch on a slot none of these components reads.
fn styled_elsewhere() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_state(
        StyleSlot::Chip,
        StateKind::Hovered,
        StatePatch::NONE.fill(FillRole::Error),
    );
    theme
}

fn probes(prims: &[GpuPrimitiveInstance]) -> Vec<GpuPrimitiveInstance> {
    prims
        .iter()
        .copied()
        .filter(|p| p.bg_color == linear(PROBE))
        .collect()
}

fn settle(root: &mut Box<dyn Widget>) {
    for _ in 0..240 {
        root.tick(0.016);
    }
}

// ---------------------------------------------------------------- snackbar

fn snackbar() -> Md3Snackbar {
    let controller = SnackbarController::new();
    controller.show(
        SnackbarMessage::new("Saved")
            .with_action("Undo")
            .with_dismiss_action()
            .with_duration(SnackbarDuration::Indefinite),
    );
    Md3Snackbar::new(controller)
}

/// The point of the close button: the last 48 dp of the container.
fn snackbar_close(stage: &Stage) -> (f32, f32) {
    (
        stage.rect.x + stage.rect.width - 24.0,
        stage.rect.y + stage.rect.height * 0.5,
    )
}

#[test]
fn a_snackbar_with_no_state_patch_paints_the_same() {
    let (plain, other) = (ThemeManager::default(), styled_elsewhere());
    let mut a = Stage::new(snackbar(), &plain);
    let mut b = Stage::new(snackbar(), &other);
    let (x, y) = snackbar_close(&a);
    for step in 0..3 {
        for stage in [&mut a, &mut b] {
            match step {
                0 => {}
                1 => stage.send(DomEvent::pointer_move(x, y)),
                _ => stage.send(DomEvent::pointer_down(x, y, 0)),
            }
            stage.root.tick(0.016);
        }
        let painted = a.paint_all(&plain);
        assert_eq!(painted, b.paint_all(&other), "step {step}");
        // The surface, and from the hover on the state layer of the button.
        assert_eq!(painted.len(), if step == 0 { 1 } else { 2 }, "step {step}");
    }
}

#[test]
fn a_snackbar_button_takes_the_toolbar_item_state_style() {
    let theme = probing(StyleSlot::ToolbarItem, StateKind::Hovered);
    let mut stage = Stage::new(snackbar(), &theme);
    let rest = stage.paint_all(&theme);
    assert!(probes(&rest).is_empty(), "the probe shows at rest");
    let (x, y) = snackbar_close(&stage);
    stage.send(DomEvent::pointer_move(x, y));
    stage.root.tick(0.016);
    let first = stage.paint_all(&theme);
    assert!(
        probes(&first).is_empty(),
        "no fade: the patch shows at once"
    );
    assert_ne!(first, rest, "the hover changed nothing");
    stage.settle();
    let shown = probes(&stage.paint_all(&theme));
    assert_eq!(shown.len(), 1, "the hovered button shows the patch");
    // The button, not the surface.
    assert!(shown[0].bounds[2] < stage.rect.width * 0.5);
    stage.leave();
    stage.settle();
    assert_eq!(stage.paint_all(&theme), rest, "back at rest");
}

#[test]
fn a_snackbar_takes_a_style_of_its_own() {
    let theme = ThemeManager::default();
    let stage = Stage::new(
        snackbar().with_style(StyleOverride::NONE.fill_color(PROBE)),
        &theme,
    );
    assert_eq!(stage.paint(&theme).bg_color, linear(PROBE));
}

// ------------------------------------------------------------------ toasts

/// A host with one toast (an action and a close button), laid out, with the
/// id and the box of the toast.
fn toast_host(theme: &ThemeManager) -> (Box<dyn Widget>, WidgetId, LayoutRect) {
    let controller = NotificationController::new();
    controller.show(
        Notification::info("Saved")
            .with_action_label("Undo")
            .with_duration(NotificationDuration::Indefinite),
    );
    let mut root: Box<dyn Widget> = Box::new(Md3ToastHost::new(controller, FlexContainer::col()));
    let rendered = render(&mut root, theme);
    settle(&mut root);
    let hit = rendered
        .hits
        .iter()
        .find(|h| h.z_layer == 10)
        .expect("the toast has a hit box");
    (root, hit.id, hit.rect)
}

/// The point of the close button of a toast: its last 48 dp, at the top.
fn toast_close(toast: LayoutRect) -> (f32, f32) {
    (toast.x + toast.width - 24.0, toast.y + 24.0)
}

#[test]
fn a_toast_with_no_state_patch_paints_the_same() {
    let (plain, other) = (ThemeManager::default(), styled_elsewhere());
    let (mut a, id_a, toast) = toast_host(&plain);
    let (mut b, id_b, toast_b) = toast_host(&other);
    assert_eq!(toast, toast_b);
    let (x, y) = toast_close(toast);
    for step in 0..4 {
        for (root, id) in [(&mut a, id_a), (&mut b, id_b)] {
            let event = match step {
                0 => None,
                // Over the toast, over its close button, pressing it.
                1 => Some(DomEvent::pointer_move(toast.x + 4.0, toast.y + 4.0)),
                2 => Some(DomEvent::pointer_move(x, y)),
                _ => Some(DomEvent::pointer_down(x, y, 0)),
            };
            if let Some(event) = event {
                root.dispatch_event_to_target(id, &event, toast);
            }
            root.tick(0.016);
        }
        let painted = paint_overlay(&*a, view(), &plain);
        assert_eq!(painted, paint_overlay(&*b, view(), &other), "step {step}");
        assert_eq!(painted[0].bounds, toast.to_array(), "step {step}");
        assert_eq!(painted.len(), if step < 2 { 1 } else { 2 }, "step {step}");
    }
}

#[test]
fn a_hovered_toast_takes_the_toast_state_style() {
    let theme = probing(StyleSlot::Toast, StateKind::Hovered);
    let (mut root, id, toast) = toast_host(&theme);
    let rest = paint_overlay(&*root, view(), &theme);
    assert!(probes(&rest).is_empty(), "the probe shows at rest");
    root.dispatch_event_to_target(
        id,
        &DomEvent::pointer_move(toast.x + 4.0, toast.y + 4.0),
        toast,
    );
    root.tick(0.016);
    let first = paint_overlay(&*root, view(), &theme);
    assert!(
        probes(&first).is_empty(),
        "no fade: the patch shows at once"
    );
    assert_ne!(first, rest, "the hover changed nothing");
    settle(&mut root);
    let shown = probes(&paint_overlay(&*root, view(), &theme));
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].bounds, toast.to_array());
    root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::PointerLeave), toast);
    settle(&mut root);
    assert_eq!(paint_overlay(&*root, view(), &theme), rest, "back at rest");
}

#[test]
fn a_toast_button_takes_the_toolbar_item_state_style() {
    let theme = probing(StyleSlot::ToolbarItem, StateKind::Hovered);
    let (mut root, id, toast) = toast_host(&theme);
    let rest = paint_overlay(&*root, view(), &theme);
    assert!(probes(&rest).is_empty(), "the probe shows at rest");
    let (x, y) = toast_close(toast);
    root.dispatch_event_to_target(id, &DomEvent::pointer_move(x, y), toast);
    root.tick(0.016);
    let first = paint_overlay(&*root, view(), &theme);
    assert!(
        probes(&first).is_empty(),
        "no fade: the patch shows at once"
    );
    assert_ne!(first, rest, "the hover changed nothing");
    settle(&mut root);
    let shown = probes(&paint_overlay(&*root, view(), &theme));
    assert_eq!(shown.len(), 1, "the hovered button shows the patch");
    assert!(shown[0].bounds[2] < toast.width * 0.5);
    // Over the toast but off the button: the button rests again.
    root.dispatch_event_to_target(
        id,
        &DomEvent::pointer_move(toast.x + 4.0, toast.y + 4.0),
        toast,
    );
    settle(&mut root);
    assert_eq!(paint_overlay(&*root, view(), &theme), rest, "back at rest");
}

// ------------------------------------------------------------------ sheets

/// A standard bottom sheet at its partial detent, laid out and settled.
fn sheet(theme: &ThemeManager, style: StyleOverride) -> Box<dyn Widget> {
    let mut root: Box<dyn Widget> = Box::new(
        Md3BottomSheet::standard(
            FlexContainer::col(),
            FlexContainer::col(),
            SheetController::with_state(SheetState::Partial),
        )
        .with_style(style),
    );
    render(&mut root, theme);
    settle(&mut root);
    root
}

fn handle_point(root: &dyn Widget) -> (f32, f32) {
    let sheet = root
        .as_any()
        .downcast_ref::<Md3BottomSheet>()
        .expect("a bottom sheet");
    let handle = sheet.handle_rect(view());
    (
        handle.x + handle.width * 0.5,
        handle.y + handle.height * 0.5,
    )
}

fn panel_of(root: &dyn Widget) -> LayoutRect {
    root.as_any()
        .downcast_ref::<Md3BottomSheet>()
        .expect("a bottom sheet")
        .panel_rect(view())
}

#[test]
fn a_sheet_with_no_state_patch_paints_the_same() {
    let (plain, other) = (ThemeManager::default(), styled_elsewhere());
    let mut a = sheet(&plain, StyleOverride::NONE);
    let mut b = sheet(&other, StyleOverride::NONE);
    let (x, y) = handle_point(&*a);
    for step in 0..4 {
        for root in [&mut a, &mut b] {
            let event = match step {
                0 => None,
                // Over the handle, pressing it, dragging the sheet down.
                1 => Some(DomEvent::pointer_move(x, y)),
                2 => Some(DomEvent::pointer_down(x, y, 0)),
                _ => Some(DomEvent::pointer_move(x, y + 60.0)),
            };
            if let Some(event) = event {
                root.handle_event(&event, view());
            }
            root.tick(0.016);
        }
        let painted = paint_overlay(&*a, view(), &plain);
        assert_eq!(painted, paint_overlay(&*b, view(), &other), "step {step}");
        assert_eq!(painted[0].bounds, panel_of(&*a).to_array(), "step {step}");
    }
}

#[test]
fn a_dragged_sheet_fades_to_the_dragged_style_and_back() {
    for instance in [false, true] {
        let (theme, style) = if instance {
            (
                ThemeManager::default(),
                StyleOverride::NONE.dragged(StatePatch::NONE.fill_color(PROBE)),
            )
        } else {
            (
                probing(StyleSlot::Sheet, StateKind::Dragged),
                StyleOverride::NONE,
            )
        };
        let mut root = sheet(&theme, style);
        let rest = paint_overlay(&*root, view(), &theme);
        assert!(probes(&rest).is_empty(), "the probe shows at rest");
        let (x, y) = handle_point(&*root);
        root.handle_event(&DomEvent::pointer_down(x, y, 0), view());
        root.handle_event(&DomEvent::pointer_move(x, y + 60.0), view());
        root.tick(0.016);
        let first = paint_overlay(&*root, view(), &theme);
        assert!(
            probes(&first).is_empty(),
            "no fade: the patch shows at once"
        );
        assert_ne!(
            first[0].bg_color, rest[0].bg_color,
            "the drag changed nothing"
        );
        settle(&mut root);
        let painted = paint_overlay(&*root, view(), &theme);
        assert_eq!(painted[0].bounds, panel_of(&*root).to_array());
        assert_eq!(painted[0].bg_color, linear(PROBE), "instance {instance}");
        root.handle_event(&DomEvent::pointer_up(x, y + 60.0, 0), view());
        settle(&mut root);
        let painted = paint_overlay(&*root, view(), &theme);
        assert_eq!(painted[0].bg_color, rest[0].bg_color, "back at rest");
        assert!(probes(&painted).is_empty());
    }
}

#[test]
fn the_sheet_handle_takes_the_toolbar_item_state_style() {
    let theme = probing(StyleSlot::ToolbarItem, StateKind::Hovered);
    let mut root = sheet(&theme, StyleOverride::NONE);
    let rest = paint_overlay(&*root, view(), &theme);
    assert!(probes(&rest).is_empty(), "the probe shows at rest");
    let (x, y) = handle_point(&*root);
    root.handle_event(&DomEvent::pointer_move(x, y), view());
    root.tick(0.016);
    let first = paint_overlay(&*root, view(), &theme);
    assert!(
        probes(&first).is_empty(),
        "no fade: the patch shows at once"
    );
    assert_ne!(first, rest, "the hover changed nothing");
    settle(&mut root);
    let shown = probes(&paint_overlay(&*root, view(), &theme));
    assert_eq!(shown.len(), 1, "the hovered handle shows the patch");
    assert!(shown[0].bounds[2] < panel_of(&*root).width * 0.5);
    root.handle_event(&DomEvent::pointer_move(x, y - 300.0), view());
    settle(&mut root);
    assert_eq!(paint_overlay(&*root, view(), &theme), rest, "back at rest");
}
