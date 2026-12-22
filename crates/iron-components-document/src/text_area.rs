//! # Multiline text area
//!
//! [`Md3TextArea`]: multiline MD3 field with word wrapping, automatic height
//! between the minimum and maximum number of rows, and internal scrolling beyond
//! the maximum. P-28: it is a widget separate from [`crate::editor::Md3CodeEditor`] on the
//! same editing core ([`TextEditState`] with [`ShapedLines::wrapped`]).
//!
//! The shape (outline with a notch, or Filled container with a spring indicator) and
//! the supporting line (supporting/error text and counter) are those of [`Md3TextField`]: the area
//! keeps an inner field just to paint with the same appearance.

use iron_engine_core::core::accessibility::AccessibleTextLayout;
use iron_engine_core::core::keyboard::vk;
use std::cell::{Cell, RefCell};

use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::core::{ScrollAxis, ScrollController};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::edit::{
    key_commands, CaretBlink, EditCommand, EditOutcome, LineLayout, ShapedLines, TextEditState,
    TextPos,
};
use iron_engine_core::text::layout::{CaretAffinity, TextLayout};

use iron_controls::inputs::{support_row_height, Md3TextField, TextFieldVariant};

type HostWake = std::sync::Arc<dyn Fn() + Send + Sync>;
type TextCallback = std::rc::Rc<dyn Fn(&str)>;
type LinesCallback = std::rc::Rc<dyn Fn(&TextAreaEdit<'_>)>;

/// One user edit of a [`Md3TextArea`], as the logical lines it
/// replaced. Building the whole text costs a copy of every line; this view
/// lends the lines and builds the text only when asked ([`Self::text`]).
#[derive(Debug, Clone, Copy)]
pub struct TextAreaEdit<'a> {
    change: iron_engine_core::text::edit::LineChange,
    lines: &'a [String],
}

impl<'a> TextAreaEdit<'a> {
    /// The replaced range: the lines `start..old_end` of the text before the
    /// edit became the lines `start..new_end` of [`Self::lines`].
    pub fn change(&self) -> iron_engine_core::text::edit::LineChange {
        self.change
    }

    /// Every logical line after the edit (without line breaks).
    pub fn lines(&self) -> &'a [String] {
        self.lines
    }

    /// The lines that replaced the old range (`start..new_end`).
    pub fn new_lines(&self) -> &'a [String] {
        self.lines
            .get(self.change.start..self.change.new_end)
            .unwrap_or_default()
    }

    /// The whole text after the edit, built now (lines joined by `\n`).
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

/// Callbacks and host wake (never part of the state).
#[derive(Clone, Default)]
struct AreaHooks {
    on_change: Option<TextCallback>,
    on_lines_change: Option<LinesCallback>,
    on_submit: Option<TextCallback>,
    on_blur: Option<std::rc::Rc<dyn Fn()>>,
    on_trailing: Option<std::rc::Rc<dyn Fn()>>,
    wake: Option<HostWake>,
}

impl std::fmt::Debug for AreaHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AreaHooks")
            .field("on_change", &self.on_change.is_some())
            .field("on_lines_change", &self.on_lines_change.is_some())
            .field("on_submit", &self.on_submit.is_some())
            .field("on_blur", &self.on_blur.is_some())
            .field("on_trailing", &self.on_trailing.is_some())
            .finish_non_exhaustive()
    }
}

/// One visual (wrapped) line: bytes `start..end` of logical line `line`,
/// starting at grapheme column `col`. Shared with the code editor's soft
/// wrap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VisualRow {
    pub(crate) line: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) col: usize,
}

/// Flat index (in graphemes, a line break counts as 1) of the start of each
/// line, plus one entry for the end, at one text revision. Remembering the
/// caret for a rebuild needs its flat index after every key; counting the
/// graphemes of every line above it cost 100 ms with 1 million lines.
#[derive(Debug, Clone, Default)]
struct LineStarts {
    revision: Option<u64>,
    starts: Vec<usize>,
    /// Test: lines whose graphemes were counted since creation.
    #[cfg(test)]
    counted_lines: usize,
}

impl LineStarts {
    fn count(&mut self, lines: &[String]) -> Vec<usize> {
        #[cfg(test)]
        {
            self.counted_lines += lines.len();
        }
        lines
            .iter()
            .map(|line| iron_engine_core::text::grapheme_count(line) + 1)
            .collect()
    }

    /// The starts of `lines` at `revision`, counted again only when stale.
    fn of(&mut self, lines: &[String], revision: u64) -> &[usize] {
        if self.revision != Some(revision) || self.starts.len() != lines.len() + 1 {
            let lens = self.count(lines);
            let mut at = 0;
            self.starts.clear();
            self.starts.push(0);
            for len in lens {
                at += len;
                self.starts.push(at);
            }
            self.revision = Some(revision);
        }
        &self.starts
    }

    /// After lines `start..old_end` became `start..new_end` (moving from
    /// `before` to `after`): counts only the new lines and shifts the starts
    /// that follow. Starts that were not current are left to be counted again.
    fn patch(&mut self, lines: &[String], change: (usize, usize, usize), before: u64, after: u64) {
        let (start, old_end, new_end) = change;
        let valid = self.revision == Some(before)
            && start <= old_end
            && old_end < self.starts.len()
            && new_end <= lines.len()
            && self.starts.len() + new_end == lines.len() + 1 + old_end;
        let (Some(&base), Some(&old_tail), true) =
            (self.starts.get(start), self.starts.get(old_end), valid)
        else {
            self.revision = None;
            return;
        };
        let lens = self.count(lines.get(start..new_end).unwrap_or(&[]));
        let mut fresh = Vec::with_capacity(lens.len());
        let mut at = base;
        for len in lens {
            fresh.push(at);
            at += len;
        }
        self.starts.splice(start..old_end, fresh);
        let tail_from = new_end;
        if at > old_tail {
            let grew = at - old_tail;
            for s in self.starts.iter_mut().skip(tail_from) {
                *s += grew;
            }
        } else if at < old_tail {
            let shrank = old_tail - at;
            for s in self.starts.iter_mut().skip(tail_from) {
                *s -= shrank;
            }
        }
        self.revision = Some(after);
    }
}

/// The visual rows of a soft-wrapped text, for one wrap width, font size and
/// text revision. The one wrap cache of the text widgets ([`Md3TextArea`]
/// and the code editor): [`Self::rows`] wraps the whole text only when the
/// width, the size or an unreported change made the rows stale, and
/// [`Self::follow`] re-wraps only the lines an edit replaced.
#[derive(Debug, Clone, Default)]
pub(crate) struct WrapCache {
    /// (width bits, font size, text revision) the rows were wrapped at.
    key: Option<(u32, u32, u64)>,
    rows: Vec<VisualRow>,
    /// Line count the rows were wrapped from (checks that a reported
    /// line change starts from the lines the rows describe).
    lines: usize,
    /// Test: lines wrapped by the cache since creation.
    #[cfg(test)]
    pub(crate) wrapped_lines: usize,
}

impl WrapCache {
    /// The rows of `lines` (at text `revision`) wrapped at `width` with font
    /// `size`; wrapped again only when one of the three changed without
    /// [`Self::follow`].
    pub(crate) fn rows(
        &mut self,
        lines: &[String],
        size: u32,
        width: f32,
        revision: u64,
    ) -> &[VisualRow] {
        let key = (width.to_bits(), size, revision);
        if self.key != Some(key) {
            #[cfg(test)]
            {
                self.wrapped_lines += lines.len();
            }
            build_rows(lines, size, width, &mut self.rows);
            self.lines = lines.len();
            self.key = Some(key);
        }
        &self.rows
    }

    /// After an edit took the text from `revision_before` to
    /// `revision_after`: with the replaced lines (`change`), only those are
    /// wrapped again. Rows that were not current before the edit, or an edit
    /// with no reported change, leave the rows to be wrapped again on the
    /// next read.
    pub(crate) fn follow(
        &mut self,
        lines: &[String],
        size: u32,
        width: f32,
        change: Option<iron_engine_core::text::edit::LineChange>,
        (revision_before, revision_after): (u64, u64),
    ) {
        let valid_before = self.key == Some((width.to_bits(), size, revision_before));
        let lines_now = lines.len();
        // The change says the lines before it had `lines_now - new + old`
        // lines; the rows must have been wrapped from that same count. A
        // change the core kept from before the rows (such as the text loaded
        // at creation) does not match, and the rows are wrapped again.
        let from_same_lines = (lines_now + change.as_ref().map_or(0, |c| c.old_end))
            .checked_sub(change.as_ref().map_or(0, |c| c.new_end))
            == Some(self.lines);
        match change {
            Some(change) if valid_before && from_same_lines => {
                #[cfg(test)]
                {
                    self.wrapped_lines += change.new_end.saturating_sub(change.start);
                }
                patch_rows(lines, size, width, change, &mut self.rows);
                self.lines = lines_now;
                self.key =
                    (!self.rows.is_empty()).then_some((width.to_bits(), size, revision_after));
            }
            _ => self.key = None,
        }
    }
}

// Test: bytes whose graphemes were counted to place visual rows (proves
// the count per line is linear in its length).
#[cfg(test)]
iron_thread_store::thread_store! {
    pub(crate) static ROW_COL_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn wrap_layout(size: u32, width: f32) -> ShapedLines {
    if width > 0.0 {
        ShapedLines::wrapped(size, width)
    } else {
        ShapedLines::new(size)
    }
}

/// Appends the visual rows of one line (`index` is its line number). The
/// column of each row is counted on from the row before, so a long line
/// costs one pass over its graphemes, not one per row.
fn push_line_rows(layout: &ShapedLines, index: usize, line: &str, out: &mut Vec<VisualRow>) {
    let (mut counted_to, mut col) = (0usize, 0usize);
    for range in layout.wrap_ranges(line).iter() {
        if range.start < counted_to {
            // Rows out of order (never from the wrapper): count from the start.
            (counted_to, col) = (0, 0);
        }
        let piece = line.get(counted_to..range.start).unwrap_or("");
        #[cfg(test)]
        ROW_COL_BYTES.with(|b| b.set(b.get() + piece.len()));
        col += iron_engine_core::text::grapheme_count(piece);
        counted_to = range.start;
        out.push(VisualRow {
            line: index,
            start: range.start,
            end: range.end,
            col,
        });
    }
}

pub(crate) fn build_rows(lines: &[String], size: u32, width: f32, out: &mut Vec<VisualRow>) {
    out.clear();
    let layout = wrap_layout(size, width);
    for (index, line) in lines.iter().enumerate() {
        push_line_rows(&layout, index, line, out);
    }
    if out.is_empty() {
        out.push(VisualRow {
            line: 0,
            start: 0,
            end: 0,
            col: 0,
        });
    }
}

/// After the lines `change.start..change.old_end` became
/// `change.start..change.new_end`, re-wraps only those lines. The rows of the
/// other lines are kept, and only renumbered when the line count changed.
fn patch_rows(
    lines: &[String],
    size: u32,
    width: f32,
    change: iron_engine_core::text::edit::LineChange,
    rows: &mut Vec<VisualRow>,
) {
    let layout = wrap_layout(size, width);
    let first = rows.partition_point(|row| row.line < change.start);
    let last = rows.partition_point(|row| row.line < change.old_end);
    let mut fresh = Vec::new();
    for index in change.start..change.new_end {
        if let Some(line) = lines.get(index) {
            push_line_rows(&layout, index, line, &mut fresh);
        }
    }
    let added = fresh.len();
    rows.splice(first..last, fresh);
    if change.new_end != change.old_end {
        let shift = change.new_end.wrapping_sub(change.old_end);
        for row in rows.iter_mut().skip(first + added) {
            row.line = row.line.wrapping_add(shift);
        }
    }
}

/// Number of visual rows of `lines` wrapped at `width`.
fn count_rows(lines: &[String], size: u32, width: f32) -> usize {
    let layout = wrap_layout(size, width);
    lines
        .iter()
        .map(|line| layout.wrap_ranges(line).len().max(1))
        .sum::<usize>()
        .max(1)
}

/// Vertical geometry of the body for the metrics and the variant.
#[derive(Debug, Clone, Copy)]
struct Geometry {
    line_h: f32,
    label_slot: f32,
    pad_top: f32,
    pad_bottom: f32,
}

impl Geometry {
    fn new(metrics: UiMetrics, variant: TextFieldVariant) -> Self {
        let filled = variant == TextFieldVariant::Filled;
        let plain = variant == TextFieldVariant::Plain;
        Self {
            line_h: metrics.text_height(24.0),
            label_slot: if filled || plain {
                0.0
            } else {
                metrics.text_height(8.0)
            },
            pad_top: if filled {
                8.0 + metrics.text_height(16.0)
            } else if plain {
                8.0
            } else {
                16.0
            },
            pad_bottom: if filled || plain { 8.0 } else { 16.0 },
        }
    }
    fn body_height(&self, rows: usize) -> f32 {
        self.pad_top + rows as f32 * self.line_h + self.pad_bottom
    }
}

/// What a plain Enter does in a [`Md3TextArea`]
/// ([`Md3TextArea::with_enter_key`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum EnterKey {
    /// Enter breaks the line and Ctrl+Enter submits. The default.
    #[default]
    NewLine,
    /// Enter submits and Shift+Enter breaks the line, as in a message box.
    /// Ctrl+Enter submits too.
    Submit,
}

/// The widest an area gets unless the app says otherwise
/// ([`Md3TextArea::with_max_width`]).
const DEFAULT_MAX_WIDTH: f32 = 480.0;

/// MD3 text area: Outlined and Filled variants with the appearance of
/// [`Md3TextField`], word wrapping, automatic height between the minimum and
/// maximum [`with_rows`](Self::with_rows), and internal scrolling beyond the
/// maximum.
///
/// Keyboard: Enter inserts a line, Ctrl+Enter calls `on_submit`, Tab leaves the
/// field (APG), arrows/Home/End/PageUp/PageDown move by visual lines,
/// Ctrl+Z/Ctrl+Y undo and redo, Ctrl+C/X/V use the clipboard.
/// [`with_enter_key`](Self::with_enter_key) makes Enter submit and Shift+Enter
/// break the line.
///
/// The area takes the width it is given up to 480 dp
/// ([`with_max_width`](Self::with_max_width) changes or lifts the limit), and
/// [`with_trailing_icon`](Self::with_trailing_icon) puts an icon button at its
/// bottom end.
/// IME with pre-edit. The caret blinks on a timer only while focused and stops after
/// 5 s (zero frames at rest).
///
/// The height comes from a keyed height node: the key includes the number of
/// visual lines shown, so typing without changing the height (or scrolling) does not
/// relayout the page.
///
/// ```
/// use iron_components_document::text_area::Md3TextArea;
/// let area = Md3TextArea::filled("Comment")
///     .with_rows(3, Some(6))
///     .with_supporting_text("Ctrl+Enter sends")
///     .with_value("First line\nSecond line");
/// assert_eq!(area.text(), "First line\nSecond line");
/// assert_eq!(area.rows(), (3, Some(6)));
/// ```
#[derive(Debug, Clone)]
pub struct Md3TextArea {
    /// Widget id of the text field.
    pub id: WidgetId,
    /// Text shown while the area is empty (and its label floated).
    pub placeholder: String,
    /// Tells whether the field is read-only.
    pub is_readonly: bool,
    /// Paints the shape and the support row like a [`Md3TextField`]; it also
    /// holds the label, variant, support, error, counter and springs.
    look: Md3TextField,
    /// The app's validators of the area's text and their runs; their
    /// message goes in the look's status.
    validation: iron_controls::widget_kit::field_validation::FieldValidation,
    /// The texts of the last layout's locale (the required error).
    strings: &'static iron_engine_core::locale::UiStrings,
    metrics: UiMetrics,
    edit: TextEditState,
    revision: u64,
    /// Set when the last paste was refused as too large.
    paste_refused: bool,
    look_revision: Option<u64>,
    blink: CaretBlink,
    hooks: AreaHooks,
    focused: bool,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: iron_controls::widget_kit::autofocus::Autofocus,
    /// Not laid out yet: a rebuild may hand it the focus of the instance it replaces.
    fresh: bool,
    dragging: bool,
    suppress_click: bool,
    min_rows: usize,
    max_rows: Option<usize>,
    auto_resize: bool,
    scroll: RefCell<ScrollController>,
    /// Wrap width last seen in a rect (0 until the first paint or event).
    wrap_width: Cell<f32>,
    /// The caret moved or the text changed: reveal the caret on the next rect.
    reveal_pending: Cell<bool>,
    rows_cache: RefCell<WrapCache>,
    line_starts: RefCell<LineStarts>,
    text_run: WidgetId,
    line_runs: RefCell<Vec<WidgetId>>,
    fragment_ids: RefCell<Vec<RefCell<Vec<WidgetId>>>>,
    /// Marks for the `tick` scheduler (see `tick_idle`);
    /// also the retained layout (see `layout_clean`).
    marks: Retained,
    /// The slot of the shape or this area had state styles at the last
    /// `layout`.
    state_styled: bool,
    /// The key of the last layout (see [`Md3TextArea::layout_key`]).
    laid: Option<u64>,
    /// Text bound to a reactive signal (`with_value_prop`).
    value_bind: Option<Bind<String>>,
    /// The widest the area gets; `None` takes all the room given.
    max_width: iron_engine_core::css::MaxWidth,
    /// What a plain Enter does.
    enter_key: EnterKey,
    /// Icon at the start of the first row.
    leading_icon: Option<&'static str>,
    /// Icon and accessible label of the trailing button.
    trailing: Option<(&'static str, String)>,
    /// Id of the virtual button published for the trailing icon.
    trailing_id: WidgetId,
    /// Right-to-left layout (the trailing button sits at the left).
    rtl: bool,
}

impl Md3TextArea {
    /// Outlined area (the default variant), 3 to 8 rows, auto-resizing.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        let look = Md3TextField::new(label);
        Self {
            id: WidgetId::next(),
            placeholder: String::new(),
            is_readonly: false,
            look,
            validation: iron_controls::widget_kit::field_validation::FieldValidation::new(),
            metrics: UiMetrics::default(),
            edit: TextEditState::new(),
            revision: 0,
            paste_refused: false,
            look_revision: None,
            strings: iron_engine_core::locale::UiStrings::of(
                iron_engine_core::locale::Locale::default(),
            ),
            blink: CaretBlink::new(),
            hooks: AreaHooks::default(),
            focused: false,
            autofocus: iron_controls::widget_kit::autofocus::Autofocus::NONE,
            fresh: true,
            dragging: false,
            suppress_click: false,
            min_rows: 3,
            max_rows: Some(8),
            auto_resize: true,
            scroll: RefCell::new(ScrollController::new()),
            wrap_width: Cell::new(0.0),
            reveal_pending: Cell::new(false),
            rows_cache: RefCell::new(WrapCache::default()),
            line_starts: RefCell::new(LineStarts::default()),
            text_run: WidgetId::next(),
            line_runs: RefCell::new(Vec::new()),
            fragment_ids: RefCell::new(Vec::new()),
            marks: Retained::new(),
            state_styled: false,
            laid: None,
            value_bind: None,
            max_width: iron_engine_core::css::MaxWidth::dp(DEFAULT_MAX_WIDTH),
            enter_key: EnterKey::NewLine,
            leading_icon: None,
            trailing: None,
            trailing_id: WidgetId::next(),
            rtl: false,
        }
    }

    with_id_builder!();
    iron_controls::autofocus!(builders field autofocus);

    /// Outlined area; same as [`new`](Self::new).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn outlined(label: impl Into<String>) -> Self {
        Self::new(label)
    }

    /// Filled area ([`TextFieldVariant::Filled`]).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn filled(label: impl Into<String>) -> Self {
        Self::new(label).with_variant(TextFieldVariant::Filled)
    }

    /// Sets the visual variant of the field (builder).
    pub fn with_variant(mut self, variant: TextFieldVariant) -> Self {
        self.look.set_variant(variant);
        self
    }

    /// Visible rows: at least `min`, at most `max` (`None` = no maximum);
    /// beyond the maximum the text scrolls inside the area.
    pub fn with_rows(mut self, min: usize, max: Option<usize>) -> Self {
        self.min_rows = min.max(1);
        self.max_rows = max.map(|m| m.max(self.min_rows));
        self
    }

    /// `true` (the default): the height follows the visual lines between the
    /// minimum and the maximum. `false`: always the minimum rows.
    pub fn with_auto_resize(mut self, auto: bool) -> Self {
        self.auto_resize = auto;
        self
    }

    /// Initial text (not an edit: no `on_change`, no undo step).
    pub fn with_value(mut self, text: &str) -> Self {
        self.set_text(text);
        self
    }

    /// Initial text, or a text source (a reactive signal replaces the
    /// text; not an edit: no `on_change` and no undo).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_value_prop(mut self, text: impl Into<Prop<String>>) -> Self {
        let (text, bind) = text.into().into_parts();
        self.set_text(&text);
        self.value_bind =
            bind.map(|b| b.marking(self.marks.handle(), Dirty::LAYOUT | Dirty::PAINT));
        self
    }

    /// Sets the placeholder text (builder).
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    iron_controls::field_status_builders!(delegate |this| this.look, then mark_status);
    // The validators judge the whole text of the area, line breaks included.
    iron_controls::field_status_builders!(
        validators field validation, flags |this| this.marks.handle()
    );
    iron_controls::text_input_builders!(delegate | this | this.look);
    iron_controls::interaction_event_builders!(delegate | this | this.look);

    /// The area takes text now: enabled, editable and focused.
    fn edits_text(&self) -> bool {
        !self.look.is_disabled() && !self.is_readonly && self.focused
    }

    /// The area's validation at the moment `trigger`: the required check (a
    /// required area left empty gets the localized error, a filled one has
    /// it cleared), then the app's validators over the text.
    fn validate(
        &mut self,
        trigger: iron_controls::widget_kit::field_validation::ValidationTrigger,
    ) {
        let before = (
            self.look.support_text().map(str::to_owned),
            self.look.is_invalid(),
            self.validation.is_validating(),
        );
        let text = self.edit.text();
        self.look
            .check_required(!text.trim().is_empty(), self.strings);
        if self.validation.is_set() {
            use iron_controls::widget_kit::field_validation::ValidatedField as _;
            self.validation
                .check(&text, trigger, self.look.status_mut());
        }
        let after = (
            self.look.support_text().map(str::to_owned),
            self.look.is_invalid(),
            self.validation.is_validating(),
        );
        if before != after {
            self.mark_status();
        }
    }

    /// The spinner of an asynchronous validator: at the end of the first
    /// row (the left end in RTL).
    fn validation_spinner_slot(&self, rect: LayoutRect) -> LayoutRect {
        let body = self.body_rect(rect);
        let g = self.geometry();
        let x = if self.rtl {
            body.x
        } else {
            body.x + body.width - 48.0
        };
        iron_controls::widget_kit::field_validation::spinner_slot(LayoutRect::new(
            x,
            body.y + g.pad_top + (g.line_h - 48.0) * 0.5,
            48.0,
            48.0,
        ))
    }

    /// Calls `on_submit` with the text, or holds it for the answer of an
    /// asynchronous validator that waits.
    fn submit(&mut self) {
        self.validate(iron_controls::widget_kit::field_validation::ValidationTrigger::Submit);
        if self.validation.is_validating() {
            self.validation.hold_submit();
        } else if let Some(callback) = &self.hooks.on_submit {
            callback(&self.edit.text());
        }
    }

    /// The status lives in the look; the area's own layout follows it.
    fn mark_status(&mut self) {
        self.marks
            .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
    }

    /// Maximum length in graphemes (a line break counts as one); shows the
    /// "n/max" counter and cuts typing and pasting at the limit.
    pub fn with_max_length(mut self, max: usize) -> Self {
        self.look.set_max_length(Some(max));
        self.look_revision = None;
        self
    }

    with_cursor_builders!(field look.cursor, default "the text cursor");

    /// Explicit changes over the theme's slot of the shape (corner, fill,
    /// border, material, elevation) and its style by interaction state.
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        self.look.style()
    }

    /// Per-instance style of the shape: what it sets replaces the theme's
    /// value for this area only; the rest follows the theme.
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.look.set_style(style);
        self
    }

    /// Changes the per-instance style of the shape and repaints, only if it
    /// changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if *self.look.style() != style {
            self.look.set_style(style);
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Sets whether the field is disabled (builder).
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.look.set_disabled(disabled);
        self
    }

    /// Sets whether the field is read-only (builder).
    pub fn with_readonly(mut self, readonly: bool) -> Self {
        self.is_readonly = readonly;
        self
    }

    /// Called with the new text after every user change (typing, deleting,
    /// pasting, cutting, undo/redo, assistive technology). The whole text is
    /// built for each call; for long texts prefer [`Self::with_on_lines_change`].
    pub fn with_on_change(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.hooks.on_change = Some(std::rc::Rc::new(callback));
        self
    }

    /// Called after every user change (the same ones as
    /// [`Self::with_on_change`]) with the lines that edit replaced. Nothing is
    /// copied: a key in a text of a million lines costs what the line costs.
    pub fn with_on_lines_change(mut self, callback: impl Fn(&TextAreaEdit<'_>) + 'static) -> Self {
        self.hooks.on_lines_change = Some(std::rc::Rc::new(callback));
        self
    }

    /// Called with the text on Ctrl+Enter (Enter inserts a line break).
    pub fn with_on_submit(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.hooks.on_submit = Some(std::rc::Rc::new(callback));
        self
    }

    /// Called when the focused area loses focus.
    pub fn with_on_blur(mut self, callback: impl Fn() + 'static) -> Self {
        self.hooks.on_blur = Some(std::rc::Rc::new(callback));
        self
    }

    with_max_width_builder!(
        /// The widest the area gets, in dp. The default is 480;
        /// `None` lets it take all the room its container gives. A value
        /// that is not a positive number counts as `None`.
        field max_width
    );

    /// What a plain Enter does. With [`EnterKey::Submit`] Enter calls
    /// `on_submit` and Shift+Enter breaks the line; Ctrl+Enter submits in
    /// both modes. While an input method composes, Enter is left to it.
    pub fn with_enter_key(mut self, enter: EnterKey) -> Self {
        self.enter_key = enter;
        self
    }

    /// An icon button at the bottom end of the area (at the left in a
    /// right-to-left layout), as [`Md3TextField::with_trailing_icon`];
    /// `label` names it for assistive technology. The text wraps before the
    /// button, and the button stays at the bottom while the area grows.
    pub fn with_trailing_icon(
        mut self,
        icon: &'static str,
        label: impl Into<String>,
        on_click: impl Fn() + 'static,
    ) -> Self {
        self.trailing = Some((icon, label.into()));
        self.hooks.on_trailing = Some(std::rc::Rc::new(on_click));
        self
    }

    /// What a plain Enter does.
    pub fn enter_key(&self) -> EnterKey {
        self.enter_key
    }

    /// A 24 dp icon at the start of the first row (at the right in a
    /// right-to-left layout), as [`Md3TextField::with_leading_icon`]. The
    /// text and the label inside a filled area start after it.
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    /// The icon at the start, when there is one.
    pub fn leading_icon(&self) -> Option<&'static str> {
        self.leading_icon
    }

    /// The icon of the trailing button, when there is one.
    pub fn trailing_icon(&self) -> Option<&'static str> {
        self.trailing.as_ref().map(|(icon, _)| *icon)
    }

    /// Id of the virtual button published for the trailing icon.
    pub fn trailing_action_id(&self) -> WidgetId {
        self.trailing_id
    }

    /// 48 dp target of the trailing button, 4 dp above the bottom of the
    /// body, at its end (at the left in a right-to-left layout).
    pub fn trailing_rect(&self, rect: LayoutRect) -> LayoutRect {
        let body = self.body_rect(rect);
        let x = if self.rtl {
            body.x
        } else {
            body.x + body.width - 48.0
        };
        let top = (body.height - 52.0).max((body.height - 48.0) * 0.5);
        LayoutRect::new(x, body.y + top, 48.0, 48.0)
    }

    /// Runs the trailing button as a click does. `false` without a button
    /// or while the area is disabled.
    pub fn activate_trailing(&mut self) -> bool {
        if self.trailing.is_none() || self.look.is_disabled() {
            return false;
        }
        if let Some(callback) = &self.hooks.on_trailing {
            callback();
        }
        true
    }

    /// Left and right padding of the text. The end pad is 52 dp with a
    /// trailing button (its 48 dp target plus 4 dp), 16 dp without.
    fn side_pads(&self) -> (f32, f32) {
        let start = if self.leading_icon.is_some() {
            52.0
        } else {
            16.0
        };
        let end = if self.trailing.is_some() { 52.0 } else { 16.0 };
        if self.rtl {
            (end, start)
        } else {
            (start, end)
        }
    }

    fn pads(&self) -> f32 {
        let (left, right) = self.side_pads();
        left + right
    }

    /// The label.
    pub fn label(&self) -> &str {
        self.look.label()
    }

    /// Current visual variant of the field.
    pub fn variant(&self) -> TextFieldVariant {
        self.look.variant()
    }

    /// `(min, max)` rows.
    pub fn rows(&self) -> (usize, Option<usize>) {
        (self.min_rows, self.max_rows)
    }

    /// Tells whether the field height adjusts to the content.
    pub fn is_auto_resize(&self) -> bool {
        self.auto_resize
    }

    /// Tells whether the field is disabled.
    pub fn is_disabled(&self) -> bool {
        self.look.is_disabled()
    }

    /// Tells whether the field has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Supporting row text: the error, else the supporting text.
    pub fn support_text(&self) -> Option<&str> {
        self.look.support_text()
    }

    /// The counter text ("12/200"), when there is a maximum length.
    pub fn counter_text(&self) -> Option<String> {
        self.look
            .max_length()
            .map(|max| format!("{}/{max}", self.len_graphemes()))
    }

    /// The text, lines joined by `\n`.
    pub fn text(&self) -> String {
        self.edit.text()
    }

    /// Replaces the text programmatically (no `on_change`, history cleared).
    pub fn set_text(&mut self, text: &str) {
        self.edit.replace_text(text);
        self.edit.clear_history();
        self.revision += 1;
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        // Validators that already ran judge the new text too.
        if self.validation.is_armed() {
            self.validate(iron_controls::widget_kit::field_validation::ValidationTrigger::Value);
        }
    }

    /// Whether the last paste was refused (over
    /// [`MAX_PASTE_BYTES`](crate::editor::MAX_PASTE_BYTES)). Cleared by the
    /// next accepted paste.
    pub fn paste_refused(&self) -> bool {
        self.paste_refused
    }

    /// Logical lines.
    pub fn lines(&self) -> &[String] {
        self.edit.lines()
    }

    /// The editing core (read only).
    pub fn edit_state(&self) -> &TextEditState {
        &self.edit
    }

    /// Tells whether an undo action is available.
    pub fn can_undo(&self) -> bool {
        self.edit.can_undo()
    }

    /// Tells whether a redo action is available.
    pub fn can_redo(&self) -> bool {
        self.edit.can_redo()
    }

    /// The caret is painted now (it blinks while focused under a host).
    pub fn caret_visible(&self) -> bool {
        self.blink.visible()
    }

    /// Selected range in graphemes of [`text`](Self::text).
    pub fn selected_range(&self) -> std::ops::Range<usize> {
        self.edit.selection_flat()
    }

    /// Number of visual (wrapped) lines at the last width seen.
    pub fn visual_line_count(&self) -> usize {
        self.with_rows_cache(|rows| rows.len())
    }

    /// Rows the height shows for `visual` lines.
    fn shown_rows_for(&self, visual: usize) -> usize {
        if self.auto_resize {
            visual
                .max(self.min_rows)
                .min(self.max_rows.unwrap_or(usize::MAX))
        } else {
            self.min_rows
        }
    }

    /// Rows the height shows now (between the minimum and the maximum).
    pub fn shown_rows(&self) -> usize {
        self.shown_rows_for(self.visual_line_count())
    }

    /// Vertical scroll inside the area, in dp.
    pub fn scroll_offset(&self) -> f32 {
        self.scroll.borrow().offset_y()
    }

    /// The text overflows the shown rows and scrolls.
    pub fn can_scroll(&self) -> bool {
        self.scroll.borrow().can_scroll()
    }

    fn input_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::BodyLarge)
    }

    fn label_style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::BodySmall)
    }

    fn geometry(&self) -> Geometry {
        Geometry::new(self.metrics, self.look.variant())
    }

    fn is_filled(&self) -> bool {
        self.look.variant() == TextFieldVariant::Filled
    }

    fn is_plain(&self) -> bool {
        self.look.variant() == TextFieldVariant::Plain
    }

    /// The hint over an empty text: the placeholder, or the label of a Plain
    /// area that has none.
    fn hint_text(&self) -> &str {
        if self.placeholder.is_empty() && self.is_plain() {
            self.look.label().lines().next().unwrap_or_default()
        } else {
            &self.placeholder
        }
    }

    fn layout_now(&self) -> ShapedLines {
        wrap_layout(self.input_style().size, self.wrap_width.get())
    }

    fn support_height(&self, width: f32) -> f32 {
        let counter = self.look.max_length().map(|max| format!("{max}/{max}"));
        support_row_height(
            self.metrics,
            self.look.support_text(),
            counter.as_deref(),
            width,
        )
    }

    /// Records the wrap width of `rect`. The shown rows (in the
    /// layout key) are counted at this width, so a new one marks the layout.
    fn note_rect(&self, rect: LayoutRect) {
        let width = (rect.width - self.pads()).max(1.0);
        if (self.wrap_width.get() - width).abs() > 0.01 {
            self.wrap_width.set(width);
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Everything the layout reads besides the context: the label,
    /// the support row, the variant, the rows and the rows shown now (at the
    /// last width seen). The area is not clean while this differs from the
    /// key it was laid out with.
    fn layout_key(&self) -> u64 {
        let counter = self.look.max_length().map(|max| format!("{max}/{max}"));
        iron_engine_core::layout::layout_key(&(
            &self.look.shown_label(),
            self.look.support_text(),
            &counter,
            (self.is_filled(), self.is_plain()),
            self.min_rows,
            self.max_rows,
            self.auto_resize,
            self.shown_rows(),
            (
                self.max_width.key(),
                (self.leading_icon.is_some(), self.trailing.is_some()),
                self.rtl,
            ),
        ))
    }

    /// What the area shows beyond its layout, to mark a repaint when
    /// an event changed it (some changes answer `Ignored`, such as a press
    /// outside that blurs the area).
    fn paint_key(&self) -> u64 {
        let selection = self.edit.selection();
        iron_engine_core::layout::layout_key(&(
            (self.focused, self.look.is_disabled(), self.is_readonly),
            self.revision,
            self.edit.cursor(),
            (selection.start, selection.end),
            self.edit.preedit(),
            self.scroll.borrow().offset_y().to_bits(),
            self.reveal_pending.get(),
            self.blink.visible(),
            self.validation.is_validating(),
        ))
    }

    fn with_rows_cache<R>(&self, f: impl FnOnce(&[VisualRow]) -> R) -> R {
        let size = self.input_style().size;
        let width = self.wrap_width.get();
        let mut cache = self.rows_cache.borrow_mut();
        f(cache.rows(self.edit.lines(), size, width, self.revision))
    }

    /// The body (shape) of the area: under the label slot, above the
    /// support row.
    pub fn body_rect(&self, rect: LayoutRect) -> LayoutRect {
        let g = self.geometry();
        let height = (rect.height - g.label_slot - self.support_height(rect.width))
            .max(g.body_height(self.min_rows.min(1)));
        LayoutRect::new(rect.x, rect.y + g.label_slot, rect.width, height)
    }

    /// The text viewport (the rows region of the body), in screen space.
    pub fn viewport_rect(&self, rect: LayoutRect) -> LayoutRect {
        let g = self.geometry();
        let body = self.body_rect(rect);
        let (left, right) = self.side_pads();
        LayoutRect::new(
            rect.x + left,
            body.y + g.pad_top,
            (rect.width - left - right).max(1.0),
            (body.height - g.pad_top - g.pad_bottom).max(g.line_h),
        )
    }

    /// Updates the scroll extents for `rect`.
    fn sync_scroll(&self, rect: LayoutRect) {
        self.note_rect(rect);
        let viewport = self.viewport_rect(rect);
        let content = self.visual_line_count() as f32 * self.geometry().line_h;
        self.scroll.borrow_mut().set_extents(
            (viewport.width, viewport.height),
            (viewport.width, content.max(viewport.height)),
        );
        if self.reveal_pending.take() {
            let line_h = self.geometry().line_h;
            let (row, _) = self.with_rows_cache(|rows| self.caret_row(rows));
            self.scroll
                .borrow_mut()
                .reveal(LayoutRect::new(0.0, row as f32 * line_h, 1.0, line_h));
        }
    }

    /// Visual row of the caret and its x inside the row.
    fn caret_row(&self, rows: &[VisualRow]) -> (usize, f32) {
        let cursor = self.edit.cursor();
        let mut found = 0;
        for (index, row) in rows.iter().enumerate() {
            if row.line == cursor.line && row.col <= cursor.col {
                let previous_same_line = index > 0
                    && rows
                        .get(index - 1)
                        .is_some_and(|previous| previous.line == row.line)
                    && row.col == cursor.col;
                if previous_same_line && self.edit.affinity == CaretAffinity::Trailing {
                    found = index - 1;
                } else {
                    found = index;
                }
            }
        }
        let row = rows.get(found).copied().unwrap_or(VisualRow {
            line: 0,
            start: 0,
            end: 0,
            col: 0,
        });
        let text = self.row_text(&row);
        let x = ShapedLines::new(self.input_style().size)
            .caret(text, cursor.col.saturating_sub(row.col), self.edit.affinity)
            .x;
        (found, x)
    }

    fn row_text(&self, row: &VisualRow) -> &str {
        self.edit
            .line(row.line)
            .get(row.start..row.end)
            .unwrap_or("")
    }

    /// Scrolls the caret row into view.
    fn reveal_caret(&self, rect: LayoutRect) {
        self.reveal_pending.set(true);
        self.sync_scroll(rect);
    }

    /// Mirrors the state the painting field needs.
    fn sync_look(&mut self) {
        if self.look_revision != Some(self.revision) {
            // The look reads its value to float the label (empty or
            // not) and to count graphemes for the counter; the area paints and
            // exposes its own text. Copying the whole text here on every key
            // cost 10 ms with 1 million lines, so the look holds a
            // one-character stand-in and the area hands it the count.
            self.look
                .set_value(if self.edit.is_empty() { "" } else { " " });
            let counted = self.look.max_length().map(|_| self.len_graphemes());
            self.look.set_counted_length(counted);
            self.look_revision = Some(self.revision);
        }
        self.look
            .set_focused(self.focused && !self.look.is_disabled());
        self.look
            .set_preedit_text(self.edit.preedit().map(str::to_owned));
        self.look.set_metrics(self.metrics);
        // Points the springs at the new state (a zero step moves nothing).
        self.look.tick(0.0);
        self.note_tick_state();
    }

    /// The area stopped being idle (caret armed, spring in
    /// motion): marks [`Dirty::TICK`] for the scheduler.
    fn note_tick_state(&self) {
        if !self.tick_idle_state() {
            self.marks.flags().mark(Dirty::TICK);
        }
    }

    /// Idle unless the caret timer is armed or a spring moves.
    fn tick_idle_state(&self) -> bool {
        !self.value_bind.as_ref().is_some_and(Bind::has_pending)
            && !self.blink.armed()
            && self.validation.is_idle()
            && self.look.tick_idle()
    }

    /// Cuts an insertion to the room left under the maximum length.
    fn limit(&self, command: EditCommand) -> Option<EditCommand> {
        let Some(max) = self.look.max_length() else {
            return Some(command);
        };
        let take = |text: &str, room: usize| -> String {
            iron_engine_core::text::grapheme_clusters(text)
                .into_iter()
                .take(room)
                .collect()
        };
        match command {
            EditCommand::Insert(text) => {
                let count = self.len_graphemes();
                let selected = self.selected_len().min(count);
                let room = max.saturating_sub(count - selected);
                let cut = take(&text, room);
                if cut.is_empty() && !text.is_empty() {
                    None
                } else {
                    Some(EditCommand::Insert(cut))
                }
            }
            EditCommand::InsertNewline => {
                let count = self.len_graphemes();
                let selected = self.selected_len().min(count);
                (count - selected < max).then_some(EditCommand::InsertNewline)
            }
            EditCommand::SetText(text) => Some(EditCommand::SetText(take(&text, max))),
            other => Some(other),
        }
    }

    /// Flat index of `pos`, from the line starts kept since the
    /// last edit (not a count of every line above it).
    fn flat_of(&self, pos: TextPos) -> usize {
        let pos = self.edit.clamp(pos);
        let mut memo = self.line_starts.borrow_mut();
        let starts = memo.of(self.edit.lines(), self.revision);
        starts.get(pos.line).copied().unwrap_or(0) + pos.col
    }

    /// Position of a flat index (clamped to the end), by binary
    /// search in the line starts.
    fn pos_of(&self, flat: usize) -> TextPos {
        let mut memo = self.line_starts.borrow_mut();
        let starts = memo.of(self.edit.lines(), self.revision);
        let last = self.edit.line_count().saturating_sub(1);
        let line = starts
            .partition_point(|&s| s <= flat)
            .saturating_sub(1)
            .min(last);
        let col = flat - starts.get(line).copied().unwrap_or(0);
        self.edit.clamp(TextPos::new(line, col))
    }

    /// Graphemes in the text (line breaks count as 1).
    fn len_graphemes(&self) -> usize {
        self.flat_of(self.edit.end())
    }

    /// Graphemes selected.
    fn selected_len(&self) -> usize {
        let range = self.edit.selection();
        self.flat_of(range.end) - self.flat_of(range.start)
    }

    /// Runs one editing command; `true` when the text changed.
    fn run(&mut self, command: EditCommand) -> EditOutcome {
        let Some(command) = self.limit(command) else {
            // Typing into an area already at its maximum length.
            iron_controls::widget_kit::feedback::limit();
            return EditOutcome::Rejected;
        };
        self.edit
            .set_readonly(self.is_readonly || self.look.is_disabled());
        let layout = self.layout_now();
        let revision_before = self.revision;
        let outcome = self.edit.apply(command, &layout);
        if outcome.text_changed() {
            self.revision += 1;
            self.follow_rows(revision_before);
        }
        if matches!(outcome, EditOutcome::Edited | EditOutcome::Moved) {
            self.reveal_pending.set(true);
        }
        if matches!(outcome, EditOutcome::Edited | EditOutcome::Moved) && self.focused {
            self.blink.restart(self.hooks.wake.as_ref());
        }
        self.note_tick_state();
        outcome
    }

    /// After an edit, the visual rows follow the changed lines
    /// only (see `patch_rows`). A cache that was not valid before the edit, or
    /// a change the core did not report, drops the rows: they are wrapped
    /// again on the next read.
    fn follow_rows(&mut self, revision_before: u64) {
        let change = self.edit.take_line_change();
        match change.as_ref() {
            Some(c) => self.line_starts.get_mut().patch(
                self.edit.lines(),
                (c.start, c.old_end, c.new_end),
                revision_before,
                self.revision,
            ),
            None => self.line_starts.get_mut().revision = None,
        }
        let size = self.input_style().size;
        let width = self.wrap_width.get();
        self.rows_cache.get_mut().follow(
            self.edit.lines(),
            size,
            width,
            change,
            (revision_before, self.revision),
        );
    }

    fn notify_change(&mut self) {
        let change = self.edit.take_edit_change();
        if let (Some(callback), Some(change)) = (&self.hooks.on_lines_change, change) {
            callback(&TextAreaEdit {
                change,
                lines: self.edit.lines(),
            });
        }
        if let Some(callback) = &self.hooks.on_change {
            callback(&self.edit.text());
        }
    }

    /// Runs a user edit and notifies `on_change` when the text changed.
    fn user_edit(&mut self, command: EditCommand) -> EditOutcome {
        // Changes made outside a user edit (`set_value`, the text loaded at
        // creation) are not reported as part of this one.
        let _ = self.edit.take_edit_change();
        let outcome = self.run(command);
        if outcome.text_changed() {
            // An edit re-checks a required error that is showing, and runs
            // the validators again once they ran.
            if self.look.validation_error().is_some() || self.validation.is_armed() {
                self.validate(iron_controls::widget_kit::field_validation::ValidationTrigger::Edit);
            }
            self.notify_change();
        }
        outcome
    }

    /// Inserts `text` as one undo step (a paste never merges with typing).
    fn insert_whole(&mut self, text: String) {
        self.edit.clear_coalescing();
        self.user_edit(EditCommand::Insert(text));
        self.edit.clear_coalescing();
    }

    /// Pastes `text` as the user would (one undo step, `on_change`).
    pub fn paste_text(&mut self, text: &str) -> bool {
        if self.is_readonly || self.look.is_disabled() {
            return false;
        }
        self.edit.set_preedit(None);
        let Some(clean) = crate::editor::sanitize_paste(text) else {
            // Too large: refuse and keep the text and the undo history.
            if !self.paste_refused {
                self.paste_refused = true;
                self.marks.mark(Dirty::PAINT);
            }
            return false;
        };
        self.paste_refused = false;
        let before = self.revision;
        self.insert_whole(clean);
        self.revision != before
    }

    fn clipboard_shortcut(&mut self, key_code: u32) -> EventResponse {
        let clipboard = iron_controls::widget_kit::services::widget_clipboard();
        let editable = !self.is_readonly && !self.look.is_disabled();
        match key_code {
            vk::C => match self.edit.selected_text() {
                Some(text) => {
                    let _ = clipboard.set_text(&text);
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            vk::X | vk::V if !editable => EventResponse::Ignored,
            vk::X => match self.edit.selected_text() {
                Some(text) if clipboard.set_text(&text).is_ok() => {
                    self.user_edit(EditCommand::Cut);
                    EventResponse::Consumed
                }
                Some(_) => EventResponse::Consumed,
                None => EventResponse::Ignored,
            },
            vk::V => match clipboard.get_text() {
                Ok(text) if !text.is_empty() || self.edit.has_selection() => {
                    self.paste_text(&text);
                    EventResponse::Consumed
                }
                _ => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }

    /// Logical position under a screen point.
    fn pos_at_point(&self, rect: LayoutRect, x: f32, y: f32) -> (TextPos, CaretAffinity) {
        self.note_rect(rect);
        let viewport = self.viewport_rect(rect);
        let line_h = self.geometry().line_h;
        let offset = self.scroll.borrow().offset_y();
        let layout = self.layout_now();
        self.with_rows_cache(|rows| {
            let index = (((y - viewport.y + offset) / line_h).floor().max(0.0) as usize)
                .min(rows.len().saturating_sub(1));
            let row = rows.get(index).copied().unwrap_or(VisualRow {
                line: 0,
                start: 0,
                end: 0,
                col: 0,
            });
            let visual = rows
                .get(..index)
                .unwrap_or(&[])
                .iter()
                .rev()
                .take_while(|r| r.line == row.line)
                .count();
            self.edit
                .hit_test(row.line, visual, (x - viewport.x).max(0.0), &layout)
        })
    }

    fn place_cursor(&mut self, rect: LayoutRect, x: f32, y: f32, extend: bool) {
        let (pos, affinity) = self.pos_at_point(rect, x, y);
        self.edit.set_cursor(pos, extend);
        self.edit.affinity = affinity;
        self.blink.restart(self.hooks.wake.as_ref());
        self.reveal_caret(rect);
    }

    fn set_focus(&mut self, focused: bool) {
        let was = self.focused;
        self.focused = focused;
        if focused && !was {
            self.blink.restart(self.hooks.wake.as_ref());
        }
        if !focused {
            self.dragging = false;
            self.edit.set_preedit(None);
            self.blink.stop();
            if was {
                if let Some(callback) = &self.hooks.on_blur {
                    callback();
                }
            }
        }
    }

    fn handle_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.note_rect(rect);
        if self.look.is_disabled() {
            self.focused = false;
            self.dragging = false;
            self.edit.set_preedit(None);
            return EventResponse::Ignored;
        }
        let readonly = self.is_readonly;
        let page_rows = (self.viewport_rect(rect).height / self.geometry().line_h)
            .floor()
            .max(1.0) as usize;
        match &event.kind {
            DomEventKind::AccessibilitySetValue(value) if !readonly => {
                self.edit.set_preedit(None);
                self.user_edit(EditCommand::SetText(
                    crate::editor::normalize_breaks(value).into_owned(),
                ));
                self.reveal_caret(rect);
                EventResponse::Consumed
            }
            DomEventKind::AccessibilitySetSelection { anchor, focus } => {
                if self.run(EditCommand::SetSelection {
                    anchor: *anchor,
                    focus: *focus,
                }) == EditOutcome::Ignored
                {
                    return EventResponse::Ignored;
                }
                self.reveal_caret(rect);
                EventResponse::Consumed
            }
            // Assistive technology activates the trailing button.
            DomEventKind::AccessibilityItem { target, activate } => {
                if *target == self.trailing_id && *activate && self.activate_trailing() {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Click | DomEventKind::PointerDown { .. }
                if self.trailing.is_some()
                    && self
                        .trailing_rect(rect)
                        .contains_point(event.client_x, event.client_y) =>
            {
                // The trailing button takes the click (and the area the
                // focus) without moving the caret.
                self.suppress_click = false;
                self.dragging = false;
                self.set_focus(true);
                if matches!(event.kind, DomEventKind::Click) {
                    self.activate_trailing();
                }
                EventResponse::Consumed
            }
            DomEventKind::Click if self.suppress_click => {
                self.suppress_click = false;
                EventResponse::Consumed
            }
            DomEventKind::Click | DomEventKind::PointerDown { .. } => {
                let inside = rect.contains_point(event.client_x, event.client_y);
                self.set_focus(inside);
                if !inside {
                    return EventResponse::Ignored;
                }
                self.suppress_click = false;
                // Shift+press extends the selection from the caret.
                let extend =
                    matches!(event.kind, DomEventKind::PointerDown { .. }) && event.modifiers.shift;
                self.place_cursor(rect, event.client_x, event.client_y, extend);
                self.dragging = matches!(event.kind, DomEventKind::PointerDown { .. });
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { x, y } if self.dragging => {
                self.place_cursor(rect, *x, *y, true);
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel if self.dragging => {
                self.dragging = false;
                self.suppress_click = self.edit.has_selection();
                EventResponse::Consumed
            }
            DomEventKind::DoubleClick => {
                if !rect.contains_point(event.client_x, event.client_y) {
                    return EventResponse::Ignored;
                }
                // Double click selects the word under the point.
                let (pos, affinity) = self.pos_at_point(rect, event.client_x, event.client_y);
                match crate::editor::word_selection(&self.edit, pos) {
                    Some((start, end)) => {
                        self.edit.set_cursor(start, false);
                        self.edit.set_cursor(end, true);
                    }
                    None => self.edit.set_cursor(pos, false),
                }
                self.edit.affinity = affinity;
                self.blink.restart(self.hooks.wake.as_ref());
                self.reveal_caret(rect);
                EventResponse::Consumed
            }
            DomEventKind::Wheel { delta_x, delta_y } => {
                if !rect.contains_point(event.client_x, event.client_y) {
                    return EventResponse::Ignored;
                }
                self.sync_scroll(rect);
                // At an edge the wheel bubbles to the page (scroll chaining).
                if self
                    .scroll
                    .borrow_mut()
                    .handle_wheel(*delta_x, *delta_y, false)
                {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Focus => {
                self.set_focus(true);
                EventResponse::Consumed
            }
            DomEventKind::Blur => {
                // Leaving a required area checks that it was filled in.
                if self.focused {
                    let was_invalid = self.look.validation_error().is_some();
                    self.validate(
                        iron_controls::widget_kit::field_validation::ValidationTrigger::Blur,
                    );
                    iron_controls::widget_kit::feedback::validated(
                        was_invalid,
                        self.look.validation_error().is_some(),
                    );
                }
                self.set_focus(false);
                EventResponse::Consumed
            }
            DomEventKind::ImePreedit(text, _) if self.focused && !readonly => {
                self.edit
                    .set_preedit((!text.is_empty()).then_some(text.as_str()));
                EventResponse::Consumed
            }
            DomEventKind::TextInput(text) if self.focused && !readonly => {
                self.edit.set_preedit(None);
                self.user_edit(EditCommand::Insert(text.clone()));
                self.reveal_caret(rect);
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code,
                ctrl,
                shift,
                alt,
                ..
            } if self.focused => {
                if *ctrl && !*alt && matches!(*key_code, vk::C | vk::V | vk::X) {
                    let response = self.clipboard_shortcut(*key_code);
                    self.reveal_caret(rect);
                    return response;
                }
                if *key_code == iron_controls::widget_kit::expressive_support::KEY_ESCAPE {
                    // Escape cancels a composition; otherwise it bubbles.
                    return if self.edit.take_preedit().is_some() {
                        EventResponse::Consumed
                    } else {
                        EventResponse::Ignored
                    };
                }
                // Enter submits and Shift+Enter breaks the line. A
                // composing input method keeps its Enter.
                if self.enter_key == EnterKey::Submit && *key_code == vk::Enter && !*ctrl && !*alt {
                    if self.edit.preedit().is_some() {
                        return EventResponse::Ignored;
                    }
                    if *shift {
                        self.user_edit(EditCommand::InsertNewline);
                        self.reveal_caret(rect);
                    } else {
                        self.submit();
                    }
                    return EventResponse::Consumed;
                }
                // Tab is not a command: it bubbles and moves the focus (APG).
                let mut commands = key_commands(event, true, page_rows);
                let last = commands.pop();
                // Preparation moves (Ctrl+K, Cmd+Backspace on macOS).
                for prep in commands {
                    self.user_edit(prep);
                }
                match last {
                    Some(EditCommand::Submit) => {
                        self.submit();
                        EventResponse::Consumed
                    }
                    Some(command @ (EditCommand::Undo | EditCommand::Redo)) => {
                        let changed = self.user_edit(command).text_changed();
                        self.reveal_caret(rect);
                        if changed {
                            EventResponse::Consumed
                        } else {
                            EventResponse::Ignored
                        }
                    }
                    Some(command) => {
                        self.user_edit(command);
                        self.reveal_caret(rect);
                        EventResponse::Consumed
                    }
                    // A key that types is text: the TextInput that follows
                    // inserts it, so keep it from app shortcuts (the
                    // one rule of the text field, `vk_types_text`, with the
                    // numeric keypad and punctuation).
                    None if iron_engine_core::core::keyboard::vk_types_text(*key_code)
                        && !*ctrl
                        && !*alt =>
                    {
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                }
            }
            _ => EventResponse::Ignored,
        }
    }

    fn paint_label(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        if self.look.label().is_empty() || self.is_plain() {
            return;
        }
        let s = theme.scheme();
        let color = if self.look.is_disabled() {
            s.on_surface.with_alpha(97)
        } else if self.look.is_invalid() {
            s.error
        } else if self.focused {
            s.primary
        } else {
            s.on_surface_variant
        };
        let body = self.body_rect(rect);
        if self.is_filled() {
            // Resting: BodyLarge on the first row; floated: BodySmall at the
            // top of the body. The spring moves the baseline and the size.
            let p = self.look.label_float_progress().clamp(0.0, 1.0);
            let small = self.label_style();
            let large = self.input_style();
            let size = large.size as f32 + (small.size as f32 - large.size as f32) * p;
            let style = TypeStyle {
                size: size.round().max(1.0) as u32,
                ..if p >= 0.5 { small } else { large }
            };
            let rest = self.row_baseline(rect, 0);
            let up = body.y + 8.0 + self.metrics.text_height(12.0);
            let (left, right) = self.side_pads();
            text_commands.push(TextDrawCommand::styled(
                self.look.shown_label().into_owned(),
                rect.x + left,
                rest + (up - rest) * p,
                &style,
                color.to_linear_f32_rgba(),
                clip.intersect(LayoutRect::new(
                    rect.x + left,
                    body.y,
                    (rect.width - left - right).max(0.0),
                    body.height,
                ))
                .to_array(),
            ));
        } else {
            // The label color, never the border's: a theme can hide the border.
            let style = self.label_style();
            let line = iron_controls::widget_kit::field_notch::floating_label_line(
                &self.look.shown_label(),
                &style,
                rect.width,
            );
            let x = if self.rtl {
                rect.x + rect.width - 16.0 - TextLayout::shape_styled(&line, &style).width
            } else {
                rect.x + 16.0
            };
            text_commands.push(TextDrawCommand::styled(
                line,
                x,
                rect.y + self.metrics.text_height(12.0),
                &self.label_style(),
                color.to_linear_f32_rgba(),
                clip.intersect(LayoutRect::new(
                    rect.x + 12.0,
                    rect.y,
                    (rect.width - 24.0).max(0.0),
                    body.y - rect.y + self.metrics.text_height(12.0),
                ))
                .to_array(),
            ));
        }
    }

    /// Baseline of the visual row `index` (scroll applied).
    fn row_baseline(&self, rect: LayoutRect, index: usize) -> f32 {
        let viewport = self.viewport_rect(rect);
        let line_h = self.geometry().line_h;
        viewport.y + index as f32 * line_h - self.scroll.borrow().offset_y()
            + line_h * 0.5
            + self.input_style().size as f32 * 0.4
    }

    /// Visible row indices for the viewport.
    fn visible_rows(&self, rect: LayoutRect, total: usize) -> std::ops::Range<usize> {
        let viewport = self.viewport_rect(rect);
        let line_h = self.geometry().line_h.max(1.0);
        let offset = self.scroll.borrow().offset_y();
        let first = (offset / line_h).floor().max(0.0) as usize;
        let last = ((offset + viewport.height) / line_h).ceil().max(0.0) as usize;
        first.min(total)..last.min(total)
    }
}

impl Widget for Md3TextArea {
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        // The trailing button is a button, not text.
        if self.trailing.is_some()
            && !self.look.is_disabled()
            && self.trailing_rect(rect).contains_point(point.x, point.y)
        {
            return Some(iron_engine_core::core::cursor::CursorIcon::Default);
        }
        self.look.cursor.resolve(self.look.is_disabled())
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        self.look.focus_ring_in(self.body_rect(rect), theme)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    iron_controls::autofocus!(widget field autofocus);

    fn is_focusable(&self) -> bool {
        !self.look.is_disabled()
    }

    /// Prose over several lines; a message box (`EnterKey::Submit`) labels
    /// Enter as send.
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        use iron_engine_core::core::text_input::{EnterAction, TextInputTraits};
        if !self.edits_text() {
            return None;
        }
        let derived = match self.enter_key {
            EnterKey::NewLine => TextInputTraits::prose(),
            EnterKey::Submit => TextInputTraits::prose().with_enter(EnterAction::Send),
        };
        Some(self.look.text_input_overrides().apply(derived))
    }

    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if !self.edits_text() {
            return None;
        }
        self.note_rect(rect);
        let viewport = self.viewport_rect(rect);
        let line_h = self.geometry().line_h;
        let (row, x) = self.with_rows_cache(|rows| self.caret_row(rows));
        Some(LayoutRect::new(
            viewport.x + x,
            viewport.y + row as f32 * line_h - self.scroll.borrow().offset_y(),
            2.0,
            line_h,
        ))
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.look.is_disabled());
        let painted = self.paint_key();
        self.metrics = ctx.ui_metrics;
        self.rtl = ctx.is_rtl();
        self.strings = ctx.strings();
        self.validation.set_context(self.strings, &ctx.motion);
        self.look.sync_status();
        self.look.sync_state_style(ctx);
        // The inner field marks itself; the area repaints when state styles
        // appear or go away for its slot.
        let slot = if self.is_filled() {
            md3_design::app_style::StyleSlot::TextFieldFilled
        } else {
            md3_design::app_style::StyleSlot::TextField
        };
        let styled = ctx.styled_states.contains(slot) || !self.look.style().states.is_empty();
        if styled != self.state_styled {
            self.state_styled = styled;
            self.marks.mark(Dirty::PAINT);
            self.note_tick_state();
        }
        // A rebuild recreated the focused area: it keeps the focus and the caret.
        if iron_controls::inputs::adopts_rebuilt_focus(&mut self.fresh, self.id)
            && !self.focused
            && !self.look.is_disabled()
        {
            self.set_focus(true);
            if let Some(edit) = iron_controls::inputs::recall_caret(self.id) {
                let pos = self.pos_of(edit.caret);
                self.edit.set_cursor(pos, false);
                let anchor = edit.anchor.map(|a| self.pos_of(a));
                self.edit.set_anchor(anchor);
                self.edit.set_preedit(edit.preedit.as_deref());
            }
        }
        if self.look.is_disabled() {
            self.focused = false;
            self.dragging = false;
            self.edit.set_preedit(None);
        }
        self.sync_look();
        if self.paint_key() != painted {
            self.marks.mark(Dirty::PAINT);
        }
        let metrics = self.metrics;
        let variant = self.look.variant();
        let size = self.input_style().size;
        let support = self.look.support_text().map(str::to_owned);
        let counter = self.look.max_length().map(|max| format!("{max}/{max}"));
        let (min, max, auto) = (self.min_rows, self.max_rows, self.auto_resize);
        // The key covers the shown rows at the last width seen: typing that
        // keeps the height (or scrolling) leaves the node clean.
        let shown = self.shown_rows();
        let key = iron_engine_core::layout::layout_key(&(
            &self.look.shown_label(),
            &support,
            &counter,
            (
                variant == TextFieldVariant::Filled,
                variant == TextFieldVariant::Plain,
            ),
            min,
            max,
            auto,
            shown,
            (
                self.max_width.key(),
                (self.leading_icon.is_some(), self.trailing.is_some()),
                self.rtl,
            ),
        ));
        let pads = self.pads();
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        self.max_width.apply(&mut style);
        style.flex_shrink = 0.0;
        // The same key and the style decide whether the node of the
        // last pass is reused as it is.
        if let Some(node) = self.marks.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let lines = &self.edit;
        let node = engine
            .create_keyed_height_node(&style, ctx, key, || {
                let lines: Vec<String> = if auto {
                    lines.lines().to_vec()
                } else {
                    Vec::new()
                };
                move |width| {
                    let g = Geometry::new(metrics, variant);
                    let rows = if auto {
                        count_rows(&lines, size, (width - pads).max(1.0))
                            .max(min)
                            .min(max.unwrap_or(usize::MAX))
                    } else {
                        min
                    };
                    g.label_slot
                        + g.body_height(rows)
                        + support_row_height(metrics, support.as_deref(), counter.as_deref(), width)
                }
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.laid = Some(self.layout_key());
        self.marks.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.sync_scroll(rect);
        let s = theme.scheme();
        let body = self.body_rect(rect);
        let notch = if self.is_filled() || self.is_plain() {
            None
        } else {
            iron_controls::widget_kit::field_notch::outline_notch(
                rect,
                &self.look.shown_label(),
                &self.label_style(),
                self.rtl,
            )
        };
        self.look.paint_shape(body, notch, clip, theme, instances);

        let viewport = self.viewport_rect(rect);
        let view_clip = clip.intersect(viewport);
        let line_h = self.geometry().line_h;
        let offset = self.scroll.borrow().offset_y();
        let size = self.input_style().size;
        self.with_rows_cache(|rows| {
            if self.focused {
                let selection = self.edit.selection();
                if selection.start != selection.end {
                    for index in self.visible_rows(rect, rows.len()) {
                        let Some(&row) = rows.get(index) else {
                            continue;
                        };
                        if row.line < selection.start.line || row.line > selection.end.line {
                            continue;
                        }
                        let text = self.row_text(&row);
                        let len = iron_engine_core::text::grapheme_count(text);
                        let from = if row.line == selection.start.line {
                            selection.start.col
                        } else {
                            0
                        };
                        let to = if row.line == selection.end.line {
                            selection.end.col
                        } else {
                            usize::MAX
                        };
                        let from = from.saturating_sub(row.col).min(len);
                        let to = to.saturating_sub(row.col).min(len);
                        if from >= to {
                            continue;
                        }
                        let top = viewport.y + index as f32 * line_h - offset;
                        for (x, width) in
                            TextLayout::shape(text, size).selection_spans(text, from..to)
                        {
                            instances.push(GpuPrimitiveInstance {
                                bounds: [viewport.x + x, top, width, line_h],
                                clip_bounds: view_clip.to_array(),
                                bg_color: s.primary.with_alpha(45).to_linear_f32_rgba(),
                                ..Default::default()
                            });
                        }
                    }
                }
                let (row, x) = self.caret_row(rows);
                let top = viewport.y + row as f32 * line_h - offset;
                let caret_h = self.metrics.text_height(20.0);
                let caret_x = viewport.x + x;
                let caret_y = top + (line_h - caret_h) * 0.5;
                if self.blink.visible() {
                    instances.push(GpuPrimitiveInstance {
                        bounds: [caret_x, caret_y, 2.0, caret_h],
                        clip_bounds: view_clip.to_array(),
                        corner_radii: [1.0; 4], // geometry: caret
                        bg_color: s.primary.to_linear_f32_rgba(),
                        ..Default::default()
                    });
                }
                if let Some(preedit) = self.edit.preedit() {
                    let width = TextLayout::shape(preedit, size).width;
                    instances.push(GpuPrimitiveInstance {
                        bounds: [caret_x, caret_y + caret_h - 1.0, width.max(8.0), 1.5],
                        clip_bounds: view_clip.to_array(),
                        bg_color: s.secondary.to_linear_f32_rgba(),
                        ..Default::default()
                    });
                }
            }
        });
        // The spinner of an asynchronous validator that waits, at the end
        // of the first row (inside the trailing button, when there is one).
        if self.validation.is_validating() {
            self.validation.paint(
                self.validation_spinner_slot(rect),
                s.primary,
                clip.intersect(body),
                instances,
            );
        }
        // Scroll bar while the text overflows the shown rows.
        if let Some(thumb) = self.scroll.borrow().thumb(
            ScrollAxis::Vertical,
            LayoutRect::new(body.x, viewport.y, body.width - 2.0, viewport.height),
        ) {
            instances.push(GpuPrimitiveInstance {
                bounds: thumb.to_array(),
                clip_bounds: clip.intersect(body).to_array(),
                corner_radii: [2.0; 4], // geometry: text selection
                bg_color: s.on_surface_variant.with_alpha(110).to_linear_f32_rgba(),
                ..Default::default()
            });
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.sync_scroll(rect);
        let s = theme.scheme();
        let style = self.input_style();
        let viewport = self.viewport_rect(rect);
        let view_clip = clip.intersect(viewport).to_array();
        self.paint_label(rect, clip, theme, text_commands);
        let floated = !self.is_filled() || self.look.label_float_progress() >= 0.5;
        let hint = self.hint_text();
        if self.edit.is_empty() && !hint.is_empty() && floated {
            text_commands.push(TextDrawCommand::styled(
                hint.to_owned(),
                viewport.x,
                self.row_baseline(rect, 0),
                &style,
                s.on_surface_variant.to_linear_f32_rgba(),
                view_clip,
            ));
        }
        let color = if self.look.is_disabled() {
            s.on_surface.with_alpha(97)
        } else {
            s.on_surface
        }
        .to_linear_f32_rgba();
        self.with_rows_cache(|rows| {
            for index in self.visible_rows(rect, rows.len()) {
                let Some(row) = rows.get(index) else {
                    continue;
                };
                let text = self.row_text(row);
                if text.is_empty() {
                    continue;
                }
                text_commands.push(TextDrawCommand::styled(
                    text.to_owned(),
                    viewport.x,
                    self.row_baseline(rect, index),
                    &style,
                    color,
                    view_clip,
                ));
            }
            if self.focused && !self.look.is_disabled() {
                if let Some(preedit) = self.edit.preedit() {
                    let (row, x) = self.caret_row(rows);
                    text_commands.push(TextDrawCommand::styled(
                        preedit.to_owned(),
                        viewport.x + x,
                        self.row_baseline(rect, row),
                        &style,
                        s.primary.to_linear_f32_rgba(),
                        view_clip,
                    ));
                }
            }
        });
        let body = self.body_rect(rect);
        if let Some(icon) = self.leading_icon {
            let muted = if self.look.is_disabled() {
                s.on_surface.with_alpha(97)
            } else {
                s.on_surface_variant
            };
            let x = if self.rtl {
                rect.x + rect.width - 36.0
            } else {
                rect.x + 12.0
            };
            let g = self.geometry();
            text_commands.push(TextDrawCommand::icon(
                icon,
                x,
                body.y + g.pad_top + (g.line_h - 24.0) * 0.5,
                24,
                muted.to_linear_f32_rgba(),
                clip.intersect(body).to_array(),
            ));
        }
        if let Some((icon, _)) = &self.trailing {
            let target = self.trailing_rect(rect);
            let muted = if self.look.is_disabled() {
                s.on_surface.with_alpha(97)
            } else {
                s.on_surface_variant
            };
            text_commands.push(TextDrawCommand::icon(
                icon,
                target.x + 12.0,
                target.y + 12.0,
                24,
                muted.to_linear_f32_rgba(),
                clip.intersect(body).to_array(),
            ));
        }
        self.look
            .paint_support(rect, body.y + body.height, clip, theme, text_commands);
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.value_bind.as_ref(), &wake);
        self.look.set_status_wake(&wake);
        self.validation.set_wake(&wake);
        self.hooks.wake = Some(wake);
        self.marks.flags().mark(Dirty::TICK);
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.blink.set_reduced_motion(reduced);
        self.look.set_reduced_motion(reduced);
        self.validation.set_reduced_motion(reduced);
        self.marks.flags().mark(Dirty::TICK);
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.marks.flags())
    }

    /// Public fields change the look without marking: paint every frame
    /// the tree is painted.
    fn retains_paint(&self) -> bool {
        false
    }

    /// Retained layout. Every edit, setter, event and bind marks;
    /// the rows shown follow the width seen in `render` (a new width marks)
    /// and are in the layout key (`Md3TextArea::layout_key`), checked here.
    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.marks.is_clean()
            && !self.value_bind.as_ref().is_some_and(Bind::has_pending)
            && self.laid == Some(self.layout_key())
    }

    /// Idle unless the caret timer is armed or a spring moves; every way out of
    /// idle marks [`Dirty::TICK`].
    fn tick_idle(&self) -> bool {
        self.tick_idle_state()
    }

    fn tick(&mut self, dt: f32) -> bool {
        let synced = match self.value_bind.as_ref().and_then(Bind::take) {
            Some(text) if text != self.text() => {
                self.set_text(&text);
                true
            }
            _ => false,
        };
        let blinked = if self.focused && !self.look.is_disabled() {
            self.blink.tick(self.hooks.wake.as_ref())
        } else {
            self.blink.stop();
            false
        };
        self.sync_look();
        let status = self.look.sync_status();
        if status {
            self.mark_status();
        }
        // The asynchronous validator: its delay, its answer and a submit
        // held for it.
        let polled = if self.validation.is_idle() {
            iron_controls::widget_kit::field_validation::ValidationPoll::default()
        } else {
            use iron_controls::widget_kit::field_validation::ValidatedField as _;
            self.validation.poll(self.look.status_mut())
        };
        if polled.changed {
            self.mark_status();
        }
        if polled.submit {
            if let Some(callback) = &self.hooks.on_submit {
                callback(&self.edit.text());
            }
        }
        let validating = self.validation.tick_spinner(dt);
        if validating {
            self.marks.mark(Dirty::PAINT);
        }
        let moving = self.look.tick(dt);
        blinked || moving || synced || status || polled.changed || polled.waiting || validating
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let (laid, painted) = (self.layout_key(), self.paint_key());
        // The hover is read only by the style of the hovered state of the
        // shape the look paints.
        match event.kind {
            DomEventKind::PointerMove { .. } => self.look.set_hovered(
                !self.look.is_disabled() && rect.contains_point(event.client_x, event.client_y),
            ),
            DomEventKind::PointerLeave | DomEventKind::PointerCancel => {
                self.look.set_hovered(false);
            }
            _ => {}
        }
        let response = self.handle_inner(event, rect);
        self.sync_look();
        // Retained layout and paint see every change the event made,
        // also the ones that answer `Ignored` (a press outside blurs).
        if self.layout_key() != laid {
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        } else if self.paint_key() != painted {
            self.marks.mark(Dirty::PAINT);
        }
        // A rebuild may come before the next paint: the recreated area
        // adopts this caret.
        if self.focused {
            let anchor = self.edit.anchor().map(|a| self.flat_of(a));
            iron_controls::inputs::remember_caret(
                self.id,
                self.flat_of(self.edit.cursor()),
                anchor,
                self.edit.preedit(),
            );
        }
        response
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{
            AccessibilityRole, AccessibleNode, AccessibleText,
        };
        self.note_rect(rect);
        let value = self.edit.text();
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::TextField, rect)
            .with_label(self.look.label().to_owned())
            .with_description(self.look.support_text().map(str::to_owned))
            .with_invalid(self.look.is_invalid())
            .with_required(self.look.is_required())
            .with_multiline(true)
            .with_value(value.clone())
            .with_focusable(!self.look.is_disabled())
            .with_disabled(self.look.is_disabled())
            .with_focused(self.focused && !self.look.is_disabled());
        // From the kept line starts, not a count of the whole text.
        let focus = self.flat_of(self.edit.cursor());
        let anchor = self.edit.anchor().map_or(focus, |a| self.flat_of(a));
        let viewport = self.viewport_rect(rect);
        let line_h = self.geometry().line_h;
        let offset = self.scroll.borrow().offset_y();
        let size = self.input_style().size;
        let mut text = AccessibleText {
            run: self.text_run,
            value,
            anchor,
            focus,
            readonly: self.is_readonly || self.look.is_disabled(),
            line_runs: Vec::new(),
            geometry: Vec::new(),
            anchor_affinity: Default::default(),
            focus_affinity: self.edit.affinity,
        };
        self.with_rows_cache(|rows| {
            // One stable run per visual line, with its own geometry.
            let mut runs = self.line_runs.borrow_mut();
            while runs.len() < rows.len() {
                runs.push(WidgetId::next());
            }
            let mut fragments = self.fragment_ids.borrow_mut();
            while fragments.len() < rows.len() {
                fragments.push(RefCell::new(Vec::new()));
            }
            text.line_runs = runs.iter().take(rows.len()).copied().collect();
            // Only the rows on screen are laid out (shaping every
            // row cost 0.7 s with 100k lines); each starts at its line start
            // plus its column, so no row above the viewport is counted.
            let shown = self.visible_rows(rect, rows.len());
            for (index, row) in rows.iter().enumerate().take(shown.end).skip(shown.start) {
                let flat = self.flat_of(TextPos::new(row.line, row.col));
                let row_text = self.row_text(row);
                let (Some(&run), Some(fragment)) = (runs.get(index), fragments.get(index)) else {
                    continue;
                };
                let mut part = AccessibleText {
                    run,
                    value: row_text.to_owned(),
                    anchor: 0,
                    focus: 0,
                    readonly: true,
                    line_runs: Vec::new(),
                    geometry: Vec::new(),
                    anchor_affinity: Default::default(),
                    focus_affinity: Default::default(),
                };
                part.layout_geometry(
                    &[LayoutRect::new(
                        viewport.x,
                        viewport.y + index as f32 * line_h - offset,
                        viewport.width,
                        line_h,
                    )],
                    size,
                    fragment,
                );
                for mut geometry in part.geometry {
                    geometry.start += flat;
                    text.geometry.push(geometry);
                }
            }
        });
        node.text = Some(text);
        // Busy while an asynchronous validator waits.
        Some(self.validation.annotate(node))
    }

    /// The trailing icon is a virtual button child of the area.
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        let Some((_, label)) = &self.trailing else {
            return Vec::new();
        };
        vec![iron_engine_core::core::accessibility::AccessibleNode::new(
            self.trailing_id,
            iron_engine_core::core::accessibility::AccessibilityRole::Button,
            self.trailing_rect(rect),
        )
        .with_label(label.clone())
        .with_disabled(self.look.is_disabled())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_clamp_between_min_and_max() {
        let area = Md3TextArea::new("A").with_rows(2, Some(4));
        assert_eq!(area.shown_rows_for(1), 2);
        assert_eq!(area.shown_rows_for(3), 3);
        assert_eq!(area.shown_rows_for(40), 4);
        let fixed = Md3TextArea::new("B")
            .with_rows(3, None)
            .with_auto_resize(false);
        assert_eq!(fixed.shown_rows_for(40), 3);
    }

    #[test]
    fn value_and_counter() {
        let area = Md3TextArea::new("A")
            .with_value("ab\ncd")
            .with_max_length(10);
        assert_eq!(area.lines().len(), 2);
        assert_eq!(area.counter_text().as_deref(), Some("5/10"));
        assert!(!area.can_undo());
    }
}

/// One typed key must wrap only the line it changed.
#[cfg(test)]
mod r62_x27_rows_guard {
    use super::*;

    fn rows_of(area: &Md3TextArea) -> Vec<(usize, usize, usize, usize)> {
        area.with_rows_cache(|rows| {
            rows.iter()
                .map(|r| (r.line, r.start, r.end, r.col))
                .collect()
        })
    }

    #[test]
    fn r62_x27_keystroke_wraps_only_the_changed_line() {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let text = (0..5_000)
            .map(|i| format!("line {i}: example text"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut area = Md3TextArea::new("A").with_value(&text);
        area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        area.edit.set_cursor(TextPos::new(2_500, 0), false);
        let _ = area.visual_line_count();
        // A first key takes the change the text loaded at creation left
        // pending; after it, the rows are in step with the edits.
        area.handle_event(&DomEvent::new(DomEventKind::TextInput("b".into())), rect);
        let _ = area.visual_line_count();
        area.rows_cache.borrow_mut().wrapped_lines = 0;
        area.handle_event(&DomEvent::new(DomEventKind::TextInput("a".into())), rect);
        let _ = area.visual_line_count();
        let wrapped = area.rows_cache.borrow().wrapped_lines;
        assert!(
            wrapped <= 1,
            "a key rewraps only the replaced line, not the whole text: {wrapped} lines"
        );
    }

    /// One 200 KB line wraps in one pass over its graphemes: the column of
    /// each row is counted on from the row before, not from the line start.
    #[test]
    fn a_long_single_line_wraps_in_linear_work() {
        let line = "word ".repeat(40_000);
        assert_eq!(line.len(), 200_000);
        ROW_COL_BYTES.with(|b| b.set(0));
        let mut rows = Vec::new();
        build_rows(std::slice::from_ref(&line), 16, 300.0, &mut rows);
        assert!(rows.len() > 1_000, "the line wraps: {} rows", rows.len());
        let counted = ROW_COL_BYTES.with(std::cell::Cell::get);
        assert!(
            counted <= line.len(),
            "{counted} bytes counted for a {} byte line",
            line.len()
        );
        // The columns are the grapheme counts of the prefixes.
        for row in rows.iter().step_by(97) {
            let prefix = line.get(..row.start).unwrap_or("");
            assert_eq!(row.col, iron_engine_core::text::grapheme_count(prefix));
        }
    }

    /// A key does not copy the whole text into the look, nor count
    /// the graphemes of every line above the caret to remember it.
    #[test]
    fn r67_keystroke_neither_copies_nor_recounts_the_text() {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let text = (0..5_000)
            .map(|i| format!("line {i}: example text"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut area = Md3TextArea::new("A").with_value(&text);
        area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        area.edit.set_cursor(TextPos::new(2_500, 0), false);
        area.handle_event(&DomEvent::new(DomEventKind::TextInput("b".into())), rect);
        area.line_starts.borrow_mut().counted_lines = 0;
        area.handle_event(&DomEvent::new(DomEventKind::TextInput("a".into())), rect);
        let mirrored = area.look.value().len();
        assert!(
            mirrored <= 4,
            "the key copied {mirrored} bytes of the text into the look field"
        );
        let counted = area.line_starts.borrow().counted_lines;
        assert!(
            counted <= 1,
            "the key counted the graphemes of {counted} lines to remember the cursor"
        );
        let flat = area.edit.flat_of(area.edit.cursor());
        assert_eq!(
            iron_controls::inputs::recall_caret(area.id).map(|e| e.caret),
            Some(flat)
        );
    }

    /// Guard: after edits that join, split and add lines, the rows equal a
    /// full wrap of the current text.
    #[test]
    fn r62_x27_rows_after_edits_equal_a_full_wrap() {
        let rect = LayoutRect::new(0.0, 0.0, 240.0, 400.0);
        let text = (0..60)
            .map(|i| format!("line {i}: example text a bit longer so that it wraps"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut area = Md3TextArea::new("A").with_value(&text);
        area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        let check = |area: &Md3TextArea| {
            let mut full = Vec::new();
            build_rows(
                area.edit.lines(),
                area.input_style().size,
                area.wrap_width.get(),
                &mut full,
            );
            let expected: Vec<_> = full
                .iter()
                .map(|r| (r.line, r.start, r.end, r.col))
                .collect();
            let got = rows_of(area);
            let at = (0..got.len().max(expected.len())).find(|&i| got.get(i) != expected.get(i));
            assert!(
                at.is_none(),
                "first difference at {at:?}: got {:?}, expected {:?} (lines {} and {})",
                at.and_then(|i| got.get(i)),
                at.and_then(|i| expected.get(i)),
                got.len(),
                expected.len()
            );
        };
        check(&area);
        area.edit.set_cursor(TextPos::new(30, 5), false);
        area.handle_event(
            &DomEvent::new(DomEventKind::TextInput("ü e\u{301} ".into())),
            rect,
        );
        check(&area);
        area.handle_event(
            &DomEvent::new(DomEventKind::KeyDown {
                key_code: 13,
                shift: false,
                ctrl: false,
                alt: false,
            }),
            rect,
        );
        check(&area);
        for _ in 0..3 {
            area.handle_event(
                &DomEvent::new(DomEventKind::KeyDown {
                    key_code: 8,
                    shift: false,
                    ctrl: false,
                    alt: false,
                }),
                rect,
            );
        }
        check(&area);
        area.edit.set_cursor(TextPos::new(10, 0), false);
        area.handle_event(
            &DomEvent::new(DomEventKind::TextInput("x\ny\nz".into())),
            rect,
        );
        check(&area);
    }
}

/// Cost of one typed key in the middle of a large text area.
/// Measure with `cargo test --release -p iron-components-document --lib r62_x27_text_area -- --nocapture`.
#[cfg(test)]
mod r62_x27_text_area_cost {
    use super::*;

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    /// Median of five runs, after one warm-up run, in nanoseconds.
    fn measure(mut op: impl FnMut()) -> u128 {
        op();
        let mut samples: Vec<u128> = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                op();
                start.elapsed().as_nanos()
            })
            .collect();
        samples.sort_unstable();
        samples[2]
    }

    /// Prints the numbers; with `IRON_TIME_BUDGETS` it holds the key at 1M lines to a budget.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn r62_x27_text_area_bench_keystroke_at_scale() {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let mut key_1m_us = 0u128;
        for lines in [100_000usize, 1_000_000] {
            let text = (0..lines)
                .map(|i| format!("line {i}: example text"))
                .collect::<Vec<_>>()
                .join("\n");
            let start = std::time::Instant::now();
            let mut area = Md3TextArea::new("A").with_value(&text);
            let build_ms = start.elapsed().as_millis();
            area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
            area.edit.set_cursor(TextPos::new(lines / 2, 0), false);
            let key_ns = measure(|| {
                area.handle_event(&DomEvent::new(DomEventKind::TextInput("a".into())), rect);
            });
            // Part of the key cost: the whole text join (the wrap of every
            // line left the key path).
            let join_us = measure(|| {
                std::hint::black_box(area.edit.text());
            }) / 1_000;
            if lines == 1_000_000 {
                key_1m_us = key_ns / 1_000;
            }
            println!(
                "text area lines={lines} build={build_ms}ms key_in_middle={}us \
                 join_text={join_us}us",
                key_ns / 1_000
            );
        }
        if time_budgets() {
            // About 1.6 ms (release, Windows); the limit leaves room for a slower run.
            assert!(key_1m_us < 4_500, "key at 1M lines: {key_1m_us} us");
        }
    }
}

/// Publishing the accessibility node lays out only the rows on
/// screen and counts no line above them.
#[cfg(test)]
mod r67_access_visible_rows {
    use super::*;

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn area(lines: usize) -> Md3TextArea {
        let text = (0..lines)
            .map(|i| format!("linha {i} ação"))
            .collect::<Vec<_>>()
            .join("\n");
        Md3TextArea::new("A").with_value(&text)
    }

    #[test]
    fn r67_access_node_lays_out_only_visible_rows() -> Result<(), String> {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let mut area = area(5_000);
        area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        area.edit.set_cursor(TextPos::new(2_000, 0), false);
        area.edit.set_cursor(TextPos::new(2_001, 3), true);
        area.reveal_pending.set(true);
        area.sync_scroll(rect);
        if area.scroll.borrow().offset_y() <= 0.0 {
            return Err("the scroll did not move".into());
        }
        let anchor = area.flat_of(TextPos::new(2_000, 0));
        let focus = area.flat_of(TextPos::new(2_001, 3));
        let node = area.accessibility_node(rect).ok_or("no node")?;
        let text = node.text.ok_or("no text")?;
        let viewport = area.viewport_rect(rect);
        let visible = (viewport.height / area.geometry().line_h).ceil() as usize + 2;
        if text.geometry.len() > visible {
            return Err(format!(
                "laid out {} lines for {visible} visible",
                text.geometry.len()
            ));
        }
        if (text.anchor, text.focus) != (anchor, focus) {
            return Err(format!(
                "selection {} {} != {anchor} {focus}",
                text.anchor, text.focus
            ));
        }
        let all: Vec<char> = area.text().chars().collect();
        for g in &text.geometry {
            let len = g.value.chars().count();
            let real: String = all
                .get(g.start..g.start + len)
                .unwrap_or(&[])
                .iter()
                .collect();
            if real != g.value {
                return Err(format!(
                    "fragment at {}: {:?} != {:?}",
                    g.start, g.value, real
                ));
            }
        }
        if !text
            .geometry
            .iter()
            .any(|g| g.start <= focus && focus <= g.start + g.value.chars().count())
        {
            return Err("the cursor line was left out".into());
        }
        Ok(())
    }

    /// Prints the publication time; with `IRON_TIME_BUDGETS` it holds the 1M-line
    /// figure to a budget.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn r67_bench_access_node_at_scale() {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let mut at_1m_us = 0u128;
        for lines in [100_000usize, 1_000_000] {
            let mut area = area(lines);
            area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
            area.edit.set_cursor(TextPos::new(lines / 2, 0), false);
            area.reveal_pending.set(true);
            area.sync_scroll(rect);
            let mut times = Vec::new();
            for _ in 0..5 {
                let start = std::time::Instant::now();
                std::hint::black_box(area.accessibility_node(rect));
                times.push(start.elapsed().as_micros());
            }
            times.sort_unstable();
            at_1m_us = times[2];
            println!(
                "text area lines={lines} accessibility_median={}us",
                times[2]
            );
        }
        if time_budgets() {
            // About 11.5 ms (release, Windows); the limit leaves room for a slower run.
            assert!(
                at_1m_us < 30_000,
                "accessibility node at 1M lines: {at_1m_us} us"
            );
        }
    }
}

/// The lines hook reports only the lines an edit replaced, without
/// joining the whole text on every key.
#[cfg(test)]
mod r68_lines_change {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn r68_lines_hook_gets_only_the_replaced_lines() {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        /// Range of the change, the new lines and the line count after it.
        type Seen = (usize, usize, usize, Vec<String>, usize);
        let seen: Rc<RefCell<Vec<Seen>>> = Rc::default();
        let sink = seen.clone();
        let mut area = Md3TextArea::new("A")
            .with_value("one\nfour\nsix")
            .with_on_lines_change(move |edit| {
                let change = edit.change();
                sink.borrow_mut().push((
                    change.start,
                    change.old_end,
                    change.new_end,
                    edit.new_lines().to_vec(),
                    edit.lines().len(),
                ));
            });
        area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        area.edit.set_cursor(TextPos::new(1, 4), false);
        area.handle_event(&DomEvent::new(DomEventKind::TextInput("s".into())), rect);
        area.handle_event(&DomEvent::new(DomEventKind::TextInput("\n".into())), rect);
        let seen = seen.borrow();
        assert_eq!(seen.len(), 2, "one call per edit: {seen:?}");
        // The value loaded at creation is not part of the first edit.
        assert_eq!(seen[0], (1, 2, 2, vec!["fours".to_string()], 3));
        assert_eq!(
            seen[1],
            (1, 2, 3, vec!["fours".to_string(), String::new()], 4)
        );
    }

    #[test]
    fn r68_lines_hook_text_matches_the_whole_text() {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let whole: Rc<RefCell<Vec<String>>> = Rc::default();
        let joined: Rc<RefCell<Vec<String>>> = Rc::default();
        let (w, j) = (whole.clone(), joined.clone());
        let mut area = Md3TextArea::new("A")
            .with_value("a\nb")
            .with_on_change(move |text| w.borrow_mut().push(text.to_string()))
            .with_on_lines_change(move |edit| j.borrow_mut().push(edit.text()));
        area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        area.handle_event(&DomEvent::new(DomEventKind::TextInput("x".into())), rect);
        assert!(area.paste_text("y\nz"));
        assert_eq!(*whole.borrow(), *joined.borrow());
        assert_eq!(whole.borrow().len(), 2);
    }
}

/// Bench (release): one key in a text of 1 million lines
/// with the whole-text hook and with the lines hook.
#[cfg(test)]
mod r68_lines_change_bench {
    use super::*;

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    fn key_time(lines_hook: bool) -> std::time::Duration {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let text = (0..1_000_000)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let area = Md3TextArea::new("A").with_value(&text);
        let mut area = if lines_hook {
            area.with_on_lines_change(|edit| {
                std::hint::black_box(edit.new_lines());
            })
        } else {
            area.with_on_change(|text| {
                std::hint::black_box(text);
            })
        };
        area.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        area.edit.set_cursor(TextPos::new(500_000, 3), false);
        let mut times: Vec<_> = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                area.handle_event(&DomEvent::new(DomEventKind::TextInput("a".into())), rect);
                start.elapsed()
            })
            .collect();
        times.sort();
        times[2]
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn r68_key_with_each_hook() {
        let whole = key_time(false);
        let lines = key_time(true);
        println!("key, 1M lines: on_change {whole:?}, on_lines_change {lines:?}");
        if time_budgets() {
            // About 8.2 ms (whole-text hook) and 2.0 ms (lines hook) (release,
            // Windows); the limit leaves room for a slower run.
            assert!(whole.as_secs_f64() * 1e3 < 21.0, "{whole:?}");
            assert!(lines.as_secs_f64() * 1e3 < 5.0, "{lines:?}");
        }
    }
}

#[cfg(test)]
mod plain_variant_tests {
    use super::*;

    fn rect() -> LayoutRect {
        LayoutRect::new(0.0, 0.0, 300.0, 120.0)
    }

    /// Primitives that frame or fill the body: as wide as it, or bordered.
    fn frames(area: &Md3TextArea) -> usize {
        let mut out = Vec::new();
        area.render(rect(), rect(), &ThemeManager::default(), &mut out);
        out.iter()
            .filter(|i| i.bounds[2] >= rect().width - 0.5 || i.border_width() > 0.0)
            .count()
    }

    fn texts(area: &Md3TextArea) -> Vec<String> {
        let mut out = Vec::new();
        area.render_text(rect(), rect(), &ThemeManager::default(), &mut out);
        out.iter().map(|c| c.text.to_string()).collect()
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn focused(mut area: Md3TextArea) -> Md3TextArea {
        area.set_focus(true);
        area
    }

    #[test]
    fn outlined_and_filled_still_paint_a_frame() {
        for variant in [TextFieldVariant::Outlined, TextFieldVariant::Filled] {
            let area = Md3TextArea::new("Notes").with_variant(variant);
            assert!(frames(&area) > 0, "{variant:?}");
        }
    }

    #[test]
    fn plain_paints_no_outline_nor_fill_with_and_without_focus() {
        let area = Md3TextArea::new("Notes").with_variant(TextFieldVariant::Plain);
        assert_eq!(frames(&area), 0);
        assert_eq!(frames(&focused(area)), 0);
    }

    #[test]
    fn plain_keeps_the_theme_focus_ring() {
        let area = focused(Md3TextArea::new("Notes").with_variant(TextFieldVariant::Plain));
        let ring = area.focus_ring(rect(), &ThemeManager::default());
        assert!(matches!(
            ring,
            iron_engine_core::core::widget::FocusRing::Shape { .. }
        ));
    }

    #[test]
    fn plain_label_is_the_hint_while_empty() {
        let area = Md3TextArea::new("Notes").with_variant(TextFieldVariant::Plain);
        assert_eq!(texts(&area), ["Notes"]);
        assert_eq!(texts(&focused(area)), ["Notes"]);
        let typed = Md3TextArea::new("Notes")
            .with_variant(TextFieldVariant::Plain)
            .with_value("hello");
        assert_eq!(texts(&typed), ["hello"]);
    }

    #[test]
    fn plain_placeholder_wins_over_the_label_as_hint() {
        let area = Md3TextArea::new("Notes")
            .with_placeholder("Write")
            .with_variant(TextFieldVariant::Plain);
        assert_eq!(texts(&area), ["Write"]);
    }
}
