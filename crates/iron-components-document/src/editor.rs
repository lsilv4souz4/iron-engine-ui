//! # Material Design 3 Source Code Editor (Md3CodeEditor)
//!
//! Complete monospaced text editing widget in the style of an IDE:
//! - Line-number gutter with dynamic width and a vertical separator.
//! - Translucent highlight of the active line while focused.
//! - Interactive cursor with UTF-8 text insertion, line break (Enter) and deletion (Backspace).
//! - Vertical scrolling with the mouse wheel (MouseWheel).
//! - Basic syntax highlighting (Rust keywords, strings and comments).
//! - Editing through the [`TextEditState`] core (undo/redo with
//!   coalescing, word movement, preferred x), selection by pointer drag
//!   and a blinking caret driven by a conductor timer.

use iron_engine_core::core::accessibility::AccessibleTextLayout;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::edit::{
    grapheme_class, key_commands, CaretBlink, EditCommand, EditOutcome, GraphemeClass, ShapedLines,
    TextEditState, TextPos,
};
use iron_engine_core::text::layout::CaretAffinity;

use crate::text_area::{VisualRow, WrapCache};

/// Largest paste accepted by the text editors, in bytes (the same budget as
/// the undo history, so one paste can never wipe the history).
pub const MAX_PASTE_BYTES: usize = 1024 * 1024;

/// The one line-break rule: CRLF and a lone CR each become one `\n`.
pub(crate) fn normalize_breaks(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\r') {
        std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// Cleans text that comes from outside (clipboard): `None` when it is over
/// [`MAX_PASTE_BYTES`]; otherwise control characters and bidirectional
/// direction marks are dropped (tab and line breaks stay) and breaks are
/// normalized.
pub(crate) fn sanitize_paste(text: &str) -> Option<String> {
    if text.len() > MAX_PASTE_BYTES {
        return None;
    }
    let clean: String = text
        .chars()
        .filter(|&c| {
            if matches!(c, '\t' | '\n' | '\r') {
                return true;
            }
            !c.is_control()
                && !matches!(
                    c,
                    '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
                )
        })
        .collect();
    Some(normalize_breaks(&clean).into_owned())
}

/// Splits text into lines under the single break rule (never empty).
fn split_lines(text: &str) -> Vec<String> {
    normalize_breaks(text)
        .split('\n')
        .map(str::to_owned)
        .collect()
}

type HostWake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Host wake of the editor (never part of equality).
#[derive(Clone, Default)]
struct EditorWake(Option<HostWake>);

impl std::fmt::Debug for EditorWake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "EditorWake(Some)"
        } else {
            "EditorWake(None)"
        })
    }
}

impl PartialEq for EditorWake {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The editor's query memory (never part of equality).
///
/// `starts[i]` is the flat index (in graphemes, `\n` counts as 1) of the start
/// of line `i` of the editing core, with one extra entry at the end (the total
/// plus one). Computed on demand and emptied on every change to the core's
/// lines; empty = invalid.
#[derive(Clone, Default)]
struct EditorMemo {
    starts: std::cell::RefCell<Vec<usize>>,
    /// Lines visible in the last frame or event (scrolling for `undo`/`redo`).
    visible_lines: std::cell::Cell<usize>,
    /// Test: lines whose graphemes were counted for index queries.
    #[cfg(test)]
    counted_lines: std::cell::Cell<usize>,
    /// Test: lines copied from the core into the `lines` field.
    #[cfg(test)]
    copied_lines: std::cell::Cell<usize>,
    /// Changes on every text change seen by the editor (see
    /// [`Md3CodeEditor::revision`]).
    revision: std::cell::Cell<u64>,
    /// Test: calls to `text()`.
    #[cfg(test)]
    text_builds: std::cell::Cell<usize>,
    /// Width of the code column in the last frame or event, in dp (the
    /// soft-wrap width).
    wrap_width: std::cell::Cell<f32>,
    /// Visual rows of the soft wrap: the text area's cache, which re-wraps
    /// only the lines an edit replaced.
    rows: std::cell::RefCell<WrapCache>,
}

/// A callback that receives the editor's text.
type ChangeCallback = std::rc::Rc<dyn Fn(&str)>;

/// The editor's callbacks (never part of equality).
#[derive(Clone, Default)]
struct EditorHooks {
    on_change: Option<ChangeCallback>,
}

impl std::fmt::Debug for EditorHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorHooks")
            .field("on_change", &self.on_change.is_some())
            .finish()
    }
}

impl PartialEq for EditorHooks {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Default tab width of the code editor, in spaces.
pub const DEFAULT_TAB_SIZE: u8 = 4;
/// Widest tab the code editor accepts, in spaces.
pub const MAX_TAB_SIZE: u8 = 16;

impl std::fmt::Debug for EditorMemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EditorMemo")
    }
}

impl PartialEq for EditorMemo {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl EditorMemo {
    /// Flat starts of `lines` (one extra entry at the end).
    fn starts_of(&self, lines: &[String]) -> Vec<usize> {
        #[cfg(test)]
        self.counted_lines
            .set(self.counted_lines.get() + lines.len());
        let mut starts = Vec::with_capacity(lines.len() + 1);
        let mut at = 0;
        starts.push(at);
        for line in lines {
            at += iron_engine_core::text::grapheme_count(line) + 1;
            starts.push(at);
        }
        starts
    }

    fn invalidate(&self) {
        self.starts.borrow_mut().clear();
    }

    /// Adjusts the cache after lines `start..old_end` became `new`
    /// (`total` lines at the end): counts only the graphemes of the new lines and
    /// shifts the following starts, instead of recounting the document on every
    /// keystroke. An empty or inconsistent cache becomes empty (recounted on demand).
    fn patch_starts(&self, start: usize, old_end: usize, new: &[String], total: usize) {
        let mut starts = self.starts.borrow_mut();
        if starts.is_empty() {
            return;
        }
        let (Some(&base), Some(&old_tail)) = (starts.get(start), starts.get(old_end)) else {
            starts.clear();
            return;
        };
        if old_end < start {
            starts.clear();
            return;
        }
        #[cfg(test)]
        self.counted_lines.set(self.counted_lines.get() + new.len());
        let mut at = base;
        let fresh: Vec<usize> = new
            .iter()
            .map(|line| {
                let here = at;
                at += iron_engine_core::text::grapheme_count(line) + 1;
                here
            })
            .collect();
        let tail_from = start + fresh.len();
        starts.splice(start..old_end, fresh);
        if at != old_tail {
            for s in starts.iter_mut().skip(tail_from) {
                *s = s.saturating_sub(old_tail) + at;
            }
        }
        if starts.len() != total + 1 {
            starts.clear();
        }
    }
}

/// Monospaced source code editor with line numbers and an interactive cursor.
///
/// The public fields (`cursor_line`, `cursor_col`, `selection_anchor`,
/// `cursor_affinity`, `preedit_text`) mirror the editing core and may be
/// changed directly.
///
/// The text itself is read with [`Self::lines`] / [`Self::text`] and changed
/// only through the editor's methods ([`Self::set_text`],
/// [`Self::set_lines`], [`Self::set_line`], [`Self::insert_lines`],
/// [`Self::remove_lines`], [`Self::replace_lines`], [`Self::insert_text`]...),
/// which report exactly which lines changed: a keystroke never compares or
/// rehashes the whole document.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3CodeEditor {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    text_runs: std::cell::RefCell<Vec<WidgetId>>,
    text_fragment_ids: std::cell::RefCell<Vec<WidgetId>>,
    /// Selection anchor, if there is a selection.
    pub selection_anchor: Option<usize>,
    /// Widget identifier.
    pub id: WidgetId,
    /// Text lines of the editor (private mirror of the core; see
    /// [`Self::lines`]).
    lines: Vec<String>,
    /// Cursor line (0-based).
    pub cursor_line: usize,
    /// Cursor column (0-based).
    pub cursor_col: usize,
    /// Cursor affinity at a line wrap.
    pub cursor_affinity: iron_engine_core::text::layout::CaretAffinity,
    /// Whether the editor has focus.
    pub is_focused: bool,
    /// What the app set over the derived text-input traits.
    input_traits: iron_controls::widget_kit::text_input::TextInputOverrides,
    /// First visible row (vertical scrolling): a line, or a visual row of
    /// the soft wrap with [`Self::with_word_wrap`].
    pub scroll_line_offset: usize,
    /// Set when the last paste was refused as too large.
    paste_refused: bool,
    /// Height of each line, in dp.
    pub line_height_dp: f32,
    /// Width of each character, in dp.
    pub char_width_dp: f32,
    /// Font size, in pt.
    pub font_size_pt: u32,
    /// Whether the editor is read-only.
    pub is_readonly: bool,
    /// Title shown above the editor.
    pub title: String,
    /// Text being composed (IME), not yet committed.
    pub preedit_text: Option<String>,
    /// Preferred logical height; defaults to a usable viewport inside scrolling forms.
    pub height: CssValue,
    /// Editing core, mirrored by the public fields.
    edit: TextEditState,
    /// Not laid out yet: a rebuild may hand it the focus of the instance it replaces.
    fresh: bool,
    /// A pointer drag is extending the selection.
    dragging: bool,
    /// The click that ends a drag must not collapse its selection.
    suppress_click: bool,
    blink: CaretBlink,
    wake: EditorWake,
    /// Marks for the tick scheduler (see `tick_idle`);
    /// also the retained layout (see `layout_clean`).
    marks: Retained,
    /// The pointer is over the editor; only the style of the hovered state
    /// reads it.
    hovered: bool,
    /// State style of the container set on this editor.
    style: iron_controls::widget_kit::style::StyleOverride,
    /// Style of the current interaction state of the container, and the
    /// change between states.
    fade: iron_controls::widget_kit::state_fade::StateFade,
    /// The `height` the last layout used.
    laid_height: Option<CssValue>,
    strings: &'static UiStrings,
    /// Highlight language; `None` keeps the legacy per-line-prefix highlighting.
    language: Option<iron_text::syntax::Language>,
    syntax: SyntaxSlot,
    /// Line-number gutter shown (default `true`).
    line_numbers: bool,
    /// Flat start of each line, for `cursor_index`/`selected_range`.
    memo: EditorMemo,
    /// Sideways scroll of the code column, in dp; kept so the caret
    /// stays in view (see `reveal_caret_x`).
    scroll_x: f32,
    /// Callbacks ([`Self::with_on_change`]).
    hooks: EditorHooks,
    /// Soft wrap of long lines ([`Self::with_word_wrap`]).
    word_wrap: bool,
    /// Tab width and indent width, in spaces ([`Self::with_tab_size`]).
    tab_size: u8,
}

/// The word a double click selects, by the editing core's word motions and
/// grapheme classes: the word under `pos`, or the one that ends just before
/// it. `None` on spaces and punctuation, as the document does.
pub(crate) fn word_selection(edit: &TextEditState, pos: TextPos) -> Option<(TextPos, TextPos)> {
    let clusters = iron_engine_core::text::grapheme_clusters(edit.line(pos.line));
    let is_word = |col: usize| {
        clusters
            .get(col)
            .is_some_and(|g| grapheme_class(g) == GraphemeClass::Word)
    };
    let col = if is_word(pos.col) {
        pos.col
    } else if pos.col > 0 && is_word(pos.col - 1) {
        pos.col - 1
    } else {
        return None;
    };
    let end = edit.word_right(TextPos::new(pos.line, col));
    Some((edit.word_left(end), end))
}

/// Token cache of the editor (painting is `&self`; never part of equality).
#[derive(Clone, Default)]
struct SyntaxSlot(
    std::cell::RefCell<iron_text::syntax::SyntaxCache>,
    /// Lines replaced since the last frame (merged into a single span), so
    /// the cache only synchronizes that stretch.
    std::cell::Cell<Option<iron_engine_core::text::edit::LineChange>>,
);

impl SyntaxSlot {
    /// Records the replacement `change` (after the ones already pending).
    fn note(&self, change: iron_engine_core::text::edit::LineChange) {
        self.1.set(Some(
            self.1.get().map_or(change, |before| before.then(change)),
        ));
    }

    /// Cache aligned with `lines` and tokens consistent up to `upto`: only the
    /// recorded stretch is synchronized; a cache of another size (empty, language
    /// changed) goes through the full synchronization.
    fn highlight(&self, lines: &[String], upto: usize, hl: &dyn iron_text::syntax::Highlighter) {
        let mut cache = self.0.borrow_mut();
        match self.1.take() {
            Some(c) if cache.len() + c.new_end == lines.len() + c.old_end => {
                cache.apply_change(lines, c.start, c.old_end, c.new_end);
            }
            Some(_) => cache.sync(lines),
            None if cache.len() != lines.len() => cache.sync(lines),
            None => {}
        }
        cache.ensure(lines, upto, hl);
    }
}

impl std::fmt::Debug for SyntaxSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyntaxSlot")
    }
}

impl PartialEq for SyntaxSlot {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Default for Md3CodeEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl Md3CodeEditor {
    /// Creates an empty editor.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new() -> Self {
        Self::from_text("")
    }

    with_id_builder!();
    iron_controls::text_input_builders!(field input_traits);

    /// Per-instance style of the container.
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        &self.style
    }

    /// Per-instance style of the container: what `style` sets at rest (fill,
    /// border, corners, elevation) replaces the editor's own, and its state
    /// patches (hovered, focused) go over the theme's `CodeEditor` ones, for
    /// this editor only.
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.style = style;
        self
    }

    /// Changes the per-instance style of the container and repaints,
    /// only if it changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        if self.style != style {
            self.style = style;
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// The interaction state the style of the container follows.
    fn interaction_state(&self) -> md3_design::app_style::InteractionState {
        md3_design::app_style::InteractionState::REST
            .hovered(self.hovered)
            .focused(self.is_focused)
    }

    fn resolved_font_size(&self) -> u32 {
        self.metrics.font_size(self.font_size_pt)
    }
    fn resolved_line_height(&self) -> f32 {
        self.metrics
            .text_height(self.line_height_dp)
            .max(self.resolved_font_size() as f32)
    }
    /// The measure of the editing core: wrapped at the code column with
    /// [`Self::with_word_wrap`], so Up and Down move by visual rows.
    fn shaped(&self) -> ShapedLines {
        let width = self.memo.wrap_width.get();
        if self.word_wrap && width > 0.0 {
            ShapedLines::wrapped(self.resolved_font_size(), width)
        } else {
            ShapedLines::new(self.resolved_font_size())
        }
    }

    /// Brings the editing core up to date with the public mirror fields.
    ///
    /// Decision 5: the text (`lines`, private) only changes through the editor's
    /// methods, which go through the core; the document is not compared here.
    fn load_edit(&mut self) {
        self.clamp_cursor();
        let cursor = TextPos::new(self.cursor_line, self.cursor_col);
        if self.edit.cursor() != cursor {
            self.edit.set_cursor(cursor, false);
        }
        let anchor = self.selection_anchor.map(|a| self.edit.pos_of(a));
        if self.edit.anchor() != anchor {
            self.edit.set_anchor(anchor);
        }
        self.edit.affinity = self.cursor_affinity;
        self.edit.set_preedit(self.preedit_text.as_deref());
        self.edit.set_readonly(self.is_readonly);
    }

    /// Copies the editing core back to the public mirror fields.
    ///
    /// Only the lines the core replaced since `load_edit` (which left the
    /// mirror equal to it) are copied; with no replacement, nothing is compared or
    /// copied.
    fn store_edit(&mut self) {
        if let Some(change) = self.edit.take_line_change() {
            self.syntax.note(change);
            let core = self.edit.lines();
            let patched = match (
                core.get(change.start..change.new_end),
                self.lines.get(change.start..change.old_end),
            ) {
                (Some(new), Some(_)) => {
                    #[cfg(test)]
                    self.memo
                        .copied_lines
                        .set(self.memo.copied_lines.get() + new.len());
                    self.lines
                        .splice(change.start..change.old_end, new.iter().cloned());
                    self.lines.len() == core.len()
                }
                _ => false,
            };
            if !patched {
                // Defensive: the mirror was not equal to the core.
                self.lines = core.to_vec();
                self.memo.invalidate();
            } else if let Some(new) = core.get(change.start..change.new_end) {
                self.memo
                    .patch_starts(change.start, change.old_end, new, core.len());
            } else {
                self.memo.invalidate();
            }
            let before = self.memo.revision.get();
            self.memo.revision.set(before + 1);
            // The soft wrap follows the replaced lines only.
            let size = self.resolved_font_size();
            let width = self.memo.wrap_width.get();
            self.memo.rows.get_mut().follow(
                &self.lines,
                size,
                width,
                patched.then_some(change),
                (before, before + 1),
            );
        }
        let cursor = self.edit.cursor();
        self.cursor_line = cursor.line;
        self.cursor_col = cursor.col;
        self.selection_anchor = self.edit.anchor().map(|a| self.edit.flat_of(a));
        self.cursor_affinity = self.edit.affinity;
        self.preedit_text = self.edit.preedit().map(str::to_owned);
    }

    /// Whether the last paste was refused (over [`MAX_PASTE_BYTES`]). Cleared
    /// by the next accepted paste.
    pub fn paste_refused(&self) -> bool {
        self.paste_refused
    }

    /// Lines of the document (no trailing `\n`; never empty).
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Replaces the lines in `range` (clamped to the document) with `lines`,
    /// outside the undo history (like a value coming from the app). Text
    /// with `\n` is split into lines and a trailing `\r` is dropped. Only
    /// the replaced range is re-mirrored, re-counted and re-highlighted.
    /// The cursor and selection are clamped. As with any change from outside
    /// the history, undo afterwards returns to the state before the last
    /// edit.
    /// ```
    /// use iron_components_document::editor::Md3CodeEditor;
    ///
    /// let mut editor = Md3CodeEditor::from_text("a\nb\nc");
    /// editor.replace_lines(1..2, ["x", "y"]);
    /// assert_eq!(editor.text(), "a\nx\ny\nc");
    /// ```
    pub fn replace_lines<I, S>(&mut self, range: std::ops::Range<usize>, lines: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let new: Vec<String> = lines
            .into_iter()
            .flat_map(|s| split_lines(s.as_ref()))
            .collect();
        self.load_edit();
        self.edit.splice_lines(range, new);
        self.store_edit();
        // Fewer lines than the scroll position: keep the view on content.
        let max_scroll = self
            .row_count()
            .saturating_sub(self.memo.visible_lines.get().max(1));
        self.scroll_line_offset = self.scroll_line_offset.min(max_scroll);
        self.marks.flags().mark(Dirty::PAINT);
    }

    /// Replaces line `index` with `text` (no-op past the last line).
    pub fn set_line(&mut self, index: usize, text: &str) {
        if index < self.lines.len() {
            self.replace_lines(index..index + 1, [text]);
        }
    }

    /// Inserts `lines` before line `at` (`at` past the end appends).
    pub fn insert_lines<I, S>(&mut self, at: usize, lines: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let at = at.min(self.lines.len());
        self.replace_lines(at..at, lines);
    }

    /// Removes the lines in `range` (clamped). Removing every line leaves one
    /// empty line.
    pub fn remove_lines(&mut self, range: std::ops::Range<usize>) {
        self.replace_lines(range, std::iter::empty::<&str>());
    }

    /// Replaces the whole document with `lines` (see [`Self::replace_lines`]).
    pub fn set_lines<I, S>(&mut self, lines: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let len = self.lines.len();
        self.replace_lines(0..len, lines);
    }

    /// Replaces the whole document with `text` (see [`Self::replace_lines`]).
    pub fn set_text(&mut self, text: &str) {
        self.set_lines([text]);
    }

    /// Runs one editing command against the core and mirrors the result.
    fn run(&mut self, command: EditCommand) -> EditOutcome {
        self.load_edit();
        let layout = self.shaped();
        let outcome = self.edit.apply(command, &layout);
        // The replaced lines reach `store_edit`, which adjusts the cache of
        // starts only for them (an edit that replaces no line keeps it valid).
        self.store_edit();
        if matches!(outcome, EditOutcome::Edited | EditOutcome::Moved) && self.is_focused {
            self.blink.restart(self.wake.0.as_ref());
            self.note_tick_state();
        }
        outcome
    }

    /// Creates an editor with the given text.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_text(text: &str) -> Self {
        let lines: Vec<String> = split_lines(text);
        let mut edit = TextEditState::new();
        edit.replace_lines(lines.clone());
        // The `lines` mirror starts equal to the core.
        edit.take_line_change();

        Self {
            metrics: Default::default(),
            text_runs: std::cell::RefCell::new(vec![WidgetId::next()]),
            text_fragment_ids: Default::default(),
            selection_anchor: None,
            id: WidgetId::next(),
            lines,
            cursor_line: 0,
            cursor_col: 0,
            cursor_affinity: Default::default(),
            is_focused: false,
            input_traits: iron_controls::widget_kit::text_input::TextInputOverrides::NONE,
            scroll_line_offset: 0,
            paste_refused: false,
            line_height_dp: 22.0,
            char_width_dp: 8.5,
            font_size_pt: 13,
            is_readonly: false,
            title: String::new(),
            preedit_text: None,
            scroll_x: 0.0,
            height: CssValue::Dp(240.0),
            edit,
            fresh: true,
            dragging: false,
            suppress_click: false,
            blink: CaretBlink::new(),
            wake: EditorWake::default(),
            marks: Retained::new(),
            hovered: false,
            style: iron_controls::widget_kit::style::StyleOverride::NONE,
            fade: iron_controls::widget_kit::state_fade::StateFade::default(),
            laid_height: None,
            strings: UiStrings::of(Locale::PtBr),
            language: None,
            syntax: SyntaxSlot::default(),
            line_numbers: true,
            memo: EditorMemo::default(),
            hooks: EditorHooks::default(),
            word_wrap: false,
            tab_size: DEFAULT_TAB_SIZE,
        }
    }

    /// Incremental syntax highlighting for the given language (tokens per
    /// line, only the edited lines are re-tokenized). Without this call, the
    /// editor keeps the legacy per-line-prefix highlighting.
    pub fn with_language(mut self, language: iron_text::syntax::Language) -> Self {
        self.set_language(Some(language));
        self
    }

    /// Changes (or removes, with `None`) the highlight language.
    pub fn set_language(&mut self, language: Option<iron_text::syntax::Language>) {
        if self.language != language {
            self.language = language;
            self.syntax.0.borrow_mut().invalidate_all();
            self.marks.flags().mark(Dirty::PAINT);
        }
    }

    /// Highlight language, if any.
    pub fn language(&self) -> Option<&iron_text::syntax::Language> {
        self.language.as_ref()
    }

    /// Lines tokenized since creation (metric of the incremental highlighting).
    pub fn tokenized_lines(&self) -> u64 {
        self.syntax.0.borrow().tokenized_lines()
    }

    /// Draws one row (a line, or a visual row of the soft wrap) in
    /// segments colored by the tokens of its line. Rows with RTL script
    /// come out whole in a single color (the bidi order is left to the
    /// engine). `cut` is the preedit split of the row (see `preedit_cut`).
    #[allow(clippy::too_many_arguments)]
    fn push_highlighted_row(
        &self,
        row: &VisualRow,
        cut: Option<(usize, f32)>,
        code_x: f32,
        baseline_y: f32,
        palette: &iron_text::syntax::SyntaxPalette,
        eff: LayoutRect,
        out: &mut Vec<TextDrawCommand>,
    ) {
        use iron_text::syntax::{has_rtl, segments, TokenKind};
        let size = self.resolved_font_size();
        let line_text = self.lines.get(row.line).map_or("", String::as_str);
        let row_text = self.row_text(row);
        let cache = self.syntax.0.borrow();
        let tokens = cache.tokens(row.line);
        if tokens.is_empty() || has_rtl(row_text) {
            self.push_plain_split(
                row_text,
                cut,
                code_x,
                baseline_y,
                size,
                palette.color(TokenKind::Text).to_linear_f32_rgba(),
                eff,
                out,
            );
            return;
        }
        let layout = iron_engine_core::text::layout::TextLayout::shape(row_text, size);
        let bounds = layout.grapheme_boundaries();
        // `byte` is relative to the row.
        let x_at = |byte: usize| {
            let index = bounds.partition_point(|b| *b < byte);
            // The text after the caret starts after the preedit.
            let shift = cut.map_or(0.0, |(at, dx)| if byte >= at { dx } else { 0.0 });
            layout
                .caret(
                    index,
                    iron_engine_core::text::layout::CaretAffinity::default(),
                )
                .x
                + shift
        };
        // Merges adjacent spans of the same color into one command.
        let mut run: Option<(std::ops::Range<usize>, md3_design::color::Argb)> = None;
        let mut flush = |range: std::ops::Range<usize>, color: md3_design::color::Argb| {
            if let Some(piece) = row_text.get(range.clone()) {
                if !piece.trim().is_empty() {
                    out.push(TextDrawCommand::text(
                        piece.to_owned(),
                        code_x + x_at(range.start),
                        baseline_y,
                        size,
                        color.to_linear_f32_rgba(),
                        eff.to_array(),
                    ));
                }
            }
        };
        // Segments are clipped to the row and split at the caret, and a run
        // never joins across it, so the text after the preedit is drawn
        // after it.
        let split = cut.map(|(at, _)| at);
        let pieces = segments(line_text, tokens)
            .into_iter()
            .filter_map(|(range, kind)| {
                let start = range.start.max(row.start);
                let end = range.end.min(row.end);
                (start < end).then(|| (start - row.start..end - row.start, kind))
            })
            .flat_map(|(range, kind)| match split {
                Some(at) if range.start < at && at < range.end => {
                    vec![(range.start..at, kind), (at..range.end, kind)]
                }
                _ => vec![(range, kind)],
            });
        for (range, kind) in pieces {
            let color = palette.color(kind);
            run = match run {
                Some((prev, c)) if c == color && Some(range.start) != split => {
                    Some((prev.start..range.end, c))
                }
                Some((prev, c)) => {
                    flush(prev, c);
                    Some((range, color))
                }
                None => Some((range, color)),
            };
        }
        if let Some((range, color)) = run {
            flush(range, color);
        }
    }

    /// Byte offset of the caret in the row text and the width of the
    /// preedit drawn there, when the caret's row (`caret_here`) has a
    /// preedit.
    fn preedit_cut(&self, caret_here: bool, row: &VisualRow) -> Option<(usize, f32)> {
        if !self.is_focused || !caret_here {
            return None;
        }
        let preedit = self.preedit_text.as_deref().filter(|p| !p.is_empty())?;
        let size = self.resolved_font_size();
        let row_text = self.row_text(row);
        let col = self
            .cursor_col
            .saturating_sub(row.col)
            .min(iron_engine_core::text::grapheme_count(row_text));
        let at: usize = iron_engine_core::text::grapheme_clusters(row_text)
            .iter()
            .take(col)
            .map(|g| g.len())
            .sum();
        Some((
            at,
            iron_engine_core::text::layout::TextLayout::shape(preedit, size).width,
        ))
    }

    /// A plain row. With a preedit (`cut`), the text after the caret is
    /// drawn after the preedit, not under it.
    #[allow(clippy::too_many_arguments)]
    fn push_plain_split(
        &self,
        text: &str,
        cut: Option<(usize, f32)>,
        x: f32,
        baseline_y: f32,
        size: u32,
        color: [f32; 4],
        eff: LayoutRect,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let Some((at, dx)) = cut else {
            out.push(TextDrawCommand::text(
                text.to_owned(),
                x,
                baseline_y,
                size,
                color,
                eff.to_array(),
            ));
            return;
        };
        let (head, tail) = text.split_at(at.min(text.len()));
        if !head.is_empty() {
            out.push(TextDrawCommand::text(
                head.to_owned(),
                x,
                baseline_y,
                size,
                color,
                eff.to_array(),
            ));
        }
        if !tail.is_empty() {
            let head_w = iron_engine_core::text::layout::TextLayout::shape(head, size).width;
            out.push(TextDrawCommand::text(
                tail.to_owned(),
                x + head_w + dx,
                baseline_y,
                size,
                color,
                eff.to_array(),
            ));
        }
    }

    /// IME composition (preedit) at the caret, on the caret's row.
    #[allow(clippy::too_many_arguments)]
    fn push_preedit(
        &self,
        caret_here: bool,
        row: &VisualRow,
        code_x: f32,
        baseline_y: f32,
        s: &md3_design::color::DynamicScheme,
        eff: LayoutRect,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.is_focused || !caret_here {
            return;
        }
        let Some(preedit) = &self.preedit_text else {
            return;
        };
        out.push(TextDrawCommand::text(
            preedit.clone(),
            code_x + self.caret_x_in(row),
            baseline_y,
            self.resolved_font_size(),
            s.primary.to_linear_f32_rgba(),
            eff.to_array(),
        ));
    }

    /// Sets the editor title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Sets the editor height.
    pub fn with_height(mut self, height: CssValue) -> Self {
        self.height = height;
        self
    }

    /// Sets whether the editor is read-only.
    pub fn with_readonly(mut self, readonly: bool) -> Self {
        self.is_readonly = readonly;
        self
    }

    /// Called with the whole text after each edit the user makes: typing,
    /// IME commit, paste, cut, delete, undo and redo by key, Tab indent and
    /// outdent, and a value set by assistive technology. Never after a
    /// programmatic change ([`Self::set_text`], the line API,
    /// [`Self::insert_text`], [`Self::undo`]...).
    /// ```
    /// use iron_components_document::editor::Md3CodeEditor;
    ///
    /// let editor = Md3CodeEditor::new().with_on_change(|text| println!("{text}"));
    /// # let _ = editor;
    /// ```
    #[must_use]
    pub fn with_on_change(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.hooks.on_change = Some(std::rc::Rc::new(callback));
        self
    }

    /// Soft wrap: a line wider than the code column breaks into visual
    /// rows at word boundaries instead of scrolling sideways (default
    /// `false`). The gutter numbers only the first row of each line; Up and
    /// Down move by visual rows, and the vertical scroll counts them.
    /// ```
    /// use iron_components_document::editor::Md3CodeEditor;
    ///
    /// let editor = Md3CodeEditor::from_text("fn main() {}").with_word_wrap(true);
    /// assert!(editor.word_wrap());
    /// ```
    #[must_use]
    pub fn with_word_wrap(mut self, wrap: bool) -> Self {
        self.set_word_wrap(wrap);
        self
    }

    /// Turns the soft wrap on or off (repaints).
    pub fn set_word_wrap(&mut self, wrap: bool) {
        if self.word_wrap != wrap {
            self.word_wrap = wrap;
            self.scroll_x = 0.0;
            self.scroll_line_offset = 0;
            self.marks.flags().mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Whether long lines wrap ([`Self::with_word_wrap`]).
    pub fn word_wrap(&self) -> bool {
        self.word_wrap
    }

    /// Tab width in spaces, which is also the indent width (default
    /// [`DEFAULT_TAB_SIZE`], clamped to `1..=`[`MAX_TAB_SIZE`]). Tab
    /// without a selection inserts spaces up to the next tab stop; Tab and
    /// Shift+Tab with a selection indent and outdent every selected line by
    /// this many spaces (Shift+Tab also removes one tab character). A tab
    /// character already in the text is drawn by the shaper as one
    /// character, not widened to the tab stop.
    /// ```
    /// use iron_components_document::editor::Md3CodeEditor;
    ///
    /// assert_eq!(Md3CodeEditor::new().with_tab_size(2).tab_size(), 2);
    /// ```
    #[must_use]
    pub fn with_tab_size(mut self, size: u8) -> Self {
        self.set_tab_size(size);
        self
    }

    /// Changes the tab and indent width (clamped as in
    /// [`Self::with_tab_size`]).
    pub fn set_tab_size(&mut self, size: u8) {
        self.tab_size = size.clamp(1, MAX_TAB_SIZE);
    }

    /// Tab and indent width, in spaces.
    pub fn tab_size(&self) -> u8 {
        self.tab_size
    }

    /// Tab (indent) or Shift+Tab (outdent), as the keys do. Without a
    /// selection, Tab inserts spaces up to the next tab stop and Shift+Tab
    /// outdents the cursor line; with one, both act on every line the
    /// selection touches (a selection ending at the start of a line leaves
    /// that line out) and keep it selected. One undo step. Returns whether
    /// the text changed.
    pub fn indent(&mut self, outdent: bool) -> bool {
        if self.is_readonly {
            return false;
        }
        self.preedit_text = None;
        self.load_edit();
        let selection = self.edit.selection();
        let tab = usize::from(self.tab_size.max(1));
        if selection.start == selection.end && !outdent {
            let col = selection.start.col;
            let spaces = " ".repeat(tab - col % tab);
            let before = self.revision();
            self.insert_whole(spaces);
            return self.revision() != before;
        }
        let first = selection.start.line;
        let last = if selection.end.line > first && selection.end.col == 0 {
            selection.end.line - 1
        } else {
            selection.end.line
        };
        // The new text of each line and the columns it gained (+) or lost (-).
        let mut changed = false;
        let mut shifts = Vec::with_capacity(last + 1 - first);
        let mut block = Vec::with_capacity(last + 1 - first);
        for line in self.lines.get(first..=last).unwrap_or_default() {
            if outdent {
                let removed = if line.starts_with('\t') {
                    1
                } else {
                    line.chars().take(tab).take_while(|c| *c == ' ').count()
                };
                changed |= removed > 0;
                shifts.push(-(removed as isize));
                block.push(line.get(removed..).unwrap_or_default().to_owned());
            } else {
                changed = true;
                shifts.push(tab as isize);
                block.push(format!("{}{line}", " ".repeat(tab)));
            }
        }
        if !changed {
            return false;
        }
        let anchor = self.edit.anchor().unwrap_or(self.edit.cursor());
        let focus = self.edit.cursor();
        let shifted = |pos: TextPos| -> TextPos {
            let Some(&shift) = pos.line.checked_sub(first).and_then(|i| shifts.get(i)) else {
                return pos;
            };
            let col = if shift >= 0 {
                // A selection that starts at the line start keeps it.
                if pos.col == 0 {
                    0
                } else {
                    pos.col + shift.unsigned_abs()
                }
            } else {
                pos.col.saturating_sub(shift.unsigned_abs())
            };
            TextPos::new(pos.line, col)
        };
        let (anchor, focus) = (shifted(anchor), shifted(focus));
        let last_len = self
            .lines
            .get(last)
            .map_or(0, |l| iron_engine_core::text::grapheme_count(l));
        let (from, to) = self.with_line_starts(|starts| {
            (
                starts.get(first).copied().unwrap_or(0),
                starts.get(last).copied().unwrap_or(0) + last_len,
            )
        });
        self.edit.clear_coalescing();
        self.run(EditCommand::SetSelection {
            anchor: from,
            focus: to,
        });
        self.insert_whole(block.join("\n"));
        let (anchor, focus) = self.with_line_starts(|starts| {
            let flat = |p: TextPos| starts.get(p.line).copied().unwrap_or(0) + p.col;
            (flat(anchor), flat(focus))
        });
        self.run(EditCommand::SetSelection { anchor, focus });
        self.marks.flags().mark(Dirty::PAINT);
        true
    }

    /// Records the width of the code column for `rect` (the soft-wrap
    /// width).
    fn note_width(&self, rect: LayoutRect) {
        let gutter_w = self.gutter_width().min(rect.width.max(0.0));
        let width = (rect.width - gutter_w - 24.0).max(1.0);
        self.memo.wrap_width.set(width);
    }

    /// `f` with the visual rows of the soft wrap: wrapped whole only when the
    /// font size or the width changed; an edit re-wraps its lines only
    /// (`store_edit`).
    fn with_rows<R>(&self, f: impl FnOnce(&[VisualRow]) -> R) -> R {
        let size = self.resolved_font_size();
        let width = self.memo.wrap_width.get();
        let mut rows = self.memo.rows.borrow_mut();
        f(rows.rows(&self.lines, size, width, self.revision()))
    }

    /// Rows of the view: lines, or the visual rows of the soft wrap.
    fn row_count(&self) -> usize {
        if self.word_wrap {
            self.with_rows(<[VisualRow]>::len).max(1)
        } else {
            self.lines.len().max(1)
        }
    }

    /// Up to `count` rows from row `first` (only what is on screen is
    /// built without the wrap).
    fn rows_from(&self, first: usize, count: usize) -> Vec<VisualRow> {
        if self.word_wrap {
            return self.with_rows(|rows| rows.iter().skip(first).take(count).copied().collect());
        }
        self.lines
            .iter()
            .enumerate()
            .skip(first)
            .take(count)
            .map(|(line, text)| VisualRow {
                line,
                start: 0,
                end: text.len(),
                col: 0,
            })
            .collect()
    }

    /// The row index of the first row of `line`.
    fn first_row_of(&self, line: usize) -> usize {
        if self.word_wrap {
            self.with_rows(|rows| rows.partition_point(|row| row.line < line))
        } else {
            line
        }
    }

    /// The row the caret is on (at a wrap point, the affinity picks the
    /// end of the upper row or the start of the lower one).
    fn caret_row(&self) -> usize {
        if !self.word_wrap {
            return self.cursor_line;
        }
        let (line, col) = (self.cursor_line, self.cursor_col);
        let trailing = self.cursor_affinity == CaretAffinity::Trailing;
        self.with_rows(|rows| {
            let first = rows.partition_point(|row| row.line < line);
            let mut found = first;
            for (index, row) in rows.iter().enumerate().skip(first) {
                if row.line != line || row.col > col {
                    break;
                }
                found = if row.col == col && index > first && trailing {
                    index - 1
                } else {
                    index
                };
            }
            found.min(rows.len().saturating_sub(1))
        })
    }

    /// The text of `row`.
    fn row_text(&self, row: &VisualRow) -> &str {
        self.lines
            .get(row.line)
            .and_then(|line| line.get(row.start..row.end))
            .unwrap_or("")
    }

    /// The caret's x from the start of its row.
    fn caret_x_in(&self, row: &VisualRow) -> f32 {
        iron_engine_core::text::layout::TextLayout::shape(
            self.row_text(row),
            self.resolved_font_size(),
        )
        .caret(
            self.cursor_col.saturating_sub(row.col),
            self.cursor_affinity,
        )
        .x
    }

    /// Full text of the editor.
    pub fn text(&self) -> String {
        #[cfg(test)]
        self.memo.text_builds.set(self.memo.text_builds.get() + 1);
        self.lines.join("\n")
    }

    /// A number that changes whenever the text changes through the editor (keys,
    /// paste, undo/redo, [`Self::replace_text_with_selection`], the line API
    /// such as [`Self::set_text`]...). Equal between two reads = the
    /// text did not change; use it to avoid building [`Self::text`] on every event.
    /// ```
    /// use iron_components_document::editor::Md3CodeEditor;
    ///
    /// let mut editor = Md3CodeEditor::from_text("a");
    /// let before = editor.revision();
    /// editor.clamp_cursor();
    /// assert_eq!(editor.revision(), before);
    /// editor.insert_text("b");
    /// assert_ne!(editor.revision(), before);
    /// ```
    pub fn revision(&self) -> u64 {
        self.memo.revision.get()
    }

    /// Test: calls to [`Self::text`] since creation.
    #[cfg(test)]
    pub(crate) fn text_builds(&self) -> usize {
        self.memo.text_builds.get()
    }
    /// `f` with the flat start of each line of `lines` (plus one extra entry
    /// at the end), from the cache (adjusted on every edit). Never joins the whole
    /// text.
    fn with_line_starts<R>(&self, f: impl FnOnce(&[usize]) -> R) -> R {
        let mut starts = self.memo.starts.borrow_mut();
        if starts.is_empty() {
            *starts = self.memo.starts_of(&self.lines);
        }
        f(&starts)
    }

    /// Cursor index in the full text (graphemes; `\n` counts as 1).
    ///
    /// Uses the line starts kept since the last edit: calling it on
    /// every keystroke does not walk the document.
    pub fn cursor_index(&self) -> usize {
        self.with_line_starts(|starts| self.cursor_index_in(starts))
    }

    fn cursor_index_in(&self, starts: &[usize]) -> usize {
        let line = self.cursor_line.min(self.lines.len());
        let start = starts.get(line).copied().unwrap_or(0);
        let len = starts
            .get(line + 1)
            .map_or(0, |next| next.saturating_sub(start + 1));
        start
            + if line < self.lines.len() {
                self.cursor_col.min(len)
            } else {
                0
            }
    }

    /// Selected range in the full text (empty without a selection). Like
    /// [`Self::cursor_index`], it neither joins nor walks the text on every call.
    pub fn selected_range(&self) -> std::ops::Range<usize> {
        self.with_line_starts(|starts| {
            let focus = self.cursor_index_in(starts);
            let total = starts.last().map_or(0, |end| end.saturating_sub(1));
            let anchor = self.selection_anchor.unwrap_or(focus).min(total);
            anchor.min(focus)..anchor.max(focus)
        })
    }

    /// Selected text with `\n` line breaks, or `None` for an empty selection.
    /// Only the selected stretch is copied; the whole text is
    /// never joined.
    pub fn selected_text(&self) -> Option<String> {
        let range = self.selected_range();
        if range.is_empty() {
            return None;
        }
        let (start, end) = self.with_line_starts(|starts| {
            (
                self.pos_of_flat(starts, range.start),
                self.pos_of_flat(starts, range.end),
            )
        });
        Some(self.edit.text_in(start..end))
    }

    /// Position of the flat index `flat` (graphemes, `\n` counts as 1),
    /// found by a binary search over the cached line starts.
    fn pos_of_flat(&self, starts: &[usize], flat: usize) -> TextPos {
        let last = self.lines.len().saturating_sub(1);
        let line = starts
            .partition_point(|&start| start <= flat)
            .saturating_sub(1)
            .min(last);
        let col = flat.saturating_sub(starts.get(line).copied().unwrap_or(0));
        TextPos::new(line, col)
    }

    /// Replaces the whole text as **one** undo step and selects
    /// `anchor..focus` (flat indices in graphemes, `\n` counts as 1). Used by
    /// toolbar commands that rewrite the text.
    pub fn replace_text_with_selection(&mut self, text: &str, anchor: usize, focus: usize) {
        if self.is_readonly {
            return;
        }
        self.preedit_text = None;
        self.load_edit();
        self.edit.clear_coalescing();
        self.store_edit();
        self.run(EditCommand::SetText(text.to_owned()));
        self.edit.clear_coalescing();
        self.run(EditCommand::SetSelection { anchor, focus });
        self.marks.flags().mark(Dirty::PAINT);
    }

    /// Whether there is something to undo ([`Self::undo`] or Ctrl+Z).
    pub fn can_undo(&self) -> bool {
        self.edit.can_undo()
    }

    /// Whether there is something to redo ([`Self::redo`], Ctrl+Y or Ctrl+Shift+Z).
    pub fn can_redo(&self) -> bool {
        self.edit.can_redo()
    }

    /// Undoes the last step through the same history as Ctrl+Z (same
    /// [`TextEditState`] core, same coalescing) and scrolls to the cursor.
    /// Returns `false` with nothing to undo or when read-only.
    /// ```
    /// use iron_components_document::editor::Md3CodeEditor;
    ///
    /// let mut editor = Md3CodeEditor::new();
    /// editor.insert_text("fn main() {}");
    /// assert!(editor.can_undo());
    /// assert!(editor.undo());
    /// assert_eq!(editor.text(), "");
    /// assert!(editor.redo());
    /// assert_eq!(editor.text(), "fn main() {}");
    /// assert!(!editor.redo());
    /// ```
    pub fn undo(&mut self) -> bool {
        self.history_step(EditCommand::Undo)
    }

    /// Redoes the last undone step, like Ctrl+Y / Ctrl+Shift+Z.
    /// Returns `false` with nothing to redo or when read-only.
    pub fn redo(&mut self) -> bool {
        self.history_step(EditCommand::Redo)
    }

    /// Undo/redo outside the keyboard: the same command the key runs,
    /// with scrolling based on the lines visible in the last frame or event.
    fn history_step(&mut self, command: EditCommand) -> bool {
        self.clamp_cursor();
        if self.run(command) == EditOutcome::Ignored {
            return false;
        }
        self.scroll_to_cursor(self.memo.visible_lines.get());
        self.marks.flags().mark(Dirty::PAINT);
        true
    }

    /// The editing core (read only; the public fields mirror it).
    pub fn edit_state(&self) -> &TextEditState {
        &self.edit
    }

    /// The caret is painted now (it blinks while focused under a host).
    pub fn caret_visible(&self) -> bool {
        self.blink.visible()
    }

    /// Ctrl+C / Ctrl+X / Ctrl+V through the widget clipboard (SRV-02, WA-11).
    /// A read-only editor still copies; cut and paste need an editable one.
    fn clipboard_shortcut(&mut self, key_code: u32) -> EventResponse {
        let clipboard = iron_controls::widget_kit::services::widget_clipboard();
        match key_code {
            vk::C => match self.selected_text() {
                Some(text) => {
                    let _ = clipboard.set_text(&text);
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            vk::X | vk::V if self.is_readonly => EventResponse::Ignored,
            vk::X => match self.selected_text() {
                // Only delete once the text is safely on the clipboard.
                Some(text) if clipboard.set_text(&text).is_ok() => {
                    self.run(EditCommand::Cut);
                    EventResponse::Consumed
                }
                Some(_) => EventResponse::Consumed,
                None => EventResponse::Ignored,
            },
            vk::V => match clipboard.get_text() {
                Ok(text) if !text.is_empty() || !self.selected_range().is_empty() => {
                    self.preedit_text = None;
                    match sanitize_paste(&text) {
                        Some(clean) => {
                            self.paste_refused = false;
                            self.insert_whole(clean);
                        }
                        None => {
                            // Too large: refuse and keep the text and history.
                            if !self.paste_refused {
                                self.paste_refused = true;
                                self.marks.flags().mark(Dirty::PAINT);
                            }
                        }
                    }
                    EventResponse::Consumed
                }
                _ => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }

    /// Inserts `text` as one undo step (a paste never merges with typing).
    fn insert_whole(&mut self, text: String) {
        self.load_edit();
        self.edit.clear_coalescing();
        self.store_edit();
        self.run(EditCommand::Insert(text));
        self.edit.clear_coalescing();
    }

    /// Shows or hides the line-number gutter (default: shown, as the editor
    /// has always painted it). Hidden, the code starts at the leading edge
    /// and selection, hit testing, the IME caret and the accessibility
    /// geometry drop the gutter offset.
    /// ```
    /// use iron_components_document::editor::Md3CodeEditor;
    ///
    /// let editor = Md3CodeEditor::from_text("a\nb").with_line_numbers(false);
    /// assert!(!editor.line_numbers());
    /// assert_eq!(editor.gutter_width(), 0.0);
    /// ```
    pub fn with_line_numbers(mut self, show: bool) -> Self {
        self.line_numbers = show;
        self
    }

    /// Changes the gutter visibility after construction (repaints).
    pub fn set_line_numbers(&mut self, show: bool) {
        if self.line_numbers != show {
            self.line_numbers = show;
            self.marks.flags().mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Whether the line-number gutter is shown.
    pub fn line_numbers(&self) -> bool {
        self.line_numbers
    }

    /// Computes the width the gutter needs based on the total number of
    /// lines; `0.0` with numbering turned off ([`Self::with_line_numbers`]).
    pub fn gutter_width(&self) -> f32 {
        if !self.line_numbers {
            return 0.0;
        }
        let digits = self.lines.len().max(99).to_string().len();
        let gutter = self.metrics.type_style(TypeRole::LabelSmall);
        iron_engine_core::text::layout::TextLayout::shape_styled(&"9".repeat(digits), &gutter).width
            + 24.0
    }

    /// Moves the cursor, ensuring it stays within valid bounds.
    pub fn clamp_cursor(&mut self) {
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        if self.cursor_line >= self.lines.len() {
            self.cursor_line = self.lines.len().saturating_sub(1);
        }
        let line_len = self
            .lines
            .get(self.cursor_line)
            .map_or(0, |line| iron_engine_core::text::grapheme_count(line));
        if self.cursor_col > line_len {
            self.cursor_col = line_len;
        }
    }

    /// Ensures the cursor's row is visible in the scroll window
    /// (`max_visible` rows).
    pub fn scroll_to_cursor(&mut self, max_visible: usize) {
        if max_visible == 0 {
            return;
        }
        let row = self.caret_row();
        if row < self.scroll_line_offset {
            self.scroll_line_offset = row;
        } else if row >= self.scroll_line_offset + max_visible {
            self.scroll_line_offset = row.saturating_sub(max_visible - 1);
        }
    }

    /// Inserts a string at the current cursor position, respecting Unicode grapheme clusters (UAX #29).
    pub fn insert_text(&mut self, text: &str) {
        if self.is_readonly {
            return;
        }
        self.run(EditCommand::Insert(text.to_owned()));
    }

    /// Breaks the current line (Enter), respecting Unicode grapheme boundaries.
    pub fn insert_newline(&mut self) {
        if self.is_readonly {
            return;
        }
        self.run(EditCommand::InsertNewline);
    }

    /// Deletes the grapheme cluster before the cursor or joins lines (Backspace).
    pub fn backspace(&mut self) {
        if self.is_readonly {
            return;
        }
        self.run(EditCommand::Backspace);
    }

    /// Logical position under the point (line and column), clamped to the text.
    fn pos_at_point(
        &self,
        rect: LayoutRect,
        x: f32,
        y: f32,
    ) -> (TextPos, iron_engine_core::text::layout::CaretAffinity) {
        let gutter_w = self.gutter_width().min(rect.width.max(0.0));
        self.note_width(rect);
        let rel_y = (y - rect.y - 4.0).max(0.0);
        let row = (self.scroll_line_offset + (rel_y / self.resolved_line_height()) as usize)
            .min(self.row_count().saturating_sub(1));
        let line = self
            .rows_from(row, 1)
            .first()
            .map_or(0, |visual| visual.line);
        let visual_row = row.saturating_sub(self.first_row_of(line));
        let rel_x = (x - (rect.x + gutter_w + 12.0) + self.scroll_x).max(0.0);
        self.edit.hit_test(line, visual_row, rel_x, &self.shaped())
    }

    /// Click or drag start: puts the cursor under the point, without a selection.
    fn place_cursor_at(&mut self, rect: LayoutRect, x: f32, y: f32) {
        self.load_edit();
        let (pos, affinity) = self.pos_at_point(rect, x, y);
        self.edit.set_cursor(pos, false);
        self.edit.affinity = affinity;
        self.store_edit();
        self.blink.restart(self.wake.0.as_ref());
        self.note_tick_state();
    }

    /// What the editor shows beyond its layout, to mark a repaint
    /// when an event changed it (some changes answer `Ignored`, such as a
    /// press outside that blurs the editor).
    fn paint_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.memo.revision.get(),
            (self.cursor_line, self.cursor_col, self.selection_anchor),
            (
                self.is_focused,
                self.is_readonly,
                self.line_numbers,
                self.word_wrap,
            ),
            (self.scroll_line_offset, self.scroll_x.to_bits()),
            &self.preedit_text,
            self.blink.visible(),
        ))
    }

    /// Arming the caret timer takes the editor out of idle.
    fn note_tick_state(&self) {
        if self.blink.armed() {
            self.marks.flags().mark(Dirty::TICK);
        }
    }

    /// Scrolls the code column sideways so the caret stays in view,
    /// and never past the end of its line. Runs after each event only.
    fn reveal_caret_x(&mut self, rect: LayoutRect) {
        if self.word_wrap {
            // Wrapped lines fit the column: no sideways scroll.
            self.scroll_x = 0.0;
            return;
        }
        let gutter_w = self.gutter_width().min(rect.width.max(0.0));
        let view_w = (rect.width - gutter_w - 24.0).max(0.0);
        let line = self
            .lines
            .get(self.cursor_line)
            .map(String::as_str)
            .unwrap_or("");
        let shaped =
            iron_engine_core::text::layout::TextLayout::shape(line, self.resolved_font_size());
        let caret_x = shaped.caret(self.cursor_col, self.cursor_affinity).x;
        let mut scroll = self.scroll_x;
        if caret_x < scroll {
            scroll = caret_x;
        } else if caret_x > scroll + view_w {
            scroll = caret_x - view_w;
        }
        self.scroll_x = scroll.clamp(0.0, (shaped.width - view_w).max(0.0));
    }

    /// Double click: selects the word under the point (see [`word_selection`]).
    fn select_word_at(&mut self, rect: LayoutRect, x: f32, y: f32) {
        self.load_edit();
        let (pos, affinity) = self.pos_at_point(rect, x, y);
        match word_selection(&self.edit, pos) {
            Some((start, end)) => {
                self.edit.set_cursor(start, false);
                self.edit.set_cursor(end, true);
            }
            None => self.edit.set_cursor(pos, false),
        }
        self.edit.affinity = affinity;
        self.store_edit();
        self.blink.restart(self.wake.0.as_ref());
        self.note_tick_state();
    }

    /// Drag: extends the selection to the point.
    fn drag_to(&mut self, rect: LayoutRect, x: f32, y: f32) {
        self.load_edit();
        let (pos, affinity) = self.pos_at_point(rect, x, y);
        self.edit.set_cursor(pos, true);
        self.edit.affinity = affinity;
        self.store_edit();
        self.blink.restart(self.wake.0.as_ref());
        self.note_tick_state();
    }
}

impl Widget for Md3CodeEditor {
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        use iron_engine_core::core::cursor::CursorIcon;
        let gutter = self.gutter_width().min(rect.width.max(0.0));
        Some(if point.x < rect.x + gutter {
            CursorIcon::Default
        } else {
            CursorIcon::Text
        })
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::role(
            theme,
            rect,
            md3_design::tokens::CornerRole::None,
            md3_design::shape::CornerSides::All,
        )
    }

    /// Code over several lines: nothing corrected, nothing capitalized.
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        use iron_engine_core::core::text_input::{EnterAction, TextInputTraits};
        if self.is_readonly || !self.is_focused {
            return None;
        }
        Some(
            self.input_traits.apply(
                TextInputTraits::new()
                    .with_multiline(true)
                    .with_enter(EnterAction::NewLine),
            ),
        )
    }

    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        let caret_row = self.caret_row();
        if self.is_readonly || !self.is_focused || caret_row < self.scroll_line_offset {
            return None;
        }
        let gutter_w = self.gutter_width().min(rect.width.max(0.0));
        let row = self.rows_from(caret_row, 1).first().copied()?;
        let x = rect.x + gutter_w + 12.0 - self.scroll_x + self.caret_x_in(&row);
        let line_y = rect.y
            + 4.0
            + (caret_row - self.scroll_line_offset) as f32 * self.resolved_line_height();
        Some(LayoutRect::new(x, line_y, 2.0, self.resolved_line_height()))
    }
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{
            AccessibilityRole, AccessibleNode, AccessibleText,
        };
        let count = self.lines.len().max(1);
        let mut runs = self.text_runs.borrow_mut();
        while runs.len() < count {
            runs.push(WidgetId::next());
        }
        let focus = self.cursor_index();
        let value = self.text();
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::TextField, rect)
            .with_label(if self.title.is_empty() {
                self.strings.editor_label
            } else {
                &self.title
            })
            .with_value(value.clone())
            .with_focusable(true)
            .with_focused(self.is_focused);
        if let Some(&run) = runs.first() {
            node.text = Some(AccessibleText {
                run,
                value,
                anchor: self.selection_anchor.unwrap_or(focus),
                focus,
                readonly: self.is_readonly,
                line_runs: runs.iter().take(count).copied().collect(),
                geometry: vec![],
                anchor_affinity: Default::default(),
                focus_affinity: self.cursor_affinity,
            });
        }
        if let Some(text) = &mut node.text {
            // Only the lines on screen are laid out (shaping all of
            // them cost 0.7 s with 100k lines); offsets come from the kept
            // line starts, so nothing above the viewport is counted.
            let x = rect.x + self.gutter_width().min(rect.width.max(0.0)) + 12.0 - self.scroll_x;
            let line_h = self.resolved_line_height();
            let shown = (rect.height.max(0.0) / line_h.max(1.0)).ceil() as usize + 1;
            // The lines of the rows on screen; with the soft wrap, a line's
            // geometry starts at its first row and runs unwrapped.
            let rows = self.rows_from(self.scroll_line_offset, shown);
            let first = rows.first().map_or(0, |row| row.line).min(count - 1);
            let last = rows.last().map_or(first, |row| row.line + 1).min(count);
            let values: Vec<String> = (first..last)
                .map(|line| {
                    let value = self.lines.get(line).map(String::as_str).unwrap_or("");
                    if line + 1 < self.lines.len() {
                        format!("{value}\n")
                    } else {
                        value.to_owned()
                    }
                })
                .collect();
            let lines: Vec<_> = self.with_line_starts(|starts| {
                (first..last)
                    .zip(&values)
                    .filter_map(|(line, value)| {
                        let run = runs.get(line).copied()?;
                        let origin = LayoutRect::new(
                            x,
                            rect.y
                                + 4.0
                                + (self.first_row_of(line) as f32 - self.scroll_line_offset as f32)
                                    * line_h,
                            rect.width,
                            line_h,
                        );
                        Some((
                            run,
                            value.as_str(),
                            starts.get(line).copied().unwrap_or(0),
                            origin,
                        ))
                    })
                    .collect()
            });
            text.layout_line_geometry(&lines, self.resolved_font_size(), &self.text_fragment_ids);
        }
        Some(node)
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        true
    }

    /// While editing, Tab and Shift+Tab indent and outdent instead of
    /// moving the focus. Escape leaves the editing (the caret stops), and
    /// then Tab moves the focus on, as in the document editor; a read-only
    /// editor never keeps Tab.
    fn wants_tab(&self) -> bool {
        self.is_focused && !self.is_readonly
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        // A rebuild recreated the focused editor: it keeps the focus and the caret.
        if iron_controls::inputs::adopts_rebuilt_focus(&mut self.fresh, self.id) && !self.is_focused
        {
            self.is_focused = true;
            if let Some(edit) = iron_controls::inputs::recall_caret(self.id) {
                self.load_edit();
                let pos = self.edit.pos_of(edit.caret);
                self.edit.set_cursor(pos, false);
                let anchor = edit.anchor.map(|a| self.edit.pos_of(a));
                self.edit.set_anchor(anchor);
                self.edit.set_preedit(edit.preedit.as_deref());
                self.store_edit();
            }
            self.blink.restart(self.wake.0.as_ref());
            self.note_tick_state();
            self.marks.mark(Dirty::PAINT);
        }
        let state = self.interaction_state();
        if self.fade.sync(
            md3_design::app_style::StyleSlot::CodeEditor,
            &self.style,
            ctx,
            || state,
        ) {
            self.marks.mark(Dirty::PAINT);
        }
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(self.height.clone());
        style.min_height = CssValue::Dp(120.0);
        style.flex_shrink = 0.0;
        // The box comes from the public `height` (in the style the
        // record compares; a mounted editor is reached through
        // `downcast_mut`, which marks everything) and the context.
        self.laid_height = Some(self.height.clone());
        if let Some(node) = self.marks.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.marks.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let eff = clip.intersect(rect);
        let s = theme.scheme();
        let gutter_w = self.gutter_width().min(rect.width.max(0.0));

        // 1. Editor background (Surface Container Lowest), with the style of
        // the interaction state over it when the theme or the instance has one.
        let slot = md3_design::app_style::StyleSlot::CodeEditor;
        let mix = self.fade.mix(theme, slot, &self.style, rect.height, || {
            self.interaction_state()
        });
        if mix.is_empty() && self.style.rest_is_empty() {
            instances.push(GpuPrimitiveInstance {
                bounds: rect.to_array(),
                clip_bounds: eff.to_array(),
                corner_radii: [0.0; 4],
                bg_color: s.surface_container_lowest.to_linear_f32_rgba(),
                state_color: [0.0; 4],
                border_color: [0.0; 4],
                ripple_data: [0.0; 4],
                shadow_data: [0.0; 4],
                shadow_key: [0.0; 4],
                notch_data: [0.0; 4],
            });
        } else {
            let own = iron_controls::widget_kit::style::OwnLook {
                fill: s.surface_container_lowest,
                border: None,
                elevation: md3_design::tokens::Elevation::Level0,
                radii: [0.0; 4],
                content: s.on_surface,
            }
            .styled(
                theme,
                slot,
                &self.style,
                iron_controls::widget_kit::style::VariantMode::Resting,
                rect.height,
                &mix,
            );
            let mut look = theme.slot(slot, rect.height);
            look.fill = own.fill;
            look.border = own.border;
            look.elevation = own.elevation;
            let [top_left, top_right, bottom_right, bottom_left] = own.radii;
            look.radii = md3_design::tokens::CornerRadius4 {
                top_left,
                top_right,
                bottom_right,
                bottom_left,
            };
            look.radii_pressed = None;
            let mut container =
                iron_controls::widget_kit::style::paint_surface(theme, &look, rect, eff, 1.0);
            let mut layer = mix.layer_color(s.on_surface).to_linear_f32_rgba();
            layer[3] *= mix.layer_opacity(0.0).clamp(0.0, 1.0);
            container.state_color = layer;
            instances.push(container);
        }

        // 2. Background of the line-number gutter
        if self.line_numbers {
            instances.push(GpuPrimitiveInstance {
                bounds: [rect.x, rect.y, gutter_w, rect.height],
                clip_bounds: eff.to_array(),
                corner_radii: [0.0; 4],
                bg_color: s.surface_container_low.to_linear_f32_rgba(),
                state_color: [0.0; 4],
                border_color: [0.0; 4],
                ripple_data: [0.0; 4],
                shadow_data: [0.0; 4],
                shadow_key: [0.0; 4],
                notch_data: [0.0; 4],
            });

            // 3. Vertical separator between gutter and code
            instances.push(GpuPrimitiveInstance {
                bounds: [rect.x + gutter_w - 1.0, rect.y, 1.0, rect.height],
                clip_bounds: eff.to_array(),
                corner_radii: [0.0; 4],
                bg_color: s.outline_variant.to_linear_f32_rgba(),
                state_color: [0.0; 4],
                border_color: [0.0; 4],
                ripple_data: [0.0; 4],
                shadow_data: [0.0; 4],
                shadow_key: [0.0; 4],
                notch_data: [0.0; 4],
            });
        }

        // 4. Selection, highlight of the caret's row and the caret, by
        // rows (lines, or the visual rows of the soft wrap).
        self.note_width(rect);
        let line_h = self.resolved_line_height();
        let size = self.resolved_font_size();
        let shown = ((rect.height - 4.0).max(0.0) / line_h.max(1.0)).ceil() as usize + 1;
        let rows = self.rows_from(self.scroll_line_offset, shown);
        let code_x = rect.x + gutter_w + 12.0 - self.scroll_x;
        let selected = self.selected_range();
        if !selected.is_empty() {
            // The rows start from the stored start of their line, without
            // counting the graphemes of the lines above the scroll.
            self.with_line_starts(|starts| {
                for (index, row) in rows.iter().enumerate() {
                    let line_y = rect.y + 4.0 + index as f32 * line_h;
                    if line_y >= rect.y + rect.height {
                        break;
                    }
                    let text = self.row_text(row);
                    let start = starts.get(row.line).copied().unwrap_or(0) + row.col;
                    let length = iron_engine_core::text::grapheme_count(text);
                    let from = selected.start.saturating_sub(start).min(length);
                    let to = selected.end.saturating_sub(start).min(length);
                    if from < to {
                        for (x, width) in
                            iron_engine_core::text::layout::TextLayout::shape(text, size)
                                .selection_spans(text, from..to)
                        {
                            instances.push(GpuPrimitiveInstance {
                                bounds: [code_x + x, line_y, width, line_h],
                                clip_bounds: eff.to_array(),
                                bg_color: s.primary.with_alpha(45).to_linear_f32_rgba(),
                                ..Default::default()
                            });
                        }
                    }
                }
            });
        }
        let caret_row = self.caret_row();
        if caret_row >= self.scroll_line_offset {
            let vis_row = caret_row - self.scroll_line_offset;
            let line_y = rect.y + 4.0 + (vis_row as f32 * line_h);
            if line_y + line_h <= rect.y + rect.height {
                instances.push(GpuPrimitiveInstance {
                    bounds: [rect.x + gutter_w, line_y, rect.width - gutter_w, line_h],
                    clip_bounds: eff.to_array(),
                    corner_radii: [0.0; 4],
                    bg_color: if selected.is_empty() {
                        s.surface_container_high.to_linear_f32_rgba()
                    } else {
                        [0.0; 4]
                    },
                    state_color: [0.0; 4],
                    border_color: [0.0; 4],
                    ripple_data: [0.0; 4],
                    shadow_data: [0.0; 4],
                    shadow_key: [0.0; 4],
                    notch_data: [0.0; 4],
                });

                // Blinking caret, while focused
                if self.is_focused && self.blink.visible() {
                    let caret_x = rows.get(vis_row).map_or(0.0, |row| self.caret_x_in(row));
                    instances.push(GpuPrimitiveInstance {
                        bounds: [code_x + caret_x, line_y + 2.0, 2.0, line_h - 4.0],
                        clip_bounds: eff.to_array(),
                        corner_radii: [1.0, 1.0, 1.0, 1.0], // geometry: caret
                        bg_color: s.primary.to_linear_f32_rgba(),
                        state_color: [0.0; 4],
                        border_color: [0.0; 4],
                        ripple_data: [0.0; 4],
                        shadow_data: [0.0; 4],
                        shadow_key: [0.0; 4],
                        notch_data: [0.0; 4],
                    });
                }
            }
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let eff = clip.intersect(rect);
        let s = theme.scheme();
        let gutter_w = self.gutter_width().min(rect.width.max(0.0));
        let max_visible = ((rect.height - 8.0) / self.resolved_line_height()).floor() as usize;
        self.memo.visible_lines.set(max_visible);

        self.note_width(rect);
        let rows = self.rows_from(self.scroll_line_offset, max_visible + 1);
        let end_line = rows.last().map_or(0, |row| row.line + 1);
        let caret_row = self.caret_row();

        // Incremental highlighting: syncs the cache only in the stretch the
        // edits replaced and tokenizes what is missing up to the last visible line.
        let palette = self.language.as_ref().map(|language| {
            self.syntax
                .highlight(&self.lines, end_line, language.highlighter());
            iron_text::syntax::SyntaxPalette::from_scheme(s)
        });

        for (vis_idx, row) in rows.iter().enumerate() {
            let baseline_y = rect.y
                + 4.0
                + (vis_idx as f32 * self.resolved_line_height())
                + self.resolved_line_height() * 0.5
                + self.resolved_font_size() as f32 * (5.0 / 13.0);

            if baseline_y > rect.y + rect.height {
                break;
            }
            let line_idx = row.line;
            let caret_here = self.scroll_line_offset + vis_idx == caret_row;

            // 1. Line number in the side gutter, on the first row of a line
            if self.line_numbers && row.start == 0 {
                let line_num_str = format!("{}", line_idx + 1);
                let gutter = self.metrics.type_style(TypeRole::LabelSmall);
                let num_x = rect.x + gutter_w
                    - 12.0
                    - iron_engine_core::text::layout::TextLayout::shape_styled(
                        &line_num_str,
                        &gutter,
                    )
                    .width;
                let num_color = if line_idx == self.cursor_line {
                    s.primary.to_linear_f32_rgba()
                } else {
                    // Opaque. With alpha, the GPU blends in linear
                    // space and the number read 2.08:1 on the gutter.
                    s.on_surface_variant.to_linear_f32_rgba()
                };

                text_commands.push(TextDrawCommand::styled(
                    line_num_str,
                    num_x.max(rect.x + 4.0),
                    baseline_y,
                    &gutter,
                    num_color,
                    eff.to_array(),
                ));
            }

            // 2. Content of the row with syntax highlighting
            let Some(line_text) = self.lines.get(line_idx) else {
                continue;
            };
            let code_x = rect.x + gutter_w + 12.0 - self.scroll_x;
            let cut = self.preedit_cut(caret_here, row);

            if let Some(palette) = &palette {
                self.push_highlighted_row(
                    row,
                    cut,
                    code_x,
                    baseline_y,
                    palette,
                    eff,
                    text_commands,
                );
                self.push_preedit(caret_here, row, code_x, baseline_y, s, eff, text_commands);
                continue;
            }

            let trimmed = line_text.trim_start();
            let color = if trimmed.starts_with("//") {
                // Comment: muted tone (opaque, readable over the background)
                s.on_surface_variant.to_linear_f32_rgba()
            } else if trimmed.starts_with("use ")
                || trimmed.starts_with("pub ")
                || trimmed.starts_with("fn ")
                || trimmed.starts_with("struct ")
                || trimmed.starts_with("impl ")
                || trimmed.starts_with("let ")
                || trimmed.starts_with("match ")
                || trimmed.starts_with("if ")
                || trimmed.starts_with("mod ")
            {
                // Declarations and main keywords
                s.primary.to_linear_f32_rgba()
            } else if trimmed.starts_with('"') || line_text.contains('"') {
                // Strings
                s.tertiary.to_linear_f32_rgba()
            } else {
                s.on_surface.to_linear_f32_rgba()
            };

            self.push_plain_split(
                self.row_text(row),
                cut,
                code_x,
                baseline_y,
                self.resolved_font_size(),
                color,
                eff,
                text_commands,
            );

            self.push_preedit(caret_here, row, code_x, baseline_y, s, eff, text_commands);
        }
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.wake = EditorWake(Some(wake));
        self.marks.flags().mark(Dirty::TICK);
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.blink.set_reduced_motion(reduced);
        self.fade.set_reduced_motion(reduced);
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

    /// Retained layout. Every edit, setter and event marks; the
    /// layout reads only the style (see `layout`).
    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        // A direct write to the public `height` is seen.
        self.marks.is_clean() && self.laid_height.as_ref() == Some(&self.height)
    }

    /// Idle unless the caret blink timer is armed (focused, under a
    /// host). Arming it marks [`Dirty::TICK`].
    fn tick_idle(&self) -> bool {
        !self.blink.armed() && self.fade.is_idle(|| self.interaction_state())
    }

    fn tick(&mut self, dt: f32) -> bool {
        let blinked = if self.is_focused {
            self.blink.tick(self.wake.0.as_ref())
        } else {
            self.blink.stop();
            false
        };
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        if fading {
            self.marks.mark(Dirty::PAINT);
        }
        blinked || fading
    }

    /// After the event, marks whether `lines` stayed equal to the core
    /// (the event went through `store_edit`), so the parent does not need to compare.
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let painted = self.paint_key();
        // The hover is read only by the style of the hovered state.
        let hovered = match event.kind {
            DomEventKind::PointerMove { .. } => rect.contains_point(event.client_x, event.client_y),
            DomEventKind::PointerLeave | DomEventKind::PointerCancel => false,
            _ => self.hovered,
        };
        if hovered != self.hovered {
            self.hovered = hovered;
            if self.fade.is_styled() {
                self.marks.mark(Dirty::PAINT);
            }
        }
        let revision = self.memo.revision.get();
        let response = self.editor_event(event, rect);
        self.reveal_caret_x(rect);
        // A user edit (the event changed the text) reaches `on_change`.
        if self.memo.revision.get() != revision {
            if let Some(callback) = self.hooks.on_change.clone() {
                callback(&self.text());
            }
        }
        // Retained paint sees every change the event made.
        if self.paint_key() != painted {
            self.marks.mark(Dirty::PAINT);
        }
        // A rebuild may come before the next paint: the recreated editor
        // adopts this caret.
        if self.is_focused {
            self.load_edit();
            // The flat indices come from the cached line starts,
            // not from a walk over the lines above the caret on every event.
            let (cursor, anchor) = self.with_line_starts(|starts| {
                let total = starts.last().map_or(0, |end| end.saturating_sub(1));
                (
                    self.cursor_index_in(starts),
                    self.selection_anchor.map(|a| a.min(total)),
                )
            });
            iron_controls::inputs::remember_caret(self.id, cursor, anchor, self.edit.preedit());
        }
        response
    }
}

impl Md3CodeEditor {
    /// Event handling (see `Widget::handle_event`).
    fn editor_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.clamp_cursor();
        self.note_width(rect);
        let max_visible = ((rect.height - 8.0) / self.resolved_line_height()).floor() as usize;
        self.memo.visible_lines.set(max_visible);

        match &event.kind {
            DomEventKind::AccessibilitySetValue(value) if !self.is_readonly => {
                self.preedit_text = None;
                self.run(EditCommand::SetText(value.clone()));
                self.scroll_to_cursor(max_visible);
                return EventResponse::Consumed;
            }
            DomEventKind::AccessibilitySetSelection { anchor, focus } => {
                if self.run(EditCommand::SetSelection {
                    anchor: *anchor,
                    focus: *focus,
                }) == EditOutcome::Ignored
                {
                    return EventResponse::Ignored;
                }
                self.selection_anchor = Some(*anchor);
                self.scroll_to_cursor(max_visible);
                return EventResponse::Consumed;
            }
            DomEventKind::Click if self.suppress_click => {
                // The click that ends a drag keeps the dragged selection.
                self.suppress_click = false;
                return EventResponse::Consumed;
            }
            DomEventKind::Click | DomEventKind::PointerDown { .. } => {
                let inside = rect.contains_point(event.client_x, event.client_y);
                if self.is_focused && !inside {
                    self.blink.stop();
                }
                self.is_focused = inside;
                if inside {
                    self.suppress_click = false;
                    // Shift+press extends the selection from the caret.
                    if matches!(event.kind, DomEventKind::PointerDown { .. })
                        && event.modifiers.shift
                    {
                        self.drag_to(rect, event.client_x, event.client_y);
                    } else {
                        self.place_cursor_at(rect, event.client_x, event.client_y);
                    }
                    self.dragging = matches!(event.kind, DomEventKind::PointerDown { .. });
                    return EventResponse::Consumed;
                }
            }
            DomEventKind::PointerMove { x, y } if self.dragging => {
                self.drag_to(rect, *x, *y);
                self.scroll_to_cursor(max_visible);
                return EventResponse::Consumed;
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel if self.dragging => {
                self.dragging = false;
                self.suppress_click = !self.selected_range().is_empty();
                return EventResponse::Consumed;
            }

            DomEventKind::DoubleClick => {
                if rect.contains_point(event.client_x, event.client_y) {
                    self.select_word_at(rect, event.client_x, event.client_y);
                    return EventResponse::Consumed;
                }
            }

            DomEventKind::Wheel { .. } => {
                let (_, down) = event.kind.wheel_travel().unwrap_or_default();
                if down != 0.0 && rect.contains_point(event.client_x, event.client_y) {
                    let before = self.scroll_line_offset;
                    let lines = (down.abs() / 20.0).round().max(1.0) as usize;
                    let max_scroll = self.row_count().saturating_sub(max_visible);
                    self.scroll_line_offset = if down > 0.0 {
                        (before + lines).min(max_scroll)
                    } else {
                        before.saturating_sub(lines)
                    };
                    // At an edge the wheel goes on to the page.
                    if self.scroll_line_offset != before {
                        return EventResponse::Consumed;
                    }
                }
                return EventResponse::Ignored;
            }

            DomEventKind::Focus => {
                self.is_focused = true;
                self.blink.restart(self.wake.0.as_ref());
                self.note_tick_state();
                return EventResponse::Consumed;
            }

            DomEventKind::Blur => {
                self.is_focused = false;
                self.dragging = false;
                self.preedit_text = None;
                self.blink.stop();
                return EventResponse::Consumed;
            }

            DomEventKind::ImePreedit(text, _) => {
                if self.is_focused && !self.is_readonly {
                    self.preedit_text = if text.is_empty() {
                        None
                    } else {
                        Some(text.clone())
                    };
                    return EventResponse::Consumed;
                }
            }

            DomEventKind::TextInput(text) => {
                if self.is_focused && !self.is_readonly {
                    self.preedit_text = None;
                    self.run(EditCommand::Insert(text.clone()));
                    self.scroll_to_cursor(max_visible);
                    return EventResponse::Consumed;
                }
            }

            DomEventKind::KeyDown {
                key_code,
                ctrl,
                alt,
                ..
            } if self.is_focused => {
                if *ctrl && !*alt && matches!(*key_code, vk::C | vk::V | vk::X) {
                    let response = self.clipboard_shortcut(*key_code);
                    self.scroll_to_cursor(max_visible);
                    return response;
                }
                if *key_code == iron_controls::widget_kit::expressive_support::KEY_ESCAPE {
                    // Escape leaves the editing: the next Tab moves the
                    // focus on (see `wants_tab`).
                    self.is_focused = false;
                    self.blink.stop();
                    return EventResponse::Consumed;
                }
                if *key_code == vk::Tab && !*ctrl && !*alt {
                    if self.is_readonly {
                        return EventResponse::Ignored;
                    }
                    let shift = matches!(event.kind, DomEventKind::KeyDown { shift: true, .. });
                    self.indent(shift);
                    self.scroll_to_cursor(max_visible);
                    return EventResponse::Consumed;
                }
                // The default bindings of the editing core.
                let mut commands = key_commands(event, true, max_visible.max(1));
                let Some(command) = commands.pop() else {
                    return EventResponse::Ignored;
                };
                // Preparation moves (Ctrl+K, Cmd+Backspace on macOS).
                for prep in commands {
                    self.run(prep);
                }
                let undoable = matches!(command, EditCommand::Undo | EditCommand::Redo);
                let delete = command == EditCommand::Delete;
                if matches!(command, EditCommand::Submit) {
                    return EventResponse::Ignored;
                }
                let outcome = self.run(command);
                self.scroll_to_cursor(max_visible);
                return if outcome == EditOutcome::Ignored && (undoable || delete) {
                    EventResponse::Ignored
                } else {
                    EventResponse::Consumed
                };
            }

            _ => {}
        }

        EventResponse::Ignored
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_code_editor_insert_and_backspace() {
        let mut editor = Md3CodeEditor::new();
        editor.insert_text("fn main() {}");
        assert_eq!(editor.text(), "fn main() {}");
        assert_eq!(editor.cursor_col, 12);

        editor.backspace();
        assert_eq!(editor.text(), "fn main() {");
        assert_eq!(editor.cursor_col, 11);
    }

    #[test]
    fn test_code_editor_multiline_enter() {
        let mut editor = Md3CodeEditor::from_text("line1\nline2");
        assert_eq!(editor.lines.len(), 2);

        editor.cursor_line = 0;
        editor.cursor_col = 5;
        editor.insert_newline();

        assert_eq!(editor.lines.len(), 3);
        assert_eq!(editor.lines[0], "line1");
        assert_eq!(editor.lines[1], "");
        assert_eq!(editor.lines[2], "line2");
        assert_eq!(editor.cursor_line, 1);
        assert_eq!(editor.cursor_col, 0);
    }

    fn gutter_output(editor: &Md3CodeEditor) -> (usize, usize) {
        let theme = ThemeManager::default();
        let rect = LayoutRect::new(0.0, 0.0, 400.0, 200.0);
        let gutter_bg = theme.scheme().surface_container_low.to_linear_f32_rgba();
        let mut prims = Vec::new();
        editor.render(rect, rect, &theme, &mut prims);
        let mut texts = Vec::new();
        editor.render_text(rect, rect, &theme, &mut texts);
        (
            prims.iter().filter(|p| p.bg_color == gutter_bg).count(),
            texts.len(),
        )
    }

    #[test]
    fn line_numbers_default_on_and_toggle_hides_gutter() {
        let on = Md3CodeEditor::from_text("a\nb\nc");
        assert!(on.line_numbers());
        assert!(on.gutter_width() > 0.0);
        let (bg_on, texts_on) = gutter_output(&on);
        assert_eq!(bg_on, 1);

        let mut off = Md3CodeEditor::from_text("a\nb\nc").with_line_numbers(false);
        assert_eq!(off.gutter_width(), 0.0);
        let (bg_off, texts_off) = gutter_output(&off);
        assert_eq!(bg_off, 0);
        // One number per visible line disappears.
        assert_eq!(texts_on - texts_off, 3);

        off.set_line_numbers(true);
        assert_eq!(gutter_output(&off), (bg_on, texts_on));
    }

    #[test]
    fn hidden_gutter_drops_offset_from_ime_and_hit_testing() {
        let rect = LayoutRect::new(0.0, 0.0, 400.0, 200.0);
        let mut on = Md3CodeEditor::from_text("abcdef");
        let mut off = Md3CodeEditor::from_text("abcdef").with_line_numbers(false);
        on.is_focused = true;
        off.is_focused = true;
        let caret_on = on.ime_caret_area(rect).map(|r| r.x);
        let caret_off = off.ime_caret_area(rect).map(|r| r.x);
        assert_eq!(caret_off, Some(12.0));
        assert_eq!(caret_on, Some(12.0 + on.gutter_width()));
        // A click just past the padding lands on column 0 without the gutter.
        off.place_cursor_at(rect, 13.0, 10.0);
        assert_eq!(off.cursor_col, 0);
    }

    /// The earlier formulas (whole text), as a reference.
    fn reference_indices(editor: &Md3CodeEditor) -> (usize, std::ops::Range<usize>) {
        let focus = editor
            .lines
            .iter()
            .take(editor.cursor_line)
            .map(|line| iron_engine_core::text::grapheme_count(line) + 1)
            .sum::<usize>()
            + editor.lines.get(editor.cursor_line).map_or(0, |line| {
                editor
                    .cursor_col
                    .min(iron_engine_core::text::grapheme_count(line))
            });
        let anchor = editor
            .selection_anchor
            .unwrap_or(focus)
            .min(iron_engine_core::text::grapheme_count(&editor.text()));
        (focus, anchor.min(focus)..anchor.max(focus))
    }

    fn long_text(lines: usize) -> String {
        (0..lines)
            .map(|i| format!("linha {i}: ação e\u{301} 👍🏽"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The status bar queries cursor and selection on every key; in a
    /// 5,000-line document that counted every line on each
    /// call. Now the lines are counted once per edit.
    #[test]
    fn cursor_and_selection_queries_count_the_lines_once_per_edit() {
        let mut editor = Md3CodeEditor::from_text(&long_text(5_000));
        editor.cursor_line = 4_999;
        editor.cursor_col = 4;
        editor.selection_anchor = Some(10);
        editor.memo.counted_lines.set(0);
        for _ in 0..100 {
            assert_eq!(
                (editor.cursor_index(), editor.selected_range()),
                reference_indices(&editor)
            );
        }
        assert_eq!(editor.memo.counted_lines.get(), 5_000, "a single count");

        // An edit adjusts the cache only on the replaced line: neither the edit nor
        // the following queries recount the document.
        editor.selection_anchor = None;
        editor.memo.counted_lines.set(0);
        editor.insert_text("x");
        editor.selection_anchor = Some(10);
        for _ in 0..100 {
            assert_eq!(
                (editor.cursor_index(), editor.selected_range()),
                reference_indices(&editor)
            );
        }
        assert_eq!(editor.memo.counted_lines.get(), 1);

        // Moving the cursor is not an edit: nothing is counted.
        editor.memo.counted_lines.set(0);
        editor.cursor_line = 2_000;
        editor.cursor_col = 1;
        assert_eq!(
            (editor.cursor_index(), editor.selected_range()),
            reference_indices(&editor)
        );
        assert_eq!(editor.memo.counted_lines.get(), 0);
    }

    /// The indices match the old formulas after edits,
    /// undo, multi-line paste and direct changes to the public cursor and
    /// selection fields (which the core only sees on the next command).
    #[test]
    fn cached_indices_match_the_whole_text_formulas() {
        let mut editor = Md3CodeEditor::from_text(&long_text(40));
        let check = |editor: &Md3CodeEditor| {
            assert_eq!(
                (editor.cursor_index(), editor.selected_range()),
                reference_indices(editor)
            );
        };
        check(&editor);
        editor.cursor_line = 39;
        editor.cursor_col = 99;
        check(&editor);
        editor.insert_text("ü\nnova\nlinha e\u{301}");
        check(&editor);
        editor.selection_anchor = Some(3);
        check(&editor);
        editor.insert_newline();
        editor.backspace();
        check(&editor);
        assert!(editor.undo());
        check(&editor);
        // Change through the lines API, outside the history.
        editor.set_line(0, "👍🏽👍🏽 trocada");
        check(&editor);
        editor.insert_lines(usize::MAX, ["fim"]);
        editor.cursor_line = 41;
        editor.cursor_col = 2;
        editor.selection_anchor = Some(1_000_000);
        check(&editor);
        editor.cursor_line = 500;
        check(&editor);
        editor.insert_text("z");
        check(&editor);
        editor.remove_lines(3..10);
        check(&editor);
        editor.remove_lines(0..usize::MAX);
        check(&editor);
    }

    /// `undo()`/`redo()` and Ctrl+Z/Ctrl+Y act on the same core and give the
    /// same result (text, cursor, selection, scroll and history).
    #[test]
    fn undo_and_redo_methods_match_the_shortcuts() {
        fn key(code: u32, shift: bool) -> DomEvent {
            DomEvent::new(DomEventKind::KeyDown {
                key_code: code,
                shift,
                ctrl: true,
                alt: false,
            })
        }
        type State = (Vec<String>, usize, usize, Option<usize>, usize, bool, bool);
        fn state(e: &Md3CodeEditor) -> State {
            (
                e.lines.clone(),
                e.cursor_line,
                e.cursor_col,
                e.selection_anchor,
                e.scroll_line_offset,
                e.can_undo(),
                e.can_redo(),
            )
        }
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 200.0);
        let build = || {
            let mut e = Md3CodeEditor::from_text(&long_text(200));
            e.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
            e.handle_event(
                &DomEvent::new(DomEventKind::TextInput("início ".into())),
                rect,
            );
            // Ctrl+End: the next edit lands far from the first.
            e.handle_event(&key(35, false), rect);
            e.handle_event(&DomEvent::new(DomEventKind::TextInput(" fim".into())), rect);
            e.edit.clear_coalescing();
            e.handle_event(&DomEvent::new(DomEventKind::TextInput("!".into())), rect);
            e
        };
        let (mut by_key, mut by_call) = (build(), build());
        assert_eq!(state(&by_key), state(&by_call));
        for _ in 0..3 {
            let consumed = by_key.handle_event(&key(90, false), rect) == EventResponse::Consumed;
            assert_eq!(by_call.undo(), consumed);
            assert_eq!(state(&by_call), state(&by_key));
        }
        // The first edit was at the top: the scroll went back to it.
        assert_eq!(by_call.scroll_line_offset, 0);
        assert!(!by_call.can_undo() && !by_call.undo());
        for _ in 0..4 {
            let consumed = by_key.handle_event(&key(89, false), rect) == EventResponse::Consumed;
            assert_eq!(by_call.redo(), consumed);
            assert_eq!(state(&by_call), state(&by_key));
        }
        assert!(!by_call.can_redo());
        // Ctrl+Shift+Z also redoes through the same history.
        assert!(by_call.undo());
        by_key.handle_event(&key(90, false), rect);
        by_key.handle_event(&key(90, true), rect);
        assert!(by_call.redo());
        assert_eq!(state(&by_call), state(&by_key));
        // Read-only: nothing to do, through both paths.
        by_call.is_readonly = true;
        by_key.is_readonly = true;
        assert!(!by_call.undo());
        assert_eq!(
            by_key.handle_event(&key(90, false), rect),
            EventResponse::Ignored
        );
        assert_eq!(state(&by_call), state(&by_key));
    }

    /// Decision 5: after random edits (keys, paste, undo,
    /// redo and the line API, several between two frames), the highlighting that
    /// synchronizes only the replaced stretch equals the full recomputation, the
    /// mirror equals the core and the line starts match.
    #[test]
    fn incremental_frame_highlight_equals_full_recompute() {
        use iron_text::syntax::{Language, SyntaxCache};
        let hl = Language::Rust;
        let mut editor = Md3CodeEditor::from_text(&long_text(60)).with_language(Language::Rust);
        let pieces = ["/*", "*/", "\"", "x", "\n", "// c", "a\n/* b\nc"];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        for step in 0..400 {
            for _ in 0..=next(3) {
                let len = editor.lines().len();
                editor.cursor_line = next(len);
                editor.cursor_col = next(30);
                match next(9) {
                    0..=2 => editor.insert_text(pieces[next(pieces.len())]),
                    3 => editor.backspace(),
                    4 => {
                        editor.undo();
                    }
                    5 => {
                        editor.redo();
                    }
                    6 => editor.set_line(next(len), pieces[next(pieces.len())]),
                    7 => editor.insert_lines(next(len + 1), ["*/ q", "w"]),
                    _ => {
                        let at = next(len);
                        editor.remove_lines(at..at + 1 + next(3));
                    }
                }
            }
            let n = editor.lines().len();
            let upto = if step % 4 == 0 { next(n) } else { n };
            editor
                .syntax
                .highlight(&editor.lines, upto, hl.highlighter());
            let mut full = SyntaxCache::new();
            full.highlight(editor.lines(), n, hl.highlighter());
            for i in 0..upto {
                assert_eq!(
                    editor.syntax.0.borrow().tokens(i),
                    full.tokens(i),
                    "step {step} line {i}"
                );
            }
            assert_eq!(editor.lines.as_slice(), editor.edit.lines());
            let cached = editor.with_line_starts(<[usize]>::to_vec);
            assert_eq!(cached, editor.memo.starts_of(&editor.lines));
        }
    }

    /// Decision 5: the line API replaces only the requested range (the mirror gets
    /// only it), splits text with `\n`, never leaves the document empty, advances
    /// the revision and undo returns to the text from before the replacement.
    #[test]
    fn line_api_copies_only_the_range_and_keeps_undo() {
        let mut editor = Md3CodeEditor::from_text(&long_text(5_000));
        let original = editor.text();
        editor.cursor_line = 100;
        editor.insert_text("abc");
        let rev = editor.revision();
        editor.memo.copied_lines.set(0);
        editor.replace_lines(2_000..2_002, ["um\r\ndois", "três"]);
        assert_eq!(editor.memo.copied_lines.get(), 3);
        assert_eq!(&editor.lines()[2_000..2_003], ["um", "dois", "três"]);
        assert_eq!(editor.lines().len(), 5_001);
        assert_ne!(editor.revision(), rev);
        // Like any outside replacement: undo returns to the state before the
        // last edit (the same as a direct write to `lines` did).
        assert!(editor.undo());
        assert_eq!(editor.text(), original);
        assert!(editor.redo());
        assert_eq!(editor.lines()[2_001], "dois");
        assert!(editor.lines()[100].contains("abc"));
        editor.set_text("x\ny");
        assert_eq!(editor.lines(), ["x", "y"]);
        editor.remove_lines(0..9);
        assert_eq!(editor.lines(), [""]);
        editor.set_line(5, "fora");
        assert_eq!(editor.lines(), [""]);
        editor.set_lines(Vec::<String>::new());
        assert_eq!(editor.lines(), [""]);
        assert_eq!(editor.lines.as_slice(), editor.edit.lines());
    }

    /// On every key, the `lines` mirror receives only the lines the
    /// core replaced (before: the whole document cloned); since decision 5
    /// the document is also no longer compared on every command.
    #[test]
    fn each_keystroke_copies_only_the_changed_lines_to_the_mirror() {
        let mut editor = Md3CodeEditor::from_text(&long_text(5_000));
        editor.cursor_line = 4_999;
        editor.cursor_col = 3;
        editor.memo.copied_lines.set(0);
        for c in "abcdefghij".chars() {
            editor.insert_text(&c.to_string());
        }
        assert_eq!(editor.memo.copied_lines.get(), 10, "one line per key");
        // Pasting three lines copies the three.
        editor.memo.copied_lines.set(0);
        editor.insert_text("um\ndois\ntrês");
        assert_eq!(editor.memo.copied_lines.get(), 3);
        // Enter copies the two halves; Backspace, the joined line.
        editor.memo.copied_lines.set(0);
        editor.cursor_line = 10;
        editor.insert_newline();
        editor.backspace();
        assert_eq!(editor.memo.copied_lines.get(), 2 + 1);
        assert_eq!(editor.lines.as_slice(), editor.edit.lines());
    }

    /// Decision 5: changes through the line API (outside the history) count: the
    /// next key edits the changed text, and undo returns to it.
    #[test]
    fn line_api_edits_are_honored_and_undo_returns_to_them() {
        let mut editor = Md3CodeEditor::from_text(&long_text(50));
        editor.cursor_line = 10;
        editor.cursor_col = 0;
        editor.insert_text("a");
        editor.set_line(10, "à mão");
        editor.insert_lines(usize::MAX, ["nova"]);
        editor.cursor_col = 5;
        editor.insert_text("!");
        assert_eq!(editor.lines()[10], "à mão!");
        assert_eq!(editor.lines().last().map(String::as_str), Some("nova"));
        assert_eq!(editor.lines.as_slice(), editor.edit.lines());
        // Same length: also passes.
        let first = editor.lines()[0].replacen('l', "L", 1);
        editor.set_line(0, &first);
        editor.cursor_line = 0;
        editor.cursor_col = 0;
        editor.insert_text("#");
        assert!(editor.lines[0].starts_with("#Linha 0"));
        assert!(editor.undo());
        assert!(editor.lines[0].starts_with("Linha 0"));
        assert_eq!(editor.lines[10], "à mão!");
        assert_eq!(editor.lines.len(), 51);
        assert_eq!(editor.lines.as_slice(), editor.edit.lines());
    }

    /// Undo and redo replace only the lines of the step (the history
    /// stores those lines, not the whole text), and the `lines` mirror
    /// receives only them.
    #[test]
    fn undo_and_redo_copy_only_the_changed_lines() {
        let mut editor = Md3CodeEditor::from_text(&long_text(5_000));
        editor.cursor_line = 2_500;
        editor.cursor_col = 2;
        editor.insert_text("abc");
        editor.insert_newline();
        let edited = editor.lines.clone();
        editor.memo.copied_lines.set(0);
        assert!(editor.undo());
        assert!(editor.undo());
        assert_eq!(editor.lines[2_500], "linha 2500: ação e\u{301} 👍🏽");
        assert!(editor.redo());
        assert!(editor.redo());
        assert_eq!(editor.lines, edited);
        // 1 + 1 lines on undo, 1 + 2 on redo.
        assert_eq!(editor.memo.copied_lines.get(), 5);
        assert!(editor.edit.history_bytes() < 200);
    }

    /// The start cache adjusted on every edit (without recounting) equals the
    /// one recounted from scratch after typing, breaking lines, deleting while joining lines,
    /// multi-line paste, undo and redo.
    #[test]
    fn patched_line_starts_match_a_full_recount() {
        let mut editor = Md3CodeEditor::from_text(&long_text(200));
        let check = |editor: &Md3CodeEditor| {
            let cached = editor.with_line_starts(<[usize]>::to_vec);
            assert_eq!(cached, editor.memo.starts_of(&editor.lines));
            assert_eq!(
                (editor.cursor_index(), editor.selected_range()),
                reference_indices(editor)
            );
        };
        editor.cursor_line = 100;
        editor.cursor_col = 3;
        check(&editor);
        editor.insert_text("é👍🏽");
        check(&editor);
        editor.insert_newline();
        check(&editor);
        editor.cursor_col = 0;
        editor.backspace();
        check(&editor);
        editor.backspace();
        check(&editor);
        editor.insert_whole("a\nbb\nccc".to_owned());
        check(&editor);
        assert!(editor.undo());
        check(&editor);
        assert!(editor.undo());
        check(&editor);
        assert!(editor.redo());
        check(&editor);
        editor.cursor_line = 0;
        editor.cursor_col = 0;
        editor.backspace();
        check(&editor);
        editor.cursor_line = editor.lines.len() - 1;
        editor.cursor_col = 999;
        editor.insert_newline();
        check(&editor);
    }

    /// Probe (ignored): cost per key in a large document, separating the
    /// core (insert) from what the frame pays afterwards (line starts and
    /// incremental highlighting). `cargo test -p iron-components --release --lib
    /// keystroke_cost_probe -- --ignored --nocapture`.
    #[test]
    #[ignore = "measurement: run with --release -- --ignored --nocapture"]
    fn keystroke_cost_probe() {
        use iron_text::syntax::Language;
        for n in [10_000usize, 100_000] {
            let text: String = (0..n)
                .map(|i| format!("fn f{i}() {{ let x = \"s\"; }} // c\n"))
                .collect();
            let mut editor = Md3CodeEditor::from_text(&text).with_language(Language::Rust);
            editor.cursor_line = n / 2;
            let hl = Language::Rust;
            editor.syntax.highlight(&editor.lines, n, hl.highlighter());
            let keys = 200u32;
            let (mut t_ins, mut t_idx, mut t_hl) = (0u128, 0u128, 0u128);
            let mut samples = Vec::new();
            for _ in 0..keys {
                let t = std::time::Instant::now();
                editor.insert_text("a");
                t_ins += t.elapsed().as_nanos();
                let t2 = std::time::Instant::now();
                std::hint::black_box(editor.cursor_index());
                t_idx += t2.elapsed().as_nanos();
                let t3 = std::time::Instant::now();
                let end = (n / 2 + 40).min(editor.lines.len());
                // The same path as the frame (`paint`).
                editor
                    .syntax
                    .highlight(&editor.lines, end, hl.highlighter());
                t_hl += t3.elapsed().as_nanos();
                samples.push(format!("{:.4}", t.elapsed().as_secs_f64() * 1000.0));
            }
            let k = u128::from(keys) * 1000;
            println!(
                "lines={n:>7} insert={:>6}us cursor_index={:>6}us highlight={:>6}us (per key)",
                t_ins / k,
                t_idx / k,
                t_hl / k
            );
            // Samples (ms per key + cursor query) in the format of
            // `iron-bench compare`, appended to the `PROBE_SAMPLES` file.
            if let Ok(path) = std::env::var("PROBE_SAMPLES") {
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(file, "tecla_{n}\t{}", samples.join(" "));
                }
            }
        }
    }
}

/// Cost of Ctrl+C on a small selection and of one typed key
/// in the middle of a large text. Measure with
/// `cargo test --release -p iron-components-document --lib r62_x27 -- --nocapture`.
#[cfg(test)]
mod r62_x27_cost {
    use super::*;

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    fn big_text(lines: usize) -> String {
        (0..lines)
            .map(|i| format!("linha {i}: texto de exemplo"))
            .collect::<Vec<_>>()
            .join("\n")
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

    /// Puts the cursor at `line:0` and selects the first `len` graphemes of it.
    fn select_start_of_line(editor: &mut Md3CodeEditor, line: usize, len: usize) {
        editor.selection_anchor = None;
        editor.cursor_line = line;
        editor.cursor_col = 0;
        let start = editor.cursor_index();
        editor.cursor_col = len;
        editor.selection_anchor = Some(start);
    }

    /// Prints the numbers; with `IRON_TIME_BUDGETS` it also holds the key at 1M
    /// lines and the accessibility node at 100k lines to a budget.
    #[test]
    #[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
    fn r62_x27_bench_copy_and_keystroke_at_scale() {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let mut key_1m_us = 0u128;
        let mut access_100k_us = 0u128;
        for lines in [100_000usize, 1_000_000] {
            let start = std::time::Instant::now();
            let mut editor = Md3CodeEditor::from_text(&big_text(lines));
            let build_ms = start.elapsed().as_millis();
            editor.is_focused = true;

            select_start_of_line(&mut editor, lines / 2, 5);
            let copy_ns = measure(|| {
                std::hint::black_box(editor.selected_text());
            });

            editor.selection_anchor = None;
            let key_ns = measure(|| {
                editor.handle_event(&DomEvent::new(DomEventKind::TextInput("a".into())), rect);
            });

            // The accessibility node shapes every line (about 3 s at 1M lines),
            // so it is measured at 100k only; the 1M figure is in the report.
            let access = if lines <= 100_000 {
                let ns = measure(|| {
                    std::hint::black_box(editor.accessibility_node(rect));
                });
                access_100k_us = ns / 1_000;
                format!("{}us", ns / 1_000)
            } else {
                "nao_medido_aqui".to_owned()
            };

            if lines == 1_000_000 {
                key_1m_us = key_ns / 1_000;
            }
            println!(
                "editor lines={lines} build={build_ms}ms ctrl_c_selection_5={copy_ns}ns \
                 key_in_middle={}us accessibility={access}",
                key_ns / 1_000
            );
        }
        if time_budgets() {
            // About 226 us (key at 1M lines) and 1.2 ms (accessibility node at
            // 100k lines) (release, Windows); the limit leaves room for a slower run.
            assert!(key_1m_us < 600, "key at 1M lines: {key_1m_us} us");
            assert!(
                access_100k_us < 3_000,
                "accessibility node at 100k lines: {access_100k_us} us"
            );
        }
    }

    /// Copying a small selection must not join the whole document.
    #[test]
    fn r62_x27_copy_of_small_selection_does_not_join_the_document() {
        let mut editor = Md3CodeEditor::from_text(&big_text(5_000));
        select_start_of_line(&mut editor, 2_500, 5);
        let before = editor.text_builds();
        assert_eq!(editor.selected_text().as_deref(), Some("linha"));
        assert_eq!(
            editor.text_builds(),
            before,
            "copying a small selection does not build the whole text"
        );
    }

    /// Guard: a selection across line breaks copies the exact text.
    #[test]
    fn r62_x27_copy_across_lines_matches_the_text() {
        let mut editor = Md3CodeEditor::from_text(&big_text(5_000));
        select_start_of_line(&mut editor, 2_500, 0);
        editor.cursor_line = 2_502;
        editor.cursor_col = 3;
        assert_eq!(
            editor.selected_text().as_deref(),
            Some("linha 2500: texto de exemplo\nlinha 2501: texto de exemplo\nlin")
        );
    }
}

/// Publishing the accessibility node lays out only the lines on
/// screen, not every line of the document (0.7 s with 100k lines before the fix).
#[cfg(test)]
mod r67_access_visible_lines {
    use super::*;

    /// The wall-clock budgets run only when `IRON_TIME_BUDGETS` is set (the
    /// battery sets it, alone and in release).
    fn time_budgets() -> bool {
        std::env::var_os("IRON_TIME_BUDGETS").is_some()
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn editor(lines: usize) -> Md3CodeEditor {
        let text = (0..lines)
            .map(|i| format!("linha {i} ação"))
            .collect::<Vec<_>>()
            .join("\n");
        Md3CodeEditor::from_text(&text)
    }

    #[test]
    fn r67_access_node_lays_out_only_visible_lines() -> Result<(), String> {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let mut editor = editor(5_000);
        editor.scroll_line_offset = 2_000;
        editor.cursor_line = 2_003;
        editor.cursor_col = 2;
        let focus = editor.cursor_index();
        editor.selection_anchor = Some(focus - 20);
        let node = editor.accessibility_node(rect).ok_or("no node")?;
        let text = node.text.ok_or("no text")?;
        let visible = (rect.height / editor.resolved_line_height()).ceil() as usize + 2;
        if text.geometry.len() > visible {
            return Err(format!(
                "laid out {} lines for {visible} visible",
                text.geometry.len()
            ));
        }
        if (text.anchor, text.focus) != (focus - 20, focus) {
            return Err(format!("selection {} {}", text.anchor, text.focus));
        }
        // Every fragment sits at its true offset in the whole text.
        let all: Vec<char> = editor.text().chars().collect();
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
        // The caret line is among the published lines.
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
            let mut editor = editor(lines);
            editor.scroll_line_offset = lines / 2;
            editor.cursor_line = lines / 2;
            let mut times = Vec::new();
            for _ in 0..5 {
                let start = std::time::Instant::now();
                std::hint::black_box(editor.accessibility_node(rect));
                times.push(start.elapsed().as_micros());
            }
            times.sort_unstable();
            at_1m_us = times[2];
            println!("editor lines={lines} accessibility_median={}us", times[2]);
        }
        if time_budgets() {
            // About 14 ms (release, Windows); the limit leaves room for a slower run.
            assert!(
                at_1m_us < 36_000,
                "accessibility node at 1M lines: {at_1m_us} us"
            );
        }
    }
}

#[cfg(test)]
mod r79_contrast {
    use super::*;

    /// WCAG ratio of `fg` (with alpha) over `bg`, both linear, as the
    /// inspector's auditor measures the drawn frame.
    fn contrast_ratio(fg: [f32; 4], bg: [f32; 3]) -> f32 {
        let a = fg[3].clamp(0.0, 1.0);
        let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let top = [
            fg[0] * a + bg[0] * (1.0 - a),
            fg[1] * a + bg[1] * (1.0 - a),
            fg[2] * a + bg[2] * (1.0 - a),
        ];
        let (x, y) = (lum(top), lum(bg));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    fn rgb(c: md3_design::color::Argb) -> [f32; 3] {
        let l = c.to_linear_f32_rgba();
        [l[0], l[1], l[2]]
    }

    /// The gutter numbers and the plain-text comments were painted
    /// with alpha over their background. The GPU blends in linear space, so
    /// the number read 2.08:1 in the app; every piece must reach 4.5:1.
    #[test]
    fn gutter_numbers_and_plain_comments_keep_contrast() {
        for dark in [false, true] {
            let mut theme = ThemeManager::default();
            theme.set_dark_mode(dark);
            let s = theme.scheme();
            let mut editor = Md3CodeEditor::from_text("// nota\nlet a = 1;\nb\nc");
            editor.cursor_line = 1;
            let rect = LayoutRect::new(0.0, 0.0, 400.0, 200.0);
            let gutter_w = editor.gutter_width();
            let mut texts = Vec::new();
            editor.render_text(rect, rect, &theme, &mut texts);
            let mut numbers = 0;
            let mut comments = 0;
            for cmd in &texts {
                let (bg, what) = if cmd.text.chars().all(|c| c.is_ascii_digit()) {
                    numbers += 1;
                    (rgb(s.surface_container_low), "number")
                } else if cmd.text.starts_with("//") {
                    comments += 1;
                    (rgb(s.surface_container_lowest), "comment")
                } else {
                    continue;
                };
                let ratio = contrast_ratio(cmd.color, bg);
                assert!(
                    ratio >= 4.5,
                    "{what} {:?} (dark={dark}, gutter {gutter_w}) reads {ratio:.2}:1",
                    cmd.text
                );
            }
            assert_eq!(numbers, 4, "one number per line");
            assert_eq!(comments, 1, "the comment line");
        }
    }

    // ------------------------------------------------- stage 9: extras

    fn keydown(code: u32, shift: bool) -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: code,
            shift,
            ctrl: false,
            alt: false,
        })
    }

    fn focused(text: &str) -> (Md3CodeEditor, LayoutRect) {
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 200.0);
        let mut editor = Md3CodeEditor::from_text(text);
        editor.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        (editor, rect)
    }

    /// `with_on_change` hears user edits (typing, Tab, paste-like input,
    /// undo by key) and never programmatic ones.
    #[test]
    fn on_change_follows_user_edits_only() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 200.0);
        let log = seen.clone();
        let mut editor = Md3CodeEditor::from_text("ab")
            .with_on_change(move |text| log.borrow_mut().push(text.to_owned()));
        editor.set_text("xy");
        editor.insert_text("!");
        editor.set_line(0, "a");
        editor.undo();
        assert!(seen.borrow().is_empty(), "programmatic changes stay silent");
        editor.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        editor.handle_event(&DomEvent::new(DomEventKind::TextInput("z".into())), rect);
        editor.handle_event(&keydown(vk::Tab, false), rect);
        // A caret move changes no text.
        editor.handle_event(&keydown(vk::ArrowLeft, false), rect);
        let z = DomEvent::new(DomEventKind::KeyDown {
            key_code: vk::Z,
            shift: false,
            ctrl: true,
            alt: false,
        });
        editor.handle_event(&z, rect);
        let seen = seen.borrow();
        assert_eq!(seen.len(), 3, "typing, Tab and undo: {seen:?}");
        let text = editor.text();
        assert_eq!(seen.last(), Some(&text), "the callback gets the new text");
        assert_eq!(
            seen.first(),
            Some(&text),
            "undo by key returned to the typed text"
        );
        assert_ne!(seen.get(1), Some(&text), "Tab changed it in between");
    }

    /// Tab without a selection pads to the next tab stop; Shift+Tab
    /// outdents the line; the tab size sets both.
    #[test]
    fn tab_pads_to_the_next_stop_and_shift_tab_outdents() {
        let (mut editor, rect) = focused("ab");
        editor.set_tab_size(4);
        editor.cursor_col = 1;
        editor.handle_event(&keydown(vk::Tab, false), rect);
        assert_eq!(editor.text(), "a   b", "three spaces reach column 4");
        assert_eq!(editor.cursor_col, 4);
        editor.handle_event(&keydown(vk::Tab, false), rect);
        assert_eq!(editor.text(), "a       b");
        editor.handle_event(&keydown(vk::Tab, true), rect);
        assert_eq!(editor.text(), "a       b", "no leading spaces: nothing");
        let (mut editor, rect) = focused("      x");
        editor.set_tab_size(2);
        editor.cursor_col = 7;
        editor.handle_event(&keydown(vk::Tab, true), rect);
        assert_eq!(editor.text(), "    x", "outdents by the tab size");
        assert_eq!(editor.cursor_col, 5, "the caret follows its text");
        assert_eq!(Md3CodeEditor::new().with_tab_size(0).tab_size(), 1);
        assert_eq!(
            Md3CodeEditor::new().with_tab_size(200).tab_size(),
            MAX_TAB_SIZE
        );
    }

    /// With a selection, Tab and Shift+Tab act on every selected line, keep
    /// the selection, and undo in one step.
    #[test]
    fn tab_with_a_selection_indents_every_line_in_one_step() {
        let (mut editor, rect) = focused("a\nb\n\tc\nd");
        editor.set_tab_size(2);
        // Select from the middle of line 0 to the start of line 3.
        editor.run(EditCommand::SetSelection {
            anchor: 1,
            focus: 7,
        });
        editor.handle_event(&keydown(vk::Tab, false), rect);
        assert_eq!(
            editor.text(),
            "  a\n  b\n  \tc\nd",
            "line 3 starts the end: left out"
        );
        assert_eq!(
            editor.selected_text().as_deref(),
            Some("\n  b\n  \tc\n"),
            "the same lines stay selected"
        );
        editor.handle_event(&keydown(vk::Tab, true), rect);
        editor.handle_event(&keydown(vk::Tab, true), rect);
        assert_eq!(
            editor.text(),
            "a\nb\nc\nd",
            "spaces, then the tab character"
        );
        assert!(editor.undo());
        assert!(editor.undo());
        assert_eq!(editor.text(), "  a\n  b\n  \tc\nd", "each Tab is one step");
        assert!(editor.undo());
        assert_eq!(editor.text(), "a\nb\n\tc\nd");
    }

    /// Tab stays in the editor while editing; Escape leaves the editing
    /// and Tab moves on; a read-only editor never keeps Tab.
    #[test]
    fn escape_then_tab_leaves_the_editor() {
        let (mut editor, rect) = focused("x");
        assert!(editor.wants_tab(), "editing keeps Tab");
        editor.handle_event(&keydown(27, false), rect);
        assert!(!editor.wants_tab(), "after Escape, Tab moves the focus");
        let (mut readonly, rect) = focused("x");
        readonly.is_readonly = true;
        assert!(!readonly.wants_tab());
        assert_eq!(
            readonly.handle_event(&keydown(vk::Tab, false), rect),
            EventResponse::Ignored
        );
        assert_eq!(readonly.text(), "x");
    }

    /// Soft wrap: a long line paints in several rows, numbered once, and
    /// each row draws its own piece of the line.
    #[test]
    fn word_wrap_numbers_only_the_first_row() {
        let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
        let editor = Md3CodeEditor::from_text(&format!("{long}\nshort"))
            .with_word_wrap(true)
            .with_language(iron_text::syntax::Language::Rust);
        let theme = ThemeManager::default();
        let rect = LayoutRect::new(0.0, 0.0, 220.0, 300.0);
        let mut prims = Vec::new();
        editor.render(rect, rect, &theme, &mut prims);
        let mut texts = Vec::new();
        editor.render_text(rect, rect, &theme, &mut texts);
        let rows = editor.row_count();
        assert!(rows > 2, "the long line wraps: {rows} rows");
        let numbers: Vec<&str> = texts
            .iter()
            .map(|t| t.text.as_str())
            .filter(|t| t.parse::<usize>().is_ok())
            .collect();
        assert_eq!(numbers, ["1", "2"], "one number per logical line");
        let code_x = editor.gutter_width() + 12.0;
        let line_h = editor.resolved_line_height();
        let ys: std::collections::BTreeSet<i32> = texts
            .iter()
            .filter(|t| t.text.contains("alpha") || t.text.contains("lambda"))
            .map(|t| (t.baseline_y / line_h) as i32)
            .collect();
        assert_eq!(
            ys.len(),
            2,
            "the first and last words are on different rows"
        );
        assert!(
            texts.iter().all(|t| t.text.parse::<usize>().is_ok()
                || t.x >= code_x - 0.5 && t.x < rect.width),
            "no row is drawn past the column"
        );
        let off = Md3CodeEditor::from_text(long);
        assert_eq!(off.row_count(), 1, "without the wrap, one row per line");
    }

    /// With the soft wrap, Down moves to the next visual row of the same
    /// line, and a click on a lower row lands in it.
    #[test]
    fn word_wrap_moves_and_hits_by_visual_rows() {
        let long = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
        let rect = LayoutRect::new(0.0, 0.0, 220.0, 300.0);
        let mut editor = Md3CodeEditor::from_text(long).with_word_wrap(true);
        editor.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        editor.handle_event(&keydown(vk::ArrowDown, false), rect);
        assert_eq!(editor.cursor_line, 0, "still the same logical line");
        assert!(editor.cursor_col > 0, "on the second row");
        assert_eq!(editor.caret_row(), 1);
        let line_h = editor.resolved_line_height();
        let y = rect.y + 4.0 + 2.5 * line_h;
        editor.handle_event(
            &DomEvent::pointer_down(editor.gutter_width() + 14.0, y, 0),
            rect,
        );
        assert_eq!(editor.caret_row(), 2, "the click lands on the third row");
        assert!(editor
            .ime_caret_area(rect)
            .is_some_and(|r| (r.y - (4.0 + 2.0 * line_h)).abs() < 0.5));
    }

    /// With the soft wrap, a keystroke re-wraps the line it changed, not the
    /// whole document.
    #[test]
    fn word_wrap_rewraps_only_the_edited_lines() {
        let text: Vec<String> = (0..200)
            .map(|i| format!("line {i} alpha beta gamma delta epsilon zeta eta theta"))
            .collect();
        let rect = LayoutRect::new(0.0, 0.0, 220.0, 300.0);
        let mut editor = Md3CodeEditor::from_text(&text.join("\n")).with_word_wrap(true);
        editor.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        let rows = editor.row_count();
        assert!(rows > 200, "the lines wrap: {rows} rows");
        editor.memo.rows.borrow_mut().wrapped_lines = 0;
        editor.insert_text("x");
        let after = editor.row_count();
        assert_eq!(editor.memo.rows.borrow().wrapped_lines, 1, "one line");
        assert!(after >= rows);
        // A line break replaces one line with two.
        editor.memo.rows.borrow_mut().wrapped_lines = 0;
        editor.insert_text("\n");
        let _ = editor.row_count();
        assert_eq!(editor.memo.rows.borrow().wrapped_lines, 2);
        // The rows match a full wrap of the new text.
        let mut full = Vec::new();
        crate::text_area::build_rows(
            &editor.lines,
            editor.resolved_font_size(),
            editor.memo.wrap_width.get(),
            &mut full,
        );
        let cached = editor.with_rows(<[VisualRow]>::to_vec);
        assert_eq!(cached, full);
    }
}
