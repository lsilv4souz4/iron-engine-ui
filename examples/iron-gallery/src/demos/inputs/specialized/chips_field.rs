// Demo of the multi-value field: only public APIs.

use crate::i18n::tr;
use crate::presentation::Label;
use crate::template::{column, GAP_SECTION};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::{Md3ChipsField, TextFieldVariant};

pub fn chips_field_demo() -> Box<dyn Widget> {
    let mut col = column(GAP_SECTION);

    col.add_child(Label::new(
        tr("Multi-value field: Enter or comma creates a chip; Backspace on empty text focuses the last chip; Left and Right move between chips; Backspace or Delete removes the focused chip."),
    ));
    col.add_child(
        Md3ChipsField::new(tr("Tags"))
            .with_values(vec!["urgent".to_owned(), "customer".to_owned()])
            .with_max_items(6),
    );
    col.add_child(
        Md3ChipsField::new(tr("Recipients"))
            .with_variant(TextFieldVariant::Filled)
            .with_separators(&[',', ';'])
            .with_max_items(4),
    );
    Box::new(col)
}
