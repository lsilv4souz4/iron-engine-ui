use iron_engine_core::core::anchored::{AnchorSide, Anchored};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::NodeId;

use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::popup_host::{PopupContent, PopupHost};

/// Height of the closed select (its header). Composes with everything
/// else of the select and may gain other values without breaking users
/// (`#[non_exhaustive]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum SelectDensity {
    /// Material 3 field height (56 dp).
    #[default]
    Standard,
    /// 40 dp, the height of the buttons and icon buttons beside it in a
    /// toolbar. The open list keeps its rows.
    Compact,
}

impl SelectDensity {
    /// Base height of the header and its vertical padding, in dp.
    fn header_base(self) -> (f32, f32) {
        match self {
            Self::Standard => (56.0, 18.0),
            Self::Compact => (40.0, 8.0),
        }
    }
}

/// Select menu integrated with the Top Layer.
///
/// ComboBox role with virtual ListBoxOption options when
/// open; the arrow keys only move the highlight (`highlighted_index`), Enter/Space or
/// a click confirm (calling `on_change`), and Esc closes without changing the selection.
pub struct Md3Select {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// The layout direction of the last layout (in RTL the arrow is
    /// at the left and the texts start at the right).
    rtl: bool,
    // What the select draws is private, read through getters and
    // changed through setters that mark: layout and paint are retained by
    // marks alone (they were compared through a key hashing the label and
    // every option on every query of `layout_clean`).
    disabled: bool,
    /// Widget identifier.
    pub id: WidgetId,
    label: String,
    /// Anchor of the option list (the list holds the options, the selection,
    /// the highlight and the open state).
    host: PopupHost<SelectAnchor, SelectList>,
    /// Called with the index confirmed by the user (not on programmatic changes).
    pub on_change: Option<std::rc::Rc<dyn Fn(usize)>>,
    /// Accessible description of the combobox.
    accessible_description: Option<String>,
    /// Accessible name read instead of the visible label (IMM-V6: a mixer
    /// column shows "Insert 1" and is named "Insert 1 of the Music track").
    accessible_label: Option<String>,
    is_focused: bool,
    option_ids: Vec<WidgetId>,
    strings: &'static UiStrings,
    /// Search text whose matches are marked in the label.
    search: Option<iron_engine_core::core::graph::Signal<String>>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    /// Header height ([`with_density`](Self::with_density)).
    density: SelectDensity,
    /// Explicit changes over the theme's `Select` and `SelectList` slots.
    style: crate::widget_kit::style::StyleOverride,
    retained: Retained,
}

impl std::fmt::Debug for Md3Select {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Select")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("selected_index", &self.selected_index())
            .field("highlighted_index", &self.highlighted_index())
            .field("options", &self.options())
            .field("is_open", &self.is_open())
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Clone for Md3Select {
    fn clone(&self) -> Self {
        let mut host = PopupHost::new(self.host.anchor().clone(), self.host.popup().clone());
        host.set_focused(self.is_focused);
        Self {
            metrics: self.metrics,
            rtl: self.rtl,
            disabled: self.disabled,
            id: self.id,
            label: self.label.clone(),
            host,
            on_change: self.on_change.clone(),
            accessible_description: self.accessible_description.clone(),
            accessible_label: self.accessible_label.clone(),
            is_focused: self.is_focused,
            option_ids: self.option_ids.clone(),
            strings: self.strings,
            search: self.search,
            label_bind: self.label_bind.clone(),
            density: self.density,
            style: self.style,
            retained: Retained::new(),
        }
    }
}

impl PartialEq for Md3Select {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.disabled == other.disabled
            && self.label == other.label
            && self.selected_index() == other.selected_index()
            && self.options() == other.options()
            && self.is_open() == other.is_open()
            && self.highlighted_index() == other.highlighted_index()
            && self.is_focused == other.is_focused
            && self.density == other.density
            && self.accessible_label == other.accessible_label
            && self.style == other.style
    }
}

/// The anchor of the list for the [`PopupHost`]: the select draws its own
/// header, so this one only carries the identity the host reads.
#[derive(Debug, Clone)]
struct SelectAnchor {
    id: WidgetId,
    /// The accessible name, which the host names the select by when an app
    /// rebuilds it open under another id.
    label: String,
}

impl Widget for SelectAnchor {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        Some(
            iron_engine_core::core::accessibility::AccessibleNode::new(
                self.id,
                iron_engine_core::core::accessibility::AccessibilityRole::ComboBox,
                rect,
            )
            .with_label(self.label.clone()),
        )
    }
    fn layout(&mut self, engine: &mut LayoutEngine, _ctx: &CssContext) -> NodeId {
        engine.fallback_leaf_node()
    }
    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}

/// The open list: a floating surface on the overlay layer placed by the
/// [`PopupHost`] like a menu. It opens below the header and above it when
/// there is more room there; when neither side holds every option it takes
/// the side with more room and scrolls.
#[derive(Debug, Clone)]
struct SelectList {
    open: bool,
    options: Vec<String>,
    selected: Option<usize>,
    /// Index set while the list had no options; applied by `set_options`
    /// once it points at an option.
    pending: Option<usize>,
    highlighted: Option<usize>,
    /// The highlight must be brought into view at the next placement.
    follow: bool,
    /// Distance, in dp, the content is scrolled up.
    scroll: f32,
    /// Placed rectangle of the list.
    rect: LayoutRect,
    /// Top of each row inside the content, and the content height.
    tops: Vec<f32>,
    content: f32,
    metrics: iron_engine_core::core::metrics::UiMetrics,
    density: SelectDensity,
    rtl: bool,
    style: crate::widget_kit::style::StyleOverride,
    /// Option confirmed by a click or Enter, read by the owner.
    chosen: Option<usize>,
    surfaces: crate::widget_kit::glass_chrome::SurfaceMarks,
}

impl SelectList {
    fn new(options: Vec<String>) -> Self {
        Self {
            open: false,
            options,
            selected: None,
            pending: None,
            highlighted: None,
            follow: false,
            scroll: 0.0,
            rect: LayoutRect::default(),
            tops: Vec::new(),
            content: 0.0,
            metrics: Default::default(),
            density: SelectDensity::Standard,
            rtl: false,
            style: crate::widget_kit::style::StyleOverride::NONE,
            chosen: None,
            surfaces: Default::default(),
        }
    }

    /// Row heights at `width`, stored as tops; returns the content height.
    fn measure(&mut self, width: f32) -> f32 {
        self.tops.clear();
        let mut top = 0.0;
        for text in &self.options {
            self.tops.push(top);
            top += select_row_height(&self.metrics, text, width, false, self.density);
        }
        self.content = top;
        top
    }

    fn row_height(&self, index: usize) -> f32 {
        let end = self.tops.get(index + 1).copied().unwrap_or(self.content);
        end - self.tops.get(index).copied().unwrap_or(end)
    }

    /// The tallest height up to `room` that ends on a whole row, so a
    /// scrolling list does not open with its last visible option cut; `room`
    /// itself when not even the first row fits.
    fn whole_rows(&self, room: f32) -> f32 {
        let fitting = self
            .tops
            .iter()
            .skip(1)
            .chain(std::iter::once(&self.content))
            .copied()
            .take_while(|end| *end <= room)
            .last();
        fitting.unwrap_or(room)
    }

    fn max_scroll(&self) -> f32 {
        (self.content - self.rect.height).max(0.0)
    }

    /// Rectangle of row `index` (outside the list when scrolled away).
    fn row_rect(&self, index: usize) -> LayoutRect {
        LayoutRect::new(
            self.rect.x,
            self.rect.y + self.tops.get(index).copied().unwrap_or(0.0) - self.scroll,
            self.rect.width,
            self.row_height(index),
        )
    }

    /// Whether row `index` shows at least in part.
    fn row_visible(&self, index: usize) -> bool {
        let row = self.row_rect(index);
        row.height > 0.0
            && row.y < self.rect.y + self.rect.height
            && row.y + row.height > self.rect.y
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.rect.contains_point(x, y) {
            return None;
        }
        (0..self.options.len()).find(|&i| self.row_rect(i).contains_point(x, y))
    }

    /// Scrolls the least that brings the highlighted row fully into view.
    fn reveal(&mut self) {
        let Some(i) = self.highlighted.filter(|i| *i < self.tops.len()) else {
            return;
        };
        let Some(&top) = self.tops.get(i) else {
            return;
        };
        let bottom = top + self.row_height(i);
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + self.rect.height {
            self.scroll = bottom - self.rect.height;
        }
    }

    fn move_highlight(&mut self, index: usize) {
        self.highlighted = Some(index.min(self.options.len().saturating_sub(1)));
        self.follow = true;
    }

    /// Rows a page key moves: what the list shows, at least one.
    fn page(&self) -> usize {
        let average = if self.options.is_empty() {
            1.0
        } else {
            (self.content / self.options.len() as f32).max(1.0)
        };
        ((self.rect.height / average) as usize)
            .saturating_sub(1)
            .max(1)
    }
}

impl PopupContent for SelectList {
    fn is_open(&self) -> bool {
        self.open
    }
    fn set_open(&mut self, open: bool) {
        let open = open && !self.options.is_empty();
        if open && !self.open {
            self.highlighted = self.selected.filter(|i| *i < self.options.len());
            self.follow = true;
            self.scroll = 0.0;
        }
        if !open {
            self.highlighted = None;
            self.follow = false;
        }
        self.open = open;
    }
    fn place(&mut self, anchor: LayoutRect, viewport: LayoutRect) {
        let content = self.measure(anchor.width.max(1.0));
        // The room is measured in the area `resolve` will use, inside the
        // window margin.
        let usable = Anchored::usable_viewport(viewport);
        let (view_top, view_bottom) = if usable.height > 0.0 {
            (usable.y, usable.y + usable.height)
        } else {
            (f32::NEG_INFINITY, f32::INFINITY)
        };
        let gap = Anchored::COMBOBOX.offset;
        let below = (view_bottom - (anchor.y + anchor.height + gap)).max(0.0);
        let above = (anchor.y - gap - view_top).max(0.0);
        // Below when everything fits there, else above when it does, else
        // the side with more room, scrolling.
        let (side, height) = if content <= below {
            (AnchorSide::Bottom, content)
        } else if content <= above {
            (AnchorSide::Top, content)
        } else if below >= above {
            (AnchorSide::Bottom, self.whole_rows(below))
        } else {
            (AnchorSide::Top, self.whole_rows(above))
        };
        let placement = Anchored::COMBOBOX
            .with_side(side)
            .with_max_height(Some(height))
            .resolve(anchor, (anchor.width, height), viewport, self.rtl);
        self.rect = placement.rect;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        if self.follow {
            self.reveal();
            self.follow = false;
        }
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
        let list_clip = clip.intersect(self.rect);
        let r = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::SelectList,
            &self.style,
            self.rect.height,
        );
        self.surfaces.begin(out.len());
        self.surfaces.mark(out.len());
        out.push(crate::widget_kit::style::paint_surface(
            theme, &r, self.rect, list_clip, 1.0,
        ));
        if let Some(row) = self
            .selected
            .filter(|i| *i < self.options.len() && self.row_visible(*i))
        {
            out.push(GpuPrimitiveInstance {
                bounds: self.row_rect(row).to_array(),
                clip_bounds: list_clip.to_array(),
                bg_color: s.secondary_container.to_linear_f32_rgba(),
                ..Default::default()
            });
        }
        // Keyboard highlight: on_surface state layer at 10 % (focus).
        if let Some(row) = self
            .highlighted
            .filter(|i| *i < self.options.len() && self.row_visible(*i))
        {
            let mut color = s.on_surface.to_linear_f32_rgba();
            color[3] *= theme.state_layers().focus;
            out.push(GpuPrimitiveInstance {
                bounds: self.row_rect(row).to_array(),
                clip_bounds: list_clip.to_array(),
                bg_color: color,
                ..Default::default()
            });
        }
    }
    fn render_popup_text(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let foreground = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::SelectList,
            &self.style,
            self.rect.height,
        )
        .on_fill
        .to_linear_f32_rgba();
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        let list_clip = clip.intersect(self.rect);
        for (i, option) in self.options.iter().enumerate() {
            if !self.row_visible(i) {
                continue;
            }
            let row = self.row_rect(i);
            let lines = iron_engine_core::text::layout::wrap_lines_weighted(
                option,
                style.size,
                style.weight,
                (row.width - 32.0).max(1.0),
            );
            let top = row.y + (row.height - lines.len() as f32 * style.line_height) * 0.5;
            let text_clip = list_clip.intersect(row).intersect(LayoutRect::new(
                row.x + 16.0,
                row.y,
                (row.width - 32.0).max(0.0),
                row.height,
            ));
            for (n, line) in lines.into_iter().enumerate() {
                let width =
                    iron_engine_core::text::layout::TextLayout::shape_styled(&line, &style).width;
                let x = if self.rtl {
                    row.x + row.width - 16.0 - width
                } else {
                    row.x + 16.0
                };
                out.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                    line,
                    x,
                    top + (n as f32 + 0.5) * style.line_height + style.size as f32 * (3.0 / 7.0),
                    &style,
                    foreground,
                    text_clip.to_array(),
                ));
            }
        }
    }
    fn popup_surfaces(&self, into: &crate::widget_kit::glass_chrome::SurfaceMarks) {
        into.absorb(&self.surfaces);
    }
    fn handle_popup_event(&mut self, event: &DomEvent) -> EventResponse {
        let (x, y) = (event.client_x, event.client_y);
        let last = self.options.len().saturating_sub(1);
        match event.kind {
            DomEventKind::PointerDown { .. } if self.rect.contains_point(x, y) => {
                EventResponse::Consumed
            }
            // The wheel scrolls the list, a wheel step being the same dp the
            // menu moves.
            DomEventKind::Wheel { delta_y, .. }
                if delta_y.is_finite() && self.rect.contains_point(x, y) =>
            {
                self.scroll = (self.scroll - delta_y).clamp(0.0, self.max_scroll());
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
            DomEventKind::KeyDown { key_code, .. } if !self.options.is_empty() => {
                let from = self.highlighted.filter(|i| *i <= last);
                let next = match key_code {
                    vk::ArrowDown => Some(from.map_or(0, |i| (i + 1).min(last))),
                    vk::ArrowUp => Some(from.map_or(last, |i| i.saturating_sub(1))),
                    vk::Home => Some(0),
                    vk::End => Some(last),
                    vk::PageDown => Some(from.map_or(0, |i| (i + self.page()).min(last))),
                    vk::PageUp => Some(from.map_or(last, |i| i.saturating_sub(self.page()))),
                    _ => None,
                };
                if let Some(index) = next {
                    self.move_highlight(index);
                    return EventResponse::Consumed;
                }
                if crate::widget_kit::expressive_support::activation_key(event).is_key() {
                    // A held Enter or Space opens the list once; its repeats
                    // do not commit the highlighted option.
                    if !crate::widget_kit::expressive_support::is_activation_repeat(event) {
                        match self.highlighted {
                            Some(index) => self.chosen = Some(index),
                            None => self.set_open(false),
                        }
                    }
                    return EventResponse::Consumed;
                }
                EventResponse::Ignored
            }
            _ => EventResponse::Ignored,
        }
    }
    fn set_ui_metrics(&mut self, metrics: iron_engine_core::core::metrics::UiMetrics) {
        self.metrics = metrics;
    }
}

/// Height of one row (header or option) of the select for the given width.
fn select_row_height(
    metrics: &iron_engine_core::core::metrics::UiMetrics,
    text: &str,
    width: f32,
    header: bool,
    density: SelectDensity,
) -> f32 {
    let pad = if header { 56.0 } else { 32.0 };
    let role = if header {
        TypeRole::BodyLarge
    } else {
        TypeRole::LabelLarge
    };
    let style = metrics.type_style(role);
    let lines = iron_engine_core::text::layout::wrap_lines_weighted(
        text,
        style.size,
        style.weight,
        (width - pad).max(1.0),
    )
    .len()
    .max(1);
    let (base, padding) = if header {
        density.header_base()
    } else {
        (40.0, 10.0)
    };
    // `row_height` scales the line height it gets by the text scale: give
    // it the role's standard line height, not the resolved one (already
    // scaled), or the row grows twice (IMM-V9: 112 dp for a compact row
    // of one line at 200 %, instead of 64).
    let standard_line = role.token(metrics.typography()).line_height;
    metrics
        .row_height(base, standard_line, padding)
        .max(lines as f32 * style.line_height + 2.0 * metrics.padding(padding))
}

impl Md3Select {
    /// Creates a select with the given label and options.
    pub fn new(
        label: impl Into<String>,
        options: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let id = WidgetId::next();
        Self {
            metrics: Default::default(),
            rtl: false,
            disabled: false,
            id,
            label: label.into(),
            host: PopupHost::new(
                SelectAnchor {
                    id,
                    label: String::new(),
                },
                SelectList::new(options.into_iter().map(Into::into).collect()),
            ),
            on_change: None,
            accessible_description: None,
            accessible_label: None,
            is_focused: false,
            option_ids: Vec::new(),
            strings: UiStrings::of(Locale::default()),
            search: None,
            label_bind: None,
            density: SelectDensity::Standard,
            style: crate::widget_kit::style::StyleOverride::NONE,
            retained: Retained::new(),
        }
    }

    /// Height of the closed select: [`SelectDensity::Compact`] is 40 dp,
    /// to sit in a toolbar with buttons of that height.
    /// ```
    /// use iron_controls::inputs::{Md3Select, SelectDensity};
    ///
    /// let ratio = Md3Select::new("Ratio", ["16:9", "9:16"]).with_density(SelectDensity::Compact);
    /// assert_eq!(ratio.density(), SelectDensity::Compact);
    /// ```
    pub fn with_density(mut self, density: SelectDensity) -> Self {
        self.set_density(density);
        self
    }

    /// Changes the density and marks the select for layout, but only if
    /// it changed.
    pub fn set_density(&mut self, density: SelectDensity) {
        if self.density != density {
            self.density = density;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Height of the closed select.
    pub fn density(&self) -> SelectDensity {
        self.density
    }

    with_id_builder!();

    /// Marks the matches of `query` in the label (the settings page
    /// search). The select paints every frame, so a new query needs no mark.
    pub fn with_search_highlight(
        mut self,
        query: iron_engine_core::core::graph::Signal<String>,
    ) -> Self {
        self.search = Some(query);
        self
    }

    fn header_rect(&self, rect: LayoutRect) -> LayoutRect {
        LayoutRect::new(rect.x, rect.y, rect.width, self.header_height(rect.width))
    }

    /// Clip of the header text (the row minus the arrow).
    fn header_clip(&self, header: LayoutRect, clip: LayoutRect) -> LayoutRect {
        let width = (header.width - 56.0).max(0.0);
        header.intersect(clip).intersect(LayoutRect::new(
            self.mirror(header, header.x + 16.0, width),
            header.y,
            width,
            header.height,
        ))
    }

    /// The left edge of a box of `width` placed at `x` (left to
    /// right) in `rect`, mirrored in RTL; `x` itself in LTR.
    fn mirror(&self, rect: LayoutRect, x: f32, width: f32) -> f32 {
        if self.rtl {
            rect.x + rect.width - (x - rect.x) - width
        } else {
            x
        }
    }

    /// The x of a line of `text` 16 dp from the start edge of `row`
    /// (the right one in RTL).
    fn line_x(&self, row: LayoutRect, text: &str, style: &TypeStyle) -> f32 {
        if self.rtl {
            let width = iron_engine_core::text::layout::TextLayout::shape_styled(text, style).width;
            self.mirror(row, row.x + 16.0, width)
        } else {
            row.x + 16.0
        }
    }

    /// Search matches in the header text: inside the label only.
    fn header_marks(&self) -> Vec<std::ops::Range<usize>> {
        let label = self.label.len();
        crate::search_highlight::query_ranges(self.search, &self.label)
            .into_iter()
            .filter(|m| m.end <= label)
            .collect()
    }

    /// Visible lines of the header: (text, byte range, top) for the header
    /// box `header` and a type style.
    fn header_lines(
        &self,
        header: LayoutRect,
        style: &TypeStyle,
    ) -> Vec<(String, std::ops::Range<usize>, f32)> {
        let text = self.header_text();
        let ranges = iron_engine_core::text::layout::wrap_line_ranges_weighted(
            &text,
            style.size,
            style.weight,
            (header.width - 56.0).max(1.0),
        );
        let top = header.y + (header.height - ranges.len() as f32 * style.line_height) * 0.5;
        ranges
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    text.get(r.clone()).unwrap_or_default().to_owned(),
                    r.clone(),
                    top + i as f32 * style.line_height,
                )
            })
            .collect()
    }

    /// Sets the callback fired with the newly selected index.
    pub fn with_on_change(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_change = Some(std::rc::Rc::new(callback));
        self
    }

    /// Label of the select.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Option labels.
    pub fn options(&self) -> &[String] {
        &self.host.popup().options
    }

    /// Index of the selected option, if any.
    pub fn selected_index(&self) -> Option<usize> {
        self.host.popup().selected
    }

    /// Whether the option list is open.
    pub fn is_open(&self) -> bool {
        self.host.is_open()
    }

    /// Whether the select is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Opens or closes the option list without choosing anything (a
    /// disabled or empty select stays closed).
    pub fn set_open(&mut self, open: bool) {
        if open == self.is_open() {
            return;
        }
        if !open {
            self.close();
        } else if !self.disabled && !self.options().is_empty() {
            self.open();
        }
    }

    /// Option highlighted by the keyboard while the menu is open (not confirmed).
    pub fn highlighted_index(&self) -> Option<usize> {
        self.host.popup().highlighted
    }

    /// Stable ID of the accessible node of option `index`, once it has been materialized.
    pub fn option_id(&self, index: usize) -> Option<WidgetId> {
        self.option_ids.get(index).copied()
    }

    fn header_text(&self) -> String {
        format!(
            "{}: {}",
            self.label,
            self.selected_text()
                .unwrap_or(self.strings.select_placeholder)
        )
    }
    fn row_height(&self, text: &str, width: f32, header: bool) -> f32 {
        select_row_height(&self.metrics, text, width, header, self.density)
    }
    fn header_height(&self, width: f32) -> f32 {
        self.row_height(&self.header_text(), width, true)
    }
    /// Text of the selected option, if any.
    pub fn selected_text(&self) -> Option<&str> {
        let list = self.host.popup();
        list.selected
            .and_then(|i| list.options.get(i).map(|s| s.as_str()))
    }
    with_disabled_builder!(
        /// Sets whether the select is disabled.
        field disabled
    );
    /// Changes the field label.
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Changes the field label (builder): a fixed text or a signal the
    /// select follows.
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.set_label(label);
        self.label_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT,
            )
        });
        self
    }

    /// Accessible description, read after the name (for example the
    /// supporting text of a settings row). Not painted.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        let description = description.into();
        self.accessible_description = (!description.is_empty()).then_some(description);
        self
    }

    style_override_builders!();

    /// The slot that paints the body now: the open list is a floating
    /// surface like a menu, so the ring and the text follow it too.
    fn style_slot(&self) -> md3_design::app_style::StyleSlot {
        md3_design::app_style::StyleSlot::Select
    }

    /// Accessible name read instead of the visible label, for the screen
    /// reader, the MCP and the inspector (for example when the visible label
    /// is a short column name). The visible label does not change; an empty
    /// name reads the visible label.
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.set_accessible_label(Some(label.into()));
        self
    }

    /// Replaces the accessible name (`None` reads the visible label again).
    pub fn set_accessible_label(&mut self, label: Option<String>) {
        let label = label.filter(|l| !l.is_empty());
        if self.accessible_label != label {
            self.accessible_label = label;
            // Not drawn: only the accessibility tree reads it.
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// The accessible name: the accessible label when set, else the
    /// visible label.
    pub fn accessible_label(&self) -> &str {
        self.accessible_label.as_deref().unwrap_or(&self.label)
    }

    /// Enables or disables the field.
    pub fn set_disabled(&mut self, disabled: bool) {
        self.disabled = disabled;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Changes the options; a selected index outside the new list is cleared.
    /// An index set by [`set_selected_index`](Self::set_selected_index) before
    /// any option existed is applied here as soon as it points at one.
    pub fn set_options(&mut self, options: impl IntoIterator<Item = impl Into<String>>) {
        let list = self.host.popup_mut();
        list.options = options.into_iter().map(Into::into).collect();
        if list.selected.is_some_and(|i| i >= list.options.len()) {
            list.selected = None;
        }
        if list.highlighted.is_some_and(|i| i >= list.options.len()) {
            list.highlighted = None;
        }
        if list.options.is_empty() {
            PopupContent::set_open(list, false);
        }
        if let Some(pending) = list.pending.filter(|i| *i < list.options.len()) {
            list.selected = Some(pending);
            list.pending = None;
        }
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Changes the options (builder).
    pub fn with_options(mut self, options: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.set_options(options);
        self
    }

    /// Selects the option at `index` (`None` clears the selection).
    ///
    /// An index outside a non-empty list is rejected without changing the
    /// current value. While the list has no options yet, a `Some` index is
    /// kept as pending instead: [`set_options`](Self::set_options) applies it
    /// once the list has that option, so the order of the two calls does not
    /// matter. [`selected_index`](Self::selected_index) stays `None` until
    /// then. Any later call to this method replaces the pending index.
    pub fn set_selected_index(&mut self, index: Option<usize>) -> Result<(), &'static str> {
        let list = self.host.popup_mut();
        if list.options.is_empty() && index.is_some() {
            list.pending = index;
            list.selected = None;
            return Ok(());
        }
        if index.is_some_and(|index| index >= list.options.len()) {
            return Err("Select index outside options");
        }
        list.pending = None;
        list.selected = index;
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        Ok(())
    }

    /// Layout style of the widget.
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::row()
            .with_height(CssValue::Auto)
            .with_padding(0.0, 16.0, 0.0, 16.0)
    }

    fn open(&mut self) {
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT | Dirty::TICK);
        self.sync_anchor();
        self.host.open();
    }
    fn close(&mut self) {
        if self.host.is_open() {
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT | Dirty::TICK);
        }
        self.host.close();
    }
    /// Keeps the host's anchor on this select's id (`with_id` may have
    /// changed it).
    fn sync_anchor(&mut self) {
        let anchor = self.host.anchor();
        if anchor.id != self.id || anchor.label != self.accessible_label() {
            let (id, label) = (self.id, self.accessible_label().to_owned());
            let anchor = self.host.anchor_mut();
            anchor.id = id;
            anchor.label = label;
        }
    }
    /// Confirms the option: updates the selection, closes, and notifies `on_change`.
    fn commit(&mut self, index: usize) {
        if index >= self.options().len() {
            return;
        }
        self.host.popup_mut().selected = Some(index);
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.close();
        if let Some(callback) = &self.on_change {
            callback(index);
        }
    }
    /// Stable IDs per position; only grows/shrinks when the count changes.
    fn sync_option_ids(&mut self) {
        let len = self.options().len();
        self.option_ids.truncate(len);
        while self.option_ids.len() < len {
            self.option_ids.push(WidgetId::next());
        }
    }
    /// Pushes what the list reads from the select (metrics, direction,
    /// density, style) when it changed.
    fn sync_list(&mut self) {
        let list = self.host.popup();
        if list.metrics != self.metrics
            || list.rtl != self.rtl
            || list.density != self.density
            || list.style != self.style
        {
            let (metrics, rtl, density, style) = (self.metrics, self.rtl, self.density, self.style);
            let list = self.host.popup_mut();
            list.metrics = metrics;
            list.rtl = rtl;
            list.density = density;
            list.style = style;
        }
    }
    /// What an event may change and the select paints, as one value.
    fn event_state(&self) -> (bool, Option<usize>, Option<usize>, bool, bool, u32) {
        (
            self.host.is_open(),
            self.selected_index(),
            self.highlighted_index(),
            self.is_focused,
            self.disabled,
            self.host.popup().scroll.to_bits(),
        )
    }
}

impl Widget for Md3Select {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && !self.host.reveal_pending()
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
    }
    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.set_label(label);
        }
        let fading = self.host.tick_reveal(dt);
        if fading {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        fading
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.host.set_reveal_reduced_motion(reduced);
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        crate::widget_kit::style::focus_ring(theme, rect, self.style_slot(), &self.style)
    }

    fn has_open_popup(&self) -> bool {
        self.host.is_open()
    }
    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        !self.disabled && !self.options().is_empty()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.sync_anchor();
        // New metrics, strings or direction are a repaint: the paint is
        // retained.
        if self.metrics != ctx.ui_metrics
            || !std::ptr::eq(self.strings, ctx.strings())
            || self.rtl != ctx.is_rtl()
        {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.rtl = ctx.is_rtl();
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        self.sync_option_ids();
        self.sync_list();
        // A rebuild of an open select with the same id opens again. The list
        // is on the overlay: the box is always the header.
        self.host.layout_popup(engine, ctx);
        if self.disabled || self.options().is_empty() {
            self.close();
        }
        let mut style = self.flex_style();
        style.flex_shrink = 0.0;
        style.padding_left = CssValue::Dp(0.0);
        style.padding_right = CssValue::Dp(0.0);
        let metrics = self.metrics;
        let header = self.header_text();
        let density = self.density;
        // Key = everything the closure captures (metrics stay with the engine).
        let key = iron_engine_core::layout::layout_key(&(&header, density));
        // Header text (label, selection, placeholder) and density are the
        // whole input beside `style` and `ctx`, and they are all in `key`.
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_keyed_height_node(&style, ctx, key, || {
                move |width| select_row_height(&metrics, &header, width, true, density)
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let r =
            crate::widget_kit::style::resolve(theme, self.style_slot(), &self.style, rect.height);
        let mut body =
            crate::widget_kit::style::paint_surface(theme, &r, rect, clip.intersect(rect), 1.0);
        if self.is_focused {
            let indicator = theme.focus_indicator();
            body.border_color = indicator.color(s.primary).to_linear_f32_rgba();
            body.notch_data[2] = indicator.width;
        }
        out.push(body);
        // Search matches in the label.
        let marks = self.header_marks();
        if !marks.is_empty() {
            let style = self.metrics.type_style(TypeRole::BodyLarge);
            let header = self.header_rect(rect);
            let (background, _) = crate::search_highlight::mark_colors(theme);
            let clip = self.header_clip(header, clip).to_array();
            for (line, range, top) in self.header_lines(header, &style) {
                let rel = crate::search_highlight::line_marks(&marks, range);
                crate::search_highlight::push_mark_boxes(
                    out,
                    &line,
                    &rel,
                    self.line_x(header, &line, &style),
                    top,
                    style.line_height,
                    &style,
                    clip,
                    background,
                );
            }
        }
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        // The text reads over the fill that is painted (the theme or the
        // instance may have changed it).
        let foreground =
            crate::widget_kit::style::resolve(theme, self.style_slot(), &self.style, rect.height)
                .on_fill;
        let color = if self.disabled {
            foreground.with_alpha(97)
        } else {
            foreground
        }
        .to_linear_f32_rgba();
        let clip = clip.intersect(rect).to_array();
        out.push(iron_engine_core::core::widget::TextDrawCommand::icon(
            if self.host.is_open() {
                md3_icons::Md3IconPaths::ARROW_DROP_UP
            } else {
                md3_icons::Md3IconPaths::ARROW_DROP_DOWN
            },
            // At the end edge (the left in RTL).
            self.mirror(rect, rect.x + (rect.width - 36.0).max(0.0), 24.0),
            rect.y + (self.header_height(rect.width) - 24.0) * 0.5,
            24,
            color,
            clip,
        ));
        let header = self.header_rect(rect);
        let header_style = self.metrics.type_style(TypeRole::BodyLarge);
        // Header "label: value", with the search matches of the label
        // as runs of their own.
        let marks = self.header_marks();
        let (_, marked) = crate::search_highlight::mark_colors(theme);
        let header_clip = self
            .header_clip(header, LayoutRect::new(clip[0], clip[1], clip[2], clip[3]))
            .to_array();
        for (line, range, top) in self.header_lines(header, &header_style) {
            let rel = crate::search_highlight::line_marks(&marks, range);
            crate::search_highlight::push_marked_runs(
                out,
                &line,
                &rel,
                self.line_x(header, &line, &header_style),
                top + 0.5 * header_style.line_height + header_style.size as f32 * (3.0 / 7.0),
                &header_style,
                color,
                marked,
                header_clip,
            );
        }
    }

    fn requires_ordered_paint(&self) -> bool {
        self.host.visible()
    }
    fn ordered_paint(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[iron_engine_core::core::widget::TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.host
            .ordered_popup_paint_themed(clip, theme, primitives, text, overlay, out);
    }
    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.host.paint_popup(rect, clip, theme, out);
    }
    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        self.host.paint_popup_text(rect, clip, theme, out);
    }
    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<iron_engine_core::core::interaction::WidgetHitBox>,
        _boxes: &mut std::collections::HashMap<WidgetId, LayoutRect>,
    ) {
        self.host.popup_hit_boxes(rect, clip, hits);
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let before = self.event_state();
        let response = self.handle_event_inner(event, rect);
        let after = self.event_state();
        if (before.0, before.1, before.4) != (after.0, after.1, after.4) {
            // Open state, selection (the header text) and disabled move the box.
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT | Dirty::TICK);
        } else if before != after {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        response
    }
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::ComboBox,
            rect,
        )
        .with_label(self.accessible_label())
        .with_value(self.selected_text().unwrap_or(self.strings.no_selection))
        .with_expanded(self.host.is_open())
        .with_description(self.accessible_description.clone())
        .with_disabled(self.disabled)
        .with_focusable(self.is_focusable())
        .with_focused(self.is_focused && self.is_focusable());
        if self.host.is_open() {
            node.active_descendant = self
                .highlighted_index()
                .and_then(|i| self.option_ids.get(i).copied());
        }
        Some(node)
    }
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        if !self.host.is_open() {
            return Vec::new();
        }
        let anchor = self.host.event_anchor(rect);
        // Only the options the list shows, cut to the list: the others lie
        // outside the window until the list scrolls. Their position still
        // counts every option.
        self.host.with_placed(anchor, self.host.viewport(), |list| {
            let count = list.options.len();
            list.options
                .iter()
                .zip(&self.option_ids)
                .enumerate()
                .filter(|(i, _)| list.row_visible(*i))
                .map(|(i, (label, id))| {
                    iron_engine_core::core::accessibility::AccessibleNode::new(
                        *id,
                        iron_engine_core::core::accessibility::AccessibilityRole::ListBoxOption,
                        list.row_rect(i).intersect(list.rect),
                    )
                    .with_label(label.clone())
                    .with_selected(list.selected == Some(i))
                    .with_position(i + 1, count)
                    .with_disabled(self.disabled)
                })
                .collect()
        })
    }
}

impl Md3Select {
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.sync_anchor();
        if self.disabled {
            self.close();
            self.is_focused = false;
            return EventResponse::Ignored;
        }
        match event.kind {
            DomEventKind::Focus => {
                self.is_focused = true;
                self.host.set_focused(true);
                return EventResponse::Handled;
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let Some(index) = self.option_ids.iter().position(|id| *id == target) else {
                    return EventResponse::Ignored;
                };
                if activate {
                    self.commit(index);
                } else {
                    let list = self.host.popup_mut();
                    list.move_highlight(index);
                    let anchor = self.host.event_anchor(rect);
                    self.host.place(anchor);
                }
                return EventResponse::Consumed;
            }
            DomEventKind::Blur => {
                let was = self.host.is_open() || self.is_focused;
                self.is_focused = false;
                self.host.set_focused(false);
                self.close();
                return if was {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                };
            }
            _ => {}
        }
        if self.options().is_empty() {
            return EventResponse::Ignored;
        }
        let anchor = self.host.event_anchor(rect);
        let key = match event.kind {
            DomEventKind::KeyDown { key_code, .. } => Some(key_code),
            _ => None,
        };
        if self.host.is_open() {
            // Header click: closes. The rest (clicks, wheel, keys, Escape)
            // is the list's, through the host.
            if matches!(event.kind, DomEventKind::Click)
                && anchor.contains_point(event.client_x, event.client_y)
            {
                self.close();
                return EventResponse::Consumed;
            }
            let response = self.host.route_event(event, rect);
            // Read first: `popup_mut` drops the placement the host just made
            // for the paint that follows.
            if let Some(index) = self.host.popup().chosen {
                self.host.popup_mut().chosen = None;
                self.commit(index);
                return EventResponse::Consumed;
            }
            return response;
        }
        match event.kind {
            DomEventKind::Click if anchor.contains_point(event.client_x, event.client_y) => {
                self.open();
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: vk::ArrowUp | vk::ArrowDown,
                ..
            } => {
                // Closed: opens from the current selection, the highlight on
                // the next (or last) option in that direction.
                let down = key == Some(vk::ArrowDown);
                let last = self.options().len() - 1;
                let from = self.selected_index().filter(|i| *i <= last);
                self.open();
                let target = match from {
                    Some(i) if down => (i + 1).min(last),
                    Some(i) => i.saturating_sub(1),
                    None if down => 0,
                    None => last,
                };
                self.host.popup_mut().move_highlight(target);
                let anchor = self.host.event_anchor(rect);
                self.host.place(anchor);
                EventResponse::Consumed
            }
            _ if crate::widget_kit::expressive_support::activation_key(event).is_key() => {
                // A held Enter or Space opens the list once; its repeats do
                // nothing.
                if !crate::widget_kit::expressive_support::is_activation_repeat(event) {
                    self.open();
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}
