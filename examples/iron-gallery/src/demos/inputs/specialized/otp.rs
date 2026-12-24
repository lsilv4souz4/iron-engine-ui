//! OTP field page (`Md3OtpField`). Only composes the library's public APIs.
//! The field does not animate at rest.

use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use crate::template::{column, section, GAP_SECTION};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::Md3OtpField;

/// A 6-digit code (shows the code when complete) and a masked PIN.
pub fn otp_demo() -> Box<dyn Widget> {
    let mut col = column(GAP_SECTION);

    let status = Label::new(tr("Type the 6-digit code; pasting spreads the digits."));
    let text = status.signal();
    col.add_child(section(
        tr("Two-step verification (6 digits)"),
        "",
        crate::demos::common::wide_control(Md3OtpField::new(6).with_on_complete(move |code| {
            text.set(format!("{}: {code}", tr("Complete code")));
        })),
    ));

    let text = status.signal();
    col.add_child(section(
        tr("Masked PIN (4 boxes)"),
        "",
        Md3OtpField::new(4)
            .with_mask(true)
            .with_on_change(move |code| {
                let n = code.chars().count();
                text.set(if is_pt() {
                    format!("PIN com {n} caractere(s)")
                } else {
                    format!("PIN with {n} character(s)")
                });
            }),
    ));

    col.add_child(status);
    Box::new(col)
}
