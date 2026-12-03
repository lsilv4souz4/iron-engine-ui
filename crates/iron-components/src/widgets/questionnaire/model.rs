//! Declarative description of a questionnaire and the pure rules that walk
//! it: answers, validation and conditional jumps. No widget code here.

use std::collections::BTreeMap;

use iron_engine_core::locale::{fill, UiStrings};

/// Kind of a question, and the input the questionnaire mounts for it.
#[derive(Debug, Clone, PartialEq)]
pub enum QuestionKind {
    /// One option out of a list (`Md3RadioGroup`). Answer: [`AnswerValue::Choice`].
    SingleChoice(Vec<String>),
    /// Several options (`Md3Checkbox` per option): the options, the minimum
    /// and the maximum number of options to pick. Use `usize::MAX` for no
    /// upper limit. Once the maximum is picked, the other boxes are disabled.
    /// Answer: [`AnswerValue::Choices`].
    MultiChoice(Vec<String>, usize, usize),
    /// A whole number from `min` to `max`. With 2 to 5 points it is a
    /// `Md3SegmentedButton` (one segment per point); with more, a discrete
    /// `Md3Slider`. `labels` names the points: one label per point, or (on a
    /// slider) the two ends; empty shows the numbers. Answer: [`AnswerValue::Scale`].
    Scale {
        /// Lowest value.
        min: i32,
        /// Highest value.
        max: i32,
        /// Labels of the points (see the variant).
        labels: Vec<String>,
    },
    /// Stars from 1 to the given maximum (`Md3Rating`). Answer: [`AnswerValue::Rating`].
    Rating(u32),
    /// Free text: `Md3TextField`, or `Md3TextArea` when `multiline`.
    /// Answer: [`AnswerValue::Text`].
    Text {
        /// Several lines (`Md3TextArea`).
        multiline: bool,
    },
}

/// The answer to one question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerValue {
    /// Index of the picked option of a [`QuestionKind::SingleChoice`].
    Choice(usize),
    /// Indices of the picked options of a [`QuestionKind::MultiChoice`], ascending.
    Choices(Vec<usize>),
    /// Value of a [`QuestionKind::Scale`].
    Scale(i32),
    /// Stars of a [`QuestionKind::Rating`].
    Rating(u32),
    /// Text of a [`QuestionKind::Text`].
    Text(String),
}

impl AnswerValue {
    /// False for blank text and for an empty list of choices: such a value
    /// does not answer a required question.
    pub fn is_answered(&self) -> bool {
        match self {
            Self::Choices(picked) => !picked.is_empty(),
            Self::Text(text) => !text.trim().is_empty(),
            Self::Choice(_) | Self::Scale(_) | Self::Rating(_) => true,
        }
    }
}

/// Answers by question id. Keep it in a `Signal<Answers>` the app owns: the
/// questionnaire reads it when it mounts and writes every change to it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Answers {
    values: BTreeMap<String, AnswerValue>,
}

impl Answers {
    /// No answers.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an answer (builder).
    pub fn with(mut self, id: impl Into<String>, value: AnswerValue) -> Self {
        self.set(id, value);
        self
    }

    /// Answer to the question `id`.
    pub fn get(&self, id: &str) -> Option<&AnswerValue> {
        self.values.get(id)
    }

    /// Stores the answer to the question `id`.
    pub fn set(&mut self, id: impl Into<String>, value: AnswerValue) {
        self.values.insert(id.into(), value);
    }

    /// Removes the answer to the question `id`, returning it.
    pub fn remove(&mut self, id: &str) -> Option<AnswerValue> {
        self.values.remove(id)
    }

    /// True when the question `id` has an answer that [answers](AnswerValue::is_answered) it.
    pub fn is_answered(&self, id: &str) -> bool {
        self.values.get(id).is_some_and(AnswerValue::is_answered)
    }

    /// Number of stored answers.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// True when no answer is stored.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Answers in question-id order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &AnswerValue)> {
        self.values.iter().map(|(id, value)| (id.as_str(), value))
    }
}

/// When a [`Rule`] branch applies, tested against the answer to the question
/// that owns the rule.
#[derive(Debug, Clone, PartialEq)]
pub enum JumpCondition {
    /// The picked option is this index (single choice), or this index is
    /// among the picked ones (multiple choice).
    Choice(usize),
    /// A scale or rating answer of at least this value.
    AtLeast(i32),
    /// A scale or rating answer of at most this value.
    AtMost(i32),
    /// Exactly this answer.
    Equals(AnswerValue),
    /// Any answer.
    Answered,
    /// No answer (an optional question left blank).
    Unanswered,
}

impl JumpCondition {
    fn matches(&self, answer: Option<&AnswerValue>) -> bool {
        let answer = answer.filter(|a| a.is_answered());
        let number = match answer {
            Some(AnswerValue::Scale(v)) => Some(i64::from(*v)),
            Some(AnswerValue::Rating(v)) => Some(i64::from(*v)),
            _ => None,
        };
        match self {
            Self::Choice(index) => match answer {
                Some(AnswerValue::Choice(picked)) => picked == index,
                Some(AnswerValue::Choices(picked)) => picked.contains(index),
                _ => false,
            },
            Self::AtLeast(min) => number.is_some_and(|v| v >= i64::from(*min)),
            Self::AtMost(max) => number.is_some_and(|v| v <= i64::from(*max)),
            Self::Equals(value) => answer == Some(value),
            Self::Answered => answer.is_some(),
            Self::Unanswered => answer.is_none(),
        }
    }
}

/// Where a [`Rule`] branch goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JumpTarget {
    /// The question with this id. An unknown id is ignored (the questionnaire
    /// moves on to the next question in order).
    Question(String),
    /// Straight to the end (the summary).
    End,
}

/// Conditional jump after a question: the first branch whose condition holds
/// wins; with none, `otherwise`; without it, the next question in order.
///
/// ```ignore
/// // "If the answer is option 2, go to question `pets`; otherwise finish."
/// Rule::new().when(JumpCondition::Choice(1), JumpTarget::Question("pets".into())).otherwise(JumpTarget::End)
/// ```
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rule {
    branches: Vec<(JumpCondition, JumpTarget)>,
    otherwise: Option<JumpTarget>,
}

impl Rule {
    /// A rule with no branches (the next question in order).
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a branch: when `condition` holds, go to `target`.
    pub fn when(mut self, condition: JumpCondition, target: JumpTarget) -> Self {
        self.branches.push((condition, target));
        self
    }

    /// Shortcut: when option `index` is picked, go to the question `id`.
    pub fn when_choice(self, index: usize, id: impl Into<String>) -> Self {
        self.when(
            JumpCondition::Choice(index),
            JumpTarget::Question(id.into()),
        )
    }

    /// Where to go when no branch holds.
    pub fn otherwise(mut self, target: JumpTarget) -> Self {
        self.otherwise = Some(target);
        self
    }

    fn target(&self, answer: Option<&AnswerValue>) -> Option<&JumpTarget> {
        self.branches
            .iter()
            .find(|(condition, _)| condition.matches(answer))
            .map(|(_, target)| target)
            .or(self.otherwise.as_ref())
    }
}

/// Why an answer fails validation; each one has its own message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Violation {
    /// A required question without an answer (`field_required`).
    Required,
    /// Fewer options than the minimum (`quiz_min_choices_template`).
    TooFew(usize),
    /// More options than the maximum (`quiz_max_choices_template`).
    TooMany(usize),
}

impl Violation {
    /// The message shown under the input and announced.
    pub(crate) fn message(self, strings: &UiStrings) -> String {
        match self {
            Self::Required => strings.field_required.to_string(),
            Self::TooFew(min) => fill(strings.quiz_min_choices_template, &[&min.to_string()]),
            Self::TooMany(max) => fill(strings.quiz_max_choices_template, &[&max.to_string()]),
        }
    }
}

/// One question of a questionnaire.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    /// Stable id: the key of its answer in [`Answers`] and the target of jumps.
    pub id: String,
    /// Title, shown as the step heading (focus goes to it on each step).
    pub title: String,
    /// Optional supporting text below the title.
    pub description: Option<String>,
    /// Kind of answer.
    pub kind: QuestionKind,
    /// An unanswered required question blocks Next.
    pub required: bool,
    /// Conditional jump after this question (`None`: the next one in order).
    pub next: Option<Rule>,
}

impl Question {
    /// An optional question with no description and no jump.
    pub fn new(id: impl Into<String>, title: impl Into<String>, kind: QuestionKind) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            kind,
            required: false,
            next: None,
        }
    }

    /// Supporting text below the title (builder).
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Whether the question must be answered before Next (builder).
    pub fn with_required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Conditional jump after this question (builder).
    pub fn with_next(mut self, rule: Rule) -> Self {
        self.next = Some(rule);
        self
    }

    /// True when `answers` satisfy this question: a required question is
    /// answered, and a multiple choice has between its minimum and maximum
    /// options (when anything is picked, or when it is required).
    pub fn is_valid(&self, answers: &Answers) -> bool {
        self.violation(answers).is_none()
    }

    /// Why `answers` do not satisfy this question (`None`: they do).
    pub(crate) fn violation(&self, answers: &Answers) -> Option<Violation> {
        let answer = answers.get(&self.id).filter(|a| a.is_answered());
        let Some(answer) = answer else {
            // Nothing picked in a multiple choice that needs two or more:
            // "choose at least N" says more than "fill in this field".
            return match &self.kind {
                QuestionKind::MultiChoice(_, min, _) if self.required && *min > 1 => {
                    Some(Violation::TooFew(*min))
                }
                _ => self.required.then_some(Violation::Required),
            };
        };
        match (&self.kind, answer) {
            (QuestionKind::MultiChoice(_, min, _), AnswerValue::Choices(picked))
                if picked.len() < *min =>
            {
                Some(Violation::TooFew(*min))
            }
            (QuestionKind::MultiChoice(_, _, max), AnswerValue::Choices(picked))
                if picked.len() > *max =>
            {
                Some(Violation::TooMany(*max))
            }
            _ => None,
        }
    }

    /// The answer as text for the summary (`None`: not answered).
    pub fn answer_text(&self, answers: &Answers) -> Option<String> {
        let answer = answers.get(&self.id).filter(|a| a.is_answered())?;
        let option = |options: &[String], i: usize| options.get(i).cloned();
        Some(match (&self.kind, answer) {
            (QuestionKind::SingleChoice(options), AnswerValue::Choice(i)) => {
                option(options, *i).unwrap_or_else(|| i.to_string())
            }
            (QuestionKind::MultiChoice(options, _, _), AnswerValue::Choices(picked)) => picked
                .iter()
                .map(|i| option(options, *i).unwrap_or_else(|| i.to_string()))
                .collect::<Vec<_>>()
                .join(", "),
            (QuestionKind::Scale { min, max, labels }, AnswerValue::Scale(v)) => {
                let points = scale_points(*min, *max);
                let index = usize::try_from(i64::from(*v) - i64::from(*min)).ok();
                match index.and_then(|i| (labels.len() == points).then(|| labels.get(i))) {
                    Some(Some(label)) => label.clone(),
                    _ => v.to_string(),
                }
            }
            (QuestionKind::Rating(max), AnswerValue::Rating(v)) => format!("{v}/{max}"),
            (_, AnswerValue::Text(text)) => text.clone(),
            // An answer of another kind still reads as the options
            // when the question has them, and as a plain list otherwise
            // (before, a list of choices showed as Debug: "[0, 2]").
            (QuestionKind::MultiChoice(options, _, _), AnswerValue::Choice(i)) => {
                option(options, *i).unwrap_or_else(|| i.to_string())
            }
            (QuestionKind::SingleChoice(options), AnswerValue::Choices(picked)) => picked
                .iter()
                .map(|i| option(options, *i).unwrap_or_else(|| i.to_string()))
                .collect::<Vec<_>>()
                .join(", "),
            (_, AnswerValue::Choice(i)) => i.to_string(),
            (_, AnswerValue::Choices(picked)) => picked
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            (_, AnswerValue::Scale(v)) => v.to_string(),
            (_, AnswerValue::Rating(v)) => v.to_string(),
        })
    }
}

/// Number of points of a scale (at least 1).
pub(crate) fn scale_points(min: i32, max: i32) -> usize {
    let span = (i64::from(max) - i64::from(min)).unsigned_abs();
    usize::try_from(span).map_or(usize::MAX, |s| s.saturating_add(1))
}

/// Index of the question after `index` given the answers (`None`: the end).
pub(crate) fn next_index(questions: &[Question], index: usize, answers: &Answers) -> Option<usize> {
    let question = questions.get(index)?;
    let target = question
        .next
        .as_ref()
        .and_then(|rule| rule.target(answers.get(&question.id)));
    match target {
        Some(JumpTarget::End) => None,
        Some(JumpTarget::Question(id)) => match questions.iter().position(|q| &q.id == id) {
            Some(found) => Some(found),
            None => (index + 1 < questions.len()).then_some(index + 1),
        },
        None => (index + 1 < questions.len()).then_some(index + 1),
    }
}

/// The questions the user walks with these answers, in order, from the
/// first one to the end. A jump back to a question already on the path
/// ends it (no endless loop).
pub(crate) fn path(questions: &[Question], answers: &Answers) -> Vec<usize> {
    let mut path = Vec::new();
    let mut at = (!questions.is_empty()).then_some(0);
    while let Some(index) = at {
        if path.contains(&index) || path.len() >= questions.len() {
            break;
        }
        path.push(index);
        at = next_index(questions, index, answers);
    }
    path
}

/// The answers to the questions on the path (what the summary and
/// `on_finish` report; answers to skipped questions are left out).
pub(crate) fn answers_on_path(questions: &[Question], answers: &Answers) -> Answers {
    let mut kept = Answers::new();
    for index in path(questions, answers) {
        if let Some(question) = questions.get(index) {
            if let Some(value) = answers.get(&question.id).filter(|a| a.is_answered()) {
                kept.set(question.id.clone(), value.clone());
            }
        }
    }
    kept
}
