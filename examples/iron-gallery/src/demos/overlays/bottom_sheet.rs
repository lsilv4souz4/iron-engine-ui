//! "Bottom sheet" page: standard and modal bottom sheets.
use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    ButtonVariant, ListItem, ListLeading, Md3BottomSheet, Md3Button, Md3List, Md3Text,
    Md3TextField, SheetController, SheetState,
};
use md3_icons::Md3IconPaths;

pub const PAGE: Page = Page::new("bottom_sheet",build_bottom_sheet_demo,GallerySection::Components,"Overlays","Bottom sheets","Modal and standard bottom sheet, with a draggable handle, scrolling content, scrim, Escape and Back.","let sheet = SheetController::new();\nlet view = Md3BottomSheet::modal(page, Md3Text::new(\"Content\"), sheet.clone())\n    .with_title(\"Actions\")\n    .with_on_state_change(|s| println!(\"{s:?}\"));\nsheet.show();").with_a11y(keys::OVERLAYS).with_playground(build_bottom_sheet_playground);

/// Titles offered by the playground.
pub(super) const SHEET_TITLES: [&str; 2] = ["Item actions", "Share"];
/// Modes offered by the playground (modal or standard).
pub(super) const SHEET_MODES: [&str; 2] = ["Modal", "Standard"];

pub(super) fn sheet_content() -> Md3List {
    Md3List::new(
        tr("Actions"),
        vec![
            ListItem::new(tr("Share")).with_leading(ListLeading::Icon(Md3IconPaths::SHARE)),
            ListItem::new(tr("Edit")).with_leading(ListLeading::Icon(Md3IconPaths::EDIT)),
            ListItem::new(tr("Favorite")).with_leading(ListLeading::Icon(Md3IconPaths::FAVORITE)),
            ListItem::new(tr("Delete")).with_leading(ListLeading::Icon(Md3IconPaths::DELETE)),
        ],
    )
}

/// Playground stage: an "Open" button under the configured sheet.
pub(super) fn sheet_stage(title: &str, actions: bool, modal: bool) -> Box<dyn Widget> {
    let controller = SheetController::new();
    let open = controller.clone();
    let base = FlexContainer::col().with_child(
        Md3Button::new(tr("Open"), ButtonVariant::Filled).with_on_click(move || open.show()),
    );
    let mut content = FlexContainer::col();
    if actions {
        content.add_child(sheet_content());
    } else {
        content.add_child(Md3Text::new(tr("Sheet content.")));
    }
    if modal {
        Box::new(Md3BottomSheet::modal(base, content, controller).with_title(title))
    } else {
        Box::new(Md3BottomSheet::standard(base, content, controller).with_title(title))
    }
}

/// Playground: title, list content and modal or standard mode.
pub fn build_bottom_sheet_playground() -> Box<dyn Widget> {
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
        sheet_stage(
            tr(SHEET_TITLES.get(title).copied().unwrap_or(SHEET_TITLES[0])),
            actions,
            mode == 0,
        )
    })
    .select(tr("Title"), &SHEET_TITLES.map(tr), title)
    .switch(tr("Action list"), actions)
    .select(tr("Mode"), &SHEET_MODES.map(tr), mode)
    .code(move || {
        let (title, actions, mode) = key();
        let title = SHEET_TITLES.get(title).copied().unwrap_or(SHEET_TITLES[0]);
        let content = if actions {
            "sheet_content()"
        } else {
            "Md3Text::new(\"Sheet content.\")"
        };
        let ctor = if mode == 0 {
            "Md3BottomSheet::modal"
        } else {
            "Md3BottomSheet::standard"
        };
        format!(
            "let sheet = SheetController::new();\nlet view = {ctor}(base, {content}, sheet.clone())\n    .with_title(\"{title}\");\nsheet.show();"
        )
    })
    .build()
}

/// Forty items: taller than the sheet, so it scrolls inside.
fn long_list() -> Md3List {
    Md3List::new(
        tr("Songs"),
        (1..=40)
            .map(|i| {
                ListItem::new(if is_pt() {
                    format!("Faixa {i}")
                } else {
                    format!("Track {i}")
                })
                .with_leading(ListLeading::Icon(Md3IconPaths::FAVORITE_BORDER))
            })
            .collect(),
    )
}

pub fn build_bottom_sheet_demo() -> Box<dyn Widget> {
    let modal = SheetController::new();
    let long = SheetController::new();
    let draft_sheet = SheetController::new();
    let draft = Signal::new(String::new());
    let standard = SheetController::with_state(SheetState::Peek);
    let mut col = page();
    let status = Label::new(tr(
        "Drag the handle or the body, use the arrow keys or click the handle.",
    ));
    // Standard sheet with three detents: the page stays interactive and the
    // sheet is the place's detail panel (a map app). Buttons, the handle, a
    // drag on the body and the arrow keys all move it.
    let mut detents = wrap_row(8.0);
    for (label, state) in [
        (tr("Collapsed"), SheetState::Peek),
        (tr("Half"), SheetState::Partial),
        (tr("Full"), SheetState::Expanded),
    ] {
        let s = standard.clone();
        detents.add_child(
            Md3Button::new(label, ButtonVariant::Outlined)
                .with_on_click(move || s.set_state(state)),
        );
    }
    col.add_child(section(
        tr("Standard bottom sheet (at the bottom)"),
        tr("Three detents: collapsed (handle only), half and full. Drag the handle or the list, or use the arrow keys with the handle focused; when open, the sheet covers part of the page."),
        detents,
    ));
    let mut buttons = wrap_row(8.0);
    let m = modal.clone();
    buttons.add_child(
        Md3Button::new(tr("Open modal"), ButtonVariant::Filled).with_on_click(move || m.show()),
    );
    let l = long.clone();
    buttons.add_child(
        Md3Button::new(tr("Long list"), ButtonVariant::Tonal).with_on_click(move || l.show()),
    );
    let d = draft_sheet.clone();
    buttons.add_child(
        Md3Button::new(tr("Draft"), ButtonVariant::Tonal).with_on_click(move || d.show()),
    );
    col.add_child(section(
        tr("Modal bottom sheet"),
        tr("Long list: pulling up grows the sheet; at the top of the list, pulling down lowers it; only then does the list scroll."),
        buttons,
    ));
    let text = status.signal();
    let (long_text, standard_text) = (status.signal(), status.signal());
    col.add_child(status);
    // Stacking: the sheet's "Delete…" opens a confirmation dialog that sits
    // deeper in the tree (it wraps the page under the sheet). Opened last,
    // it is on top: drawn, pressed, focused and closed by Escape/Back first.
    // The plain column takes the library's dialog spacing, and the dialog
    // grows to its content when the asked size is too small.
    let confirm = iron_engine_ui::widgets::ModalController::new();
    let (ask, done, cancel) = (confirm.clone(), confirm.clone(), confirm.clone());
    let actions_sheet = modal.clone();
    let mut question = FlexContainer::col();
    question.add_child(Md3Text::new(tr("Delete this item? This cannot be undone.")));
    let mut answers = FlexContainer::row();
    answers.add_child(
        Md3Button::new(tr("Cancel"), ButtonVariant::Text).with_on_click(move || cancel.close()),
    );
    answers.add_child(
        Md3Button::new(tr("Delete"), ButtonVariant::Filled).with_on_click(move || {
            done.close();
            actions_sheet.set_state(SheetState::Hidden);
        }),
    );
    question.add_child(answers);
    let col = iron_engine_ui::widgets::Md3Modal::new(col, question, confirm)
        .with_title(tr("Delete item"))
        .with_size(320.0, 200.0);
    let mut actions = FlexContainer::col();
    actions.add_child(
        Md3Button::new(tr("Delete…"), ButtonVariant::Text).with_on_click(move || ask.open()),
    );
    actions.add_child(sheet_content());
    let inner = Md3BottomSheet::modal(col, actions, modal)
        .with_title(tr("Item actions"))
        .with_on_state_change(move |s| text.set(format!("Sheet modal: {s:?}")));
    // Long content: it scrolls; pulling grows the sheet first, and at the top
    // a pull down lowers it (nested scroll).
    let inner = Md3BottomSheet::modal(inner, long_list(), long)
        .with_title(tr("Songs"))
        .with_on_state_change(move |s| {
            long_text.set(if is_pt() {
                format!("Lista longa: {s:?}")
            } else {
                format!("Long list: {s:?}")
            })
        });
    // Unsaved text: the sheet refuses to close until it is saved or cleared,
    // and says why inside itself (the page behind is under the scrim).
    let saved = draft_sheet.clone();
    let notice = Label::new("");
    let warn = notice.signal();
    let mut form = FlexContainer::col();
    form.style = form.style.with_gap(12.0).with_padding_all(16.0);
    form.add_child(Md3TextField::new(tr("Note")).with_value(draft));
    form.add_child(notice);
    form.add_child(
        Md3Button::new(tr("Save"), ButtonVariant::Filled).with_on_click(move || {
            draft.set(String::new());
            warn.set(String::new());
            saved.set_state(SheetState::Hidden);
        }),
    );
    let inner = Md3BottomSheet::modal(inner, form, draft_sheet)
        .with_title(tr("Draft"))
        .with_confirm_state_change(move |s| {
            let keep = s == SheetState::Hidden && !draft.try_get().unwrap_or_default().is_empty();
            if keep {
                warn.set(tr("There is unsaved text: save or clear it before closing.").to_owned());
            }
            !keep
        });
    // The standard sheet wraps the modals; an open modal still draws and takes
    // presses above it (the library's modal layer).
    Box::new(
        Md3BottomSheet::standard(inner, place_details(), standard)
            .with_title(tr("Place details"))
            .with_partial_height(240.0)
            .with_on_state_change(move |s| standard_text.set(format!("Sheet standard: {s:?}"))),
    )
}

/// Content of the standard sheet: the detail panel of a place, as a map app
/// shows under the map. Real blocks, so each detent reveals more.
fn place_details() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style = col.style.with_gap(8.0).with_padding(0.0, 16.0, 16.0, 16.0);
    col.add_child(Md3Text::heading("Town Square Cafe"));
    col.add_child(Md3Text::new("Open until 10 pm · 4.7 ★ · 300 m"));
    col.add_child(Md3List::new(
        tr("Place details"),
        vec![
            ListItem::new("120 Flower Street").with_leading(ListLeading::Icon(Md3IconPaths::HOME)),
            ListItem::new("Monday to Saturday, 8 am to 10 pm")
                .with_leading(ListLeading::Icon(Md3IconPaths::ACCESS_TIME)),
            ListItem::new("Events this week")
                .with_leading(ListLeading::Icon(Md3IconPaths::CALENDAR_TODAY)),
            ListItem::new("Wi-Fi, outlets, outdoor seating")
                .with_leading(ListLeading::Icon(Md3IconPaths::INFO)),
            ListItem::new("Reviews (128)").with_leading(ListLeading::Icon(Md3IconPaths::FAVORITE)),
            ListItem::new("Photos (42)").with_leading(ListLeading::Icon(Md3IconPaths::FOLDER)),
            ListItem::new("Share place").with_leading(ListLeading::Icon(Md3IconPaths::SHARE)),
        ],
    ));
    col
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn playground_bottom_sheet_opens_from_the_stage_button() -> Result<(), String> {
        let mut root = build_bottom_sheet_playground();
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        let open = button_id(root.as_ref(), "Open").ok_or("Open button")?;
        let closed_overlay = f.overlay_text.len();
        f.click_id(&mut root, &mut manager, open);
        // The sheet slides in: let the opening animation finish.
        for _ in 0..120 {
            root.tick(1.0 / 60.0);
        }
        f.draw(&mut root);
        // The sheet draws its overlay (scrim and panel) only once open.
        assert!(f.overlay_text.len() > closed_overlay);
        Ok(())
    }

    fn open(
        root: &mut Box<dyn Widget>,
        f: &mut Frame,
        m: &mut InteractionManager,
        label: &str,
    ) -> Result<(), String> {
        f.draw(root);
        let id = button_id(root.as_ref(), label).ok_or(label.to_owned())?;
        f.click_id(root, m, id);
        for _ in 0..120 {
            root.tick(1.0 / 60.0);
        }
        *f = Frame::default();
        f.draw(root);
        Ok(())
    }

    /// Drawn and inside its clip (and the 600 dp window): really on screen.
    fn shows(f: &Frame, text: &str) -> bool {
        f.text.iter().chain(&f.overlay_text).any(|t| {
            let [x, y, w, h] = t.clip_bounds;
            t.text.as_ref() == text
                && t.baseline_y > y
                && t.baseline_y < (y + h).min(600.0)
                && t.x >= x
                && t.x < x + w
        })
    }

    #[test]
    fn the_long_list_sheet_opens_with_content_taller_than_it() -> Result<(), String> {
        let mut root = build_bottom_sheet_demo();
        let (mut f, mut m) = (Frame::default(), InteractionManager::new());
        open(&mut root, &mut f, &mut m, "Long list")?;
        assert!(shows(&f, "Track 1"), "the first track is on screen");
        assert!(
            !shows(&f, "Track 40"),
            "the last one is past the panel: it scrolls"
        );
        Ok(())
    }

    #[test]
    fn the_draft_sheet_refuses_to_close_with_unsaved_text() -> Result<(), String> {
        use iron_engine_ui::js::events::{DomEvent, DomEventKind};
        let mut root = build_bottom_sheet_demo();
        let (mut f, mut m) = (Frame::default(), InteractionManager::new());
        open(&mut root, &mut f, &mut m, "Draft")?;
        // Tap the field (its label) so it takes focus.
        let label = f
            .text
            .iter()
            .chain(&f.overlay_text)
            .find(|t| t.text.as_ref() == "Note")
            .map(|t| (t.x + 4.0, t.baseline_y - 4.0))
            .ok_or("Note field")?;
        f.click(
            &mut root,
            &mut m,
            iron_engine_ui::prelude::LogicalPoint::new(label.0, label.1),
        );
        // Type through the focused field (the sheet focuses its content).
        let typed = DomEvent::new(DomEventKind::TextInput("ideia".to_owned()));
        m.dispatch_key_event(&typed, &mut root, &f.boxes);
        // The field writes its text back to the draft signal on its tick.
        for _ in 0..5 {
            root.tick(1.0 / 60.0);
        }
        // Tap outside the sheet (on the scrim), with unsaved text. (Escape
        // in this field clears it first, which makes closing legitimate.)
        f = Frame::default();
        f.draw(&mut root);
        f.click(
            &mut root,
            &mut m,
            iron_engine_ui::prelude::LogicalPoint::new(160.0, 20.0),
        );
        for _ in 0..60 {
            root.tick(1.0 / 60.0);
        }
        // The warning grows the sheet: it is measured after one layout and
        // fits on the next.
        for _ in 0..2 {
            f = Frame::default();
            f.draw(&mut root);
        }
        // The warning wraps at 320 dp: look for a piece of it.
        assert!(
            f.text
                .iter()
                .chain(&f.overlay_text)
                .any(|t| t.text.contains("unsaved")),
            "warned"
        );
        assert!(shows(&f, "Save"), "the sheet stayed open");
        Ok(())
    }

    /// Stacking: the dialog opened from the sheet is on top though it sits
    /// deeper in the tree; Escape closes it first and the sheet stays.
    #[test]
    fn the_confirmation_opened_from_the_sheet_is_on_top() -> Result<(), String> {
        let mut root = build_bottom_sheet_demo();
        let (mut f, mut m) = (Frame::default(), InteractionManager::new());
        open(&mut root, &mut f, &mut m, "Open modal")?;
        let at = f
            .overlay_text
            .iter()
            .find(|t| t.text.as_ref() == "Delete…")
            .map(|t| (t.x + 4.0, t.baseline_y - 4.0))
            .ok_or("Delete…")?;
        f.click(
            &mut root,
            &mut m,
            iron_engine_ui::prelude::LogicalPoint::new(at.0, at.1),
        );
        for _ in 0..120 {
            root.tick(1.0 / 60.0);
        }
        f = Frame::default();
        f.draw(&mut root);
        let dialog_shown = |f: &Frame| {
            f.overlay_text
                .iter()
                .any(|t| t.text.contains("Delete this item"))
        };
        assert!(dialog_shown(&f), "dialog");
        assert!(root.dismiss_active_modal(), "Escape");
        for _ in 0..120 {
            root.tick(1.0 / 60.0);
        }
        f = Frame::default();
        f.draw(&mut root);
        assert!(!dialog_shown(&f), "dialog closed");
        assert!(shows(&f, "Share"), "the sheet stayed open");
        Ok(())
    }
}
