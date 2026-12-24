//! `DiffRowView`: the widget that paints one row (gutter, signs, code,
//! word spans, selection and the horizontal scrollbar).
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;

/// One painted row (leaf). Not hit-testable: clicks reach the list.
pub(super) struct DiffRowView {
    pub(super) id: WidgetId,
    pub(super) row: Row,
    pub(super) model: Rc<RefCell<Model>>,
    pub(super) retained: iron_engine_core::core::dirty::Retained,
}

impl std::fmt::Debug for DiffRowView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiffRowView")
            .field("row", &self.row)
            .finish_non_exhaustive()
    }
}

/// Places a box given in left-to-right offsets inside `rect` (mirrored in RTL).
pub(super) fn place(rect: LayoutRect, rtl: bool, x: f32, width: f32) -> LayoutRect {
    let x = if rtl {
        rect.x + rect.width - x - width
    } else {
        rect.x + x
    };
    LayoutRect::new(x, rect.y, width.max(0.0), rect.height)
}

/// One side of a row: the line drawn and its column (left-to-right offsets).
struct Side {
    line: usize,
    pane: Pane,
    x: f32,
    width: f32,
    number: Option<usize>,
}

impl DiffRowView {
    /// Column layout of the row: one entry per line drawn.
    fn sides(&self, model: &Model, width: f32) -> Vec<Side> {
        match self.row {
            Row::Line(i) => vec![Side {
                line: i,
                pane: Pane::Inline,
                x: 0.0,
                width,
                number: None,
            }],
            Row::Pair(old, new) => {
                let half = width * 0.5;
                let old = old.map(|i| Side {
                    line: i,
                    pane: Pane::Old,
                    x: 0.0,
                    width: half,
                    number: model.line(i).and_then(|l| l.old_no),
                });
                let new = new.map(|i| Side {
                    line: i,
                    pane: Pane::New,
                    x: half,
                    width: half,
                    number: model.line(i).and_then(|l| l.new_no),
                });
                old.into_iter().chain(new).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Where the text of a side starts (offset from the side's start).
    fn text_offset(model: &Model, mode: DiffMode) -> f32 {
        model.text_offset(mode)
    }

    /// Left edge of the code in `column` (see [`Model::code_x`]).
    fn code_x(model: &Model, column: LayoutRect, mode: DiffMode, text_width: f32) -> f32 {
        model.code_x(column, mode, text_width)
    }

    fn mode(&self) -> DiffMode {
        match self.row {
            Row::Pair(..) => DiffMode::SideBySide,
            _ => DiffMode::Inline,
        }
    }

    /// Index of this row when it is inside the selection.
    fn selected_index(&self, model: &Model) -> Option<usize> {
        let selection = model.selection.filter(|s| !s.is_empty())?;
        let (start, end) = selection.ordered();
        let rows = model
            .rows
            .get(start.row..=end.row.min(model.rows.len().checked_sub(1)?))?;
        rows.iter()
            .position(|r| *r == self.row)
            .map(|p| p + start.row)
    }

    fn paint_backgrounds(
        &self,
        model: &Model,
        rect: LayoutRect,
        clip: LayoutRect,
        s: &DynamicScheme,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let colors = DiffColors::of(s);
        let none = Argb::TRANSPARENT;
        match self.row {
            Row::Fold { .. } => {
                out.push(shape(rect, clip, [0.0; 4], s.surface_container, none, 0.0));
                // A folded run inside the selection is copied whole.
                if self
                    .selected_index(model)
                    .and_then(|i| model.fold_selected(i))
                    .is_some()
                {
                    let tint = s.primary.with_alpha(60);
                    out.push(shape(rect, clip, [0.0; 4], tint, none, 0.0));
                }
                return;
            }
            Row::Header(h) => {
                let fill = match model.doc.headers.get(h).map(|h| h.kind) {
                    Some(HeaderKind::File) => s.surface_container_highest,
                    _ => s.surface_container_low,
                };
                out.push(shape(rect, clip, [0.0; 4], fill, none, 0.0));
                return;
            }
            _ => {}
        }
        let mode = self.mode();
        let selected_index = self.selected_index(model);
        for side in self.sides(model, rect.width) {
            let Some(line) = model.line(side.line) else {
                continue;
            };
            let column = place(rect, model.rtl, side.x, side.width);
            let kind = colors.of_kind(line.kind);
            if let Some((fill, _, _)) = kind {
                out.push(shape(column, clip, [0.0; 4], fill, none, 0.0));
            }
            let changed_words = kind.is_some() && line.spans.iter().any(|s| s.changed);
            let selected = selected_index.and_then(|i| model.selected_in(i, side.pane));
            if !changed_words && selected.is_none() {
                continue;
            }
            let layout = TextLayout::shape(&line.text, model.font_size());
            let bounds = layout.grapheme_boundaries();
            let grapheme = |byte: usize| bounds.partition_point(|b| *b < byte);
            let x_at = |byte: usize| layout.caret(grapheme(byte), CaretAffinity::default()).x;
            let code_x = Self::code_x(model, column, mode, layout.width);
            let text_clip = clip.intersect(model.text_area(column, mode));
            // Changed words on the stronger tone.
            if let (true, Some((_, strong, _))) = (changed_words, kind) {
                for span in line.spans.iter().filter(|s| s.changed) {
                    let start = x_at(span.range.start);
                    let end = x_at(span.range.end);
                    let word = LayoutRect::new(
                        code_x + start,
                        rect.y + 1.0,
                        (end - start).max(1.0),
                        (rect.height - 2.0).max(0.0),
                    );
                    out.push(shape(word, text_clip, [2.0; 4], strong, none, 0.0));
                }
            }
            // The selection, as a selectable `Md3Text` paints it.
            if let Some(range) = selected {
                let tint = s.primary.with_alpha(60);
                let mut spans = if range.is_empty() {
                    Vec::new()
                } else {
                    layout.selection_spans(&line.text, grapheme(range.start)..grapheme(range.end))
                };
                let continues = selected_index
                    .zip(model.selection)
                    .is_some_and(|(i, s)| i < s.ordered().1.row);
                if continues {
                    // The line break is selected too: a sliver after the text.
                    spans.push((layout.width, model.digit * 0.5));
                }
                for (x, w) in spans {
                    let band = LayoutRect::new(code_x + x, rect.y, w.max(1.0), rect.height);
                    out.push(shape(band, text_clip, [0.0; 4], tint, none, 0.0));
                }
            }
        }
        if mode == DiffMode::SideBySide {
            let divider = place(rect, model.rtl, rect.width * 0.5 - 0.5, 1.0);
            out.push(shape(divider, clip, [0.0; 4], s.outline_variant, none, 0.0));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_code(
        model: &Model,
        line_index: usize,
        x: f32,
        baseline: f32,
        background: Option<(Argb, Argb, Argb)>,
        palette: &SyntaxPalette,
        clip: LayoutRect,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let Some(line) = model.line(line_index) else {
            return;
        };
        let size = model.font_size();
        // A changed word sits on the stronger tone, so a piece inside
        // one is checked against that tone, not the line background.
        let color_on = |kind: TokenKind, changed: bool| {
            let preferred = palette.color(kind);
            match background {
                Some((_, strong, on)) if changed => readable(strong, preferred, on),
                Some((bg, _, on)) => readable(bg, preferred, on),
                None => preferred,
            }
        };
        let color = |kind: TokenKind| color_on(kind, false);
        let tokens = model
            .doc
            .tokens
            .get(line_index)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if tokens.is_empty() || iron_text::syntax::has_rtl(&line.text) {
            out.push(TextDrawCommand::text(
                line.text.as_str(),
                x,
                baseline,
                size,
                color(TokenKind::Text).to_linear_f32_rgba(),
                clip.to_array(),
            ));
            return;
        }
        let layout = TextLayout::shape(&line.text, size);
        let bounds = layout.grapheme_boundaries();
        let x_at = |byte: usize| {
            let index = bounds.partition_point(|b| *b < byte);
            layout.caret(index, CaretAffinity::default()).x
        };
        // Neighbouring stretches of the same color in one command.
        let mut run: Option<(std::ops::Range<usize>, Argb)> = None;
        let mut flush = |range: std::ops::Range<usize>, c: Argb| {
            if let Some(piece) = line.text.get(range.clone()) {
                if !piece.trim().is_empty() {
                    out.push(TextDrawCommand::text(
                        piece,
                        x + x_at(range.start),
                        baseline,
                        size,
                        c.to_linear_f32_rgba(),
                        clip.to_array(),
                    ));
                }
            }
        };
        // Token segments cut at the edges of the changed words.
        let mut cuts: Vec<usize> = line
            .spans
            .iter()
            .filter(|s| s.changed)
            .flat_map(|s| [s.range.start, s.range.end])
            .collect();
        cuts.sort_unstable();
        cuts.dedup();
        let in_changed = |at: usize| {
            line.spans
                .iter()
                .any(|s| s.changed && s.range.start <= at && at < s.range.end)
        };
        let pieces = segments(&line.text, tokens)
            .into_iter()
            .flat_map(|(range, kind)| {
                let mut edges = vec![range.start];
                edges.extend(
                    cuts.iter()
                        .copied()
                        .filter(|c| range.start < *c && *c < range.end),
                );
                edges.push(range.end);
                edges
                    .windows(2)
                    .filter_map(|w| match w {
                        [a, b] => Some((*a..*b, kind)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            });
        for (range, kind) in pieces {
            let c = color_on(kind, background.is_some() && in_changed(range.start));
            run = match run {
                Some((prev, pc)) if pc == c => Some((prev.start..range.end, pc)),
                Some((prev, pc)) => {
                    flush(prev, pc);
                    Some((range, c))
                }
                None => Some((range, c)),
            };
        }
        if let Some((range, c)) = run {
            flush(range, c);
        }
    }

    fn paint_text(
        &self,
        model: &Model,
        rect: LayoutRect,
        clip: LayoutRect,
        s: &DynamicScheme,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let clip = clip.intersect(rect);
        let size = model.font_size();
        let baseline = rect.y + rect.height * 0.5 + baseline_offset(size);
        let label = model.metrics.type_style(TypeRole::LabelMedium);
        match self.row {
            Row::Fold { len, .. } => {
                let text = model.fold_label(len);
                let width = TextLayout::shape_styled(&text, &label).width;
                let at = place(rect, model.rtl, model.gutter + model.diff().padding, width);
                out.push(TextDrawCommand::styled(
                    text,
                    at.x,
                    label.centered_baseline(rect.y, rect.height),
                    &label,
                    s.on_surface_variant.to_linear_f32_rgba(),
                    clip.to_array(),
                ));
                return;
            }
            Row::Header(h) => {
                let Some(header) = model.doc.headers.get(h) else {
                    return;
                };
                let (style, color) = match header.kind {
                    HeaderKind::File => {
                        (model.metrics.type_style(TypeRole::TitleSmall), s.on_surface)
                    }
                    HeaderKind::Hunk => (label, s.on_surface_variant),
                };
                let width = TextLayout::shape_styled(&header.text, &style).width;
                let at = place(rect, model.rtl, model.diff().padding, width);
                out.push(TextDrawCommand::styled(
                    header.text.as_str(),
                    at.x,
                    style.centered_baseline(rect.y, rect.height),
                    &style,
                    color.to_linear_f32_rgba(),
                    clip.to_array(),
                ));
                return;
            }
            _ => {}
        }
        let colors = DiffColors::of(s);
        let palette = SyntaxPalette::from_scheme(s);
        let mode = self.mode();
        let gutter_style = model.metrics.type_style(TypeRole::LabelSmall);
        for side in self.sides(model, rect.width) {
            let Some(line) = model.line(side.line) else {
                continue;
            };
            let column = place(rect, model.rtl, side.x, side.width);
            let side_clip = clip.intersect(column);
            let kind_colors = colors.of_kind(line.kind);
            // Line numbers, aligned to the code.
            let numbers: Vec<Option<usize>> = match mode {
                DiffMode::Inline => vec![line.old_no, line.new_no],
                DiffMode::SideBySide => vec![side.number],
            };
            for (k, number) in numbers.into_iter().enumerate() {
                let Some(number) = number else {
                    continue;
                };
                let text = number.to_string();
                let width = TextLayout::shape_styled(&text, &gutter_style).width;
                let x = side.x + model.gutter * (k as f32 + 1.0) - model.diff().padding - width;
                let at = place(rect, model.rtl, x, width);
                out.push(TextDrawCommand::styled(
                    text,
                    at.x,
                    baseline,
                    &gutter_style,
                    match kind_colors {
                        Some((bg, _, on)) => readable(bg, s.on_surface_variant, on),
                        None => s.on_surface_variant,
                    }
                    .to_linear_f32_rgba(),
                    side_clip.to_array(),
                ));
            }
            // Sign column.
            if let Some((_, _, on)) = kind_colors {
                let sign = if line.kind == DiffKind::Insert {
                    "+"
                } else {
                    "-"
                };
                let sign_x = side.x + Self::text_offset(model, mode)
                    - model.diff().sign
                    - model.diff().padding * 0.5;
                let at = place(rect, model.rtl, sign_x + 4.0, model.digit);
                out.push(TextDrawCommand::text(
                    sign,
                    at.x,
                    baseline,
                    size,
                    on.to_linear_f32_rgba(),
                    side_clip.to_array(),
                ));
            }
            // Code, left to right from the start of its text area.
            let text_width = if model.rtl {
                TextLayout::shape(&line.text, size).width
            } else {
                0.0
            };
            let code_x = Self::code_x(model, column, mode, text_width);
            Self::push_code(
                model,
                side.line,
                code_x,
                baseline,
                kind_colors,
                &palette,
                side_clip.intersect(model.text_area(column, mode)),
                out,
            );
        }
    }
}

impl Widget for DiffRowView {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let height = self
            .model
            .try_borrow()
            .map_or(0.0, |model| model.height_of(self.row));
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, self.row.key()) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained
            .record(engine, start, node, ctx, &style, self.row.key())
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Ok(model) = self.model.try_borrow() {
            self.paint_backgrounds(&model, rect, clip, theme.scheme(), out);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if let Ok(model) = self.model.try_borrow() {
            self.paint_text(&model, rect, clip, theme.scheme(), out);
        }
    }

    fn tick(&mut self, _dt: f32) -> bool {
        false
    }
}
