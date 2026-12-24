//! `Md3RichText`: rich text with line wrapping, focusable links, selection
//! by mouse/keyboard and copy (plain text + HTML where the platform supports it).

use super::layout::RichLayout;
use super::{reread_if_changed, ContentPolicy, RichPos, RichText};
use iron_controls::widget_kit::services::OpenUrlService;
use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::theme::{TextDirection, ThemeManager};
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use std::cell::{Cell, RefCell};
use std::sync::Arc;

type LinkHandler = Box<dyn FnMut(&str)>;
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Rich text (see [`RichText`]).
///
/// - Line wrapping by width; headings, lists, quotes and code.
/// - Focusable links: Tab/Shift+Tab cycle through the links, Enter or click
///   activates (callback [`with_on_link`](Self::with_on_link); without a callback, the
///   URL is opened through the [`OpenUrlService`], which only accepts http, https, mailto and tel).
/// - Selection by dragging, Shift+arrows and Ctrl+A; Ctrl+C copies plain text and,
///   where supported, HTML.
/// - Accessibility: a text node with the content and one `Link` node per link.
pub struct Md3RichText {
    id: WidgetId,
    doc: RichText,
    /// The HTML the content was read from (only for [`Md3RichText::from_html`]),
    /// kept so that a new content policy can read it again.
    html_source: Option<String>,
    policy: ContentPolicy,
    /// Layout style of the text container.
    pub style: FlexDivStyle,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    rtl: bool,
    selectable: bool,
    anchor: Option<RichPos>,
    focus: Option<RichPos>,
    dragging: bool,
    suppress_click: bool,
    focused: bool,
    focused_link: Option<usize>,
    links: Vec<(usize, std::ops::Range<usize>, String)>,
    link_ids: RefCell<Vec<WidgetId>>,
    on_link: Option<LinkHandler>,
    opener: Option<OpenUrlService>,
    /// Last painted width: the layout height depends on it.
    width_hint: Cell<f32>,
    cache: RefCell<RichLayout>,
    cache_valid: Cell<bool>,
    /// Document that `cache` came from, when the content changed afterwards
    /// (the next layout re-lays out only the different blocks).
    stale: RefCell<Option<Stale>>,
    /// The marks, also the retained layout (see `layout_clean`).
    marks: Retained,
    wake: Option<Wake>,
    /// `(block, span, offset)`: span `span` of block `block` starts
    /// `offset` bytes into it, as of the last `replace_from_span` (dropped
    /// by any other change), so a paragraph that keeps growing does not
    /// measure its kept spans again.
    grown_at: Option<(usize, usize, usize)>,
    /// The role published instead of the default (a table cell, a
    /// column header); the text is then the node's name.
    accessible_role: Option<AccessibilityRole>,
}

impl std::fmt::Debug for Md3RichText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3RichText")
            .field("id", &self.id)
            .field("blocks", &self.doc.blocks.len())
            .field("selectable", &self.selectable)
            .field("anchor", &self.anchor)
            .field("focus", &self.focus)
            .finish_non_exhaustive()
    }
}

impl Md3RichText {
    /// Creates the widget from the document `doc`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(doc: RichText) -> Self {
        let links = doc.links();
        let mut style = FlexDivStyle::col();
        style.flex_shrink = 0.0;
        style.width = CssValue::Percent(100.0);
        Self {
            id: WidgetId::next(),
            doc,
            html_source: None,
            policy: ContentPolicy::default(),
            style,
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            rtl: false,
            selectable: true,
            anchor: None,
            focus: None,
            dragging: false,
            suppress_click: false,
            focused: false,
            focused_link: None,
            links,
            link_ids: RefCell::default(),
            on_link: None,
            opener: None,
            width_hint: Cell::new(0.0),
            cache: RefCell::default(),
            cache_valid: Cell::new(false),
            stale: RefCell::default(),
            marks: Retained::new(),
            wake: None,
            grown_at: None,
            accessible_role: None,
        }
    }

    /// Publishes the text with this role instead of "formatted text"
    /// (`Cell` or `ColumnHeader` in a table); the text becomes the node's
    /// name, as in a grid cell.
    pub fn with_accessible_role(mut self, role: AccessibilityRole) -> Self {
        self.accessible_role = Some(role);
        self
    }

    with_id_builder!();
    /// Shortcut for `Md3RichText::new(RichText::from_html(html))`.
    ///
    /// The widget remembers the HTML, so [`with_content_policy`](Self::with_content_policy)
    /// and [`set_content_policy`](Self::set_content_policy) can read it again.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_html(html: &str) -> Self {
        let mut this = Self::new(RichText::from_html(html));
        this.html_source = Some(html.to_owned());
        this
    }
    /// The rules for reading HTML given to [`from_html`](Self::from_html): which
    /// links are kept (a `javascript:` link is only text by default). The
    /// default is [`ContentPolicy::default`], the safe policy. A widget built
    /// from a ready [`RichText`] has nothing to read again: the policy is
    /// stored and changes nothing until `from_html` content is set.
    pub fn with_content_policy(mut self, policy: ContentPolicy) -> Self {
        self.set_content_policy(policy);
        self
    }
    /// Changes the content policy. A widget made by [`from_html`](Self::from_html)
    /// reads its HTML again and is marked dirty once, only if the result
    /// differs; the same policy again does nothing (no work at rest).
    pub fn set_content_policy(&mut self, policy: ContentPolicy) {
        if self.policy == policy {
            return;
        }
        self.policy = policy;
        if let Some(html) = self.html_source.take() {
            // The policy changed, so the HTML is read again (a policy rule).
            let next = reread_if_changed(true, &self.doc, || {
                RichText::from_html_with_policy(&html, &self.policy)
            });
            if let Some(doc) = next {
                self.set_content(doc);
            }
            self.html_source = Some(html);
        }
    }
    /// The content policy in use.
    pub fn content_policy(&self) -> &ContentPolicy {
        &self.policy
    }
    /// Turns selection on/off (default: on).
    pub fn with_selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }
    /// Link activation callback (receives the destination). Replaces opening
    /// through the URL service.
    pub fn with_on_link(mut self, f: impl FnMut(&str) + 'static) -> Self {
        self.on_link = Some(Box::new(f));
        self
    }
    /// Service used to open links when there is no callback.
    pub fn with_url_opener(mut self, opener: OpenUrlService) -> Self {
        self.opener = Some(opener);
        self
    }
    /// Widget identifier.
    pub fn id(&self) -> WidgetId {
        self.id
    }
    /// Displayed document.
    pub fn content(&self) -> &RichText {
        &self.doc
    }
    /// Replaces the blocks from `first` on with `tail` (clears the
    /// selection): [`set_content`](Self::set_content) with the blocks before
    /// `first` unchanged, in time proportional to `tail` (the blocks kept are
    /// neither copied nor compared, here or in the next layout). The streaming
    /// path of `Md3Markdown`.
    pub(crate) fn replace_from(&mut self, first: usize, tail: &[iron_text::Block]) {
        let first = first.min(self.doc.blocks.len());
        if self.doc.blocks.get(first..) == Some(tail) {
            return;
        }
        self.blocks_changed_from((first, 0, 0), |blocks| {
            blocks.truncate(first);
            blocks.extend_from_slice(tail);
        });
    }
    /// [`replace_from`](Self::replace_from) when block `first` keeps its
    /// first `kept` spans (they equal those of `tail[0]`): only the spans
    /// after them are copied and only their links listed again, so a
    /// paragraph that grows at the end costs what it gained.
    pub(crate) fn replace_from_span(
        &mut self,
        first: usize,
        kept: usize,
        tail: &[iron_text::Block],
    ) {
        let fits = |old: &iron_text::Block, new: &iron_text::Block| {
            old.kind == new.kind
                && old.depth == new.depth
                && old.spans.len() >= kept
                && new.spans.len() >= kept
        };
        let grows = tail.split_first().filter(|(grown, _)| {
            kept > 0 && self.doc.blocks.get(first).is_some_and(|b| fits(b, grown))
        });
        let Some((grown, rest)) = grows else {
            self.replace_from(first, tail);
            return;
        };
        // The links are listed again from the first kept span that no link
        // runs into from the span before it.
        let spans = &grown.spans;
        let mut from = kept;
        while from > 0
            && spans.get(from).is_some_and(|s| {
                s.style.link.is_some()
                    && spans.get(from - 1).map(|p| &p.style.link) == Some(&s.style.link)
            })
        {
            from -= 1;
        }
        // The kept spans did not change since the last call: measure only
        // those after the span it measured up to.
        let (since, base) = match self.grown_at {
            Some((block, span, offset)) if block == first && span <= from => (span, offset),
            _ => (0, 0),
        };
        let offset = base
            + spans
                .get(since..from)
                .unwrap_or(&[])
                .iter()
                .map(|s| s.text.len())
                .sum::<usize>();
        self.blocks_changed_from((first, from, offset), |blocks| {
            blocks.truncate(first + 1);
            if let Some(block) = blocks.get_mut(first) {
                block.spans.truncate(kept);
                block
                    .spans
                    .extend_from_slice(grown.spans.get(kept..).unwrap_or(&[]));
            }
            blocks.extend_from_slice(rest);
        });
        self.grown_at = Some((first, from, offset));
    }
    /// The blocks from `first` on change by `edit` (the ones before stay);
    /// In block `first`, the spans before `span` (`offset` bytes) stay.
    fn blocks_changed_from(
        &mut self,
        (first, span, offset): (usize, usize, usize),
        edit: impl FnOnce(&mut Vec<iron_text::Block>),
    ) {
        self.html_source = None;
        self.grown_at = None;
        let old_len = self.doc.blocks.len();
        {
            let mut stale = self.stale.borrow_mut();
            if self.cache_valid.get() {
                *stale = Some(Stale::From { first, old_len });
            } else if let Some(Stale::From { first: since, .. }) = stale.as_mut() {
                *since = (*since).min(first);
            }
        }
        edit(&mut self.doc.blocks);
        self.links
            .retain(|(b, range, _)| *b < first || (*b == first && range.end <= offset));
        let added = self.doc.links_after(first, span, offset);
        self.links.extend(added);
        self.anchor = None;
        self.focus = None;
        self.focused_link = None;
        self.cache_valid.set(false);
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
    }
    /// Replaces the content (clears the selection). On the next layout, only the
    /// blocks that differ from the equal ones at the start and end are wrapped and measured.
    pub fn set_content(&mut self, doc: RichText) {
        // Content from the app is not HTML to read again.
        self.html_source = None;
        if self.doc != doc {
            self.grown_at = None;
            self.links = doc.links();
            let old = std::mem::replace(&mut self.doc, doc);
            // The cache came from `old`; if it was already stale, it came from the earlier one.
            if self.cache_valid.get() {
                *self.stale.borrow_mut() = Some(Stale::Doc(old));
            }
            self.anchor = None;
            self.focus = None;
            self.focused_link = None;
            self.cache_valid.set(false);
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }
    /// Ordered selection, if not empty.
    pub fn selection(&self) -> Option<(RichPos, RichPos)> {
        let (a, f) = (self.anchor?, self.focus?);
        (a != f).then(|| if a <= f { (a, f) } else { (f, a) })
    }
    /// Plain text of the selection, if any.
    pub fn selected_text(&self) -> Option<String> {
        self.selection()
            .map(|(a, b)| self.doc.plain_text_between(a, b))
    }
    /// HTML of the selection, if any.
    pub fn selected_html(&self) -> Option<String> {
        self.selection()
            .map(|(a, b)| self.doc.slice(a, b).to_html())
    }
    /// Selects all the text (if selection is on).
    pub fn select_all(&mut self) {
        if self.selectable {
            self.anchor = Some(RichPos::default());
            self.focus = Some(self.doc.end());
            self.marks.mark(Dirty::PAINT);
        }
    }
    /// Clears the selection.
    pub fn clear_selection(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.marks.mark(Dirty::PAINT);
    }
    /// Copies the selection (plain text + HTML). `false` without a selection or on failure.
    pub fn copy_selection(&self) -> bool {
        match (self.selected_text(), self.selected_html()) {
            (Some(text), Some(html)) => iron_controls::widget_kit::services::widget_clipboard()
                .set_text_and_html(&text, &html)
                .is_ok(),
            _ => false,
        }
    }
    /// Index of the focused link (document order).
    pub fn focused_link(&self) -> Option<usize> {
        self.focused_link
    }
    /// Content height for the given width.
    pub fn content_height(&self, width: f32) -> f32 {
        self.layout_for(width).height
    }

    fn layout_for(&self, width: f32) -> std::cell::Ref<'_, RichLayout> {
        let fresh = self.cache_valid.get() && (self.cache.borrow().width - width).abs() < 0.5;
        if !fresh {
            let old = std::mem::take(&mut *self.cache.borrow_mut());
            let (layout, _) = match self.stale.borrow_mut().take() {
                Some(Stale::From { first, old_len }) => RichLayout::compute_reusing_ranges(
                    &self.doc,
                    width,
                    &self.metrics,
                    self.rtl,
                    old,
                    old_len,
                    (first, 0),
                ),
                Some(Stale::Doc(old_doc)) => RichLayout::compute_reusing(
                    &self.doc,
                    width,
                    &self.metrics,
                    self.rtl,
                    old,
                    &old_doc,
                ),
                None => (
                    RichLayout::compute(&self.doc, width, &self.metrics, self.rtl),
                    self.doc.blocks.len(),
                ),
            };
            *self.cache.borrow_mut() = layout;
            self.cache_valid.set(true);
        }
        self.cache.borrow()
    }

    fn local(rect: LayoutRect, x: f32, y: f32) -> (f32, f32) {
        (x - rect.x, y - rect.y)
    }

    fn link_at(&self, pos: RichPos) -> Option<usize> {
        self.links
            .iter()
            .position(|(b, r, _)| *b == pos.block && pos.offset >= r.start && pos.offset < r.end)
    }

    /// Link under the point (only counts if the point is inside a fragment).
    fn link_at_point(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        let (lx, ly) = Self::local(rect, x, y);
        let layout = self.layout_for(rect.width);
        let inside = layout.lines.iter().any(|l| {
            let lh = layout
                .blocks
                .get(l.block)
                .map_or(0.0, |b| b.style.line_height);
            ly >= l.top
                && ly < l.top + lh
                && l.frags.iter().any(|f| lx >= f.x && lx < f.x + f.width)
        });
        if !inside {
            return None;
        }
        let pos = layout.hit_test(lx, ly);
        drop(layout);
        self.link_at(pos)
    }

    fn activate_link(&mut self, index: usize) -> bool {
        let Some((_, _, href)) = self.links.get(index).cloned() else {
            return false;
        };
        self.focused_link = Some(index);
        self.marks.mark(Dirty::PAINT);
        if let Some(handler) = &mut self.on_link {
            handler(&href);
        } else {
            // A refused or failed opening is said aloud, not dropped, in the
            // locale of the layout context (`self.strings`).
            let strings = self.strings;
            let opener = self.opener.get_or_insert_with(OpenUrlService::new);
            if let Err(err) = opener.open_url(&href) {
                announce(err.message_with(strings), AccessibleLive::Assertive);
            }
        }
        true
    }

    /// Moves the selection focus by one grapheme (across blocks too).
    fn step(&self, pos: RichPos, forward: bool) -> RichPos {
        let text = self
            .doc
            .blocks
            .get(pos.block)
            .map(super::Block::text)
            .unwrap_or_default();
        if forward {
            if pos.offset >= text.len() {
                if pos.block + 1 < self.doc.blocks.len() {
                    return RichPos::new(pos.block + 1, 0);
                }
                return pos;
            }
            let next = text
                .get(pos.offset..)
                .and_then(|rest| {
                    iron_engine_core::text::grapheme_clusters(rest)
                        .first()
                        .map(|g| g.len())
                })
                .unwrap_or(1);
            RichPos::new(pos.block, pos.offset + next)
        } else {
            if pos.offset == 0 {
                return match pos.block.checked_sub(1) {
                    Some(prev) => {
                        RichPos::new(prev, self.doc.blocks.get(prev).map_or(0, super::Block::len))
                    }
                    None => pos,
                };
            }
            let prev = text
                .get(..pos.offset)
                .and_then(|head| {
                    iron_engine_core::text::grapheme_clusters(head)
                        .last()
                        .map(|g| g.len())
                })
                .unwrap_or(1);
            RichPos::new(pos.block, pos.offset.saturating_sub(prev))
        }
    }

    fn link_ids(&self) -> Vec<WidgetId> {
        let mut ids = self.link_ids.borrow_mut();
        while ids.len() < self.links.len() {
            ids.push(WidgetId::next());
        }
        ids.iter().take(self.links.len()).copied().collect()
    }

    fn handle_key(&mut self, event: &DomEvent, key_code: u32, ctrl: bool) -> EventResponse {
        let shift = event.modifiers.shift;
        match key_code {
            vk::C if ctrl => {
                if self.copy_selection() {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            vk::A if ctrl && self.selectable => {
                self.select_all();
                EventResponse::Consumed
            }
            vk::Tab if !ctrl && !self.links.is_empty() => {
                let next = match (self.focused_link, shift) {
                    (None, false) => Some(0),
                    (None, true) => self.links.len().checked_sub(1),
                    (Some(i), false) => (i + 1 < self.links.len()).then_some(i + 1),
                    (Some(i), true) => i.checked_sub(1),
                };
                self.marks.mark(Dirty::PAINT);
                match next {
                    Some(i) => {
                        self.focused_link = Some(i);
                        EventResponse::Consumed
                    }
                    // Leaves the widget: the host moves the focus ahead.
                    None => {
                        self.focused_link = None;
                        EventResponse::Ignored
                    }
                }
            }
            vk::Enter => match self.focused_link {
                Some(i) => {
                    self.activate_link(i);
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            vk::Escape if self.selection().is_some() => {
                self.clear_selection();
                EventResponse::Consumed
            }
            vk::ArrowLeft | vk::ArrowRight if shift && self.selectable => {
                let rtl = self.rtl;
                let forward = (key_code == vk::ArrowRight) != rtl;
                let focus = self.focus.unwrap_or_default();
                if self.anchor.is_none() {
                    self.anchor = Some(focus);
                }
                self.focus = Some(self.step(focus, forward));
                self.marks.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            vk::Home | vk::End if shift && self.selectable => {
                let focus = self.focus.unwrap_or_default();
                if self.anchor.is_none() {
                    self.anchor = Some(focus);
                }
                let len = self
                    .doc
                    .blocks
                    .get(focus.block)
                    .map_or(0, super::Block::len);
                self.focus = Some(RichPos::new(
                    focus.block,
                    if key_code == vk::Home { 0 } else { len },
                ));
                self.marks.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}

fn rect(bounds: [f32; 4], clip: LayoutRect, color: [f32; 4]) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds,
        clip_bounds: clip.to_array(),
        bg_color: color,
        ..Default::default()
    }
}

impl Widget for Md3RichText {
    fn ignores_position(&self) -> bool {
        true
    }
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        use iron_engine_core::core::cursor::CursorIcon;
        if self.link_at_point(rect, point.x, point.y).is_some() {
            return Some(CursorIcon::Pointer);
        }
        self.selectable.then_some(CursorIcon::Text)
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.marks.flags())
    }
    /// Retained layout. The layout reads the public `style` (a
    /// mounted text is reached through `downcast_mut`, which marks
    /// everything), the content (`set_content` marks), the width learned in
    /// `render` (a new one marks) and the context.
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.marks.is_clean()
    }
    fn is_focusable(&self) -> bool {
        !self.links.is_empty() || (self.selectable && self.has_text())
    }
    fn wants_tab(&self) -> bool {
        !self.links.is_empty()
    }
    fn set_wakeup_notifier(&mut self, wake: Wake) {
        self.wake = Some(wake);
    }
    fn tick_idle(&self) -> bool {
        !self.marks.flags().needs_tick()
    }
    /// The height depends on the width, and the width is only learned in
    /// `render` (`width_hint`, below): a text never drawn would keep the height
    /// of an assumed 600 dp, and grow, moving what is below it, when a scroll
    /// brings it into view. Out of sight the clip is empty, so `render` draws
    /// no block: it costs a cached layout lookup.
    fn renders_out_of_sight(&self) -> bool {
        true
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        // New metrics or direction: nothing of the old layout can be reused.
        if self.metrics != ctx.ui_metrics {
            self.cache_valid.set(false);
            self.stale.borrow_mut().take();
        }
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        let rtl = ctx.direction == TextDirection::Rtl;
        if rtl != self.rtl {
            self.rtl = rtl;
            self.cache_valid.set(false);
            self.stale.borrow_mut().take();
        }
        let hint = self.width_hint.get();
        let width = if hint > 0.0 { hint } else { 600.0 };
        let height = self.layout_for(width).height;
        let mut style = self.style.clone();
        style.height = CssValue::Dp(height);
        style.min_height = CssValue::Dp(height);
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
        r: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // The height depends on the width: a new width asks for a new layout
        // (converges on the next frame; nothing runs at rest).
        if (r.width - self.width_hint.get()).abs() > 0.5 {
            self.width_hint.set(r.width);
            self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
            if let Some(wake) = &self.wake {
                wake();
            }
        }
        let eff = clip.intersect(r);
        let s = theme.scheme();
        let layout = self.layout_for(r.width);
        // Only the blocks that cross the clip (the rest is not visible).
        let visible = layout.visible_blocks(r, eff);
        let visible_lines = layout.lines_of(visible.clone());
        // Block backgrounds and frames (the same painting as
        // Md3DocumentEditor, in rich_text/paint.rs).
        let (block_corner, inline_corner) = super::paint::Painter::corners(theme);
        let painter = super::paint::Painter {
            s,
            clip: eff,
            ox: r.x,
            oy: r.y,
            width: r.width,
            fill_width: r.width,
            code_header: false,
            block_corner,
            inline_corner,
        };
        for (b, geom) in layout
            .blocks
            .iter()
            .enumerate()
            .skip(visible.start)
            .take(visible.len())
        {
            if let Some(block) = self.doc.blocks.get(b) {
                painter.block_decoration(block, geom, &self.metrics.components().rich_text, out);
            }
        }
        // Selection.
        if let Some((a, b)) = self.selection() {
            for [x, y, w, h] in layout.selection_rects(a, b) {
                out.push(rect(
                    [r.x + x, r.y + y, w, h],
                    eff,
                    s.primary.with_alpha(60).to_linear_f32_rgba(),
                ));
            }
        }
        // Static caret (no blinking: nothing runs at rest) for the keyboard
        // selection.
        if self.focused && self.selectable && self.focused_link.is_none() {
            if let Some((x, y, h)) = self.focus.and_then(|p| layout.caret(p)) {
                out.push(rect(
                    [r.x + x, r.y + y + 2.0, 1.5, h - 4.0],
                    eff,
                    s.primary.to_linear_f32_rgba(),
                ));
            }
        }
        // Inline code, underline, strikethrough and link focus.
        for (b, geom) in layout
            .blocks
            .iter()
            .enumerate()
            .skip(visible.start)
            .take(visible.len())
        {
            let Some(block) = self.doc.blocks.get(b) else {
                continue;
            };
            let lines = layout.lines.get(geom.lines.clone()).unwrap_or_default();
            painter.fragment_decorations(block, geom, lines, out);
        }
        if let Some((lb, lr, _)) = self
            .focused_link
            .filter(|_| self.focused)
            .and_then(|i| self.links.get(i))
        {
            let lh = layout.blocks.get(*lb).map_or(0.0, |g| g.style.line_height);
            for line in layout.lines.get(visible_lines).unwrap_or_default() {
                if line.block != *lb {
                    continue;
                }
                for frag in &line.frags {
                    if frag.range.start < lr.end && frag.range.end > lr.start {
                        out.push(GpuPrimitiveInstance {
                            corner_radii: [inline_corner; 4],
                            border_color: s.secondary.to_linear_f32_rgba(),
                            ..rect(
                                [r.x + frag.x - 2.0, r.y + line.top, frag.width + 4.0, lh],
                                eff,
                                s.secondary.with_alpha(30).to_linear_f32_rgba(),
                            )
                        });
                    }
                }
            }
        }
    }

    fn render_text(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let visible_rect = clip.intersect(r);
        let s = theme.scheme();
        let layout = self.layout_for(r.width);
        // Only the blocks that cross the clip (the rest is not visible).
        let visible = layout.visible_blocks(r, visible_rect);
        // The same painting as Md3DocumentEditor (rich_text/paint.rs).
        let (block_corner, inline_corner) = super::paint::Painter::corners(theme);
        let painter = super::paint::Painter {
            s,
            clip: visible_rect,
            ox: r.x,
            oy: r.y,
            width: r.width,
            fill_width: r.width,
            code_header: false,
            block_corner,
            inline_corner,
        };
        for (b, geom) in layout
            .blocks
            .iter()
            .enumerate()
            .skip(visible.start)
            .take(visible.len())
        {
            let Some(block) = self.doc.blocks.get(b) else {
                continue;
            };
            let lines = layout.lines.get(geom.lines.clone()).unwrap_or_default();
            painter.block_text(block, geom, lines, self.strings, &self.metrics, out);
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Some changes mark nothing on their own (a press outside
        // that takes the focus away): the paint is marked when what the text
        // shows changed.
        let before = self.paint_state();
        let response = self.handle_event_inner(event, rect);
        if self.paint_state() != before {
            self.marks.mark(Dirty::PAINT);
        }
        response
    }

    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        let text = self.doc.plain_text();
        if let Some(role) = self.accessible_role {
            return Some(
                AccessibleNode::new(self.id, role, r)
                    .with_label(text)
                    .with_focusable(self.is_focusable())
                    .with_focused(self.focused && self.focused_link.is_none()),
            );
        }
        // A rule or an empty text says nothing to a reader.
        if self.links.is_empty() && !self.has_text() {
            return None;
        }
        let role = if self.is_focusable() {
            AccessibilityRole::Group
        } else {
            AccessibilityRole::StaticText
        };
        Some(
            AccessibleNode::new(self.id, role, r)
                .with_label(self.strings.rich_text_label)
                .with_value(text)
                .with_focusable(self.is_focusable())
                .with_focused(self.focused && self.focused_link.is_none()),
        )
    }

    fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
        let ids = self.link_ids();
        let layout = self.layout_for(r.width);
        self.links
            .iter()
            .zip(ids)
            .enumerate()
            .map(|(i, ((block, range, href), id))| {
                let label = self
                    .doc
                    .blocks
                    .get(*block)
                    .map(super::Block::text)
                    .and_then(|t| t.get(range.clone()).map(str::to_owned))
                    .unwrap_or_default();
                let bounds = layout
                    .lines
                    .iter()
                    .filter(|l| l.block == *block)
                    .flat_map(|l| {
                        let lh = layout
                            .blocks
                            .get(l.block)
                            .map_or(0.0, |b| b.style.line_height);
                        l.frags
                            .iter()
                            .filter(|f| f.range.start < range.end && f.range.end > range.start)
                            .map(move |f| LayoutRect::new(r.x + f.x, r.y + l.top, f.width, lh))
                    })
                    .next()
                    .unwrap_or(r);
                AccessibleNode::new(id, AccessibilityRole::Link, bounds)
                    .with_label(label)
                    .with_value(href.clone())
                    .with_description(Some(self.strings.link_open_hint.to_owned()))
                    .with_focusable(true)
                    .with_focused(self.focused && self.focused_link == Some(i))
            })
            .collect()
    }
}

impl Md3RichText {
    /// Whether there is any text to select or read (a rule has none).
    fn has_text(&self) -> bool {
        self.doc
            .blocks
            .iter()
            .any(|b| b.spans.iter().any(|s| !s.text.is_empty()))
    }

    /// What the text shows beyond its layout: focus, link focus, selection.
    fn paint_state(&self) -> (bool, Option<usize>, Option<RichPos>, Option<RichPos>) {
        (self.focused, self.focused_link, self.anchor, self.focus)
    }

    /// Event handling (see `Widget::handle_event`).
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        match &event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                self.marks.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.dragging = false;
                self.focused_link = None;
                self.marks.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            DomEventKind::PointerDown { .. } => {
                if !rect.contains_point(event.client_x, event.client_y) {
                    self.focused = false;
                    return EventResponse::Ignored;
                }
                self.focused = true;
                self.suppress_click = false;
                if self.selectable {
                    let (lx, ly) = Self::local(rect, event.client_x, event.client_y);
                    let pos = self.layout_for(rect.width).hit_test(lx, ly);
                    self.anchor = Some(pos);
                    self.focus = Some(pos);
                    self.dragging = true;
                }
                self.marks.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { x, y } if self.dragging => {
                let (lx, ly) = Self::local(rect, *x, *y);
                let pos = self.layout_for(rect.width).hit_test(lx, ly);
                if self.focus != Some(pos) {
                    self.focus = Some(pos);
                    self.marks.mark(Dirty::PAINT);
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel if self.dragging => {
                self.dragging = false;
                self.suppress_click = self.selection().is_some();
                EventResponse::Consumed
            }
            DomEventKind::Click => {
                if !rect.contains_point(event.client_x, event.client_y) {
                    return EventResponse::Ignored;
                }
                if std::mem::take(&mut self.suppress_click) {
                    return EventResponse::Consumed;
                }
                self.focused = true;
                if let Some(link) = self.link_at_point(rect, event.client_x, event.client_y) {
                    self.activate_link(link);
                    return EventResponse::Consumed;
                }
                if self.selection().is_some() {
                    self.clear_selection();
                }
                if self.is_focusable() {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::KeyDown { key_code, ctrl, .. } if self.focused => {
                self.handle_key(event, *key_code, *ctrl)
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let ids = self.link_ids();
                match ids.iter().position(|id| id == target) {
                    Some(i) => {
                        self.focused_link = Some(i);
                        self.marks.mark(Dirty::PAINT);
                        if *activate {
                            self.activate_link(i);
                        }
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                }
            }
            _ => EventResponse::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Block, Span};
    use super::*;

    fn long_doc() -> RichText {
        RichText::from_blocks((0..500).map(|i| match i % 5 {
            0 => Block::code(format!("fn f{i}() {{}}")),
            1 => Block::quote([Span::new(format!("citação {i}"))]),
            _ => Block::paragraph([
                Span::new(format!("parágrafo {i} ")),
                Span::new("com link").link("https://example.com"),
            ]),
        }))
    }

    fn paint(w: &Md3RichText, rect: LayoutRect, clip: LayoutRect) -> (Vec<String>, usize) {
        let theme = ThemeManager::default();
        let (mut prims, mut text) = (Vec::new(), Vec::new());
        w.render(rect, clip, &theme, &mut prims);
        w.render_text(rect, clip, &theme, &mut text);
        let text = text
            .iter()
            .map(|t| format!("{}@{}", t.text, t.baseline_y))
            .collect();
        (text, prims.len())
    }

    /// With the clip on a small window, only the blocks that cross it are
    /// painted; what appears inside the clip is the same as in the full paint.
    #[test]
    fn only_blocks_crossing_the_clip_are_painted() {
        let w = Md3RichText::new(long_doc());
        let height = w.content_height(600.0);
        let rect = LayoutRect::new(0.0, 0.0, 600.0, height);
        w.width_hint.set(600.0);
        let (all, all_prims) = paint(&w, rect, rect);
        assert!(
            all.len() >= 500,
            "at least one command per block: {}",
            all.len()
        );

        let clip = LayoutRect::new(0.0, height * 0.5, 600.0, 200.0);
        let (some, some_prims) = paint(&w, rect, clip);
        let layout = w.layout_for(600.0);
        let painted = layout.visible_blocks(rect, clip.intersect(rect)).len();
        assert!(painted <= 12, "{painted} blocks painted of 500");
        assert!(
            !some.is_empty() && some.len() <= 2 * painted,
            "{}",
            some.len()
        );
        assert!(some_prims < all_prims / 20, "{some_prims} of {all_prims}");
        // Everything inside the clip stays there, in the same order.
        let inside: Vec<&String> = all
            .iter()
            .filter(|t| {
                let y: f32 = t
                    .rsplit('@')
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(-1.0);
                y >= clip.y && y <= clip.y + clip.height
            })
            .collect();
        assert!(!inside.is_empty());
        let mut rest = some.iter();
        for t in inside {
            assert!(rest.any(|s| s == t), "{t} sumiu");
        }

        // Clip outside the widget: nothing.
        let away = LayoutRect::new(0.0, height + 100.0, 600.0, 200.0);
        assert_eq!(paint(&w, rect, away), (Vec::new(), 0));
        drop(layout);
        // Accessibility does not depend on the clip: links outside it stay.
        assert_eq!(w.virtual_accessibility_nodes(rect).len(), 300);
    }

    /// Defect: an italic span is drawn italic. Its command asks for
    /// italic and its glyphs rasterize differently from the regular span's
    /// (the italic face, or skewed outlines when the font has none).
    #[test]
    fn italic_spans_are_drawn_italic() {
        use iron_engine_core::text::layout::TextLayout;
        let roboto: &[u8] = include_bytes!("../../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        assert!(TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0).is_ok());
        let w = Md3RichText::new(RichText::from_blocks([Block::paragraph([
            Span::new("Ill "),
            Span::new("Ill").italic(),
        ])]));
        let rect = LayoutRect::new(0.0, 0.0, 600.0, w.content_height(600.0));
        w.width_hint.set(600.0);
        let theme = ThemeManager::default();
        let mut text = Vec::new();
        w.render_text(rect, rect, &theme, &mut text);
        let regular = text.iter().find(|t| !t.effects.italic);
        let italic = text.iter().find(|t| t.effects.italic);
        assert!(
            regular.is_some() && italic.is_some(),
            "one regular and one italic run: {text:?}"
        );
        let (Some(regular), Some(italic)) = (regular, italic) else {
            return;
        };
        assert_eq!(italic.text, "Ill");
        let mut atlas = iron_engine_core::text::GlyphAtlas::with_font_config(
            256,
            iron_engine_core::text::FontSourceConfig {
                system_fonts: false,
                ..Default::default()
            },
        );
        let mut first = |t: &iron_engine_core::core::widget::TextDrawCommand| {
            let shaped = TextLayout::shape_face(&t.text, t.size_pt, t.weight, t.effects.italic);
            shaped
                .glyphs
                .first()
                .and_then(|g| atlas.get_or_rasterize_shaped_px(g, t.size_pt as f32))
                .map(|g| (g.width, g.left))
        };
        let (upright, slanted) = (first(regular), first(italic));
        assert!(
            upright.zip(slanted).is_some_and(|(u, s)| s.0 > u.0 + 2.0),
            "{upright:?} vs {slanted:?}"
        );
    }
}

/// What the cached layout came from, when the content changed afterwards.
#[derive(Debug)]
enum Stale {
    /// The whole previous document.
    Doc(RichText),
    /// The previous document had `old_len` blocks and only the blocks
    /// from `first` on changed (no copy of the document is kept).
    From { first: usize, old_len: usize },
}

#[cfg(test)]
mod replace_from_tests {
    use super::*;

    fn doc(n: usize, tag: &str) -> RichText {
        let text: String = (0..n)
            .map(|i| {
                format!("Block {i} {tag} with [a link](https://example.com/{i}) and words.\n\n")
            })
            .collect();
        RichText::from_markdown(&text)
    }

    /// The layout after `replace_from` is the one of a fresh widget, and
    /// the links are the ones of the new document.
    #[test]
    fn replace_from_matches_a_fresh_layout() {
        let old = doc(12, "old");
        for first in [0usize, 5, 11, 12] {
            let mut new = old.clone();
            new.blocks.truncate(first);
            new.blocks.extend(doc(4, "new").blocks);
            let mut text = Md3RichText::new(old.clone());
            let _ = text.content_height(320.0);
            text.replace_from(first, new.blocks.get(first..).unwrap_or(&[]));
            let fresh = Md3RichText::new(new.clone());
            assert_eq!(text.content(), &new);
            assert_eq!(text.links, new.links());
            assert!((text.content_height(320.0) - fresh.content_height(320.0)).abs() < 0.01);
            let (a, b) = (text.layout_for(320.0), fresh.layout_for(320.0));
            assert_eq!(a.lines.len(), b.lines.len());
            assert_eq!(a.blocks.len(), b.blocks.len());
        }
    }

    /// A block that grows at the end through `replace_from_span` (also
    /// with blocks after it) gives the content, links and layout of a fresh
    /// widget.
    #[test]
    fn replace_from_span_matches_a_fresh_layout() {
        let old = doc(6, "old");
        for kept in [1usize, 2, 3] {
            let mut new = old.clone();
            if let Some(last) = new.blocks.last_mut() {
                last.spans.truncate(kept);
                // A link that runs on into the new spans.
                if let Some(href) = last.spans.last().and_then(|s| s.style.link.clone()) {
                    last.spans
                        .push(iron_text::Span::new(" continued").italic().link(href));
                }
                last.spans.push(iron_text::Span::new(" grown with words"));
                last.spans
                    .push(iron_text::Span::new("a new link").link("https://example.com/new"));
            }
            new.blocks.extend(doc(2, "after").blocks);
            let first = old.blocks.len() - 1;
            let mut text = Md3RichText::new(old.clone());
            let _ = text.content_height(320.0);
            text.replace_from_span(first, kept, new.blocks.get(first..).unwrap_or(&[]));
            let fresh = Md3RichText::new(new.clone());
            assert_eq!(text.content(), &new);
            assert_eq!(text.links, new.links());
            assert!((text.content_height(320.0) - fresh.content_height(320.0)).abs() < 0.01);
            {
                let (a, b) = (text.layout_for(320.0), fresh.layout_for(320.0));
                assert_eq!(a.lines.len(), b.lines.len());
            }
            // It grows again (the kept spans are not measured twice).
            let mut newer = new.clone();
            newer.blocks.truncate(first + 1);
            let mut again = 0;
            if let Some(block) = newer.blocks.get_mut(first) {
                again = block.spans.len() - 1;
                block.spans.truncate(again);
                block
                    .spans
                    .push(iron_text::Span::new(" last").link("https://example.com/last"));
            }
            text.replace_from_span(first, again, newer.blocks.get(first..).unwrap_or(&[]));
            assert_eq!(text.content(), &newer);
            assert_eq!(text.links, newer.links());
        }
    }
}
