//! Loading skeleton (`Md3Skeleton`) and UI blocking (`Md3BlockUi`) page.
//! It only composes public library APIs.
//!
//! The page opens at rest (zero frames): the shimmer and the block start off
//! and the buttons turn them on, as in a real load.

use std::cell::Cell;
use std::rc::Rc;

use crate::demos::common::page;
use crate::i18n::tr;
use crate::presentation::Label;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::prelude::{ButtonVariant, Md3Button};
use iron_engine_ui::widgets::{Md3BlockUi, Md3Skeleton};

/// Skeletons for text, a list item and a rectangle, and a block with a
/// message. The shimmer only animates while "loading" is on and the skeleton
/// is on screen.
pub fn skeleton_block_demo() -> Box<dyn Widget> {
    let mut col = page();

    let loading = Rc::new(Cell::new(false));
    let toggle = loading.clone();
    col.add_child(
        Md3Button::new(tr("Toggle loading"), ButtonVariant::Tonal)
            .with_on_click(move || toggle.set(!toggle.get())),
    );
    col.add_child(Label::new(tr("Text (3 lines)")));
    col.add_child(Md3Skeleton::text(3).with_running_flag(loading.clone()));
    col.add_child(Label::new(tr("List item")));
    col.add_child(Md3Skeleton::list_item().with_running_flag(loading));
    col.add_child(Label::new(tr("Image (200 × 96 dp rectangle, no shimmer)")));
    col.add_child(Md3Skeleton::rect(200.0, 96.0).with_animation(false));

    col.add_child(Label::new(tr("Content blocked while saving")));
    let blocked = Signal::new(false);
    let flip = blocked;
    col.add_child(
        Md3Button::new(tr("Toggle block"), ButtonVariant::Tonal)
            .with_on_click(move || flip.set(!flip.get())),
    );
    col.add_child(
        Md3BlockUi::new(Md3Button::new(tr("Save changes"), ButtonVariant::Filled))
            .with_blocked(blocked)
            .with_message(tr("Saving...")),
    );
    col.add_child(Md3Button::new(tr("No block"), ButtonVariant::Outlined));
    Box::new(col)
}
