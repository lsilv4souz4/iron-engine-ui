//! "Modal dialog" page: contained focus, Escape and return to the trigger.
use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::page::{keys, Page};
use crate::template::Playground;
use iron_engine_ui::core::test_tag::TestTagExt;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("modal",build_modal_demo,GallerySection::Components,"Overlays","Modal dialog","Contained focus, Escape and return to the trigger.","let state = ModalController::new();\nlet modal = Md3Modal::new(page, form, state.clone());\nstate.open();").with_a11y(keys::OVERLAYS).with_playground(build_modal_playground);

/// Titles offered by the playground.
pub(super) const MODAL_TITLES: [&str; 2] = ["Library dialog", "Confirm action"];

/// Playground stage: an "Open" button under a configured dialog.
pub(super) fn modal_stage(
    title: &str,
    actions: bool,
    light_dismiss: bool,
    required: bool,
) -> Box<dyn Widget> {
    let controller = ModalController::new();
    let open = controller.clone();
    let base = FlexContainer::col().with_child(
        Md3Button::new(tr("Open"), ButtonVariant::Filled).with_on_click(move || open.open()),
    );
    let mut content = FlexContainer::col().with_child(Md3Text::new(tr("Dialog content.")));
    if actions {
        let close = controller.clone();
        content.add_child(
            Md3Button::new(tr("Done"), ButtonVariant::Filled).with_on_click(move || close.close()),
        );
    }
    Box::new(
        Md3Modal::new(base, content, controller)
            .with_title(title)
            .with_size(480.0, 300.0)
            .with_light_dismiss(light_dismiss)
            .with_required_decision(required),
    )
}

/// Playground: title, action button in the dialog and close on outside tap.
pub fn build_modal_playground() -> Box<dyn Widget> {
    let title = Signal::new(0usize);
    let actions = Signal::new(true);
    let dismiss = Signal::new(true);
    let required = Signal::new(false);
    let key = move || {
        (
            title.try_get().unwrap_or(0),
            actions.try_get().unwrap_or(true),
            dismiss.try_get().unwrap_or(true),
            required.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(title, actions, dismiss, required)| {
        modal_stage(
            tr(MODAL_TITLES.get(title).copied().unwrap_or(MODAL_TITLES[0])),
            actions,
            dismiss,
            required,
        )
    })
    .select(tr("Title"), &MODAL_TITLES.map(tr), title)
    .switch(tr("Done button"), actions)
    .switch(tr("Dismiss on outside tap"), dismiss)
    .switch(tr("Required decision"), required)
    .code(move || {
        let (title, actions, dismiss, required) = key();
        let title = MODAL_TITLES.get(title).copied().unwrap_or(MODAL_TITLES[0]);
        let button = if actions {
            "\n// content includes an Md3Button \"Done\" that calls controller.close()"
        } else {
            ""
        };
        format!(
            "let controller = ModalController::new();\nlet modal = Md3Modal::new(base, content, controller.clone())\n    .with_title(\"{title}\")\n    .with_size(480.0, 300.0)\n    .with_light_dismiss({dismiss})\n    .with_required_decision({required});\ncontroller.open();{button}"
        )
    })
    .build()
}

pub fn build_modal_demo() -> Box<dyn Widget> {
    let controller = ModalController::new();
    let open = controller.clone();
    let close = controller.clone();
    let required = ModalController::new();
    let open_required = required.clone();
    let base = FlexContainer::col()
        .with_child(Md3Text::new(
            tr("Tab stays inside the open dialog. It closes with the X, by tapping outside, with Escape or Back, and focus returns to the button."),
        ))
        .with_child(
            Md3Button::new(tr("Open dialog"), ButtonVariant::Filled)
                .with_on_click(move || open.open())
                .with_test_tag("modal.open"),
        )
        .with_child(Md3Text::new(
            tr("Required decision: no X, and tapping outside, Escape or Back do not close it; only the dialog buttons do."),
        ))
        .with_child(
            Md3Button::new(tr("Open terms of use"), ButtonVariant::Tonal)
                .with_on_click(move || open_required.open()),
        );
    let (accept, decline) = (required.clone(), required.clone());
    let terms = FlexContainer::col()
        .with_child(Md3Text::heading(tr("Terms of use")))
        .with_child(Md3Text::new(tr(
            "To continue, accept or decline the terms.",
        )))
        .with_child(
            Md3Button::new(tr("Accept"), ButtonVariant::Filled)
                .with_on_click(move || accept.close()),
        )
        .with_child(
            Md3Button::new(tr("Decline"), ButtonVariant::Text)
                .with_on_click(move || decline.close()),
        );
    let base = Md3Modal::new(base, terms, required)
        .with_title(tr("Terms of use"))
        .with_size(480.0, 300.0)
        .with_required_decision(true);
    // A plain column (no style of its own) gets the dialog spacing from the
    // library: 24 dp insets, 16 dp between blocks and the trailing button
    // aligned to the end.
    let content = FlexContainer::col()
        .with_child(Md3Text::heading(tr("Library dialog")))
        .with_child(Md3Text::new(tr(
            "Title, field and action are spaced by the library: nothing to configure. The field asks for the initial focus (with_autofocus).",
        )))
        .with_child(Md3TextField::new(tr("Name in the dialog")).with_autofocus(true))
        .with_child(
            Md3Button::new(tr("Complete dialog"), ButtonVariant::Filled)
                .with_on_click(move || close.close()),
        );
    Box::new(
        Md3Modal::new(base, content, controller)
            .with_title(tr("Library dialog"))
            .with_size(480.0, 300.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn playground_modal_opens_from_the_stage_button() -> Result<(), String> {
        let mut root = build_modal_playground();
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        let open = button_id(root.as_ref(), "Open").ok_or("Open button")?;
        f.click_id(&mut root, &mut manager, open);
        f.draw(&mut root);
        assert!(f.overlay_text.iter().any(|t| t.text == "Dialog content."));
        Ok(())
    }
}
