//! "Questionnaire" page: questions in steps, with validation, conditional
//! skip and a summary. Only composes public APIs.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Rule;

pub const PAGE: Page = Page::new("questionnaire",build_questionnaire_demo,GallerySection::Components,"Screen patterns","Questionnaire","Questions in steps with choice, scale, rating and text, validation per step and an editable summary.","let answers = Signal::new(Answers::new());\nlet questions = vec![\n    Question::new(\"usage\", \"How often do you use the app?\", QuestionKind::SingleChoice(vec![\"Every day\".into(), \"Sometimes\".into()]))\n        .with_required(true),\n    Question::new(\"rating\", \"What rating would you give?\", QuestionKind::Rating(5)),\n];\nlet quiz = Md3Questionnaire::new(questions, answers)\n    .with_on_finish(|a| println!(\"{} answers\", a.len()));");

pub fn sample_questions() -> Vec<Question> {
    vec![
        Question::new(
            "usage",
            tr("How often do you use the app?"),
            QuestionKind::SingleChoice(vec![
                tr("Every day").into(),
                tr("Every week").into(),
                tr("Never used it").into(),
            ]),
        )
        .with_required(true)
        .with_next(Rule::new().when_choice(2, "reason")),
        Question::new(
            "features",
            tr("Which features do you use?"),
            QuestionKind::MultiChoice(
                vec![
                    tr("Editing").into(),
                    tr("Export").into(),
                    tr("Sharing").into(),
                ],
                1,
                2,
            ),
        )
        .with_description(tr("Pick up to two options.")),
        Question::new(
            "ease",
            tr("Is the app easy to use?"),
            QuestionKind::Scale {
                min: 1,
                max: 5,
                labels: vec![tr("Hard").into(), tr("Easy").into()],
            },
        ),
        Question::new(
            "rating",
            tr("What rating would you give?"),
            QuestionKind::Rating(5),
        ),
        Question::new(
            "reason",
            tr("Tell us what you would like to see."),
            QuestionKind::Text { multiline: true },
        ),
    ]
}

pub fn build_questionnaire_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(Label::new(tr(
        "Answer \"Never used it\" on the first question to see the jump straight to the last one.",
    )));
    let answers = Signal::new(Answers::new());
    col.add_child(Md3Questionnaire::new(sample_questions(), answers));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_shows_the_first_question() {
        let mut root = build_questionnaire_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        let texts: Vec<&str> = f.text.iter().map(|t| t.text.as_str()).collect();
        assert!(texts.iter().any(|t| t.contains("How often")), "{texts:?}");
    }
}
