//! Password field with a strength meter. Only composes public APIs.

use crate::i18n::tr;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::Md3PasswordField;

/// Sign-up password: three-segment meter, show and hide, and supporting text.
pub fn password_demo() -> Box<dyn Widget> {
    Box::new(
        Md3PasswordField::new(tr("Password")).with_supporting_text(tr(
            "Use 8 or more characters with letters, numbers and symbols.",
        )),
    )
}
