//! "Voice dictation" page: a microphone button that writes into a field.
//! Works on Windows, Android (with the app bridge) and the web (Chrome/Edge);
//! on other systems the button is disabled and shows the reason. Only
//! composes public APIs.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("dictation",build_dictation_demo,GallerySection::Components,"Text input","Voice dictation","A microphone button that writes into a field, with partial text, input level and handled errors.","let note = Md3TextArea::new(\"Note\");\nlet mic = Md3DictationButton::new()\n    .with_language(\"pt-BR\")\n    .with_target(DictationTarget::Field(note.id()));");

pub fn build_dictation_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Label::new(
        tr("Click the microphone and speak; the text enters the field as if it were typed (Ctrl+Z undoes it)."),
    ));
    let note = Md3TextArea::new(tr("Note"));
    let id = note.id();
    let mut row = FlexContainer::col();
    row.add_child(note);
    row.add_child(
        Md3DictationButton::new()
            .with_language("pt-BR")
            .with_label_visible(true)
            .with_target(DictationTarget::Field(id)),
    );
    col.add_child(section(tr("Dictation into a field"), "", row));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_builds_with_field_and_button() {
        let mut root = build_dictation_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        let texts: Vec<&str> = f.text.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.iter().any(|t| t.contains("Note")), "{texts:?}");
    }
}
