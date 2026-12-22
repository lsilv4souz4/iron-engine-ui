//! `Md3Questionnaire`: one question per step, mounted once.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::graph::{DisposableSubscription, Owner, Signal};
use iron_engine_core::core::interaction::request_focus_after_layout;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::model::{
    answers_on_path, next_index, path, scale_points, AnswerValue, Answers, Question, QuestionKind,
};
use crate::widgets::actions::{ButtonVariant, Md3Button};
use crate::widgets::description_list::Md3DescriptionList;
use crate::widgets::inputs::Md3TextField;
use crate::widgets::radio::{Md3RadioGroup, RadioGroupController};
use crate::widgets::rating::Md3Rating;
use crate::widgets::segmented_button::{
    Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment, SEGMENTED_BUTTON_MAX_SEGMENTS,
    SEGMENTED_BUTTON_MIN_SEGMENTS,
};
use crate::widgets::selection::{CheckState, Md3Checkbox};
use crate::widgets::slider::Md3Slider;
use crate::widgets::stepper::Md3Steps;
use crate::widgets::text::Md3Text;
use crate::widgets::text_area::Md3TextArea;

const GAP: f32 = 16.0;
const FIELD_GAP: f32 = 8.0;
/// Shown in the summary for a question without an answer.
const NO_ANSWER: &str = "—";

/// Which step the questionnaire shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionnaireStep {
    /// The question at this index of the list.
    Question(usize),
    /// The summary, after Finish.
    Summary,
}

impl Default for QuestionnaireStep {
    fn default() -> Self {
        Self::Question(0)
    }
}

/// The strings of the last layout, as a signal value (compared by address).
#[derive(Clone, Copy)]
struct StringsRef(&'static UiStrings);

impl PartialEq for StringsRef {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl Default for StringsRef {
    fn default() -> Self {
        Self(UiStrings::of(Locale::default()))
    }
}

type FinishHook = Rc<dyn Fn(Answers)>;

/// State shared by the widget and the closures of its buttons and inputs.
struct Shared {
    questions: Vec<Question>,
    answers: Signal<Answers>,
    step: Signal<QuestionnaireStep>,
    strings: Signal<StringsRef>,
    /// Per question: Next found it invalid and it was not fixed yet.
    errors: Vec<Signal<bool>>,
    on_finish: RefCell<Option<FinishHook>>,
    /// The questionnaire's marks: a step change re-lays it out.
    flags: DirtyFlags,
}

impl Shared {
    fn strings(&self) -> &'static UiStrings {
        self.strings.get().0
    }

    fn go(&self, step: QuestionnaireStep) {
        if self.step.set_if_changed(step) {
            self.flags.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    fn answers(&self) -> Answers {
        self.answers.try_get_untracked().unwrap_or_default()
    }

    /// Next (or Finish) on question `index`: validates, then moves on.
    fn next_from(&self, index: usize) -> bool {
        let Some(question) = self.questions.get(index) else {
            return false;
        };
        let answers = self.answers();
        let error = self.errors.get(index).copied();
        if let Some(violation) = question.violation(&answers) {
            if let Some(error) = error {
                error.set_if_changed(true);
            }
            let s = self.strings.get_untracked().0;
            announce(
                format!("{}: {}", question.title, violation.message(s)),
                AccessibleLive::Assertive,
            );
            return false;
        }
        if let Some(error) = error {
            error.set_if_changed(false);
        }
        match next_index(&self.questions, index, &answers) {
            Some(next) => self.go(QuestionnaireStep::Question(next)),
            None => {
                self.go(QuestionnaireStep::Summary);
                self.finish(&answers);
            }
        }
        true
    }

    fn finish(&self, answers: &Answers) {
        let hook = self.on_finish.borrow().clone();
        if let Some(hook) = hook {
            hook(answers_on_path(&self.questions, answers));
        }
    }

    /// The step before `step` on the path the answers give.
    fn back_from(&self, step: QuestionnaireStep) -> bool {
        let walked = path(&self.questions, &self.answers());
        let previous = match step {
            QuestionnaireStep::Summary => walked.last().copied(),
            QuestionnaireStep::Question(index) => match walked.iter().position(|i| *i == index) {
                Some(at) => at.checked_sub(1).and_then(|p| walked.get(p).copied()),
                None => index.checked_sub(1),
            },
        };
        match previous {
            Some(previous) => {
                self.go(QuestionnaireStep::Question(previous));
                true
            }
            None => false,
        }
    }

    fn edit(&self, index: usize) -> bool {
        if index >= self.questions.len() {
            return false;
        }
        self.go(QuestionnaireStep::Question(index));
        true
    }

    /// Stores (or clears) the answer to question `index`; a fixed error goes away.
    fn write(&self, index: usize, value: Option<AnswerValue>) {
        let Some(question) = self.questions.get(index) else {
            return;
        };
        let id = question.id.clone();
        self.answers.update(|answers| match value {
            Some(value) if value.is_answered() => answers.set(id, value),
            _ => {
                answers.remove(&id);
            }
        });
        if let Some(error) = self.errors.get(index) {
            if error.try_get_untracked() == Some(true) && question.is_valid(&self.answers()) {
                error.set(false);
            }
        }
    }

    fn toggle_choice(&self, index: usize, option: usize, checked: bool) {
        let mut picked = match self
            .questions
            .get(index)
            .and_then(|q| self.answers().get(&q.id).cloned())
        {
            Some(AnswerValue::Choices(picked)) => picked,
            _ => Vec::new(),
        };
        picked.retain(|i| *i != option);
        if checked {
            picked.push(option);
            picked.sort_unstable();
        }
        self.write(index, Some(AnswerValue::Choices(picked)));
    }
}

/// What a rebuilt questionnaire with the same id takes over (see `carry`).
mod carry {
    use std::cell::RefCell;

    use iron_controls::widget_kit::popup_carry::RebuildSlots;
    use iron_engine_core::core::widget::WidgetId;

    use super::QuestionnaireStep;

    // A new instance is the rebuild of a dropped one by layout run
    // (the same run, or the next), as `OpenCarry` decides, not by a
    // 500 ms wall-clock window: a slow rebuild came back at the first step,
    // and another page shown soon after with the same id took the old step.
    iron_thread_store::thread_store! {
        static DROPPED: RefCell<RebuildSlots<QuestionnaireStep>> =
            const { RefCell::new(RebuildSlots::new()) };
    }

    pub(super) fn keep(id: WidgetId, step: QuestionnaireStep) {
        DROPPED.with(|d| d.borrow_mut().keep(id, step));
    }

    pub(super) fn take(id: WidgetId) -> Option<QuestionnaireStep> {
        DROPPED.with(|d| d.borrow_mut().take(id))
    }
}

/// Questions in steps, with per-step validation, Back and Next, conditional
/// jumps and a summary at the end. See the module documentation.
pub struct Md3Questionnaire {
    id: WidgetId,
    label: String,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    shared: Rc<Shared>,
    /// Step whose page is mounted now (`None` before the first layout).
    shown: Option<QuestionnaireStep>,
    /// Parked pages: one per question, then the summary.
    pages: Vec<Option<Box<dyn Widget>>>,
    /// Focus target of each page: its heading.
    heading_ids: Vec<WidgetId>,
    /// Progress steps, step text, current page.
    children: Vec<Box<dyn Widget>>,
    child_nodes: Vec<NodeId>,
    fresh: bool,
    retained: RetainedContainer,
    _subscriptions: Vec<DisposableSubscription>,
    /// Owns the internal signals; declared last so it drops after the children.
    _owner: Owner,
}

impl std::fmt::Debug for Md3Questionnaire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Questionnaire")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("questions", &self.shared.questions.len())
            .field("step", &self.step())
            .finish_non_exhaustive()
    }
}

impl Md3Questionnaire {
    /// A questionnaire over `questions`, reading and writing `answers` (the
    /// app keeps this signal: the answers outlive the widget).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(questions: Vec<Question>, answers: Signal<Answers>) -> Self {
        let owner = Owner::new();
        let retained = RetainedContainer::new();
        let errors = questions
            .iter()
            .map(|_| Signal::new_in(&owner, false))
            .collect();
        let start = if questions.is_empty() {
            QuestionnaireStep::Summary
        } else {
            QuestionnaireStep::Question(0)
        };
        let shared = Rc::new(Shared {
            questions,
            answers,
            step: Signal::new_in(&owner, start),
            strings: Signal::new_in(&owner, StringsRef::default()),
            errors,
            on_finish: RefCell::new(None),
            flags: retained.handle(),
        });
        let mut subscriptions = Vec::new();
        let mut pages = Vec::new();
        let mut heading_ids = Vec::new();
        for index in 0..shared.questions.len() {
            let (page, heading) = question_page(&shared, &owner, index, &mut subscriptions);
            pages.push(Some(page));
            heading_ids.push(heading);
        }
        let (summary, heading) = summary_page(&shared);
        pages.push(Some(summary));
        heading_ids.push(heading);

        let titles: Vec<String> = shared.questions.iter().map(|q| q.title.clone()).collect();
        let steps = Md3Steps::new(String::new(), titles);
        let step_text = {
            let sh = shared.clone();
            Md3Text::new(Prop::derived(move || step_text(&sh)))
                .with_role(TypeRole::LabelLarge)
                .with_color_role(md3_design::ColorRole::OnSurfaceVariant)
        };
        let children: Vec<Box<dyn Widget>> = vec![Box::new(steps), Box::new(step_text)];
        Self {
            id: WidgetId::next(),
            label: String::new(),
            label_bind: None,
            shared,
            shown: None,
            pages,
            heading_ids,
            children,
            child_nodes: Vec::new(),
            fresh: true,
            retained,
            _subscriptions: subscriptions,
            _owner: owner,
        }
    }

    with_id_builder!();

    /// Accessible name of the questionnaire and of its progress steps: a
    /// fixed text or a signal the questionnaire follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.apply_label(label);
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    fn apply_label(&mut self, label: String) {
        self.label = label;
        let name = self.label.clone();
        if let Some(steps) = self.steps_mut() {
            steps.name = name;
        }
    }

    /// Called with the answers (only those on the path walked) when Finish
    /// passes validation and the summary opens.
    pub fn with_on_finish(self, callback: impl Fn(Answers) + 'static) -> Self {
        *self.shared.on_finish.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// Starts at another question (builder).
    pub fn with_step(self, step: QuestionnaireStep) -> Self {
        self.shared.go(step);
        self
    }

    /// The questions.
    pub fn questions(&self) -> &[Question] {
        &self.shared.questions
    }

    /// The answers signal (the one given to [`new`](Self::new)).
    pub fn answers(&self) -> Signal<Answers> {
        self.shared.answers
    }

    /// The step asked for (shown after the next layout).
    pub fn step(&self) -> QuestionnaireStep {
        self.shared.step.try_get_untracked().unwrap_or_default()
    }

    /// True while question `index` shows its validation error.
    pub fn has_error(&self, index: usize) -> bool {
        self.shared
            .errors
            .get(index)
            .and_then(Signal::try_get_untracked)
            .unwrap_or(false)
    }

    /// Indices of the questions walked with the current answers.
    pub fn path(&self) -> Vec<usize> {
        path(&self.shared.questions, &self.shared.answers())
    }

    /// Next (Finish on the last question): validates the current question;
    /// when invalid it shows and announces the error and stays. True when
    /// the step changed.
    #[allow(clippy::should_implement_trait)] // "next" is the questionnaire action, not iteration
    pub fn next(&mut self) -> bool {
        match self.step() {
            QuestionnaireStep::Question(index) => self.shared.next_from(index),
            QuestionnaireStep::Summary => false,
        }
    }

    /// Back to the previous question on the path. False on the first one.
    pub fn back(&mut self) -> bool {
        self.shared.back_from(self.step())
    }

    /// Goes to question `index` (the summary's edit links do this).
    pub fn edit(&mut self, index: usize) -> bool {
        self.shared.edit(index)
    }

    /// Id of the heading that takes the focus on the step `step`.
    pub fn heading_id(&self, step: QuestionnaireStep) -> Option<WidgetId> {
        self.heading_ids.get(self.page_index(step)).copied()
    }

    fn page_index(&self, step: QuestionnaireStep) -> usize {
        match step {
            QuestionnaireStep::Question(index) if index < self.shared.questions.len() => index,
            _ => self.shared.questions.len(),
        }
    }

    fn steps_mut(&mut self) -> Option<&mut Md3Steps> {
        self.children
            .first_mut()
            .and_then(|c| c.as_any_mut().downcast_mut::<Md3Steps>())
    }

    /// Mounts the page of the asked step, parking the shown one.
    fn sync_page(&mut self) {
        let target = match self.step() {
            QuestionnaireStep::Question(i) if i < self.shared.questions.len() => {
                QuestionnaireStep::Question(i)
            }
            _ => QuestionnaireStep::Summary,
        };
        if self.shown == Some(target) {
            return;
        }
        if let Some(shown) = self.shown {
            if self.children.len() > 2 {
                let page = self.children.pop();
                let at = self.page_index(shown);
                if let Some(slot) = self.pages.get_mut(at) {
                    *slot = page;
                }
            }
        }
        let at = self.page_index(target);
        if let Some(page) = self.pages.get_mut(at).and_then(Option::take) {
            self.children.push(page);
        }
        let n = self.shared.questions.len();
        let active = match target {
            QuestionnaireStep::Question(i) => i,
            QuestionnaireStep::Summary => n,
        };
        if let Some(steps) = self.steps_mut() {
            for i in 0..n {
                steps.set_done(i, i < active);
            }
            steps.go_to(active.min(n.saturating_sub(1)));
        }
        if self.shown.is_some() {
            if let Some(heading) = self.heading_ids.get(at) {
                request_focus_after_layout(*heading);
            }
        }
        self.shown = Some(target);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }
}

impl Drop for Md3Questionnaire {
    fn drop(&mut self) {
        if let Some(step) = self.shared.step.try_get_untracked() {
            carry::keep(self.id, step);
        }
    }
}

/// "Question k of n" over the path the answers give, or the summary title.
fn step_text(sh: &Shared) -> String {
    let s = sh.strings();
    match sh.step.get() {
        QuestionnaireStep::Question(index) => {
            let walked = sh.answers.with(|a| path(&sh.questions, a));
            let k = walked
                .iter()
                .position(|i| *i == index)
                .map_or(index + 1, |p| p + 1);
            let n = walked.len().max(k);
            fill(s.quiz_step_template, &[&k.to_string(), &n.to_string()])
        }
        QuestionnaireStep::Summary => s.quiz_summary.to_string(),
    }
}

#[cfg_attr(feature = "inspector", track_caller)]
fn column(gap: f32) -> FlexContainer {
    FlexContainer::new(
        FlexDivStyle::col()
            .with_gap(gap)
            .with_width(CssValue::Percent(100.0)),
    )
}

#[cfg_attr(feature = "inspector", track_caller)]
fn heading(text: impl Into<Prop<String>>) -> Md3Text {
    Md3Text::new(text)
        .with_role(TypeRole::TitleLarge)
        .with_heading_level(2)
        // Selectable text takes the focus: the step heading is where focus lands.
        .with_selectable(true)
}

#[cfg_attr(feature = "inspector", track_caller)]
fn back_button(sh: &Rc<Shared>, step: QuestionnaireStep) -> Md3Button {
    let label = {
        let sh = sh.clone();
        Prop::derived(move || sh.strings().back.to_string())
    };
    let sh = sh.clone();
    Md3Button::new(label, ButtonVariant::Text).with_on_click(move || {
        sh.back_from(step);
    })
}

#[cfg_attr(feature = "inspector", track_caller)]
fn nav_row(children: Vec<Box<dyn Widget>>) -> FlexContainer {
    let justify = if children.len() > 1 {
        iron_engine_core::layout::JustifyContent::SpaceBetween
    } else {
        iron_engine_core::layout::JustifyContent::FlexEnd
    };
    let mut row = FlexContainer::new(
        FlexDivStyle::row()
            .with_gap(FIELD_GAP)
            .with_width(CssValue::Percent(100.0))
            .with_justify_content(justify),
    );
    for child in children {
        row.add_child_box(child);
    }
    row
}

/// Page of question `index`: heading, description, input, error, Back/Next.
fn question_page(
    sh: &Rc<Shared>,
    owner: &Owner,
    index: usize,
    subscriptions: &mut Vec<DisposableSubscription>,
) -> (Box<dyn Widget>, WidgetId) {
    let mut page = column(GAP);
    let Some(question) = sh.questions.get(index) else {
        let title = heading(String::new());
        let id = title.id();
        page.add_child(title);
        return (Box::new(page), id);
    };
    let title = heading(question.title.clone());
    let heading_id = title.id();
    page.add_child(title);
    if let Some(description) = &question.description {
        page.add_child(
            Md3Text::new(description.clone())
                .with_role(TypeRole::BodyMedium)
                .with_color_role(md3_design::ColorRole::OnSurfaceVariant),
        );
    }
    page.add_child_box(input(sh, owner, index, subscriptions));
    // The input shows the error itself where it has a line for it; the
    // others get the message as a text under them.
    if !shows_own_error(&question.kind) {
        let error = error_of(sh, index);
        page.add_child(
            Md3Text::new(Prop::derived(move || error.get().unwrap_or_default()))
                .with_role(TypeRole::BodySmall)
                .with_color_role(md3_design::ColorRole::Error),
        );
    }
    let next_label = {
        let sh = sh.clone();
        Prop::derived(move || {
            let s = sh.strings();
            let last = sh
                .answers
                .with(|a| next_index(&sh.questions, index, a).is_none());
            if last { s.quiz_finish } else { s.quiz_next }.to_string()
        })
    };
    let next = {
        let sh = sh.clone();
        Md3Button::new(next_label, ButtonVariant::Filled).with_on_click(move || {
            sh.next_from(index);
        })
    };
    let mut buttons: Vec<Box<dyn Widget>> = Vec::new();
    if index > 0 {
        buttons.push(Box::new(back_button(
            sh,
            QuestionnaireStep::Question(index),
        )));
    }
    buttons.push(Box::new(next));
    page.add_child(nav_row(buttons));
    (Box::new(page), heading_id)
}

/// The input for the kind of question `index`, filled from the answers.
/// The error of question `index` while it shows: the reason its answer is
/// not accepted, in the current language. Every input of the question takes
/// it (`with_error`), so they all turn invalid together.
fn error_of(sh: &Rc<Shared>, index: usize) -> Prop<Option<String>> {
    let sh = sh.clone();
    let flag = sh.errors.get(index).copied();
    Prop::derived(move || {
        if !flag.is_some_and(|f| f.try_get().unwrap_or(false)) {
            return None;
        }
        let s = sh.strings();
        // The answers are read only while the error shows, so a valid
        // step does not re-derive on every change.
        let violation = sh
            .questions
            .get(index)
            .and_then(|q| sh.answers.with(|a| q.violation(a)));
        Some(violation.map_or_else(|| s.field_required.to_string(), |v| v.message(s)))
    })
}

/// Whether the input of a question of this kind has a line under it for the
/// error message.
fn shows_own_error(kind: &QuestionKind) -> bool {
    matches!(
        kind,
        QuestionKind::SingleChoice(_) | QuestionKind::Text { .. }
    )
}

#[cfg_attr(feature = "inspector", track_caller)]
fn input(
    sh: &Rc<Shared>,
    owner: &Owner,
    index: usize,
    subscriptions: &mut Vec<DisposableSubscription>,
) -> Box<dyn Widget> {
    let Some(question) = sh.questions.get(index) else {
        return Box::new(column(0.0));
    };
    let current = sh.answers().get(&question.id).cloned();
    let title = question.title.clone();
    let required = question.required;
    match &question.kind {
        QuestionKind::SingleChoice(options) => {
            let picked = match current {
                Some(AnswerValue::Choice(i)) => Some(i),
                _ => None,
            };
            let error = error_of(sh, index);
            let sh = sh.clone();
            Box::new(
                Md3RadioGroup::new(title, options.clone(), RadioGroupController::new(picked))
                    .with_required(required)
                    .with_error(error)
                    .with_on_change(move |i| sh.write(index, Some(AnswerValue::Choice(i)))),
            )
        }
        QuestionKind::MultiChoice(options, _, max) => {
            let picked = match current {
                Some(AnswerValue::Choices(picked)) => picked,
                _ => Vec::new(),
            };
            let max = *max;
            let id = question.id.clone();
            let mut list = column(FIELD_GAP);
            for (option, label) in options.iter().enumerate() {
                let state = Signal::new_in(
                    owner,
                    if picked.contains(&option) {
                        CheckState::Checked
                    } else {
                        CheckState::Unchecked
                    },
                );
                let writer = sh.clone();
                subscriptions.push(state.subscribe_disposable(move || {
                    let checked = state.try_get_untracked() == Some(CheckState::Checked);
                    writer.toggle_choice(index, option, checked);
                }));
                // Once the maximum is picked, the other boxes are disabled.
                let full = {
                    let sh = sh.clone();
                    let id = id.clone();
                    Prop::derived(move || {
                        sh.answers.with(|a| match a.get(&id) {
                            Some(AnswerValue::Choices(p)) => p.len() >= max && !p.contains(&option),
                            _ => false,
                        })
                    })
                };
                let mut row = FlexContainer::new(
                    FlexDivStyle::row()
                        .with_gap(FIELD_GAP)
                        .with_align_items(iron_engine_core::layout::AlignItems::Center),
                );
                row.add_child(
                    Md3Checkbox::new(state)
                        .with_label(label.clone())
                        .with_error(error_of(sh, index))
                        .with_disabled(full),
                );
                row.add_child(Md3Text::new(label.clone()).with_role(TypeRole::BodyLarge));
                list.add_child(row);
            }
            Box::new(list)
        }
        QuestionKind::Scale { min, max, labels } => {
            let (low, high) = ((*min).min(*max), (*min).max(*max));
            let points = scale_points(low, high);
            let value = match current {
                Some(AnswerValue::Scale(v)) => Some(v),
                _ => None,
            };
            if (SEGMENTED_BUTTON_MIN_SEGMENTS..=SEGMENTED_BUTTON_MAX_SEGMENTS).contains(&points) {
                let segments = (low..=high)
                    .enumerate()
                    .map(|(i, v)| {
                        let label = match labels.get(i) {
                            Some(label) if labels.len() == points => label.clone(),
                            _ => v.to_string(),
                        };
                        SegmentedButtonSegment::new(label)
                    })
                    .collect();
                let selected: Vec<usize> = value
                    .and_then(|v| usize::try_from(i64::from(v) - i64::from(low)).ok())
                    .into_iter()
                    .collect();
                let writer = sh.clone();
                if let Ok(segmented) =
                    Md3SegmentedButton::new(title.clone(), segments, SegmentedButtonMode::Single)
                {
                    let segmented = segmented
                        .with_required(required)
                        .with_error(error_of(sh, index));
                    return Box::new(segmented.with_selected_indices(selected).with_on_change(
                        move |picked: &[usize]| {
                            let value = picked
                                .first()
                                .and_then(|i| i32::try_from(*i).ok())
                                .map(|i| AnswerValue::Scale(low.saturating_add(i)));
                            writer.write(index, value);
                        },
                    ));
                }
            }
            let writer = sh.clone();
            let steps = u32::try_from(points.saturating_sub(2)).unwrap_or(u32::MAX);
            let slider =
                Md3Slider::new(title, low as f32, high as f32, value.unwrap_or(low) as f32)
                    .with_steps(steps)
                    .with_required(required)
                    .with_error(error_of(sh, index))
                    .with_on_change(move |v| {
                        writer.write(index, Some(AnswerValue::Scale(v.round() as i32)));
                    });
            let mut column = column(0.0);
            column.add_child(slider);
            if let (Some(first), Some(last)) = (labels.first(), labels.last()) {
                if labels.len() >= 2 {
                    let ends: Vec<Box<dyn Widget>> = vec![
                        Box::new(Md3Text::new(first.clone()).with_role(TypeRole::BodySmall)),
                        Box::new(Md3Text::new(last.clone()).with_role(TypeRole::BodySmall)),
                    ];
                    column.add_child(nav_row(ends));
                }
            }
            Box::new(column)
        }
        QuestionKind::Rating(max) => {
            let value = match current {
                Some(AnswerValue::Rating(v)) => v as f32,
                _ => 0.0,
            };
            let sh = sh.clone();
            Box::new(
                Md3Rating::new(title, value)
                    .with_max(*max)
                    .with_on_change(move |v| {
                        let stars = v.round().max(0.0) as u32;
                        sh.write(index, (stars > 0).then_some(AnswerValue::Rating(stars)));
                    }),
            )
        }
        QuestionKind::Text { multiline } => {
            let text = match current {
                Some(AnswerValue::Text(text)) => text,
                _ => String::new(),
            };
            let error = error_of(sh, index);
            let sh = sh.clone();
            let write = move |value: &str| sh.write(index, Some(AnswerValue::Text(value.into())));
            if *multiline {
                Box::new(
                    Md3TextArea::new(title)
                        .with_value(&text)
                        .with_required(required)
                        .with_error(error)
                        .with_on_change(write),
                )
            } else {
                Box::new(
                    Md3TextField::new(title)
                        .with_value(text)
                        .with_required(required)
                        .with_error(error)
                        .with_on_change(write),
                )
            }
        }
    }
}

/// Summary page: one row per question (title, answer, edit link) and Back.
fn summary_page(sh: &Rc<Shared>) -> (Box<dyn Widget>, WidgetId) {
    let mut page = column(GAP);
    let title = {
        let sh = sh.clone();
        heading(Prop::derived(move || sh.strings().quiz_summary.to_string()))
    };
    let heading_id = title.id();
    page.add_child(title);
    let mut list = Md3DescriptionList::new().with_dividers(true);
    for (index, question) in sh.questions.iter().enumerate() {
        let answer = {
            let sh = sh.clone();
            Prop::derived(move || {
                sh.answers.with(|a| {
                    let on_path = path(&sh.questions, a).contains(&index);
                    sh.questions
                        .get(index)
                        .filter(|_| on_path)
                        .and_then(|q| q.answer_text(a))
                        .unwrap_or_else(|| NO_ANSWER.to_string())
                })
            })
        };
        let mut value = FlexContainer::new(FlexDivStyle::col().with_flex_grow(1.0));
        value.add_child(
            Md3Text::new(answer)
                .with_role(TypeRole::BodyMedium)
                .with_selectable(true),
        );
        let edit_label = {
            let sh = sh.clone();
            let title = question.title.clone();
            Prop::derived(move || fill(sh.strings().edit_template, &[&title]))
        };
        let edit = {
            let sh = sh.clone();
            Md3Button::new(edit_label, ButtonVariant::Text)
                .with_icon(md3_icons::Md3IconPaths::EDIT)
                .with_on_click(move || {
                    sh.edit(index);
                })
        };
        let mut row = FlexContainer::new(
            FlexDivStyle::row()
                .with_gap(FIELD_GAP)
                .with_width(CssValue::Percent(100.0))
                .with_align_items(iron_engine_core::layout::AlignItems::Center),
        );
        row.add_child(value);
        row.add_child(edit);
        list = list.with_entry_widget(question.title.clone(), row);
    }
    page.add_child(list);
    if !sh.questions.is_empty() {
        page.add_child(nav_row(vec![Box::new(back_button(
            sh,
            QuestionnaireStep::Summary,
        ))]));
    }
    (Box::new(page), heading_id)
}

impl Widget for Md3Questionnaire {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.shared
            .strings
            .set_if_changed(StringsRef(ctx.strings()));
        if std::mem::take(&mut self.fresh) {
            if let Some(step) = carry::take(self.id) {
                self.shared.go(step);
            }
        }
        self.sync_page();
        let style = FlexDivStyle::col()
            .with_gap(GAP)
            .with_width(CssValue::Percent(100.0));
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_nodes.clear();
        for child in &mut self.children {
            self.child_nodes.push(child.laid_out(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        for child in &mut self.children {
            visit(child.as_mut());
        }
        for page in self.pages.iter_mut().flatten() {
            visit(page.as_mut());
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        for child in &mut self.children {
            child.set_reduced_motion(reduced);
        }
        for page in self.pages.iter_mut().flatten() {
            page.set_reduced_motion(reduced);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self
            .label_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.apply_label(label);
        }
        let mut active = false;
        for child in self.children_mut() {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        active
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.label_bind.as_ref(), &wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
        for page in self.pages.iter_mut().flatten() {
            page.set_wakeup_notifier(wake.clone());
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.label.clone()),
        )
    }
}
