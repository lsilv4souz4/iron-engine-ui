//! Star rating (`Md3Rating`) with whole and half precision, a scale of 10,
//! read-only and disabled.

use crate::i18n::tr;
use crate::template::{column, section, GAP_SECTION};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::{Md3Rating, RatingPrecision};

/// Demo page for `Md3Rating`.
pub fn rating_demo() -> Box<dyn Widget> {
    let mut col = column(GAP_SECTION);
    col.add_child(section(
        tr("Whole (1.0)"),
        "",
        Md3Rating::new(tr("Product rating"), 3.0).with_on_change(|_| {}),
    ));
    col.add_child(section(
        tr("Half star (0.5)"),
        "",
        Md3Rating::new(tr("Movie rating"), 2.5)
            .with_precision(RatingPrecision::Half)
            .with_on_change(|_| {}),
    ));
    col.add_child(section(
        tr("Ten stars"),
        "",
        crate::demos::common::wide(
            Md3Rating::new(tr("Satisfaction"), 7.0)
                .with_max(10)
                .with_on_change(|_| {}),
        ),
    ));
    col.add_child(section(
        tr("Read-only"),
        "",
        Md3Rating::new(tr("Customer average"), 4.5).with_readonly(true),
    ));
    col.add_child(section(
        tr("Disabled"),
        "",
        Md3Rating::new(tr("Unavailable"), 2.0).with_disabled(true),
    ));
    Box::new(col)
}
