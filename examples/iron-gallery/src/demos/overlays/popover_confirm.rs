//! Anchored popover (`Md3Popover`) by click, hover and controller, with and
//! without an arrow, plus the anchored confirmation.

use crate::demos::common::page;
use crate::i18n::tr;
use crate::presentation::Label;
use iron_engine_ui::core::anchored::{AnchorAlign, AnchorSide, Anchored};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::prelude::{ButtonVariant, Md3Button, Md3Text};
use iron_engine_ui::widgets::{
    ConfirmRequest, Md3ConfirmPopup, Md3Popover, PopoverController, PopoverTrigger,
};

fn filters() -> FlexContainer {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(8.0);
    col.add_child(Md3Text::new(tr("Show only")));
    col.add_child(Md3Button::new(tr("Open items"), ButtonVariant::Tonal));
    col.add_child(Md3Button::new(tr("Closed items"), ButtonVariant::Text));
    col
}

/// Demo page for the anchored overlays: popover and confirmation.
pub fn popover_confirm_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(
        tr("Popover: click opens it and focus moves in; Escape or a click outside closes it and focus returns"),
    ));
    let mut row = FlexContainer::row();
    row.style.gap_col = CssValue::Dp(12.0);
    row.style.justify_content = Some(iron_engine_ui::layout::JustifyContent::FlexStart);
    row.add_child(
        Md3Popover::new(
            Md3Button::new(tr("Filter"), ButtonVariant::Outlined),
            filters(),
        )
        .with_label(tr("Filters"))
        .with_arrow(true),
    );
    row.add_child(
        Md3Popover::new(
            Md3Button::new(tr("Help"), ButtonVariant::Text),
            Md3Text::new(tr("Ctrl+F searches the page")),
        )
        .with_trigger(PopoverTrigger::Hover)
        .with_placement(Anchored::TOOLTIP),
    );
    let controller = PopoverController::new();
    let toggle = controller.clone();
    row.add_child(
        Md3Popover::new(
            Md3Button::new(tr("Details at the side"), ButtonVariant::Tonal)
                .with_on_click(move || toggle.toggle()),
            Md3Text::new(tr("Opened by the controller")),
        )
        .with_trigger(PopoverTrigger::Manual)
        .with_controller(controller)
        .with_side(AnchorSide::End, AnchorAlign::Center)
        .with_arrow(true),
    );
    col.add_child(row);

    col.add_child(Label::new(
        tr("Anchored confirmation: Enter confirms, Escape closes; the destructive action uses the error colors"),
    ));
    let mut row = FlexContainer::row();
    row.style.gap_col = CssValue::Dp(12.0);
    row.style.justify_content = Some(iron_engine_ui::layout::JustifyContent::FlexStart);
    row.add_child(
        Md3ConfirmPopup::new(
            Md3Button::new(tr("Delete draft"), ButtonVariant::Outlined).with_destructive(true),
            ConfirmRequest::new(tr("Delete draft?"), tr("This action cannot be undone."))
                .with_accept_label(tr("Delete"))
                .destructive(),
        )
        .with_arrow(true),
    );
    row.add_child(Md3ConfirmPopup::new(
        Md3Button::new(tr("Archive"), ButtonVariant::Tonal),
        ConfirmRequest::new(
            tr("Archive conversation?"),
            tr("It stays available in search."),
        )
        .with_accept_label(tr("Archive")),
    ));
    col.add_child(row);
    Box::new(col)
}
