//! Ready-to-use text with shared measurement, wrapping and signal updates.
use super::search_highlight::{self, SearchHighlight};
use crate::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::{
    core::{
        accessibility::{AccessibilityRole, AccessibleNode},
        dirty::{Dirty, DirtyFlags, LayoutMemo},
        metrics::{TypeRole, TypeStyle, UiMetrics},
        prop::{Bind, Prop},
        theme::ThemeManager,
        widget::{TextDrawCommand, Widget, WidgetId},
        {
            graph::{Owner, Signal},
            reactive::DisposableSubscription,
        },
    },
    css::{
        flexbox::FlexDivStyle,
        values::{CssContext, CssValue},
    },
    layout::engine::{LayoutEngine, LayoutRect, TextMeasure},
    scene::instance::GpuPrimitiveInstance,
    text::layout::{wrap_line_ranges_weighted, TextLayout},
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::{cell::Cell, rc::Rc};

mod styled;
use iron_engine_core::scene::box_style::Gradient;
pub use iron_engine_core::text::effects::{
    DecorationLines, DecorationStyle, TextDecoration, TextShadow, TextStroke,
};
pub use iron_engine_core::text::hyphenation::{HyphenationLanguage, Hyphens};
pub use iron_engine_core::text::opentype::{FontFeatures, FontVariations};
use styled::{LinesMemo, TextOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Behavior when the text does not fit the available width.
pub enum TextOverflow {
    #[default]
    /// Wraps the text onto new lines.
    Wrap,
    /// Clips the text at the edge of the area.
    Clip,
    /// Clips the text with an ellipsis at the end.
    Ellipsis,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Horizontal text alignment.
pub enum TextAlign {
    #[default]
    /// Aligns to the start of the line.
    Start,
    /// Centers the text.
    Center,
    /// Aligns to the end of the line.
    End,
    /// Stretches the word spaces so every line but the last of each
    /// paragraph fills the width (CSS `text-align: justify`). The last line,
    /// and lines without spaces, align to the start of their paragraph: the
    /// right edge when it is right-to-left.
    Justify,
}

#[derive(Debug)]
/// Text widget with MD3 style and configurable overflow and alignment.
pub struct Md3Text {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    wake_binding: iron_engine_core::core::reactive::WidgetWakeBinding,
    color: Option<md3_design::color::Argb>,
    /// Color role resolved at paint time (alert on-container).
    color_role: Option<md3_design::ColorRole>,
    id: WidgetId,
    content: Signal<String>,
    dirty: Rc<Cell<bool>>,
    _subscription: DisposableSubscription,
    /// Text layout style.
    pub style: FlexDivStyle,
    font_size: u32,
    /// Material 3 role (size, weight, line height). `None` after
    /// `with_font_size`: a raw size with the theme base weight.
    role: Option<TypeRole>,
    line_height: f32,
    overflow: TextOverflow,
    align: TextAlign,
    /// Text direction of the last layout; `Start` and `End`
    /// resolve against it (start is the right edge in RTL).
    rtl: bool,
    intrinsic_width: bool,
    /// Heading level exposed as the Heading role.
    heading_level: Option<usize>,
    /// Left out of the accessibility tree because a parent node already
    /// reads this text (see `with_accessibility_hidden`).
    a11y_hidden: bool,
    /// Measures and announces the text but paints nothing: a split text draws
    /// its pieces over this box.
    paint_hidden: bool,
    /// Search text whose case-insensitive matches are marked in the
    /// text (see `with_search_highlight`), and the subscription that marks
    /// the widget for repaint when it changes.
    highlight: SearchHighlight,
    /// Reactive source of the text when it was given as a graph signal,
    /// computed or closure. Changes land in `content` on `tick`/`layout`.
    text_bind: Option<Bind<String>>,
    axes_bind: Option<Bind<FontVariations>>,
    /// True while `sync_props` writes the private store (mutes its legacy wake).
    applying: Arc<AtomicBool>,
    /// This text is a retained-layout node; its store and binds mark it.
    flags: DirtyFlags,
    memo: Option<LayoutMemo>,
    /// Optional selection (off by default).
    select: TextSelection,
    /// Line clamp, hyphenation, balance, italic, decoration, shadows.
    options: TextOptions,
    /// Drawn lines of the CSS Text path for the last text and width.
    lines_memo: std::cell::RefCell<LinesMemo>,
    /// Owns the private store created by `from_prop`, freed with the widget.
    /// Declared last so it drops after the subscription.
    _owner: Owner,
}

/// State of the selection of a selectable `Md3Text` (byte offsets).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct TextSelection {
    enabled: bool,
    anchor: usize,
    focus: usize,
    dragging: bool,
    focused: bool,
}
impl Md3Text {
    /// Measures and announces the text without painting it.
    pub(crate) fn with_paint_hidden(mut self) -> Self {
        self.paint_hidden = true;
        self
    }

    /// Text from a fixed string, a graph `Signal`/`Computed` or
    /// `Prop::derived(|| ...)`.
    pub fn new(text: impl Into<Prop<String>>) -> Self {
        Self::from_prop(text.into())
    }

    with_id_builder!();
    /// Same as [`new`](Self::new) for an already built [`Prop`]. A fixed text
    /// or a dynamic source feeds a private store, owned by the widget, through
    /// a [`Bind`].
    pub fn from_prop(text: Prop<String>) -> Self {
        let owner = Owner::new();
        let mut widget = match text {
            Prop::Fixed(text) => Self::from_signal(Signal::new_in(&owner, text)),
            dynamic => {
                let (initial, bind) = dynamic.into_parts();
                let mut text = Self::from_signal(Signal::new_in(&owner, initial));
                text.text_bind = bind.map(|bind| {
                    bind.marking(
                        text.flags.clone(),
                        Dirty::LAYOUT | Dirty::TEXT | Dirty::PAINT,
                    )
                });
                text
            }
        };
        widget._owner = owner;
        widget
    }
    /// Applies a pending change of a reactive source to the private store.
    /// The legacy wake of the private store is muted meanwhile: the host is
    /// already ticking this widget, a second wake would only cost a frame.
    fn sync_props(&mut self) -> bool {
        if let Some(axes) = self.axes_bind.as_ref().and_then(Bind::take) {
            self.options.variations = axes;
        }
        let Some(text) = self.text_bind.as_ref().and_then(Bind::take) else {
            return false;
        };
        self.applying.store(true, Ordering::Relaxed);
        let changed = self.content.set_if_changed(text);
        self.applying.store(false, Ordering::Relaxed);
        changed
    }
    /// Bind UI-thread state. Send worker updates through the host task queue to wake it.
    pub fn from_signal(content: Signal<String>) -> Self {
        let dirty = Rc::new(Cell::new(false));
        let changed = dirty.clone();
        let flags = DirtyFlags::new();
        let marked = flags.clone();
        let subscription = content.subscribe_disposable(move || {
            changed.set(true);
            marked.mark(Dirty::LAYOUT | Dirty::TEXT | Dirty::PAINT);
        });
        let mut style = FlexDivStyle::col();
        style.flex_shrink = 0.0;
        Self {
            metrics: Default::default(),
            wake_binding: Default::default(),
            color: None,
            color_role: None,
            id: WidgetId::next(),
            content,
            dirty,
            _subscription: subscription,
            style,
            font_size: 16,
            role: Some(TypeRole::BodyLarge),
            line_height: 24.0,
            overflow: TextOverflow::Wrap,
            align: TextAlign::Start,
            rtl: false,
            intrinsic_width: false,
            heading_level: None,
            a11y_hidden: false,
            paint_hidden: false,
            highlight: SearchHighlight::default(),
            text_bind: None,
            axes_bind: None,
            applying: Arc::new(AtomicBool::new(false)),
            flags,
            memo: None,
            select: TextSelection::default(),
            options: TextOptions::default(),
            lines_memo: std::cell::RefCell::new(LinesMemo::default()),
            _owner: Owner::new(),
        }
    }
    /// Text selectable by dragging, Shift+arrows and Ctrl+A, with
    /// copy via Ctrl+C. Default `false` (the text receives neither pointer nor focus).
    pub fn with_selectable(mut self, selectable: bool) -> Self {
        self.select.enabled = selectable;
        self
    }
    /// Selected range (bytes, ordered), if not empty.
    pub fn selected_range(&self) -> Option<std::ops::Range<usize>> {
        let (a, b) = (self.select.anchor, self.select.focus);
        (a != b).then(|| a.min(b)..a.max(b))
    }
    /// Selected text.
    pub fn selected_text(&self) -> Option<String> {
        let range = self.selected_range()?;
        self.content.with(|t| t.get(range).map(str::to_owned))
    }
    /// Byte ranges of the drawn lines (same wrapping as painting).
    fn line_ranges(&self, text: &str, width: f32) -> Vec<std::ops::Range<usize>> {
        let style = self.type_style();
        match self.overflow {
            TextOverflow::Wrap => {
                wrap_line_ranges_weighted(text, style.size, style.weight, width).to_vec()
            }
            _ => std::iter::once(0..text.find('\n').unwrap_or(text.len())).collect(),
        }
    }
    /// Horizontal offset of a line of `line_width` inside a box of `width`,
    /// for the alignment and the text direction: `Start` is the left edge in
    /// LTR and the right edge in RTL, `End` the opposite, as in CSS. May be
    /// negative when the line is wider than the box.
    fn align_offset(&self, width: f32, line_width: f32) -> f32 {
        let at_end = match self.align {
            TextAlign::Start | TextAlign::Justify => self.rtl,
            TextAlign::End => !self.rtl,
            TextAlign::Center => return (width - line_width) * 0.5,
        };
        if at_end {
            width - line_width
        } else {
            0.0
        }
    }
    fn line_offset(&self, line: &str, width: f32) -> f32 {
        let style = self.type_style();
        let w = TextLayout::shape_weighted(line.trim_end(), style.size, style.weight).width;
        self.align_offset(width, w).max(0.0)
    }
    /// Boxes (x, y, w, h) covering the byte range `span` of `text`, one per
    /// drawn line it touches (same wrapping as painting).
    fn range_boxes(
        &self,
        text: &str,
        r: LayoutRect,
        span: &std::ops::Range<usize>,
    ) -> Vec<[f32; 4]> {
        let style = self.type_style();
        let lh = self.resolved_line_height();
        let mut out = Vec::new();
        for (i, range) in self.line_ranges(text, r.width).into_iter().enumerate() {
            let (lo, hi) = (span.start.max(range.start), span.end.min(range.end));
            if lo >= hi {
                continue;
            }
            let line = text.get(range.clone()).unwrap_or("");
            let shaped = TextLayout::shape_weighted(line, style.size, style.weight);
            let bounds = shaped.grapheme_boundaries();
            let g0 = bounds.partition_point(|b| *b < lo - range.start);
            let g1 = bounds.partition_point(|b| *b < hi - range.start);
            let dx = r.x + self.line_offset(line, r.width);
            for (x, w) in shaped.selection_spans(line, g0..g1) {
                out.push([dx + x, r.y + i as f32 * lh, w, lh]);
            }
        }
        out
    }
    /// Baseline of drawn line `index`.
    fn baseline(&self, r: LayoutRect, index: usize) -> f32 {
        let lh = self.resolved_line_height();
        r.y + index as f32 * lh + lh * 0.5 + baseline_offset(self.resolved_font_size())
    }
    /// The drawn lines with the bytes of `text` each one shows: wrapped
    /// lines, the first line (clip), or the first line cut with "…"
    /// (ellipsis: visible up to the ellipsis).
    fn drawn_lines<'a>(
        &self,
        text: &'a str,
        width: f32,
    ) -> Vec<(std::borrow::Cow<'a, str>, std::ops::Range<usize>)> {
        let lines = self.lines(text, width);
        if self.overflow != TextOverflow::Ellipsis {
            return lines
                .into_iter()
                .zip(self.line_ranges(text, width))
                .collect();
        }
        let first = text.lines().next().unwrap_or_default();
        lines
            .into_iter()
            .map(|drawn| {
                let visible = search_highlight::visible_len(first, &drawn);
                (drawn, 0..visible)
            })
            .collect()
    }
    /// Boxes behind the search matches `marks` (byte ranges of `text`).
    fn push_highlight_boxes(
        &self,
        text: &str,
        marks: &[std::ops::Range<usize>],
        r: LayoutRect,
        clip: [f32; 4],
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let style = self.type_style();
        let lh = self.resolved_line_height();
        let (background, _) = search_highlight::mark_colors(t);
        for (i, (drawn, visible)) in self.drawn_lines(text, r.width).into_iter().enumerate() {
            let rel = search_highlight::line_marks(marks, visible);
            search_highlight::push_mark_boxes(
                out,
                &drawn,
                &rel,
                r.x + self.line_offset(&drawn, r.width),
                r.y + i as f32 * lh,
                lh,
                &style,
                clip,
                background,
            );
        }
    }
    /// Draws `text` with the search matches `marks` (sorted byte ranges) as
    /// runs of their own in `on_tertiary_container`, with the weight and
    /// the line breaks of the plain text.
    fn render_marked_text(
        &self,
        text: &str,
        marks: &[std::ops::Range<usize>],
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let style = self.type_style();
        let plain = self
            .color
            .or_else(|| self.color_role.map(|role| role.color(t.scheme())))
            .unwrap_or(t.scheme().on_surface)
            .to_linear_f32_rgba();
        let (_, marked) = search_highlight::mark_colors(t);
        let clip = clip.intersect(r).to_array();
        for (i, (drawn, visible)) in self.drawn_lines(text, r.width).into_iter().enumerate() {
            let rel = search_highlight::line_marks(marks, visible);
            search_highlight::push_marked_runs(
                out,
                &drawn,
                &rel,
                r.x + self.line_offset(&drawn, r.width),
                self.baseline(r, i),
                &style,
                plain,
                marked,
                clip,
            );
        }
    }
    /// Byte offset under the point.
    fn hit(&self, r: LayoutRect, x: f32, y: f32) -> usize {
        // Read in place (a pointer move over a selectable text
        // copied it).
        self.content.with(|text| self.hit_in(text, r, x, y))
    }
    fn hit_in(&self, text: &str, r: LayoutRect, x: f32, y: f32) -> usize {
        if self.is_extended(text) {
            return self.styled_hit(text, r, x, y);
        }
        let ranges = self.line_ranges(text, r.width);
        let lh = self.resolved_line_height();
        let index = (((y - r.y) / lh).max(0.0) as usize).min(ranges.len().saturating_sub(1));
        let Some(range) = ranges.get(index) else {
            return 0;
        };
        let line = text.get(range.clone()).unwrap_or("");
        let style = self.type_style();
        let shaped = TextLayout::shape_weighted(line, style.size, style.weight);
        let caret = shaped.hit_test_caret(x - r.x - self.line_offset(line, r.width));
        range.start
            + shaped
                .grapheme_boundaries()
                .get(caret.index)
                .copied()
                .unwrap_or(line.len())
    }
    /// The selection's byte offsets inside `text` and on char
    /// boundaries. The text can change under a selection (`set_text`, a
    /// bound signal): an offset past the end or inside a char would make
    /// every slice of it fail, and the arrows would never move it again.
    fn clamp_selection(&mut self, text: &str) {
        let floor = |at: usize| {
            let mut at = at.min(text.len());
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        self.select.anchor = floor(self.select.anchor);
        self.select.focus = floor(self.select.focus);
    }
    fn select_key(&mut self, key_code: u32, ctrl: bool, shift: bool) -> bool {
        let text = self.text();
        self.clamp_selection(&text);
        // The arrows move visually: in a right-to-left paragraph,
        // Right goes back toward its start.
        let key_code = match key_code {
            vk::ArrowLeft if iron_engine_core::text::layout::paragraph_is_rtl(&text) => {
                vk::ArrowRight
            }
            vk::ArrowRight if iron_engine_core::text::layout::paragraph_is_rtl(&text) => {
                vk::ArrowLeft
            }
            other => other,
        };
        match key_code {
            vk::A if ctrl => {
                self.select.anchor = 0;
                self.select.focus = text.len();
            }
            vk::C if ctrl => {
                return self.selected_text().is_some_and(|t| {
                    crate::widget_kit::services::widget_clipboard()
                        .set_text(&t)
                        .is_ok()
                });
            }
            vk::ArrowLeft | vk::ArrowRight if shift => {
                let f = self.select.focus.min(text.len());
                self.select.focus = if key_code == vk::ArrowRight {
                    text.get(f..)
                        .and_then(|r| {
                            iron_engine_core::text::grapheme_clusters(r)
                                .first()
                                .map(|g| f + g.len())
                        })
                        .unwrap_or(f)
                } else {
                    text.get(..f)
                        .and_then(|h| {
                            iron_engine_core::text::grapheme_clusters(h)
                                .last()
                                .map(|g| f - g.len())
                        })
                        .unwrap_or(f)
                };
            }
            vk::Escape if self.selected_range().is_some() => {
                self.select.anchor = self.select.focus;
            }
            _ => return false,
        }
        self.flags.mark(Dirty::PAINT);
        true
    }
    /// MD3 headline-small size/line-height; face/weight customization is separate.
    pub fn heading(text: impl Into<Prop<String>>) -> Self {
        let mut s = Self::new(text);
        s.font_size = 24;
        s.role = Some(TypeRole::HeadlineSmall);
        s.line_height = 32.0;
        s.intrinsic_width = true;
        s.heading_level = Some(2);
        s
    }
    /// Exposes the text as a section heading (Heading role) with the given level.
    pub fn with_heading_level(mut self, level: usize) -> Self {
        self.heading_level = Some(level.clamp(1, 6));
        self
    }
    /// Leaves the text out of the accessibility tree, for a text a parent
    /// node already reads in its own label (the term of a description list
    /// pair). Only for texts that cannot take the focus (not selectable).
    pub fn with_accessibility_hidden(mut self, hidden: bool) -> Self {
        self.a11y_hidden = hidden;
        self
    }
    /// Marks every case-insensitive occurrence of the (trimmed) `query` in
    /// the text: a `tertiary_container` background with the run drawn in
    /// `on_tertiary_container`. A change of `query` only repaints this text
    /// (same weight and wrapping, no new layout). Used by the settings page
    /// search. With [`TextOverflow::Ellipsis`] the visible part is marked:
    /// a match cut by the ellipsis is marked up to it.
    pub fn with_search_highlight(mut self, query: Signal<String>) -> Self {
        self.highlight = SearchHighlight::new(query, &self.flags);
        self
    }
    /// Reactive signal that holds the text.
    pub fn signal(&self) -> Signal<String> {
        self.content
    }
    /// Current text.
    pub fn text(&self) -> String {
        self.content.with(Clone::clone)
    }
    /// Replaces the displayed text.
    pub fn set_text(&self, text: impl Into<String>) {
        self.content.set_if_changed(text.into());
    }
    /// Sets the overflow behavior (builder).
    pub fn with_overflow(mut self, overflow: TextOverflow) -> Self {
        self.overflow = overflow;
        self
    }
    /// Explicit foreground; omit to follow the theme's on_surface role.
    /// Color by theme role, read at paint time (follows theme changes).
    pub fn with_color_role(mut self, role: md3_design::ColorRole) -> Self {
        self.color_role = Some(role);
        self.color = None;
        self
    }
    /// The color role, when one is set.
    pub fn color_role(&self) -> Option<md3_design::ColorRole> {
        self.color_role
    }
    /// Replaces the color role (and drops an explicit color), marking a repaint
    /// when it changes. For hosts whose role depends on state outside the theme.
    pub fn set_color_role(&mut self, role: Option<md3_design::ColorRole>) {
        if self.color_role != role || self.color.is_some() {
            self.color_role = role;
            self.color = None;
            self.flags.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }
    /// Sets the text color (builder).
    pub fn with_color(mut self, color: md3_design::color::Argb) -> Self {
        self.color = Some(color);
        self.color_role = None;
        self
    }
    /// Sets the horizontal alignment (builder).
    pub fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }
    /// At most `lines` wrapped lines; when the text needs more, the last one
    /// ends with "…" (CSS `line-clamp`), cut at a grapheme boundary. The
    /// accessible label keeps the whole text. `0` removes the limit.
    pub fn with_max_lines(mut self, lines: usize) -> Self {
        self.options.max_lines = (lines > 0).then_some(lines);
        self
    }
    /// Where words may break with a hyphen (CSS `hyphens`). The default,
    /// [`Hyphens::Manual`], breaks only at soft hyphens (U+00AD) and draws a
    /// hyphen there; [`Hyphens::Auto`] also hyphenates words of the given
    /// language with the embedded patterns.
    pub fn with_hyphens(mut self, hyphens: Hyphens) -> Self {
        self.options.hyphens = hyphens;
        self
    }
    /// Balanced lines (CSS `text-wrap: balance`) for short texts such as
    /// titles: same line count, similar line lengths (up to
    /// [`iron_engine_core::text::layout::BALANCE_MAX_LINES`] lines).
    pub fn with_balanced_lines(mut self, balance: bool) -> Self {
        self.options.balance = balance;
        self
    }
    /// Italic: the font's italic face, or a synthetic oblique when it has none.
    pub fn with_italic(mut self, italic: bool) -> Self {
        self.options.italic = italic;
        self
    }
    /// OpenType features of the text (CSS `font-feature-settings` and the
    /// `font-variant-*` shorthands), e.g.
    /// `FontFeatures::new().tabular_numbers()` for a counter whose width does
    /// not jitter. Replaces earlier features; part of the shaping cache key.
    pub fn with_font_features(mut self, features: FontFeatures) -> Self {
        self.options.features = features;
        self
    }
    /// Variation axes of the text (CSS `font-variation-settings`): any axis
    /// of a variable font (`GRAD`, `slnt`, `XTRA`, custom tags), clamped to
    /// the font's range; they override the weight, width and optical size the
    /// theme sets. Replaces earlier variations. Give it a signal and animate
    /// the signal (`Tween`, `MotionValue`) to change the weight or the width
    /// over time.
    pub fn with_font_variations(mut self, variations: impl Into<Prop<FontVariations>>) -> Self {
        let (variations, bind) = variations.into().into_parts();
        self.options.variations = variations;
        self.axes_bind = bind.map(|bind| {
            bind.marking(
                self.flags.clone(),
                Dirty::LAYOUT | Dirty::TEXT | Dirty::PAINT,
            )
        });
        self
    }
    /// Decoration lines (underline, overline, line-through) in a style,
    /// thickness and offset (CSS `text-decoration`).
    pub fn with_decoration(mut self, decoration: TextDecoration) -> Self {
        self.options.decoration = (!decoration.is_none()).then_some(decoration);
        self
    }
    /// Adds a text shadow (CSS `text-shadow`); call again for more, the first
    /// one added is drawn on top.
    pub fn with_shadow(mut self, shadow: TextShadow) -> Self {
        let mut all: Vec<TextShadow> = self.options.shadows.as_deref().unwrap_or(&[]).to_vec();
        all.push(shadow);
        self.options.shadows = Some(all.into());
        self
    }
    /// An outline around the letters, drawn under them, so they keep their
    /// weight. With a transparent text color only the line shows.
    pub fn with_stroke(mut self, stroke: TextStroke) -> Self {
        self.options.stroke = (stroke.width > 0.0).then_some(stroke);
        self
    }
    /// Fills the letters with a gradient that crosses the whole text, in all
    /// its lines, instead of one color.
    pub fn with_gradient(mut self, gradient: Gradient) -> Self {
        self.options.gradient = Some(Arc::new(gradient));
        self
    }
    /// Replaces the text shadows (CSS `text-shadow` list, first on top).
    pub fn with_shadows(mut self, shadows: impl IntoIterator<Item = TextShadow>) -> Self {
        let all: Vec<TextShadow> = shadows.into_iter().collect();
        self.options.shadows = (!all.is_empty()).then(|| all.into());
        self
    }
    /// Sets the font size and line height, in dp (builder).
    pub fn with_font_size(mut self, size: u32, line_height: f32) -> Self {
        self.font_size = size.max(1);
        self.role = None;
        self.line_height = if line_height.is_finite() {
            line_height.max(self.font_size as f32)
        } else {
            self.font_size as f32 * 1.5
        };
        self
    }
    /// Material 3 role: size, line height and weight from the
    /// theme's type scale, following the text scale. Replaces a raw size.
    pub fn with_role(mut self, role: TypeRole) -> Self {
        let standard = UiMetrics::default().type_style(role);
        self.font_size = standard.size;
        self.line_height = standard.line_height;
        self.role = Some(role);
        self
    }
    /// Resolved type style: the role's, or the raw size with the theme weight.
    pub fn type_style(&self) -> TypeStyle {
        match self.role {
            Some(role) => self.metrics.type_style(role),
            None => {
                let size = self.metrics.font_size(self.font_size);
                TypeStyle {
                    role: TypeRole::BodyLarge,
                    size,
                    weight: 0,
                    line_height: self.metrics.text_height(self.line_height).max(size as f32),
                    tracking_em: 0.0,
                }
            }
        }
    }
    fn resolved_font_size(&self) -> u32 {
        self.type_style().size
    }
    fn resolved_line_height(&self) -> f32 {
        self.type_style().line_height
    }
    /// Wrapped lines borrow from the cached ranges; only ellipsis allocates.
    fn lines<'a>(&self, text: &'a str, width: f32) -> Vec<std::borrow::Cow<'a, str>> {
        use std::borrow::Cow;
        let style = self.type_style();
        match self.overflow {
            TextOverflow::Wrap => wrap_line_ranges_weighted(text, style.size, style.weight, width)
                .iter()
                .map(|r| Cow::Borrowed(&text[r.clone()]))
                .collect(),
            TextOverflow::Clip => vec![Cow::Borrowed(text.lines().next().unwrap_or_default())],
            TextOverflow::Ellipsis => {
                vec![Cow::Owned(
                    iron_engine_core::text::layout::ellipsize_weighted(
                        text.lines().next().unwrap_or_default(),
                        style.size,
                        style.weight,
                        width,
                    ),
                )]
            }
        }
    }
}
impl Widget for Md3Text {
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        iron_engine_core::scene::GroupEffects::for_role(self.color_role)
    }
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(&self.flags)
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        !self.flags.is_dirty(Dirty::LAYOUT)
    }
    fn tick_idle(&self) -> bool {
        // `tick` is the default no-op: reactive text is applied by `layout`, and
        // every change (store, bind, setter) marks the widget.
        !self.flags.needs_tick()
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Some(bind) = &self.text_bind {
            bind.set_wake(wake.clone());
        }
        if let Some(bind) = &self.axes_bind {
            bind.set_wake(wake.clone());
        }
        let applying = self.applying.clone();
        let inner = wake;
        self.wake_binding.bind(
            &self.content,
            Arc::new(move || {
                if !applying.load(Ordering::Relaxed) {
                    inner();
                }
            }),
        );
    }

    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_hit_testable(&self) -> bool {
        self.select.enabled
    }
    fn is_focusable(&self) -> bool {
        self.select.enabled
    }
    fn handle_event(
        &mut self,
        event: &iron_engine_core::js::events::DomEvent,
        r: LayoutRect,
    ) -> iron_engine_core::core::widget::EventResponse {
        use iron_engine_core::core::widget::EventResponse;
        use iron_engine_core::js::events::DomEventKind;
        if !self.select.enabled {
            return EventResponse::Ignored;
        }
        match &event.kind {
            DomEventKind::Focus => self.select.focused = true,
            DomEventKind::Blur => {
                self.select.focused = false;
                self.select.dragging = false;
            }
            DomEventKind::PointerDown { .. } => {
                if !r.contains_point(event.client_x, event.client_y) {
                    return EventResponse::Ignored;
                }
                let at = self.hit(r, event.client_x, event.client_y);
                self.select.anchor = at;
                self.select.focus = at;
                self.select.dragging = true;
                self.select.focused = true;
            }
            DomEventKind::PointerMove { x, y } if self.select.dragging => {
                self.select.focus = self.hit(r, *x, *y);
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel
                if self.select.dragging =>
            {
                self.select.dragging = false;
            }
            DomEventKind::KeyDown { key_code, ctrl, .. } if self.select.focused => {
                return if self.select_key(*key_code, *ctrl, event.modifiers.shift) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                };
            }
            _ => return EventResponse::Ignored,
        }
        self.flags.mark(Dirty::PAINT);
        EventResponse::Consumed
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        // Nothing it reads changed since the last pass (the store and the
        // binds mark it): keep the node, skip the text clone and the measure diff.
        let key = iron_engine_core::layout::layout_key(&(
            self.font_size,
            self.line_height.to_bits(),
            self.overflow as u8,
            self.intrinsic_width,
            self.role,
            (
                self.options.max_lines,
                self.options.hyphens,
                self.options.balance,
                self.options.font(),
            ),
        ));
        if self.layout_clean() {
            if let Some(node) = LayoutMemo::recall(&self.memo, e, c, &self.style, key) {
                return node;
            }
        }
        let start = e.slot_cursor();
        self.metrics = c.ui_metrics;
        self.rtl = c.is_rtl();
        self.sync_props();
        let text = self.text();
        self.clamp_selection(&text);
        let mut style = self.style.clone();
        if self.intrinsic_width && matches!(style.width, CssValue::Auto) {
            style.width = CssValue::Dp(
                TextLayout::shape_with(
                    &text,
                    self.resolved_font_size(),
                    self.type_style().weight,
                    &self.options.font(),
                )
                .width
                .ceil(),
            );
            style.max_width = CssValue::Percent(100.0);
        }
        if self.overflow != TextOverflow::Wrap {
            style.height = CssValue::Dp(self.resolved_line_height());
            style.min_height = CssValue::Dp(self.resolved_line_height());
            // A single-line text may shrink below its content width so
            // the clip/ellipsis applies inside a row instead of overflowing.
            if matches!(style.min_width, CssValue::Auto) {
                style.min_width = CssValue::Dp(0.0);
                style.flex_shrink = style.flex_shrink.max(1.0);
            }
        }
        let wrap = self.measure_wrap(&text);
        let text = if self.overflow == TextOverflow::Wrap {
            text
        } else {
            text.lines().next().unwrap_or_default().to_owned()
        };
        let node = e
            .create_text_node(
                &style,
                c,
                TextMeasure {
                    wrap,
                    text,
                    size_dp: self.resolved_font_size(),
                    weight: self.type_style().weight,
                    line_height: self.resolved_line_height(),
                    horizontal_padding: 0.0,
                    fixed_height: 0.0,
                },
            )
            .unwrap_or_else(|_| e.fallback_leaf_node());
        self.memo = Some(LayoutMemo::record(e, start, node, c, &self.style, key));
        self.flags.clear(Dirty::LAYOUT);
        node
    }
    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let selection = self.selected_range().filter(|_| self.select.enabled);
        if self.paint_hidden || (selection.is_none() && !self.highlight.is_set()) {
            return;
        }
        let text = self.text();
        let clip_bounds = clip.intersect(r).to_array();
        let extended = self.is_extended(&text);
        // Search matches, under the selection.
        let marks = self.highlight.ranges(&text);
        if !marks.is_empty() {
            if extended {
                self.styled_highlight_boxes(&text, &marks, r, clip_bounds, t, out);
            } else {
                self.push_highlight_boxes(&text, &marks, r, clip_bounds, t, out);
            }
        }
        // Selection highlight (only when selectable and not empty).
        let Some(sel) = selection else {
            return;
        };
        let color = t.scheme().primary.with_alpha(60).to_linear_f32_rgba();
        let boxes = if extended {
            self.styled_range_boxes(&text, r, &sel)
        } else {
            self.range_boxes(&text, r, &sel)
        };
        for bounds in boxes {
            out.push(GpuPrimitiveInstance {
                bounds,
                clip_bounds,
                bg_color: color,
                ..Default::default()
            });
        }
    }
    fn render_text(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.paint_hidden {
            return;
        }
        // The CSS Text path reads the text in place and draws memoized
        // lines (no allocation in a steady frame).
        // The plain path reads the text in place too (it was copied
        // on every repaint).
        self.content.with(|text| {
            if self.is_extended(text) {
                if self.highlight.is_set() {
                    let marks = self.highlight.ranges(text);
                    if !marks.is_empty() {
                        self.render_marked_styled(text, &marks, r, clip, t, out);
                        return;
                    }
                }
                self.render_text_styled(text, r, clip, t, out);
                return;
            }
            self.render_plain_text(text, r, clip, t, out);
        });
    }
    fn tick(&mut self, _: f32) -> bool {
        let applied = self.sync_props();
        self.dirty.replace(false) || applied
    }
    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        if self.a11y_hidden && !self.select.enabled {
            return None;
        }
        let node = match self.heading_level {
            Some(level) => {
                AccessibleNode::new(self.id, AccessibilityRole::Heading, r).with_level(level)
            }
            None => AccessibleNode::new(self.id, AccessibilityRole::StaticText, r),
        };
        Some(node.with_label(self.text()))
    }
}

impl Md3Text {
    /// The plain path of `render_text` (no CSS Text options).
    fn render_plain_text(
        &self,
        text: &str,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let style = self.type_style();
        let marks = self.highlight.ranges(text);
        if !marks.is_empty() {
            self.render_marked_text(text, &marks, r, clip, t, out);
            return;
        }
        for (i, line) in self.lines(text, r.width).into_iter().enumerate() {
            // Hanging spaces of a wrapped line do not shift centered/end alignment.
            let width = TextLayout::shape_weighted(line.trim_end(), style.size, style.weight).width;
            let offset = self.align_offset(r.width, width);
            out.push(TextDrawCommand::styled(
                line,
                r.x + offset.max(0.0),
                r.y + i as f32 * self.resolved_line_height()
                    + self.resolved_line_height() * 0.5
                    + baseline_offset(self.resolved_font_size()),
                &style,
                self.color
                    .or_else(|| self.color_role.map(|role| role.color(t.scheme())))
                    .unwrap_or(t.scheme().on_surface)
                    .to_linear_f32_rgba(),
                clip.intersect(r).to_array(),
            ));
        }
    }
}

#[cfg(test)]
mod highlight_tests {
    use super::*;

    /// An ellipsized text marks the search matches of its visible
    /// part, a match cut by the ellipsis up to the ellipsis.
    #[test]
    fn ellipsis_marks_the_visible_part_of_a_cut_match() {
        // Text measures need a font: unit tests have no system fonts, and
        // whether another test on this thread loaded one depends on the
        // scheduler, so load Roboto here and always check the cut case.
        let roboto: &[u8] = include_bytes!("../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        assert!(TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0).is_ok());
        let query = Signal::new("NET".to_string());
        let text = Md3Text::new("Connect to networks")
            .with_overflow(TextOverflow::Ellipsis)
            .with_search_highlight(query);
        let style = text.type_style();
        let shape = |s: &str| TextLayout::shape_weighted(s, style.size, style.weight).width;
        let theme = ThemeManager::default();
        let marked = theme.scheme().on_tertiary_container.to_linear_f32_rgba();
        let draw = |width: f32| {
            let rect = LayoutRect::new(0.0, 0.0, width, 24.0);
            let (mut runs, mut boxes) = (Vec::new(), Vec::new());
            text.render_text(rect, rect, &theme, &mut runs);
            text.render(rect, rect, &theme, &mut boxes);
            let drawn: Vec<(String, bool)> = runs
                .iter()
                .map(|c| (c.text.to_string(), c.color == marked))
                .collect();
            (drawn, boxes.len())
        };
        let run = |s: &str, m: bool| (s.to_string(), m);
        // Wide enough for the whole text: the whole match.
        assert_eq!(
            draw(10_000.0).0,
            vec![
                run("Connect to ", false),
                run("net", true),
                run("works", false)
            ]
        );
        // Cut the text inside the match.
        assert!(shape("Connect to networks") > 0.0, "Roboto measures text");
        let (drawn, boxes) = draw(shape("Connect to ne…") + 0.5);
        assert_eq!(
            drawn,
            vec![run("Connect to ", false), run("ne", true), run("…", false)]
        );
        assert_eq!(boxes, 1, "one box behind \"ne\"");
    }
}

#[cfg(test)]
mod css_text_tests {
    use super::*;
    use iron_engine_core::core::widget::TextEffects;

    fn roboto() {
        let roboto: &[u8] = include_bytes!("../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        assert!(TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0).is_ok());
    }

    fn draw(text: &Md3Text, width: f32) -> Vec<TextDrawCommand> {
        let rect = LayoutRect::new(0.0, 0.0, width, 400.0);
        let parent = LayoutRect::new(-1000.0, -1000.0, 4000.0, 4000.0);
        let mut out = Vec::new();
        text.render_text(rect, parent, &ThemeManager::default(), &mut out);
        out
    }

    fn width_of(text: &Md3Text, c: &TextDrawCommand) -> f32 {
        let style = text.type_style();
        let shaped = TextLayout::shape_with(&c.text, style.size, style.weight, &c.effects.font());
        let separators = c.text.chars().filter(|ch| *ch == ' ').count();
        shaped.width + c.effects.word_spacing * separators as f32
    }

    const LONG: &str = "The quick brown fox jumps over the lazy dog and keeps running far away";

    #[test]
    fn plain_text_keeps_the_plain_commands() {
        roboto();
        let commands = draw(&Md3Text::new(LONG), 200.0);
        assert!(commands.len() > 1);
        assert!(commands.iter().all(|c| c.effects == TextEffects::NONE));
    }

    #[test]
    fn justify_fills_every_line_but_the_last() {
        roboto();
        let text = Md3Text::new(LONG).with_align(TextAlign::Justify);
        let commands = draw(&text, 200.0);
        assert!(commands.len() >= 3);
        let (last, full) = commands
            .split_last()
            .map_or((None, &[][..]), |(l, f)| (Some(l), f));
        for c in full {
            assert!(c.effects.word_spacing > 0.0, "{c:?}");
            assert!((width_of(&text, c) + c.x - 200.0).abs() < 0.05, "{c:?}");
        }
        assert!(last.is_some_and(|c| c.effects.word_spacing == 0.0 && c.x == 0.0));
        // Right-to-left: the last line goes to the start, the right edge.
        let hebrew = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} ".repeat(6);
        let rtl = Md3Text::new(hebrew.trim_end()).with_align(TextAlign::Justify);
        let commands = draw(&rtl, 150.0);
        let last = commands.last();
        assert!(commands.len() >= 2);
        assert!(last.is_some_and(
            |c| c.effects.word_spacing == 0.0 && (c.x + width_of(&rtl, c) - 150.0).abs() < 0.05
        ));
    }

    #[test]
    fn max_lines_clamps_with_an_ellipsis_and_keeps_the_label() {
        roboto();
        let text = Md3Text::new(LONG).with_max_lines(2);
        let commands = draw(&text, 200.0);
        assert_eq!(commands.len(), 2);
        assert!(commands
            .last()
            .is_some_and(|c| c.text.ends_with('\u{2026}')));
        assert!(commands.iter().all(|c| width_of(&text, c) <= 200.01));
        let label = text
            .accessibility_node(LayoutRect::new(0.0, 0.0, 200.0, 48.0))
            .and_then(|n| n.label);
        assert_eq!(label.as_deref(), Some(LONG));
        assert_eq!(text.measure_wrap(LONG).max_lines, Some(2));
        // RTL: the ellipsis comes after the logical end, on the left.
        let hebrew = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd} ".repeat(8);
        let rtl = Md3Text::new(hebrew.trim_end()).with_max_lines(1);
        let commands = draw(&rtl, 120.0);
        let Some(line) = commands.first() else {
            return;
        };
        assert!(line.text.ends_with('\u{2026}'));
        let style = rtl.type_style();
        let shaped = TextLayout::shape_face(&line.text, style.size, style.weight, false);
        let ellipsis = line.text.len() - '\u{2026}'.len_utf8();
        assert!(
            shaped
                .glyphs
                .first()
                .is_some_and(|g| g.cluster as usize == ellipsis),
            "leftmost glyph is the ellipsis"
        );
    }

    #[test]
    fn automatic_hyphens_and_soft_hyphens_draw_a_hyphen() {
        roboto();
        let pt = "Configurações de hifenização automática";
        let text = Md3Text::new(pt).with_hyphens(Hyphens::Auto(HyphenationLanguage::Portuguese));
        let style = text.type_style();
        let width = TextLayout::shape_weighted("de hifeni-", style.size, style.weight).width + 0.5;
        let commands = draw(&text, width);
        assert!(
            commands.iter().any(|c| c.text.ends_with('-')),
            "{commands:?}"
        );
        assert!(commands.iter().all(|c| width_of(&text, c) <= width + 0.01));
        let plain = draw(&Md3Text::new(pt), width);
        assert!(plain.iter().all(|c| !c.text.ends_with('-')));
        // A soft hyphen breaks with a hyphen and is invisible elsewhere.
        let soft = Md3Text::new("extra\u{ad}ordinário");
        let commands = draw(&soft, 10_000.0);
        assert_eq!(
            commands.first().map(|c| c.text.to_string()),
            Some("extraordinário".into())
        );
    }

    #[test]
    fn balanced_titles_even_out_their_lines() {
        roboto();
        let title = "Balanced titles read better on two lines";
        let greedy = Md3Text::new(title);
        let balanced = Md3Text::new(title).with_balanced_lines(true);
        let style = greedy.type_style();
        let width =
            TextLayout::shape_weighted("Balanced titles read better on", style.size, style.weight)
                .width
                + 1.0;
        let (g, b) = (draw(&greedy, width), draw(&balanced, width));
        assert_eq!((g.len(), b.len()), (2, 2));
        let spread = |t: &Md3Text, c: &[TextDrawCommand]| {
            let w: Vec<f32> = c.iter().map(|c| width_of(t, c)).collect();
            w.iter().copied().fold(0.0, f32::max) - w.iter().copied().fold(f32::MAX, f32::min)
        };
        assert!(spread(&balanced, &b) < spread(&greedy, &g) * 0.5);
    }

    #[test]
    fn effects_travel_in_the_commands_and_frames_reuse_the_lines() {
        roboto();
        let decoration =
            TextDecoration::new(DecorationLines::UNDERLINE | DecorationLines::OVERLINE)
                .with_style(DecorationStyle::Wavy)
                .with_thickness(2.0)
                .with_underline_offset(3.0);
        let shadow = TextShadow::new(1.0, 2.0, 3.0, [0.0, 0.0, 0.0, 0.4]);
        let text = Md3Text::new(LONG)
            .with_italic(true)
            .with_decoration(decoration)
            .with_shadow(shadow)
            .with_shadow(TextShadow::new(0.0, 0.0, 8.0, [1.0, 0.0, 0.0, 0.3]));
        let first = draw(&text, 200.0);
        assert!(first.iter().all(|c| c.effects.italic
            && c.effects.decoration == Some(decoration)
            && c.effects.shadows.as_ref().is_some_and(|s| s.len() == 2)));
        // The ink may leave the box: the clip grows by the shadow reach.
        assert!(first.iter().all(|c| c.clip_bounds[0] < 0.0));
        TextLayout::reset_cache_stats();
        let second = draw(&text, 200.0);
        assert_eq!(first, second);
        let stats = TextLayout::cache_stats();
        assert_eq!((stats.wrap_misses, stats.misses), (0, 0), "{stats:?}");
        for (a, b) in first.iter().zip(&second) {
            assert!(
                std::sync::Arc::ptr_eq(a.text.as_arc(), b.text.as_arc()),
                "same line text"
            );
        }
    }

    #[test]
    fn font_features_and_variations_reach_the_commands_and_the_wrap() {
        let geist: &[u8] = include_bytes!("../../md3-fonts/assets/geist/Geist-Variable.ttf");
        assert!(TextLayout::set_primary_font(std::sync::Arc::from(geist), 0).is_ok());
        let features = FontFeatures::new().tabular_numbers().slashed_zero();
        let variations = FontVariations::new().weight(700.0);
        let text = Md3Text::new("11 11 11")
            .with_font_size(16, 24.0)
            .with_font_features(features)
            .with_font_variations(variations);
        let commands = draw(&text, 1000.0);
        assert_eq!(commands.len(), 1);
        assert!(commands
            .iter()
            .all(|c| c.effects.features == features && c.effects.variations == variations));
        // The lines are measured with the features: tabular ones wrap where
        // the proportional figures still fit.
        let plain = Md3Text::new("11 11 11").with_font_size(16, 24.0);
        let tab = Md3Text::new("11 11 11")
            .with_font_size(16, 24.0)
            .with_font_features(FontFeatures::new().tabular_numbers());
        let narrow = TextLayout::shape("11 11 11", 16).width + 0.5;
        assert_eq!(draw(&plain, narrow).len(), 1);
        assert_eq!(draw(&tab, narrow).len(), 2);
    }
}

#[cfg(test)]
mod direction_tests {
    use super::*;
    use iron_engine_core::core::theme::TextDirection;
    use iron_engine_core::layout::LayoutEngine;

    fn laid_out(mut text: Md3Text, direction: TextDirection) -> Md3Text {
        let roboto: &[u8] = include_bytes!("../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        let _ = TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0);
        let mut engine = LayoutEngine::new();
        let ctx = CssContext::new(200.0, 400.0).with_direction(direction);
        let node = text.layout(&mut engine, &ctx);
        let _ = engine.compute_layout(node, 200.0, 400.0);
        text
    }

    fn first_x(text: &Md3Text) -> (f32, f32) {
        let mut out = Vec::new();
        let rect = LayoutRect::new(0.0, 0.0, 200.0, 400.0);
        text.render_text(rect, rect, &ThemeManager::default(), &mut out);
        let command = out.first().map_or((0.0, 0.0), |c| {
            let style = text.type_style();
            let shaped =
                TextLayout::shape_with(&c.text, style.size, style.weight, &c.effects.font());
            (c.x, shaped.width)
        });
        command
    }

    /// `Start` is the left edge in LTR and the right edge in
    /// RTL (and `End` the opposite), as in CSS; `Center` does not move.
    #[test]
    fn start_and_end_follow_the_text_direction() {
        let (x, _) = first_x(&laid_out(Md3Text::new("abc"), TextDirection::Ltr));
        assert_eq!(x, 0.0, "LTR: start at the left");
        let (x, width) = first_x(&laid_out(Md3Text::new("abc"), TextDirection::Rtl));
        assert!(
            (x + width - 200.0).abs() < 0.5,
            "RTL: start at the right: x {x}, width {width}"
        );
        let end = laid_out(
            Md3Text::new("abc").with_align(TextAlign::End),
            TextDirection::Rtl,
        );
        let (x, _) = first_x(&end);
        assert_eq!(x, 0.0, "RTL: end at the left");
    }
}
