//! Text that animates piece by piece.
//!
//! [`TextSplitter`] cuts a text into letters, words or lines, each drawn where
//! the unsplit text has it, so splitting moves nothing. A piece is a grapheme
//! at minimum, and never separates what shaping joins: ligatures and cursive
//! scripts stay together. [`TextScramble`] and [`Typewriter`] are built on it.
//!
//! The pieces are for display. Assistive technology reads the whole text as a
//! single node. Editable text is never split.

use crate::animate::{Md3Animated, MotionProps};
use crate::prelude::*;
use crate::text::{Md3Text, TextAlign};
use crate::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::prop::{HostWake, Watch};
use iron_engine_core::core::widget::{FlexContainer, TextDrawCommand};
use iron_engine_core::css::flexbox::{FlexDivStyle, LayoutPosition};
use iron_engine_core::css::values::CssValue;
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::{LayoutEngine, NodeId};
use iron_engine_core::text::layout::{wrap_line_ranges_weighted, TextLayout};
use md3_design::motion::math::SeededRandom;
use md3_design::motion::{Ease, ReducedMotion, Tween};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

/// Room around each piece, in em, so overhanging glyphs are not clipped.
const PIECE_MARGIN_EM: f32 = 0.5;
/// How many times, over a whole scramble, the random letters change.
const SCRAMBLE_STEPS: f32 = 64.0;
const DEFAULT_SCRAMBLE_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!<>-_/";
/// A reverted effect lands below any real progress.
const REVERTED: f32 = -1.0;
/// Typing speed when none is given, in pieces per second.
const DEFAULT_TYPING_SPEED: f32 = 30.0;

/// What one piece of a [`TextSplitter`] holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitBy {
    /// One piece per letter (grapheme), or per group that shaping joins.
    #[default]
    Letters,
    /// One piece per word; each CJK character counts as a word.
    Words,
    /// One piece per drawn line.
    Lines,
}

/// One piece of a split text, in the coordinates of the text's own box.
#[derive(Debug, Clone, PartialEq)]
pub struct TextPiece {
    /// The text of the piece.
    pub text: String,
    /// Where it is in the whole text, in bytes.
    pub range: Range<usize>,
    /// Index of the line it is drawn on.
    pub line: usize,
    /// Left edge, in dp.
    pub x: f32,
    /// Baseline, in dp.
    pub baseline: f32,
    /// Width, in dp.
    pub width: f32,
    /// Whether it reads right to left.
    pub rtl: bool,
}

fn is_cjk(ch: char) -> bool {
    matches!(ch,
        '\u{3040}'..='\u{30ff}' // kana
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' // hangul
        | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{2ffff}')
}

/// The glyphs of a shaped line indexed by cluster, so the glyphs
/// of a byte range are one slice found by binary search (the split was
/// O(glyphs x atoms): every atom filtered every glyph of its line).
pub(crate) struct LineGlyphs<'a> {
    layout: &'a TextLayout,
    /// Glyph indices (visual order) sorted by cluster, then index.
    by_cluster: Vec<usize>,
    /// Pen position before each glyph, in visual order.
    pen: Vec<f32>,
}

impl<'a> LineGlyphs<'a> {
    pub(crate) fn new(layout: &'a TextLayout) -> Self {
        let cluster = |i: &usize| layout.glyphs.get(*i).map_or(0, |g| g.cluster as usize);
        let mut by_cluster: Vec<usize> = (0..layout.glyphs.len()).collect();
        by_cluster.sort_by_key(|i| (cluster(i), *i));
        let mut pen = Vec::with_capacity(layout.glyphs.len());
        let mut x = 0.0;
        for glyph in &layout.glyphs {
            pen.push(x);
            x += glyph.advance;
        }
        Self {
            layout,
            by_cluster,
            pen,
        }
    }

    fn cluster(&self, i: usize) -> usize {
        self.layout.glyphs.get(i).map_or(0, |g| g.cluster as usize)
    }

    /// Indices of the glyphs whose cluster lies in `range`, sorted by cluster.
    fn of(&self, range: &Range<usize>) -> &[usize] {
        let lo = self
            .by_cluster
            .partition_point(|i| self.cluster(*i) < range.start);
        let hi = self
            .by_cluster
            .partition_point(|i| self.cluster(*i) < range.end);
        self.by_cluster.get(lo..hi.max(lo)).unwrap_or(&[])
    }

    /// Glyph ids of `range` in visual order (`glyph_keys`).
    fn keys(&self, range: &Range<usize>) -> Vec<u16> {
        let mut visual = self.of(range).to_vec();
        visual.sort_unstable();
        visual
            .iter()
            .filter_map(|i| self.layout.glyphs.get(*i))
            .map(|g| g.glyph_id)
            .collect()
    }

    /// Direction of the first glyph of `range` in visual order (`direction_of`).
    fn direction(&self, range: &Range<usize>) -> Option<bool> {
        let first = self.of(range).iter().min()?;
        self.layout.glyphs.get(*first).map(|g| g.rtl)
    }

    /// Left edge (the pen before its first glyph in visual order) and
    /// advance of `range`.
    pub(crate) fn extent(&self, range: &Range<usize>) -> (Option<f32>, f32) {
        // Visual order, as the pen moves: the same sum as before, bit for bit.
        let mut glyphs = self.of(range).to_vec();
        glyphs.sort_unstable();
        let left = glyphs.first().and_then(|i| self.pen.get(*i)).copied();
        let advance = glyphs
            .iter()
            .filter_map(|i| self.layout.glyphs.get(*i))
            .fold(0.0, |sum, g| sum + g.advance);
        (left, advance)
    }
}

/// Byte ranges of the atoms of `line`, before shaping has its say.
fn atoms_of(line: &str, glyphs: &LineGlyphs, by: SplitBy) -> Vec<Range<usize>> {
    let layout = glyphs.layout;
    let trimmed_end = line.trim_end().len();
    match by {
        SplitBy::Lines => {
            let start = line.len() - line.trim_start().len();
            if start < trimmed_end {
                std::iter::once(start..trimmed_end).collect()
            } else {
                Vec::new()
            }
        }
        SplitBy::Letters => layout
            .grapheme_boundaries()
            .windows(2)
            .filter_map(|pair| match pair {
                [a, b] if line.get(*a..*b).is_some_and(|g| !g.trim().is_empty()) => Some(*a..*b),
                _ => None,
            })
            .collect(),
        SplitBy::Words => {
            let mut atoms: Vec<Range<usize>> = Vec::new();
            let mut open: Option<usize> = None;
            for (at, ch) in line.char_indices() {
                if ch.is_whitespace() {
                    if let Some(start) = open.take() {
                        atoms.push(start..at);
                    }
                } else if is_cjk(ch) {
                    if let Some(start) = open.take() {
                        atoms.push(start..at);
                    }
                    atoms.push(at..at + ch.len_utf8());
                } else if open.is_none() {
                    // Punctuation after a CJK character stays with it.
                    match atoms.last_mut() {
                        Some(last)
                            if last.end == at
                                && !ch.is_alphanumeric()
                                && line[last.clone()].chars().all(is_cjk) =>
                        {
                            last.end = at + ch.len_utf8();
                        }
                        _ => open = Some(at),
                    }
                }
            }
            if let Some(start) = open {
                atoms.push(start..line.len());
            }
            split_directions(atoms, glyphs)
        }
    }
}

/// Cuts each atom where the text changes direction.
fn split_directions(atoms: Vec<Range<usize>>, glyphs: &LineGlyphs) -> Vec<Range<usize>> {
    let boundaries = glyphs.layout.grapheme_boundaries();
    let mut out = Vec::with_capacity(atoms.len());
    for atom in atoms {
        let mut start = atom.start;
        let mut direction = None;
        // Only the graphemes inside the atom (a contiguous run of
        // the sorted boundaries), not every boundary of the line per atom.
        let first = boundaries.partition_point(|b| *b < atom.start);
        let pairs = boundaries.get(first..).unwrap_or(&[]).windows(2);
        for pair in pairs {
            let [a, b] = pair else { continue };
            if *b > atom.end {
                break;
            }
            let here = glyphs.direction(&(*a..*b));
            if let (Some(before), Some(now)) = (direction, here) {
                if before != now {
                    out.push(start..*a);
                    start = *a;
                }
            }
            direction = here.or(direction);
        }
        out.push(start..atom.end);
    }
    out
}

/// Joins atoms until each, shaped on its own, gives the glyphs it has in the
/// line. That is the test of whether a cut is safe: it is the font that says
/// which letters join, so every script and every ligature follows it.
fn merge_joined(
    line: &str,
    glyphs: &LineGlyphs,
    atoms: Vec<Range<usize>>,
    style: &TypeStyle,
) -> Vec<Range<usize>> {
    let same_alone = |range: &Range<usize>| {
        let alone = TextLayout::shape_weighted(
            line.get(range.clone()).unwrap_or_default(),
            style.size,
            style.weight,
        );
        let everything = 0..line.len();
        let alone_keys = alone
            .glyphs
            .iter()
            .filter(|g| everything.contains(&(g.cluster as usize)))
            .map(|g| g.glyph_id);
        // The line's glyphs of the range by binary search.
        alone_keys.eq(glyphs.keys(range))
    };
    let mut out = Vec::with_capacity(atoms.len());
    let mut pending = atoms.into_iter().peekable();
    while let Some(mut piece) = pending.next() {
        while !same_alone(&piece) {
            // Only touching atoms in the same direction can have been joined.
            let joins = pending.peek().is_some_and(|next| {
                // An atom with no glyph is the rest of a ligature that started before it.
                next.start == piece.end
                    && glyphs
                        .direction(next)
                        .is_none_or(|d| Some(d) == glyphs.direction(&piece))
            });
            if !joins {
                break;
            }
            if let Some(next) = pending.next() {
                piece.end = next.end;
            }
        }
        out.push(piece);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
struct SplitKey {
    width: f32,
    rtl: bool,
    style: TypeStyle,
}

struct Inner {
    text: String,
    by: SplitBy,
    role: Cell<Option<TypeRole>>,
    fixed_size: Cell<Option<(u32, f32)>>,
    align: Cell<TextAlign>,
    color: Cell<Option<md3_design::color::Argb>>,
    metrics: Cell<UiMetrics>,
    pieces: RefCell<Vec<TextPiece>>,
    key: RefCell<Option<SplitKey>>,
    props: RefCell<Vec<MotionProps>>,
    /// Text shown instead of the piece's own, while scrambling.
    overrides: RefCell<HashMap<usize, String>>,
    revealed: Cell<usize>,
    /// What the layout's pixel rounding took from each box, given back at
    /// paint so a piece lands exactly where the whole text has it.
    drift: RefCell<Vec<[f32; 2]>>,
    /// The room left around each piece, in dp.
    margin: Cell<f32>,
    /// Bumped on every change a piece has to repaint for.
    generation: Signal<u32>,
    /// The marks of each mounted piece, by index, so a reveal step
    /// marks only the pieces it shows or hides (a bump of `generation`
    /// repainted every piece: typing N pieces was O(N²)).
    piece_marks: RefCell<Vec<DirtyFlags>>,
    /// Wakes the host after such a mark.
    wake: RefCell<Option<HostWake>>,
    reduced: Cell<bool>,
    policy: Cell<ReducedMotion>,
}

impl Inner {
    fn style(&self) -> TypeStyle {
        let metrics = self.metrics.get();
        let mut style = metrics.type_style(self.role.get().unwrap_or(TypeRole::BodyLarge));
        if let Some((size, line_height)) = self.fixed_size.get() {
            style.size = size;
            style.line_height = line_height;
        }
        style
    }

    fn touch(&self) {
        self.generation.update(|n| *n = n.wrapping_add(1));
    }

    fn set_revealed(&self, revealed: usize) {
        let before = self.revealed.replace(revealed);
        if before == revealed {
            return;
        }
        // Only the pieces between the two counts change.
        let marks = self.piece_marks.borrow();
        let (from, to) = (before.min(revealed), before.max(revealed).min(marks.len()));
        for flags in marks.get(from..to).unwrap_or(&[]) {
            flags.mark(Dirty::TEXT | Dirty::PAINT | Dirty::TICK);
        }
        drop(marks);
        if let Some(wake) = self.wake.borrow().as_ref() {
            wake();
        }
    }

    /// Splits for `width`; true when the pieces changed.
    fn split(&self, width: f32, rtl: bool) -> bool {
        let style = self.style();
        let key = SplitKey { width, rtl, style };
        if self.key.borrow().as_ref() == Some(&key) {
            return false;
        }
        let pieces = self.compute(width, rtl, &key.style);
        *self.key.borrow_mut() = Some(key);
        let changed = *self.pieces.borrow() != pieces;
        let mut props = self.props.borrow_mut();
        while props.len() < pieces.len() {
            props.push(MotionProps::new());
        }
        props.truncate(pieces.len());
        *self.pieces.borrow_mut() = pieces;
        changed
    }

    fn compute(&self, width: f32, rtl: bool, style: &TypeStyle) -> Vec<TextPiece> {
        let mut out = Vec::new();
        let lines = wrap_line_ranges_weighted(&self.text, style.size, style.weight, width);
        for (index, range) in lines.iter().enumerate() {
            let Some(line) = self.text.get(range.clone()) else {
                continue;
            };
            let layout = TextLayout::shape_weighted(line, style.size, style.weight);
            let line_width =
                TextLayout::shape_weighted(line.trim_end(), style.size, style.weight).width;
            let offset = if width.is_finite() {
                align_offset(self.align.get(), rtl, width, line_width).max(0.0)
            } else {
                0.0
            };
            let baseline = index as f32 * style.line_height
                + style.line_height * 0.5
                + baseline_offset(style.size);
            // The glyphs of each atom by binary search, one index
            // per line (each atom walked every glyph of its line).
            let glyphs = LineGlyphs::new(&layout);
            let atoms = merge_joined(line, &glyphs, atoms_of(line, &glyphs, self.by), style);
            for atom in atoms {
                let (left, advance) = glyphs.extent(&atom);
                let Some(text) = line.get(atom.clone()) else {
                    continue;
                };
                out.push(TextPiece {
                    text: text.to_owned(),
                    range: range.start + atom.start..range.start + atom.end,
                    line: index,
                    x: offset + left.unwrap_or(0.0),
                    baseline,
                    width: advance,
                    rtl: glyphs.direction(&atom).unwrap_or(false),
                });
            }
        }
        out
    }
}

fn align_offset(align: TextAlign, rtl: bool, width: f32, line_width: f32) -> f32 {
    let at_end = match align {
        TextAlign::Start | TextAlign::Justify => rtl,
        TextAlign::End => !rtl,
        TextAlign::Center => return (width - line_width) * 0.5,
    };
    if at_end {
        width - line_width
    } else {
        0.0
    }
}

/// Splits a text into pieces that animate on their own. Clones share the split.
///
/// ```ignore
/// let split = TextSplitter::new("Hello there", SplitBy::Words);
/// let view = split.view();
/// for (i, piece) in split.piece_props().iter().enumerate() {
///     scope.add(piece.y.from(24.0).with_duration(0.4).with_delay(i as f32 * 0.05));
/// }
/// ```
#[derive(Clone)]
pub struct TextSplitter(Rc<Inner>);

impl std::fmt::Debug for TextSplitter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextSplitter")
            .field("text", &self.0.text)
            .field("by", &self.0.by)
            .finish_non_exhaustive()
    }
}

impl TextSplitter {
    /// Splits `text` by the given unit.
    pub fn new(text: impl Into<String>, by: SplitBy) -> Self {
        Self(Rc::new(Inner {
            text: text.into(),
            by,
            role: Cell::new(None),
            fixed_size: Cell::new(None),
            align: Cell::new(TextAlign::Start),
            color: Cell::new(None),
            metrics: Cell::new(UiMetrics::default()),
            pieces: RefCell::new(Vec::new()),
            key: RefCell::new(None),
            props: RefCell::new(Vec::new()),
            overrides: RefCell::new(HashMap::new()),
            revealed: Cell::new(usize::MAX),
            drift: RefCell::new(Vec::new()),
            margin: Cell::new(0.0),
            generation: Signal::new(0),
            piece_marks: RefCell::new(Vec::new()),
            wake: RefCell::new(None),
            reduced: Cell::new(false),
            policy: Cell::new(ReducedMotion::default()),
        }))
    }

    /// Uses a Material type role (default: body large).
    #[must_use]
    pub fn with_role(self, role: TypeRole) -> Self {
        self.0.role.set(Some(role));
        self
    }

    /// Uses a raw size and line height, in dp.
    #[must_use]
    pub fn with_font_size(self, size: u32, line_height: f32) -> Self {
        self.0.fixed_size.set(Some((size, line_height)));
        self
    }

    /// Aligns the lines as [`Md3Text::with_align`] does. `Justify` aligns to the start.
    #[must_use]
    pub fn with_align(self, align: TextAlign) -> Self {
        self.0.align.set(align);
        self
    }

    /// Sets the color of the text (default: the theme's on-surface).
    #[must_use]
    pub fn with_color(self, color: md3_design::color::Argb) -> Self {
        self.0.color.set(Some(color));
        self
    }

    /// The whole text.
    pub fn text(&self) -> String {
        self.0.text.clone()
    }

    /// The pieces, in reading order. Before the first layout, the text counts
    /// as a single unbroken line: letters and words are already the right
    /// pieces, while lines are known after the layout.
    pub fn pieces(&self) -> Vec<TextPiece> {
        self.ensure_split();
        self.0.pieces.borrow().clone()
    }

    /// The animatable properties of each piece, in reading order.
    pub fn piece_props(&self) -> Vec<MotionProps> {
        self.ensure_split();
        self.0.props.borrow().clone()
    }

    fn ensure_split(&self) {
        if self.0.key.borrow().is_none() {
            self.0.split(f32::INFINITY, false);
        }
    }

    /// How many pieces the text has.
    pub fn len(&self) -> usize {
        self.ensure_split();
        self.0.pieces.borrow().len()
    }

    /// Whether the text has no visible piece.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many pieces are showing, in reading order.
    pub fn revealed(&self) -> usize {
        self.0.revealed.get().min(self.len())
    }

    /// Shows only the first `count` pieces.
    pub fn set_revealed(&self, count: usize) {
        self.0.set_revealed(count);
    }

    /// The text shown in piece `index` right now.
    pub fn shown(&self, index: usize) -> String {
        self.ensure_split();
        if let Some(text) = self.0.overrides.borrow().get(&index) {
            return text.clone();
        }
        self.0
            .pieces
            .borrow()
            .get(index)
            .map(|p| p.text.clone())
            .unwrap_or_default()
    }

    /// Where piece `index` is painted, in the coordinates of the page.
    pub fn painted_origin(&self, index: usize) -> Option<[f32; 2]> {
        let inner = &self.0;
        let rect = inner.props.borrow().get(index)?.measured();
        let drift = inner
            .drift
            .borrow()
            .get(index)
            .copied()
            .unwrap_or([0.0, 0.0]);
        let margin = inner.margin.get();
        Some([rect.x + margin + drift[0], rect.y + margin + drift[1]])
    }

    /// Tells the effects whether the user asked for reduced motion. The widget
    /// from [`view`](Self::view) does this by itself.
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.0.reduced.set(reduced);
    }

    /// What effects do under reduced motion (default: a short fade).
    pub fn set_reduced_motion_policy(&self, policy: ReducedMotion) {
        self.0.policy.set(policy);
    }

    /// The widget that shows the pieces.
    pub fn view(&self) -> Md3SplitText {
        Md3SplitText::new(self.clone())
    }
}

/// Paints a single piece. It is the content of one [`Md3Animated`].
#[derive(Debug)]
struct SplitPiece {
    id: WidgetId,
    style: FlexDivStyle,
    splitter: TextSplitter,
    index: usize,
    margin: f32,
    retained: Retained,
    watch: Watch,
}

impl SplitPiece {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(splitter: TextSplitter, index: usize, margin: f32, style: FlexDivStyle) -> Self {
        let retained = Retained::new();
        let generation = splitter.0.generation;
        let flags: DirtyFlags = retained.handle();
        {
            // A reveal step marks this piece through its index.
            let mut marks = splitter.0.piece_marks.borrow_mut();
            if marks.len() <= index {
                marks.resize_with(index + 1, DirtyFlags::new);
            }
            if let Some(slot) = marks.get_mut(index) {
                *slot = flags.clone();
            }
        }
        let watch = Watch::new(move || {
            let _ = generation.try_get();
            flags.mark(Dirty::TEXT | Dirty::PAINT | Dirty::TICK);
        });
        Self {
            id: WidgetId::next(),
            style,
            splitter,
            index,
            margin,
            retained,
            watch,
        }
    }
}

impl Widget for SplitPiece {
    iron_engine_core::retained_leaf!(retained);
    fn id(&self) -> WidgetId {
        self.id
    }
    fn set_wakeup_notifier(&mut self, wake: HostWake) {
        self.watch.set_wake(wake);
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let start = engine.slot_cursor();
        if let Some(node) = self.retained.recall(engine, ctx, &self.style, 0) {
            return node;
        }
        let node = engine
            .create_flex_node(&self.style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained
            .record(engine, start, node, ctx, &self.style, 0);
        node
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let inner = &self.splitter.0;
        if self.index >= inner.revealed.get() {
            return;
        }
        let pieces = inner.pieces.borrow();
        let Some(piece) = pieces.get(self.index) else {
            return;
        };
        let style = inner.style();
        let overrides = inner.overrides.borrow();
        let replaced = overrides.get(&self.index);
        let text = replaced.map_or(piece.text.as_str(), String::as_str);
        let drift = inner
            .drift
            .borrow()
            .get(self.index)
            .copied()
            .unwrap_or([0.0, 0.0]);
        let mut x = rect.x + self.margin + drift[0];
        if replaced.is_some() {
            // A stand-in sits in the middle of the place the real letter keeps.
            let shown = TextLayout::shape_weighted(text, style.size, style.weight).width;
            x += (piece.width - shown) * 0.5;
        }
        let color = inner
            .color
            .get()
            .unwrap_or(theme.scheme().on_surface)
            .to_linear_f32_rgba();
        let baseline =
            rect.y + self.margin + drift[1] + style.line_height * 0.5 + baseline_offset(style.size);
        out.push(TextDrawCommand::styled(
            text.to_owned(),
            x,
            baseline,
            &style,
            color,
            clip.intersect(rect).to_array(),
        ));
    }
    fn tick(&mut self, _: f32) -> bool {
        self.watch.take();
        self.retained.flags().settle_tick();
        false
    }
}

/// A text split into pieces (see [`TextSplitter`]).
///
/// An unpainted [`Md3Text`] underneath gives the box its size and gives the
/// screen reader the whole text, once. The pieces are placed over it.
pub struct Md3SplitText {
    splitter: TextSplitter,
    container: FlexContainer,
    sizer: WidgetId,
    rtl: bool,
    wake: Option<HostWake>,
    reduced: bool,
    /// Whether the pieces were built once. Counting the children cannot tell:
    /// a text with no visible piece builds none.
    built: bool,
    retained: Retained,
}

impl std::fmt::Debug for Md3SplitText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SplitText")
            .field("splitter", &self.splitter)
            .finish_non_exhaustive()
    }
}

impl Md3SplitText {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(splitter: TextSplitter) -> Self {
        let mut text = Md3Text::new(splitter.text()).with_paint_hidden();
        if let Some((size, line_height)) = splitter.0.fixed_size.get() {
            text = text.with_font_size(size, line_height);
        }
        if let Some(role) = splitter.0.role.get() {
            text = text.with_role(role);
        }
        text = text.with_align(splitter.0.align.get());
        let sizer = text.id();
        let mut container = FlexContainer::col();
        container.style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        container.children.push(Box::new(text));
        Self {
            splitter,
            container,
            sizer,
            rtl: false,
            wake: None,
            reduced: false,
            built: false,
            retained: Retained::new(),
        }
    }

    /// Replaces the pieces with new ones at the latest positions. The motion
    /// properties are kept, so a running animation carries on.
    fn rebuild_pieces(&mut self) {
        self.built = true;
        self.container.children.truncate(1);
        let inner = &self.splitter.0;
        let style = inner.style();
        let margin = style.size as f32 * PIECE_MARGIN_EM;
        inner.margin.set(margin);
        let pieces = inner.pieces.borrow();
        let props = inner.props.borrow();
        inner.piece_marks.borrow_mut().clear();
        for (index, (piece, props)) in pieces.iter().zip(props.iter()).enumerate() {
            let width = piece.width + margin * 2.0;
            let height = style.line_height + margin * 2.0;
            let outer = FlexDivStyle {
                position: LayoutPosition::Absolute,
                inset_left: CssValue::Dp(piece.x - margin),
                inset_top: CssValue::Dp(piece.line as f32 * style.line_height - margin),
                width: CssValue::Dp(width),
                height: CssValue::Dp(height),
                ..FlexDivStyle::col()
            };
            let inner_style = FlexDivStyle::col()
                .with_width(CssValue::Dp(width))
                .with_height(CssValue::Dp(height));
            let mut child = Md3Animated::new(
                props.clone(),
                SplitPiece::new(self.splitter.clone(), index, margin, inner_style),
            )
            .with_layout_style(outer);
            if let Some(wake) = &self.wake {
                child.set_wakeup_notifier(wake.clone());
            }
            child.set_reduced_motion(self.reduced);
            self.container.children.push(Box::new(child));
        }
    }
}

impl Widget for Md3SplitText {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.container.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.container.tick_idle()
    }
    fn set_wakeup_notifier(&mut self, wake: HostWake) {
        self.wake = Some(wake.clone());
        *self.splitter.0.wake.borrow_mut() = Some(wake.clone());
        self.container.set_wakeup_notifier(wake);
    }
    fn id(&self) -> WidgetId {
        self.container.id()
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn requires_ordered_paint(&self) -> bool {
        self.container.requires_ordered_paint()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.splitter.0.metrics.set(ctx.ui_metrics);
        self.rtl = ctx.is_rtl();
        let node = self.container.laid_out(engine, ctx);
        self.retained.flags().clear(Dirty::LAYOUT);
        node
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.container.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.container.children_mut()
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        self.splitter.set_reduced_motion(reduced);
        self.container.set_reduced_motion(reduced);
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.retained.flags().settle_tick();
        self.container.tick(dt)
    }
    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut again = false;
        if let Some(rect) = boxes.get(&self.sizer) {
            if self.splitter.0.split(rect.width, self.rtl) || !self.built {
                self.rebuild_pieces();
                self.retained.mark(Dirty::ALL);
                again = true;
            }
        }
        self.container.prepare_layout(boxes) || again
    }
    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.container.update_layout_boxes(boxes);
        let Some(origin) = boxes.get(&self.sizer) else {
            return;
        };
        let inner = &self.splitter.0;
        let margin = inner.margin.get();
        let line_height = inner.style().line_height;
        let pieces = inner.pieces.borrow();
        let mut drift = inner.drift.borrow_mut();
        drift.clear();
        for (piece, child) in pieces.iter().zip(self.container.children().iter().skip(1)) {
            let placed = boxes.get(&child.id()).copied().unwrap_or_default();
            drift.push([
                (piece.x - margin) - (placed.x - origin.x),
                (piece.line as f32 * line_height - margin) - (placed.y - origin.y),
            ]);
        }
    }
}

/// Reveals a split text piece by piece, in reading order, without moving
/// anything: every piece already has its place.
#[derive(Debug, Clone)]
pub struct Typewriter {
    splitter: TextSplitter,
    speed: f32,
}

impl Typewriter {
    /// Types the pieces of `splitter`.
    pub fn new(splitter: &TextSplitter) -> Self {
        Self {
            splitter: splitter.clone(),
            speed: DEFAULT_TYPING_SPEED,
        }
    }

    /// Pieces per second (default 30).
    #[must_use]
    pub fn with_speed(mut self, pieces_per_second: f32) -> Self {
        if pieces_per_second.is_finite() && pieces_per_second > 0.0 {
            self.speed = pieces_per_second;
        }
        self
    }

    /// The tween that types. It hides the text at once; reverting shows it all.
    ///
    /// Its length is the number of pieces when it is built. The end shows
    /// every piece, so a split by lines built before the layout (one line
    /// then) ends with all the lines the layout found.
    pub fn tween(&self) -> Tween<f32> {
        let splitter = self.splitter.clone();
        let count = splitter.len() as f32;
        splitter.set_revealed(0);
        let inner = splitter.0.clone();
        Tween::from_to(0.0f32, count)
            .with_duration(count / self.speed)
            .with_ease(Ease::linear())
            .with_revert_value(REVERTED)
            .with_reduced_motion_policy(inner.policy.get())
            .with_reduced_motion(inner.reduced.get())
            .with_target(move |value: &f32| {
                if *value <= REVERTED || *value >= count {
                    splitter.set_revealed(usize::MAX);
                } else {
                    splitter.set_revealed(value.floor() as usize);
                }
            })
    }
}

/// Turns random letters into the real text, in reading order. Each stand-in is
/// centred in the place of the real letter, so nothing moves.
#[derive(Debug, Clone)]
pub struct TextScramble {
    splitter: TextSplitter,
    chars: Vec<char>,
    seed: u64,
}

impl TextScramble {
    /// Scrambles the pieces of `splitter`.
    pub fn new(splitter: &TextSplitter) -> Self {
        Self {
            splitter: splitter.clone(),
            chars: DEFAULT_SCRAMBLE_CHARS.chars().collect(),
            seed: 1,
        }
    }

    /// The letters to draw from.
    #[must_use]
    pub fn with_chars(mut self, chars: &str) -> Self {
        let chars: Vec<char> = chars.chars().filter(|c| !c.is_whitespace()).collect();
        if !chars.is_empty() {
            self.chars = chars;
        }
        self
    }

    /// The same seed gives the same letters.
    #[must_use]
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// The tween that scrambles; under reduced motion the text just stays.
    pub fn tween(&self) -> Tween<f32> {
        let splitter = self.splitter.clone();
        let chars = self.chars.clone();
        let seed = self.seed;
        let count = splitter.len();
        let inner = splitter.0.clone();
        let mut last_step = None;
        Tween::from_to(0.0f32, 1.0)
            .with_ease(Ease::linear())
            .with_revert_value(REVERTED)
            .with_reduced_motion_policy(inner.policy.get())
            .with_reduced_motion(inner.reduced.get())
            .with_target(move |progress: &f32| {
                let inner = &splitter.0;
                if *progress >= 1.0 || *progress <= REVERTED || inner.reduced.get() {
                    last_step = None;
                    let had_any = !inner.overrides.borrow().is_empty();
                    inner.overrides.borrow_mut().clear();
                    if had_any {
                        inner.touch();
                    }
                    return;
                }
                let resolved = (progress * count as f32).floor() as usize;
                let step = (*progress * SCRAMBLE_STEPS).floor() as u64;
                if last_step == Some((step, resolved)) {
                    return;
                }
                last_step = Some((step, resolved));
                let mut overrides = inner.overrides.borrow_mut();
                overrides.clear();
                for index in resolved..count {
                    let mixed = seed
                        .wrapping_mul(31)
                        .wrapping_add(step)
                        .wrapping_mul(31)
                        .wrapping_add(index as u64);
                    let mut random = SeededRandom::new(mixed);
                    if let Some(ch) = random.pick(&chars) {
                        overrides.insert(index, ch.to_string());
                    }
                }
                drop(overrides);
                inner.touch();
            })
    }
}

#[cfg(test)]
mod line_glyphs_tests {
    use super::*;

    fn naive_keys(layout: &TextLayout, range: &Range<usize>) -> Vec<u16> {
        layout
            .glyphs
            .iter()
            .filter(|g| range.contains(&(g.cluster as usize)))
            .map(|g| g.glyph_id)
            .collect()
    }

    fn naive_direction(layout: &TextLayout, range: &Range<usize>) -> Option<bool> {
        layout
            .glyphs
            .iter()
            .find(|g| range.contains(&(g.cluster as usize)))
            .map(|g| g.rtl)
    }

    fn naive_extent(layout: &TextLayout, range: &Range<usize>) -> (Option<f32>, f32) {
        let mut pen = 0.0;
        let (mut left, mut advance) = (None, 0.0);
        for glyph in &layout.glyphs {
            if range.contains(&(glyph.cluster as usize)) {
                left.get_or_insert(pen);
                advance += glyph.advance;
            }
            pen += glyph.advance;
        }
        (left, advance)
    }

    /// The indexed lookups give, for every byte range of every
    /// sample (ligatures, combining marks, right-to-left and mixed runs,
    /// CJK, emoji), exactly what filtering every glyph gave: the same glyph
    /// ids in visual order, the same direction, the same left edge and the
    /// same advance, bit for bit. So the split is the one it was.
    #[test]
    fn indexed_glyphs_match_filtering_every_glyph() -> Result<(), String> {
        let roboto: &[u8] = include_bytes!("../../md3-fonts/assets/roboto/Roboto-Variable.ttf");
        TextLayout::set_primary_font(std::sync::Arc::from(roboto), 0)
            .map_err(|e| format!("{e:?}"))?;
        let samples = [
            "office affine ffi fl",
            "e\u{301}cole na\u{308}ive",
            "שלום עולם",
            "مرحبا بالعالم",
            "abc שלום def مرحبا 123",
            "日本語のテキスト、です。",
            "emoji 👩‍👩‍👧 ok",
        ];
        let mut compared = 0;
        for text in samples {
            let layout = TextLayout::shape_weighted(text, 16, 400);
            let glyphs = LineGlyphs::new(&layout);
            let cuts: Vec<usize> = (0..=text.len())
                .filter(|i| text.is_char_boundary(*i))
                .collect();
            for (n, a) in cuts.iter().enumerate() {
                for b in cuts.iter().skip(n) {
                    let range = *a..*b;
                    assert_eq!(
                        glyphs.keys(&range),
                        naive_keys(&layout, &range),
                        "{text} {range:?}"
                    );
                    assert_eq!(
                        glyphs.direction(&range),
                        naive_direction(&layout, &range),
                        "{text} {range:?}"
                    );
                    let (l1, w1) = glyphs.extent(&range);
                    let (l0, w0) = naive_extent(&layout, &range);
                    assert_eq!(
                        (l1.map(f32::to_bits), w1.to_bits()),
                        (l0.map(f32::to_bits), w0.to_bits()),
                        "{text} {range:?}"
                    );
                    compared += 1;
                }
            }
        }
        assert!(compared > 500, "{compared}");
        Ok(())
    }
}
