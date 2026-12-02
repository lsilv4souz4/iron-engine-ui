//! "Overlays" page: popover and confirmation, notification queue, inline
//! alert, skeleton and UI blocking, and the utilities (in-place edit, scroll
//! to top, deferred mount), composed from the individual demos.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::demos::overlays::bottom_sheet::{sheet_stage, SHEET_TITLES};
use crate::demos::overlays::inline_alert::inline_alert_demo;
use crate::demos::overlays::modal::{modal_stage, MODAL_TITLES};
use crate::demos::overlays::notifications::notifications_demo;
use crate::demos::overlays::popover_confirm::popover_confirm_demo;
use crate::demos::overlays::side_sheet::side_stage;
use crate::demos::overlays::skeleton::skeleton_block_demo;
use crate::demos::overlays::utilities::utilities_demo;
use crate::i18n::tr;
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_SECTION};
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;

pub const PAGE: Page = Page::new("overlays_r9",build_overlays_demo,GallerySection::Components,"Overlays","Popover, confirmation and notifications","Popover, confirmation, notifications, alert, skeleton, UI blocking and in-place editing.","let popover = Md3Popover::new(Md3Button::new(\"Filter\", ButtonVariant::Outlined), filters).with_arrow(true);\nlet toasts = Md3ToastHost::new(NotificationController::new(), page);\nlet alert = Md3InlineAlert::new(Severity::Warning, \"Quota almost full\");").with_a11y(keys::OVERLAYS).with_playground(build_overlays_playground);

/// Overlay components chosen by the playground.
const COMPONENTS: [&str; 3] = ["Modal dialog", "Bottom sheet", "Side sheet"];

/// Playground: one overlay component at a time, with an "Open" button.
pub fn build_overlays_playground() -> Box<dyn Widget> {
    let which = Signal::new(0usize);
    let key = move || which.try_get().unwrap_or(0);
    Playground::new(key, |&which| match which {
        1 => sheet_stage(tr(SHEET_TITLES[0]), true, true),
        2 => side_stage(tr("Filters"), true, true),
        _ => modal_stage(tr(MODAL_TITLES[0]), true, true, false),
    })
    .select(tr("Component"), &COMPONENTS.map(tr), which)
    .code(move || {
        let text = match key() {
            1 => "let sheet = SheetController::new();\nlet view = Md3BottomSheet::modal(base, sheet_content(), sheet.clone())\n    .with_title(\"Item actions\");\nsheet.show();",
            2 => "let sheet = SheetController::new();\nlet view = Md3SideSheet::modal(base, sheet_content(), sheet.clone())\n    .with_title(\"Filters\");\nsheet.show();",
            _ => "let controller = ModalController::new();\nlet modal = Md3Modal::new(base, content, controller.clone())\n    .with_title(\"Library dialog\")\n    .with_size(480.0, 300.0);\ncontroller.open();",
        };
        text.to_string()
    })
    .build()
}

/// A section whose content is an already built demo (a boxed widget).
fn boxed(child: Box<dyn Widget>) -> FlexContainer {
    let mut body = column(GAP_SECTION);
    body.add_child_box(child);
    body
}

/// A column with section headings and the five overlay groups.
pub fn build_overlays_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(tr(
        "Overlays: popover, confirmation, notifications, alert, skeleton, blocking and utilities.",
    )));

    col.add_child(section(
        tr("Popover and confirmation"),
        "",
        boxed(popover_confirm_demo()),
    ));

    col.add_child(section(
        tr("Notifications"),
        "",
        boxed(notifications_demo()),
    ));

    col.add_child(section(tr("Inline alert"), "", boxed(inline_alert_demo())));

    col.add_child(section(
        tr("Skeleton and UI blocking"),
        "",
        boxed(skeleton_block_demo()),
    ));

    col.add_child(section(
        tr("In-place edit, scroll to top and deferred mount"),
        "",
        boxed(utilities_demo()),
    ));

    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn playground_overlay_opens_from_the_stage_button() -> Result<(), String> {
        let mut root = build_overlays_playground();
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
