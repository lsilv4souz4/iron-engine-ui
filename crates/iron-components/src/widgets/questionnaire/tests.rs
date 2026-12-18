use std::cell::RefCell;
use std::rc::Rc;

use crate::widgets::Md3RadioGroup;
use iron_controls::inputs::Md3TextField;
use iron_engine_core::core::accessibility::{take_announcements, AccessibleLive};
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::interaction::take_deferred_focus_request;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::Locale;

use super::*;
use crate::widgets::actions::Md3Button;
use crate::widgets::selection::{CheckState, Md3Checkbox};
use crate::widgets::text::Md3Text;

fn lay(q: &mut Md3Questionnaire, locale: Locale) {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(400.0, 800.0).with_locale(locale);
    let _ = q.layout(&mut engine, &ctx);
}

fn three() -> Vec<Question> {
    vec![
        Question::new(
            "color",
            "Favourite colour",
            QuestionKind::SingleChoice(vec!["Red".into(), "Green".into(), "Blue".into()]),
        )
        .with_required(true),
        Question::new(
            "fruits",
            "Fruits you like",
            QuestionKind::MultiChoice(vec!["Apple".into(), "Pear".into(), "Fig".into()], 1, 2),
        ),
        Question::new("why", "Why?", QuestionKind::Text { multiline: false }),
    ]
}

fn texts(widget: &dyn Widget, out: &mut Vec<String>) {
    if let Some(text) = widget.as_any().downcast_ref::<Md3Text>() {
        out.push(text.text());
    }
    if let Some(button) = widget.as_any().downcast_ref::<Md3Button>() {
        out.push(button.label().to_owned());
    }
    // An input with a line of its own shows the error there.
    if let Some(group) = widget.as_any().downcast_ref::<Md3RadioGroup>() {
        out.extend(group.error().map(str::to_owned));
    }
    if let Some(field) = widget.as_any().downcast_ref::<Md3TextField>() {
        out.extend(field.error().map(str::to_owned));
    }
    for child in widget.children() {
        texts(child.as_ref(), out);
    }
}

fn shown_texts(q: &Md3Questionnaire) -> Vec<String> {
    let mut out = Vec::new();
    texts(q, &mut out);
    out
}

fn find_button(widget: &dyn Widget, label: &str) -> Option<WidgetId> {
    if let Some(button) = widget.as_any().downcast_ref::<Md3Button>() {
        if button.label() == label {
            return Some(button.id());
        }
    }
    widget
        .children()
        .iter()
        .find_map(|child| find_button(child.as_ref(), label))
}

/// Presses the button with this label through the event path (Enter).
fn press(q: &mut Md3Questionnaire, label: &str) -> bool {
    let Some(id) = find_button(q, label) else {
        return false;
    };
    let enter = DomEvent::new(DomEventKind::KeyDown {
        key_code: 13,
        shift: false,
        ctrl: false,
        alt: false,
    });
    q.dispatch_event_to_target(id, &enter, LayoutRect::new(0.0, 0.0, 400.0, 800.0))
        != EventResponse::Ignored
}

fn checkboxes(widget: &mut dyn Widget, out: &mut Vec<WidgetId>) {
    if let Some(check) = widget.as_any().downcast_ref::<Md3Checkbox>() {
        out.push(check.id);
    }
    for child in widget.children_mut() {
        checkboxes(child.as_mut(), out);
    }
}

fn check_states(widget: &dyn Widget, out: &mut Vec<CheckState>) {
    if let Some(check) = widget.as_any().downcast_ref::<Md3Checkbox>() {
        out.push(check.state);
    }
    for child in widget.children() {
        check_states(child.as_ref(), out);
    }
}

fn toggle_box(q: &mut Md3Questionnaire, n: usize) {
    let mut ids = Vec::new();
    checkboxes(q, &mut ids);
    if let Some(id) = ids.get(n) {
        let space = DomEvent::new(DomEventKind::KeyDown {
            key_code: 32,
            shift: false,
            ctrl: false,
            alt: false,
        });
        let _ = q.dispatch_event_to_target(*id, &space, LayoutRect::new(0.0, 0.0, 18.0, 18.0));
    }
}

#[test]
fn questionnaire_walks_three_questions_with_next_and_back() {
    let answers = Signal::new(Answers::new().with("color", AnswerValue::Choice(1)));
    let mut q = Md3Questionnaire::new(three(), answers);
    lay(&mut q, Locale::EnUs);
    assert!(shown_texts(&q).contains(&"Question 1 of 3".to_string()));
    assert!(press(&mut q, "Next"));
    lay(&mut q, Locale::EnUs);
    assert_eq!(q.step(), QuestionnaireStep::Question(1));
    assert!(shown_texts(&q).contains(&"Question 2 of 3".to_string()));
    assert!(
        q.next(),
        "an optional multiple choice with nothing picked passes"
    );
    lay(&mut q, Locale::EnUs);
    assert_eq!(q.step(), QuestionnaireStep::Question(2));
    let shown = shown_texts(&q);
    assert!(shown.contains(&"Why?".to_string()), "{shown:?}");
    assert!(shown.contains(&"Finish".to_string()), "{shown:?}");
    assert!(press(&mut q, "Back"));
    lay(&mut q, Locale::EnUs);
    assert_eq!(q.step(), QuestionnaireStep::Question(1));
    assert!(q.back());
    lay(&mut q, Locale::EnUs);
    assert_eq!(q.step(), QuestionnaireStep::Question(0));
    assert!(!q.back(), "no step before the first");
}

#[test]
fn questionnaire_required_question_blocks_next_and_announces() {
    let answers = Signal::new(Answers::new());
    let mut q = Md3Questionnaire::new(three(), answers);
    lay(&mut q, Locale::EnUs);
    let _ = take_announcements();
    assert!(press(&mut q, "Next"));
    lay(&mut q, Locale::EnUs);
    assert_eq!(
        q.step(),
        QuestionnaireStep::Question(0),
        "stays on the step"
    );
    assert!(q.has_error(0));
    assert!(shown_texts(&q).contains(&"Fill in this field".to_string()));
    let said = take_announcements();
    assert!(
        said.iter().any(|a| a.live == AccessibleLive::Assertive
            && a.text == "Favourite colour: Fill in this field"),
        "{said:?}"
    );
    // Answering clears the error and lets Next through.
    answers.update(|a| a.set("color", AnswerValue::Choice(0)));
    assert!(q.next());
    assert!(!q.has_error(0));
}

#[test]
fn questionnaire_multi_choice_enforces_min_and_max() {
    let mut questions = three();
    questions[1].required = true;
    let answers = Signal::new(Answers::new().with("color", AnswerValue::Choice(0)));
    let mut q = Md3Questionnaire::new(questions, answers).with_step(QuestionnaireStep::Question(1));
    lay(&mut q, Locale::EnUs);
    assert!(!q.next(), "minimum 1, nothing picked");
    assert!(q.has_error(1));
    toggle_box(&mut q, 0);
    toggle_box(&mut q, 2);
    assert_eq!(
        answers.get().get("fruits"),
        Some(&AnswerValue::Choices(vec![0, 2]))
    );
    assert!(!q.has_error(1), "fixing the answer clears the error");
    // At the maximum (2) the third box is disabled: toggling it does nothing.
    lay(&mut q, Locale::EnUs);
    toggle_box(&mut q, 1);
    assert_eq!(
        answers.get().get("fruits"),
        Some(&AnswerValue::Choices(vec![0, 2]))
    );
    // Above the maximum (set by the app) Next refuses too.
    answers.update(|a| a.set("fruits", AnswerValue::Choices(vec![0, 1, 2])));
    assert!(!q.next());
    answers.update(|a| a.set("fruits", AnswerValue::Choices(vec![1])));
    assert!(q.next());
}

#[test]
fn questionnaire_conditional_jump_skips_a_question() {
    let mut questions = three();
    questions[0].next = Some(Rule::new().when_choice(2, "why"));
    let answers = Signal::new(Answers::new().with("color", AnswerValue::Choice(2)));
    let mut q = Md3Questionnaire::new(questions, answers);
    lay(&mut q, Locale::EnUs);
    assert!(q.next());
    lay(&mut q, Locale::EnUs);
    assert_eq!(q.step(), QuestionnaireStep::Question(2), "fruits skipped");
    assert_eq!(q.path(), vec![0, 2]);
    assert!(shown_texts(&q).contains(&"Question 2 of 2".to_string()));
    assert!(q.back());
    assert_eq!(
        q.step(),
        QuestionnaireStep::Question(0),
        "Back skips it too"
    );
    // Another answer: no jump.
    answers.update(|a| a.set("color", AnswerValue::Choice(0)));
    assert!(q.next());
    assert_eq!(q.step(), QuestionnaireStep::Question(1));
    // A jump to the end.
    let jump_end = vec![Question::new("a", "A", QuestionKind::Rating(5))
        .with_next(Rule::new().when(JumpCondition::AtLeast(4), JumpTarget::End))];
    let mut more = jump_end;
    more.push(Question::new(
        "b",
        "B",
        QuestionKind::Text { multiline: true },
    ));
    let answers = Signal::new(Answers::new().with("a", AnswerValue::Rating(5)));
    let mut q = Md3Questionnaire::new(more, answers);
    assert!(q.next());
    assert_eq!(q.step(), QuestionnaireStep::Summary);
}

#[test]
fn questionnaire_summary_shows_answers_and_edit_goes_back() {
    let answers = Signal::new(
        Answers::new()
            .with("color", AnswerValue::Choice(2))
            .with("fruits", AnswerValue::Choices(vec![0, 1]))
            .with("why", AnswerValue::Text("Because".into())),
    );
    let mut q = Md3Questionnaire::new(three(), answers);
    lay(&mut q, Locale::EnUs);
    assert!(q.next() && q.next());
    lay(&mut q, Locale::EnUs);
    assert!(press(&mut q, "Finish"));
    lay(&mut q, Locale::EnUs);
    assert_eq!(q.step(), QuestionnaireStep::Summary);
    let shown = shown_texts(&q);
    for expected in [
        "Summary",
        "Favourite colour",
        "Blue",
        "Apple, Pear",
        "Because",
        "Edit Fruits you like",
    ] {
        assert!(
            shown.contains(&expected.to_string()),
            "{expected}: {shown:?}"
        );
    }
    assert!(press(&mut q, "Edit Fruits you like"));
    lay(&mut q, Locale::EnUs);
    assert_eq!(q.step(), QuestionnaireStep::Question(1));
}

#[test]
fn questionnaire_on_finish_receives_the_answers() {
    let got: Rc<RefCell<Option<Answers>>> = Rc::new(RefCell::new(None));
    let sink = got.clone();
    let mut questions = three();
    questions[0].next = Some(Rule::new().when_choice(0, "why"));
    // "fruits" has an answer but is skipped: it is left out.
    let answers = Signal::new(
        Answers::new()
            .with("color", AnswerValue::Choice(0))
            .with("fruits", AnswerValue::Choices(vec![2]))
            .with("why", AnswerValue::Text("ok".into())),
    );
    let mut q = Md3Questionnaire::new(questions, answers)
        .with_on_finish(move |a| *sink.borrow_mut() = Some(a));
    assert!(q.next() && q.next());
    assert_eq!(q.step(), QuestionnaireStep::Summary);
    let expected = Answers::new()
        .with("color", AnswerValue::Choice(0))
        .with("why", AnswerValue::Text("ok".into()));
    assert_eq!(got.borrow().as_ref(), Some(&expected));
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads per-thread state; every wasm test shares one thread"
)]
fn questionnaire_focus_goes_to_the_question_on_each_step() {
    let answers = Signal::new(Answers::new().with("color", AnswerValue::Choice(0)));
    let mut q = Md3Questionnaire::new(three(), answers);
    lay(&mut q, Locale::EnUs);
    assert_eq!(
        take_deferred_focus_request(),
        None,
        "mounting does not steal focus"
    );
    for (step, go) in [
        (QuestionnaireStep::Question(1), 0),
        (QuestionnaireStep::Question(2), 0),
        (QuestionnaireStep::Question(1), 1),
        (QuestionnaireStep::Question(2), 0),
        (QuestionnaireStep::Summary, 0),
        (QuestionnaireStep::Question(0), 2),
    ] {
        match go {
            0 => assert!(q.next()),
            1 => assert!(q.back()),
            _ => assert!(q.edit(0)),
        }
        lay(&mut q, Locale::EnUs);
        assert_eq!(q.step(), step);
        let heading = q.heading_id(step);
        assert!(heading.is_some());
        assert_eq!(take_deferred_focus_request(), heading, "{step:?}");
    }
}

/// A rebuild is decided by layout run, not by a wall clock. The
/// instance laid out in the next run carries the step; one that comes two
/// runs later is another page, however soon (it used to take the old step
/// for 500 ms, and a rebuild slower than that lost it).
#[test]
fn a_questionnaire_carries_its_step_to_the_next_layout_run_only() {
    let at_step_one = |key: &str| {
        let id = WidgetId::from_key(key);
        let answers = Signal::new(Answers::new());
        let mut q = Md3Questionnaire::new(three(), answers).with_id(id);
        lay(&mut q, Locale::EnUs);
        answers.update(|a| a.set("color", AnswerValue::Choice(1)));
        assert!(q.next());
        lay(&mut q, Locale::EnUs);
        drop(q);
        (id, answers)
    };
    let (id, answers) = at_step_one("survey-next-run");
    iron_engine_core::core::widget::begin_layout_run();
    let mut rebuilt = Md3Questionnaire::new(three(), answers).with_id(id);
    lay(&mut rebuilt, Locale::EnUs);
    assert_eq!(rebuilt.step(), QuestionnaireStep::Question(1), "next run");

    let (id, answers) = at_step_one("survey-later-run");
    iron_engine_core::core::widget::begin_layout_run();
    iron_engine_core::core::widget::begin_layout_run();
    let mut later = Md3Questionnaire::new(three(), answers).with_id(id);
    lay(&mut later, Locale::EnUs);
    assert_eq!(later.step(), QuestionnaireStep::Question(0), "another page");
}

#[test]
fn questionnaire_answers_and_step_survive_a_rebuild_with_the_same_id() {
    let id = WidgetId::from_key("survey");
    let answers = Signal::new(Answers::new());
    let mut q = Md3Questionnaire::new(three(), answers).with_id(id);
    lay(&mut q, Locale::EnUs);
    answers.update(|a| a.set("color", AnswerValue::Choice(1)));
    assert!(q.next());
    lay(&mut q, Locale::EnUs);
    toggle_box(&mut q, 2);
    drop(q);
    let mut rebuilt = Md3Questionnaire::new(three(), answers).with_id(id);
    lay(&mut rebuilt, Locale::EnUs);
    assert_eq!(rebuilt.step(), QuestionnaireStep::Question(1));
    assert_eq!(
        rebuilt.answers().get().get("fruits"),
        Some(&AnswerValue::Choices(vec![2]))
    );
    // The rebuilt checkbox starts checked from the answers.
    let mut ids = Vec::new();
    checkboxes(&mut rebuilt, &mut ids);
    assert_eq!(ids.len(), 3);
    let mut states = Vec::new();
    check_states(&rebuilt, &mut states);
    assert_eq!(
        states,
        vec![
            CheckState::Unchecked,
            CheckState::Unchecked,
            CheckState::Checked
        ]
    );
    assert!(rebuilt.back());
    lay(&mut rebuilt, Locale::EnUs);
    assert_eq!(rebuilt.step(), QuestionnaireStep::Question(0));
    // Another id starts over.
    drop(rebuilt);
    let mut other = Md3Questionnaire::new(three(), answers).with_id(WidgetId::from_key("other"));
    lay(&mut other, Locale::EnUs);
    assert_eq!(other.step(), QuestionnaireStep::Question(0));
}

#[test]
fn questionnaire_texts_follow_the_locale() {
    let answers = Signal::new(Answers::new().with("color", AnswerValue::Choice(0)));
    let mut q = Md3Questionnaire::new(three(), answers);
    lay(&mut q, Locale::PtBr);
    let shown = shown_texts(&q);
    assert!(shown.contains(&"Pergunta 1 de 3".to_string()), "{shown:?}");
    assert!(shown.contains(&"Avançar".to_string()), "{shown:?}");
    assert!(q.next());
    lay(&mut q, Locale::PtBr);
    assert!(shown_texts(&q).contains(&"Voltar".to_string()));
    lay(&mut q, Locale::EnUs);
    let shown = shown_texts(&q);
    assert!(shown.contains(&"Question 2 of 3".to_string()), "{shown:?}");
    assert!(shown.contains(&"Back".to_string()), "{shown:?}");
    assert!(shown.contains(&"Next".to_string()), "{shown:?}");
    assert!(q.next() && q.next());
    lay(&mut q, Locale::PtBr);
    let shown = shown_texts(&q);
    assert!(shown.contains(&"Resumo".to_string()), "{shown:?}");
    assert!(
        shown.contains(&"Editar Fruits you like".to_string()),
        "{shown:?}"
    );
}

#[test]
fn questionnaire_tick_is_false_at_rest() {
    let answers = Signal::new(Answers::new().with("color", AnswerValue::Choice(0)));
    let mut q = Md3Questionnaire::new(three(), answers);
    lay(&mut q, Locale::EnUs);
    let settle = |q: &mut Md3Questionnaire| (0..600).any(|_| !q.tick(1.0 / 60.0));
    assert!(settle(&mut q));
    assert!(!q.tick(1.0 / 60.0));
    assert!(q.next());
    lay(&mut q, Locale::EnUs);
    assert!(settle(&mut q), "the progress animation settles");
    assert!(!q.tick(1.0 / 60.0));
}

#[test]
fn questionnaire_rules_and_validation_are_pure() {
    let q = Question::new(
        "s",
        "S",
        QuestionKind::Scale {
            min: 1,
            max: 3,
            labels: vec!["Low".into(), "Mid".into(), "High".into()],
        },
    );
    let answers = Answers::new().with("s", AnswerValue::Scale(3));
    assert_eq!(q.answer_text(&answers), Some("High".to_string()));
    assert!(q.is_valid(&Answers::new()));
    assert!(!q.clone().with_required(true).is_valid(&Answers::new()));
    let blank = Answers::new().with("t", AnswerValue::Text("  ".into()));
    let t = Question::new("t", "T", QuestionKind::Text { multiline: false }).with_required(true);
    assert!(!t.is_valid(&blank), "blank text does not answer");
    let skip = Question::new("o", "O", QuestionKind::Rating(5))
        .with_next(Rule::new().when(JumpCondition::Unanswered, JumpTarget::End));
    assert_eq!(
        super::model::path(&[skip.clone(), t.clone()], &Answers::new()),
        vec![0]
    );
}

/// An answer of another kind than its question reads as a value,
/// not as Debug output ("[0, 2]").
#[test]
fn a_mismatched_answer_reads_as_a_value() {
    let picked = Answers::new().with("q", AnswerValue::Choices(vec![0, 2]));
    let single = Question::new(
        "q",
        "Q",
        QuestionKind::SingleChoice(vec!["Red".into(), "Green".into(), "Blue".into()]),
    );
    assert_eq!(single.answer_text(&picked), Some("Red, Blue".to_string()));
    let rating = Question::new("q", "Q", QuestionKind::Rating(5));
    assert_eq!(rating.answer_text(&picked), Some("0, 2".to_string()));
    let one = Answers::new().with("q", AnswerValue::Choice(1));
    let multi = Question::new(
        "q",
        "Q",
        QuestionKind::MultiChoice(vec!["Apple".into(), "Pear".into()], 0, 2),
    );
    assert_eq!(multi.answer_text(&one), Some("Pear".to_string()));
}

#[test]
fn questionnaire_choice_limits_show_and_announce_their_own_message() {
    let mut questions = three();
    questions[1].kind =
        QuestionKind::MultiChoice(vec!["Apple".into(), "Pear".into(), "Fig".into()], 2, 2);
    let answers = Signal::new(
        Answers::new()
            .with("color", AnswerValue::Choice(0))
            .with("fruits", AnswerValue::Choices(vec![0])),
    );
    let mut q = Md3Questionnaire::new(questions, answers).with_step(QuestionnaireStep::Question(1));
    lay(&mut q, Locale::EnUs);
    let _ = take_announcements();
    // Too few: one picked, at least two wanted.
    assert!(!q.next());
    lay(&mut q, Locale::EnUs);
    let shown = shown_texts(&q);
    assert!(
        shown.contains(&"Choose at least 2 options".to_string()),
        "{shown:?}"
    );
    assert!(
        !shown.contains(&"Fill in this field".to_string()),
        "{shown:?}"
    );
    let said = take_announcements();
    assert!(
        said.iter().any(|a| a.live == AccessibleLive::Assertive
            && a.text == "Fruits you like: Choose at least 2 options"),
        "{said:?}"
    );
    // Too many (set by the app): at most two.
    answers.update(|a| a.set("fruits", AnswerValue::Choices(vec![0, 1, 2])));
    assert!(!q.next());
    lay(&mut q, Locale::EnUs);
    assert!(shown_texts(&q).contains(&"Choose at most 2 options".to_string()));
    let said = take_announcements();
    assert!(
        said.iter()
            .any(|a| a.text == "Fruits you like: Choose at most 2 options"),
        "{said:?}"
    );
    // A required question left blank keeps the generic message.
    let mut q = Md3Questionnaire::new(three(), Signal::new(Answers::new()));
    lay(&mut q, Locale::EnUs);
    assert!(!q.next());
    lay(&mut q, Locale::EnUs);
    assert!(shown_texts(&q).contains(&"Fill in this field".to_string()));
}
