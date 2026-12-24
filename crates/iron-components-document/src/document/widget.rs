//! Implementation of the `Md3DocumentEditor` widget.

use super::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;

impl Widget for Md3DocumentEditor {
    fn cursor_at(
        &self,
        _point: iron_engine_core::core::coords::LogicalPoint,
        _rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        Some(iron_engine_core::core::cursor::CursorIcon::Text)
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.flags.flags())
    }
    /// Retained layout. The layout reads only the public `style`
    /// (a mounted editor is reached through `downcast_mut`, which marks
    /// everything) and the context; the document scrolls inside that box.
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        // A direct write to the public `style` is seen.
        self.flags.is_clean() && self.flags.laid_with(&self.style)
    }
    fn is_focusable(&self) -> bool {
        true
    }
    /// Tab reaches the editor (indent in code); outside code it
    /// returns `Ignored` and focus moves on.
    fn wants_tab(&self) -> bool {
        self.focused
    }
    fn set_wakeup_notifier(&mut self, wake: Wake) {
        for (image, _) in self.images.get_mut().values_mut().flatten() {
            image.set_wakeup_notifier(wake.clone());
        }
        self.wake = Some(wake);
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.blink.set_reduced_motion(reduced);
    }
    fn tick_idle(&self) -> bool {
        !self.blink.armed()
            && !self.flags.flags().needs_tick()
            && self
                .images
                .borrow()
                .values()
                .flatten()
                .all(|(image, _)| image.tick_idle())
    }
    fn tick(&mut self, dt: f32) -> bool {
        // The decoding of an image finished: paint again.
        let mut decoded = false;
        for (image, _) in self.images.get_mut().values_mut().flatten() {
            decoded |= image.tick(dt);
        }
        if decoded {
            self.flags.mark(Dirty::PAINT);
        }
        let changed = if self.focused {
            self.blink.tick(self.wake.as_ref())
        } else {
            self.blink.stop();
            false
        };
        if changed {
            self.flags.mark(Dirty::PAINT);
        }
        if !self.blink.armed() {
            self.flags.flags().settle_tick();
        }
        changed || decoded
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::slot_with(
            theme,
            rect,
            md3_design::app_style::StyleSlot::Document,
            &md3_design::app_style::StyleOverride::NONE,
        )
    }

    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        // A rebuild recreated the focused editor: it keeps the focus and the caret.
        if iron_controls::inputs::adopts_rebuilt_focus(&mut self.fresh, self.id) && !self.focused {
            self.focused = true;
            if let Some((caret, anchor, preedit)) = recall_document_caret(self.id) {
                self.caret = caret;
                self.anchor = anchor;
                self.preedit = preedit;
            }
            self.restart_blink();
            self.flags.mark(Dirty::PAINT);
        }
        self.rtl = ctx.direction == TextDirection::Rtl;
        if let Some(node) = self.flags.recall(engine, ctx, &self.style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.flags.record(engine, start, node, ctx, &self.style, 0)
    }

    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.view.set(r);
        let s = theme.scheme();
        let eff = clip.intersect(r);
        let mut page = iron_controls::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::Document,
            &iron_controls::widget_kit::style::StyleOverride::NONE,
            r.height,
        );
        if let (true, Some((_, width))) = (self.focused, page.border) {
            page.border = Some((s.primary, width));
        }
        out.push(iron_controls::widget_kit::style::paint_surface(
            theme, &page, r, eff, 1.0,
        ));
        if self.find.open {
            let bar = LayoutRect::new(
                r.x,
                r.y,
                r.width,
                self.find.height(&self.metrics.components().find_bar),
            );
            self.find
                .render(bar, eff, theme, &self.metrics.components().find_bar, out);
        }
        let view = self.text_view(r);
        let vclip = eff.intersect(LayoutRect::new(
            r.x,
            view.y - PAD * 0.5,
            r.width,
            view.height + PAD,
        ));
        let ox = view.x - self.scroll_x;
        let (sa, sb) = self.selection();
        let blocks = self.visible_layouts(view);
        self.painted_images.borrow_mut().clear();
        // Search: occurrences in the visible paragraphs.
        let (first, last) = self.visible.get();
        let lo = self.matches.partition_point(|m| m.0.block < first);
        let hi = self.matches.partition_point(|m| m.0.block < last);
        for (i, layout_y) in blocks.iter().map(|(i, y, _)| (*i, *y)) {
            let Some((_, _, layout)) = blocks.iter().find(|v| v.0 == i) else {
                continue;
            };
            let shift = self.rtl_shift(layout, view);
            self.paint_block(
                i,
                layout,
                ox + shift,
                layout_y,
                view.width,
                vclip,
                s,
                theme,
                out,
            );
            self.paint_image(i, ox + shift, layout_y, vclip, theme, out);
            for (mi, (ms, me)) in self.matches.iter().enumerate().take(hi).skip(lo) {
                if ms.block != i {
                    continue;
                }
                let current = self.find.current == Some(mi);
                let color = if current {
                    s.tertiary.with_alpha(110)
                } else {
                    s.tertiary_container.with_alpha(160)
                };
                for [x, y, w, h] in
                    layout.selection_rects(RichPos::new(0, ms.offset), RichPos::new(0, me.offset))
                {
                    out.push(rect(
                        [ox + shift + x, layout_y + y, w, h],
                        vclip,
                        color.to_linear_f32_rgba(),
                    ));
                }
            }
            if sa != sb && i >= sa.block && i <= sb.block {
                let from = if i == sa.block { sa.offset } else { 0 };
                let len = self.model.block(i).map_or(0, Block::len);
                let to = if i == sb.block { sb.offset } else { len };
                for [x, y, w, h] in
                    layout.selection_rects(RichPos::new(0, from), RichPos::new(0, to))
                {
                    out.push(rect(
                        [ox + shift + x, layout_y + y, w, h],
                        vclip,
                        s.primary.with_alpha(60).to_linear_f32_rgba(),
                    ));
                }
                if i < sb.block {
                    // The selected paragraph break.
                    if let Some((x, y, h)) = layout.caret(RichPos::new(0, len)) {
                        out.push(rect(
                            [ox + shift + x, layout_y + y, 6.0, h],
                            vclip,
                            s.primary.with_alpha(60).to_linear_f32_rgba(),
                        ));
                    }
                }
            }
        }
        // Caret.
        self.ime_area.set(None);
        if let Some((x, y, h)) = self.caret_geom(self.caret) {
            let sx = ox + x;
            let sy = view.y + (y - self.scroll_y) as f32;
            let pre_w = self.preedit.as_deref().map_or(0.0, |p| {
                let size = self
                    .metrics
                    .type_style(block_role(
                        self.model
                            .block(self.caret.block)
                            .map_or(BlockKind::Paragraph, |b| b.kind),
                    ))
                    .size;
                iron_engine_core::text::layout::TextLayout::shape(p, size).width
            });
            if pre_w > 0.0 {
                out.push(rect(
                    [sx, sy + h - 3.0, pre_w, 1.5],
                    vclip,
                    s.primary.to_linear_f32_rgba(),
                ));
            }
            self.ime_area
                .set(Some(LayoutRect::new(sx + pre_w, sy, 2.0, h)));
            if self.focused && self.blink.visible() && !self.readonly {
                out.push(rect(
                    [sx + pre_w, sy + 2.0, 2.0, h - 4.0],
                    vclip,
                    s.primary.to_linear_f32_rgba(),
                ));
            }
        }
        // Scroll bar.
        let total = self.content_height() as f32;
        if total > view.height + 1.0 {
            let track = view.height;
            let thumb = (track * track / total).max(24.0);
            let max_scroll = (total - track).max(1.0);
            let y = view.y + (track - thumb) * (self.scroll_y as f32 / max_scroll).clamp(0.0, 1.0);
            out.push(GpuPrimitiveInstance {
                corner_radii: iron_controls::widget_kit::style::corners(
                    theme,
                    md3_design::tokens::CornerRole::ExtraSmall,
                    0.0,
                ),
                ..rect(
                    [r.x + r.width - SCROLLBAR - 2.0, y, SCROLLBAR - 2.0, thumb],
                    eff,
                    s.on_surface_variant.with_alpha(90).to_linear_f32_rgba(),
                )
            });
        }
    }

    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::PaintCommand>,
    ) {
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
        if overlay {
            return;
        }
        // The textures of the visible images, as Md3Image does.
        let images = self.images.borrow();
        for (src, rect) in self.painted_images.borrow().iter() {
            if let Some(Some((image, _))) = images.get(src) {
                image.ordered_paint(*rect, clip, theme, &[], &[], false, out);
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
        let s = theme.scheme();
        let eff = clip.intersect(r);
        if self.find.open {
            let bar = LayoutRect::new(
                r.x,
                r.y,
                r.width,
                self.find.height(&self.metrics.components().find_bar),
            );
            self.find
                .render_text(bar, eff, theme, self.strings, &self.metrics, out);
        }
        let view = self.text_view(r);
        let vclip = eff
            .intersect(LayoutRect::new(
                r.x,
                view.y - PAD * 0.5,
                r.width,
                view.height + PAD,
            ))
            .to_array();
        let ox = view.x - self.scroll_x;
        for (i, y, layout) in self.visible_layouts(view) {
            let shift = self.rtl_shift(&layout, view);
            self.paint_block_text(i, &layout, ox + shift, y, vclip, s, theme, out);
        }
        // IME preedit at the caret.
        if let (Some(p), Some((x, y, h))) = (self.preedit.as_ref(), self.caret_geom(self.caret)) {
            let size = self
                .metrics
                .type_style(block_role(
                    self.model
                        .block(self.caret.block)
                        .map_or(BlockKind::Paragraph, |b| b.kind),
                ))
                .size;
            out.push(TextDrawCommand::text(
                p.clone(),
                ox + x,
                view.y + (y - self.scroll_y) as f32 + h * 0.5 + baseline_offset(size),
                size,
                s.primary.to_linear_f32_rgba(),
                vclip,
            ));
        }
    }

    fn ime_caret_area(&self, _rect: LayoutRect) -> Option<LayoutRect> {
        if self.readonly || !self.focused {
            return None;
        }
        self.ime_area.get()
    }

    /// Prose over several lines.
    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        if self.readonly || !self.focused {
            return None;
        }
        Some(
            self.input_traits
                .apply(iron_engine_core::core::text_input::TextInputTraits::prose()),
        )
    }

    fn handle_event(&mut self, event: &DomEvent, r: LayoutRect) -> EventResponse {
        // A rebuild may come before the next paint: the recreated editor
        // adopts the caret remembered after this event.
        #[allow(clippy::redundant_closure_call)]
        let response = (|| {
            self.view.set(r);
            match &event.kind {
                DomEventKind::AccessibilitySetValue(value) if !self.readonly => {
                    // The whole text is replaced as one undoable edit.
                    self.preedit = None;
                    self.set_selection(RichPos::default(), self.model.end());
                    self.insert(value, false);
                    self.flags.mark(Dirty::PAINT);
                    EventResponse::Consumed
                }
                DomEventKind::AccessibilitySetSelection { anchor, focus } => {
                    let (anchor, focus) = self.with_a11y_text(|t| {
                        (
                            t.pos_of(&self.model, *anchor),
                            t.pos_of(&self.model, *focus),
                        )
                    });
                    self.set_selection(anchor, focus);
                    EventResponse::Consumed
                }
                DomEventKind::Focus => {
                    self.focused = true;
                    self.tab_released = false;
                    self.restart_blink();
                    self.flags.mark(Dirty::PAINT);
                    EventResponse::Consumed
                }
                DomEventKind::Blur => {
                    self.focused = false;
                    self.dragging = false;
                    self.preedit = None;
                    self.find.preedit = None;
                    self.blink.stop();
                    self.flags.mark(Dirty::PAINT);
                    EventResponse::Consumed
                }
                DomEventKind::PointerDown { .. } => {
                    if !r.contains_point(event.client_x, event.client_y) {
                        if self.focused {
                            self.focused = false;
                            self.blink.stop();
                            self.flags.mark(Dirty::PAINT);
                        }
                        return EventResponse::Ignored;
                    }
                    self.focused = true;
                    self.suppress_click = false;
                    if self.find.open
                        && event.client_y
                            < r.y + self.find.height(&self.metrics.components().find_bar)
                    {
                        let bar = LayoutRect::new(
                            r.x,
                            r.y,
                            r.width,
                            self.find.height(&self.metrics.components().find_bar),
                        );
                        // A click moves the caret of the field: no whole-field selection.
                        self.find.all_selected = false;
                        let action = self.find.click(
                            bar,
                            &self.metrics.components().find_bar,
                            event.client_x,
                            event.client_y,
                        );
                        self.find_action(action);
                        self.suppress_click = true;
                        return EventResponse::Consumed;
                    }
                    self.find.focus = FindField::None;
                    let pos = self.hit_point(r, event.client_x, event.client_y);
                    let extend = event.modifiers.shift;
                    self.move_to(pos, extend, false);
                    self.dragging = true;
                    EventResponse::Consumed
                }
                DomEventKind::PointerMove { x, y } if self.dragging => {
                    let pos = self.hit_point(r, *x, *y);
                    if pos != self.caret {
                        self.caret = pos;
                        self.reveal_caret();
                        self.flags.mark(Dirty::PAINT);
                    }
                    EventResponse::Consumed
                }
                DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel if self.dragging => {
                    self.dragging = false;
                    self.suppress_click = self.anchor != self.caret;
                    EventResponse::Consumed
                }
                DomEventKind::Click => {
                    if !r.contains_point(event.client_x, event.client_y) {
                        return EventResponse::Ignored;
                    }
                    self.suppress_click = false;
                    EventResponse::Consumed
                }
                DomEventKind::DoubleClick => {
                    if !r.contains_point(event.client_x, event.client_y) {
                        return EventResponse::Ignored;
                    }
                    let pos = self.hit_point(r, event.client_x, event.client_y);
                    let text = self.block_text(pos.block);
                    let (s, e) = word_range(&text, pos.offset);
                    self.set_selection(RichPos::new(pos.block, s), RichPos::new(pos.block, e));
                    EventResponse::Consumed
                }
                DomEventKind::Wheel { .. } => {
                    if !r.contains_point(event.client_x, event.client_y) {
                        return EventResponse::Ignored;
                    }
                    let (right, down) = event.kind.wheel_travel().unwrap_or_default();
                    let (dx, dy) = if event.modifiers.shift && right == 0.0 {
                        (down, 0.0)
                    } else {
                        (right, down)
                    };
                    let before = (self.scroll_y, self.scroll_x);
                    if dy != 0.0 {
                        let y = self.scroll_y + f64::from(dy);
                        self.scroll_to(y);
                    }
                    if dx != 0.0 && !self.wrap {
                        // Never past the widest visible line.
                        let view = self.text_view(r);
                        let widest = self
                            .visible_layouts(view)
                            .iter()
                            .flat_map(|(_, _, layout)| layout.lines.iter())
                            .flat_map(|line| line.frags.iter())
                            .map(|frag| frag.x + frag.width)
                            .fold(0.0_f32, f32::max);
                        let max_x = (widest - view.width).max(0.0);
                        self.scroll_x = (self.scroll_x + dx).clamp(0.0, max_x);
                        self.flags.mark(Dirty::PAINT);
                    }
                    if before == (self.scroll_y, self.scroll_x) {
                        EventResponse::Ignored
                    } else {
                        EventResponse::Consumed
                    }
                }
                DomEventKind::ImePreedit(text, _)
                    if self.focused && self.find.open && self.find.focus != FindField::None =>
                {
                    // The composition goes to the focused bar field, not the document.
                    self.find.preedit = (!text.is_empty()).then(|| text.clone());
                    self.flags.mark(Dirty::PAINT);
                    EventResponse::Consumed
                }
                DomEventKind::ImePreedit(text, _) if self.focused && !self.readonly => {
                    self.preedit = (!text.is_empty()).then(|| text.clone());
                    self.flags.mark(Dirty::PAINT);
                    EventResponse::Consumed
                }
                DomEventKind::TextInput(text) if self.focused => {
                    if self.find.open && self.find.focus != FindField::None {
                        let action = self.find.text_input(text);
                        self.find_action(action);
                        return EventResponse::Consumed;
                    }
                    if self.readonly || text.chars().all(char::is_control) {
                        return EventResponse::Ignored;
                    }
                    self.preedit = None;
                    self.insert(text, true);
                    EventResponse::Consumed
                }
                DomEventKind::KeyDown {
                    key_code,
                    shift,
                    ctrl,
                    alt,
                } if self.focused && !*alt => self.handle_key(*key_code, *shift, *ctrl),
                _ => EventResponse::Ignored,
            }
        })();
        if self.focused {
            remember_document_caret(self.id, self.caret, self.anchor, self.preedit.as_deref());
        }
        response
    }

    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        // The plain text of the whole document (no markup), built once per
        // model revision; the caret and the selection are flat grapheme
        // indices into it, as in `Md3CodeEditor`.
        let (value, run, anchor, focus) = self.with_a11y_text(|t| {
            (
                t.value.clone(),
                t.run,
                t.flat_index(&self.model, self.anchor),
                t.flat_index(&self.model, self.caret),
            )
        });
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::TextField, r)
            .with_label(self.strings.document_editor_label)
            .with_value(value.clone())
            .with_focusable(true)
            .with_focused(self.focused)
            .with_multiline(true);
        node.text = Some(iron_engine_core::core::accessibility::AccessibleText {
            run,
            value,
            anchor,
            focus,
            readonly: self.readonly,
            line_runs: Vec::new(),
            geometry: Vec::new(),
            anchor_affinity: Default::default(),
            focus_affinity: Default::default(),
        });
        if self.find.open {
            node = node.with_description(Some(self.find.status(self.strings)));
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
        // Each visible raw block has its own node, with a name that says
        // it is not edited as rich text and the source text as its value.
        let (first, last) = self.visible.get();
        let view = self.text_view(r);
        let mut out = Vec::new();
        for i in first..last.min(self.model.len()) {
            let Some(block) = self
                .model
                .block(i)
                .filter(|b| b.kind.is_raw() || b.kind.is_code())
            else {
                continue;
            };
            let id = *self
                .node_ids
                .borrow_mut()
                .entry(i)
                .or_insert_with(WidgetId::next);
            let top = view.y + (self.top_of(i) - self.scroll_y) as f32;
            let height = self.cache.borrow().heights.get(i) as f32;
            let bounds = LayoutRect::new(view.x, top, view.width, (height - GAP).max(1.0));
            let node = if block.kind.is_raw() {
                AccessibleNode::new(id, AccessibilityRole::StaticText, bounds)
                    .with_label(self.strings.doc_raw_block)
            } else {
                // Code block: name with the language and, in the description,
                // what Tab does inside it and how to leave.
                let label = match block.kind {
                    BlockKind::FencedCode(lang) if !lang.is_empty() => {
                        iron_engine_core::locale::fill(
                            self.strings.doc_code_block_template,
                            &[lang.as_str()],
                        )
                    }
                    _ => self.strings.doc_code_block.to_owned(),
                };
                AccessibleNode::new(id, AccessibilityRole::Group, bounds)
                    .with_label(label)
                    .with_description(Some(self.strings.doc_code_tab_hint.to_owned()))
                    .with_multiline(true)
            };
            out.push(node.with_value(block.text()));
        }
        // Table, visible rows and cells.
        self.table_nodes(view, &mut out);
        out
    }
}

/// Plain text of a document for the screen reader, with the flat index (in
/// graphemes, `\n` counts as 1) of the start of each block.
pub(super) struct A11yText {
    revision: u64,
    value: String,
    starts: Vec<usize>,
    /// Stable id of the text run of the editor.
    run: WidgetId,
}

impl A11yText {
    fn build(model: &DocumentModel, run: WidgetId) -> Self {
        let mut starts = Vec::with_capacity(model.len());
        let mut at = 0;
        for i in 0..model.len() {
            starts.push(at);
            at += iron_engine_core::text::grapheme_count(&model.block_text(i)) + 1;
        }
        Self {
            revision: model.revision(),
            value: model.plain_text(),
            starts,
            run,
        }
    }

    /// Flat grapheme index of `pos`.
    fn flat_index(&self, model: &DocumentModel, pos: RichPos) -> usize {
        let pos = model.clamp(pos);
        let text = model.block_text(pos.block);
        let before = text.get(..pos.offset).unwrap_or("");
        self.starts.get(pos.block).copied().unwrap_or(0)
            + iron_engine_core::text::grapheme_count(before)
    }

    /// Position of the flat grapheme index `index` (clamped to the document).
    fn pos_of(&self, model: &DocumentModel, index: usize) -> RichPos {
        let block = self
            .starts
            .partition_point(|&start| start <= index)
            .saturating_sub(1);
        let text = model.block_text(block);
        let within = index - self.starts.get(block).copied().unwrap_or(0);
        let offset: usize = iron_engine_core::text::grapheme_clusters(&text)
            .into_iter()
            .take(within)
            .map(str::len)
            .sum();
        RichPos::new(block, offset)
    }
}

impl Md3DocumentEditor {
    /// Runs `f` on the up-to-date screen-reader text of this editor.
    fn with_a11y_text<R>(&self, f: impl FnOnce(&A11yText) -> R) -> R {
        let mut slot = self.a11y_text.borrow_mut();
        let stale = slot.as_ref().is_none_or(|t| {
            t.revision != self.model.revision() || t.starts.len() != self.model.len()
        });
        if stale {
            let run = slot.as_ref().map_or_else(WidgetId::next, |t| t.run);
            *slot = Some(A11yText::build(&self.model, run));
        }
        match slot.as_ref() {
            Some(text) => f(text),
            None => f(&A11yText::build(&self.model, WidgetId::next())),
        }
    }
}

type DocumentCaret = Option<(WidgetId, RichPos, RichPos, Option<String>)>;

iron_thread_store::thread_store! {
    /// Caret, anchor and IME composition of the focused document editor, for
    /// its rebuilt instance.
    static DOCUMENT_CARET: std::cell::RefCell<DocumentCaret> = const { std::cell::RefCell::new(None) };
}

fn remember_document_caret(id: WidgetId, caret: RichPos, anchor: RichPos, preedit: Option<&str>) {
    let preedit = preedit.map(str::to_owned);
    DOCUMENT_CARET.with(|slot| *slot.borrow_mut() = Some((id, caret, anchor, preedit)));
}

fn recall_document_caret(id: WidgetId) -> Option<(RichPos, RichPos, Option<String>)> {
    DOCUMENT_CARET.with(|slot| {
        slot.borrow()
            .as_ref()
            .filter(|(slot, ..)| *slot == id)
            .map(|(_, caret, anchor, preedit)| (*caret, *anchor, preedit.clone()))
    })
}
