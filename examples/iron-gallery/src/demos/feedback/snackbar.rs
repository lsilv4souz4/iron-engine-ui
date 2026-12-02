//! "Snackbar" page: a message queue with action and close.
use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    ButtonVariant, Md3Button, Md3Snackbar, SnackbarController, SnackbarDuration, SnackbarMessage,
    SnackbarResult,
};

const MESSAGE_OPTIONS: [&str; 3] = [
    "File saved",
    "Item moved to trash",
    "Sync finished with warnings; open the log for details.",
];

/// Playground: message, action button and close button. "Open" shows the
/// configured message over the stage, like an overlay screen.
pub fn build_snackbar_playground() -> Box<dyn Widget> {
    let action = Signal::new(false);
    let dismiss = Signal::new(false);
    let message = Signal::new(0usize);
    let key = move || {
        (
            action.try_get().unwrap_or(false),
            dismiss.try_get().unwrap_or(false),
            message.try_get().unwrap_or(0),
        )
    };
    Playground::new(key, |&(action, dismiss, message)| {
        let controller = SnackbarController::new();
        let text = MESSAGE_OPTIONS.get(message).copied().unwrap_or(MESSAGE_OPTIONS[0]);
        let open_controller = controller.clone();
        let open = Md3Button::new(tr("Open"), ButtonVariant::Filled).with_on_click(move || {
            let mut msg = SnackbarMessage::new(tr(text));
            if action {
                msg = msg.with_action(tr("Undo"));
            }
            if dismiss {
                msg = msg.with_dismiss_action();
            }
            open_controller.show(msg);
        });
        let mut col = column(12.0);
        col.add_child(open);
        col.add_child(Md3Snackbar::new(controller));
        Box::new(col)
    })
    .select(tr("Message"), &MESSAGE_OPTIONS.map(tr), message)
    .switch(tr("Action button"), action)
    .switch(tr("Close button"), dismiss)
    .code(move || {
        let (action, dismiss, message) = key();
        let text = MESSAGE_OPTIONS.get(message).copied().unwrap_or(MESSAGE_OPTIONS[0]);
        let mut chain = String::new();
        if action {
            chain.push_str("\n    .with_action(\"Undo\")");
        }
        if dismiss {
            chain.push_str("\n    .with_dismiss_action()");
        }
        format!(
            "let snackbars = SnackbarController::new();\nsnackbars.show(SnackbarMessage::new(\"{text}\"){chain});\nlet view = Md3Snackbar::new(snackbars);"
        )
    })
    .build()
}

pub const PAGE: Page = Page::new("snackbar",build_snackbar_demo,GallerySection::Components,"Overlays","Snackbar","Message queue with action and close, which disappears by itself and returns to rest.","let snackbars = SnackbarController::new();\nsnackbars.set_on_result(|message, result| println!(\"{}: {result:?}\", message.text));\nlet view = Md3Snackbar::new(snackbars.clone());\nsnackbars.show(SnackbarMessage::new(\"Item deleted\").with_action(\"Undo\"));").with_playground(build_snackbar_playground);

pub fn build_snackbar_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "Show messages; they enter a queue and disappear by themselves.",
    ));
    let controller = SnackbarController::new();
    let text = status.signal();
    controller.set_on_result(move |message, result| {
        let how = match result {
            SnackbarResult::ActionPerformed => tr("action performed"),
            SnackbarResult::Dismissed => tr("closed"),
            SnackbarResult::TimedOut => tr("timed out"),
        };
        text.set(format!("\"{}\": {how}", message.text));
    });
    let mut actions = wrap_row(8.0);
    let c = controller.clone();
    actions.add_child(
        Md3Button::new(
            tr("Short message"),
            iron_engine_ui::widgets::ButtonVariant::Tonal,
        )
        .with_on_click(move || c.show(SnackbarMessage::new(tr("File saved")))),
    );
    let c = controller.clone();
    actions.add_child(
        Md3Button::new(
            tr("With action"),
            iron_engine_ui::widgets::ButtonVariant::Tonal,
        )
        .with_on_click(move || {
            c.show(
                SnackbarMessage::new(tr("Item moved to trash"))
                    .with_action(tr("Undo"))
                    .with_dismiss_action(),
            )
        }),
    );
    let c = controller.clone();
    actions.add_child(
        Md3Button::new(tr("Long"), iron_engine_ui::widgets::ButtonVariant::Tonal).with_on_click(
            move || {
                c.show(
                    SnackbarMessage::new(tr(
                        "Sync finished with warnings; open the log for details.",
                    ))
                    .with_duration(SnackbarDuration::Long)
                    .with_dismiss_action(),
                )
            },
        ),
    );
    col.add_child(section(tr("Trigger messages"), "", actions));
    col.add_child(status);
    col.add_child(Md3Snackbar::new(controller));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn playground_open_shows_the_configured_message() -> Result<(), String> {
        let mut root = build_snackbar_playground();
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        let open = button_id(root.as_ref(), "Open").ok_or("Open button")?;
        f.click_id(&mut root, &mut manager, open);
        f.draw(&mut root);
        let shown = f
            .text
            .iter()
            .chain(f.overlay_text.iter())
            .any(|t| t.text.contains("File saved"));
        assert!(shown, "the snackbar shows the message of the playground");
        Ok(())
    }
}
