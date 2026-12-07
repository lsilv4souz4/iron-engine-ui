//! Find and replace bar of the document editor (`Md3DocumentEditor`).
//!
//! The bar is not a widget: it is a plain struct that the editor owns, paints and
//! forwards pointer and keyboard events to. All drawing and all
//! hit tests use the same geometry ([`geometry`]), so what is
//! painted and what responds to a click never diverge.
//!
//! Layout (dp, starting from `bar`):
//! - Row 1: search field (takes the remaining space), status ("2 of 5"),
//!   option chips "Aa" (case) and "ab" (whole word), buttons
//!   "↑" (previous), "↓" (next) and "✕" (close).
//! - Row 2 (only with `replace`): replacement field and the buttons
//!   "Substituir" and "Substituir tudo".

use crate::document::model::FindOptions;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::UiStrings;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::grapheme_clusters;
use iron_engine_core::text::layout::TextLayout;

/// Which bar field has the keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FindField {
    #[default]
    None,
    Query,
    Replace,
}

/// Action resulting from a click, key or text input on the bar.
///
/// The bar does not close itself: `Close` is up to the editor, which calls
/// [`FindBar::close`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FindAction {
    None,
    QueryChanged,
    Next,
    Previous,
    ReplaceOne,
    ReplaceAll,
    Close,
    OptionsChanged,
}

/// State of the find and replace bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct FindBar {
    /// The bar is visible.
    pub open: bool,
    /// The replace row is visible.
    pub replace: bool,
    pub query: String,
    pub replacement: String,
    pub focus: FindField,
    pub options: FindOptions,
    /// Index of the current match (set by the editor).
    pub current: Option<usize>,
    /// Number of matches (set by the editor).
    pub count: usize,
    /// The focused field's whole text is selected: the next typed or pasted
    /// text replaces it, and Ctrl+X or Ctrl+C take it.
    pub all_selected: bool,
    /// IME composition in the query: drawn after its text, not yet in it.
    pub preedit: Option<String>,
    /// Earlier states of the two fields, the most recent last (Ctrl+Z).
    pub undo_steps: Vec<FieldState>,
    /// States taken back by Ctrl+Z, the most recent last (Ctrl+Y).
    pub redo_steps: Vec<FieldState>,
}

/// Text of both fields at one moment, for undo and redo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FieldState {
    pub query: String,
    pub replacement: String,
}

/// Number of edits that Ctrl+Z can take back in the bar.
const HISTORY: usize = 200;

/// Height of each row of the bar, in dp.
const ROW: f32 = 48.0;
/// Internal horizontal spacing, in dp.
const PAD: f32 = 12.0;
/// Height of the fields and buttons, in dp.
const FIELD_H: f32 = 36.0;
/// Side of the chips and icon buttons, in dp.
const BTN: f32 = 36.0;
/// Width of the text buttons of the replace row, in dp.
const TEXT_BTN_W: f32 = 120.0;
/// Space between elements of the same row, in dp.
const GAP: f32 = 8.0;
/// Smaller space between neighboring buttons, in dp.
const GAP_S: f32 = 4.0;
/// Fixed width of the status text ("2 of 5"), in dp.
const STATUS_W: f32 = 110.0;
/// Internal space to the left of the text of the fields, in dp.
const FIELD_PAD: f32 = 12.0;
/// Width of the cursor (caret), in dp.
const CARET_W: f32 = 2.0;

/// Rectangles of all elements of the bar, computed from `bar`.
#[derive(Debug, Clone, Copy)]
struct Geometry {
    query: LayoutRect,
    status: LayoutRect,
    case_chip: LayoutRect,
    word_chip: LayoutRect,
    prev: LayoutRect,
    next: LayoutRect,
    close: LayoutRect,
    replacement: LayoutRect,
    replace_one: LayoutRect,
    replace_all: LayoutRect,
}

/// Single geometry used by painting and by click hit testing.
fn geometry(bar: LayoutRect) -> Geometry {
    let y1 = bar.y + (ROW - FIELD_H) / 2.0;
    let y2 = bar.y + ROW + (ROW - FIELD_H) / 2.0;
    let right = bar.x + bar.width - PAD;

    let close_x = right - BTN;
    let next_x = close_x - GAP_S - BTN;
    let prev_x = next_x - GAP_S - BTN;
    let word_x = prev_x - GAP - BTN;
    let case_x = word_x - GAP_S - BTN;
    let status_x = case_x - GAP - STATUS_W;
    let query_x = bar.x + PAD;
    let query_w = (status_x - GAP - query_x).max(0.0);

    let all_x = right - TEXT_BTN_W;
    let one_x = all_x - GAP - TEXT_BTN_W;
    let rep_x = bar.x + PAD;
    let rep_w = (one_x - GAP - rep_x).max(0.0);

    Geometry {
        query: LayoutRect::new(query_x, y1, query_w, FIELD_H),
        status: LayoutRect::new(status_x, y1, STATUS_W, FIELD_H),
        case_chip: LayoutRect::new(case_x, y1, BTN, BTN),
        word_chip: LayoutRect::new(word_x, y1, BTN, BTN),
        prev: LayoutRect::new(prev_x, y1, BTN, BTN),
        next: LayoutRect::new(next_x, y1, BTN, BTN),
        close: LayoutRect::new(close_x, y1, BTN, BTN),
        replacement: LayoutRect::new(rep_x, y2, rep_w, FIELD_H),
        replace_one: LayoutRect::new(one_x, y2, TEXT_BTN_W, FIELD_H),
        replace_all: LayoutRect::new(all_x, y2, TEXT_BTN_W, FIELD_H),
    }
}

/// Filled rectangle without rounded corners.
fn rect(bounds: LayoutRect, clip: LayoutRect, color: [f32; 4]) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: bounds.to_array(),
        clip_bounds: clip.to_array(),
        bg_color: color,
        ..Default::default()
    }
}

/// Filled rectangle with rounded corners of radius `radius`.
fn rounded(
    bounds: LayoutRect,
    clip: LayoutRect,
    color: [f32; 4],
    radius: f32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        corner_radii: [radius; 4],
        ..rect(bounds, clip, color)
    }
}

/// 1 dp outline (no fill) with rounded corners.
fn outlined(
    bounds: LayoutRect,
    clip: LayoutRect,
    border: [f32; 4],
    radius: f32,
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        corner_radii: [radius; 4],
        border_color: border,
        notch_data: [0.0, 0.0, 1.0, 0.0],
        ..rect(bounds, clip, [0.0; 4])
    }
}

/// Width of a text with the typography style already applied.
fn text_width(text: &str, style: &TypeStyle) -> f32 {
    TextLayout::shape_styled(text, style).width
}

/// Baseline to vertically center a text in `rect`.
fn baseline(rect: LayoutRect, style: &TypeStyle) -> f32 {
    rect.y + rect.height / 2.0 + baseline_offset(style.size)
}

/// Starting X of a field's text. When the field has focus, the text scrolls
/// to the left so that the cursor at the end stays visible.
fn field_text_x(field: LayoutRect, text_w: f32, focused: bool) -> f32 {
    let inner = (field.width - 2.0 * FIELD_PAD).max(0.0);
    let scroll = if focused {
        (text_w + CARET_W - inner).max(0.0)
    } else {
        0.0
    };
    field.x + FIELD_PAD - scroll
}

/// Style of the fields' text. Painting rectangles (`render`) does not receive
/// the metrics, so the cursor uses the `UiMetrics` default.
fn default_body_style() -> TypeStyle {
    UiMetrics::default().type_style(TypeRole::BodyMedium)
}

/// Removes the last grapheme of `s` (no `unwrap`, no indexing).
fn pop_grapheme(s: &mut String) {
    let cut = grapheme_clusters(s).last().map(|g| g.len());
    if let Some(n) = cut {
        let len = s.len() - n;
        s.truncate(len);
    }
}

/// Keeps only characters that can be typed into a single-line field.
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

#[cfg(test)]
impl FindBar {
    /// Height of the one-row bar, in dp (used only by tests).
    pub(crate) const ROW: f32 = ROW;
}

impl FindBar {
    /// Height taken by the bar: 0 when closed, one row, or two with replace.
    pub(crate) fn height(&self) -> f32 {
        if !self.open {
            0.0
        } else if self.replace {
            2.0 * ROW
        } else {
            ROW
        }
    }

    /// Opens the bar (find only, or with the replace row) and focuses the search.
    pub(crate) fn open(&mut self, with_replace: bool) {
        self.open = true;
        self.replace = with_replace;
        self.focus = FindField::Query;
        self.reset_edit_state();
    }

    /// Closes the bar. Keeps the search text for the next opening.
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.focus = FindField::None;
        self.reset_edit_state();
    }

    /// Drops the selection, the composition and the undo history of a session.
    fn reset_edit_state(&mut self) {
        self.all_selected = false;
        self.preedit = None;
        self.undo_steps.clear();
        self.redo_steps.clear();
    }

    /// Text of the focused field, if a field has the focus.
    fn focused_text_mut(&mut self) -> Option<&mut String> {
        match self.focus {
            FindField::Query => Some(&mut self.query),
            FindField::Replace => Some(&mut self.replacement),
            FindField::None => None,
        }
    }

    /// Both fields as they are now.
    fn state(&self) -> FieldState {
        FieldState {
            query: self.query.clone(),
            replacement: self.replacement.clone(),
        }
    }

    /// Saves the state before an edit, so that Ctrl+Z can take it back.
    /// A new edit ends the redo steps.
    fn remember(&mut self) {
        if self.undo_steps.len() == HISTORY {
            self.undo_steps.remove(0);
        }
        self.undo_steps.push(self.state());
        self.redo_steps.clear();
    }

    /// Action for the editor after an edit of the focused field.
    fn edited_action(&self) -> FindAction {
        if self.focus == FindField::Query {
            FindAction::QueryChanged
        } else {
            FindAction::None
        }
    }

    /// Empties the focused field when its whole text is selected.
    pub(crate) fn delete_selection(&mut self) -> FindAction {
        if !self.all_selected {
            return FindAction::None;
        }
        self.remember();
        self.all_selected = false;
        if let Some(field) = self.focused_text_mut() {
            field.clear();
        }
        self.edited_action()
    }

    /// Ctrl+A: selects the whole focused field, when it has text.
    pub(crate) fn select_all(&mut self) {
        self.all_selected = self
            .focused_text_mut()
            .is_some_and(|field| !field.is_empty());
    }

    /// Text that Ctrl+C and Ctrl+X take: the selected text of the focused field.
    pub(crate) fn selected_text(&self) -> Option<String> {
        if !self.all_selected {
            return None;
        }
        let text = match self.focus {
            FindField::Query => &self.query,
            FindField::Replace => &self.replacement,
            FindField::None => return None,
        };
        (!text.is_empty()).then(|| text.clone())
    }

    /// Ctrl+Z: takes back the last edit of either field.
    pub(crate) fn undo(&mut self) -> FindAction {
        match self.undo_steps.pop() {
            Some(previous) => self.restore(previous, true),
            None => FindAction::None,
        }
    }

    /// Ctrl+Y and Ctrl+Shift+Z: puts back the last edit taken back.
    pub(crate) fn redo(&mut self) -> FindAction {
        match self.redo_steps.pop() {
            Some(next) => self.restore(next, false),
            None => FindAction::None,
        }
    }

    /// Puts `state` in the fields; the replaced state goes to the other stack.
    fn restore(&mut self, state: FieldState, undoing: bool) -> FindAction {
        let current = self.state();
        if undoing {
            self.redo_steps.push(current.clone());
        } else {
            self.undo_steps.push(current.clone());
        }
        self.all_selected = false;
        let query_changed = state.query != current.query;
        self.query = state.query;
        self.replacement = state.replacement;
        if query_changed {
            FindAction::QueryChanged
        } else {
            FindAction::None
        }
    }

    /// Paints background, divider, fields, chips and buttons (without text).
    pub(crate) fn render(
        &self,
        bar: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if !self.open {
            return;
        }
        let eff = clip.intersect(bar);
        let g = geometry(bar);
        let s = theme.scheme();
        // Fields and chips are `Small` corners of the theme.
        let radius = theme
            .tokens()
            .shape
            .radius(md3_design::tokens::CornerRole::Small, 0.0);
        let body = default_body_style();

        out.push(rect(bar, eff, s.surface_container.to_linear_f32_rgba()));
        out.push(rect(
            LayoutRect::new(bar.x, bar.y + bar.height - 1.0, bar.width, 1.0),
            eff,
            s.outline_variant.to_linear_f32_rgba(),
        ));

        // Fields.
        let mut fields = vec![(g.query, FindField::Query, self.query.as_str())];
        if self.replace {
            fields.push((g.replacement, FindField::Replace, self.replacement.as_str()));
        }
        for (field, which, text) in fields {
            let focused = self.focus == which;
            let field_clip = field.intersect(eff);
            out.push(rounded(
                field,
                field_clip,
                s.surface_container_highest.to_linear_f32_rgba(),
                radius,
            ));
            if focused {
                out.push(rect(
                    LayoutRect::new(field.x, field.y + field.height - 2.0, field.width, 2.0),
                    field_clip,
                    s.primary.to_linear_f32_rgba(),
                ));
                let composed = self.composition_of(which);
                let text_w = text_width(text, &body);
                let w = text_w + text_width(composed, &body);
                let text_x = field_text_x(field, w, true);
                let caret_h = body.size as f32 * 1.2;
                let text_y = field.y + (field.height - caret_h) / 2.0;
                if self.all_selected && !text.is_empty() {
                    // Selected text is highlighted and the caret is hidden.
                    out.push(rect(
                        LayoutRect::new(text_x, text_y, text_w, caret_h),
                        field_clip,
                        s.secondary_container.to_linear_f32_rgba(),
                    ));
                } else {
                    out.push(rect(
                        LayoutRect::new(text_x + w + 1.0, text_y, CARET_W, caret_h),
                        field_clip,
                        s.primary.to_linear_f32_rgba(),
                    ));
                }
            }
        }

        // Option chips: filled when on.
        for (chip, on) in [
            (g.case_chip, self.options.match_case),
            (g.word_chip, self.options.whole_word),
        ] {
            if on {
                out.push(rounded(
                    chip,
                    eff,
                    s.secondary_container.to_linear_f32_rgba(),
                    radius,
                ));
            } else {
                out.push(outlined(
                    chip,
                    eff,
                    s.outline_variant.to_linear_f32_rgba(),
                    radius,
                ));
            }
        }

        if self.replace {
            out.push(outlined(
                g.replace_one,
                eff,
                s.outline_variant.to_linear_f32_rgba(),
                radius,
            ));
            out.push(outlined(
                g.replace_all,
                eff,
                s.outline_variant.to_linear_f32_rgba(),
                radius,
            ));
        }
    }

    /// IME composition drawn in a field: only the query has one.
    fn composition_of(&self, which: FindField) -> &str {
        match (which, self.preedit.as_deref()) {
            (FindField::Query, Some(text)) => text,
            _ => "",
        }
    }

    /// Paints the texts: fields (with placeholder), count, chips and buttons.
    pub(crate) fn render_text(
        &self,
        bar: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        strings: &UiStrings,
        metrics: &UiMetrics,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if !self.open {
            return;
        }
        let eff = clip.intersect(bar);
        let g = geometry(bar);
        let s = theme.scheme();
        let body = metrics.type_style(TypeRole::BodyMedium);
        let label = metrics.type_style(TypeRole::LabelLarge);
        let on_surface = s.on_surface.to_linear_f32_rgba();
        let muted = s.on_surface_variant.to_linear_f32_rgba();
        let primary = s.primary.to_linear_f32_rgba();

        // Text fields or placeholder.
        let mut fields = vec![(
            g.query,
            FindField::Query,
            self.query.as_str(),
            strings.find_label,
        )];
        if self.replace {
            fields.push((
                g.replacement,
                FindField::Replace,
                self.replacement.as_str(),
                strings.replace_label,
            ));
        }
        for (field, which, text, placeholder) in fields {
            let focused = self.focus == which;
            let field_clip = field.intersect(eff);
            let composed = self.composition_of(which);
            if text.is_empty() && composed.is_empty() {
                let x = field_text_x(field, 0.0, focused);
                out.push(TextDrawCommand::styled(
                    placeholder.to_owned(),
                    x,
                    baseline(field, &body),
                    &body,
                    muted,
                    field_clip.to_array(),
                ));
            } else {
                let text_w = text_width(text, &body);
                let x = field_text_x(field, text_w + text_width(composed, &body), focused);
                if !text.is_empty() {
                    out.push(TextDrawCommand::styled(
                        text.to_owned(),
                        x,
                        baseline(field, &body),
                        &body,
                        on_surface,
                        field_clip.to_array(),
                    ));
                }
                if !composed.is_empty() {
                    // The IME composition follows the text, not yet part of it.
                    out.push(TextDrawCommand::styled(
                        composed.to_owned(),
                        x + text_w,
                        baseline(field, &body),
                        &body,
                        on_surface,
                        field_clip.to_array(),
                    ));
                }
            }
        }

        // State: "2 of 5" or "No results".
        let count = self.count_label(strings);
        if !count.is_empty() {
            out.push(TextDrawCommand::styled(
                count,
                g.status.x,
                baseline(g.status, &label),
                &label,
                muted,
                g.status.intersect(eff).to_array(),
            ));
        }

        // Option chips.
        for (chip, text, on) in [
            (g.case_chip, "Aa", self.options.match_case),
            (g.word_chip, "\"ab\"", self.options.whole_word),
        ] {
            let color = if on {
                s.on_secondary_container.to_linear_f32_rgba()
            } else {
                muted
            };
            centered(out, chip, text, &label, color, eff);
        }

        // Icon buttons.
        for (btn, icon) in [
            (g.prev, "\u{2191}"),
            (g.next, "\u{2193}"),
            (g.close, "\u{2715}"),
        ] {
            centered(out, btn, icon, &label, muted, eff);
        }

        // Text buttons of the replace row.
        if self.replace {
            centered(
                out,
                g.replace_one,
                strings.replace_one,
                &label,
                primary,
                eff,
            );
            centered(
                out,
                g.replace_all,
                strings.replace_all_label,
                &label,
                primary,
                eff,
            );
        }
    }

    /// Pointer hit at `(x, y)`: focuses a field, toggles an option or
    /// triggers a button. Returns the action for the editor to execute.
    pub(crate) fn click(&mut self, bar: LayoutRect, x: f32, y: f32) -> FindAction {
        if !self.open || !bar.contains_point(x, y) {
            return FindAction::None;
        }
        let g = geometry(bar);
        let hit = |r: LayoutRect| r.contains_point(x, y);

        if hit(g.query) {
            self.focus = FindField::Query;
        } else if self.replace && hit(g.replacement) {
            self.focus = FindField::Replace;
        } else if hit(g.case_chip) {
            self.options.match_case = !self.options.match_case;
            return FindAction::OptionsChanged;
        } else if hit(g.word_chip) {
            self.options.whole_word = !self.options.whole_word;
            return FindAction::OptionsChanged;
        } else if hit(g.prev) {
            return FindAction::Previous;
        } else if hit(g.next) {
            return FindAction::Next;
        } else if hit(g.close) {
            return FindAction::Close;
        } else if self.replace && hit(g.replace_one) {
            return FindAction::ReplaceOne;
        } else if self.replace && hit(g.replace_all) {
            return FindAction::ReplaceAll;
        }
        FindAction::None
    }

    /// Key with a field focused. Returns `None` when the key is not the bar's.
    ///
    /// Codes are Windows VK: 8 Backspace, 9 Tab, 13 Enter, 27 Escape.
    pub(crate) fn key(&mut self, key_code: u32, shift: bool, ctrl: bool) -> Option<FindAction> {
        if self.focus == FindField::None {
            return None;
        }
        match key_code {
            vk::Backspace => {
                if self.all_selected {
                    return Some(self.delete_selection());
                }
                let has_text = self
                    .focused_text_mut()
                    .is_some_and(|field| !field.is_empty());
                if has_text {
                    self.remember();
                    if let Some(field) = self.focused_text_mut() {
                        pop_grapheme(field);
                    }
                }
                Some(self.edited_action())
            }
            vk::Tab => {
                if !self.replace {
                    return None;
                }
                self.all_selected = false;
                self.focus = match self.focus {
                    FindField::Query => FindField::Replace,
                    _ => FindField::Query,
                };
                Some(FindAction::None)
            }
            vk::Enter => Some(match self.focus {
                FindField::Replace if ctrl => FindAction::ReplaceAll,
                FindField::Replace => FindAction::ReplaceOne,
                _ if shift => FindAction::Previous,
                _ => FindAction::Next,
            }),
            vk::Escape => Some(FindAction::Close),
            _ => None,
        }
    }

    /// Text committed by the keyboard or an IME, with a field focused.
    pub(crate) fn text_input(&mut self, text: &str) -> FindAction {
        self.preedit = None;
        self.insert(text)
    }

    /// Text pasted or typed into the focused field: it replaces the selected
    /// text, or is appended. Control characters are dropped.
    pub(crate) fn insert(&mut self, text: &str) -> FindAction {
        let text = printable(text);
        if text.is_empty() || self.focus == FindField::None {
            return FindAction::None;
        }
        self.remember();
        let replace = std::mem::take(&mut self.all_selected);
        if let Some(field) = self.focused_text_mut() {
            if replace {
                field.clear();
            }
            field.push_str(&text);
        }
        self.edited_action()
    }

    /// Accessible description of the state, for example "Find: abc — 2 of 5".
    pub(crate) fn status(&self, strings: &UiStrings) -> String {
        if self.query.is_empty() {
            return strings.find_label.to_owned();
        }
        let state = if self.count == 0 {
            strings.find_no_matches.to_owned()
        } else {
            self.count_label(strings)
        };
        format!("{}: {} \u{2014} {}", strings.find_label, self.query, state)
    }

    /// Text of the count on row 1: empty without a search, "N of M" or "No results".
    fn count_label(&self, strings: &UiStrings) -> String {
        if self.query.is_empty() {
            String::new()
        } else if self.count == 0 {
            strings.find_no_matches.to_owned()
        } else {
            let current = self.current.map_or(0, |i| i + 1);
            strings
                .find_matches
                .replace("{current}", &current.to_string())
                .replace("{total}", &self.count.to_string())
        }
    }
}

/// Draws `text` centered horizontally and vertically inside `r`.
fn centered(
    out: &mut Vec<TextDrawCommand>,
    r: LayoutRect,
    text: &str,
    style: &TypeStyle,
    color: [f32; 4],
    clip: LayoutRect,
) {
    let w = text_width(text, style);
    out.push(TextDrawCommand::styled(
        text.to_owned(),
        r.x + (r.width - w) / 2.0,
        baseline(r, style),
        style,
        color,
        r.intersect(clip).to_array(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::locale::Locale;

    const BAR: LayoutRect = LayoutRect::new(0.0, 0.0, 800.0, 96.0);

    fn center(r: LayoutRect) -> (f32, f32) {
        (r.x + r.width / 2.0, r.y + r.height / 2.0)
    }

    fn strings() -> &'static UiStrings {
        UiStrings::of(Locale::PtBr)
    }

    fn open_bar(with_replace: bool) -> FindBar {
        let mut bar = FindBar::default();
        bar.open(with_replace);
        bar
    }

    #[test]
    fn open_close_and_height() {
        let mut bar = FindBar::default();
        assert_eq!(bar.height(), 0.0);
        bar.open(false);
        assert!(bar.open);
        assert!(!bar.replace);
        assert_eq!(bar.focus, FindField::Query);
        assert_eq!(bar.height(), FindBar::ROW);
        bar.open(true);
        assert!(bar.replace);
        assert_eq!(bar.height(), 2.0 * FindBar::ROW);
        bar.close();
        assert!(!bar.open);
        assert_eq!(bar.focus, FindField::None);
        assert_eq!(bar.height(), 0.0);
    }

    #[test]
    fn text_input_and_backspace_on_query() {
        let mut bar = open_bar(false);
        assert_eq!(bar.text_input("ação"), FindAction::QueryChanged);
        assert_eq!(bar.query, "ação");
        assert_eq!(bar.key(8, false, false), Some(FindAction::QueryChanged));
        assert_eq!(bar.query, "açã");
        bar.query = "ca\u{0303}".to_owned();
        assert_eq!(bar.key(8, false, false), Some(FindAction::QueryChanged));
        assert_eq!(bar.query, "c");
        assert_eq!(bar.key(8, false, false), Some(FindAction::QueryChanged));
        assert_eq!(bar.query, "");
    }

    #[test]
    fn text_input_ignores_controls_and_needs_focus() {
        let mut bar = FindBar::default();
        assert_eq!(bar.text_input("abc"), FindAction::None);
        assert!(bar.query.is_empty());
        bar.open(false);
        assert_eq!(bar.text_input("\n"), FindAction::None);
        assert!(bar.query.is_empty());
    }

    #[test]
    fn replacement_typing_and_backspace() {
        let mut bar = open_bar(true);
        assert_eq!(bar.key(9, false, false), Some(FindAction::None));
        assert_eq!(bar.focus, FindField::Replace);
        assert_eq!(bar.text_input("xy"), FindAction::None);
        assert_eq!(bar.replacement, "xy");
        assert_eq!(bar.key(8, false, false), Some(FindAction::None));
        assert_eq!(bar.replacement, "x");
        assert!(bar.query.is_empty());
    }

    #[test]
    fn tab_switches_focus_only_with_replace_row() {
        let mut bar = open_bar(false);
        assert_eq!(bar.key(9, false, false), None);
        assert_eq!(bar.focus, FindField::Query);

        let mut bar = open_bar(true);
        assert_eq!(bar.key(9, false, false), Some(FindAction::None));
        assert_eq!(bar.focus, FindField::Replace);
        assert_eq!(bar.key(9, true, false), Some(FindAction::None));
        assert_eq!(bar.focus, FindField::Query);
    }

    #[test]
    fn keys_are_ignored_without_focus() {
        let mut bar = FindBar::default();
        assert_eq!(bar.key(13, false, false), None);
        assert_eq!(bar.key(27, false, false), None);
        assert_eq!(bar.key(8, false, false), None);
    }

    #[test]
    fn enter_and_escape_actions() {
        let mut bar = open_bar(true);
        assert_eq!(bar.key(13, false, false), Some(FindAction::Next));
        assert_eq!(bar.key(13, true, false), Some(FindAction::Previous));
        assert_eq!(bar.key(27, false, false), Some(FindAction::Close));

        bar.key(9, false, false);
        assert_eq!(bar.key(13, false, false), Some(FindAction::ReplaceOne));
        assert_eq!(bar.key(13, false, true), Some(FindAction::ReplaceAll));
        assert_eq!(bar.key(27, false, false), Some(FindAction::Close));
    }

    #[test]
    fn click_on_case_chip_toggles_option() {
        let mut bar = open_bar(false);
        let (x, y) = center(geometry(BAR).case_chip);
        assert!(!bar.options.match_case);
        assert_eq!(bar.click(BAR, x, y), FindAction::OptionsChanged);
        assert!(bar.options.match_case);
        assert_eq!(bar.click(BAR, x, y), FindAction::OptionsChanged);
        assert!(!bar.options.match_case);
    }

    #[test]
    fn click_on_word_chip_toggles_whole_word() {
        let mut bar = open_bar(false);
        let (x, y) = center(geometry(BAR).word_chip);
        assert_eq!(bar.click(BAR, x, y), FindAction::OptionsChanged);
        assert!(bar.options.whole_word);
    }

    #[test]
    fn click_on_close_returns_close() {
        let mut bar = open_bar(false);
        let (x, y) = center(geometry(BAR).close);
        assert_eq!(bar.click(BAR, x, y), FindAction::Close);
    }

    #[test]
    fn click_on_navigation_buttons() {
        let mut bar = open_bar(false);
        let g = geometry(BAR);
        let (x, y) = center(g.prev);
        assert_eq!(bar.click(BAR, x, y), FindAction::Previous);
        let (x, y) = center(g.next);
        assert_eq!(bar.click(BAR, x, y), FindAction::Next);
    }

    #[test]
    fn click_on_query_focuses_it() {
        let mut bar = open_bar(true);
        bar.focus = FindField::Replace;
        let (x, y) = center(geometry(BAR).query);
        assert_eq!(bar.click(BAR, x, y), FindAction::None);
        assert_eq!(bar.focus, FindField::Query);
        let (x, y) = center(geometry(BAR).replacement);
        assert_eq!(bar.click(BAR, x, y), FindAction::None);
        assert_eq!(bar.focus, FindField::Replace);
    }

    #[test]
    fn replace_buttons_only_when_replace_row_visible() {
        let g = geometry(BAR);
        let mut bar = open_bar(false);
        let (x, y) = center(g.replace_one);
        assert_eq!(bar.click(BAR, x, y), FindAction::None);

        let mut bar = open_bar(true);
        let (x, y) = center(g.replace_one);
        assert_eq!(bar.click(BAR, x, y), FindAction::ReplaceOne);
        let (x, y) = center(g.replace_all);
        assert_eq!(bar.click(BAR, x, y), FindAction::ReplaceAll);
    }

    #[test]
    fn click_outside_bar_or_closed_does_nothing() {
        let mut bar = open_bar(false);
        assert_eq!(bar.click(BAR, -5.0, -5.0), FindAction::None);
        bar.close();
        let (x, y) = center(geometry(BAR).close);
        assert_eq!(bar.click(BAR, x, y), FindAction::None);
    }

    #[test]
    fn status_without_query_is_label_only() {
        let bar = open_bar(false);
        assert_eq!(bar.status(strings()), "Localizar");
    }

    #[test]
    fn status_with_matches() {
        let mut bar = open_bar(false);
        bar.query = "abc".to_owned();
        bar.count = 5;
        bar.current = Some(1);
        assert_eq!(bar.status(strings()), "Localizar: abc \u{2014} 2 de 5");
    }

    #[test]
    fn status_without_matches() {
        let mut bar = open_bar(false);
        bar.query = "abc".to_owned();
        bar.count = 0;
        bar.current = None;
        assert_eq!(
            bar.status(strings()),
            "Localizar: abc \u{2014} Nenhum resultado"
        );
    }

    #[test]
    fn count_label_is_empty_without_query() {
        let mut bar = open_bar(false);
        bar.count = 3;
        assert_eq!(bar.count_label(strings()), "");
    }
}
