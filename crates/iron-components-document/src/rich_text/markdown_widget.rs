//! `Md3Markdown` (viewer) and `Md3MarkdownEditor` (source code with
//! highlighting + live preview, toolbar and synchronized
//! scrolling).
//!
//! Both are compositions of existing widgets: text spans become
//! [`Md3RichText`], images become [`Md3Image`] (through the app's resolver
//! function) and tables become a grid of cells. Nothing runs at rest: the
//! Markdown is only parsed again when the text changes, after an event.

use super::markdown_alert::MarkdownAlertBox;
use super::{reread_if_changed, Block, BlockKind, ContentPolicy, Md3RichText, RichText};
use crate::editor::Md3CodeEditor;
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::copy_button::Md3CopyButton;
use iron_controls::icon_button::Md3IconButton;
use iron_controls::image::{ImageSource, Md3Image};
use iron_controls::text::Md3Text;
use iron_controls::widget_kit::scroll::Md3ScrollView;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_text::apply_markdown_command;
use iron_text::syntax::Language;
use iron_text::MarkdownCommand;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Resolves the source of a Markdown image (`![alt](source)`) into pixels.
/// `None` shows the alternative text instead.
pub type ImageResolver = Rc<dyn Fn(&str) -> Option<ImageSource>>;

type ChangeHandler = Box<dyn FnMut(&str)>;
type LinkHandler = Rc<RefCell<Option<Box<dyn FnMut(&str)>>>>;

/// Maximum width of a block image.
const IMAGE_MAX_WIDTH: f32 = 480.0;

/// The image of the block `![alt](source)` already resolved in `source`, at
/// the size [`Md3Markdown`] shows (natural width, at most
/// [`IMAGE_MAX_WIDTH`]), and that size. The [`Md3DocumentEditor`] uses the same one.
///
/// [`Md3DocumentEditor`]: crate::document::Md3DocumentEditor
pub(crate) fn markdown_image(block: &Block, source: ImageSource) -> (Md3Image, (f32, f32)) {
    let (w, h) = source
        .intrinsic_size()
        .map_or((IMAGE_MAX_WIDTH, IMAGE_MAX_WIDTH * 0.5), |(w, h)| {
            (w as f32, h as f32)
        });
    let scale = (IMAGE_MAX_WIDTH / w.max(1.0)).min(1.0);
    let size = (w * scale, h * scale);
    let image = Md3Image::new(source)
        .with_alt(block.text())
        .with_size(size.0, size.1);
    (image, size)
}

// ======================================================================
// Md3Markdown
// ======================================================================

/// Markdown viewer (CommonMark + GFM tables, strikethrough and task
/// lists). Fenced code with a known language comes out highlighted. GitHub
/// alerts (`> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`,
/// `[!CAUTION]`) become a box with a colored border, icon and title in the
/// interface language; the accessibility node states the alert type.
/// With [`with_code_copy(true)`](Self::with_code_copy), each code block
/// gets a header with the language declared on the fence and a "copy
/// code" button.
pub struct Md3Markdown {
    inner: FlexContainer,
    retained: RetainedContainer,
    source: String,
    doc: RichText,
    resolver: Option<ImageResolver>,
    on_link: LinkHandler,
    selectable: bool,
    /// Header with the language and a copy button on code blocks.
    code_copy: bool,
    /// Texts of the language of the last layout (pt-BR until the first).
    strings: &'static UiStrings,
    /// Button of the last copied block (written by the click).
    copied: Rc<Cell<Option<WidgetId>>>,
    /// How many code blocks the document has; the copy buttons read it
    /// for their names, so a new block renames them in place.
    code_total: iron_engine_core::core::graph::Signal<usize>,
    /// Button that shows the confirmation now.
    shown_copied: Option<WidgetId>,
    /// Copy buttons, in block order.
    copy_buttons: Vec<WidgetId>,
    /// What each child shows, so it can be reused when the text changes.
    built: Vec<Built>,
    /// Inlines and highlighting of the last analysis, for the leaves that do not change.
    memo: iron_text::ParseMemo,
    /// What the document may let through (links, images, embedded
    /// HTML, autolink). The safe default.
    policy: ContentPolicy,
}

impl std::fmt::Debug for Md3Markdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Markdown")
            .field("blocks", &self.doc.blocks.len())
            .field("children", &self.inner.children.len())
            .finish_non_exhaustive()
    }
}

impl Md3Markdown {
    /// Creates the widget from Markdown text.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(markdown: &str) -> Self {
        let mut inner = FlexContainer::col();
        inner.style.width = CssValue::Percent(100.0);
        inner.style.flex_shrink = 0.0;
        inner.style.gap_row = CssValue::Dp(8.0);
        let mut memo = iron_text::ParseMemo::default();
        let policy = ContentPolicy::default();
        let doc = iron_text::to_rich_text_reusing_with_policy(markdown, &mut memo, &policy);
        let mut this = Self {
            inner,
            retained: RetainedContainer::new(),
            source: markdown.to_owned(),
            doc,
            resolver: None,
            on_link: Rc::default(),
            selectable: true,
            code_copy: false,
            strings: UiStrings::of(Locale::default()),
            copied: Rc::default(),
            code_total: iron_engine_core::core::graph::Signal::new(0),
            shown_copied: None,
            copy_buttons: Vec::new(),
            built: Vec::new(),
            memo,
            policy,
        };
        this.rebuild();
        this
    }
    /// What the document may let through: which links and images are kept,
    /// how HTML written inside the Markdown is read (by default it is
    /// filtered: no script, no event handlers, no `javascript:` links) and
    /// whether a bare `https://...` or `www....` becomes a link. The default
    /// is [`ContentPolicy::default`], the safe policy; an app that trusts its
    /// source changes the rules (see [`ContentPolicy`]).
    pub fn with_content_policy(mut self, policy: ContentPolicy) -> Self {
        if self.policy != policy {
            self.policy = policy;
            self.reread(true);
            self.rebuild();
        }
        self
    }
    /// Changes the content policy while the widget is shown. The document is
    /// read again with the new rules and the widget is marked dirty once; the
    /// same policy again does nothing (no work at rest). Children whose
    /// content did not change are kept, as in [`set_markdown`](Self::set_markdown).
    pub fn set_content_policy(&mut self, policy: ContentPolicy) {
        if self.policy == policy {
            return;
        }
        self.policy = policy;
        if self.reread(true) {
            self.refresh();
        }
    }
    /// The re-read path of a policy change (see `reread_if_changed`;
    /// `set_markdown` keeps the rule through the in-place update):
    /// reads the source again with the current policy only when `changed`, and
    /// returns whether the document is now a different one.
    fn reread(&mut self, changed: bool) -> bool {
        let next = reread_if_changed(changed, &self.doc, || {
            iron_text::to_rich_text_reusing_with_policy(&self.source, &mut self.memo, &self.policy)
        });
        match next {
            Some(doc) => {
                self.doc = doc;
                true
            }
            None => false,
        }
    }
    /// The content policy in use.
    pub fn content_policy(&self) -> &ContentPolicy {
        &self.policy
    }
    /// Function that turns the source of an image into pixels.
    pub fn with_image_resolver(
        mut self,
        resolver: impl Fn(&str) -> Option<ImageSource> + 'static,
    ) -> Self {
        self.resolver = Some(Rc::new(resolver));
        self.rebuild();
        self
    }
    /// Link activation callback (without it, links open through the URL service).
    pub fn with_on_link(self, f: impl FnMut(&str) + 'static) -> Self {
        *self.on_link.borrow_mut() = Some(Box::new(f));
        self
    }
    /// Header on code blocks (default: off), with the
    /// language declared on the fence (only when there is one) and a "copy
    /// code" button (keyboard focus, accessible name and a 48 dp target). The button
    /// copies through [`widget_clipboard`](iron_controls::widget_kit::services::widget_clipboard) and
    /// confirms like the data grid copy: it announces that the code was copied to
    /// the screen reader; the icon becomes a check mark for
    /// [`COPY_CONFIRMATION`](iron_controls::copy_button::COPY_CONFIRMATION), or until
    /// another block is copied or the document changes. The button is an
    /// [`Md3CopyButton`].
    pub fn with_code_copy(mut self, enabled: bool) -> Self {
        self.code_copy = enabled;
        self.rebuild();
        self
    }
    /// Turns text selection on/off (default: on).
    pub fn with_selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self.rebuild();
        self
    }
    /// Source Markdown text.
    pub fn markdown(&self) -> &str {
        &self.source
    }
    /// Parsed document.
    pub fn content(&self) -> &RichText {
        &self.doc
    }
    /// Replaces the Markdown (only rebuilds when it changes). The children of
    /// blocks that did not change are kept (with their layout already done); only the
    /// edited stretch is laid out again. While the text only grows at
    /// the end (a reply streaming in), only the last top-level block that can
    /// still change is read again and the text child grows in place: each
    /// piece costs in proportion to itself, not to the whole message.
    pub fn set_markdown(&mut self, markdown: &str) {
        match markdown.strip_prefix(self.source.as_str()) {
            Some("") => return,
            Some(added) => self.source.push_str(added),
            None => markdown.clone_into(&mut self.source),
        }
        let old_len = self.doc.blocks.len();
        let first = iron_text::update_rich_text_reusing_with_policy(
            &self.source,
            &mut self.memo,
            &self.policy,
            &mut self.doc,
        );
        if let Some(first) = first {
            if !self.append_in_place(first, old_len) {
                self.refresh();
            }
        }
    }

    /// The streaming path of [`refresh`](Self::refresh), in time
    /// proportional to the blocks from `first` on (and to the last child): the
    /// children before the last one are kept untouched. When the new blocks
    /// all go to the last text child, it takes them in place; otherwise the
    /// last child (or nothing, when it did not change) is planned again with
    /// what follows it. `false` when the change reaches further back: `refresh`
    /// does it.
    fn append_in_place(&mut self, first: usize, old_len: usize) -> bool {
        let linked = self.on_link.borrow().is_some();
        if self.built.first().is_some_and(|b| b.linked != linked) {
            return false;
        }
        let Some(last) = self.built.last() else {
            return false;
        };
        let count = match &last.piece {
            Piece::Text(blocks) | Piece::Table(blocks) => blocks.len(),
            Piece::Image(_) | Piece::Code(..) | Piece::Alert(_) => 1,
        };
        let Some(start) = old_len.checked_sub(count) else {
            return false;
        };
        if last.linked != linked || first < start {
            return false;
        }
        let added = self.doc.blocks.get(first..).unwrap_or(&[]);
        let to_text = |block: &Block| match block.kind {
            BlockKind::TableCell { .. } | BlockKind::Alert(_) => false,
            BlockKind::Image => block
                .image_src()
                .and_then(|src| self.resolver.as_ref().and_then(|r| r(src)))
                .is_none(),
            kind => !(self.code_copy && kind.is_code()),
        };
        let in_text = matches!(last.piece, Piece::Text(_))
            && added.iter().all(to_text)
            // A text child left empty only exists for an empty document.
            && !(start > 0 && first == start && added.is_empty());
        if in_text {
            let text = self
                .inner
                .children
                .last_mut()
                .and_then(|c| c.as_any_mut().downcast_mut::<Md3RichText>());
            let run = self.built.last_mut().map(|b| &mut b.piece);
            let (Some(text), Some(Piece::Text(run))) = (text, run) else {
                return false;
            };
            // A paragraph that grew keeps its first spans (all but the
            // last few): only the new ones are copied.
            let kept = if first < old_len {
                self.memo.kept_spans()
            } else {
                0
            };
            let at = first - start;
            let grows = added.first().filter(|grown| {
                kept > 0
                    && run.get(at).is_some_and(|b| {
                        b.kind == grown.kind && b.spans.len() >= kept && grown.spans.len() >= kept
                    })
            });
            if let Some(grown) = grows {
                run.truncate(at + 1);
                if let Some(block) = run.get_mut(at) {
                    block.spans.truncate(kept);
                    block
                        .spans
                        .extend_from_slice(grown.spans.get(kept..).unwrap_or(&[]));
                    block.depth = grown.depth;
                }
                run.extend_from_slice(added.get(1..).unwrap_or(&[]));
            } else {
                run.truncate(at);
                run.extend_from_slice(added);
            }
            if text.selection().is_some() {
                text.clear_selection();
            }
            text.replace_from_span(at, kept, added);
        } else {
            // The plan from a child's start (or from the end, after a child
            // that is not text) is the rest of the plan of the whole document.
            let from = if first == old_len && !matches!(last.piece, Piece::Text(_)) {
                old_len
            } else {
                start
            };
            // Not a boundary when the block at `from` joins the child before it.
            let before = if from == start {
                self.built
                    .len()
                    .checked_sub(2)
                    .and_then(|i| self.built.get(i))
            } else {
                Some(last)
            };
            if let (Some(before), Some(next)) = (before, self.doc.blocks.get(from)) {
                let joins = match before.piece {
                    Piece::Text(_) => to_text(next),
                    Piece::Table(_) => matches!(next.kind, BlockKind::TableCell { .. }),
                    Piece::Image(_) | Piece::Code(..) | Piece::Alert(_) => false,
                };
                if joins {
                    return false;
                }
            }
            if from == start {
                self.inner.children.pop();
                if let Some(Built {
                    copy_button: Some(_),
                    ..
                }) = self.built.pop()
                {
                    self.copy_buttons.pop();
                }
            }
            for planned in self.plan_from(from) {
                let piece = planned.piece.clone();
                let (child, copy_button) = self.build(planned);
                self.inner.children.push(child);
                self.copy_buttons.extend(copy_button);
                self.built.push(Built {
                    piece,
                    linked,
                    copy_button,
                });
            }
        }
        // The copy confirmation goes away with the change, as in `refresh`.
        if let Some(previous) = self.shown_copied.take() {
            self.reset_copy_button(previous);
        }
        self.copied.set(None);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        true
    }

    fn text_widget(&self, blocks: Vec<Block>) -> Md3RichText {
        let handler = self.on_link.clone();
        let mut w = Md3RichText::new(RichText { blocks }).with_selectable(self.selectable);
        if handler.borrow().is_some() {
            w = w.with_on_link(move |href| {
                if let Some(f) = handler.borrow_mut().as_mut() {
                    f(href);
                }
            });
        }
        w
    }

    /// The children the document asks for, in order, without creating widgets.
    fn plan(&self) -> Vec<Planned> {
        self.plan_from(0)
    }

    /// The children for the blocks from `from` on (a child's start in the
    /// plan of the whole document, or its end).
    fn plan_from(&self, from: usize) -> Vec<Planned> {
        if self.code_copy {
            let total = self.doc.blocks.iter().filter(|b| b.kind.is_code()).count();
            self.code_total.set_if_changed(total);
        }
        let mut out = Vec::new();
        let mut run: Vec<Block> = Vec::new();
        let flush = |run: &mut Vec<Block>, out: &mut Vec<Planned>| {
            if !run.is_empty() {
                out.push(Planned::new(Piece::Text(std::mem::take(run))));
            }
        };
        let blocks = self.doc.blocks.get(from..).unwrap_or(&[]);
        let mut i = 0;
        while let Some(block) = blocks.get(i) {
            match block.kind {
                BlockKind::Image => {
                    let image = block
                        .image_src()
                        .and_then(|src| self.resolver.as_ref().and_then(|r| r(src)));
                    match image {
                        Some(source) => {
                            flush(&mut run, &mut out);
                            out.push(Planned {
                                piece: Piece::Image(block.clone()),
                                image: Some(source),
                            });
                        }
                        None => run.push(block.clone()),
                    }
                    i += 1;
                }
                BlockKind::TableCell { .. } => {
                    flush(&mut run, &mut out);
                    let mut cells = Vec::new();
                    while let Some(cell) = blocks.get(i) {
                        if !matches!(cell.kind, BlockKind::TableCell { .. }) {
                            break;
                        }
                        cells.push(cell.clone());
                        i += 1;
                    }
                    out.push(Planned::new(Piece::Table(cells)));
                }
                kind if self.code_copy && kind.is_code() => {
                    flush(&mut run, &mut out);
                    let nth = self
                        .doc
                        .blocks
                        .get(..from + i)
                        .map_or(0, |b| b.iter().filter(|b| b.kind.is_code()).count())
                        + 1;
                    out.push(Planned::new(Piece::Code(block.clone(), nth)));
                    i += 1;
                }
                BlockKind::Alert(_) => {
                    flush(&mut run, &mut out);
                    out.push(Planned::new(Piece::Alert(block.clone())));
                    i += 1;
                }
                _ => {
                    run.push(block.clone());
                    i += 1;
                }
            }
        }
        if !run.is_empty() || (out.is_empty() && from == 0) {
            out.push(Planned::new(Piece::Text(run)));
        }
        out
    }

    /// The widget of a planned child (and the copy button, if any).
    fn build(&mut self, planned: Planned) -> (Box<dyn Widget>, Option<WidgetId>) {
        match planned.piece {
            Piece::Text(blocks) => (Box::new(self.text_widget(blocks)), None),
            Piece::Image(block) => {
                let Some(source) = planned.image else {
                    return (Box::new(self.text_widget(vec![block])), None);
                };
                (Box::new(markdown_image(&block, source).0), None)
            }
            Piece::Table(cells) => {
                let mut rows: Vec<Vec<(Block, bool)>> = Vec::new();
                for cell in cells {
                    let BlockKind::TableCell { column, header, .. } = cell.kind else {
                        continue;
                    };
                    if column == 0 || rows.is_empty() {
                        rows.push(Vec::new());
                    }
                    let mut b = cell;
                    b.kind = BlockKind::Paragraph;
                    if header {
                        for s in &mut b.spans {
                            s.style.weight = 700;
                        }
                    }
                    if let Some(r) = rows.last_mut() {
                        r.push((b, header));
                    }
                }
                (Box::new(self.table(rows)), None)
            }
            Piece::Code(block, nth) => {
                let (code, button) = self.code_with_header(&block, nth);
                (Box::new(code), Some(button))
            }
            Piece::Alert(block) => {
                // Box with a border, icon and title; the body is a paragraph.
                let BlockKind::Alert(kind) = block.kind else {
                    return (Box::new(self.text_widget(vec![block])), None);
                };
                let body = (!block.spans.is_empty()).then(|| {
                    let mut paragraph = block.clone();
                    paragraph.kind = BlockKind::Paragraph;
                    self.text_widget(vec![paragraph])
                });
                (Box::new(MarkdownAlertBox::new(kind, body)), None)
            }
        }
    }

    /// Rebuilds all children (option, language or resolver change).
    fn rebuild(&mut self) {
        self.copied.set(None);
        self.shown_copied = None;
        let linked = self.on_link.borrow().is_some();
        let mut children: Vec<Box<dyn Widget>> = Vec::new();
        let mut built = Vec::new();
        for planned in self.plan() {
            let piece = planned.piece.clone();
            let (child, copy_button) = self.build(planned);
            children.push(child);
            built.push(Built {
                piece,
                linked,
                copy_button,
            });
        }
        self.finish(children, built);
    }

    /// After the Markdown changes, keeps the children of the blocks that are equal
    /// at the start and at the end (same widget, same id, layout already done). In the middle,
    /// a text span that remains a text span at the same position swaps
    /// only its content ([`Md3RichText::set_content`], which re-lays out only the
    /// changed blocks); the rest is created anew.
    fn refresh(&mut self) {
        // The copy confirmation goes away with the change, as in the rebuild.
        if let Some(previous) = self.shown_copied.take() {
            self.reset_copy_button(previous);
        }
        self.copied.set(None);
        let linked = self.on_link.borrow().is_some();
        let planned = self.plan();
        let mut old: Vec<Option<Box<dyn Widget>>> = std::mem::take(&mut self.inner.children)
            .into_iter()
            .map(Some)
            .collect();
        let old_built = std::mem::take(&mut self.built);
        let same = |b: &Built, p: &Planned| b.linked == linked && b.piece == p.piece;
        let shared = planned.len().min(old_built.len());
        let prefix = old_built
            .iter()
            .zip(&planned)
            .take_while(|(b, p)| same(b, p))
            .count();
        let suffix = old_built
            .iter()
            .rev()
            .zip(planned.iter().rev())
            .take(shared - prefix)
            .take_while(|(b, p)| same(b, p))
            .count();
        let (new_len, old_len) = (planned.len(), old_built.len());
        let mut children: Vec<Box<dyn Widget>> = Vec::with_capacity(new_len);
        let mut built = Vec::with_capacity(new_len);
        for (i, planned) in planned.into_iter().enumerate() {
            // Same start and end: the same child.
            let kept = if i < prefix {
                Some(i)
            } else if i >= new_len - suffix {
                Some(old_len - (new_len - i))
            } else {
                None
            };
            let moved = kept.and_then(|j| {
                let child = old.get_mut(j).and_then(Option::take)?;
                Some((child, old_built.get(j)?.clone()))
            });
            if let Some((child, b)) = moved {
                children.push(child);
                built.push(b);
                continue;
            }
            // Middle: a text span at the same position changes only its content.
            if let Some(child) =
                self.reuse_text(&mut old, &old_built, i, old_len - suffix, &planned)
            {
                children.push(child);
                built.push(Built {
                    piece: planned.piece,
                    linked,
                    copy_button: None,
                });
                continue;
            }
            let piece = planned.piece.clone();
            let (child, copy_button) = self.build(planned);
            children.push(child);
            built.push(Built {
                piece,
                linked,
                copy_button,
            });
        }
        self.finish(children, built);
    }

    /// The old child `j` (before `end`, the start of the equal tail) if it and
    /// the new one are text spans with the same link binding; already with the
    /// new content and no selection, like a freshly created child.
    fn reuse_text(
        &self,
        old: &mut [Option<Box<dyn Widget>>],
        old_built: &[Built],
        j: usize,
        end: usize,
        planned: &Planned,
    ) -> Option<Box<dyn Widget>> {
        let Piece::Text(blocks) = &planned.piece else {
            return None;
        };
        let linked = self.on_link.borrow().is_some();
        let b = old_built.get(j)?;
        if j >= end || b.linked != linked || !matches!(b.piece, Piece::Text(_)) {
            return None;
        }
        let mut child = old.get_mut(j)?.take()?;
        let text = child.as_any_mut().downcast_mut::<Md3RichText>()?;
        if text.selection().is_some() {
            text.clear_selection();
        }
        text.set_content(RichText {
            blocks: blocks.clone(),
        });
        Some(child)
    }

    fn finish(&mut self, children: Vec<Box<dyn Widget>>, built: Vec<Built>) {
        self.copy_buttons = built.iter().filter_map(|b| b.copy_button).collect();
        self.inner.children = children;
        self.built = built;
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    fn table(&self, rows: Vec<Vec<(Block, bool)>>) -> FlexContainer {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        // A table, its rows and cells, so the reader moves by cell and
        // two cells with the same text are two places of the table.
        let mut table = FlexContainer::col().with_accessible_role(AccessibilityRole::Table);
        table.style.width = CssValue::Percent(100.0);
        table.style.flex_shrink = 0.0;
        table.style.gap_row = CssValue::Dp(4.0);
        for row in rows {
            let mut r = FlexContainer::row().with_accessible_role(AccessibilityRole::Row);
            r.style.width = CssValue::Percent(100.0);
            r.style.flex_shrink = 0.0;
            r.style.gap_col = CssValue::Dp(12.0);
            for (cell, header) in row.into_iter().take(cols) {
                let role = if header {
                    AccessibilityRole::ColumnHeader
                } else {
                    AccessibilityRole::Cell
                };
                let mut w = self.text_widget(vec![cell]).with_accessible_role(role);
                w.style.width = CssValue::Percent(100.0 / cols as f32);
                w.style.flex_shrink = 1.0;
                r.add_child(w);
            }
            table.add_child(r);
        }
        table
    }

    /// Code block with a header: language (if the fence declares one)
    /// and a copy button.
    fn code_with_header(&self, block: &Block, nth: usize) -> (FlexContainer, WidgetId) {
        let mut header = FlexContainer::row();
        header.style.width = CssValue::Percent(100.0);
        header.style.flex_shrink = 0.0;
        header.style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        header.style.justify_content = Some(iron_engine_core::layout::JustifyContent::SpaceBetween);
        match block.kind {
            BlockKind::FencedCode(lang) if !lang.is_empty() => header.add_child(
                Md3Text::new(lang.as_str())
                    .with_role(super::paint::CODE_LABEL_ROLE)
                    .with_color_role(md3_design::ColorRole::OnSurfaceVariant),
            ),
            _ => header.add_child(FlexContainer::row()),
        }
        // The shared copy button (same icon button, names and
        // announcement); only one block shows the confirmation at a time.
        let copied = self.copied.clone();
        // With several code blocks, each button says which one it copies.
        let (total, strings) = (self.code_total, self.strings);
        let label = iron_engine_core::core::prop::Prop::Derived(Rc::new(move || {
            let total = total.get();
            if total > 1 {
                iron_engine_core::locale::fill(
                    strings.md_copy_code_nth_template,
                    &[&nth.to_string(), &total.to_string()],
                )
            } else {
                strings.md_copy_code.to_owned()
            }
        }));
        let button = Md3CopyButton::new(block.text())
            .with_label(label)
            .with_copied_label(self.strings.md_code_copied);
        let id = button.id();
        header.add_child(button.with_on_copied(move || copied.set(Some(id))));
        let mut column = FlexContainer::col();
        column.style.width = CssValue::Percent(100.0);
        column.style.flex_shrink = 0.0;
        column.add_child(header);
        column.add_child(self.text_widget(vec![block.clone()]));
        (column, id)
    }

    /// Gives the header of every code block the label padding of the theme in
    /// force (the headers are built without it, so a rebuild or a new theme
    /// ends up with the same boxes).
    fn sync_code_headers(&mut self, padding: f32) {
        let want = CssValue::Dp(padding);
        // Looked at without the mutable access, which counts as a change of
        // the child: at rest nothing is touched and the frame is skipped.
        let stale = self
            .inner
            .children
            .iter()
            .zip(&self.built)
            .any(|(child, built)| {
                matches!(built.piece, Piece::Code(..))
                    && child
                        .downcast_ref::<FlexContainer>()
                        .and_then(|column| column.children.first())
                        .and_then(|h| h.downcast_ref::<FlexContainer>())
                        .is_some_and(|header| header.style.padding_left != want)
            });
        if !stale {
            return;
        }
        let mut changed = false;
        for (child, built) in self.inner.children.iter_mut().zip(&self.built) {
            if !matches!(built.piece, Piece::Code(..)) {
                continue;
            }
            let Some(column) = child.as_any_mut().downcast_mut::<FlexContainer>() else {
                continue;
            };
            let Some(header) = column
                .children
                .first_mut()
                .and_then(|h| h.as_any_mut().downcast_mut::<FlexContainer>())
            else {
                continue;
            };
            if header.style.padding_left != want {
                header.style.padding_left = want.clone();
                header.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
                column.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
                changed = true;
            }
        }
        if changed {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Ends the confirmation of copy button `id` (back to the copy icon).
    fn reset_copy_button(&mut self, id: WidgetId) {
        fn walk(w: &mut dyn Widget, id: WidgetId) -> Option<&mut Md3CopyButton> {
            if w.id() == id {
                return w.as_any_mut().downcast_mut::<Md3CopyButton>();
            }
            w.children_mut()
                .iter_mut()
                .find_map(|c| walk(c.as_mut(), id))
        }
        let found = self
            .inner
            .children_mut()
            .iter_mut()
            .find_map(|c| walk(c.as_mut(), id));
        if let Some(button) = found {
            button.reset();
        }
    }
}

/// The blocks a child of `Md3Markdown` shows. Two children with the
/// same piece (and the same link binding) draw identically: the old one will do.
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    /// Span of consecutive blocks in an `Md3RichText`.
    Text(Vec<Block>),
    /// Resolved image (without resolution, the image stays in the text span).
    Image(Block),
    /// Cells of a table.
    Table(Vec<Block>),
    /// Code block with a header and a copy button; its position among
    /// the document's code blocks and how many there are (the button's name
    /// tells them apart).
    Code(Block, usize),
    /// GitHub alert.
    Alert(Block),
}

/// A child to create: the piece and, for images, the already resolved pixels.
struct Planned {
    piece: Piece,
    image: Option<ImageSource>,
}

impl Planned {
    fn new(piece: Piece) -> Self {
        Self { piece, image: None }
    }
}

/// A created child: the piece, whether it was born with the link callback, and the
/// copy button it has.
#[derive(Debug, Clone)]
struct Built {
    piece: Piece,
    linked: bool,
    copy_button: Option<WidgetId>,
}

impl Widget for Md3Markdown {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(self.inner.children())
    }
    fn tick_idle(&self) -> bool {
        self.retained.idle(self.inner.children())
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        let strings = c.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            // Name and tooltip of the copy buttons in the new language.
            if self.code_copy {
                self.rebuild();
            }
        }
        self.sync_code_headers(c.ui_metrics.components().rich_text.code_label_padding);
        let style = self.inner.style.clone();
        let key = RetainedContainer::children_key(self.inner.children());
        if self.retained.clean(self.inner.children()) {
            if let Some(node) = self.retained.recall(e, c, &style, key) {
                return node;
            }
        }
        let start = e.slot_cursor();
        let node = self.inner.laid_out(e, c);
        self.retained.record(e, start, node, c, &style, key)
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
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        // After the click that copied (the Md3CopyButton already shows the
        // confirmation), the previous one goes back to the copy icon.
        let now = self.copied.get();
        if now != self.shown_copied {
            if let Some(previous) = self.shown_copied {
                self.reset_copy_button(previous);
            }
            self.shown_copied = now;
            self.retained.mark(Dirty::PAINT);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.inner.tick(dt)
    }
}

// ======================================================================
// Md3MarkdownEditor
// ======================================================================

/// Layout of the Markdown editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum MarkdownLayout {
    /// Side by side; below [`Md3MarkdownEditor::COMPACT_WIDTH`] it becomes a
    /// toggle between code and preview.
    #[default]
    Auto,
    /// Preview and code side by side.
    SideBySide,
    /// Source code only.
    SourceOnly,
    /// Preview only.
    PreviewOnly,
}

#[derive(Default)]
struct Shared {
    commands: RefCell<Vec<Tool>>,
    toggle: Cell<bool>,
}

/// Markdown editor: source code with (Markdown) highlighting and a
/// live preview side by side, an icon bar that acts on the
/// selection (undo, heading, bold, italic, strikethrough, code, lists,
/// tasks, quote, link, table and horizontal rule) and
/// preview scrolling that follows the code's.
pub struct Md3MarkdownEditor {
    inner: FlexContainer,
    retained: RetainedContainer,
    shared: Rc<Shared>,
    /// Panel parked outside the tree (compact mode).
    parked: Option<Box<dyn Widget>>,
    layout_mode: MarkdownLayout,
    show_preview: bool,
    width: Option<f32>,
    height: f32,
    last_text: String,
    /// Revision of the code editor at the last `sync`.
    last_revision: u64,
    last_scroll: usize,
    editor_id: WidgetId,
    preview_id: WidgetId,
    scroll_id: WidgetId,
    strings: &'static UiStrings,
    on_change: Option<ChangeHandler>,
}

impl std::fmt::Debug for Md3MarkdownEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3MarkdownEditor")
            .field("layout", &self.layout_mode)
            .field("show_preview", &self.show_preview)
            .finish_non_exhaustive()
    }
}

#[cfg_attr(feature = "inspector", track_caller)]
fn pane(child: Box<dyn Widget>, height: f32) -> FlexContainer {
    let mut p = FlexContainer::col();
    p.style.width = CssValue::Percent(50.0);
    p.style.height = CssValue::Dp(height);
    p.style.flex_shrink = 1.0;
    p.style.flex_grow = 1.0;
    p.add_child_box(child);
    p
}

/// Action of a toolbar button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Command(MarkdownCommand),
    Undo,
    Redo,
}

/// Toolbar buttons, in groups (history, text, blocks, insert): Material
/// symbol, label (accessible name and tooltip) and action.
fn toolbar_groups(s: &UiStrings) -> [Vec<(&'static str, &'static str, Tool)>; 4] {
    use MarkdownCommand as C;
    [
        vec![
            ("undo", s.md_undo, Tool::Undo),
            ("redo", s.md_redo, Tool::Redo),
        ],
        vec![
            ("format_h1", s.md_heading, Tool::Command(C::Heading)),
            ("format_bold", s.md_bold, Tool::Command(C::Bold)),
            ("format_italic", s.md_italic, Tool::Command(C::Italic)),
            (
                "format_strikethrough",
                s.md_strikethrough,
                Tool::Command(C::Strikethrough),
            ),
            ("code", s.md_code, Tool::Command(C::Code)),
        ],
        vec![
            (
                "format_list_bulleted",
                s.md_bullet_list,
                Tool::Command(C::BulletList),
            ),
            (
                "format_list_numbered",
                s.md_numbered_list,
                Tool::Command(C::NumberedList),
            ),
            ("checklist", s.md_task_list, Tool::Command(C::TaskList)),
            ("format_quote", s.md_quote, Tool::Command(C::Quote)),
        ],
        vec![
            ("link", s.md_link, Tool::Command(C::Link)),
            ("table", s.md_table, Tool::Command(C::Table)),
            (
                "horizontal_rule",
                s.md_horizontal_rule,
                Tool::Command(C::HorizontalRule),
            ),
        ],
    ]
}

/// Toolbar icon button with an accessible name and a tooltip in the current language.
#[cfg_attr(feature = "inspector", track_caller)]
fn tool_button(icon: &'static str, label: &str) -> Md3IconButton {
    Md3IconButton::new(icon, label)
        .with_symbol(icon)
        .with_tooltip(label)
}

/// The symbol font draws the icon `icon`. Without it (the web gallery does not
/// embed it) the toolbar uses text buttons, which remain legible.
fn symbol_drawn(icon: &str) -> bool {
    md3_icons::MaterialSymbolStyle::Outlined.is_available()
        && md3_icons::find_symbol(icon).is_some()
}

/// Toolbar button: icon with a tooltip when the font exists, otherwise text.
#[cfg_attr(feature = "inspector", track_caller)]
fn tool_widget(icon: &'static str, label: &str, on_click: impl Fn() + 'static) -> Box<dyn Widget> {
    if symbol_drawn(icon) {
        Box::new(tool_button(icon, label).with_on_click(on_click))
    } else {
        Box::new(Md3Button::new(label.to_owned(), ButtonVariant::Text).with_on_click(on_click))
    }
}

/// Byte of the flat grapheme index (`\n` counts as 1).
fn byte_of_flat(text: &str, flat: usize) -> usize {
    iron_engine_core::text::grapheme_clusters(text)
        .iter()
        .take(flat)
        .map(|g| g.len())
        .sum()
}

/// Flat grapheme index of a byte.
fn flat_of_byte(text: &str, byte: usize) -> usize {
    let mut at = 0;
    let mut n = 0;
    for g in iron_engine_core::text::grapheme_clusters(text) {
        if at >= byte {
            break;
        }
        at += g.len();
        n += 1;
    }
    n
}

impl Md3MarkdownEditor {
    /// Material symbols of the toolbar, for the app's font subset
    /// (`iron icons`, `include` of `icons.toml`). Without the font, the toolbar uses text.
    pub const TOOLBAR_SYMBOLS: [&'static str; 14] = [
        "undo",
        "redo",
        "format_h1",
        "format_bold",
        "format_italic",
        "format_strikethrough",
        "code",
        "format_list_bulleted",
        "format_list_numbered",
        "checklist",
        "format_quote",
        "link",
        "table",
        "horizontal_rule",
    ];

    /// Below this width (dp) the `Auto` mode toggles instead of splitting.
    pub const COMPACT_WIDTH: f32 = 600.0;

    /// Creates the editor with the Markdown text `markdown`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(markdown: &str) -> Self {
        let height = 420.0;
        let shared = Rc::new(Shared::default());
        let strings = UiStrings::of(Locale::default());
        let editor = Md3CodeEditor::from_text(markdown)
            .with_language(Language::Markdown)
            .with_height(CssValue::Percent(100.0));
        let editor_id = editor.id;
        let last_revision = editor.revision();
        let preview = Md3Markdown::new(markdown);
        let preview_id = preview.id();
        let mut scroll = Md3ScrollView::new(preview);
        scroll.style.height = CssValue::Percent(100.0);
        let scroll_id = scroll.id();

        let mut toolbar = FlexContainer::row();
        toolbar.style.gap_col = CssValue::Dp(12.0);
        // Wrapped lines: the 40 dp button keeps its 48 dp touch area.
        toolbar.style.gap_row = CssValue::Dp(4.0);
        toolbar.style.flex_shrink = 0.0;
        toolbar.style.wrap = iron_engine_core::layout::FlexWrap::Wrap;
        for group in toolbar_groups(strings) {
            let mut row = FlexContainer::row();
            row.style.flex_shrink = 0.0;
            for (icon, label, tool) in group {
                let s = shared.clone();
                row.add_child_box(tool_widget(icon, label, move || {
                    s.commands.borrow_mut().push(tool)
                }));
            }
            toolbar.add_child(row);
        }
        let s = shared.clone();
        toolbar.add_child(
            Md3Button::new(strings.md_show_preview.to_owned(), ButtonVariant::Tonal)
                .with_on_click(move || s.toggle.set(true)),
        );

        let mut body = FlexContainer::row();
        body.style.width = CssValue::Percent(100.0);
        body.style.gap_col = CssValue::Dp(8.0);
        body.style.flex_shrink = 0.0;
        body.add_child(pane(Box::new(editor), height));
        body.add_child(pane(Box::new(scroll), height));

        let mut inner = FlexContainer::col();
        inner.style.width = CssValue::Percent(100.0);
        inner.style.gap_row = CssValue::Dp(8.0);
        inner.style.flex_shrink = 0.0;
        inner.add_child(toolbar);
        inner.add_child(body);
        Self {
            inner,
            retained: RetainedContainer::new(),
            shared,
            parked: None,
            layout_mode: MarkdownLayout::Auto,
            show_preview: false,
            width: None,
            height,
            last_text: markdown.to_owned(),
            last_revision,
            last_scroll: 0,
            editor_id,
            preview_id,
            scroll_id,
            strings,
            on_change: None,
        }
    }

    /// Sets the editor's layout mode.
    pub fn with_layout(mut self, layout: MarkdownLayout) -> Self {
        self.layout_mode = layout;
        self.apply_layout();
        self
    }
    /// Sets the height of the panels, in dp (minimum 120).
    pub fn with_height(mut self, height: f32) -> Self {
        self.height = height.max(120.0);
        let h = self.height;
        for p in self.panes_mut() {
            p.style.height = CssValue::Dp(h);
        }
        self
    }
    /// Callback on every text change (after the event that caused it).
    pub fn with_on_change(mut self, f: impl FnMut(&str) + 'static) -> Self {
        self.on_change = Some(Box::new(f));
        self
    }
    /// Resolves images of the preview.
    pub fn with_image_resolver(
        mut self,
        resolver: impl Fn(&str) -> Option<ImageSource> + 'static,
    ) -> Self {
        let resolver: ImageResolver = Rc::new(resolver);
        if let Some(p) = self.preview_mut() {
            p.resolver = Some(resolver);
            p.rebuild();
        }
        self
    }
    /// Content policy of the preview (see [`Md3Markdown::with_content_policy`]).
    /// The source text is never changed by it: only what the preview shows.
    pub fn with_content_policy(mut self, policy: ContentPolicy) -> Self {
        self.set_content_policy(policy);
        self
    }
    /// Changes the content policy of the preview; the preview is read again and
    /// marked once, and the same policy again does nothing.
    pub fn set_content_policy(&mut self, policy: ContentPolicy) {
        if let Some(p) = self.preview_mut() {
            let before = p.content_policy().clone();
            p.set_content_policy(policy);
            if *p.content_policy() != before {
                self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
            }
        }
    }
    /// The content policy of the preview.
    pub fn content_policy(&self) -> Option<&ContentPolicy> {
        self.preview().map(Md3Markdown::content_policy)
    }
    /// Current Markdown text.
    pub fn text(&self) -> String {
        self.editor().map(Md3CodeEditor::text).unwrap_or_default()
    }
    /// Replaces the text (becomes one undo step).
    pub fn set_text(&mut self, markdown: &str) {
        if let Some(e) = self.editor_mut() {
            e.replace_text_with_selection(markdown, 0, 0);
        }
        self.sync();
    }
    /// The source code editor.
    pub fn editor(&self) -> Option<&Md3CodeEditor> {
        self.find(self.editor_id)
            .and_then(|w| w.as_any().downcast_ref::<Md3CodeEditor>())
    }
    /// Source code editor, mutable, if it exists.
    pub fn editor_mut(&mut self) -> Option<&mut Md3CodeEditor> {
        let id = self.editor_id;
        self.find_mut(id)
            .and_then(|w| w.as_any_mut().downcast_mut::<Md3CodeEditor>())
    }
    /// The preview.
    pub fn preview(&self) -> Option<&Md3Markdown> {
        self.find(self.preview_id)
            .and_then(|w| w.as_any().downcast_ref::<Md3Markdown>())
    }
    fn preview_mut(&mut self) -> Option<&mut Md3Markdown> {
        let id = self.preview_id;
        self.find_mut(id)
            .and_then(|w| w.as_any_mut().downcast_mut::<Md3Markdown>())
    }
    /// Vertical offset of the preview (dp).
    pub fn preview_scroll(&self) -> f32 {
        self.find(self.scroll_id)
            .and_then(|w| w.as_any().downcast_ref::<Md3ScrollView>())
            .map_or(0.0, Md3ScrollView::scroll_offset)
    }
    /// The preview is visible (side by side or toggled).
    pub fn is_preview_visible(&self) -> bool {
        match self.effective() {
            Mode::Split => true,
            Mode::Source => false,
            Mode::Preview => true,
        }
    }
    /// The source code is visible.
    pub fn is_source_visible(&self) -> bool {
        self.effective() != Mode::Preview
    }
    /// Toggles code ↔ preview (compact mode).
    pub fn toggle_preview(&mut self) {
        self.show_preview = !self.show_preview;
        self.apply_layout();
    }
    /// Applies a toolbar command to the source code selection.
    pub fn apply(&mut self, cmd: MarkdownCommand) {
        let Some(editor) = self.editor_mut() else {
            return;
        };
        let text = editor.text();
        let range = editor.selected_range();
        let focus = editor.cursor_index();
        let anchor = if focus == range.start {
            range.end
        } else {
            range.start
        };
        let (a, f) = (byte_of_flat(&text, anchor), byte_of_flat(&text, focus));
        let (new_text, sel) = apply_markdown_command(&text, a.min(f)..a.max(f), cmd);
        let (s0, s1) = (
            flat_of_byte(&new_text, sel.start),
            flat_of_byte(&new_text, sel.end),
        );
        editor.replace_text_with_selection(&new_text, s0, s1);
        self.sync();
    }

    fn find(&self, id: WidgetId) -> Option<&dyn Widget> {
        let mut found = None;
        for child in self.inner.children() {
            if let Some(w) = iron_engine_core::core::widget::find_widget(child.as_ref(), id) {
                found = Some(w);
                break;
            }
        }
        if found.is_none() {
            if let Some(p) = &self.parked {
                found = iron_engine_core::core::widget::find_widget(p.as_ref(), id);
            }
        }
        found
    }

    fn find_mut(&mut self, id: WidgetId) -> Option<&mut dyn Widget> {
        fn walk(w: &mut dyn Widget, id: WidgetId) -> Option<&mut dyn Widget> {
            if w.id() == id {
                return Some(w);
            }
            for c in w.children_mut() {
                if let Some(found) = walk(c.as_mut(), id) {
                    return Some(found);
                }
            }
            None
        }
        let in_tree = self
            .inner
            .children()
            .iter()
            .any(|c| iron_engine_core::core::widget::find_widget(c.as_ref(), id).is_some());
        if in_tree {
            for c in self.inner.children_mut() {
                if let Some(found) = walk(c.as_mut(), id) {
                    return Some(found);
                }
            }
            None
        } else {
            self.parked.as_mut().and_then(|p| walk(p.as_mut(), id))
        }
    }

    fn body_mut(&mut self) -> Option<&mut FlexContainer> {
        self.inner
            .children
            .get_mut(1)
            .and_then(|b| b.as_any_mut().downcast_mut::<FlexContainer>())
    }

    fn panes_mut(&mut self) -> Vec<&mut FlexContainer> {
        let mut out = Vec::new();
        if let Some(body) = self
            .inner
            .children
            .get_mut(1)
            .and_then(|b| b.as_any_mut().downcast_mut::<FlexContainer>())
        {
            for c in body.children.iter_mut() {
                if let Some(p) = c.as_any_mut().downcast_mut::<FlexContainer>() {
                    out.push(p);
                }
            }
        }
        if let Some(p) = self
            .parked
            .as_mut()
            .and_then(|p| p.as_any_mut().downcast_mut::<FlexContainer>())
        {
            out.push(p);
        }
        out
    }

    fn effective(&self) -> Mode {
        let compact = self.width.is_some_and(|w| w < Self::COMPACT_WIDTH);
        match self.layout_mode {
            MarkdownLayout::SideBySide => Mode::Split,
            MarkdownLayout::SourceOnly => Mode::Source,
            MarkdownLayout::PreviewOnly => Mode::Preview,
            _ if !compact => Mode::Split,
            _ if self.show_preview => Mode::Preview,
            _ => Mode::Source,
        }
    }

    /// Puts the panels of the current mode in the tree (the other one stays parked).
    fn apply_layout(&mut self) {
        let mode = self.effective();
        let editor_id = self.editor_id;
        let parked = self.parked.take();
        let Some(body) = self.body_mut() else {
            return;
        };
        let mut panes: Vec<Box<dyn Widget>> = std::mem::take(&mut body.children);
        if let Some(p) = parked {
            panes.push(p);
        }
        // Stable order: code first.
        panes.sort_by_key(|p| {
            iron_engine_core::core::widget::find_widget(p.as_ref(), editor_id).is_none()
        });
        let mut keep = Vec::new();
        let mut rest = None;
        for (i, p) in panes.into_iter().enumerate() {
            let visible = match mode {
                Mode::Split => true,
                Mode::Source => i == 0,
                Mode::Preview => i == 1,
            };
            if visible {
                keep.push(p);
            } else {
                rest = Some(p);
            }
        }
        let width = if keep.len() > 1 { 50.0 } else { 100.0 };
        for p in &mut keep {
            if let Some(f) = p.as_any_mut().downcast_mut::<FlexContainer>() {
                f.style.width = CssValue::Percent(width);
            }
        }
        body.children = keep;
        body.mark_dirty(Dirty::LAYOUT);
        self.parked = rest;
        // Labels (current language) and the one of the toggle button.
        let toggle = if mode == Mode::Preview {
            self.strings.md_show_source
        } else {
            self.strings.md_show_preview
        };
        let groups = toolbar_groups(self.strings);
        if let Some(bar) = self
            .inner
            .children
            .first_mut()
            .and_then(|t| t.as_any_mut().downcast_mut::<FlexContainer>())
        {
            for (child, group) in bar.children.iter_mut().zip(groups.iter()) {
                let Some(row) = child.as_any_mut().downcast_mut::<FlexContainer>() else {
                    continue;
                };
                for (button, &(icon, label, _)) in row.children.iter_mut().zip(group) {
                    if let Some(b) = button.as_any_mut().downcast_mut::<Md3IconButton>() {
                        if b.accessible_name != label {
                            let on_click = b.on_click.clone();
                            let id = b.id;
                            let mut next = tool_button(icon, label);
                            next.id = id;
                            next.on_click = on_click;
                            *b = next;
                        }
                    } else if let Some(b) = button.as_any_mut().downcast_mut::<Md3Button>() {
                        b.set_label(label);
                    }
                }
            }
            if let Some(b) = bar
                .children
                .last_mut()
                .and_then(|t| t.as_any_mut().downcast_mut::<Md3Button>())
            {
                b.set_label(toggle);
            }
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// After an event: pending commands, toggling, new analysis and
    /// synchronized scrolling.
    fn sync(&mut self) {
        let tools: Vec<Tool> = self.shared.commands.borrow_mut().drain(..).collect();
        for tool in tools {
            match tool {
                Tool::Command(cmd) => self.apply(cmd),
                Tool::Undo => {
                    self.editor_mut().map(Md3CodeEditor::undo);
                }
                Tool::Redo => {
                    self.editor_mut().map(Md3CodeEditor::redo);
                }
            }
        }
        if self.shared.toggle.replace(false) {
            self.toggle_preview();
        }
        // The text is built only when the editor's revision moved (the
        // editor's text changes only through its own methods, which advance it).
        let (text, revision, offset, lines) = match self.editor() {
            Some(e) => {
                let revision = e.revision();
                let text = (revision != self.last_revision).then(|| e.text());
                (text, revision, e.scroll_line_offset, e.lines().len())
            }
            None => return,
        };
        self.last_revision = revision;
        if let Some(text) = text.filter(|t| *t != self.last_text) {
            if let Some(p) = self.preview_mut() {
                p.set_markdown(&text);
            }
            if let Some(f) = self.on_change.as_mut() {
                f(&text);
            }
            self.last_text = text;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        if offset != self.last_scroll {
            self.last_scroll = offset;
            let fraction = offset as f32 / lines.saturating_sub(1).max(1) as f32;
            let id = self.scroll_id;
            if let Some(scroll) = self
                .find_mut(id)
                .and_then(|w| w.as_any_mut().downcast_mut::<Md3ScrollView>())
            {
                let max = scroll.controller().max_offset().1;
                scroll.scroll_to(max * fraction.clamp(0.0, 1.0));
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Split,
    Source,
    Preview,
}

impl Widget for Md3MarkdownEditor {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(self.inner.children())
    }
    fn tick_idle(&self) -> bool {
        self.retained.idle(self.inner.children())
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let before = self.effective();
        self.width = boxes.get(&self.id()).map(|r| r.width);
        let child = self.inner.prepare_layout(boxes);
        let changed = before != self.effective();
        if changed {
            self.apply_layout();
        }
        changed || child
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        let before = self.effective();
        self.width = boxes.get(&self.id()).map(|r| r.width);
        if before != self.effective() {
            self.apply_layout();
        }
        self.inner.update_layout_boxes(boxes);
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        let strings = c.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            self.apply_layout();
        }
        let style = self.inner.style.clone();
        let key = RetainedContainer::children_key(self.inner.children());
        if self.retained.clean(self.inner.children()) {
            if let Some(node) = self.retained.recall(e, c, &style, key) {
                return node;
            }
        }
        let start = e.slot_cursor();
        let node = self.inner.laid_out(e, c);
        self.retained.record(e, start, node, c, &style, key)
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
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        self.sync();
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.inner.tick(dt)
    }
    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id(), AccessibilityRole::Group, r)
                .with_label(self.strings.markdown_editor_label),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::widget::{render_widget_tree, RenderOutput, TextDrawCommand};

    /// Window without a host: the same layout engine between frames, as the host does.
    struct Window {
        engine: LayoutEngine,
        theme: ThemeManager,
        text: Vec<TextDrawCommand>,
        prims: Vec<GpuPrimitiveInstance>,
        boxes: LayoutBoxes,
    }

    impl Window {
        fn new() -> Self {
            Self {
                engine: LayoutEngine::new(),
                theme: ThemeManager::default(),
                text: Vec::new(),
                prims: Vec::new(),
                boxes: LayoutBoxes::default(),
            }
        }

        /// Two frames: the second settles the width of the texts.
        fn frames(&mut self, root: &mut Box<dyn Widget>) {
            for _ in 0..2 {
                self.text.clear();
                self.prims.clear();
                let ctx = CssContext::new(900.0, 600.0).with_ui_metrics(self.theme.ui_metrics());
                render_widget_tree(
                    root,
                    &mut self.engine,
                    &ctx,
                    &self.theme,
                    900.0,
                    600.0,
                    &mut RenderOutput::new(
                        &mut self.prims,
                        &mut self.text,
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut Vec::new(),
                        &mut self.boxes,
                    ),
                );
            }
        }

        /// What was drawn, comparable across trees with different ids.
        fn drawn(&self) -> Vec<(String, i32, i32)> {
            self.text
                .iter()
                .map(|t| {
                    (
                        t.text.to_string(),
                        (t.x * 64.0) as i32,
                        (t.baseline_y * 64.0) as i32,
                    )
                })
                .collect()
        }
    }

    /// Long document: headings, paragraphs, lists, code, quote and table.
    fn document(paragraph: &str) -> String {
        let mut doc = String::new();
        for s in 0..30 {
            doc.push_str(&format!(
                "## Seção {s}\n\nTexto **forte**, `código` {s} e [link](https://example.com/{s}).\n\n"
            ));
            if s == 15 {
                doc.push_str(paragraph);
                doc.push_str("\n\n");
            }
            doc.push_str(&format!(
                "- item {s}\n- outro\n\n```rust\nfn f{s}() {{}}\n```\n\n"
            ));
            if s % 10 == 0 {
                doc.push_str("> citação\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n");
            }
        }
        doc
    }

    /// The 900 × 600 window with `child` filling everything (without the fixed
    /// container, the root would shrink to the minimum text width).
    #[cfg_attr(feature = "inspector", track_caller)]
    fn sized(child: impl Widget + 'static) -> Box<dyn Widget> {
        let mut window = FlexContainer::col().with_child(child);
        window.style.width = CssValue::Dp(900.0);
        window.style.height = CssValue::Dp(600.0);
        Box::new(window)
    }

    fn markdown(root: &mut Box<dyn Widget>) -> Option<&mut Md3Markdown> {
        root.children_mut()
            .first_mut()?
            .as_any_mut()
            .downcast_mut::<Md3Markdown>()
    }

    /// Blocks wrapped and measured on this thread so far (any widget,
    /// including discarded ones).
    fn laid_out() -> usize {
        super::super::layout::BLOCKS_LAID_OUT.with(std::cell::Cell::get)
    }

    fn ids(w: &dyn Widget, out: &mut Vec<WidgetId>) {
        out.push(w.id());
        for c in w.children() {
            ids(c.as_ref(), out);
        }
    }

    /// The tonal button is 40 dp high: on a wrapped line under the tools it
    /// stands 4 dp away, so its touch area is whole under 48 dp icon buttons.
    #[test]
    fn a_wrapped_toolbar_leaves_room_for_the_touch_area() {
        /// The toggle, then the bottoms of the tools (icon buttons, or text
        /// buttons in a build without the symbol font).
        fn toolbar(
            w: &dyn Widget,
            boxes: &LayoutBoxes,
            toggle: &mut LayoutRect,
            tools: &mut Vec<f32>,
        ) {
            let rect = boxes.get(&w.id()).copied().unwrap_or_default();
            if let Some(button) = w.as_any().downcast_ref::<Md3Button>() {
                if button.label() == UiStrings::of(Locale::EnUs).md_show_preview {
                    *toggle = rect;
                } else {
                    tools.push(rect.y + rect.height);
                }
            } else if w.as_any().is::<Md3IconButton>() {
                tools.push(rect.y + rect.height);
            }
            for child in w.children() {
                toolbar(child.as_ref(), boxes, toggle, tools);
            }
        }
        let mut narrow = FlexContainer::col().with_child(Md3MarkdownEditor::new("text"));
        narrow.style.width = CssValue::Dp(420.0);
        let mut root: Box<dyn Widget> = Box::new(narrow);
        let mut window = Window::new();
        window.frames(&mut root);
        let (mut toggle, mut tools) = (LayoutRect::default(), Vec::new());
        toolbar(root.as_ref(), &window.boxes, &mut toggle, &mut tools);
        assert_eq!(toggle.height, 40.0);
        let above = tools
            .iter()
            .copied()
            .filter(|bottom| *bottom <= toggle.y)
            .fold(f32::MIN, f32::max);
        assert!(above > 0.0, "the toolbar wraps");
        assert!(toggle.y - above >= 4.0, "{toggle:?} {above}");
    }

    /// Editing a paragraph of a long document re-lays out a single block;
    /// the other children (tables, other spans) remain the same widgets.
    #[test]
    fn editing_one_paragraph_lays_out_only_that_block() -> Result<(), String> {
        let mut root: Box<dyn Widget> = sized(Md3Markdown::new(&document("Antes.")));
        let mut window = Window::new();
        window.frames(&mut root);
        let (before, mut kept) = (laid_out(), Vec::new());
        ids(root.as_ref(), &mut kept);
        assert!(before > 200, "documento grande: {before} blocos");

        markdown(&mut root)
            .ok_or("markdown")?
            .set_markdown(&document("Antes, com **uma** palavra a mais."));
        window.frames(&mut root);
        assert_eq!(laid_out() - before, 1, "only the edited paragraph");
        let mut now = Vec::new();
        ids(root.as_ref(), &mut now);
        assert_eq!(now, kept, "mesmos filhos, mesmos ids");

        // Rest after the edit: no block or layout node rebuilt.
        let (blocks, nodes) = (laid_out(), window.engine.stats().nodes_laid_out);
        for _ in 0..3 {
            assert!(!root.tick(1.0 / 60.0));
            window.frames(&mut root);
        }
        assert_eq!(laid_out(), blocks);
        assert_eq!(
            window.engine.stats().nodes_laid_out,
            nodes,
            "layout at rest"
        );
        Ok(())
    }

    /// After edits (replacing, inserting and deleting blocks, touching a
    /// table), what is drawn, the document and the accessibility are the
    /// same as for a widget created from scratch with the final text.
    #[test]
    fn edited_preview_draws_like_a_fresh_one() -> Result<(), String> {
        let texts = [
            document("Primeiro."),
            document("Primeiro, editado."),
            document("Primeiro, editado.\n\nE um parágrafo novo."),
            document("").replace("| 1 | 2 |", "| 1 | 3 |"),
            document("Fim.").replace("## Seção 0\n\n", ""),
        ];
        let mut root: Box<dyn Widget> = sized(Md3Markdown::new(&texts[0]));
        let mut window = Window::new();
        window.frames(&mut root);
        for text in &texts[1..] {
            markdown(&mut root).ok_or("markdown")?.set_markdown(text);
            window.frames(&mut root);
            let mut fresh: Box<dyn Widget> = sized(Md3Markdown::new(text));
            let mut other = Window::new();
            other.frames(&mut fresh);
            assert_eq!(window.drawn(), other.drawn(), "drawn text");
            assert_eq!(window.prims.len(), other.prims.len(), "primitivas");
            let (a, b) = (
                markdown(&mut root).ok_or("a")?,
                markdown(&mut fresh).ok_or("b")?,
            );
            assert_eq!(a.content(), b.content());
            let values = |m: &Md3Markdown| -> Vec<Option<String>> {
                m.children()
                    .iter()
                    .map(|c| {
                        c.accessibility_node(LayoutRect::default())
                            .and_then(|n| n.value)
                    })
                    .collect()
            };
            assert_eq!(values(a), values(b), "accessibility nodes");
        }
        Ok(())
    }

    /// While scrolling, the preview paints only what the window shows;
    /// scrolling to the middle shows the middle. The accessibility nodes of the blocks
    /// outside the window keep existing.
    #[test]
    fn preview_in_a_scroll_paints_only_what_the_window_shows() -> Result<(), String> {
        let doc: String = (0..4)
            .map(|k| document("").replace("Seção", &format!("Parte {k}, seção")))
            .collect();
        let mut root: Box<dyn Widget> = sized(Md3ScrollView::new(Md3Markdown::new(&doc)));
        let mut window = Window::new();
        window.frames(&mut root);
        let pieces = RichText::from_markdown(&doc).blocks.len();
        let shown = window.text.len();
        assert!(
            shown > 0 && shown * 8 < pieces,
            "{shown} commands for {pieces} blocks"
        );
        assert!(!window.text.iter().any(|t| t.text.contains("Parte 2")));

        let scroll = root
            .children_mut()
            .first_mut()
            .and_then(|s| s.as_any_mut().downcast_mut::<Md3ScrollView>())
            .ok_or("rolagem")?;
        let middle = scroll.controller().max_offset().1 * 0.5;
        scroll.scroll_to(middle);
        window.frames(&mut root);
        assert!(
            window
                .text
                .iter()
                .any(|t| t.text.contains("Parte 1") || t.text.contains("Parte 2")),
            "middle visible"
        );
        assert!(window.text.len() * 8 < pieces);
        assert!(!window.text.iter().any(|t| t.text.contains("Parte 0")));

        // Accessibility: one link node per link of the document, visible or not.
        fn links(w: &dyn Widget) -> usize {
            w.virtual_accessibility_nodes(LayoutRect::new(0.0, 0.0, 900.0, 600.0))
                .len()
                + w.children()
                    .iter()
                    .map(|c| links(c.as_ref()))
                    .sum::<usize>()
        }
        let expected = RichText::from_markdown(&doc).links().len();
        assert!(expected >= 120);
        assert_eq!(links(root.as_ref()), expected);
        Ok(())
    }

    /// The public list of symbols is exactly the toolbar's.
    #[test]
    fn toolbar_symbols_match_the_toolbar() {
        let used: Vec<&str> = toolbar_groups(UiStrings::of(Locale::PtBr))
            .iter()
            .flatten()
            .map(|(icon, _, _)| *icon)
            .collect();
        assert_eq!(used, Md3MarkdownEditor::TOOLBAR_SYMBOLS);
        for name in used {
            assert!(md3_icons::find_symbol(name).is_some(), "{name}");
        }
    }

    /// Item 11: the toolbar is made of icons with an accessible name, and each applies its
    /// action (table inserts the block; undo restores the text).
    #[test]
    fn toolbar_is_icon_buttons_that_apply_their_action() -> Result<(), String> {
        use iron_engine_core::js::events::{DomEvent, DomEventKind};
        fn find(w: &dyn Widget, name: &str) -> Option<WidgetId> {
            if let Some(b) = w.as_any().downcast_ref::<Md3IconButton>() {
                if b.accessible_name == name {
                    return Some(b.id);
                }
            }
            // Without the symbol font the bar uses text buttons.
            if let Some(b) = w.as_any().downcast_ref::<Md3Button>() {
                if b.label() == name {
                    return Some(b.id);
                }
            }
            w.children().iter().find_map(|c| find(c.as_ref(), name))
        }
        let mut root = Md3MarkdownEditor::new("Texto");
        let area = LayoutRect::new(0.0, 0.0, 1200.0, 800.0);
        for name in [
            "Undo",
            "Strikethrough",
            "Task list",
            "Table",
            "Horizontal rule",
        ] {
            assert!(find(&root, name).is_some(), "{name}");
        }
        let click = |root: &mut Md3MarkdownEditor, name: &str| -> Result<(), String> {
            let id = find(root, name).ok_or(name.to_string())?;
            root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Click), area);
            Ok(())
        };
        click(&mut root, "Table")?;
        assert!(
            root.text().contains("| Column | Column |"),
            "{}",
            root.text()
        );
        click(&mut root, "Undo")?;
        assert_eq!(root.text(), "Texto");
        Ok(())
    }

    /// The Markdown editor synchronizes the preview after
    /// every source code event; before, it built the whole text (`text()`)
    /// on all of them. Now only when the text may have changed: arrows and
    /// scrolling build nothing, each letter builds once, and a change made
    /// through the editor's line API still reaches the preview.
    #[test]
    fn source_events_build_the_text_only_when_it_changes() -> Result<(), String> {
        use iron_engine_core::js::events::{DomEvent, DomEventKind};
        let doc: String = (0..2_000)
            .map(|i| format!("Linha {i} do texto.\n"))
            .collect();
        let changes: Rc<Cell<usize>> = Rc::default();
        let sink = changes.clone();
        let mut root =
            Md3MarkdownEditor::new(&doc).with_on_change(move |_| sink.set(sink.get() + 1));
        let editor_id = root.editor().ok_or("no editor")?.id;
        let area = LayoutRect::new(0.0, 0.0, 1200.0, 800.0);
        let builds = |r: &Md3MarkdownEditor| r.editor().map_or(0, Md3CodeEditor::text_builds);
        let key = |code: u32| {
            DomEvent::new(DomEventKind::KeyDown {
                key_code: code,
                shift: false,
                ctrl: false,
                alt: false,
            })
        };
        let wheel = DomEvent::with_coords(
            DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: -100.0,
            },
            10.0,
            10.0,
        );
        root.dispatch_event_to_target(editor_id, &DomEvent::new(DomEventKind::Focus), area);
        let start = builds(&root);
        for k in 0..10 {
            root.dispatch_event_to_target(editor_id, &key(if k % 2 == 0 { 39 } else { 37 }), area);
        }
        root.dispatch_event_to_target(editor_id, &wheel, area);
        assert_eq!(
            builds(&root) - start,
            0,
            "arrows and scrolling do not build the text"
        );

        for c in ["a", "b", "c"] {
            let typed = DomEvent::new(DomEventKind::TextInput(c.into()));
            root.dispatch_event_to_target(editor_id, &typed, area);
        }
        assert_eq!(builds(&root) - start, 3, "one build per letter");
        assert_eq!(changes.get(), 3);
        let preview = root.preview().ok_or("no preview")?;
        assert!(preview
            .markdown()
            .lines()
            .next()
            .is_some_and(|l| l.contains("abc")));

        // Change through the editor API (outside an event): the scroll does not
        // go through the core, but the preview sees the new text.
        if let Some(editor) = root.editor_mut() {
            editor.set_line(0, "# Mudou");
        }
        root.dispatch_event_to_target(editor_id, &wheel, area);
        assert_eq!(changes.get(), 4);
        let preview = root.preview().ok_or("no preview")?;
        assert!(preview.markdown().starts_with("# Mudou\nLinha 1"));
        Ok(())
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    const REPLY: &str = "# Title\n\nIntro with *emphasis* and a [link](https://example.com).\n\n- one\n- two\n\n- three\n\nAfter the list.\n\n```rust\nfn main() {\n\n    println!(\"hi\");\n}\n```\n\n| a | b |\n|---|:-:|\n| 1 | 2 |\n| 3 | 4 |\n\n> [!NOTE]\n> Body.\n\n![pic](pic.png)\n\nEnd with `code`.\n";

    fn pieces(w: &Md3Markdown) -> Vec<Piece> {
        w.built.iter().map(|b| b.piece.clone()).collect()
    }

    fn texts(w: &Md3Markdown) -> Vec<Option<RichText>> {
        w.inner
            .children
            .iter()
            .map(|c| {
                c.as_any()
                    .downcast_ref::<Md3RichText>()
                    .map(|t| t.content().clone())
            })
            .collect()
    }

    /// A reply streamed in pieces of any size shows, after each piece,
    /// what a widget made from the whole text so far shows.
    #[test]
    fn streamed_markdown_matches_a_fresh_widget() {
        for copy in [false, true] {
            for step in [1usize, 7, 40] {
                let mut view = Md3Markdown::new("").with_code_copy(copy);
                let mut end = 0;
                while end < REPLY.len() {
                    end = (end + step).min(REPLY.len());
                    while !REPLY.is_char_boundary(end) {
                        end += 1;
                    }
                    let so_far = REPLY.get(..end).unwrap_or("");
                    view.set_markdown(so_far);
                    let fresh = Md3Markdown::new(so_far).with_code_copy(copy);
                    assert_eq!(view.content(), fresh.content(), "{so_far:?}");
                    assert_eq!(pieces(&view), pieces(&fresh), "{so_far:?}");
                    assert_eq!(texts(&view), texts(&fresh), "{so_far:?}");
                }
            }
        }
    }

    /// A long mixed reply (tables and code with a header between the
    /// text) keeps every child but the last one while it streams.
    #[test]
    fn streaming_keeps_the_earlier_children() {
        let full: String = (0..40)
            .map(|i| match i % 4 {
                0 => format!("## Section {i}\n\nParagraph {i}.\n\n"),
                1 => format!("- item {i}a\n- item {i}b\n\n"),
                2 => format!("```rust\nlet x{i} = {i};\n```\n\n"),
                _ => format!("| a | b |\n|---|---|\n| {i} | x |\n\n"),
            })
            .collect();
        let mut view = Md3Markdown::new("").with_code_copy(true);
        let mut end = 0;
        while end < full.len() {
            end = (end + 40).min(full.len());
            let before: Vec<WidgetId> = view.inner.children.iter().map(|c| c.id()).collect();
            view.set_markdown(full.get(..end).unwrap_or(""));
            let after: Vec<WidgetId> = view.inner.children.iter().map(|c| c.id()).collect();
            let kept = before.len().saturating_sub(1);
            assert_eq!(before.get(..kept), after.get(..kept), "at {end}");
            let fresh = Md3Markdown::new(full.get(..end).unwrap_or("")).with_code_copy(true);
            assert_eq!(pieces(&view), pieces(&fresh), "at {end}");
            assert_eq!(view.copy_buttons.len(), fresh.copy_buttons.len());
        }
    }

    /// Streaming paragraphs keeps the same text child and reads again
    /// only the last paragraph and the new piece, however long the message.
    #[test]
    fn streaming_reads_only_the_last_block() {
        let full: String = (0..300)
            .map(|i| format!("Sentence {i} with **bold** and `code`.\n\n"))
            .collect();
        let mut view = Md3Markdown::new("");
        let child = view.inner.children.first().map(|c| c.id());
        let mut end = 0;
        while end < full.len() {
            end = (end + 40).min(full.len());
            view.set_markdown(full.get(..end).unwrap_or(""));
            assert!(
                view.memo.reread() <= 160,
                "read {} bytes",
                view.memo.reread()
            );
            assert_eq!(view.inner.children.first().map(|c| c.id()), child);
        }
        assert_eq!(view.content(), Md3Markdown::new(&full).content());
    }

    /// One long paragraph (no blank line, a soft break between the
    /// sentences) streams into the same text child, reading again only its
    /// last lines, and shows after every piece what a fresh widget shows,
    /// also when code, a table and a new paragraph follow it.
    #[test]
    fn streaming_one_paragraph_reads_a_bounded_tail() {
        let sentences: String = (0..300)
            .map(|i| {
                format!(
                    "Sentence {i} with **bold**, `code` and [a link](https://example.com/{i}).\n"
                )
            })
            .collect();
        let mut view = Md3Markdown::new("").with_code_copy(true);
        let child = view.inner.children.first().map(|c| c.id());
        let mut end = 0;
        while end < sentences.len() {
            end = (end + 40).min(sentences.len());
            view.set_markdown(sentences.get(..end).unwrap_or(""));
            assert!(
                view.memo.reread() <= 200,
                "read {} bytes",
                view.memo.reread()
            );
            assert_eq!(view.inner.children.first().map(|c| c.id()), child);
        }
        let full = format!("{sentences}```rust\nlet x = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nLast *one*\nand two.\n");
        let start = sentences.len() - 200;
        let mut end = start;
        let mut view = Md3Markdown::new(full.get(..start).unwrap_or("")).with_code_copy(true);
        while end < full.len() {
            end = (end + 7).min(full.len());
            let so_far = full.get(..end).unwrap_or("");
            view.set_markdown(so_far);
            let fresh = Md3Markdown::new(so_far).with_code_copy(true);
            assert_eq!(view.content(), fresh.content(), "{so_far:?}");
            assert_eq!(pieces(&view), pieces(&fresh), "{so_far:?}");
            assert_eq!(texts(&view), texts(&fresh), "{so_far:?}");
        }
    }
}

#[cfg(test)]
mod r79_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn nodes(w: &dyn Widget, out: &mut Vec<AccessibleNode>) {
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 20.0);
        out.extend(w.accessibility_node(rect));
        w.visit_semantic_children(&mut |c| {
            nodes(c, out);
            std::ops::ControlFlow::Continue(())
        });
    }

    fn copy_names(view: &mut Md3Markdown) -> Vec<String> {
        fn walk(w: &dyn Widget, out: &mut Vec<String>) {
            if let Some(b) = w.as_any().downcast_ref::<Md3CopyButton>() {
                out.push(b.label().to_owned());
            }
            for c in w.children() {
                walk(c.as_ref(), out);
            }
        }
        view.tick(0.016);
        let mut out = Vec::new();
        walk(&view.inner, &mut out);
        out
    }

    /// Two code blocks get two names; a third one renames the earlier
    /// buttons in place, without building them again.
    #[test]
    fn each_code_block_copy_button_has_its_own_name() {
        let one = "```rust\nlet a = 1;\n```\n\n";
        let mut view = Md3Markdown::new("").with_code_copy(true);
        view.set_markdown(one);
        assert_eq!(copy_names(&mut view), vec!["Copy code".to_owned()]);
        let two = format!("{one}```rust\nlet b = 2;\n```\n\n");
        view.set_markdown(&two);
        let first = view.copy_buttons.first().copied();
        assert_eq!(
            copy_names(&mut view),
            vec!["Copy code 1 of 2".to_owned(), "Copy code 2 of 2".to_owned()]
        );
        view.set_markdown(&format!("{two}```rust\nlet c = 3;\n```\n"));
        assert_eq!(
            view.copy_buttons.first().copied(),
            first,
            "kept, not rebuilt"
        );
        assert_eq!(
            copy_names(&mut view).first().map(String::as_str),
            Some("Copy code 1 of 3")
        );
    }

    /// A table is a table of rows and cells, not one "formatted text"
    /// per cell: two cells with the same text are two places in it.
    #[test]
    fn a_table_publishes_rows_and_cells() {
        let view = Md3Markdown::new("| a | b |\n|---|---|\n| x | x |\n");
        let mut out = Vec::new();
        nodes(&view, &mut out);
        let roles: Vec<AccessibilityRole> = out.iter().map(|n| n.role).collect();
        assert!(roles.contains(&AccessibilityRole::Table), "{roles:?}");
        assert_eq!(
            roles
                .iter()
                .filter(|r| **r == AccessibilityRole::Row)
                .count(),
            2
        );
        let headers: Vec<_> = out
            .iter()
            .filter(|n| n.role == AccessibilityRole::ColumnHeader)
            .filter_map(|n| n.label.clone())
            .collect();
        assert_eq!(headers, vec!["a".to_owned(), "b".to_owned()]);
        let cells: Vec<_> = out
            .iter()
            .filter(|n| n.role == AccessibilityRole::Cell)
            .filter_map(|n| n.label.clone())
            .collect();
        assert_eq!(cells, vec!["x".to_owned(), "x".to_owned()]);
    }
}
