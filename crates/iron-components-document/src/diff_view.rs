//! # Diff view
//!
//! `Md3DiffView` shows, read only, the changes between two texts
//! ([`Md3DiffView::from_texts`]) or the files of a unified patch
//! ([`Md3DiffView::from_patch`]), in one column with the line numbers of
//! both versions ([`DiffMode::Inline`]) or in two columns
//! ([`DiffMode::SideBySide`]).
//!
//! - **Algorithm:** `iron_engine_core::text::diff` (Myers line diff, word spans on
//!   replaced lines, unified patch reader). Inputs above
//!   [`DIFF_WORKER_THRESHOLD`] bytes are compared on the conductor's compute
//!   executor and the result shows when ready; smaller inputs, and every
//!   input without a host waker (tests, headless use), are compared inline.
//!   Nothing runs at rest: the job wakes the host once when it ends.
//! - **Rows:** virtualized by [`VirtualList`] with a fixed row height, so a
//!   10,000-line text mounts only the visible rows. Runs of equal lines longer
//!   than `2 × context` (default [`DEFAULT_CONTEXT`]) fold into one row
//!   "{n} unchanged lines" that Enter or a click expands.
//! - **Colors:** added lines on a green container (HCT, the hue of
//!   `inline_alert`'s success family is the theme's tertiary; a fixed green hue
//!   reads as "added" in every theme), removed lines on `error_container`, and
//!   the changed words on a stronger tone of the same hue. Text keeps the
//!   syntax colors of `Md3CodeEditor` ([`SyntaxPalette`]) where they reach
//!   4.5:1 on the row; otherwise it takes the container's "on" color.
//! - **Keyboard:** the list has the focus; Up/Down/Home/End/PageUp/PageDown
//!   move the focused line, F7 and Shift+F7 jump to the next and the previous
//!   change, Enter expands a folded run. An optional toolbar repeats the jumps
//!   and the mode switch.
//! - **Accessibility:** a `Group` and a `List` named "Changes"
//!   (`diff_label`); each row is spoken as "Added line: text" or "Removed
//!   line: text" (`diff_added_line`, `diff_removed_line`), in the locale of the
//!   layout.
//! - **Horizontal scroll:** lines wider than their text area scroll
//!   sideways with a [`ScrollController`] (the one behind `Md3ScrollView`):
//!   Shift+wheel, horizontal wheel or trackpad deltas, Left/Right on the
//!   focused list, a drag on the scrollbar at the bottom of the text area, and
//!   a drag (finger or mouse) on the line numbers; a finger swiping sideways
//!   on the code scrolls it too (`pointer_is_touch` tells a finger from a
//!   mouse, whose drag there selects). Line numbers and `+`/`-`
//!   signs stay put; in side-by-side mode both panes share one offset. In RTL
//!   the code is aligned to the gutter (on the right), the hidden part of a
//!   long line is on the left, and the wheel, the keys and the scrollbar are
//!   mirrored. Scrolling is paint only: no layout, nothing at rest.
//! - **Selection:** a drag on the code selects text across lines;
//!   Shift extends; on the focused list Shift+arrows, Home, End, PageUp and
//!   PageDown move a caret and extend the selection from its anchor (the
//!   list follows the caret and the code scrolls to show it; side by side,
//!   the keys select in the new version unless a selection is already in
//!   the old one); Ctrl/Cmd+A selects every line shown, Escape clears and
//!   Ctrl/Cmd+C copies through the widgets' clipboard
//!   ([`widget_clipboard`](iron_controls::widget_kit::services::widget_clipboard)), like a
//!   selectable `Md3Text`. Copying never includes line numbers or signs; in
//!   side-by-side mode a selection stays in the pane where it started and
//!   copies that version only. A folded run inside a selection of several
//!   rows is copied whole (its hidden lines, tinted as selected); file/hunk
//!   titles are not copied. Changing the rows (mode, fold, input) clears it.
//! - **Touch:** a finger held still on the code for half a second
//!   selects the word under it (a conductor timer wakes the view; nothing
//!   polls), then drags the selection; lifting it opens the context menu. A
//!   tap moves the caret; an up or down swipe is the host's list scroll.
//! - **Context menu:** a right click on the list, a long press, the
//!   Menu key or Shift+F10 open an [`Md3ContextMenu`] with Copy (`copy_action`, enabled
//!   while text is selected). A right click on the selection keeps it;
//!   elsewhere it moves the caret first. The menu is painted in the overlay
//!   (window viewport), answers the pointer under the list's id (the list
//!   keeps the focus), closes on Escape, a press outside or a blur, and is
//!   exposed to assistive technology as menu items. There is no "Select all"
//!   item: `UiStrings` has no such text yet (Ctrl/Cmd+A does it).
//! - **Identity:** rebuilt by the app with the same id (`with_id`, `keyed`),
//!   the view keeps its mode, its expanded runs (same input), its scroll
//!   (both axes) and its focused line.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use iron_engine_core::layout::NodeId;
use md3_design::color::{contrast_ratio, Argb, DynamicScheme, Hct};

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::conductor::{current_main_handle, Clock, TaskHandle};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, HostWake, Prop};
use iron_engine_core::core::scroll_controller::{ScrollAxis, ScrollController};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::UiStrings;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::diff::{
    diff_lines_with, parse_unified_patch, DiffKind, DiffLine, LineEndings, PatchError,
};
use iron_engine_core::text::layout::{CaretAffinity, TextLayout};

use iron_controls::icon_button::Md3IconButton;
use iron_controls::menus::menu::{Md3ContextMenu, Md3MenuItem};
use iron_controls::menus::menu_a11y::MenuIds;
use iron_controls::virtual_list::{ItemExtent, VirtualItemProvider, VirtualList};
use iron_controls::widget_kit::expressive_support::shape;
use iron_text::syntax::{segments, Highlighter, Language, SyntaxPalette, Token, TokenKind};

/// Inputs larger than this (old + new, or the patch, in bytes) are compared
/// off the UI thread when the host can wake the view.
pub const DIFF_WORKER_THRESHOLD: usize = 256 * 1024;
/// Equal lines kept around each change before a run folds.
pub const DEFAULT_CONTEXT: usize = 3;
/// Default height of the view, in dp.
pub const DEFAULT_DIFF_HEIGHT: f32 = 400.0;

/// Code size (pt) and row height (dp) before the text scale, as in the code editor.
const CODE_PT: u32 = 13;
const ROW_DP: f32 = 22.0;
/// Space of the `+`/`-` column and the padding around columns.
const SIGN_DP: f32 = 16.0;
const PAD_DP: f32 = 8.0;
/// Fixed green hue of added lines (HCT).
const ADDED_HUE: f64 = 145.0;
const ADDED_MIN_CHROMA: f64 = 36.0;
/// Contrast every text on a change row keeps.
const MIN_CONTRAST: f64 = 4.5;
/// How long a finger stays still on the code before it selects.
const LONG_PRESS: Duration = Duration::from_millis(500);
/// How far a finger moves before a touch is a pan or a scroll, not a press.
const TOUCH_SLOP_DP: f32 = 10.0;
/// Id of the context menu's Copy item.
const MENU_COPY: &str = "copy";
const MENU_SELECT_ALL: &str = "select_all";
// Virtual-key code of the Menu (context menu) key.
use iron_controls::widget_kit::expressive_support::KEY_CONTEXT_MENU as VK_APPS;
/// Height of the horizontal scrollbar's hit strip at the bottom of the list.
const HSCROLL_DP: f32 = 12.0;

/// One column with both line numbers, or old and new side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffMode {
    /// One column: old number, new number, sign and text.
    #[default]
    Inline,
    /// Two columns: the old version on the leading side, the new one on the
    /// trailing side, replaced lines face to face.
    SideBySide,
}

/// What the toolbar and the list asked for, applied after the event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Activate(usize),
    Next,
    Previous,
    Mode(DiffMode),
}

/// What a press on the list started.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    /// Selecting text in a pane.
    Select(Pane),
    /// Panning the code sideways from the gutter (finger or mouse).
    Pan { last_x: f32 },
    /// Dragging the horizontal scrollbar.
    Thumb { start_x: f32, start_scroll: f32 },
    /// A finger down on the code, not yet a pan, a scroll or a long press.
    TouchPending { pane: Pane, x: f32, y: f32 },
}

/// A long press waiting for its delay (as `Md3TooltipBox` waits).
#[derive(Debug)]
struct LongPress {
    /// Clock reading at the press.
    since: Duration,
    /// Conductor timer that wakes the view at the deadline; `None` without
    /// a host (then `tick` reads the clock).
    _timer: Option<TaskHandle>,
    armed: bool,
}

/// A comparison running on the compute executor.
struct Job {
    /// `None`: the comparison was cancelled before it finished.
    reply: iron_engine_runtime::conductor::Reply<Option<DiffDoc>>,
}

/// What a rebuilt view with the same id takes over (see the module).
#[derive(Debug, Clone)]
struct Carry {
    mode: DiffMode,
    expanded: HashSet<usize>,
    fingerprint: u64,
    focus: usize,
    /// Exact (`f64`), so a rebuilt view comes back to the dp.
    scroll: f64,
    scroll_x: f32,
}

mod carry {
    use super::Carry;
    use iron_controls::widget_kit::popup_carry::RebuildSlots;
    use iron_engine_core::core::widget::WidgetId;
    use std::cell::RefCell;

    // The rebuild is told by layout runs (the drop's run or the next),
    // as `OpenCarry` decides, not by a 500 ms wall-clock window.
    thread_local! {
        static DROPPED: RefCell<RebuildSlots<Carry>> = const { RefCell::new(RebuildSlots::new()) };
    }

    pub(super) fn keep(id: WidgetId, carry: Carry) {
        DROPPED.with(|d| {
            if let Ok(mut dropped) = d.try_borrow_mut() {
                dropped.keep(id, carry);
            }
        });
    }

    pub(super) fn take(id: WidgetId) -> Option<Carry> {
        DROPPED.with(|d| d.try_borrow_mut().ok()?.take(id))
    }
}

/// Read-only view of the changes between two texts or of a unified patch.
/// See the module documentation.
///
/// ```ignore
/// let diff = Md3DiffView::from_texts(old_text, new_text)
///     .with_mode(DiffMode::SideBySide)
///     .with_language(Language::Rust);
/// let review = Md3DiffView::from_patch(patch_signal).with_fill_height();
/// ```
pub struct Md3DiffView {
    id: WidgetId,
    source: Source,
    binds: Vec<Bind<String>>,
    mode_bind: Option<Bind<DiffMode>>,
    input: Input,
    stale: bool,
    language: Option<Language>,
    /// How line ends are compared (see [`Md3DiffView::with_line_endings`]).
    endings: LineEndings,
    height: CssValue,
    toolbar: bool,
    threshold: usize,
    model: Rc<RefCell<Model>>,
    commands: Rc<RefCell<Vec<Command>>>,
    job: Option<Job>,
    /// Owner of the comparison on the worker: a newer input, or dropping
    /// the view, stops the old one between its stages.
    scope: iron_engine_runtime::conductor::TaskScope,
    wake: Option<HostWake>,
    computes: u64,
    carried: Option<Carry>,
    pending_view: Option<(usize, f64)>,
    pending_x: Option<f32>,
    /// This view's box at the last layout (the list's box is relative to it).
    own_box: LayoutRect,
    drag: Option<Drag>,
    long_press: Option<LongPress>,
    /// A long press made the selection: the menu opens when the finger lifts.
    touch_menu: bool,
    toolbar_ids: [WidgetId; 4],
    list_id: WidgetId,
    assembled: bool,
    /// Context menu (right click, long press, Menu key, Shift+F10).
    menu: Md3ContextMenu,
    menu_anchor: LayoutRect,
    /// Window viewport seen by the last overlay paint (menu placement).
    menu_viewport: std::cell::Cell<LayoutRect>,
    menu_ids: MenuIds,
    /// The Click that ends the long press that opened the menu is not a choice.
    menu_click_guard: bool,
    children: Vec<Box<dyn Widget>>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3DiffView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DiffView")
            .field("id", &self.id)
            .field("mode", &self.mode())
            .field("rows", &self.row_count())
            .finish_non_exhaustive()
    }
}

impl Md3DiffView {
    fn with_source(source: Source) -> Self {
        let retained = RetainedContainer::new();
        let flags = retained.handle();
        let marking =
            |bind: Bind<String>| bind.marking(flags.clone(), Dirty::LAYOUT | Dirty::PAINT);
        let (input, binds) = match &source {
            Source::Texts(old, new) => {
                let (old, old_bind) = old.clone().into_parts();
                let (new, new_bind) = new.clone().into_parts();
                let binds = [old_bind, new_bind]
                    .into_iter()
                    .flatten()
                    .map(marking)
                    .collect();
                (Input::Texts(old, new), binds)
            }
            Source::Patch(patch) => {
                let (patch, bind) = patch.clone().into_parts();
                (Input::Patch(patch), bind.into_iter().map(marking).collect())
            }
        };
        Self {
            id: WidgetId::next(),
            source,
            binds,
            mode_bind: None,
            input,
            stale: true,
            language: None,
            endings: LineEndings::Exact,
            height: CssValue::Dp(DEFAULT_DIFF_HEIGHT),
            toolbar: true,
            threshold: DIFF_WORKER_THRESHOLD,
            model: Rc::new(RefCell::new(Model::new(DiffMode::Inline, DEFAULT_CONTEXT))),
            commands: Rc::new(RefCell::new(Vec::new())),
            job: None,
            scope: iron_engine_runtime::conductor::TaskScope::new(),
            wake: None,
            computes: 0,
            carried: None,
            pending_view: None,
            pending_x: None,
            own_box: LayoutRect::default(),
            drag: None,
            long_press: None,
            touch_menu: false,
            toolbar_ids: [
                WidgetId::next(),
                WidgetId::next(),
                WidgetId::next(),
                WidgetId::next(),
            ],
            list_id: WidgetId::next(),
            assembled: false,
            menu: Md3ContextMenu::new(Vec::new()),
            menu_anchor: LayoutRect::default(),
            menu_viewport: std::cell::Cell::new(LayoutRect::default()),
            menu_ids: MenuIds::default(),
            menu_click_guard: false,
            children: Vec::new(),
            retained,
        }
    }

    /// Compares two texts (fixed or signals: a new value compares again).
    pub fn from_texts(old: impl Into<Prop<String>>, new: impl Into<Prop<String>>) -> Self {
        Self::with_source(Source::Texts(old.into(), new.into()))
    }

    /// Shows a unified patch (`git diff`, `diff -u`), with one title row per
    /// file and per hunk. A patch that cannot be read shows nothing and
    /// reports [`patch_error`](Self::patch_error).
    pub fn from_patch(patch: impl Into<Prop<String>>) -> Self {
        Self::with_source(Source::Patch(patch.into()))
    }

    with_id_builder!();

    /// Inline (default) or side by side; a signal switches the mode live.
    pub fn with_mode(mut self, mode: impl Into<Prop<DiffMode>>) -> Self {
        let (mode, bind) = mode.into().into_parts();
        self.mode_bind =
            bind.map(|b| b.marking(self.retained.handle(), Dirty::LAYOUT | Dirty::PAINT));
        if let Ok(mut model) = self.model.try_borrow_mut() {
            model.mode = mode;
        }
        self
    }

    /// Syntax highlight with the code editor's colors. Without it, texts are
    /// plain and each file of a patch is highlighted by its extension.
    pub fn with_language(mut self, language: Language) -> Self {
        self.language = Some(language);
        self
    }

    /// How the texts' line ends compare. The default
    /// [`LineEndings::Exact`] shows a `\r\n` against `\n` difference and a
    /// missing final break as changes; [`LineEndings::Ignore`] hides them.
    pub fn with_line_endings(mut self, endings: LineEndings) -> Self {
        self.endings = endings;
        self
    }

    /// Equal lines kept around each change (default [`DEFAULT_CONTEXT`]);
    /// longer runs fold.
    pub fn with_context(self, lines: usize) -> Self {
        if let Ok(mut model) = self.model.try_borrow_mut() {
            model.context = lines;
        }
        self
    }

    /// Fixed height in dp (default [`DEFAULT_DIFF_HEIGHT`]).
    pub fn with_height(mut self, height: f32) -> Self {
        self.height = CssValue::Dp(height);
        self
    }

    /// Fills the parent's height.
    pub fn with_fill_height(mut self) -> Self {
        self.height = CssValue::Percent(100.0);
        self
    }

    /// Shows (default) or hides the toolbar with the jumps and the mode switch.
    pub fn with_toolbar(mut self, toolbar: bool) -> Self {
        self.toolbar = toolbar;
        self
    }

    /// Input size, in bytes, from which the comparison runs off the UI
    /// thread (default [`DIFF_WORKER_THRESHOLD`]).
    pub fn with_worker_threshold(mut self, bytes: usize) -> Self {
        self.threshold = bytes;
        self
    }

    /// Current mode.
    pub fn mode(&self) -> DiffMode {
        self.model.try_borrow().map_or(DiffMode::Inline, |m| m.mode)
    }

    /// Switches the mode live: only the visible rows are rebuilt, the view
    /// and its list stay mounted. A bound mode signal gets the new value.
    pub fn set_mode(&mut self, mode: DiffMode) {
        if self.mode() == mode {
            return;
        }
        if let Some(bind) = &self.mode_bind {
            bind.write(mode);
        }
        let focus_line = self.focused_line();
        if let Ok(mut model) = self.model.try_borrow_mut() {
            model.mode = mode;
            model.rebuild();
        }
        self.refresh_list(focus_line);
        self.sync_toolbar();
    }

    /// Rows of the view (folded runs count as one).
    pub fn row_count(&self) -> usize {
        self.model.try_borrow().map_or(0, |m| m.rows.len())
    }

    /// Folded runs shown right now.
    pub fn folded_count(&self) -> usize {
        self.model.try_borrow().map_or(0, |m| {
            m.rows
                .iter()
                .filter(|r| matches!(r, Row::Fold { .. }))
                .count()
        })
    }

    /// Change blocks (a run of added and removed lines counts once).
    pub fn change_count(&self) -> usize {
        self.model.try_borrow().map_or(0, |m| m.changes.len())
    }

    /// Lines compared (both versions, equal lines once).
    pub fn line_count(&self) -> usize {
        self.model.try_borrow().map_or(0, |m| m.doc.lines.len())
    }

    /// Why the patch could not be read, if it could not.
    pub fn patch_error(&self) -> Option<PatchError> {
        self.model
            .try_borrow()
            .ok()
            .and_then(|m| m.doc.error.clone())
    }

    /// Whether a comparison is running on the worker.
    pub fn is_computing(&self) -> bool {
        self.job.is_some() || (self.stale && self.assembled)
    }

    /// Spoken text of row `index` ("Added line: …", "Removed line: …").
    pub fn row_summary(&self, index: usize) -> String {
        self.model
            .try_borrow()
            .map(|m| m.summary(index))
            .unwrap_or_default()
    }

    /// Index of the focused row.
    pub fn focused_row(&self) -> usize {
        self.list().map_or(0, VirtualList::focus_index)
    }

    /// Moves the focus to the next change block (wrapping) and returns its row.
    pub fn next_change(&mut self) -> Option<usize> {
        self.jump(true)
    }

    /// Moves the focus to the previous change block (wrapping) and returns its row.
    pub fn previous_change(&mut self) -> Option<usize> {
        self.jump(false)
    }

    /// Expands every folded run.
    pub fn expand_all(&mut self) {
        let focus_line = self.focused_line();
        if let Ok(mut model) = self.model.try_borrow_mut() {
            let starts: Vec<usize> = model
                .rows
                .iter()
                .filter_map(|r| match r {
                    Row::Fold { start, .. } => Some(*start),
                    _ => None,
                })
                .collect();
            if starts.is_empty() {
                return;
            }
            model.expanded.extend(starts);
            model.rebuild();
        }
        self.refresh_list(focus_line);
    }

    /// Horizontal offset of the code, in dp (0 shows the start of the lines;
    /// in RTL, their end next to the gutter).
    pub fn scroll_x(&self) -> f32 {
        self.model
            .try_borrow()
            .map_or(0.0, |m| m.hscroll.offset_x())
    }

    /// Largest horizontal offset: how much the widest line exceeds its text
    /// area (0 when every line fits). Known after the first layout.
    pub fn max_scroll_x(&self) -> f32 {
        self.model
            .try_borrow()
            .map_or(0.0, |m| m.hscroll.max_offset().0)
    }

    /// Scrolls the code sideways to `x` dp (clamped). Paint only.
    pub fn set_scroll_x(&mut self, x: f32) {
        let changed = self
            .model
            .try_borrow_mut()
            .is_ok_and(|mut m| m.hscroll.scroll_to(x, 0.0));
        if changed {
            self.repaint_rows();
        }
    }

    /// Text selected by the user: the selected part of each line shown in
    /// the selection's pane and the hidden lines of folded runs inside it,
    /// joined by `\n`, without line numbers, signs or titles.
    pub fn selected_text(&self) -> Option<String> {
        self.model.try_borrow().ok()?.selected_text()
    }

    /// Copies the selection to the widgets' clipboard (Ctrl/Cmd+C).
    /// `false` when nothing is selected or the clipboard refused it.
    pub fn copy_selection(&self) -> bool {
        self.selected_text().is_some_and(|text| {
            iron_controls::widget_kit::services::widget_clipboard()
                .set_text(&text)
                .is_ok()
        })
    }

    /// Selects every line shown (Ctrl/Cmd+A): in side-by-side mode, in the
    /// pane of the current selection, or the new version.
    pub fn select_all(&mut self) {
        let changed = match self.model.try_borrow_mut() {
            Ok(mut model) => {
                let pane = match (model.mode, model.selection) {
                    (DiffMode::Inline, _) => Pane::Inline,
                    (DiffMode::SideBySide, Some(s)) if s.pane != Pane::Inline => s.pane,
                    (DiffMode::SideBySide, _) => Pane::New,
                };
                let last = model.rows.len().checked_sub(1);
                model.selection = last.map(|last| Selection {
                    pane,
                    anchor: TextPos { row: 0, byte: 0 },
                    focus: TextPos {
                        row: last,
                        byte: usize::MAX,
                    },
                });
                true
            }
            Err(_) => false,
        };
        if changed {
            self.repaint_rows();
        }
    }

    /// Drops the selection.
    pub fn clear_selection(&mut self) {
        let had = self
            .model
            .try_borrow_mut()
            .is_ok_and(|mut m| m.selection.take().is_some());
        if had {
            self.repaint_rows();
        }
    }

    /// Whether the context menu is open.
    pub fn is_menu_open(&self) -> bool {
        self.menu.is_open()
    }

    /// Opens the context menu at (`x`, `y`), as a right click there does.
    /// It offers Copy (`copy_action`), enabled while text is selected, and
    /// Select all (`select_all_action`).
    pub fn open_context_menu(&mut self, x: f32, y: f32) {
        self.open_menu_at(x, y, false);
    }
}

impl Drop for Md3DiffView {
    fn drop(&mut self) {
        if !self.assembled {
            return;
        }
        let (mode, expanded, fingerprint, scroll_x) = match self.model.try_borrow() {
            Ok(m) => (
                m.mode,
                m.expanded.clone(),
                m.doc.fingerprint,
                m.hscroll.offset_x(),
            ),
            Err(_) => return,
        };
        let (focus, scroll) = self
            .list()
            .map_or((0, 0.0), |l| (l.focus_index(), l.scroll_offset()));
        carry::keep(
            self.id,
            Carry {
                mode,
                expanded,
                fingerprint,
                focus,
                scroll,
                scroll_x,
            },
        );
    }
}

#[cfg(test)]
mod tests;

mod assemble;
mod colors;
mod doc;
mod input;
mod menu;
mod model;
mod provider;
mod row_view;
mod rows;
mod selection;
mod widget;
use colors::*;
use doc::*;
use model::*;
use provider::*;
use row_view::*;
use rows::*;
use selection::*;
