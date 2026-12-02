//! Notification queue (`NotificationController` + `Md3ToastHost`).
//! Buttons per severity, deduplication by key (×n counter), an error that
//! only closes by hand, a limit of visible toasts and the six stack
//! positions. Hover a toast to pause the timeouts; F6 moves focus to the
//! stack.

use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::widgets::{
    ButtonVariant, Md3Button, Md3ToastHost, Notification, NotificationController, ToastPosition,
};

fn row() -> FlexContainer {
    wrap_row(8.0)
}

fn button(label: &str, on_click: impl Fn() + 'static) -> Md3Button {
    Md3Button::new(label, ButtonVariant::Tonal).with_on_click(on_click)
}

/// Demo page for the notification queue.
pub fn notifications_demo() -> Box<dyn Widget> {
    let controller = NotificationController::new();
    let mut col = page();

    col.add_child(Label::new(tr(
        "Severities: info and success disappear on their own; an error stays until it is closed.",
    )));
    let mut severities = row();
    let c = controller.clone();
    severities.add_child(button(tr("Info"), move || {
        c.show(Notification::info(tr("Sync started")));
    }));
    let c = controller.clone();
    severities.add_child(button(tr("Success"), move || {
        c.show(Notification::success(tr("File saved")).with_title(tr("Ready")));
    }));
    let c = controller.clone();
    severities.add_child(button(tr("Warning"), move || {
        c.show(
            Notification::warning(tr("Storage quota is over 90%")).with_action_label(tr("View")),
        );
    }));
    let c = controller.clone();
    severities.add_child(button(tr("Error"), move || {
        c.show(
            Notification::error(tr("Could not connect to the server"))
                .with_title(tr("Network failure"))
                .with_action(tr("Try again"), || {}),
        );
    }));
    col.add_child(severities);

    col.add_child(Label::new(tr(
        "Deduplication: the same key adds to the counter (×n) instead of stacking.",
    )));
    let mut dedupe = row();
    let c = controller.clone();
    dedupe.add_child(button(tr("Repeated message"), move || {
        c.show(Notification::info(tr("New message received")).with_key("inbox"));
    }));
    let c = controller.clone();
    dedupe.add_child(button(tr("Close all"), move || c.clear()));
    col.add_child(dedupe);

    col.add_child(Label::new(tr("Stack position")));
    let mut positions = row();
    for (label, position) in [
        (tr("Top start"), ToastPosition::TopStart),
        (tr("Top center"), ToastPosition::TopCenter),
        (tr("Top end"), ToastPosition::TopEnd),
        (tr("Bottom start"), ToastPosition::BottomStart),
        (tr("Bottom center"), ToastPosition::BottomCenter),
        (tr("Bottom end"), ToastPosition::BottomEnd),
    ] {
        let c = controller.clone();
        positions.add_child(button(label, move || c.set_position(position)));
    }
    col.add_child(positions);

    col.add_child(Label::new(tr("Visible limit (the rest wait in the queue)")));
    let mut limits = row();
    for max in [1_usize, 3, 5] {
        let c = controller.clone();
        let label = if is_pt() {
            format!("{max} visíveis")
        } else {
            format!("{max} visible")
        };
        limits.add_child(button(&label, move || c.set_max_visible(max)));
    }
    col.add_child(limits);

    Box::new(Md3ToastHost::new(controller, col))
}
