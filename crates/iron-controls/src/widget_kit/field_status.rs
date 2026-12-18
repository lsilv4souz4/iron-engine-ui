//! Field status: the error, the required flag and the supporting text of an
//! input, one model for every component.
//!
//! A component keeps one [`FieldStatus`] and gets its builders, setters and
//! getters from [`field_status_builders!`](crate::field_status_builders), so
//! the names and the behavior are the same everywhere:
//!
//! - `with_error` / `set_error` / `error` / `is_invalid`;
//! - `with_required` / `set_required` / `is_required`;
//! - `with_supporting_text` / `set_supporting_text` / `supporting_text`.
//!
//! There are three sources of error, each in its own slot: the one the app
//! sets (`set_error`), the one a component that owns the field finds in the
//! value it edits through it ([`FieldStatus::set_owner_error`]: a date that
//! does not parse) and the one the component's own validation finds
//! ([`FieldStatus::set_validation`]). None erases another; the message shown
//! is the app's first, then the owner's, then the validation's, and clearing
//! one uncovers the next as it was. [`FieldStatus::is_invalid`] is the one
//! definition of "invalid" that paint, the interaction state
//! ([`FieldStatus::state`]) and the accessibility node
//! ([`FieldStatus::annotate`]) read.
//!
//! A validation that is the required check ("fill in this field") is
//! recorded as such ([`FieldStatus::set_value_missing`],
//! [`FieldStatus::check_required`]): it belongs to the required flag and goes
//! away when the field becomes optional, by the setter or by a bound source.
//!
//! The line under a field (supporting or error text) has one painter,
//! [`paint_support_line`], and one height, [`support_row_height`].
//!
//! A component with no status keeps a null pointer: nothing is allocated,
//! nothing is painted and every query is one test.

use std::borrow::Cow;

use iron_engine_core::core::accessibility::AccessibleNode;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::prop::{Bind, HostWake, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::UiStrings;
use iron_engine_core::text::layout::{wrap_line_ranges, wrap_lines, TextLayout};
use md3_design::app_style::InteractionState;
use md3_design::color::{Argb, DynamicScheme};

/// What a status change marks on the component: the support row may change
/// height, the colors and the texts change.
pub const STATUS_DIRTY: Dirty = Dirty::LAYOUT.union(Dirty::PAINT).union(Dirty::TEXT);

/// The marker a required field shows after its label.
pub const REQUIRED_MARKER: &str = "*";

/// Side inset of the support line, in dp (the field's text inset).
pub const SUPPORT_INSET: f32 = 16.0;

#[derive(Debug, Clone, PartialEq, Default)]
struct Status {
    /// The error set by the app.
    error: Option<String>,
    /// The error found by the component that owns the field.
    owner: Option<String>,
    /// The error message of the component's own validation.
    validation: Option<String>,
    /// The component's own validation found the value invalid.
    flagged: bool,
    /// That validation is the required check: the value is missing.
    missing: bool,
    required: bool,
    supporting: Option<String>,
    error_bind: Option<Bind<Option<String>>>,
    required_bind: Option<Bind<bool>>,
    supporting_bind: Option<Bind<String>>,
}

impl Status {
    fn is_empty(&self) -> bool {
        self.error.is_none()
            && self.owner.is_none()
            && self.validation.is_none()
            && !self.flagged
            && !self.missing
            && !self.required
            && self.supporting.is_none()
            && self.error_bind.is_none()
            && self.required_bind.is_none()
            && self.supporting_bind.is_none()
    }
}

/// The error, the required flag and the supporting text of one input.
///
/// One pointer wide; empty until something is set.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FieldStatus(Option<Box<Status>>);

impl FieldStatus {
    /// No error, not required, no supporting text.
    pub const fn new() -> Self {
        Self(None)
    }

    /// Nothing is set and nothing is bound.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Changes one field; `true` when the value changed. A status left with
    /// nothing set is dropped, so it compares equal to a new one.
    fn change<T: PartialEq>(
        &mut self,
        value: T,
        is_default: bool,
        field: impl Fn(&mut Status) -> &mut T,
    ) -> bool {
        if self.0.is_none() && is_default {
            return false;
        }
        let status = self.0.get_or_insert_with(Default::default);
        let slot = field(status);
        let changed = *slot != value;
        *slot = value;
        if status.is_empty() {
            self.0 = None;
        }
        changed
    }

    /// The error message to show: the one the app set, else the one of the
    /// component that owns the field, else the one of the component's own
    /// validation.
    #[inline]
    pub fn error(&self) -> Option<&str> {
        let status = self.0.as_deref()?;
        status
            .error
            .as_deref()
            .or(status.owner.as_deref())
            .or(status.validation.as_deref())
    }

    /// The error the app set ([`Self::set_error`]), whatever the validation says.
    pub fn app_error(&self) -> Option<&str> {
        self.0.as_deref()?.error.as_deref()
    }

    /// The error of the component that owns the field
    /// ([`Self::set_owner_error`]).
    pub fn owner_error(&self) -> Option<&str> {
        self.0.as_deref()?.owner.as_deref()
    }

    /// The message of the component's own validation ([`Self::set_validation`]).
    pub fn validation_error(&self) -> Option<&str> {
        self.0.as_deref()?.validation.as_deref()
    }

    /// The component's own validation is the required check and found the
    /// value missing ([`Self::set_value_missing`]).
    #[inline]
    pub fn is_value_missing(&self) -> bool {
        self.0.as_deref().is_some_and(|s| s.missing)
    }

    /// The component's own validation rejected the value, with or without a
    /// message (the app's error and the owner's are not read).
    #[inline]
    pub fn is_rejected(&self) -> bool {
        self.0.as_deref().is_some_and(|s| s.flagged)
    }

    /// The one definition of "invalid": the app set an error, the component
    /// that owns the field found one, or the component's own validation
    /// rejected the value.
    #[inline]
    pub fn is_invalid(&self) -> bool {
        self.0.as_deref().is_some_and(|s| {
            s.error.is_some() || s.owner.is_some() || s.validation.is_some() || s.flagged
        })
    }

    /// The field must be filled in.
    #[inline]
    pub fn is_required(&self) -> bool {
        self.0.as_deref().is_some_and(|s| s.required)
    }

    /// The help text (replaced by the error while one shows).
    pub fn supporting_text(&self) -> Option<&str> {
        self.0.as_deref()?.supporting.as_deref()
    }

    /// The text of the line under the field: the error, else the supporting
    /// text; `None` when that text is empty.
    #[inline]
    pub fn support_text(&self) -> Option<&str> {
        let status = self.0.as_deref()?;
        status
            .error
            .as_deref()
            .or(status.owner.as_deref())
            .or(status.validation.as_deref())
            .or(status.supporting.as_deref())
            .filter(|text| !text.is_empty())
    }

    /// Sets or clears the app's error; `true` when it changed. An empty
    /// message marks the value invalid without a text.
    pub fn set_error(&mut self, error: Option<String>) -> bool {
        let none = error.is_none();
        self.change(error, none, |s| &mut s.error)
    }

    /// Sets or clears the error of the component that owns the field (a
    /// date field over a text field: "not a date"); `true` when it changed.
    /// It has its own slot: the app's error and the result of the field's
    /// own validation stay as they are, and clearing it uncovers them.
    pub fn set_owner_error(&mut self, error: Option<String>) -> bool {
        let none = error.is_none();
        self.change(error, none, |s| &mut s.owner)
    }

    /// Records the result of the component's own validation: whether the
    /// value is invalid and the message to show. The app's error and the
    /// owner's are left as they are. `true` when something changed.
    ///
    /// A result that is the required check goes through
    /// [`Self::set_value_missing`] instead.
    pub fn set_validation(&mut self, invalid: bool, message: Option<String>) -> bool {
        self.record(invalid, message, false)
    }

    /// Records that the component's own validation found a required value
    /// missing, with the message to show. The result belongs to the
    /// required flag: [`Self::set_required`] clears it when the field
    /// becomes optional. `true` when something changed.
    pub fn set_value_missing(&mut self, message: Option<String>) -> bool {
        self.record(true, message, true)
    }

    fn record(&mut self, invalid: bool, message: Option<String>, missing: bool) -> bool {
        let none = message.is_none();
        let mut changed = self.change(invalid, !invalid, |s| &mut s.flagged);
        changed |= self.change(missing, !missing, |s| &mut s.missing);
        self.change(message, none, |s| &mut s.validation) || changed
    }

    /// The required check, for a component that knows whether it is filled
    /// in: a required field left empty gets the localized "fill in this
    /// field" as its validation error; a filled or optional one has it
    /// cleared. Call it on blur and on submit (and after an edit, to clear).
    /// `true` when something changed.
    pub fn check_required(&mut self, filled: bool, strings: &UiStrings) -> bool {
        if self.is_required() && !filled {
            self.set_value_missing(Some(strings.field_required.to_owned()))
        } else {
            self.set_validation(false, None)
        }
    }

    /// Makes the field required or optional; `true` when something changed.
    /// A field that becomes optional loses the error of the required check
    /// ([`Self::set_value_missing`]); any other validation result stays.
    pub fn set_required(&mut self, required: bool) -> bool {
        let mut changed = self.change(required, !required, |s| &mut s.required);
        if !required && self.is_value_missing() {
            changed |= self.set_validation(false, None);
        }
        changed
    }

    /// Sets or clears the help text; `true` when it changed. An empty text
    /// is no text.
    pub fn set_supporting_text(&mut self, text: Option<String>) -> bool {
        let text = text.filter(|t| !t.is_empty());
        let none = text.is_none();
        self.change(text, none, |s| &mut s.supporting)
    }

    fn marked<T: Clone + PartialEq + 'static>(
        bind: Option<Bind<T>>,
        flags: Option<DirtyFlags>,
    ) -> Option<Bind<T>> {
        match (bind, flags) {
            (Some(bind), Some(flags)) => Some(bind.marking(flags, STATUS_DIRTY)),
            (bind, _) => bind,
        }
    }

    fn rebind<T: Clone + PartialEq + 'static>(
        &mut self,
        bind: Option<Bind<T>>,
        field: impl Fn(&mut Status) -> &mut Option<Bind<T>>,
    ) {
        if self.0.is_none() && bind.is_none() {
            return;
        }
        let status = self.0.get_or_insert_with(Default::default);
        *field(status) = bind;
        if status.is_empty() {
            self.0 = None;
        }
    }

    /// The app's error from a fixed value or a reactive source. A change of
    /// the source marks `flags` (the component's node) with
    /// [`STATUS_DIRTY`]; the component applies it with [`Self::sync`].
    pub fn bind_error(&mut self, error: Prop<Option<String>>, flags: Option<DirtyFlags>) {
        let (value, bind) = error.into_parts();
        self.set_error(value);
        self.rebind(Self::marked(bind, flags), |s| &mut s.error_bind);
    }

    /// The required flag from a fixed value or a reactive source (see
    /// [`Self::bind_error`]).
    pub fn bind_required(&mut self, required: Prop<bool>, flags: Option<DirtyFlags>) {
        let (value, bind) = required.into_parts();
        self.set_required(value);
        self.rebind(Self::marked(bind, flags), |s| &mut s.required_bind);
    }

    /// The help text from a fixed value or a reactive source (see
    /// [`Self::bind_error`]). An empty text is no text.
    pub fn bind_supporting_text(&mut self, text: Prop<String>, flags: Option<DirtyFlags>) {
        let (value, bind) = text.into_parts();
        self.set_supporting_text(Some(value));
        self.rebind(Self::marked(bind, flags), |s| &mut s.supporting_bind);
    }

    /// Applies what the reactive sources changed; `true` when the status
    /// changed. Call from `tick` and `layout`. One test without sources.
    #[inline]
    pub fn sync(&mut self) -> bool {
        match self.0.as_deref() {
            Some(status)
                if status.error_bind.is_some()
                    || status.required_bind.is_some()
                    || status.supporting_bind.is_some() =>
            {
                self.sync_binds()
            }
            _ => false,
        }
    }

    fn sync_binds(&mut self) -> bool {
        let Some(status) = self.0.as_deref() else {
            return false;
        };
        let error = status.error_bind.as_ref().and_then(Bind::take);
        let required = status.required_bind.as_ref().and_then(Bind::take);
        let supporting = status.supporting_bind.as_ref().and_then(Bind::take);
        let mut changed = false;
        if let Some(error) = error {
            changed |= self.set_error(error);
        }
        if let Some(required) = required {
            changed |= self.set_required(required);
        }
        if let Some(text) = supporting {
            changed |= self.set_supporting_text(Some(text));
        }
        changed
    }

    /// Hands the host's wake to the reactive sources (call from
    /// `set_wakeup_notifier`).
    pub fn set_wake(&self, wake: &HostWake) {
        if let Some(status) = self.0.as_deref() {
            Bind::wake(status.error_bind.as_ref(), wake);
            Bind::wake(status.required_bind.as_ref(), wake);
            Bind::wake(status.supporting_bind.as_ref(), wake);
        }
    }

    /// `state` with the error state of the style by state set when the
    /// field is invalid.
    #[inline]
    pub fn state(&self, state: InteractionState) -> InteractionState {
        if self.is_invalid() {
            state.error(true)
        } else {
            state
        }
    }

    /// `node` with what the status tells a screen reader: required, invalid,
    /// and the error or supporting text as the description when the node
    /// has none.
    pub fn annotate(&self, mut node: AccessibleNode) -> AccessibleNode {
        let Some(status) = self.0.as_deref() else {
            return node;
        };
        if status.required {
            node = node.with_required(true);
        }
        if self.is_invalid() {
            node = node.with_invalid(true);
        }
        // The error is the description while it shows; the supporting text
        // only fills a description the component did not give.
        let text = match self.error().filter(|text| !text.is_empty()) {
            Some(error) => Some(error),
            None if node.description.is_none() => self.support_text(),
            None => None,
        };
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            node = node.with_description(Some(text.to_owned()));
        }
        node
    }

    /// `label` as a required field shows it: followed by
    /// [`REQUIRED_MARKER`]. Unchanged (and not copied) when the field is
    /// optional or has no label.
    pub fn label<'a>(&self, label: &'a str) -> Cow<'a, str> {
        if self.is_required() && !label.is_empty() {
            Cow::Owned(format!("{label}{REQUIRED_MARKER}"))
        } else {
            Cow::Borrowed(label)
        }
    }

    /// Everything of the status a layout reads (the text of the support
    /// line and the marker on the label), for a layout key.
    pub fn layout_key(&self) -> (Option<&str>, bool) {
        (self.support_text(), self.is_required())
    }

    /// Height of the support line for a component `width` dp wide: 0 with
    /// no error and no supporting text.
    pub fn row_height(&self, metrics: UiMetrics, width: f32) -> f32 {
        match self.support_text() {
            Some(text) => support_row_height(metrics, Some(text), None, width),
            None => 0.0,
        }
    }

    /// Paints the support line (the error in the error color, else the
    /// supporting text) with the row's top at `top`, inset [`SUPPORT_INSET`]
    /// from the sides of `rect`. Nothing without a text.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_row(
        &self,
        metrics: UiMetrics,
        rect: LayoutRect,
        top: f32,
        clip: LayoutRect,
        theme: &ThemeManager,
        disabled: bool,
        rtl: bool,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let Some(text) = self.support_text() else {
            return;
        };
        let line = SupportLine {
            text,
            invalid: self.is_invalid(),
            disabled,
            rtl,
            reserved: 0.0,
            inset: SUPPORT_INSET,
        };
        paint_support_line(metrics, &line, rect, top, clip, theme, out);
    }
}

/// `field_status_builders!` generates the same status API on a component:
///
/// - `with_error(impl Into<Prop<Option<String>>>)`, `bind_error`,
///   `set_error(Option<String>)`, `error()`, `is_invalid()`;
/// - `with_required(impl Into<Prop<bool>>)`, `bind_required`,
///   `set_required(bool)`, `is_required()`;
/// - `with_supporting_text(impl Into<Prop<String>>)`, `bind_supporting_text`,
///   `set_supporting_text(Option<String>)`, `supporting_text()`.
///
/// Forms, inside an `impl` block:
///
/// - `field status, retained retained`: the component keeps a
///   [`FieldStatus`] in `self.status` and a `Retained` in `self.retained`
///   (any field paths), marked with [`STATUS_DIRTY`] on a change;
/// - `field status, flags |this| expr`: the marks are a `DirtyFlags` handle
///   given by `expr` (`flags |this| this.core.flags()`);
/// - `delegate |this| expr`: the status lives in an inner component that has
///   these same methods (`delegate |this| this.field`). When reading and
///   writing take different expressions, give both (`delegate |this|
///   this.host.anchor(), mut this.host.anchor_mut()`); `invalid expr` adds
///   the owner's own validation to `is_invalid`; `then method` calls
///   `self.method()` after a change;
/// - add `, no_supporting` for a component with no place for a line under
///   it: the supporting-text methods are left out.
///
/// A separate invocation adds the app's validators to a text-bearing field
/// (see [`field_validation`](crate::widget_kit::field_validation)):
/// `with_validator(impl Fn(&str) -> Option<String>)`, `add_validator`,
/// `with_async_validator(delay_ms: u64, impl Fn(String, ValidationResponder))`,
/// `set_async_validator` and `is_validating()`. Forms:
///
/// - `validators field validation, flags |this| expr`: the component keeps a
///   [`FieldValidation`](crate::widget_kit::field_validation::FieldValidation)
///   in `self.validation`, and `expr` gives its `DirtyFlags` (an answer
///   marks them);
/// - `validators delegate |this| expr` (or `expr, mut expr_mut`), with an
///   optional `, then method`: an inner component has these same methods.
#[macro_export]
macro_rules! field_status_builders {
    (validators field $($field:ident).+, flags |$t:ident| $flags:expr) => {
        $crate::field_status_builders!(
            @validators [|$t, validator| {
                let flags = $flags;
                $t.$($field).+.add_validator(::std::rc::Rc::new(validator));
                $t.$($field).+.set_flags(flags.clone());
                flags.mark($crate::widget_kit::field_validation::VALIDATION_DIRTY);
            }]
            [|$t, delay, validator| {
                let flags = $flags;
                $t.$($field).+.set_async_validator(
                    ::std::time::Duration::from_millis(delay),
                    ::std::rc::Rc::new(validator),
                );
                $t.$($field).+.set_flags(flags.clone());
                flags.mark(
                    $crate::widget_kit::field_validation::VALIDATION_DIRTY
                        .union(::iron_engine_core::core::dirty::Dirty::LAYOUT),
                );
            }]
            [|$t| $t.$($field).+.is_validating()]
        );
    };
    (validators delegate |$t:ident| $inner:expr $(, then $after:ident)?) => {
        $crate::field_status_builders!(
            validators delegate |$t| $inner, mut $inner $(, then $after)?
        );
    };
    (validators delegate |$t:ident| $inner:expr, mut $inner_mut:expr $(, then $after:ident)?) => {
        $crate::field_status_builders!(
            @validators [|$t, validator| { $inner_mut.add_validator(validator); $($t.$after();)? }]
            [|$t, delay, validator| {
                $inner_mut.set_async_validator(delay, validator);
                $($t.$after();)?
            }]
            [|$t| $inner.is_validating()]
        );
    };
    (@validators [|$av:ident, $avf:ident| $add:expr]
        [|$sa:ident, $sad:ident, $saf:ident| $set_async:expr]
        [|$iv:ident| $validating:expr]
    ) => {
        /// Adds a validator of the text, run at the moments of the
        /// component's own validation (focus leaving, submit, and each edit
        /// once one of those ran), after its built-in rules: a built-in error
        /// wins. `Some(message)` rejects the text and shows the message as
        /// the component's own validation error; `None` accepts it. An empty
        /// text is not given to it (that is the required flag's question).
        #[must_use]
        pub fn with_validator(
            mut self,
            validator: impl Fn(&str) -> Option<String> + 'static,
        ) -> Self {
            self.add_validator(validator);
            self
        }

        /// [`with_validator`](Self::with_validator) on a component already
        /// built: the validator runs after the ones added before it.
        pub fn add_validator(&mut self, validator: impl Fn(&str) -> Option<String> + 'static) {
            let $av = self;
            let $avf = validator;
            $add;
        }

        /// Sets a validator that answers later (a server asked whether a
        /// name is free). It runs once the synchronous rules passed: after
        /// an edit it waits `delay_ms` after the last edit; on focus leaving,
        /// on submit and after a value set by the app it runs at once. It
        /// gets the text and a [`ValidationResponder`](crate::widget_kit::field_validation::ValidationResponder)
        /// to answer through, from the UI thread; an answer for a text that
        /// changed since is dropped. While it waits the component shows a
        /// spinner and reports busy, and a submit waits for the answer.
        #[must_use]
        pub fn with_async_validator(
            mut self,
            delay_ms: u64,
            validator: impl Fn(String, $crate::widget_kit::field_validation::ValidationResponder)
                + 'static,
        ) -> Self {
            self.set_async_validator(delay_ms, validator);
            self
        }

        /// [`with_async_validator`](Self::with_async_validator) on a
        /// component already built; replaces the one set before.
        pub fn set_async_validator(
            &mut self,
            delay_ms: u64,
            validator: impl Fn(String, $crate::widget_kit::field_validation::ValidationResponder)
                + 'static,
        ) {
            let $sa = self;
            let $sad = delay_ms;
            let $saf = validator;
            $set_async;
        }

        /// An asynchronous validator waits for its delay or its answer.
        pub fn is_validating(&self) -> bool {
            let $iv = self;
            $validating
        }
    };
    (field $($field:ident).+, retained $($retained:ident).+ $(, $opt:ident)?) => {
        $crate::field_status_builders!(
            @api [|this, value| this.$($field).+.bind_error(value, Some(this.$($retained).+.handle()))]
            [|this, value| if this.$($field).+.set_error(value) {
                this.$($retained).+.mark($crate::widget_kit::field_status::STATUS_DIRTY);
            }]
            [|this| this.$($field).+.error()]
            [|this| this.$($field).+.is_invalid()]
            [|this, value| this.$($field).+.bind_required(value, Some(this.$($retained).+.handle()))]
            [|this, value| if this.$($field).+.set_required(value) {
                this.$($retained).+.mark($crate::widget_kit::field_status::STATUS_DIRTY);
            }]
            [|this| this.$($field).+.is_required()]
            [|this, value| this.$($field).+.bind_supporting_text(value, Some(this.$($retained).+.handle()))]
            [|this, value| if this.$($field).+.set_supporting_text(value) {
                this.$($retained).+.mark($crate::widget_kit::field_status::STATUS_DIRTY);
            }]
            [|this| this.$($field).+.supporting_text()]
            $($opt)?
        );
    };
    (field $($field:ident).+, flags |$t:ident| $flags:expr $(, $opt:ident)?) => {
        $crate::field_status_builders!(
            @api [|$t, value| { let flags = $flags; $t.$($field).+.bind_error(value, Some(flags)) }]
            [|$t, value| if $t.$($field).+.set_error(value) {
                $flags.mark($crate::widget_kit::field_status::STATUS_DIRTY);
            }]
            [|$t| $t.$($field).+.error()]
            [|$t| $t.$($field).+.is_invalid()]
            [|$t, value| { let flags = $flags; $t.$($field).+.bind_required(value, Some(flags)) }]
            [|$t, value| if $t.$($field).+.set_required(value) {
                $flags.mark($crate::widget_kit::field_status::STATUS_DIRTY);
            }]
            [|$t| $t.$($field).+.is_required()]
            [|$t, value| { let flags = $flags; $t.$($field).+.bind_supporting_text(value, Some(flags)) }]
            [|$t, value| if $t.$($field).+.set_supporting_text(value) {
                $flags.mark($crate::widget_kit::field_status::STATUS_DIRTY);
            }]
            [|$t| $t.$($field).+.supporting_text()]
            $($opt)?
        );
    };
    (delegate |$t:ident| $inner:expr $(, then $after:ident)? $(; $opt:ident)?) => {
        $crate::field_status_builders!(
            delegate |$t| $inner, mut $inner $(, then $after)? $(; $opt)?
        );
    };
    (delegate |$t:ident| $inner:expr, mut $inner_mut:expr
        $(, then $after:ident)? $(; $opt:ident)?) => {
        $crate::field_status_builders!(
            delegate |$t| $inner, mut $inner_mut, invalid $inner.is_invalid()
            $(, then $after)? $(; $opt)?
        );
    };
    (delegate |$t:ident| $inner:expr, mut $inner_mut:expr, invalid $invalid:expr
        $(, then $after:ident)? $(; $opt:ident)?) => {
        $crate::field_status_builders!(
            @api [|$t, value| { $inner_mut.bind_error(value); $($t.$after();)? }]
            [|$t, value| { $inner_mut.set_error(value); $($t.$after();)? }]
            [|$t| $inner.error()]
            [|$t| $invalid]
            [|$t, value| { $inner_mut.bind_required(value); $($t.$after();)? }]
            [|$t, value| { $inner_mut.set_required(value); $($t.$after();)? }]
            [|$t| $inner.is_required()]
            [|$t, value| { $inner_mut.bind_supporting_text(value); $($t.$after();)? }]
            [|$t, value| { $inner_mut.set_supporting_text(value); $($t.$after();)? }]
            [|$t| $inner.supporting_text()]
            $($opt)?
        );
    };
    (@api [|$be:ident, $bev:ident| $bind_error:expr]
        [|$se:ident, $sev:ident| $set_error:expr]
        [|$ge:ident| $error:expr]
        [|$gi:ident| $invalid:expr]
        [|$br:ident, $brv:ident| $bind_required:expr]
        [|$sr:ident, $srv:ident| $set_required:expr]
        [|$gr:ident| $required:expr]
        [|$bs:ident, $bsv:ident| $bind_supporting:expr]
        [|$ss:ident, $ssv:ident| $set_supporting:expr]
        [|$gs:ident| $supporting:expr]
        $($opt:ident)?
    ) => {
        /// The error of this input, from a fixed value or a reactive source:
        /// `Some(message)` paints the error colors, marks the value invalid
        /// for the style by state and the screen reader, and shows the
        /// message where the component has a line for it; `None` clears it.
        /// The component's own validation never erases it.
        #[must_use]
        pub fn with_error(
            mut self,
            error: impl Into<::iron_engine_core::core::prop::Prop<Option<String>>>,
        ) -> Self {
            self.bind_error(error);
            self
        }

        /// [`with_error`](Self::with_error) on a component already built.
        pub fn bind_error(
            &mut self,
            error: impl Into<::iron_engine_core::core::prop::Prop<Option<String>>>,
        ) {
            let $be = self;
            let $bev = error.into();
            $bind_error;
        }

        /// Sets or clears the app's error; lays out and repaints when it
        /// changed.
        pub fn set_error(&mut self, error: Option<String>) {
            let $se = self;
            let $sev = error;
            $set_error;
        }

        /// The error message showing: the app's, else the one of the
        /// component's own validation.
        pub fn error(&self) -> Option<&str> {
            let $ge = self;
            $error
        }

        /// Whether the value is invalid: the app set an error or the
        /// component's own validation rejected the value. Paint, the style
        /// by state and the accessibility node all read this.
        pub fn is_invalid(&self) -> bool {
            let $gi = self;
            $invalid
        }

        /// Makes the input required, with a fixed value or a reactive
        /// source. A labelled field shows the required marker after its
        /// label; the screen reader hears "required".
        #[must_use]
        pub fn with_required(
            mut self,
            required: impl Into<::iron_engine_core::core::prop::Prop<bool>>,
        ) -> Self {
            self.bind_required(required);
            self
        }

        /// [`with_required`](Self::with_required) on a component already built.
        pub fn bind_required(
            &mut self,
            required: impl Into<::iron_engine_core::core::prop::Prop<bool>>,
        ) {
            let $br = self;
            let $brv = required.into();
            $bind_required;
        }

        /// Makes the input required or optional; lays out and repaints when
        /// it changed.
        pub fn set_required(&mut self, required: bool) {
            let $sr = self;
            let $srv = required;
            $set_required;
        }

        /// Whether the input is required.
        pub fn is_required(&self) -> bool {
            let $gr = self;
            $required
        }

        $crate::field_status_builders!(
            @supporting [|$bs, $bsv| $bind_supporting]
            [|$ss, $ssv| $set_supporting]
            [|$gs| $supporting]
            $($opt)?
        );
    };
    (@supporting [|$bs:ident, $bsv:ident| $bind_supporting:expr]
        [|$ss:ident, $ssv:ident| $set_supporting:expr]
        [|$gs:ident| $supporting:expr]
        no_supporting
    ) => {};
    (@supporting [|$bs:ident, $bsv:ident| $bind_supporting:expr]
        [|$ss:ident, $ssv:ident| $set_supporting:expr]
        [|$gs:ident| $supporting:expr]
    ) => {
        /// Help text under the component, from a fixed value or a reactive
        /// source; the error replaces it while one shows. An empty text is
        /// no text.
        #[must_use]
        pub fn with_supporting_text(
            mut self,
            text: impl Into<::iron_engine_core::core::prop::Prop<String>>,
        ) -> Self {
            self.bind_supporting_text(text);
            self
        }

        /// [`with_supporting_text`](Self::with_supporting_text) on a
        /// component already built.
        pub fn bind_supporting_text(
            &mut self,
            text: impl Into<::iron_engine_core::core::prop::Prop<String>>,
        ) {
            let $bs = self;
            let $bsv = text.into();
            $bind_supporting;
        }

        /// A new help text, or none; lays the component out again when it
        /// changed.
        pub fn set_supporting_text(&mut self, text: Option<String>) {
            let $ss = self;
            let $ssv = text;
            $set_supporting;
        }

        /// The help text (not the error).
        pub fn supporting_text(&self) -> Option<&str> {
            let $gs = self;
            $supporting
        }
    };
}

/// One line of the support row to paint (see [`paint_support_line`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SupportLine<'a> {
    /// The error or supporting text.
    pub text: &'a str,
    /// The text is an error: painted in the error color.
    pub invalid: bool,
    /// The component is disabled.
    pub disabled: bool,
    /// Right-to-left layout: the text starts at the right edge.
    pub rtl: bool,
    /// Room kept at the end of the row for something else (a counter).
    pub reserved: f32,
    /// Inset from the sides of the component.
    pub inset: f32,
}

/// One wrapped line of the support row, placed.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedSupportLine {
    /// The line's text.
    pub text: String,
    /// The bytes of the whole support text this line holds.
    pub range: std::ops::Range<usize>,
    /// Left edge of the text.
    pub x: f32,
    /// Baseline of the text.
    pub baseline: f32,
}

/// The type style of the support row (body small).
pub fn support_style(metrics: UiMetrics) -> TypeStyle {
    metrics.type_style(TypeRole::BodySmall)
}

/// The color of the support row: the error role for an error, else the
/// variant content color; a disabled component dims its supporting text.
pub fn support_color(scheme: &DynamicScheme, invalid: bool, disabled: bool) -> Argb {
    if invalid {
        scheme.error
    } else if disabled {
        scheme.on_surface.with_alpha(97)
    } else {
        scheme.on_surface_variant
    }
}

/// Height of the row under a field for a width: the supporting or error
/// text `support`, wrapped, beside the widest counter text `counter`. 0 with
/// neither.
pub fn support_row_height(
    metrics: UiMetrics,
    support: Option<&str>,
    counter: Option<&str>,
    width: f32,
) -> f32 {
    let style = support_style(metrics);
    let counter_w = counter.map_or(0.0, |c| TextLayout::shape(c, style.size).width + 16.0);
    let lines = support.filter(|s| !s.is_empty()).map_or(0, |s| {
        wrap_lines(
            s,
            style.size,
            (width - 2.0 * SUPPORT_INSET - counter_w).max(1.0),
        )
        .len()
    });
    if lines == 0 && counter.is_none() {
        0.0
    } else {
        metrics.text_height(4.0 + 16.0 * lines.max(1) as f32)
    }
}

/// Wraps and places the lines of the support row whose top is `top`, inside
/// `rect` (the component's box).
pub fn place_support_lines(
    metrics: UiMetrics,
    line: &SupportLine<'_>,
    rect: LayoutRect,
    top: f32,
) -> Vec<PlacedSupportLine> {
    let style = support_style(metrics);
    let line_h = metrics.text_height(16.0);
    wrap_line_ranges(
        line.text,
        style.size,
        (rect.width - 2.0 * line.inset - line.reserved).max(1.0),
    )
    .iter()
    .enumerate()
    .map(|(index, range)| {
        let text = line.text.get(range.clone()).unwrap_or_default().to_owned();
        let x = if line.rtl {
            let width = TextLayout::shape_styled(&text, &style).width;
            rect.x + rect.width - line.inset - width
        } else {
            rect.x + line.inset
        };
        PlacedSupportLine {
            text,
            range: range.clone(),
            x,
            baseline: top + (index as f32 + 1.0) * line_h,
        }
    })
    .collect()
}

/// The one painter of the line under a field: the supporting or error text
/// in body small, in the error color when `line.invalid`, wrapped to the
/// width of `rect`, with the row's top at `top`.
pub fn paint_support_line(
    metrics: UiMetrics,
    line: &SupportLine<'_>,
    rect: LayoutRect,
    top: f32,
    clip: LayoutRect,
    theme: &ThemeManager,
    out: &mut Vec<TextDrawCommand>,
) {
    if line.text.is_empty() {
        return;
    }
    let style = support_style(metrics);
    let color = support_color(theme.scheme(), line.invalid, line.disabled).to_linear_f32_rgba();
    let clip = clip.intersect(rect).to_array();
    for placed in place_support_lines(metrics, line, rect, top) {
        out.push(TextDrawCommand::styled(
            placed.text,
            placed.x,
            placed.baseline,
            &style,
            color,
            clip,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::graph::Signal;

    #[test]
    fn an_empty_status_allocates_nothing_and_equals_a_new_one() {
        let mut status = FieldStatus::new();
        assert!(status.is_empty());
        assert!(!status.set_error(None));
        assert!(!status.set_required(false));
        assert!(!status.set_supporting_text(Some(String::new())));
        assert!(!status.set_validation(false, None));
        assert!(status.is_empty());
        assert!(status.set_error(Some("x".into())));
        assert!(status.set_error(None));
        assert_eq!(status, FieldStatus::new());
        assert_eq!(
            std::mem::size_of::<FieldStatus>(),
            std::mem::size_of::<usize>()
        );
    }

    #[test]
    fn the_app_error_and_the_validation_are_separate_sources() {
        let mut status = FieldStatus::new();
        status.set_error(Some("From the app".into()));
        status.set_validation(true, Some("From the field".into()));
        assert_eq!(status.error(), Some("From the app"));
        // A valid value clears the validation only.
        status.set_validation(false, None);
        assert_eq!(status.error(), Some("From the app"));
        assert!(status.is_invalid());
        status.set_validation(true, Some("From the field".into()));
        status.set_error(None);
        assert_eq!(status.error(), Some("From the field"));
        assert!(status.is_invalid());
        // A validation with no message is invalid too.
        status.set_validation(true, None);
        assert!(status.is_invalid() && status.error().is_none());
    }

    #[test]
    fn the_owner_error_has_its_own_slot() {
        let mut status = FieldStatus::new();
        status.set_value_missing(Some("Fill in".into()));
        // The owner has nothing to say: the field's own result is untouched.
        assert!(!status.set_owner_error(None));
        assert_eq!(status.error(), Some("Fill in"));
        // The owner's error shows over the field's, under the app's.
        assert!(status.set_owner_error(Some("Not a date".into())));
        assert_eq!(status.error(), Some("Not a date"));
        assert_eq!(status.support_text(), Some("Not a date"));
        status.set_error(Some("From the app".into()));
        assert_eq!(status.error(), Some("From the app"));
        status.set_error(None);
        // A valid value clears the validation only.
        status.set_validation(false, None);
        assert_eq!(status.error(), Some("Not a date"));
        assert!(status.is_invalid());
        status.set_value_missing(Some("Fill in".into()));
        assert!(status.set_owner_error(None));
        assert_eq!(status.error(), Some("Fill in"));
        assert_eq!(status.validation_error(), Some("Fill in"));
        assert!(status.is_invalid());
        status.set_validation(false, None);
        assert_eq!(status, FieldStatus::new());
    }

    #[test]
    fn an_optional_field_loses_the_required_error_only() {
        let strings = UiStrings::of(iron_engine_core::locale::Locale::EnUs);
        // By the setter.
        let mut status = FieldStatus::new();
        status.set_required(true);
        assert!(status.check_required(false, strings));
        assert!(status.is_value_missing() && status.is_invalid());
        assert!(status.set_required(false));
        assert_eq!(status, FieldStatus::new());
        // By the bound source.
        let required = Signal::new(true);
        let mut status = FieldStatus::new();
        status.bind_required(required.into(), None);
        status.check_required(false, strings);
        assert_eq!(status.error(), Some(strings.field_required));
        required.set(false);
        assert!(status.sync());
        assert!(!status.is_invalid() && status.error().is_none());
        required.dispose();
        // Another validation result is not the required flag's.
        let mut status = FieldStatus::new();
        status.set_required(true);
        status.set_validation(true, Some("Three digits".into()));
        status.set_required(false);
        assert_eq!(status.error(), Some("Three digits"));
        // A filled value replaces the required result with its own.
        status.set_required(true);
        status.set_value_missing(Some("Fill in".into()));
        status.set_validation(true, Some("Three digits".into()));
        assert!(!status.is_value_missing());
        status.set_required(false);
        assert_eq!(status.error(), Some("Three digits"));
    }

    #[test]
    fn the_support_text_is_the_error_else_the_supporting_text() {
        let mut status = FieldStatus::new();
        status.set_supporting_text(Some("Help".into()));
        assert_eq!(status.support_text(), Some("Help"));
        status.set_error(Some("Wrong".into()));
        assert_eq!(status.support_text(), Some("Wrong"));
        assert_eq!(status.supporting_text(), Some("Help"));
        // An error with no message shows no line of its own.
        status.set_error(Some(String::new()));
        assert_eq!(status.support_text(), None);
        assert!(status.is_invalid());
    }

    #[test]
    fn signals_drive_the_status() {
        let error = Signal::new(None::<String>);
        let required = Signal::new(false);
        let mut status = FieldStatus::new();
        status.bind_error(error.into(), None);
        status.bind_required(required.into(), None);
        assert!(!status.sync());
        error.set(Some("Wrong".into()));
        required.set(true);
        assert!(status.sync());
        assert_eq!(status.error(), Some("Wrong"));
        assert!(status.is_required());
        error.set(None);
        assert!(status.sync());
        assert!(!status.is_invalid());
    }

    #[test]
    fn the_required_marker_follows_the_label() {
        let mut status = FieldStatus::new();
        assert_eq!(status.label("Name"), "Name");
        status.set_required(true);
        assert_eq!(status.label("Name"), "Name*");
        assert_eq!(status.label(""), "");
    }
}
