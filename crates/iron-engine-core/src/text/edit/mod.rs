//! # Text editing core
//!
//! A single editing model for the text field, the text area and the code
//! editor:
//!
//! - [`TextEditState`]: lines, caret and anchor per grapheme ([`TextPos`]),
//!   affinity, preferred x ("sticky x") of the vertical arrows, composition
//!   text (preedit), undo/redo history with 500 ms coalescing
//!   and a limit of 64 edits or 1 MiB, and an input filter
//!   ([`InputFilter`]) for mask and number.
//! - [`EditCommand`], [`Motion`] and [`EditOutcome`]: the vocabulary that the
//!   widgets translate from the keyboard ([`key_command`]) or the pointer.
//! - [`LineLayout`]: what the core needs from whoever measures the text (caret,
//!   hit test, visual neighbour and automatic wrapping). [`ShapedLines`]
//!   uses the library's shaper and [`wrap_line_ranges`]; [`FixedAdvance`] is
//!   a monospaced metric without fonts (tests and hosts without text).
//! - [`CaretBlink`]: the caret blinks through a conductor timer
//!   (`MainHandle::run_after`), never through `tick`; without focus there is no timer and the
//!   widget stays idle.
//!
//! Positions are in graphemes (UAX #29). "Flat" indices count each line
//! break as one grapheme, like `AccessibleText`.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use unicode_segmentation::UnicodeSegmentation;

use super::layout::{wrap_line_ranges, CaretAffinity, TextCaret, TextLayout};
use crate::core::keyboard::KeyCode;
use crate::js::events::{DomEvent, DomEventKind};
mod blink;
mod filter;
mod keys;
mod layout;
mod motion;
mod ops;
pub use blink::{CaretBlink, BLINK_HALF_PERIOD, BLINK_TIMEOUT};
pub use filter::{FilterRequest, FilterVerdict, InputFilter};
pub use keys::{key_command, key_commands};
pub use layout::{FixedAdvance, LineLayout, ShapedLines};

/// History coalescing window: edits of the same kind, contiguous and within
/// this time of each other become a single undo step.
pub const COALESCE_WINDOW: Duration = Duration::from_millis(500);
/// Maximum number of steps kept in the undo history.
pub const HISTORY_LIMIT: usize = 64;
/// Maximum UTF-8 bytes kept in the history (undo + redo).
pub const HISTORY_BYTES: usize = 1024 * 1024;

/// Logical position: line and column in graphemes within the line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextPos {
    /// Line index.
    pub line: usize,
    /// Column index, in graphemes.
    pub col: usize,
}

impl TextPos {
    /// Creates a position from the line and the column.
    pub const fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

/// Destination of a cursor movement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    /// One grapheme to the left, in the visual order of the line (bidi).
    Left,
    /// One grapheme to the right, in the visual order of the line (bidi).
    Right,
    /// Start of the previous word (grapheme classes: word, space, punctuation).
    WordLeft,
    /// End of the next word.
    WordRight,
    /// One visual line up (respects automatic wrapping and the preferred x).
    Up,
    /// One visual line down.
    Down,
    /// `n` visual lines up.
    PageUp(usize),
    /// `n` visual lines down.
    PageDown(usize),
    /// Start of the visual line.
    LineStart,
    /// End of the visual line.
    LineEnd,
    /// Start of the document.
    DocStart,
    /// End of the document.
    DocEnd,
}

/// Editing command.
#[derive(Debug, Clone, PartialEq)]
pub enum EditCommand {
    /// Replaces the selection with the text (typing, IME commit, paste).
    Insert(String),
    /// Breaks the line (multiline only; on a single line it becomes [`EditCommand::Submit`]).
    InsertNewline,
    /// Deletes the selection or the grapheme before the cursor.
    Backspace,
    /// Deletes the selection or the grapheme after the cursor.
    Delete,
    /// Deletes up to the start of the word (Ctrl+Backspace).
    DeleteWordBack,
    /// Deletes up to the end of the word (Ctrl+Delete).
    DeleteWordForward,
    /// Moves the cursor; `extend` extends the selection (Shift).
    Move {
        /// Index of the movement to apply.
        motion: Motion,
        /// If true, extends the selection.
        extend: bool,
    },
    /// Selects all.
    SelectAll,
    /// Replaces the whole text (for example, `AccessibilitySetValue`); enters the
    /// history.
    SetText(String),
    /// Selection by flat indices.
    SetSelection {
        /// Flat index of the selection anchor.
        anchor: usize,
        /// Flat index of the selection focus.
        focus: usize,
    },
    /// Undoes the last edit.
    Undo,
    /// Redoes the last undone edit.
    Redo,
    /// Copy: the widget hands [`TextEditState::selected_text`] to the
    /// clipboard; the core changes nothing.
    Copy,
    /// Cut: the widget copies first; the core deletes the selection.
    Cut,
    /// Paste: the widget reads the clipboard and applies `Insert`.
    Paste,
    /// Enter on a single line (the widget calls `on_submit`).
    Submit,
}

/// Result of [`TextEditState::apply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOutcome {
    /// The command does not apply (read-only, nothing to undo...).
    Ignored,
    /// Applied, with no visible effect (cursor already at the limit, for example).
    Unchanged,
    /// Cursor or selection changed; the text did not.
    Moved,
    /// The text changed.
    Edited,
    /// The input filter rejected the edit; nothing changed.
    Rejected,
}

impl EditOutcome {
    /// The text changed.
    pub fn text_changed(self) -> bool {
        self == Self::Edited
    }
    /// The command was handled by the core (anything but `Ignored`).
    pub fn handled(self) -> bool {
        self != Self::Ignored
    }
}

/// Class of a grapheme for word movements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphemeClass {
    /// Whitespace.
    Space,
    /// Letter or digit (word characters).
    Word,
    /// Punctuation and other symbols.
    Punct,
}

/// Grapheme class: space, word (letter, digit, `_`, marks) or punctuation.
pub fn grapheme_class(grapheme: &str) -> GraphemeClass {
    match grapheme.chars().next() {
        Some(c) if c.is_whitespace() => GraphemeClass::Space,
        Some(c) if c.is_alphanumeric() || c == '_' => GraphemeClass::Word,
        // Emoji and other symbols group like words (no break inside a run).
        Some(c) if !c.is_ascii() && !c.is_ascii_punctuation() => GraphemeClass::Word,
        _ => GraphemeClass::Punct,
    }
}

// ----------------------------------------------------------------------------
// Estado
// ----------------------------------------------------------------------------

/// L8: range of lines replaced since the last
/// [`TextEditState::take_line_change`]: the previous lines `start..old_end`
/// became the current lines `start..new_end` (the ones outside did not change).
/// Lets a mirror of the lines (like the `lines` mirror of the code
/// editor) copy only what changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineChange {
    /// First replaced line.
    pub start: usize,
    /// End (exclusive) of the replaced range, in the previous lines.
    pub old_end: usize,
    /// End (exclusive) of the replaced range, in the current lines.
    pub new_end: usize,
}

impl LineChange {
    /// The replacement `self` followed by another, `then` (in the lines after
    /// `self`), as a single replacement.
    pub fn then(self, then: LineChange) -> LineChange {
        let start = self.start.min(then.start);
        let hi = self.new_end.max(then.old_end);
        LineChange {
            start,
            old_end: self.old_end + (hi - self.new_end),
            new_end: hi - then.old_end + then.new_end,
        }
    }
}

/// A history step keeps only the lines that changed. Applied to the
/// current text, it replaces the lines `start..start + replaced` with `lines` and
/// sets the cursor and the anchor from before (the same state that the stored
/// whole text gave).
#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    start: usize,
    replaced: usize,
    lines: Vec<String>,
    cursor: TextPos,
    anchor: Option<TextPos>,
}

impl Snapshot {
    /// UTF-8 bytes kept (the lines joined by `\n`).
    fn bytes(&self) -> usize {
        self.lines.iter().map(String::len).sum::<usize>() + self.lines.len().saturating_sub(1)
    }

    /// `self` (which takes text S1 to S0) after `step` (which takes the
    /// current text S2 to S1): a single step that takes S2 to S0. `current` is
    /// the lines of S2. Costs the lines of the two ranges (and whatever lies
    /// between them), not the document.
    fn after(self, step: &Snapshot, current: &[String]) -> Snapshot {
        let (a, b, c) = (step.start, step.lines.len(), step.replaced);
        let (us, ue) = (self.start, self.start + self.replaced);
        let (lo, hi) = (us.min(a), ue.max(a + b));
        // Line `i` of S1: inside the range of `step`, the stored one; outside,
        // the one from S2 at the matching place.
        let s1 = |i: usize| -> String {
            let line = if (a..a + b).contains(&i) {
                step.lines.get(i - a)
            } else if i < a {
                current.get(i)
            } else {
                current.get(i - b + c)
            };
            line.cloned().unwrap_or_default()
        };
        let mut lines = Vec::with_capacity(hi - lo - self.replaced + self.lines.len());
        lines.extend((lo..us).map(s1));
        lines.extend(self.lines);
        lines.extend((ue..hi).map(s1));
        Snapshot {
            start: lo,
            replaced: hi - lo - b + c,
            lines,
            cursor: self.cursor,
            anchor: self.anchor,
        }
    }
}

/// Range that differs between `old` and `new` (common prefix and suffix
/// excluded): `(start, end in old, end in new)`.
fn diff_region(old: &[String], new: &[String]) -> (usize, usize, usize) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    (prefix, old.len() - suffix, new.len() - suffix)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Insert,
    DeleteBack,
    DeleteForward,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct LastEdit {
    kind: EditKind,
    at: Duration,
    end: TextPos,
}

/// Editing state shared by the text widgets (see the module).
#[derive(Debug, Clone, PartialEq)]
pub struct TextEditState {
    lines: Vec<String>,
    cursor: TextPos,
    anchor: Option<TextPos>,
    /// Caret affinity at bidi and automatic-wrapping boundaries.
    pub affinity: CaretAffinity,
    sticky_x: Option<f32>,
    preedit: Option<String>,
    single_line: bool,
    readonly: bool,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<LastEdit>,
    filter: Option<InputFilter>,
    /// L8: lines replaced since the last `take_line_change` (outside
    /// equality).
    changed: PendingChange,
    /// The same, for a second reader ([`Self::take_edit_change`]).
    edit_changed: PendingChange,
    /// Open undo group ([`Self::begin_undo_group`]).
    group: Option<u64>,
    /// Group the top undo step was recorded in.
    top_group: Option<u64>,
}

iron_thread_store::thread_store! {
    /// Undo group of the input being delivered now
    /// ([`set_input_undo_group`]).
    static INPUT_GROUP: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Makes the edits applied on this thread until the next call join
/// undo group `group` (see [`TextEditState::begin_undo_group`]) and returns
/// the previous value. The host sets it around the delivery of grouped text
/// (a dictation session's phrases,
/// `iron_engine_core::core::interaction::request_dictated_text_in_group`) and
/// clears it right after, so whatever editor receives the text groups it
/// without knowing who sent it.
pub fn set_input_undo_group(group: Option<u64>) -> Option<u64> {
    INPUT_GROUP.with(|g| g.replace(group))
}

/// The undo group set by [`set_input_undo_group`], if any.
pub fn input_undo_group() -> Option<u64> {
    INPUT_GROUP.with(std::cell::Cell::get)
}

/// Pending replacement for the mirrors; never part of equality.
#[derive(Debug, Clone, Copy, Default)]
struct PendingChange(Option<LineChange>);

impl PartialEq for PendingChange {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Default for TextEditState {
    fn default() -> Self {
        Self::new()
    }
}

/// One visual row covering `len` bytes.
fn whole_line(len: usize) -> Arc<[Range<usize>]> {
    std::iter::once(0..len).collect()
}

fn grapheme_len(s: &str) -> usize {
    s.graphemes(true).count()
}

/// Byte of column `col` (in graphemes) of `s`, clamped to the end.
fn byte_of_col(s: &str, col: usize) -> usize {
    s.grapheme_indices(true)
        .nth(col)
        .map_or(s.len(), |(byte, _)| byte)
}

fn normalize_breaks(text: &str) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.to_owned()
    }
}

impl TextEditState {
    /// Empty state, multiline, editable.
    pub fn new() -> Self {
        Self {
            lines: vec![String::new()],
            cursor: TextPos::default(),
            anchor: None,
            affinity: CaretAffinity::Leading,
            sticky_x: None,
            preedit: None,
            single_line: false,
            readonly: false,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            filter: None,
            changed: PendingChange(None),
            edit_changed: PendingChange(None),
            group: None,
            top_group: None,
        }
    }

    /// State with the given text and the cursor at the start.
    pub fn from_text(text: &str) -> Self {
        let mut state = Self::new();
        state.replace_text(text);
        state.cursor = TextPos::default();
        state
    }

    /// Single line only: inserted line breaks are removed and Enter becomes
    /// [`EditCommand::Submit`].
    pub fn with_single_line(mut self, single: bool) -> Self {
        self.set_single_line(single);
        self
    }

    /// Sets whether the field is single-line.
    pub fn set_single_line(&mut self, single: bool) {
        self.single_line = single;
        if single && self.lines.len() > 1 {
            let text = self.lines.concat();
            self.replace_text(&text);
        }
    }

    /// Tells whether the field is single-line.
    pub fn is_single_line(&self) -> bool {
        self.single_line
    }

    /// Read-only: movements and copy work, edits are `Ignored`.
    pub fn set_readonly(&mut self, readonly: bool) {
        self.readonly = readonly;
        if readonly {
            self.preedit = None;
        }
    }

    /// Tells whether the field is read-only.
    pub fn is_readonly(&self) -> bool {
        self.readonly
    }

    /// Installs (or removes) the input filter.
    pub fn set_filter(&mut self, filter: Option<InputFilter>) {
        self.filter = filter;
    }

    /// Returns the input filter, if any.
    pub fn filter(&self) -> Option<&InputFilter> {
        self.filter.as_ref()
    }

    // -- leitura --------------------------------------------------------------

    /// Returns the lines of the text.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Returns the line at index `index`, or empty if it does not exist.
    pub fn line(&self, index: usize) -> &str {
        self.lines.get(index).map_or("", String::as_str)
    }

    /// Returns the number of lines.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Full text, lines joined by `\n`.
    pub fn text(&self) -> String {
        #[cfg(test)]
        tests::TEXT_BUILDS.with(|n| n.set(n.get() + 1));
        self.lines.join("\n")
    }

    /// Tells whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines.first().is_some_and(String::is_empty)
    }

    /// Total graphemes, counting each break as one.
    pub fn len_graphemes(&self) -> usize {
        self.lines.iter().map(|l| grapheme_len(l)).sum::<usize>() + self.lines.len() - 1
    }

    /// Returns the current cursor position.
    pub fn cursor(&self) -> TextPos {
        self.cursor
    }

    /// Returns the selection anchor, if any.
    pub fn anchor(&self) -> Option<TextPos> {
        self.anchor
    }

    /// Anchor (or the cursor, with no selection).
    pub fn anchor_or_cursor(&self) -> TextPos {
        self.anchor.unwrap_or(self.cursor)
    }

    /// Returns the preferred visual column for moving the cursor up and down, if any.
    pub fn sticky_x(&self) -> Option<f32> {
        self.sticky_x
    }

    /// Returns the text of the IME composition in progress, if any.
    pub fn preedit(&self) -> Option<&str> {
        self.preedit.as_deref()
    }

    /// IME composition in progress (`None` or empty ends it).
    pub fn set_preedit(&mut self, text: Option<&str>) {
        self.preedit = text.filter(|t| !t.is_empty()).map(str::to_owned);
    }

    /// Cancels the composition; returns whether there was one.
    pub fn take_preedit(&mut self) -> Option<String> {
        self.preedit.take()
    }

    /// Flat position of `pos`.
    pub fn flat_of(&self, pos: TextPos) -> usize {
        let pos = self.clamp(pos);
        self.lines
            .iter()
            .take(pos.line)
            .map(|l| grapheme_len(l) + 1)
            .sum::<usize>()
            + pos.col
    }

    /// Position of a flat index (clamped to the end).
    pub fn pos_of(&self, mut flat: usize) -> TextPos {
        for (line, text) in self.lines.iter().enumerate() {
            let len = grapheme_len(text);
            if flat <= len {
                return TextPos::new(line, flat);
            }
            flat -= len + 1;
        }
        self.end()
    }

    /// Returns the cursor position as a flat index.
    pub fn cursor_flat(&self) -> usize {
        self.flat_of(self.cursor)
    }

    /// End of the document.
    pub fn end(&self) -> TextPos {
        let line = self.lines.len().saturating_sub(1);
        TextPos::new(line, grapheme_len(self.line(line)))
    }

    /// Clamps `pos` to the text.
    pub fn clamp(&self, pos: TextPos) -> TextPos {
        let line = pos.line.min(self.lines.len().saturating_sub(1));
        TextPos::new(line, pos.col.min(grapheme_len(self.line(line))))
    }

    /// Ordered selection (empty without a selection).
    pub fn selection(&self) -> Range<TextPos> {
        let a = self.clamp(self.anchor_or_cursor());
        let c = self.clamp(self.cursor);
        a.min(c)..a.max(c)
    }

    /// Selection in flat indices.
    pub fn selection_flat(&self) -> Range<usize> {
        let r = self.selection();
        self.flat_of(r.start)..self.flat_of(r.end)
    }

    /// Tells whether any text is selected.
    pub fn has_selection(&self) -> bool {
        let r = self.selection();
        r.start != r.end
    }

    /// Text of a range of positions.
    pub fn text_in(&self, range: Range<TextPos>) -> String {
        let (s, e) = (self.clamp(range.start), self.clamp(range.end));
        if s >= e {
            return String::new();
        }
        if s.line == e.line {
            let line = self.line(s.line);
            return line[byte_of_col(line, s.col)..byte_of_col(line, e.col)].to_owned();
        }
        let first = self.line(s.line);
        let mut out = first[byte_of_col(first, s.col)..].to_owned();
        for line in self.lines.iter().take(e.line).skip(s.line + 1) {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        let last = self.line(e.line);
        out.push_str(&last[..byte_of_col(last, e.col)]);
        out
    }

    /// Selected text, or `None` without a selection.
    pub fn selected_text(&self) -> Option<String> {
        self.has_selection().then(|| self.text_in(self.selection()))
    }

    // -- escrita direta ---------------------------------------------------------

    /// Replaces the whole text without going through the history or the filter (a value
    /// coming from outside, like a `Signal`). The cursor is clamped, the selection and the
    /// composition go away.
    pub fn replace_text(&mut self, text: &str) {
        let text = normalize_breaks(text);
        self.swap_lines(if self.single_line {
            vec![text.replace('\n', "")]
        } else {
            text.split('\n').map(str::to_owned).collect()
        });
        self.cursor = self.clamp(self.cursor);
        self.anchor = None;
        self.preedit = None;
        self.sticky_x = None;
        self.last_edit = None;
    }

    /// Replaces the lines without going through the history (compatibility with public
    /// widget fields).
    pub fn replace_lines(&mut self, lines: Vec<String>) {
        self.swap_lines(if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        });
        self.cursor = self.clamp(self.cursor);
        self.anchor = self.anchor.map(|a| self.clamp(a));
        self.last_edit = None;
    }

    /// Replaces the lines in `range` (clamped to the document) with `lines`,
    /// outside the undo history like [`Self::replace_lines`], but reports
    /// only that range through [`Self::take_line_change`]. The document
    /// never ends up without a line. Lines must not contain `\n`.
    pub fn splice_lines(&mut self, range: std::ops::Range<usize>, lines: Vec<String>) {
        let end = range.end.min(self.lines.len());
        let start = range.start.min(end);
        let inserted = lines.len();
        let removed: Vec<String> = self.lines.splice(start..end, lines).collect();
        let mut new_end = start + inserted;
        if self.lines.is_empty() {
            self.lines.push(String::new());
            new_end = 1;
        }
        if end == start && new_end == start {
            return;
        }
        self.note_change(start, end, new_end);
        if !(self.undo.is_empty() && self.redo.is_empty()) {
            let step = Snapshot {
                start,
                replaced: new_end - start,
                lines: removed,
                cursor: TextPos::default(),
                anchor: None,
            };
            for stack in [&mut self.undo, &mut self.redo] {
                if let Some(top) = stack.pop() {
                    stack.push(top.after(&step, &self.lines));
                }
            }
            self.trim_history();
        }
        self.cursor = self.clamp(self.cursor);
        self.anchor = self.anchor.map(|a| self.clamp(a));
        self.sticky_x = None;
        self.last_edit = None;
    }

    /// Replaces the lines with `lines` outside the history. The top undo and
    /// redo steps now start from the new text (as the whole stored
    /// text did before): undoing after this goes back to the
    /// same state as before the external replacement.
    fn swap_lines(&mut self, lines: Vec<String>) {
        let before = std::mem::replace(&mut self.lines, lines);
        self.note_change(0, before.len(), self.lines.len());
        if self.undo.is_empty() && self.redo.is_empty() {
            return;
        }
        let (start, old_end, new_end) = diff_region(&before, &self.lines);
        if old_end == start && new_end == start {
            return;
        }
        let step = Snapshot {
            start,
            replaced: new_end - start,
            lines: before
                .get(start..old_end)
                .map(<[String]>::to_vec)
                .unwrap_or_default(),
            cursor: TextPos::default(),
            anchor: None,
        };
        for stack in [&mut self.undo, &mut self.redo] {
            if let Some(top) = stack.pop() {
                stack.push(top.after(&step, &self.lines));
            }
        }
        self.trim_history();
    }

    /// Puts the cursor at `pos`; `extend` keeps (or creates) the anchor.
    pub fn set_cursor(&mut self, pos: TextPos, extend: bool) {
        let pos = self.clamp(pos);
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = pos;
        self.sticky_x = None;
        self.last_edit = None;
    }

    /// Explicit anchor (or none).
    pub fn set_anchor(&mut self, anchor: Option<TextPos>) {
        self.anchor = anchor.map(|a| self.clamp(a));
        self.last_edit = None;
    }

    /// L8: the lines replaced since the previous call (or since creation),
    /// as a single range; `None` if the text did not change. A mirror of the lines
    /// that was equal to them at the previous call becomes equal again
    /// by replacing only that range.
    pub fn take_line_change(&mut self) -> Option<LineChange> {
        self.changed.0.take()
    }

    /// Like [`Self::take_line_change`], for a second reader that
    /// takes at its own pace (a widget's change notification, while the
    /// layout mirror takes the first). Each reader sees every replacement.
    pub fn take_edit_change(&mut self) -> Option<LineChange> {
        self.edit_changed.0.take()
    }

    /// Records that the lines `start..old_end` became `start..new_end`.
    pub(crate) fn note_change(&mut self, start: usize, old_end: usize, new_end: usize) {
        let change = LineChange {
            start,
            old_end,
            new_end,
        };
        for slot in [&mut self.changed, &mut self.edit_changed] {
            slot.0 = Some(match slot.0 {
                Some(before) => before.then(change),
                None => change,
            });
        }
    }

    /// Records the replacement of all lines (there were `old_len`).
    pub(crate) fn note_whole_change(&mut self, old_len: usize) {
        self.note_change(0, old_len, self.lines.len());
    }

    /// Forgets the history.
    pub fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        self.top_group = None;
    }

    /// Overwrites with zeros every text the state holds (the lines,
    /// the composition and the history), in place, and leaves it empty, as a
    /// password field does when it is dropped. Buffers freed by earlier
    /// edits (a line that grew and moved) are out of its reach.
    pub fn zeroize(&mut self) {
        fn wipe(text: &mut String) {
            let mut bytes = std::mem::take(text).into_bytes();
            bytes.iter_mut().for_each(|byte| *byte = 0);
            // Keep the writes: the buffer is read once more before it is freed.
            std::hint::black_box(&bytes);
        }
        let history = self.undo.iter_mut().chain(self.redo.iter_mut());
        for line in self
            .lines
            .iter_mut()
            .chain(history.flat_map(|step| step.lines.iter_mut()))
            .chain(self.preedit.iter_mut())
        {
            wipe(line);
        }
        self.clear_history();
        self.lines = vec![String::new()];
        self.preedit = None;
        self.cursor = TextPos::default();
        self.anchor = None;
        self.sticky_x = None;
    }

    /// Opens undo group `id`. While it is open, every edit that
    /// follows another edit of the same group merges into that edit's undo
    /// step, so the whole group is undone at once (a dictation session of
    /// several phrases). An edit outside the group in between (the user
    /// typing, an undo) closes the step: the next grouped edit starts a new
    /// one. Opening another id ends the previous group.
    pub fn begin_undo_group(&mut self, id: u64) {
        self.group = Some(id);
    }

    /// Closes the open undo group; the next edit is a step of its own.
    pub fn end_undo_group(&mut self) {
        self.group = None;
        self.last_edit = None;
    }

    /// The open undo group ([`Self::begin_undo_group`]), if any.
    pub fn undo_group(&self) -> Option<u64> {
        self.group
    }

    /// The next edit starts a new undo step (paste, for example).
    pub fn clear_coalescing(&mut self) {
        self.last_edit = None;
    }

    /// Tells whether there is an edit to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Tells whether there is an edit to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undo steps kept.
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// UTF-8 bytes kept in the history (undo + redo). Each
    /// step keeps only the lines it replaced (counted joined by `\n`), not
    /// the whole text; the [`HISTORY_BYTES`] limit applies to that sum.
    pub fn history_bytes(&self) -> usize {
        self.undo
            .iter()
            .chain(&self.redo)
            .map(Snapshot::bytes)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    iron_thread_store::thread_store! {
        /// How many times the whole text was assembled (`text()`).
        pub(super) static TEXT_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    const M: FixedAdvance = FixedAdvance {
        advance: 10.0,
        wrap_columns: None,
    };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn an_undo_group_is_one_step_until_an_outside_edit() {
        let mut s = TextEditState::from_text("Nota");
        s.set_cursor(s.end(), false);
        s.begin_undo_group(7);
        assert_eq!(s.undo_group(), Some(7));
        s.apply_at(EditCommand::Insert(" um".into()), &M, ms(0));
        s.apply_at(EditCommand::Insert(" dois".into()), &M, ms(5000));
        assert_eq!(s.undo_len(), 1, "far apart, still one step");
        // The user types: a step of its own, and the group's step is closed.
        s.end_undo_group();
        s.apply_at(EditCommand::Insert("!".into()), &M, ms(6000));
        s.begin_undo_group(7);
        s.apply_at(EditCommand::Insert(" tres".into()), &M, ms(7000));
        assert_eq!(s.undo_len(), 3);
        s.end_undo_group();
        s.apply_at(EditCommand::Undo, &M, ms(8000));
        s.apply_at(EditCommand::Undo, &M, ms(8100));
        assert_eq!(s.text(), "Nota um dois");
        s.apply_at(EditCommand::Undo, &M, ms(8200));
        assert_eq!(s.text(), "Nota");
    }

    #[test]
    fn zeroize_leaves_no_text_and_no_history() {
        let mut s = TextEditState::from_text("segredo");
        s.set_cursor(s.end(), false);
        s.apply_at(EditCommand::Insert("123".into()), &M, ms(0));
        s.set_preedit(Some("にほん"));
        assert!(s.undo_len() > 0);
        s.zeroize();
        assert_eq!(s.text(), "");
        assert_eq!(s.line_count(), 1);
        assert_eq!(s.undo_len(), 0);
        assert_eq!(s.history_bytes(), 0);
        assert_eq!(s.preedit(), None);
        assert_eq!(s.cursor(), TextPos::default());
    }

    #[test]
    fn the_input_group_groups_whatever_editor_gets_the_text() {
        let mut s = TextEditState::new();
        let before = set_input_undo_group(Some(3));
        s.apply_at(EditCommand::Insert("a b".into()), &M, ms(0));
        s.apply_at(EditCommand::Insert(" c d".into()), &M, ms(9000));
        set_input_undo_group(before);
        assert_eq!(input_undo_group(), None);
        assert_eq!(s.undo_len(), 1);
        // Another group starts a new step.
        set_input_undo_group(Some(4));
        s.apply_at(EditCommand::Insert(" e".into()), &M, ms(9100));
        set_input_undo_group(None);
        assert_eq!(s.undo_len(), 2);
        s.apply_at(EditCommand::Undo, &M, ms(9200));
        assert_eq!(s.text(), "a b c d");
    }

    fn type_str(s: &mut TextEditState, text: &str, start: u64) {
        for (i, c) in text.chars().enumerate() {
            s.apply_at(
                EditCommand::Insert(c.to_string()),
                &M,
                ms(start + i as u64 * 10),
            );
        }
    }

    #[test]
    fn insert_newline_and_flat_positions() {
        let mut s = TextEditState::new();
        type_str(&mut s, "ab", 0);
        assert_eq!(
            s.apply_at(EditCommand::InsertNewline, &M, ms(30)),
            EditOutcome::Edited
        );
        type_str(&mut s, "c", 40);
        assert_eq!(s.text(), "ab\nc");
        assert_eq!(s.cursor(), TextPos::new(1, 1));
        assert_eq!(s.cursor_flat(), 4);
        assert_eq!(s.pos_of(2), TextPos::new(0, 2));
        assert_eq!(s.pos_of(3), TextPos::new(1, 0));
        assert_eq!(s.len_graphemes(), 4);
    }

    #[test]
    fn graphemes_are_atomic() {
        let mut s = TextEditState::from_text("e\u{301}🇧🇷x");
        s.set_cursor(s.end(), false);
        s.apply_at(EditCommand::Backspace, &M, ms(0));
        assert_eq!(s.text(), "e\u{301}🇧🇷");
        s.apply_at(EditCommand::Backspace, &M, ms(1000));
        assert_eq!(s.text(), "e\u{301}");
        // Combining mark merges with the previous grapheme.
        let mut s = TextEditState::from_text("e");
        s.set_cursor(s.end(), false);
        s.apply_at(EditCommand::Insert("\u{301}".into()), &M, ms(0));
        assert_eq!(s.cursor(), TextPos::new(0, 1));
    }

    #[test]
    fn typing_coalesces_within_500ms_and_breaks_after() {
        let mut s = TextEditState::new();
        type_str(&mut s, "abc", 0);
        assert_eq!(s.undo_len(), 1, "one group");
        type_str(&mut s, "d", 1000);
        assert_eq!(s.undo_len(), 2, "pause breaks the group");
        s.apply_at(EditCommand::Undo, &M, ms(1100));
        assert_eq!(s.text(), "abc");
        s.apply_at(EditCommand::Undo, &M, ms(1200));
        assert_eq!(s.text(), "");
        assert_eq!(
            s.apply_at(EditCommand::Undo, &M, ms(1300)),
            EditOutcome::Ignored
        );
        s.apply_at(EditCommand::Redo, &M, ms(1400));
        assert_eq!(s.text(), "abc");
        s.apply_at(EditCommand::Redo, &M, ms(1500));
        assert_eq!(s.text(), "abcd");
        assert_eq!(
            s.apply_at(EditCommand::Redo, &M, ms(1600)),
            EditOutcome::Ignored
        );
    }

    #[test]
    fn spaces_moves_and_new_edits_break_groups_and_clear_redo() {
        let mut s = TextEditState::new();
        type_str(&mut s, "ab", 0);
        s.apply_at(EditCommand::Insert(" ".into()), &M, ms(30));
        type_str(&mut s, "c", 40);
        assert_eq!(s.undo_len(), 3);
        s.apply_at(
            EditCommand::Move {
                motion: Motion::Left,
                extend: false,
            },
            &M,
            ms(50),
        );
        type_str(&mut s, "x", 60);
        assert_eq!(s.text(), "ab xc");
        assert_eq!(s.undo_len(), 4);
        s.apply_at(EditCommand::Undo, &M, ms(70));
        assert!(s.can_redo());
        type_str(&mut s, "y", 80);
        assert!(!s.can_redo(), "a new edit clears redo");
    }

    #[test]
    fn backspace_runs_coalesce_separately_from_typing() {
        let mut s = TextEditState::new();
        type_str(&mut s, "abcd", 0);
        s.apply_at(EditCommand::Backspace, &M, ms(100));
        s.apply_at(EditCommand::Backspace, &M, ms(110));
        assert_eq!(s.text(), "ab");
        assert_eq!(s.undo_len(), 2);
        s.apply_at(EditCommand::Undo, &M, ms(120));
        assert_eq!(s.text(), "abcd");
    }

    #[test]
    fn history_is_bounded_by_count_and_bytes() {
        let mut s = TextEditState::new();
        for i in 0..100u64 {
            s.apply_at(EditCommand::Insert("a b".into()), &M, ms(i * 1000));
        }
        assert_eq!(s.undo_len(), HISTORY_LIMIT);
        let mut s = TextEditState::new();
        let big = "x".repeat(100 * 1024);
        for i in 0..8u64 {
            s.apply_at(EditCommand::Insert(big.clone()), &M, ms(i * 1000));
        }
        assert!(s.history_bytes() <= HISTORY_BYTES);
        assert!(s.can_undo());
        // A text larger than the budget starts a new history.
        let mut s = TextEditState::from_text(&"y".repeat(HISTORY_BYTES + 1));
        s.apply_at(EditCommand::SelectAll, &M, ms(0));
        s.apply_at(EditCommand::Insert("z".into()), &M, ms(10));
        assert!(!s.can_undo());
    }

    #[test]
    fn word_motions_by_grapheme_class() {
        let mut s = TextEditState::from_text("foo.bar  baz");
        let right = EditCommand::Move {
            motion: Motion::WordRight,
            extend: false,
        };
        s.apply_at(right.clone(), &M, ms(0));
        assert_eq!(s.cursor().col, 3);
        s.apply_at(right.clone(), &M, ms(0));
        assert_eq!(s.cursor().col, 4);
        s.apply_at(right.clone(), &M, ms(0));
        assert_eq!(s.cursor().col, 7);
        s.apply_at(right, &M, ms(0));
        assert_eq!(s.cursor().col, 12);
        let left = EditCommand::Move {
            motion: Motion::WordLeft,
            extend: true,
        };
        s.apply_at(left, &M, ms(0));
        assert_eq!(s.cursor().col, 9);
        assert_eq!(s.selected_text().as_deref(), Some("baz"));
        s.apply_at(EditCommand::DeleteWordBack, &M, ms(0));
        assert_eq!(s.text(), "foo.bar  ");
        s.apply_at(EditCommand::DeleteWordBack, &M, ms(1000));
        assert_eq!(s.text(), "foo.");
    }

    #[test]
    fn vertical_motion_keeps_sticky_x() {
        let mut s = TextEditState::from_text("abcdef\nab\nabcdef");
        s.set_cursor(TextPos::new(0, 5), false);
        let down = EditCommand::Move {
            motion: Motion::Down,
            extend: false,
        };
        s.apply_at(down.clone(), &M, ms(0));
        assert_eq!(s.cursor(), TextPos::new(1, 2));
        s.apply_at(down, &M, ms(0));
        assert_eq!(s.cursor(), TextPos::new(2, 5), "sticky x restored");
        s.apply_at(
            EditCommand::Move {
                motion: Motion::PageUp(10),
                extend: true,
            },
            &M,
            ms(0),
        );
        assert_eq!(s.cursor(), TextPos::new(0, 5));
        assert_eq!(s.anchor(), Some(TextPos::new(2, 5)));
    }

    #[test]
    fn soft_wrap_moves_by_visual_rows() {
        let wrap = FixedAdvance::wrapping(10.0, 4);
        let mut s = TextEditState::from_text("abcdefghij\nxy");
        s.set_cursor(TextPos::new(0, 1), false);
        let down = EditCommand::Move {
            motion: Motion::Down,
            extend: false,
        };
        s.apply_at(down.clone(), &wrap, ms(0));
        assert_eq!(s.cursor(), TextPos::new(0, 5), "second visual row");
        s.apply_at(down.clone(), &wrap, ms(0));
        assert_eq!(s.cursor(), TextPos::new(0, 9), "third visual row");
        s.apply_at(down, &wrap, ms(0));
        assert_eq!(s.cursor(), TextPos::new(1, 1));
        assert_eq!(s.visual_rows(0, &wrap), 3);
        s.set_cursor(TextPos::new(0, 5), false);
        s.apply_at(
            EditCommand::Move {
                motion: Motion::LineStart,
                extend: false,
            },
            &wrap,
            ms(0),
        );
        assert_eq!(s.cursor(), TextPos::new(0, 4));
        let (pos, _) = s.hit_test(0, 2, 15.0, &wrap);
        assert_eq!(pos, TextPos::new(0, 10));
    }

    #[test]
    fn left_right_cross_lines_and_collapse_selection() {
        let mut s = TextEditState::from_text("ab\ncd");
        s.set_cursor(TextPos::new(1, 0), false);
        let left = EditCommand::Move {
            motion: Motion::Left,
            extend: false,
        };
        s.apply_at(left.clone(), &M, ms(0));
        assert_eq!(s.cursor(), TextPos::new(0, 2));
        s.apply_at(EditCommand::SelectAll, &M, ms(0));
        s.apply_at(left, &M, ms(0));
        assert_eq!(s.cursor(), TextPos::default());
        assert!(!s.has_selection());
    }

    #[test]
    fn single_line_strips_breaks_and_enter_submits() {
        let mut s = TextEditState::new().with_single_line(true);
        s.apply_at(EditCommand::Insert("a\r\nb\n".into()), &M, ms(0));
        assert_eq!(s.text(), "ab");
        assert_eq!(
            s.apply_at(EditCommand::InsertNewline, &M, ms(0)),
            EditOutcome::Ignored
        );
    }

    #[test]
    fn readonly_ignores_edits_but_moves() {
        let mut s = TextEditState::from_text("abc");
        s.set_readonly(true);
        assert_eq!(
            s.apply_at(EditCommand::Backspace, &M, ms(0)),
            EditOutcome::Ignored
        );
        assert_eq!(
            s.apply_at(
                EditCommand::Move {
                    motion: Motion::DocEnd,
                    extend: false
                },
                &M,
                ms(0)
            ),
            EditOutcome::Moved
        );
    }

    #[test]
    fn filters_reject_or_reformat() {
        let mut s = TextEditState::new();
        s.set_filter(Some(InputFilter::chars(|c| c.is_ascii_digit())));
        assert_eq!(
            s.apply_at(EditCommand::Insert("a".into()), &M, ms(0)),
            EditOutcome::Rejected
        );
        assert_eq!(s.text(), "");
        assert!(!s.can_undo(), "a rejected edit leaves no history");
        type_str(&mut s, "12", 10);
        assert_eq!(s.text(), "12");

        let mut s = TextEditState::new().with_single_line(true);
        let mask = crate::locale::Mask::new("(99) 9999-9999");
        assert!(mask.is_ok());
        if let Ok(mask) = mask {
            s.set_filter(Some(InputFilter::mask(mask)));
        }
        s.apply_at(EditCommand::Insert("11a2345678x9".into()), &M, ms(0));
        assert_eq!(s.text(), "(11) 2345-6789");
        assert_eq!(s.cursor_flat(), 14);

        let mut s = TextEditState::new();
        s.set_filter(Some(InputFilter::number(
            crate::locale::NumberFormat::for_locale(crate::locale::Locale::PtBr),
        )));
        type_str(&mut s, "1.234,5", 0);
        assert_eq!(s.text(), "1.234,5");
        assert_eq!(
            s.apply_at(EditCommand::Insert("x".into()), &M, ms(2000)),
            EditOutcome::Rejected
        );
    }

    #[test]
    fn key_command_maps_the_default_bindings() {
        let k = |code: u32, ctrl: bool, shift: bool| {
            DomEvent::new(DomEventKind::KeyDown {
                key_code: code,
                ctrl,
                shift,
                alt: false,
            })
        };
        assert_eq!(
            key_command(&k(90, true, false), false, 1),
            Some(EditCommand::Undo)
        );
        assert_eq!(
            key_command(&k(90, true, true), false, 1),
            Some(EditCommand::Redo)
        );
        assert_eq!(
            key_command(&k(89, true, false), false, 1),
            Some(EditCommand::Redo)
        );
        assert_eq!(
            key_command(&k(13, false, false), false, 1),
            Some(EditCommand::Submit)
        );
        assert_eq!(
            key_command(&k(13, false, false), true, 1),
            Some(EditCommand::InsertNewline)
        );
        assert_eq!(key_command(&k(38, false, false), false, 1), None);
        assert_eq!(
            key_command(&k(37, true, true), false, 1),
            Some(EditCommand::Move {
                motion: Motion::WordLeft,
                extend: true
            })
        );
        assert_eq!(key_command(&k(83, false, false), false, 1), None);
        assert_eq!(
            key_command(&k(34, false, false), true, 7),
            Some(EditCommand::Move {
                motion: Motion::PageDown(7),
                extend: false
            })
        );
    }

    #[test]
    fn set_text_and_selection_through_commands() {
        let mut s = TextEditState::from_text("abc");
        assert_eq!(
            s.apply_at(
                EditCommand::SetSelection {
                    anchor: 1,
                    focus: 9
                },
                &M,
                ms(0)
            ),
            EditOutcome::Ignored
        );
        s.apply_at(
            EditCommand::SetSelection {
                anchor: 1,
                focus: 3,
            },
            &M,
            ms(0),
        );
        assert_eq!(s.selected_text().as_deref(), Some("bc"));
        s.apply_at(EditCommand::SetText("x\ny".into()), &M, ms(0));
        assert_eq!(s.text(), "x\ny");
        assert_eq!(s.cursor(), TextPos::new(1, 1));
        s.apply_at(EditCommand::Undo, &M, ms(10));
        assert_eq!(s.text(), "abc");
        assert_eq!(
            s.selected_text().as_deref(),
            Some("bc"),
            "selection restored"
        );
    }

    #[test]
    fn caret_blink_without_host_never_arms() {
        let mut blink = CaretBlink::new();
        blink.restart(None);
        assert!(!blink.armed());
        assert!(blink.visible());
        assert!(!blink.tick(None));
    }

    /// Pseudo-random sequence of editing commands (deterministic).
    fn random_commands(seed: u64, n: usize) -> Vec<EditCommand> {
        let mut x = seed;
        let mut next = move || {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (x >> 33) as usize
        };
        let mv = |motion| EditCommand::Move {
            motion,
            extend: false,
        };
        (0..n)
            .map(|_| match next() % 16 {
                0..=3 => EditCommand::Insert(char::from(b'a' + (next() % 26) as u8).to_string()),
                4 => EditCommand::Insert(" ".into()),
                5 => EditCommand::InsertNewline,
                6 => EditCommand::Insert("p\nq\nr".into()),
                7 => EditCommand::Backspace,
                8 => EditCommand::Delete,
                9 => mv(Motion::Up),
                10 => mv(Motion::Down),
                11 => EditCommand::Move {
                    motion: Motion::Left,
                    extend: next().is_multiple_of(2),
                },
                12 => EditCommand::Undo,
                13 => EditCommand::Redo,
                14 => EditCommand::DeleteWordBack,
                _ => mv(Motion::LineEnd),
            })
            .collect()
    }

    /// A mirror of the lines that replaces only the range of
    /// `take_line_change` always stays equal to the core, also when several
    /// edits accumulate between two reads.
    #[test]
    fn line_changes_keep_a_mirror_equal() {
        for seed in 1..=20u64 {
            let mut s = TextEditState::from_text("um\ndois\ntrês\nquatro\ncinco");
            let mut mirror = s.lines().to_vec();
            s.take_line_change();
            for (i, command) in random_commands(seed, 300).into_iter().enumerate() {
                s.apply_at(command, &M, ms(i as u64 * 120));
                // Sometimes two or three edits before reading the range.
                if (i as u64 + seed).is_multiple_of(3) {
                    continue;
                }
                if let Some(ch) = s.take_line_change() {
                    let new = s.lines()[ch.start..ch.new_end].to_vec();
                    mirror.splice(ch.start..ch.old_end, new);
                }
                assert_eq!(mirror, s.lines(), "seed {seed}, step {i}");
            }
        }
        let mut s = TextEditState::from_text("x");
        s.take_line_change();
        s.set_cursor(TextPos::new(0, 1), false);
        assert_eq!(s.take_line_change(), None, "moving does not change lines");
    }

    /// The undo step keeps the lines the edit replaced, not
    /// the whole text: the history of the same typing has the same
    /// size in a document of 10 and of 5,000 lines, and typing, undoing and
    /// redoing never assemble the whole text.
    #[test]
    fn undo_steps_do_not_grow_with_the_document() {
        let doc = |n: usize| {
            (0..n)
                .map(|i| format!("linha {i} do documento"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let measure = |n: usize| {
            let mut s = TextEditState::from_text(&doc(n));
            s.set_cursor(TextPos::new(5, 7), false);
            TEXT_BUILDS.with(|b| b.set(0));
            type_str(&mut s, "abcdefghij", 0);
            s.apply_at(EditCommand::InsertNewline, &M, ms(200));
            type_str(&mut s, "xyz", 300);
            s.apply_at(EditCommand::Backspace, &M, ms(2000));
            let typed = s.history_bytes();
            s.apply_at(EditCommand::Undo, &M, ms(2100));
            s.apply_at(EditCommand::Undo, &M, ms(2200));
            s.apply_at(EditCommand::Redo, &M, ms(2300));
            let builds = TEXT_BUILDS.with(std::cell::Cell::get);
            (typed, s.history_bytes(), s.undo_len(), builds)
        };
        let (small, big) = (measure(10), measure(5_000));
        assert_eq!(small, big, "the document size does not matter");
        assert_eq!(big.3, 0, "no whole text assembled");
        assert!(big.0 < 100, "only the edited line: {} bytes", big.0);
    }

    type Full = (Vec<String>, TextPos, Option<TextPos>);

    fn full(s: &TextEditState) -> Full {
        (s.lines().to_vec(), s.cursor(), s.anchor())
    }

    /// Undo and redo through line steps give exactly the
    /// states that the stored whole text gave (reference model with
    /// whole copies), with grouped typing, pauses, redo after
    /// undo and external replacements (`replace_lines`/`replace_text`) in between.
    #[test]
    fn line_steps_undo_like_whole_text_snapshots() {
        for seed in 1..=60u64 {
            let mut s = TextEditState::from_text("um\ndois\ntrês\nquatro\ncinco");
            let (mut undo, mut redo): (Vec<Full>, Vec<Full>) = (Vec::new(), Vec::new());
            let mut now = 0u64;
            for (i, command) in random_commands(seed, 60).into_iter().enumerate() {
                let k = i as u64 * 31 + seed;
                now += if k.is_multiple_of(4) { 800 } else { 60 };
                if k.is_multiple_of(13) {
                    // External replacement: the stored history does not change.
                    let mut lines = s.lines().to_vec();
                    let at = (k as usize) % lines.len();
                    lines.insert(at, format!("external {i}"));
                    if k.is_multiple_of(2) {
                        s.replace_lines(lines);
                    } else {
                        s.replace_text(&lines.join("\n"));
                    }
                }
                let before = full(&s);
                let pushed = s.undo_len();
                let outcome = s.apply_at(command.clone(), &M, ms(now));
                match command {
                    EditCommand::Undo | EditCommand::Redo => {
                        let (from, to) = if command == EditCommand::Undo {
                            (&mut undo, &mut redo)
                        } else {
                            (&mut redo, &mut undo)
                        };
                        match from.pop() {
                            Some(state) => {
                                assert_eq!(outcome, EditOutcome::Edited);
                                to.push(before);
                                assert_eq!(full(&s), state, "seed {seed}, step {i}");
                            }
                            None => assert_eq!(outcome, EditOutcome::Ignored),
                        }
                    }
                    _ if outcome == EditOutcome::Edited => {
                        if s.undo_len() > pushed {
                            undo.push(before);
                        }
                        redo.clear();
                    }
                    _ => {}
                }
                assert_eq!(s.undo_len(), undo.len(), "seed {seed}, step {i}");
                assert_eq!(s.can_redo(), !redo.is_empty());
            }
            // Undoing everything goes back, step by step, through the model states.
            while let Some(state) = undo.pop() {
                s.apply_at(EditCommand::Undo, &M, ms(now + 1));
                assert_eq!(full(&s), state, "seed {seed}, when undoing everything");
            }
            assert!(!s.can_undo());
        }
    }
}
