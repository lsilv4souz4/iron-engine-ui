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
#[derive(Clone)]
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
    selected_index: Option<usize>,
    options: Vec<String>,
    is_open: bool,
    /// Called with the index confirmed by the user (not on programmatic changes).
    pub on_change: Option<std::rc::Rc<dyn Fn(usize)>>,
    /// Accessible description of the combobox.
    accessible_description: Option<String>,
    /// Accessible name read instead of the visible label (IMM-V6: a mixer
    /// column shows "Insert 1" and is named "Insert 1 of the Music track").
    accessible_label: Option<String>,
    highlighted_index: Option<usize>,
    is_focused: bool,
    /// Shared snapshot of the options for layout measurement: only
    /// rebuilt when `options` changes, instead of cloning the widget on every layout.
    measured_options: std::rc::Rc<[String]>,
    option_ids: Vec<WidgetId>,
    strings: &'static UiStrings,
    /// Open across the app's rebuild (`popup_carry`).
    carry: crate::widget_kit::popup_carry::OpenCarry,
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
            .field("selected_index", &self.selected_index)
            .field("highlighted_index", &self.highlighted_index)
            .field("options", &self.options)
            .field("is_open", &self.is_open)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Md3Select {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.disabled == other.disabled
            && self.label == other.label
            && self.selected_index == other.selected_index
            && self.options == other.options
            && self.is_open == other.is_open
            && self.highlighted_index == other.highlighted_index
            && self.is_focused == other.is_focused
            && self.density == other.density
            && self.accessible_label == other.accessible_label
            && self.style == other.style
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
        Self {
            metrics: Default::default(),
            rtl: false,
            disabled: false,
            id: WidgetId::next(),
            label: label.into(),
            selected_index: None,
            options: options.into_iter().map(Into::into).collect(),
            is_open: false,
            on_change: None,
            accessible_description: None,
            accessible_label: None,
            highlighted_index: None,
            is_focused: false,
            measured_options: std::rc::Rc::from(Vec::new()),
            option_ids: Vec::new(),
            strings: UiStrings::of(Locale::default()),
            carry: crate::widget_kit::popup_carry::OpenCarry::new("select"),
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
        &self.options
    }

    /// Index of the selected option, if any.
    pub fn selected_index(&self) -> Option<usize> {
        self.selected_index
    }

    /// Whether the option list is open.
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Whether the select is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Opens or closes the option list without choosing anything (a
    /// disabled or empty select stays closed).
    pub fn set_open(&mut self, open: bool) {
        if open == self.is_open {
            return;
        }
        if !open {
            self.close();
        } else if !self.disabled && !self.options.is_empty() {
            self.open();
        }
    }

    /// Option highlighted by the keyboard while the menu is open (not confirmed).
    pub fn highlighted_index(&self) -> Option<usize> {
        self.highlighted_index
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
    fn option_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let mut top = rect.y + self.header_height(rect.width);
        self.options
            .iter()
            .map(|text| {
                let h = self.row_height(text, rect.width, false);
                let r = LayoutRect::new(rect.x, top, rect.width, h);
                top += h;
                r
            })
            .collect()
    }
    /// Text of the selected option, if any.
    pub fn selected_text(&self) -> Option<&str> {
        self.selected_index
            .and_then(|i| self.options.get(i).map(|s| s.as_str()))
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
        if self.is_open {
            md3_design::app_style::StyleSlot::SelectList
        } else {
            md3_design::app_style::StyleSlot::Select
        }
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
    pub fn set_options(&mut self, options: impl IntoIterator<Item = impl Into<String>>) {
        self.options = options.into_iter().map(Into::into).collect();
        if self.selected_index.is_some_and(|i| i >= self.options.len()) {
            self.selected_index = None;
        }
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
    }

    /// Changes the options (builder).
    pub fn with_options(mut self, options: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.set_options(options);
        self
    }

    /// Invalid indices are rejected without changing the current model value.
    pub fn set_selected_index(&mut self, index: Option<usize>) -> Result<(), &'static str> {
        if index.is_some_and(|index| index >= self.options.len()) {
            return Err("Select index outside options");
        }
        self.selected_index = index;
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
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.is_open = true;
        self.highlighted_index = self.selected_index.filter(|i| *i < self.options.len());
        self.carry.note(self.id, true, || {
            self.accessible_label
                .as_deref()
                .unwrap_or(&self.label)
                .to_owned()
        });
    }
    fn close(&mut self) {
        if self.is_open || self.highlighted_index.is_some() {
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
        self.is_open = false;
        self.highlighted_index = None;
        self.carry.note(self.id, false, String::new);
    }
    /// Confirms the option: updates the selection, closes, and notifies `on_change`.
    fn commit(&mut self, index: usize) {
        if index >= self.options.len() {
            return;
        }
        self.selected_index = Some(index);
        self.retained
            .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        self.close();
        if let Some(callback) = &self.on_change {
            callback(index);
        }
    }
    /// Stable IDs per position; only grows/shrinks when the count changes.
    fn sync_option_ids(&mut self) {
        let len = self.options.len();
        self.option_ids.truncate(len);
        while self.option_ids.len() < len {
            self.option_ids.push(WidgetId::next());
        }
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
        !self.retained.flags().needs_tick()
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
    }
    fn tick(&mut self, _dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.set_label(label);
        }
        false
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        crate::widget_kit::style::focus_ring(theme, rect, self.style_slot(), &self.style)
    }

    fn has_open_popup(&self) -> bool {
        self.is_open
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        !self.disabled && !self.options.is_empty()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // A rebuild of an open select with the same id opens again.
        if self.carry.layout(self.id, self.is_open, || {
            self.accessible_label
                .as_deref()
                .unwrap_or(&self.label)
                .to_owned()
        }) && !self.disabled
            && !self.options.is_empty()
        {
            self.open();
        }
        if self.disabled || self.options.is_empty() {
            self.close();
        }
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
        // Opening/closing above (carry, disabled) already marked the widget.
        let mut style = self.flex_style();
        style.flex_shrink = 0.0;
        style.padding_left = CssValue::Dp(0.0);
        style.padding_right = CssValue::Dp(0.0);
        // No `self.clone()`: the Rc is only rebuilt when the options change.
        if self.measured_options[..] != self.options[..] {
            self.measured_options = std::rc::Rc::from(self.options.clone());
        }
        let metrics = self.metrics;
        let header = self.header_text();
        let open = self.is_open;
        let density = self.density;
        // Key = everything the closure captures (metrics stay with the engine).
        let key = iron_engine_core::layout::layout_key(&(
            &header,
            open,
            &self.measured_options[..],
            density,
        ));
        // Header text (label, selection, placeholder), open state and options are
        // the whole input beside `style` and `ctx`, and they are all in `key`.
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let options = &self.measured_options;
        let node = engine
            .create_keyed_height_node(&style, ctx, key, || {
                let options = options.clone();
                move |width| {
                    select_row_height(&metrics, &header, width, true, density)
                        + if open {
                            options
                                .iter()
                                .map(|s| select_row_height(&metrics, s, width, false, density))
                                .sum::<f32>()
                        } else {
                            0.0
                        }
                }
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
        // Open, the body is the list: a floating surface like a menu.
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
        if self.is_open {
            let rows = self.option_rects(rect);
            if let Some(row) = self
                .selected_index
                .filter(|i| *i < self.options.len())
                .and_then(|i| rows.get(i))
            {
                out.push(GpuPrimitiveInstance {
                    bounds: row.to_array(),
                    clip_bounds: clip.intersect(rect).to_array(),
                    bg_color: s.secondary_container.to_linear_f32_rgba(),
                    ..Default::default()
                });
            }
            // Keyboard highlight: on_surface state layer at 10 % (focus).
            if let Some(row) = self
                .highlighted_index
                .filter(|i| *i < self.options.len())
                .and_then(|i| rows.get(i))
            {
                let mut color = s.on_surface.to_linear_f32_rgba();
                color[3] *= theme.state_layers().focus;
                out.push(GpuPrimitiveInstance {
                    bounds: row.to_array(),
                    clip_bounds: clip.intersect(rect).to_array(),
                    bg_color: color,
                    ..Default::default()
                });
            }
        }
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
            if self.is_open {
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
        let option_style = self.metrics.type_style(TypeRole::LabelLarge);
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
        let mut draw = |value: &str, row: LayoutRect, horizontal: f32, style: TypeStyle| {
            let line_height = style.line_height;
            let lines = iron_engine_core::text::layout::wrap_lines_weighted(
                value,
                style.size,
                style.weight,
                (row.width - horizontal).max(1.0),
            );
            let top = row.y + (row.height - lines.len() as f32 * line_height) * 0.5;
            for (i, line) in lines.into_iter().enumerate() {
                let x = self.line_x(row, &line, &style);
                out.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                    line,
                    x,
                    top + (i as f32 + 0.5) * line_height + style.size as f32 * (3.0 / 7.0),
                    &style,
                    color,
                    row.intersect(LayoutRect::new(clip[0], clip[1], clip[2], clip[3]))
                        .intersect(LayoutRect::new(
                            row.x + 16.,
                            row.y,
                            (row.width - horizontal).max(0.),
                            row.height,
                        ))
                        .to_array(),
                ));
            }
        };
        if self.is_open {
            for (option, row) in self.options.iter().zip(self.option_rects(rect)) {
                draw(option, row, 32.0, option_style);
            }
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let before = (
            self.is_open,
            self.selected_index,
            self.highlighted_index,
            self.is_focused,
            self.disabled,
        );
        let response = self.handle_event_inner(event, rect);
        let after = (
            self.is_open,
            self.selected_index,
            self.highlighted_index,
            self.is_focused,
            self.disabled,
        );
        if (before.0, before.1, before.4) != (after.0, after.1, after.4) {
            // Open state, selection (the header text) and disabled move the box.
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        } else if before != after {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        response
    }
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        // The combobox is the header; the open list's options are nodes
        // of their own. A click aimed at this node (assistive technology, the
        // MCP) must land on the header, not on whichever option sits at the
        // middle of the grown box (it changed the value with no choice).
        let header = LayoutRect::new(
            rect.x,
            rect.y,
            rect.width,
            self.header_height(rect.width).min(rect.height),
        );
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::ComboBox,
            header,
        )
        .with_label(self.accessible_label())
        .with_value(self.selected_text().unwrap_or(self.strings.no_selection))
        .with_expanded(self.is_open)
        .with_description(self.accessible_description.clone())
        .with_disabled(self.disabled)
        .with_focusable(self.is_focusable())
        .with_focused(self.is_focused && self.is_focusable());
        if self.is_open {
            node.active_descendant = self
                .highlighted_index
                .and_then(|i| self.option_ids.get(i).copied());
        }
        Some(node)
    }
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        if !self.is_open {
            return Vec::new();
        }
        self.options
            .iter()
            .zip(self.option_rects(rect))
            .zip(&self.option_ids)
            .enumerate()
            .map(|(i, ((label, row), id))| {
                iron_engine_core::core::accessibility::AccessibleNode::new(
                    *id,
                    iron_engine_core::core::accessibility::AccessibilityRole::ListBoxOption,
                    row,
                )
                .with_label(label.clone())
                .with_selected(self.selected_index == Some(i))
                .with_position(i + 1, self.options.len())
                .with_disabled(self.disabled)
            })
            .collect()
    }
}

impl Md3Select {
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.disabled {
            self.close();
            self.is_focused = false;
            return EventResponse::Ignored;
        }
        match event.kind {
            DomEventKind::Focus => {
                self.is_focused = true;
                EventResponse::Handled
            }
            DomEventKind::Click if rect.contains_point(event.client_x, event.client_y) => {
                if self.options.is_empty() {
                    return EventResponse::Ignored;
                }
                if self.is_open && event.client_y >= rect.y + self.header_height(rect.width) {
                    match self
                        .option_rects(rect)
                        .iter()
                        .position(|r| r.contains_point(event.client_x, event.client_y))
                    {
                        Some(index) => self.commit(index),
                        None => self.close(),
                    }
                } else if self.is_open {
                    self.close();
                } else {
                    self.open();
                }
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: vk::ArrowUp | vk::ArrowDown,
                ..
            } if !self.options.is_empty() => {
                let down = matches!(
                    event.kind,
                    DomEventKind::KeyDown {
                        key_code: vk::ArrowDown,
                        ..
                    }
                );
                let last = self.options.len() - 1;
                // Closed: opens from the current selection. Open: moves the
                // highlight. The selection never changes without confirmation.
                let from = if self.is_open {
                    self.highlighted_index
                } else {
                    self.selected_index
                }
                .filter(|i| *i <= last);
                self.is_open = true;
                self.carry.note(self.id, true, || {
                    self.accessible_label
                        .as_deref()
                        .unwrap_or(&self.label)
                        .to_owned()
                });
                self.highlighted_index = Some(match from {
                    Some(i) if down => (i + 1).min(last),
                    Some(i) => i.saturating_sub(1),
                    None if down => 0,
                    None => last,
                });
                EventResponse::Consumed
            }
            _ if !self.options.is_empty()
                && crate::widget_kit::expressive_support::activation_key(event).is_key() =>
            {
                // A held Enter or Space opens the list once; its
                // repeats do not commit the highlighted option.
                if crate::widget_kit::expressive_support::is_activation_repeat(event) {
                    return EventResponse::Consumed;
                }
                match (self.is_open, self.highlighted_index) {
                    (true, Some(index)) => self.commit(index),
                    (true, None) => self.close(),
                    (false, _) => self.open(),
                }
                EventResponse::Consumed
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                let Some(index) = self.option_ids.iter().position(|id| *id == target) else {
                    return EventResponse::Ignored;
                };
                if activate {
                    self.commit(index);
                } else {
                    self.highlighted_index = Some(index);
                }
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: crate::widget_kit::expressive_support::KEY_ESCAPE,
                ..
            }
            | DomEventKind::Blur => {
                let was = self.is_open || self.is_focused;
                if matches!(event.kind, DomEventKind::Blur) {
                    self.is_focused = false;
                }
                self.close();
                if was {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            _ => EventResponse::Ignored,
        }
    }
}
