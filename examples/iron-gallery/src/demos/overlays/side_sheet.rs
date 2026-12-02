//! "Side sheet" page: modal and standard side panels.
use super::bottom_sheet::{sheet_content, SHEET_MODES};
use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::tr;
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{ButtonVariant, Md3Button, Md3SideSheet, Md3Text, SheetController};

pub const PAGE: Page = Page::new("side_sheet",build_side_sheet_demo,GallerySection::Components,"Overlays","Side sheets","Modal and standard side panel, with title, close, scrolling content, 56 dp scrim and Escape.","let sheet = SheetController::new();\nlet view = Md3SideSheet::modal(page, Md3Text::new(\"Filters\"), sheet.clone())\n    .with_title(\"Filters\")\n    .with_width(360.0);\nsheet.show();").with_a11y(keys::OVERLAYS).with_playground(build_side_sheet_playground);

/// Titles offered by the playground.
const SIDE_TITLES: [&str; 2] = ["Filters", "Details"];

/// Playground stage: an "Open" button under the configured side panel.
pub(super) fn side_stage(title: &str, actions: bool, modal: bool) -> Box<dyn Widget> {
    let controller = SheetController::new();
    let open = controller.clone();
    let base = FlexContainer::col().with_child(
        Md3Button::new(tr("Open"), ButtonVariant::Filled).with_on_click(move || open.show()),
    );
    let mut content = FlexContainer::col();
    if actions {
        content.add_child(sheet_content());
    } else {
        content.add_child(Md3Text::new(tr("Panel content.")));
    }
    if modal {
        Box::new(Md3SideSheet::modal(base, content, controller).with_title(title))
    } else {
        Box::new(Md3SideSheet::standard(base, content, controller).with_title(title))
    }
}

/// Playground: title, action list and modal or standard mode.
pub fn build_side_sheet_playground() -> Box<dyn Widget> {
    let title = Signal::new(0usize);
    let actions = Signal::new(true);
    let mode = Signal::new(0usize);
    let key = move || {
        (
            title.try_get().unwrap_or(0),
            actions.try_get().unwrap_or(true),
            mode.try_get().unwrap_or(0),
        )
    };
    Playground::new(key, |&(title, actions, mode)| {
        side_stage(
            tr(SIDE_TITLES.get(title).copied().unwrap_or(SIDE_TITLES[0])),
            actions,
            mode == 0,
        )
    })
    .select(tr("Title"), &SIDE_TITLES.map(tr), title)
    .switch(tr("Action list"), actions)
    .select(tr("Mode"), &SHEET_MODES.map(tr), mode)
    .code(move || {
        let (title, actions, mode) = key();
        let title = SIDE_TITLES.get(title).copied().unwrap_or(SIDE_TITLES[0]);
        let content = if actions {
            "sheet_content()"
        } else {
            "Md3Text::new(\"Panel content.\")"
        };
        let ctor = if mode == 0 {
            "Md3SideSheet::modal"
        } else {
            "Md3SideSheet::standard"
        };
        format!(
            "let sheet = SheetController::new();\nlet view = {ctor}(base, {content}, sheet.clone())\n    .with_title(\"{title}\");\nsheet.show();"
        )
    })
    .build()
}

pub fn build_side_sheet_demo() -> Box<dyn Widget> {
    let modal = SheetController::new();
    let standard = SheetController::new();
    let mut col = page();
    let status = Label::new(tr(
        "Close with the X, Escape, system Back or, on the modal one, by tapping outside.",
    ));
    let mut buttons = wrap_row(8.0);
    let m = modal.clone();
    buttons.add_child(
        Md3Button::new(tr("Filters (modal)"), ButtonVariant::Filled)
            .with_on_click(move || m.show()),
    );
    let s = standard.clone();
    buttons.add_child(
        Md3Button::new(tr("Details (standard)"), ButtonVariant::Tonal)
            .with_on_click(move || s.show()),
    );
    col.add_child(section(tr("Modal and standard side sheet"), "", buttons));
    let text = status.signal();
    col.add_child(status);
    // Thirty filters: taller than the panel, so it scrolls inside.
    let filters = iron_engine_ui::widgets::Md3List::new(
        tr("Filters"),
        (1..=30)
            .map(|i| {
                iron_engine_ui::widgets::ListItem::new(if crate::i18n::is_pt() {
                    format!("Categoria {i}")
                } else {
                    format!("Category {i}")
                })
            })
            .collect(),
    );
    let inner = Md3SideSheet::modal(col, filters, modal)
        .with_title(tr("Filters"))
        .with_on_state_change(move |s| text.set(format!("Side sheet modal: {s:?}")));
    // Panel content keeps the 24 dp side margin of the header.
    let mut details = FlexContainer::col();
    details.style = details.style.with_padding_all(24.0);
    details.add_child(Md3Text::new(tr(
        "Standard panel: the screen below stays interactive.",
    )));
    Box::new(
        Md3SideSheet::standard(inner, details, standard)
            .with_title(tr("Details"))
            .with_width(300.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn playground_side_sheet_opens_from_the_stage_button() -> Result<(), String> {
        let mut root = build_side_sheet_playground();
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        let open = button_id(root.as_ref(), "Open").ok_or("Open button")?;
        let closed_overlay = f.overlay_text.len();
        f.click_id(&mut root, &mut manager, open);
        // The panel slides in: let the opening animation finish.
        for _ in 0..120 {
            root.tick(1.0 / 60.0);
        }
        f.draw(&mut root);
        // The panel draws its overlay (scrim and panel) only once open.
        assert!(f.overlay_text.len() > closed_overlay);
        Ok(())
    }
}
