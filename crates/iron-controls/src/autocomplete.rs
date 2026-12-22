//! # Autocomplete
//!
//! [`Md3Autocomplete`]: an [`Md3TextField`] with a suggestion list (APG
//! combobox, "list autocomplete"). The query waits for a minimum number of characters
//! ([`with_min_length`](Md3Autocomplete::with_min_length)) and a delay
//! ([`with_delay_ms`](Md3Autocomplete::with_delay_ms)) measured by a
//! conductor timer (`MainHandle::run_after`): during the delay the
//! host sleeps, with no per-frame `tick`. The source ([`SuggestionSource`]) is
//! synchronous, runs on the compute executor (`spawn_with(Traits::compute())`,
//! inline on wasm32) or is a user function that replies later through a
//! [`SuggestionResponder`]. Each query has an id; the reply to an
//! old query is discarded and never replaces the newest one.
//!
//! The list opens through the [`PopupHost`] with [`Anchored::COMBOBOX`] (at least the
//! width of the field, flips upward when it does not fit). Focus stays on the field;
//! the highlighted option is the active descendant. While the query is pending, a
//! loading indicator appears in the area on the right of the field. When the
//! results arrive and the count changes, it announces the count ("n results").
//!
//! Multiple selection with chips is outside this component.

use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleHasPopup, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::anchored::Anchored;
use iron_engine_core::core::conductor::{
    current_main_handle, Clock, TaskHandle, TaskScope, Traits,
};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::inputs::{Md3TextField, TextFieldVariant};
use super::popup_host::{PopupContent, PopupHost};
use crate::menus::menu_cascade::RowFade;
use crate::widget_kit::state_fade::StateMix;
use crate::widget_kit::style::StyleOverride;
use md3_design::app_style::{InteractionState, StyleSlot};

/// Height of a suggestion row (dp) in the built-in look. The panel itself
/// reads the theme's `suggestions.row`, so a profile may change it.
pub const SUGGESTION_ROW_DP: f32 = 48.0;
/// Rows visible at once before the panel scrolls to the highlight.
pub const SUGGESTION_MAX_ROWS: usize = 6;
/// Weight of the matched substring.
const MATCH_WEIGHT: u16 = 700;

/// One suggestion: the visible label and the text written into the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Displayed label of the suggestion.
    pub label: String,
    /// Value inserted when the suggestion is chosen.
    pub value: String,
}

impl Suggestion {
    /// Label and value equal.
    pub fn new(label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            value: label.clone(),
            label,
        }
    }

    /// Different label and inserted value.
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }
}

type Inbox = Arc<Mutex<Vec<(u64, Vec<Suggestion>)>>>;
type Wake = Arc<dyn Fn() + Send + Sync>;

fn push_inbox(inbox: &Inbox, id: u64, items: Vec<Suggestion>) {
    let mut guard = inbox.lock().unwrap_or_else(|e| e.into_inner());
    guard.push((id, items));
}

/// Reply handle of an asynchronous query ([`SuggestionSource::callback`]).
/// `Send`: it may travel to any thread; the results reach the widget on the
/// UI thread at its next `tick` (the widget is woken).
pub struct SuggestionResponder {
    id: u64,
    query: String,
    inbox: Inbox,
    wake: Option<Wake>,
}

impl std::fmt::Debug for SuggestionResponder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SuggestionResponder")
            .field("id", &self.id)
            .field("query", &self.query)
            .finish_non_exhaustive()
    }
}

impl SuggestionResponder {
    /// Id of the query (grows with every query of the widget).
    pub fn request_id(&self) -> u64 {
        self.id
    }
    /// Text that was queried.
    pub fn query(&self) -> &str {
        &self.query
    }
    /// Delivers the results. A stale query's results are discarded.
    pub fn respond(self, items: Vec<Suggestion>) {
        push_inbox(&self.inbox, self.id, items);
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

type SyncFn = Rc<dyn Fn(&str) -> Vec<Suggestion>>;
type ComputeFn = Arc<dyn Fn(&str) -> Vec<Suggestion> + Send + Sync>;
type CallbackFn = Rc<dyn Fn(String, SuggestionResponder)>;

/// Where suggestions come from.
#[derive(Clone)]
pub enum SuggestionSource {
    /// Answered at once on the UI thread.
    Sync(SyncFn),
    /// Runs on the compute executor (inline on wasm32).
    Compute(ComputeFn),
    /// User function that answers later through the responder.
    Callback(CallbackFn),
}

impl std::fmt::Debug for SuggestionSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Sync(_) => "SuggestionSource::Sync",
            Self::Compute(_) => "SuggestionSource::Compute",
            Self::Callback(_) => "SuggestionSource::Callback",
        })
    }
}

impl SuggestionSource {
    /// Synchronous suggestion source, computed on every query.
    pub fn sync(f: impl Fn(&str) -> Vec<Suggestion> + 'static) -> Self {
        Self::Sync(Rc::new(f))
    }
    /// Suggestion source computed in the background.
    pub fn compute(f: impl Fn(&str) -> Vec<Suggestion> + Send + Sync + 'static) -> Self {
        Self::Compute(Arc::new(f))
    }
    /// Suggestion source that replies through a callback.
    pub fn callback(f: impl Fn(String, SuggestionResponder) + 'static) -> Self {
        Self::Callback(Rc::new(f))
    }

    /// Case-insensitive "contains" filter over a fixed list.
    pub fn from_list<I, S>(items: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let items: Vec<String> = items.into_iter().map(Into::into).collect();
        Self::sync(move |query| {
            items
                .iter()
                .filter(|item| match_range(item, query).is_some())
                .map(|item| Suggestion::new(item.clone()))
                .collect()
        })
    }
}

/// Byte range of the first case-insensitive occurrence of `query` in
/// `label` (`None` for an empty query or no match).
///
/// The range always lies on char boundaries of `label`. When a match starts
/// or ends inside the lowercase form of one char (the query "i" in "İ",
/// whose lowercase is "i\u{307}"), the range widens to that whole char.
pub fn match_range(label: &str, query: &str) -> Option<Range<usize>> {
    let mut first = None;
    for_each_match(label, query, |range| {
        first = Some(range);
        false
    });
    first
}

/// Calls `f` with every case-insensitive, non-overlapping occurrence of the
/// trimmed `query` in `label`, in order, until `f` returns false.
///
/// Both texts are lowercased once, char by char. Each matched range of the
/// lowercase text maps back to `label` through the lowercase offset of
/// every char, so the range lies on char boundaries of `label` even when
/// lowercasing changes the byte length of some chars and not the total.
pub(crate) fn for_each_match(label: &str, query: &str, mut f: impl FnMut(Range<usize>) -> bool) {
    let q: String = query.trim().chars().flat_map(char::to_lowercase).collect();
    if q.is_empty() {
        return;
    }
    let folded = FoldedText::new(label);
    let mut from = 0;
    while let Some(pos) = folded.text.get(from..).and_then(|rest| rest.find(&q)) {
        let start = from + pos;
        let (range, next) = folded.to_label(start, start + q.len());
        if !f(range) || next <= from {
            return;
        }
        from = next;
    }
}

/// `label` lowercased char by char, with the offsets that map it back.
struct FoldedText {
    text: String,
    /// `(lowercase offset, label offset)` of every char of the label;
    /// empty when the label is ASCII (both offsets are equal).
    starts: Vec<(usize, usize)>,
    label_len: usize,
}

impl FoldedText {
    fn new(label: &str) -> Self {
        if label.is_ascii() {
            return Self {
                text: label.to_ascii_lowercase(),
                starts: Vec::new(),
                label_len: label.len(),
            };
        }
        let mut text = String::with_capacity(label.len());
        let mut starts = Vec::with_capacity(label.len());
        for (at, c) in label.char_indices() {
            starts.push((text.len(), at));
            text.extend(c.to_lowercase());
        }
        Self {
            text,
            starts,
            label_len: label.len(),
        }
    }

    /// The label range covering the lowercase bytes `start..end`, widened
    /// to whole chars, and the lowercase offset where it ends.
    fn to_label(&self, start: usize, end: usize) -> (Range<usize>, usize) {
        if self.starts.is_empty() {
            return (start..end, end);
        }
        // Last char starting at or before `start`.
        let first = self.starts.partition_point(|(lo, _)| *lo <= start);
        let begin = first
            .checked_sub(1)
            .and_then(|i| self.starts.get(i))
            .map_or(0, |(_, at)| *at);
        // First char starting at or after `end`.
        let last = self.starts.partition_point(|(lo, _)| *lo < end);
        let (next, finish) = self
            .starts
            .get(last)
            .map_or((self.text.len(), self.label_len), |&(lo, at)| (lo, at));
        (begin..finish, next)
    }
}

/// The suggestion list painted by the [`PopupHost`].
#[derive(Debug, Clone)]
pub struct SuggestionPanel {
    open: bool,
    items: Vec<Suggestion>,
    query: String,
    highlighted: Option<usize>,
    hovered: Option<usize>,
    first: usize,
    rect: LayoutRect,
    metrics: UiMetrics,
    /// Row chosen by a click, read by the owner.
    chosen: Option<usize>,
    /// Surface of the last paint (it becomes glass).
    surfaces: crate::widget_kit::glass_chrome::SurfaceMarks,
    /// Explicit changes over the theme's `Autocomplete` slot (the list);
    /// its state patches style the options (`MenuItem` slot).
    style: StyleOverride,
    /// Style by state of the options, keyed by option index.
    rows: RowFade<usize>,
}

impl SuggestionPanel {
    /// The sizes the theme gives the panel (row, padding, spinner).
    fn sizes(&self) -> md3_design::SuggestionMetrics {
        self.metrics.components().suggestions
    }

    /// The interaction state option `i` is painted in: the option under the
    /// pointer and the one the keyboard highlights are hovered; the
    /// highlighted one also has the focus.
    fn row_state(&self, i: usize) -> InteractionState {
        let lit = self.highlighted == Some(i);
        InteractionState::REST
            .hovered(lit || self.hovered == Some(i))
            .focused(lit)
    }

    /// The hot option for the style by state: the one under the pointer,
    /// else the highlighted one.
    fn hot_row(&self) -> Option<(usize, InteractionState)> {
        if !self.open {
            return None;
        }
        let i = self
            .hovered
            .or(self.highlighted)
            .filter(|i| *i < self.items.len())?;
        Some((i, self.row_state(i)))
    }

    /// What the state of option `i` changes.
    fn row_mix(&self, theme: &ThemeManager, i: usize) -> StateMix {
        self.rows.mix(
            theme,
            StyleSlot::MenuItem,
            &self.style,
            self.sizes().row,
            i,
            || self.row_state(i),
        )
    }

    /// Whether a [`Self::tick_rows`] would change nothing now.
    fn rows_idle(&self) -> bool {
        self.rows.is_idle(|| self.hot_row())
    }

    /// Advances the style change of the hot option; `true` while it runs.
    fn tick_rows(&mut self, dt: f32) -> bool {
        let hot = self.rows.is_styled().then(|| self.hot_row()).flatten();
        self.rows.tick(|| hot, dt)
    }

    fn new() -> Self {
        Self {
            open: false,
            items: Vec::new(),
            query: String::new(),
            highlighted: None,
            hovered: None,
            first: 0,
            rect: LayoutRect::default(),
            metrics: UiMetrics::default(),
            chosen: None,
            surfaces: Default::default(),
            style: StyleOverride::NONE,
            rows: RowFade::default(),
        }
    }

    fn visible_rows(&self) -> usize {
        let sizes = self.sizes();
        let fit = ((self.rect.height - 2.0 * sizes.panel_padding) / sizes.row).floor();
        if fit.is_finite() && fit >= 1.0 {
            (fit as usize).min(SUGGESTION_MAX_ROWS)
        } else {
            SUGGESTION_MAX_ROWS
        }
    }

    /// Keeps the highlighted row inside the visible window.
    fn reveal(&mut self) {
        let rows = self.visible_rows().max(1);
        if let Some(h) = self.highlighted {
            if h < self.first {
                self.first = h;
            } else if h >= self.first + rows {
                self.first = h + 1 - rows;
            }
        }
        self.first = self.first.min(self.items.len().saturating_sub(rows));
    }

    /// Placed rectangle of the panel.
    pub fn rect(&self) -> LayoutRect {
        self.rect
    }

    /// Rectangle of row `index` (may lie outside the panel when scrolled).
    pub fn row_rect(&self, index: usize) -> LayoutRect {
        let sizes = self.sizes();
        LayoutRect::new(
            self.rect.x,
            self.rect.y + sizes.panel_padding + (index as f32 - self.first as f32) * sizes.row,
            self.rect.width,
            sizes.row,
        )
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.rect.contains_point(x, y) {
            return None;
        }
        let end = (self.first + self.visible_rows()).min(self.items.len());
        (self.first..end).find(|i| self.row_rect(*i).contains_point(x, y))
    }

    fn content_height(&self) -> f32 {
        let sizes = self.sizes();
        self.items.len().min(SUGGESTION_MAX_ROWS) as f32 * sizes.row + 2.0 * sizes.panel_padding
    }
}

impl PopupContent for SuggestionPanel {
    fn is_open(&self) -> bool {
        self.open
    }
    fn sync_state_style(&mut self, ctx: &CssContext) {
        let style = self.style;
        self.rows.sync(StyleSlot::MenuItem, &style, ctx);
    }
    fn state_style_idle(&self) -> bool {
        self.rows_idle()
    }
    fn tick_state_style(&mut self, dt: f32) -> bool {
        self.tick_rows(dt)
    }
    fn set_state_style_reduced_motion(&mut self, reduced: bool) {
        self.rows.set_reduced_motion(reduced);
    }
    /// The suggestions came from a query the rebuilt field has not made.
    fn carries_open_state(&self) -> bool {
        false
    }
    fn set_open(&mut self, open: bool) {
        self.open = open && !self.items.is_empty();
        if !self.open {
            self.hovered = None;
        }
    }
    fn place(&mut self, anchor: LayoutRect, viewport: LayoutRect) {
        let placement = Anchored::COMBOBOX.resolve(
            anchor,
            (anchor.width, self.content_height()),
            viewport,
            false,
        );
        let mut rect = placement.rect;
        if placement.max_height > 0.0 && rect.height > placement.max_height {
            rect.height = placement.max_height;
        }
        self.rect = rect;
        self.reveal();
    }
    fn popup_rects(&self, out: &mut Vec<LayoutRect>) {
        if self.open {
            out.push(self.rect);
        }
    }
    fn render_popup(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let clip = clip.intersect(self.rect);
        let r = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::Autocomplete,
            &self.style,
            self.rect.height,
        );
        self.surfaces.begin(out.len());
        self.surfaces.mark(out.len());
        out.push(crate::widget_kit::style::paint_surface(
            theme, &r, self.rect, clip, 1.0,
        ));
        for (pass, (index, alpha)) in [(self.hovered, 20u8), (self.highlighted, 31u8)]
            .into_iter()
            .enumerate()
        {
            if let Some(i) = index.filter(|i| *i < self.items.len()) {
                let row = self.row_rect(i);
                let mix = self.row_mix(theme, i);
                let state_color = if mix.is_empty() {
                    s.on_surface.with_alpha(alpha).to_linear_f32_rgba()
                } else {
                    // An option that is both hovered and highlighted is
                    // styled once, as the highlighted one: the state sets the
                    // layer, so two would add up.
                    if pass == 0 && self.hovered == self.highlighted {
                        continue;
                    }
                    out.extend(mix.part(row, clip, [0.0; 4], None, 1.0));
                    crate::widget_kit::expressive_support::state_layer(
                        mix.layer_color(s.on_surface),
                        mix.layer_opacity(f32::from(alpha) / 255.0),
                    )
                };
                out.push(GpuPrimitiveInstance {
                    bounds: row.to_array(),
                    clip_bounds: clip.to_array(),
                    corner_radii: [0.0; 4],
                    bg_color: [0.0; 4],
                    state_color,
                    border_color: [0.0; 4],
                    ripple_data: [0.0; 4],
                    shadow_data: [0.0; 4],
                    shadow_key: [0.0; 4],
                    notch_data: [0.0; 4],
                });
            }
        }
    }
    fn render_popup_text(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let style = self.metrics.type_style(TypeRole::BodyLarge);
        let mut bold = style;
        bold.weight = MATCH_WEIGHT;
        let end = (self.first + self.visible_rows()).min(self.items.len());
        for i in self.first..end {
            let row = self.row_rect(i);
            let color = self
                .row_mix(theme, i)
                .content(s.on_surface)
                .to_linear_f32_rgba();
            let row_clip = clip.intersect(self.rect).intersect(LayoutRect::new(
                row.x + 16.0,
                row.y,
                (row.width - 32.0).max(0.0),
                row.height,
            ));
            let baseline = row.y + row.height * 0.5 + style.size as f32 * (4.0 / 13.0);
            let Some(item) = self.items.get(i) else {
                continue;
            };
            let label = &item.label;
            let mut x = row.x + 16.0;
            let split = match_range(label, &self.query).and_then(|r| {
                Some([
                    (label.get(..r.start)?, false),
                    (label.get(r.start..r.end)?, true),
                    (label.get(r.end..)?, false),
                ])
            });
            let parts: [(&str, bool); 3] =
                split.unwrap_or([(label.as_str(), false), ("", false), ("", false)]);
            for (text, strong) in parts {
                if text.is_empty() {
                    continue;
                }
                let st = if strong { &bold } else { &style };
                out.push(TextDrawCommand::styled(
                    text.to_owned(),
                    x,
                    baseline,
                    st,
                    color,
                    row_clip.to_array(),
                ));
                x += iron_engine_core::text::layout::TextLayout::shape_styled(text, st).width;
            }
        }
    }
    fn popup_surfaces(&self, into: &crate::widget_kit::glass_chrome::SurfaceMarks) {
        into.absorb(&self.surfaces);
    }
    fn handle_popup_event(&mut self, event: &DomEvent) -> EventResponse {
        let (x, y) = (event.client_x, event.client_y);
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                let row = self.row_at(x, y);
                if row != self.hovered {
                    self.hovered = row;
                    return EventResponse::Handled;
                }
                EventResponse::Ignored
            }
            DomEventKind::PointerDown { .. } if self.rect.contains_point(x, y) => {
                EventResponse::Consumed
            }
            // The wheel moves the window of rows (a wheel step per
            // row of travel, at least one row).
            DomEventKind::Wheel { delta_y, .. } if self.rect.contains_point(x, y) => {
                let rows = self.visible_rows().max(1);
                let last_first = self.items.len().saturating_sub(rows);
                let steps = ((delta_y.abs() / self.sizes().row).ceil() as usize).max(1);
                let next = if delta_y < 0.0 {
                    (self.first + steps).min(last_first)
                } else {
                    self.first.saturating_sub(steps)
                };
                if next == self.first {
                    return EventResponse::Ignored;
                }
                self.first = next;
                EventResponse::Consumed
            }
            DomEventKind::Click => match self.row_at(x, y) {
                Some(row) => {
                    self.chosen = Some(row);
                    EventResponse::Consumed
                }
                None if self.rect.contains_point(x, y) => EventResponse::Consumed,
                None => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }
    fn set_ui_metrics(&mut self, metrics: UiMetrics) {
        self.metrics = metrics;
    }
}

/// Debounce in progress: the query fires at `since + delay`.
struct PendingQuery {
    since: Duration,
    armed: bool,
    _timer: Option<TaskHandle>,
}

type SelectCallback = Rc<dyn Fn(Suggestion)>;
type ChangeCallback = Rc<dyn Fn(&str)>;

/// Field with suggestions. See the module.
///
/// ```
/// use iron_controls::autocomplete::{Md3Autocomplete, SuggestionSource};
/// let field = Md3Autocomplete::new("Country")
///     .with_min_length(2)
///     .with_delay_ms(150)
///     .with_source(SuggestionSource::from_list(["Brazil", "Bolivia", "Chile"]));
/// assert_eq!(field.min_length(), 2);
/// ```
pub struct Md3Autocomplete {
    host: PopupHost<Md3TextField, SuggestionPanel>,
    source: Option<SuggestionSource>,
    min_length: usize,
    delay: Duration,
    pending: Option<PendingQuery>,
    /// Id of the newest query; only its answer is applied.
    request: u64,
    /// A query waits for its answer: the spinner shows in the trailing area.
    loading: crate::widget_kit::loading::Loading,
    reduced_motion: bool,
    inbox: Inbox,
    /// Owner of the query running on the compute executor: a new query, or
    /// dropping the field, skips the ones still queued.
    scope: TaskScope,
    wake: Option<Wake>,
    strings: &'static UiStrings,
    option_ids: Vec<WidgetId>,
    /// The node of the open suggestion list (`ListBox`), which the
    /// combobox controls.
    listbox_id: WidgetId,
    announced: Option<usize>,
    queries: u64,
    stale: u64,
    on_select: Option<SelectCallback>,
    on_change: Option<ChangeCallback>,
    /// Marks of the wrapper: it records the field's layout as its own (the
    /// field is not layout-retained itself). Events and ticks that change the
    /// field mark `LAYOUT`.
    retained: Retained,
}

impl std::fmt::Debug for Md3Autocomplete {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Autocomplete")
            .field("label", &self.field().label())
            .field("text", &self.field().value())
            .field("source", &self.source)
            .field("min_length", &self.min_length)
            .field("delay", &self.delay)
            .field("request", &self.request)
            .field("loading", &self.loading.is_loading())
            .finish_non_exhaustive()
    }
}

impl Md3Autocomplete {
    /// Fixed id (for example `WidgetId::from_key`) of the field: an app
    /// that rebuilds it keeps the focus and the open suggestions.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.host.anchor_mut().id = id;
        self
    }

    /// Explicit changes over the theme's `Autocomplete` slot of the
    /// suggestion list; its state patches style the options.
    pub fn style(&self) -> &StyleOverride {
        &self.host.popup().style
    }

    /// Per-instance style of the suggestion list: what it sets replaces the
    /// theme's value for this component only; the rest follows the theme.
    #[must_use]
    pub fn with_style(mut self, style: StyleOverride) -> Self {
        self.host.popup_mut().style = style;
        self
    }

    /// Changes the per-instance style of the suggestion list and repaints,
    /// only if it changed.
    pub fn set_style(&mut self, style: StyleOverride) {
        if self.host.popup().style != style {
            self.host.popup_mut().style = style;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Outlined field without a source, minimum 1 character, 300 ms delay.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            host: PopupHost::new(Md3TextField::new(label), SuggestionPanel::new()),
            source: None,
            min_length: 1,
            delay: Duration::from_millis(300),
            pending: None,
            request: 0,
            loading: crate::widget_kit::loading::Loading::new(),
            reduced_motion: false,
            inbox: Arc::new(Mutex::new(Vec::new())),
            scope: TaskScope::new(),
            wake: None,
            strings: UiStrings::of(Locale::default()),
            option_ids: Vec::new(),
            listbox_id: WidgetId::next(),
            announced: None,
            queries: 0,
            stale: 0,
            on_select: None,
            on_change: None,
            retained: Retained::new(),
        }
    }

    /// Characters (grapheme count) needed before a query runs.
    pub fn with_min_length(mut self, min: usize) -> Self {
        self.min_length = min;
        self
    }

    /// Wait after the last edit before querying (0 = query at once).
    pub fn with_delay_ms(mut self, ms: u64) -> Self {
        self.delay = Duration::from_millis(ms);
        self
    }

    /// Sets the suggestion source.
    pub fn with_source(mut self, source: SuggestionSource) -> Self {
        self.source = Some(source);
        self
    }

    /// Sets the visual variant of the field.
    pub fn with_variant(mut self, variant: TextFieldVariant) -> Self {
        self.host.anchor_mut().set_variant(variant);
        self
    }

    /// Sets the placeholder text.
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.host.anchor_mut().set_placeholder(placeholder.into());
        self
    }

    /// Disabled field: does not open suggestions or accept typing. Accepts a
    /// fixed value or a reactive signal.
    pub fn with_disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        let field = std::mem::replace(self.host.anchor_mut(), Md3TextField::new(""));
        *self.host.anchor_mut() = field.with_disabled(disabled);
        self
    }

    /// Inverse of [`with_disabled`](Self::with_disabled).
    pub fn with_enabled(mut self, enabled: impl Into<Prop<bool>>) -> Self {
        let field = std::mem::replace(self.host.anchor_mut(), Md3TextField::new(""));
        *self.host.anchor_mut() = field.with_enabled(enabled);
        self
    }

    /// Disabled field.
    pub fn is_disabled(&self) -> bool {
        self.field().is_disabled()
    }

    /// Initial text, or a text source (a reactive signal replaces the
    /// text without triggering the suggestion search).
    pub fn with_value_prop(mut self, value: impl Into<Prop<String>>) -> Self {
        let field = std::mem::replace(self.host.anchor_mut(), Md3TextField::new(""));
        *self.host.anchor_mut() = field.with_value(value);
        self
    }

    crate::field_status_builders!(
        delegate |this| this.host.anchor(), mut this.host.anchor_mut(), then mark_field
    );
    // The validators judge the text of the field.
    crate::field_status_builders!(
        validators delegate |this| this.host.anchor(), mut this.host.anchor_mut(), then mark_field
    );
    crate::text_input_builders!(delegate |this| this.host.anchor(), mut this.host.anchor_mut());
    crate::interaction_event_builders!(
        delegate |this| this.host.anchor(), mut this.host.anchor_mut()
    );
    // The initial focus is the field's (`delegate_widget!` forwards its
    // `autofocus_target` through the popup host).
    crate::autofocus!(builders delegate |this| this.host.anchor(), mut this.host.anchor_mut());

    /// The field's layout is recorded by this widget: a change made to the
    /// field outside its events lays both out again.
    fn mark_field(&mut self) {
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Sets the leading icon of the field.
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.host.anchor_mut().set_leading_icon(Some(icon));
        self
    }

    /// Called with the accepted suggestion (Enter or click).
    pub fn with_on_select(mut self, callback: impl Fn(Suggestion) + 'static) -> Self {
        self.on_select = Some(Rc::new(callback));
        self
    }

    /// Called with the text after every change by the user.
    pub fn with_on_change(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// The rows of the suggestion list currently in view (the
    /// list shows at most six; the wheel and the keyboard move the window).
    pub fn suggestion_window(&self) -> std::ops::Range<usize> {
        let panel = self.host.popup();
        let end = (panel.first + panel.visible_rows()).min(panel.items.len());
        panel.first..end
    }

    /// The placed rectangle of the suggestion panel.
    pub fn suggestion_panel_rect(&self) -> LayoutRect {
        self.host.popup().rect()
    }

    /// What the field's layout depends on and a tick may change.
    /// The text by its hash (by its length, a bound value of the
    /// same length was not seen as a change).
    fn field_shape(&self) -> (u64, u64, bool, bool) {
        let field = self.field();
        (
            // The label, the error, the supporting text, the required marker.
            field.retained_keys().0,
            iron_engine_core::layout::layout_key(&field.value()),
            field.is_disabled(),
            self.loading.is_loading(),
        )
    }

    /// Inner text field.
    pub fn field(&self) -> &Md3TextField {
        self.host.anchor()
    }
    /// Current text of the field.
    pub fn text(&self) -> &str {
        self.field().value()
    }
    /// Minimum number of characters to show suggestions.
    pub fn min_length(&self) -> usize {
        self.min_length
    }
    /// Delay before querying the suggestions.
    pub fn delay(&self) -> Duration {
        self.delay
    }
    /// Whether the suggestion list is open.
    pub fn is_open(&self) -> bool {
        self.host.is_open()
    }
    /// A query waits for its delay or its answer.
    pub fn is_pending(&self) -> bool {
        self.pending.is_some() || self.loading.is_loading()
    }
    /// Waiting for an answer (the loading indicator shows).
    pub fn is_loading(&self) -> bool {
        self.loading.is_loading()
    }
    /// Current suggestions.
    pub fn suggestions(&self) -> &[Suggestion] {
        &self.host.popup().items
    }
    /// Index of the highlighted suggestion, if any.
    pub fn highlighted(&self) -> Option<usize> {
        self.host.popup().highlighted
    }
    /// Queries sent to the source so far.
    pub fn query_count(&self) -> u64 {
        self.queries
    }
    /// Answers discarded because a newer query existed.
    pub fn stale_discarded(&self) -> u64 {
        self.stale
    }
    /// Id of the newest query.
    pub fn request_id(&self) -> u64 {
        self.request
    }
    /// Id of the virtual node of option `index`.
    pub fn option_id(&self, index: usize) -> Option<WidgetId> {
        self.option_ids.get(index).copied()
    }
    /// Placed panel for a field at `anchor` in `viewport`.
    pub fn panel(&self, anchor: LayoutRect, viewport: LayoutRect) -> SuggestionPanel {
        self.host.placed(anchor, viewport)
    }

    /// Accepts suggestion `index`: writes its value, closes, `on_select`.
    pub fn accept(&mut self, index: usize) -> bool {
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        let Some(item) = self.host.popup().items.get(index).cloned() else {
            return false;
        };
        self.cancel_query();
        self.set_field_text(&item.value);
        self.close();
        if let Some(cb) = &self.on_change {
            cb(&item.value);
        }
        if let Some(cb) = &self.on_select {
            cb(item);
        }
        true
    }

    fn set_field_text(&mut self, text: &str) {
        let field = self.host.anchor_mut();
        field.set_value(text.to_owned());
        field.set_cursor_pos(iron_engine_core::text::grapheme_count(text));
        field.set_selection_anchor(None);
    }

    fn close(&mut self) {
        self.host.close();
        let panel = self.host.popup_mut();
        panel.highlighted = None;
        panel.first = 0;
        let _ = self.host.take_focus_restore();
    }

    fn open(&mut self) {
        if !self.host.popup().items.is_empty() {
            self.host.open();
        }
    }

    fn cancel_query(&mut self) {
        self.pending = None;
        self.loading.set(false);
        // A new id makes any answer in flight stale, and the work still
        // queued for it is skipped.
        self.request += 1;
        self.scope.renew();
    }

    /// The text changed by the user: debounce a new query.
    fn text_changed(&mut self) {
        let text = self.field().value().to_owned();
        if let Some(cb) = &self.on_change {
            cb(&text);
        }
        self.cancel_query();
        if iron_engine_core::text::grapheme_count(text.trim()) < self.min_length.max(1) {
            self.close();
            let panel = self.host.popup_mut();
            panel.items.clear();
            panel.query.clear();
            self.announced = None;
            return;
        }
        if self.delay.is_zero() {
            self.fire();
            return;
        }
        let since = Clock::current().now();
        let timer = match (current_main_handle(), self.wake.clone()) {
            (Some(handle), Some(wake)) => handle.run_after(self.delay, move |_| wake()).ok(),
            _ => None,
        };
        self.pending = Some(PendingQuery {
            since,
            armed: timer.is_some(),
            _timer: timer,
        });
    }

    /// Sends the current text to the source.
    fn fire(&mut self) {
        self.pending = None;
        let Some(source) = self.source.clone() else {
            return;
        };
        let query = self.field().value().trim().to_owned();
        self.request += 1;
        self.queries += 1;
        let id = self.request;
        match source {
            SuggestionSource::Sync(f) => {
                let items = f(&query);
                self.apply(&query, items);
            }
            SuggestionSource::Compute(f) => {
                self.loading.set(true);
                self.loading.set_strings(self.strings);
                let inbox = self.inbox.clone();
                let wake = self.wake.clone();
                let q = query.clone();
                let spawned = self.scope.spawn(
                    Traits::compute(),
                    move |_| push_inbox(&inbox, id, f(&q)),
                    move || {
                        if let Some(wake) = wake {
                            wake();
                        }
                    },
                );
                if spawned.is_err() {
                    self.loading.set(false);
                }
                self.drain_inbox();
            }
            SuggestionSource::Callback(f) => {
                self.loading.set(true);
                self.loading.set_strings(self.strings);
                f(
                    query.clone(),
                    SuggestionResponder {
                        id,
                        query,
                        inbox: self.inbox.clone(),
                        wake: self.wake.clone(),
                    },
                );
                self.drain_inbox();
            }
        }
    }

    /// Applies answers that arrived; stale ones are counted and dropped.
    fn drain_inbox(&mut self) -> bool {
        let answers = {
            let mut guard = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_empty() {
                return false;
            }
            std::mem::take(&mut *guard)
        };
        let mut changed = false;
        for (id, items) in answers {
            if id == self.request && self.loading.is_loading() {
                let query = self.field().value().trim().to_owned();
                self.apply(&query, items);
                changed = true;
            } else {
                self.stale += 1;
            }
        }
        changed
    }

    fn apply(&mut self, query: &str, items: Vec<Suggestion>) {
        self.loading.set(false);
        let count = items.len();
        while self.option_ids.len() < count {
            self.option_ids.push(WidgetId::next());
        }
        {
            let panel = self.host.popup_mut();
            panel.items = items;
            panel.query = query.to_owned();
            panel.highlighted = None;
            panel.hovered = None;
            panel.first = 0;
        }
        if count == 0 {
            self.close();
        } else if self.field().is_focused() {
            self.open();
        }
        if self.announced != Some(count) {
            self.announced = Some(count);
            let text = match count {
                0 => self.strings.autocomplete_no_results.to_owned(),
                1 => self.strings.autocomplete_results_one.to_owned(),
                n => fill(self.strings.autocomplete_results_other, &[&n.to_string()]),
            };
            announce(text, AccessibleLive::Polite);
        }
    }

    fn move_highlight(&mut self, delta: isize) {
        let panel = self.host.popup_mut();
        let n = panel.items.len() as isize;
        if n == 0 {
            return;
        }
        let next = match panel.highlighted {
            None if delta > 0 => 0,
            None => n - 1,
            Some(h) => (h as isize + delta).rem_euclid(n),
        };
        panel.highlighted = Some(next as usize);
        panel.reveal();
    }

    fn handle_key(&mut self, code: KeyCode, alt: bool) -> Option<EventResponse> {
        let open = self.host.is_open();
        match code {
            KeyCode::ArrowDown => {
                if !open {
                    if self.host.popup().items.is_empty() {
                        let len = iron_engine_core::text::grapheme_count(self.text().trim());
                        if len >= self.min_length.max(1) {
                            self.fire();
                        }
                        return Some(EventResponse::Consumed);
                    }
                    self.open();
                    if alt {
                        return Some(EventResponse::Consumed);
                    }
                }
                if !alt {
                    self.move_highlight(1);
                }
                Some(EventResponse::Consumed)
            }
            KeyCode::ArrowUp if alt => {
                if open {
                    self.close();
                    return Some(EventResponse::Consumed);
                }
                None
            }
            KeyCode::ArrowUp => {
                if !open {
                    if self.host.popup().items.is_empty() {
                        return None;
                    }
                    self.open();
                }
                self.move_highlight(-1);
                Some(EventResponse::Consumed)
            }
            KeyCode::Enter if open => {
                if let Some(h) = self.highlighted() {
                    self.accept(h);
                } else {
                    self.close();
                }
                Some(EventResponse::Consumed)
            }
            KeyCode::Escape if open => {
                self.close();
                Some(EventResponse::Consumed)
            }
            KeyCode::Escape if !self.text().is_empty() => {
                self.set_field_text("");
                self.text_changed();
                Some(EventResponse::Consumed)
            }
            KeyCode::Tab if open => {
                self.close();
                None
            }
            _ => None,
        }
    }
}

impl Widget for Md3Autocomplete {
    iron_engine_core::delegate_widget! {
        host;
        fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
            Some(self.retained.flags())
        }

        fn retained_layout(&self) -> bool {
            true
        }

        /// The layout is the field's, recorded here: clean when nothing marked it.
        fn layout_clean(&self) -> bool {
            self.retained.is_clean()
        }

        /// Idle only with no query waiting for its delay or its answer (the timer
        /// and the inbox depend on the tick), no reveal fade in motion and the
        /// field idle too.
        fn tick_idle(&self) -> bool {
            let field = self.host.anchor();
            !self.retained.flags().needs_tick()
                && self.pending.is_none()
                && !self.loading.is_loading()
                && !self.host.reveal_pending()
                && field.dirty_flags().is_some()
                && field.tick_idle()
        }

        /// Retained (it was repainted every frame). The base paint is
        /// the field's; every way this widget changes the field marks it (its
        /// events compare the field's keys, `accept` and `tick` mark), and
        /// the list is painted on the overlay, which is not retained.
        fn retains_paint(&self) -> bool {
            true
        }

        fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
            self.wake = Some(wake.clone());
            self.host.set_wakeup_notifier(wake);
            self.retained.mark(Dirty::TICK);
        }

        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> iron_engine_core::layout::NodeId {
            self.strings = ctx.strings();
            if let Some(reduced) = engine.reduced_motion {
                self.reduced_motion = reduced;
            }
            // The options' style by state. The popup is taken mutably (which
            // drops its placed copy) only when the answer can change.
            let ctx_styled = ctx.styled_states.contains(StyleSlot::MenuItem)
                || !self.host.popup().style.states.is_empty();
            if ctx_styled != self.host.popup().rows.is_styled() {
                let panel = self.host.popup_mut();
                let style = panel.style;
                panel.rows.sync(StyleSlot::MenuItem, &style, ctx);
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            }
            // The node is the field's. What its layout reads beyond `ctx` (value,
            // disabled state, label, icons...) changes through `handle_event` and
            // `tick`, which mark `LAYOUT`; the key repeats the cheap part of it.
            let field = self.host.anchor();
            let key = iron_engine_core::layout::layout_key(&(
                &field.value(),
                field.is_disabled(),
                field.is_readonly(),
                field.is_focused(),
                self.loading.is_loading(),
            ));
            let style = iron_engine_core::css::flexbox::FlexDivStyle::default();
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
            let start = engine.slot_cursor();
            let node = self.host.laid_out(engine, ctx);
            self.retained.record(engine, start, node, ctx, &style, key)
        }

        fn overlay_uses_window_viewport(&self) -> bool {
            true
        }

        fn set_reduced_motion(&mut self, reduced: bool) {
            self.reduced_motion = reduced;
            self.host.set_reduced_motion(reduced);
            self.retained.mark(Dirty::TICK | Dirty::PAINT);
        }

        /// The loading spinner, in the icon of the field's trailing area.
        fn render_overlay(
            &self,
            rect: LayoutRect,
            clip: LayoutRect,
            theme: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            if self.loading.is_loading() {
                let area = self.field().trailing_rect(rect);
                let spinner = self.host.popup().sizes().spinner;
                let icon = LayoutRect::new(
                    area.x + (area.width - spinner) * 0.5,
                    area.y + (area.height - spinner) * 0.5,
                    spinner,
                    spinner,
                );
                self.loading
                    .paint(icon, theme.scheme().primary, clip.intersect(rect), out);
            }
            self.host.render_overlay(rect, clip, theme, out);
        }

        fn tick(&mut self, dt: f32) -> bool {
            let before = self.field_shape();
            let mut changed = self.drain_inbox();
            let mut waiting = false;
            if let Some(pending) = &self.pending {
                if Clock::current().now().saturating_sub(pending.since) >= self.delay {
                    self.fire();
                    changed = true;
                } else {
                    waiting = !pending.armed;
                }
            }
            // Without a wakeup the answer can only be seen by polling.
            if self.loading.is_loading() && self.wake.is_none() {
                waiting = true;
            }
            let spinning = self.loading.tick(dt, self.reduced_motion);
            // The host also advances the style by state of the options.
            let host = self.host.tick(dt);
            let active = changed || waiting || spinning || host;
            if before != self.field_shape() {
                // A bound source changed the text or the disabled state.
                self.retained
                    .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            } else if active {
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            }
            active
        }

        /// Marks what the event changed (it marked layout, paint and
        /// text on every event, a pointer move too): the layout when what the
        /// layout reads changed, the paint when what is drawn changed or the
        /// event was taken.
        fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
            let (laid, painted) = self.event_keys();
            let response = self.route_event(event, rect);
            let (laid_now, painted_now) = self.event_keys();
            if laid_now != laid {
                self.retained
                    .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
            } else if painted_now != painted || response != EventResponse::Ignored {
                self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            }
            response
        }

        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            let mut node = self.field().accessibility_node(rect)?;
            node.role = AccessibilityRole::ComboBox;
            node.value = Some(self.text().to_owned());
            let open = self.host.is_open();
            node = node
                .with_has_popup(AccessibleHasPopup::ListBox)
                .with_expanded(open);
            if open {
                node.active_descendant = self.highlighted().and_then(|h| self.option_id(h));
                // The combobox controls its list (`aria-controls`).
                node.controls = vec![self.listbox_id];
            }
            // Busy while a query waits for its answer.
            if self.loading.is_loading() && node.description.is_none() {
                node = node.with_description(Some(self.strings.loading_suggestions.to_owned()));
            }
            Some(self.loading.annotate(node))
        }

        fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
            let mut nodes = self.field().virtual_accessibility_nodes(rect);
            if !self.host.is_open() {
                return nodes;
            }
            let anchor = self.host.event_anchor(rect);
            // The placed panel by reference, not a copy of every
            // suggestion. A `ListBox` under the combobox that holds the
            // options (nested in it, the APG pattern), and only the rows in
            // the panel's window (the others lay outside it); their position
            // still counts every suggestion.
            self.host
                .with_placed(anchor, self.host.viewport(), |panel| {
                    let n = panel.items.len();
                    let shown = panel.first..(panel.first + panel.visible_rows()).min(n);
                    let listbox = AccessibleNode::new(
                        self.listbox_id,
                        AccessibilityRole::ListBox,
                        panel.rect(),
                    )
                    .with_label(self.field().label().to_owned());
                    let start = nodes.len();
                    for i in shown {
                        let (Some(id), Some(item)) = (self.option_id(i), panel.items.get(i))
                        else {
                            continue;
                        };
                        nodes.push(
                            AccessibleNode::new(
                                id,
                                AccessibilityRole::ListBoxOption,
                                panel.row_rect(i),
                            )
                            .with_label(item.label.clone())
                            .with_selected(panel.highlighted == Some(i))
                            .with_position(i + 1, n)
                            .with_virtual_parent(self.listbox_id),
                        );
                    }
                    nodes.insert(start, listbox);
                });
            nodes
        }
    }
}

impl Md3Autocomplete {
    /// What the layout reads (the key of `layout` and the field's
    /// own layout key) and what is drawn beyond it (the field's paint key,
    /// the list and its highlight), as hashes: nothing is copied per event.
    fn event_keys(&self) -> (u64, u64) {
        let field = self.field();
        let (field_laid, field_painted) = field.retained_keys();
        let laid = iron_engine_core::layout::layout_key(&(
            field_laid,
            &field.value(),
            field.is_disabled(),
            field.is_readonly(),
            field.is_focused(),
            self.loading.is_loading(),
        ));
        let popup = self.host.popup();
        let painted = iron_engine_core::layout::layout_key(&(
            field_painted,
            self.host.is_open(),
            popup.highlighted,
            popup.items.len(),
        ));
        (laid, painted)
    }

    /// Event handling (see `Widget::handle_event`, which marks).
    fn route_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let disabled = self.field().is_disabled() || self.field().is_readonly();
        // A screen reader acts on a suggestion (its virtual option node):
        // Click accepts it, Focus highlights it.
        if let DomEventKind::AccessibilityItem { target, activate } = event.kind {
            let Some(index) = self.option_ids.iter().position(|id| *id == target) else {
                return EventResponse::Ignored;
            };
            if disabled || !self.host.is_open() || index >= self.host.popup().items.len() {
                return EventResponse::Ignored;
            }
            if activate {
                self.accept(index);
            } else {
                self.host.popup_mut().highlighted = Some(index);
            }
            return EventResponse::Consumed;
        }
        match event.kind {
            DomEventKind::Focus => self.host.set_focused(true),
            DomEventKind::Blur => {
                self.host.set_focused(false);
                self.close();
            }
            _ => {}
        }
        let anchor = self.host.event_anchor(rect);
        if !disabled && self.field().is_focused() && self.field().preedit_text().is_none() {
            if let DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt,
                ..
            } = event.kind
            {
                if let Some(code) = KeyCode::from_vk(key_code) {
                    if let Some(response) = self.handle_key(code, alt) {
                        return response;
                    }
                }
            }
        }
        if self.host.is_open()
            && matches!(
                event.kind,
                DomEventKind::PointerDown { .. }
                    | DomEventKind::Click
                    | DomEventKind::PointerMove { .. }
                    | DomEventKind::Wheel { .. }
            )
        {
            let response = self.host.route_event(event, rect);
            // Read first; `popup_mut` drops the placement the host
            // just made for the paint that follows.
            if self.host.popup().chosen.is_some() {
                if let Some(row) = self.host.popup_mut().chosen.take() {
                    self.accept(row);
                    return EventResponse::Consumed;
                }
            }
            if !self.host.is_open() {
                self.close();
            }
            let in_field = anchor.contains_point(event.client_x, event.client_y);
            if !(in_field && response == EventResponse::Ignored) {
                return response;
            }
        }
        // A hash of the text, not a copy of it per event.
        let before = iron_engine_core::layout::layout_key(&self.field().value());
        let response = self.host.anchor_mut().handle_event(event, anchor);
        if iron_engine_core::layout::layout_key(&self.field().value()) != before && !disabled {
            self.text_changed();
        }
        response
    }
}

#[cfg(test)]
mod ownership_tests {
    use super::*;

    /// A new query cancels the work the previous one left in the queue.
    #[test]
    fn a_new_query_cancels_the_previous_work() {
        let mut field = Md3Autocomplete::new("City");
        let previous = field.scope.token();
        field.cancel_query();
        assert!(previous.is_cancelled());
        assert!(!field.scope.token().is_cancelled(), "new work still runs");
    }
}
