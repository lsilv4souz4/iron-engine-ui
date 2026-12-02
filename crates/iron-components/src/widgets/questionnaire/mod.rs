//! # Questionnaire
//!
//! `Md3Questionnaire` asks a declarative list of [`Question`]s one per step:
//! single choice, multiple choice, scale, rating and text. Each step has
//! Back and Next (Finish on the last one), validation and an optional
//! conditional jump ([`Rule`]: "if the answer is option 2, go to question
//! X"). Finish opens a summary of question/answer pairs, with an edit link
//! per answer that goes back to that question, and calls `on_finish`.
//!
//! Parts reused: `Md3Steps` (progress, indicator only) and the text
//! `quiz_step_template` ("Question 2 of 5"); `Md3RadioGroup`, `Md3Checkbox`,
//! `Md3SegmentedButton` or `Md3Slider` (scale), `Md3Rating`,
//! `Md3TextField`/`Md3TextArea`; `Md3Button` for Back, Next, Finish and edit;
//! `Md3DescriptionList` for the summary (question name, answer and edit link).
//! Every default text comes from `UiStrings` (`back`, `quiz_next`,
//! `quiz_finish`, `quiz_step_template`, `quiz_summary`, `field_required`,
//! `quiz_min_choices_template`, `quiz_max_choices_template`,
//! `edit_template`), resolved at layout.
//!
//! **Answers** live in a `Signal<Answers>` the app owns and passes in: the
//! inputs start from it and write every change back. A questionnaire the
//! app rebuilds (same answers signal) shows the same answers; with the same
//! id (`with_id`, or built inside `keyed`) it also comes back on the same
//! step.
//!
//! **Steps are mounted once.** Every page (one per question, plus the
//! summary) is built when the questionnaire is created; only the page of
//! the current step is in the tree, the others are parked, as `Md3Stepper`
//! does with its step contents. Changing step swaps the page (a layout of
//! this widget only) and never rebuilds anything: no `DynamicView` (the project
//! guard forbids it inside the library), and the inputs keep their state.
//!
//! **Validation** runs on Next: a required question without an answer, or a
//! multiple choice outside its minimum and maximum, stays on the step, shows
//! the reason under the input and announces it assertively (question title,
//! then the reason): `field_required` for a missing answer, and
//! `quiz_min_choices_template` / `quiz_max_choices_template` ("Choose at
//! least 2 options") for too few or too many options. In a multiple choice,
//! the other boxes are disabled once the maximum is picked.
//!
//! **Focus**: each change of step moves the keyboard focus to the step's
//! heading (the question title, or the summary title), which is a
//! selectable heading text and so can hold the focus.
//!
//! **Jumps**: Back follows the path the answers give (skipped questions are
//! skipped going back too); the summary and `on_finish` leave out answers to
//! questions off the path.

mod model;
mod widget;

pub use model::{AnswerValue, Answers, JumpCondition, JumpTarget, Question, QuestionKind, Rule};
pub use widget::{Md3Questionnaire, QuestionnaireStep};

#[cfg(test)]
mod tests;
