//! Adaptive tonal picker. Layout, paint and input share the same cell geometry.
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::{
    core::{
        accessibility::{AccessibilityRole, AccessibleNode, AccessibleRange},
        dirty::{Dirty, Retained},
        metrics::{TypeRole, UiMetrics},
        theme::ThemeManager,
        widget::{EventResponse, TextDrawCommand, Widget, WidgetId},
    },
    css::{
        color::CssColorEngine,
        flexbox::FlexDivStyle,
        values::{CssContext, CssValue},
    },
    js::events::{DomEvent, DomEventKind},
    layout::{LayoutEngine, LayoutRect},
    scene::instance::GpuPrimitiveInstance,
    text::layout::{wrap_lines_weighted, TextLayout},
};
use md3_design::color::{Argb, Hct};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

/// Tonal swatches: label, color and tone name.
pub type TonalSwatches = [(String, Argb, &'static str); 9];
#[derive(Debug, Clone)]
struct PaletteCache {
    observed: Hct,
    swatches: Arc<TonalSwatches>,
}

#[derive(Debug)]
struct Geometry {
    title: Vec<String>,
    info: Vec<String>,
    columns: usize,
    width: f32,
    grid_y: f32,
    height: f32,
    cell_height: f32,
    swatch_height: f32,
    /// Top of the optional rows (hue, chroma, hex).
    extras_y: f32,
}

/// Height of one optional row (label + track).
const EXTRA_ROW: f32 = 40.0;
impl Geometry {
    fn new(
        width: f32,
        info: &str,
        min_cell: f32,
        metrics: UiMetrics,
        strings: &UiStrings,
        extra_rows: usize,
    ) -> Self {
        let inner = (width - 40.0).max(0.0);
        let title_style = metrics.type_style(TypeRole::TitleSmall);
        let label = metrics.type_style(TypeRole::LabelSmall);
        let title = wrap_lines_weighted(
            strings.color_picker_title,
            title_style.size,
            title_style.weight,
            inner,
        );
        let info = wrap_lines_weighted(info, label.size, label.weight, inner);
        let columns = (((inner + 12.0) / (min_cell + 12.0)).floor() as usize).clamp(1, 9);
        let rows = 9usize.div_ceil(columns);
        let grid_y = 16.0
            + title.len() as f32 * title_style.line_height
            + 8.0
            + info.len() as f32 * label.line_height
            + 16.0;
        let swatch_height = metrics.row_height(36.0, 16.0, 10.0);
        let cell_width = ((inner - (columns - 1) as f32 * 12.0) / columns as f32).max(0.0);
        let hex_lines =
            wrap_lines_weighted("#FFFFFF", label.size, label.weight, cell_width.max(1.0)).len();
        let cell_height = swatch_height + 8.0 + hex_lines as f32 * label.line_height;
        let grid_end = grid_y + rows as f32 * cell_height + (rows - 1) as f32 * 12.0;
        let extras = extra_rows as f32 * EXTRA_ROW;
        Self {
            title,
            info,
            columns,
            width: ((inner - (columns - 1) as f32 * 12.0) / columns as f32).max(0.0),
            grid_y,
            height: grid_end + if extra_rows > 0 { 12.0 + extras } else { 0.0 } + 20.0,
            cell_height,
            swatch_height,
            extras_y: grid_end + 12.0,
        }
    }
    fn cell(&self, r: LayoutRect, index: usize) -> LayoutRect {
        LayoutRect::new(
            r.x + 20.0 + (index % self.columns) as f32 * (self.width + 12.0),
            r.y + self.grid_y + (index / self.columns) as f32 * (self.cell_height + 12.0),
            self.width,
            self.cell_height,
        )
    }
    /// Optional row `row` (0, 1, 2...): the whole box.
    fn extra_row(&self, r: LayoutRect, row: usize) -> LayoutRect {
        LayoutRect::new(
            r.x + 20.0,
            r.y + self.extras_y + row as f32 * EXTRA_ROW,
            (r.width - 40.0).max(0.0),
            EXTRA_ROW,
        )
    }
    /// Track of a slider inside the row.
    fn track(&self, r: LayoutRect, row: usize) -> LayoutRect {
        let row = self.extra_row(r, row);
        LayoutRect::new(row.x, row.y + 24.0, row.width, 8.0)
    }
}

/// Chroma range for the optional controls.
const MAX_CHROMA: f64 = 150.0;

#[derive(Clone)]
/// Material 3 HCT-based color picker.
pub struct Md3ColorPicker {
    /// The widest the picker gets.
    max_width: iron_engine_core::css::MaxWidth,
    metrics: UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    /// Current color in HCT.
    pub current_hct: Hct,
    /// Index of the selected tone.
    pub selected_tone_index: usize,
    /// Callback invoked when the color changes.
    pub on_color_changed: Option<Arc<dyn Fn(Hct)>>,
    // Private, changed through `set_style` (which marks).
    style: FlexDivStyle,
    focused: bool,
    cache: RefCell<Option<PaletteCache>>,
    palette_generations: Cell<u64>,
    /// Retained layout and scheduler.
    retained: Retained,
    strings: &'static UiStrings,
    /// Disabled: ignores pointer and keyboard.
    disabled: bool,
    disabled_bind: Option<Bind<bool>>,
    /// Optional hue and chroma controls.
    hue_chroma: bool,
    /// Optional hexadecimal field.
    hex_input: bool,
    /// Text typed in the hexadecimal field.
    hex_draft: String,
    /// Control being dragged (0 = hue, 1 = chroma).
    dragging: Option<usize>,
    /// Virtual node ids: 9 tones, hue, chroma, hex.
    part_ids: [WidgetId; 12],
    /// What the last layout saw of the public fields (the color, the
    /// tone and the style), which change with no mark.
    painted: crate::pickers_family::PaintKey,
}
impl std::fmt::Debug for Md3ColorPicker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ColorPicker")
            .field("id", &self.id)
            .field("current_hct", &self.current_hct)
            .field("selected_tone_index", &self.selected_tone_index)
            .finish()
    }
}
impl PartialEq for Md3ColorPicker {
    fn eq(&self, other: &Self) -> bool {
        self.current_hct == other.current_hct
            && self.selected_tone_index == other.selected_tone_index
    }
}
impl Default for Md3ColorPicker {
    fn default() -> Self {
        Self::new(Argb::from_rgb(0x67, 0x50, 0xA4))
    }
}
impl Md3ColorPicker {
    /// Creates the picker from the seed color.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(seed: Argb) -> Self {
        let color = Hct::from_argb(seed);
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        style.max_width = CssValue::Dp(640.0);
        style.flex_shrink = 0.0;
        Self {
            max_width: iron_engine_core::css::MaxWidth::dp(640.0),
            metrics: UiMetrics::default(),
            id: WidgetId::next(),
            current_hct: color,
            selected_tone_index: Self::nearest_tone(color),
            on_color_changed: None,
            style,
            focused: false,
            cache: RefCell::new(None),
            palette_generations: Cell::new(0),
            retained: Retained::new(),
            strings: UiStrings::of(Locale::default()),
            disabled: false,
            disabled_bind: None,
            hue_chroma: false,
            hex_input: false,
            hex_draft: String::new(),
            dragging: None,
            part_ids: std::array::from_fn(|_| WidgetId::next()),
            painted: Default::default(),
        }
    }

    /// The public fields the picker lays out and draws.
    fn paint_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.current_hct.hue().to_bits(),
            self.current_hct.chroma().to_bits(),
            self.current_hct.tone().to_bits(),
            self.selected_tone_index,
        ))
    }

    /// A new layout style (lays the picker out again).
    pub fn set_layout_style(&mut self, style: FlexDivStyle) {
        if self.style != style {
            self.style = style;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Sets the layout style of the picker (builder).
    pub fn with_layout_style(mut self, style: FlexDivStyle) -> Self {
        self.set_layout_style(style);
        self
    }

    with_id_builder!();

    /// Shows hue (0 to 360) and chroma (0 to 150) controls below
    /// the tones. Keyboard: PageUp/PageDown change the hue; with Shift, the chroma.
    pub fn with_hue_chroma_controls(mut self, show: bool) -> Self {
        self.hue_chroma = show;
        self
    }

    /// Shows a hexadecimal field. When focused, typing `#RRGGBB` and
    /// pressing Enter applies the color; Escape discards the draft.
    pub fn with_hex_input(mut self, show: bool) -> Self {
        self.hex_input = show;
        self
    }

    /// Applies a color given as `#RRGGBB` (or `RRGGBB`) as if it came from the user:
    /// calls the callback. Returns `false` if the text is not a color.
    pub fn set_hex(&mut self, hex: &str) -> bool {
        let Some(argb) = Argb::from_hex(hex.trim()) else {
            return false;
        };
        self.apply_hct(Hct::from_argb(argb));
        true
    }

    /// Changes hue and chroma while keeping the tone, as if it came from the user.
    pub fn set_hue_chroma(&mut self, hue: f64, chroma: f64) {
        let hue = hue.rem_euclid(360.0);
        let chroma = chroma.clamp(0.0, MAX_CHROMA);
        self.apply_hct(Hct::from_hct(hue, chroma, self.current_hct.tone()));
    }

    /// Current draft of the hexadecimal field.
    pub fn hex_draft(&self) -> &str {
        &self.hex_draft
    }

    fn apply_hct(&mut self, color: Hct) {
        if color == self.current_hct {
            return;
        }
        self.current_hct = color;
        self.selected_tone_index = Self::nearest_tone(color);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        if let Some(callback) = &self.on_color_changed {
            callback(self.current_hct);
        }
    }

    fn extra_rows(&self) -> usize {
        usize::from(self.hue_chroma) * 2 + usize::from(self.hex_input)
    }

    /// Hex field row, if any.
    fn hex_row(&self) -> Option<usize> {
        self.hex_input
            .then_some(if self.hue_chroma { 2 } else { 0 })
    }

    fn hex_text(&self) -> String {
        if self.hex_draft.is_empty() {
            self.current_hct.argb().to_hex()
        } else {
            self.hex_draft.clone()
        }
    }

    fn drag_to(&mut self, control: usize, r: LayoutRect, x: f32) -> EventResponse {
        let track = self.geometry(r).track(r, control);
        let t = ((x - track.x) / track.width.max(1.0)).clamp(0.0, 1.0) as f64;
        let (hue, chroma) = (self.current_hct.hue(), self.current_hct.chroma());
        if control == 0 {
            self.set_hue_chroma(t * 359.0, chroma);
        } else {
            self.set_hue_chroma(hue, t * MAX_CHROMA);
        }
        EventResponse::Consumed
    }
    fn nearest_tone(color: Hct) -> usize {
        ((color.tone() / 10.0).round() as usize)
            .saturating_sub(1)
            .min(8)
    }
    /// Sets the color-change callback.
    pub fn with_on_color_changed(mut self, callback: impl Fn(Hct) + 'static) -> Self {
        self.on_color_changed = Some(Arc::new(callback));
        self
    }

    /// Disabled: the palette does not respond to pointer or keyboard. Accepts a
    /// fixed value or a reactive signal.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        let (disabled, bind) = disabled.into().into_parts();
        self.disabled = disabled;
        // TICK keeps the widget out of idle until `tick` applies the change.
        self.disabled_bind =
            bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT | Dirty::TICK));
        self
    }

    /// Inverse of [`with_disabled`](Self::with_disabled); accepts the same sources.
    pub fn with_enabled(self, enabled: impl Into<Prop<bool>>) -> Self {
        self.with_disabled(enabled.into().negate())
    }

    /// Disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Alias of [`with_on_color_changed`](Self::with_on_color_changed) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(Hct) + 'static) -> Self {
        self.with_on_color_changed(callback)
    }
    /// Update the seed and selection together. Programmatic changes do not invoke callbacks.
    pub fn set_color(&mut self, color: Argb) {
        self.current_hct = Hct::from_argb(color);
        self.selected_tone_index = Self::nearest_tone(self.current_hct);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }
    /// Shared cached palette. Changing tone interactively preserves the source palette.
    /// Direct public changes to current_hct are detected lazily as well.
    pub fn palette(&self) -> Arc<TonalSwatches> {
        let mut cache = self.cache.borrow_mut();
        if let Some(existing) = cache.as_ref().filter(|c| c.observed == self.current_hct) {
            return existing.swatches.clone();
        }
        let swatches = Arc::new(CssColorEngine::generate_tonal_swatches(
            self.current_hct.hue(),
            self.current_hct.chroma(),
        ));
        *cache = Some(PaletteCache {
            observed: self.current_hct,
            swatches: swatches.clone(),
        });
        self.palette_generations
            .set(self.palette_generations.get() + 1);
        swatches
    }
    /// Compatibility API; prefer palette() when a shared result is sufficient.
    pub fn generate_swatches(&self) -> TonalSwatches {
        (*self.palette()).clone()
    }
    /// Generation counter of the tonal palette.
    pub fn palette_generation_count(&self) -> u64 {
        self.palette_generations.get()
    }
    /// Flex style of the picker.
    pub fn flex_style(&self) -> FlexDivStyle {
        self.style.clone()
    }
    fn info(&self) -> String {
        format!(
            "{} · H:{:.0} C:{:.0} T:{:.0}",
            self.current_hct.argb().to_hex(),
            self.current_hct.hue(),
            self.current_hct.chroma(),
            self.current_hct.tone()
        )
    }
    fn min_cell(&self) -> f32 {
        self.palette()
            .iter()
            .map(|(s, _, _)| {
                TextLayout::shape_styled(s, &self.metrics.type_style(TypeRole::LabelSmall)).width
                    + 12.0
            })
            .fold(72.0, f32::max)
    }
    fn geometry(&self, r: LayoutRect) -> Geometry {
        Geometry::new(
            r.width,
            &self.info(),
            self.min_cell(),
            self.metrics,
            self.strings,
            self.extra_rows(),
        )
    }
    /// Logical bounds shared by paint and input; useful for focus/inspection tooling.
    pub fn swatch_bounds(&self, r: LayoutRect, index: usize) -> Option<LayoutRect> {
        (index < 9).then(|| self.geometry(r).cell(r, index))
    }
    fn select(&mut self, index: usize) -> EventResponse {
        let palette = self.palette();
        let Some((_, color, _)) = palette.get(index) else {
            return EventResponse::Ignored;
        };
        if index == self.selected_tone_index && self.current_hct.argb() == *color {
            return EventResponse::Handled;
        }
        self.selected_tone_index = index;
        self.current_hct = Hct::from_argb(*color);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        if let Some(cache) = self.cache.borrow_mut().as_mut() {
            cache.observed = self.current_hct;
        }
        if let Some(callback) = &self.on_color_changed {
            callback(self.current_hct);
        }
        EventResponse::Consumed
    }
}
impl Widget for Md3ColorPicker {
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::slot_with(
            theme,
            rect,
            md3_design::app_style::StyleSlot::ColorPickerPanel,
            &md3_design::app_style::StyleOverride::NONE,
        )
    }

    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    /// `current_hct` and `selected_tone_index` are public fields that
    /// change the height and the paint with no mark: the paint key is checked
    /// too, and the layout that follows a direct write marks the repaint.
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.painted.matches(self.paint_key())
    }
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.disabled_bind.as_ref(), &wake);
    }

    fn tick(&mut self, _dt: f32) -> bool {
        Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled)
    }

    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        self.metrics = c.ui_metrics;
        if self.painted.note(self.paint_key()) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.strings = c.strings();
        let strings = self.strings;
        let metrics = self.metrics;
        let info = self.info();
        let min_cell = self.min_cell();
        let extra_rows = self.extra_rows();
        let key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            info.hash(&mut hasher);
            extra_rows.hash(&mut hasher);
            min_cell.to_bits().hash(&mut hasher);
            hasher.finish()
        };
        if let Some(node) = self.retained.recall(e, c, &self.style, key) {
            return node;
        }
        let start = e.slot_cursor();
        let node = e
            .create_height_measured_node(&self.style, c, move |width| {
                Geometry::new(width, &info, min_cell, metrics, strings, extra_rows).height
            })
            .unwrap_or_else(|_| e.fallback_leaf_node());
        self.retained.record(e, start, node, c, &self.style, key)
    }
    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = t.scheme();
        let clip_rect = clip.intersect(r);
        let clip = clip_rect.to_array();
        let geometry = self.geometry(r);
        let panel = iron_controls::widget_kit::style::resolve(
            t,
            md3_design::app_style::StyleSlot::ColorPickerPanel,
            &iron_controls::widget_kit::style::StyleOverride::NONE,
            r.height,
        );
        out.push(iron_controls::widget_kit::style::paint_surface(
            t, &panel, r, clip_rect, 1.0,
        ));
        for (i, (_, color, _)) in self.palette().iter().enumerate() {
            let cell = geometry.cell(r, i);
            let selected = i == self.selected_tone_index;
            out.push(GpuPrimitiveInstance {
                bounds: [cell.x, cell.y, cell.width, geometry.swatch_height],
                clip_bounds: clip,
                corner_radii: iron_controls::widget_kit::style::corners(
                    t,
                    md3_design::tokens::CornerRole::ExtraSmall,
                    0.0,
                ),
                bg_color: color.to_linear_f32_rgba(),
                border_color: if selected {
                    s.primary.to_linear_f32_rgba()
                } else {
                    [0.0; 4]
                },
                notch_data: [
                    0.0,
                    0.0,
                    if selected {
                        if self.focused {
                            3.0
                        } else {
                            2.0
                        }
                    } else {
                        0.0
                    },
                    0.0,
                ],
                ..Default::default()
            });
        }
        let swatch = t.slot(md3_design::app_style::StyleSlot::ColorSwatch, 0.0);
        if self.hue_chroma {
            let values = [
                self.current_hct.hue() / 360.0,
                self.current_hct.chroma() / MAX_CHROMA,
            ];
            for (row, value) in values.into_iter().enumerate() {
                let track = geometry.track(r, row);
                out.push(GpuPrimitiveInstance {
                    bounds: track.to_array(),
                    clip_bounds: clip,
                    corner_radii: iron_controls::widget_kit::style::corners(
                        t,
                        md3_design::tokens::CornerRole::ExtraSmall,
                        0.0,
                    ),
                    bg_color: swatch.fill.to_linear_f32_rgba(),
                    ..Default::default()
                });
                let x = track.x + track.width * value.clamp(0.0, 1.0) as f32;
                out.push(GpuPrimitiveInstance {
                    bounds: [x - 8.0, track.y - 4.0, 16.0, 16.0],
                    clip_bounds: clip,
                    corner_radii: iron_controls::widget_kit::style::corners(
                        t,
                        md3_design::tokens::CornerRole::Small,
                        0.0,
                    ),
                    bg_color: s.primary.to_linear_f32_rgba(),
                    ..Default::default()
                });
            }
        }
        if let Some(row) = self.hex_row() {
            let field = geometry.extra_row(r, row);
            out.push(GpuPrimitiveInstance {
                bounds: [field.x, field.y + 18.0, field.width.min(160.0), 20.0],
                clip_bounds: clip,
                corner_radii: iron_controls::widget_kit::style::corners(
                    t,
                    md3_design::tokens::CornerRole::ExtraSmall,
                    0.0,
                ),
                bg_color: swatch.fill.to_linear_f32_rgba(),
                border_color: swatch
                    .border
                    .map_or(md3_design::color::Argb::TRANSPARENT, |(color, _)| color)
                    .to_linear_f32_rgba(),
                notch_data: [0.0, 0.0, 1.0, 0.0],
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
        let geometry = self.geometry(r);
        let clip = clip.intersect(r);
        let s = t.scheme();
        let title_style = self.metrics.type_style(TypeRole::TitleSmall);
        let label = self.metrics.type_style(TypeRole::LabelSmall);
        for (i, line) in geometry.title.iter().enumerate() {
            out.push(TextDrawCommand::styled(
                line,
                r.x + 20.0,
                r.y + 16.0 + self.metrics.text_height(14.0) + i as f32 * title_style.line_height,
                &title_style,
                s.on_surface.to_linear_f32_rgba(),
                clip.to_array(),
            ));
        }
        let info_y = r.y + 16.0 + geometry.title.len() as f32 * title_style.line_height + 8.0;
        for (i, line) in geometry.info.iter().enumerate() {
            out.push(TextDrawCommand::styled(
                line,
                r.x + 20.0,
                info_y + self.metrics.text_height(12.0) + i as f32 * label.line_height,
                &label,
                s.on_surface_variant.to_linear_f32_rgba(),
                clip.to_array(),
            ));
        }
        for (i, (hex, color, tone)) in self.palette().iter().enumerate() {
            let cell = geometry.cell(r, i);
            let cell_clip = clip.intersect(cell).to_array();
            let white = Argb::from_rgb(255, 255, 255);
            let black = Argb::from_rgb(0, 0, 0);
            let ink = if CssColorEngine::contrast_ratio_wcag(white, *color)
                >= CssColorEngine::contrast_ratio_wcag(black, *color)
            {
                white
            } else {
                black
            }
            .to_linear_f32_rgba();
            out.push(TextDrawCommand::styled(
                *tone,
                cell.x + 6.0,
                cell.y + geometry.swatch_height * 0.5 + baseline_offset(label.size),
                &label,
                ink,
                cell_clip,
            ));
            for (line_index, line) in
                wrap_lines_weighted(hex, label.size, label.weight, cell.width.max(1.0))
                    .iter()
                    .enumerate()
            {
                out.push(TextDrawCommand::styled(
                    line,
                    cell.x,
                    cell.y
                        + geometry.swatch_height
                        + 8.0
                        + self.metrics.text_height(12.0)
                        + line_index as f32 * label.line_height,
                    &label,
                    s.on_surface_variant.to_linear_f32_rgba(),
                    cell_clip,
                ));
            }
            if i == self.selected_tone_index {
                out.push(TextDrawCommand::icon(
                    md3_icons::Md3IconPaths::CHECK,
                    cell.x + cell.width - 22.0,
                    cell.y + 10.0,
                    16,
                    ink,
                    cell_clip,
                ));
            }
        }
        let mut labels: Vec<(usize, String)> = Vec::new();
        if self.hue_chroma {
            labels.push((
                0,
                format!(
                    "{} {:.0}",
                    self.strings.color_picker_hue,
                    self.current_hct.hue()
                ),
            ));
            labels.push((
                1,
                format!(
                    "{} {:.0}",
                    self.strings.color_picker_chroma,
                    self.current_hct.chroma()
                ),
            ));
        }
        if let Some(row) = self.hex_row() {
            labels.push((row, self.strings.color_picker_hex.to_owned()));
        }
        for (row, text) in labels {
            let line = geometry.extra_row(r, row);
            out.push(TextDrawCommand::styled(
                text,
                line.x,
                line.y + self.metrics.text_height(12.0),
                &label,
                s.on_surface_variant.to_linear_f32_rgba(),
                clip.to_array(),
            ));
        }
        if let Some(row) = self.hex_row() {
            let line = geometry.extra_row(r, row);
            out.push(TextDrawCommand::styled(
                self.hex_text(),
                line.x + 6.0,
                line.y + 18.0 + 10.0 + baseline_offset(label.size),
                &label,
                s.on_surface.to_linear_f32_rgba(),
                clip.to_array(),
            ));
        }
    }
    fn handle_event(&mut self, event: &DomEvent, r: LayoutRect) -> EventResponse {
        // Focus changes the border; the rest (selection) is marked in `select`.
        self.retained.mark(Dirty::PAINT);
        if self.disabled {
            return EventResponse::Ignored;
        }
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            DomEventKind::PointerDown { x, y, .. } if self.hue_chroma => {
                let geometry = self.geometry(r);
                self.dragging = (0..2).find(|&row| geometry.extra_row(r, row).contains_point(x, y));
                match self.dragging {
                    Some(control) => self.drag_to(control, r, x),
                    None => EventResponse::Ignored,
                }
            }
            DomEventKind::PointerMove { x, .. } if self.dragging.is_some() => {
                let control = self.dragging.unwrap_or(0);
                self.drag_to(control, r, x)
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel
                if self.dragging.is_some() =>
            {
                self.dragging = None;
                EventResponse::Consumed
            }
            DomEventKind::TextInput(ref text) if self.hex_input && self.focused => {
                for ch in text.chars() {
                    let ok = ch.is_ascii_hexdigit() || (ch == '#' && self.hex_draft.is_empty());
                    if ok && self.hex_draft.len() < 7 {
                        self.hex_draft.push(ch.to_ascii_uppercase());
                    }
                }
                EventResponse::Consumed
            }
            DomEventKind::AccessibilitySetValue(ref text) if self.hex_input => {
                if self.set_hex(text) {
                    self.hex_draft.clear();
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::KeyDown {
                key_code: key @ (vk::Backspace | vk::Enter | vk::Escape),
                ctrl: false,
                alt: false,
                ..
            } if self.hex_input && self.focused && !self.hex_draft.is_empty() => {
                match key {
                    vk::Backspace => {
                        self.hex_draft.pop();
                    }
                    vk::Enter => {
                        let draft = std::mem::take(&mut self.hex_draft);
                        if !self.set_hex(&draft) {
                            self.hex_draft = draft;
                        }
                    }
                    _ => self.hex_draft.clear(),
                }
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code: key @ (vk::PageUp | vk::PageDown),
                shift,
                ctrl: false,
                alt: false,
            } if self.hue_chroma && self.focused => {
                let sign = if key == 33 { 1.0 } else { -1.0 };
                let (hue, chroma) = (self.current_hct.hue(), self.current_hct.chroma());
                if shift {
                    self.set_hue_chroma(hue, chroma + sign * 5.0);
                } else {
                    self.set_hue_chroma(hue + sign * 10.0, chroma);
                }
                EventResponse::Consumed
            }
            DomEventKind::Click if r.contains_point(event.client_x, event.client_y) => {
                let geometry = self.geometry(r);
                (0..9)
                    .find(|&i| {
                        geometry
                            .cell(r, i)
                            .contains_point(event.client_x, event.client_y)
                    })
                    .map_or(EventResponse::Ignored, |i| self.select(i))
            }
            // Arrows with Ctrl/Alt are left for app shortcuts.
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if self.focused => {
                let index = self.selected_tone_index.min(8);
                let columns = self.geometry(r).columns;
                let next = match key_code {
                    vk::Home => 0,
                    vk::End => 8,
                    vk::ArrowLeft => index.saturating_sub(1),
                    vk::ArrowRight => (index + 1).min(8),
                    vk::ArrowUp => index.saturating_sub(columns),
                    vk::ArrowDown => (index + columns).min(8),
                    _ => return EventResponse::Ignored,
                };
                self.select(next)
            }
            _ => EventResponse::Ignored,
        }
    }
    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, r)
                .with_label(self.strings.color_picker_label)
                .with_value(format!(
                    "{}; T{}",
                    self.current_hct.argb().to_hex(),
                    (self.selected_tone_index.min(8) + 1) * 10
                ))
                .with_focusable(!self.disabled)
                .with_focused(self.focused)
                .with_disabled(self.disabled),
        )
    }
    fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
        let geometry = self.geometry(r);
        let palette = self.palette();
        let mut nodes: Vec<AccessibleNode> = palette
            .iter()
            .enumerate()
            .zip(self.part_ids.iter())
            .map(|((i, (hex, _, tone)), &part_id)| {
                AccessibleNode::new(part_id, AccessibilityRole::RadioButton, geometry.cell(r, i))
                    .with_label(format!(
                        "{} {}",
                        self.strings.color_picker_tone,
                        tone.trim_start_matches('T')
                    ))
                    .with_value(hex.clone())
                    .with_selected(i == self.selected_tone_index)
                    .with_position(i + 1, palette.len())
                    .with_disabled(self.disabled)
            })
            .collect();
        if self.hue_chroma {
            let controls = [
                (self.strings.color_picker_hue, self.current_hct.hue(), 360.0),
                (
                    self.strings.color_picker_chroma,
                    self.current_hct.chroma(),
                    MAX_CHROMA,
                ),
            ];
            for (row, (label, value, max)) in controls.into_iter().enumerate() {
                let Some(&part_id) = self.part_ids.get(9 + row) else {
                    continue;
                };
                nodes.push(
                    AccessibleNode::new(
                        part_id,
                        AccessibilityRole::Slider,
                        geometry.extra_row(r, row),
                    )
                    .with_label(label)
                    .with_value(format!("{value:.0}"))
                    .with_range(AccessibleRange::new(value, 0.0, max))
                    .with_disabled(self.disabled),
                );
            }
        }
        if let Some(row) = self.hex_row() {
            nodes.push(
                AccessibleNode::new(
                    self.part_ids[11],
                    AccessibilityRole::TextField,
                    geometry.extra_row(r, row),
                )
                .with_label(self.strings.color_picker_hex)
                .with_value(self.hex_text())
                .with_disabled(self.disabled),
            );
        }
        nodes
    }
}

impl Md3ColorPicker {
    with_max_width_builder!(
        /// The widest the picker gets, in dp. The default is 640;
        /// `None` lets it take all the room its container gives.
        field max_width, then sync_max_width
    );

    fn sync_max_width(&mut self) {
        self.max_width.apply(&mut self.style);
    }
}
