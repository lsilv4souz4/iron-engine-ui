//! "Specialized input" page: password, OTP, rating, range sliders, chips
//! field and autocomplete, composed from the demos of this folder.

pub mod autocomplete;
pub mod bezier;
pub mod chips_field;
pub mod otp;
pub mod password;
pub mod range_slider;
pub mod rating;

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::demos::inputs::specialized::autocomplete::autocomplete_demo;
use crate::demos::inputs::specialized::chips_field::chips_field_demo;
use crate::demos::inputs::specialized::otp::otp_demo;
use crate::demos::inputs::specialized::password::password_demo;
use crate::demos::inputs::specialized::range_slider::sliders_r9_demo;
use crate::demos::inputs::specialized::rating::rating_demo;
use crate::i18n::tr;
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, text, Playground, GAP_SECTION};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::{Signal, TypeRole};
use iron_engine_ui::widgets::{
    Md3Autocomplete, Md3ChipsField, Md3OtpField, Md3PasswordField, Md3RangeSlider, Md3Rating,
    SuggestionSource,
};

pub const PAGE: Page = Page::new("specialized_inputs",build_specialized_inputs_demo,GallerySection::Components,"Text input","Password, OTP and rating","Password with a strength meter, OTP code, stars, range slider, chips and autocomplete.","let password = Md3PasswordField::new(\"Password\")\n    .with_supporting_text(\"Use 8 or more characters.\");\nlet code = Md3OtpField::new(6);\nlet chips = Md3ChipsField::new(\"Tags\");\nlet search = Md3Autocomplete::new(\"City\");").with_a11y(keys::FIELDS).with_playground(build_specialized_playground);

const COMPONENTS: [&str; 6] = [
    "Password",
    "Code (OTP)",
    "Rating",
    "Range",
    "Chips",
    "Autocomplete",
];

const COUNTRIES: [&str; 4] = ["Brazil", "Canada", "Portugal", "Uruguay"];

/// Playground: one specialized component at a time, chosen in "Component".
pub fn build_specialized_playground() -> Box<dyn Widget> {
    let component = Signal::new(0usize);
    let key = move || component.try_get().unwrap_or(0);
    Playground::new(key, |&component| specialized_stage(component))
        .select(tr("Component"), &COMPONENTS.map(tr), component)
        .code(move || specialized_code(key()).to_string())
        .build()
}

/// Builds the chosen component (index into `COMPONENTS`).
fn specialized_stage(component: usize) -> Box<dyn Widget> {
    match component {
        0 => Box::new(
            Md3PasswordField::new(tr("Password")).with_supporting_text(tr(
                "Use 8 or more characters with letters, numbers and symbols.",
            )),
        ),
        1 => Box::new(Md3OtpField::new(6)),
        2 => Box::new(Md3Rating::new(tr("Product rating"), 3.0)),
        3 => Box::new(
            Md3RangeSlider::new(tr("Price"), 0.0, 1000.0, (150.0, 700.0))
                .with_thumb_labels(tr("Minimum price"), tr("Maximum price")),
        ),
        4 => Box::new(
            Md3ChipsField::new(tr("Tags"))
                .with_values(vec!["urgent".to_owned(), "customer".to_owned()])
                .with_max_items(6),
        ),
        _ => Box::new(
            Md3Autocomplete::new(tr("Country"))
                .with_delay_ms(150)
                .with_source(SuggestionSource::from_list(COUNTRIES)),
        ),
    }
}

/// Rust code equivalent to the chosen component.
fn specialized_code(component: usize) -> &'static str {
    match component {
        0 => "let password = Md3PasswordField::new(\"Password\")\n    .with_supporting_text(\"Use 8 or more characters with letters, numbers and symbols.\");",
        1 => "let code = Md3OtpField::new(6);",
        2 => "let rating = Md3Rating::new(\"Product rating\", 3.0);",
        3 => "let price = Md3RangeSlider::new(\"Price\", 0.0, 1000.0, (150.0, 700.0))\n    .with_thumb_labels(\"Minimum price\", \"Maximum price\");",
        4 => "let chips = Md3ChipsField::new(\"Tags\")\n    .with_values(vec![\"urgent\".to_owned(), \"customer\".to_owned()])\n    .with_max_items(6);",
        _ => "let search = Md3Autocomplete::new(\"Country\")\n    .with_delay_ms(150)\n    .with_source(SuggestionSource::from_list(COUNTRIES));",
    }
}

/// Section with the component title above its demo.
fn titled(title: &str, content: Box<dyn Widget>) -> FlexContainer {
    let mut col = column(GAP_SECTION);
    col.add_child(text(title, TypeRole::TitleMedium));
    col.add_child_box(content);
    col
}

/// A column with section headers and the six specialized components.
pub fn build_specialized_inputs_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(tr(
        "Specialized input: password, code, rating, range, chips and autocomplete.",
    )));

    col.add_child(titled(tr("Password"), password_demo()));
    col.add_child(titled(tr("Verification code (OTP)"), otp_demo()));
    col.add_child(titled(tr("Rating"), rating_demo()));
    col.add_child(titled(tr("Range"), sliders_r9_demo()));
    col.add_child(titled(tr("Chips"), chips_field_demo()));
    col.add_child(titled(tr("Autocomplete"), autocomplete_demo()));
    col.add_child(titled(tr("Motion curve"), bezier::bezier_demo()));

    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{ids_of, Frame};
    use iron_engine_ui::widgets::Md3Rating;

    fn drawn_text(component: usize) -> Frame {
        let mut root = specialized_stage(component);
        let mut f = Frame::default();
        f.draw(&mut root);
        f
    }

    #[test]
    fn playground_password_stage_draws_its_label() {
        let f = drawn_text(0);
        assert!(f.text.iter().any(|t| t.text.contains("Password")));
    }

    #[test]
    fn playground_rating_stage_is_a_rating_widget() {
        let mut root = specialized_stage(2);
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(!ids_of::<Md3Rating>(root.as_ref()).is_empty());
    }

    #[test]
    fn playground_autocomplete_stage_draws_its_label() {
        let f = drawn_text(5);
        assert!(f.text.iter().any(|t| t.text.contains("Country")));
    }

    #[test]
    fn playground_code_matches_each_component_name() {
        assert!(specialized_code(1).contains("Md3OtpField"));
        assert!(specialized_code(4).contains("Md3ChipsField"));
        assert!(specialized_code(3).contains("Md3RangeSlider"));
    }
}
