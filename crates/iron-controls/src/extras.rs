//! # Material Design 3 Progress Indicators and Extras
//!
//! Md3LinearProgress, Md3CircularProgress and Md3FileDropZone.

use crate::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::layout::NodeId;
use md3_design::motion::MorphPathEngine;

use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::UiStrings;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::drag_drop::DropInfo;
use crate::widget_kit::callback::Callback;
use crate::widget_kit::progress_support::{advance_phase, progress_bar, progress_dot};
use iron_engine_core::core::file_drop::{ExtensionFilter, FileDropBatch};

/// Linear progress bar supporting determinate and indeterminate progress.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3LinearProgress {
    /// Widget identifier.
    pub id: WidgetId,
    // The progress is private and changed through `set_progress`,
    // which marks: the paint is retained by marks alone (it was compared
    // through a paint key on every query of `layout_clean`).
    progress: Option<f32>,
    reduced_motion: bool,
    phase: f32, // None = indeterminate
    retained: Retained,
}

impl Default for Md3LinearProgress {
    fn default() -> Self {
        Self {
            id: WidgetId::next(),
            progress: None,
            reduced_motion: false,
            phase: 0.0,
            retained: Retained::new(),
        }
    }
}

impl Md3LinearProgress {
    /// Creates the bar in indeterminate mode.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn indeterminate() -> Self {
        Self::default()
    }

    /// Creates the bar with determinate progress `val`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn determined(val: f32) -> Self {
        Self {
            id: WidgetId::next(),
            progress: Some(val.clamp(0.0, 1.0)),
            reduced_motion: false,
            phase: 0.0,
            retained: Retained::new(),
        }
    }

    /// Progress from 0.0 to 1.0; `None` for indeterminate.
    pub fn progress(&self) -> Option<f32> {
        self.progress
    }

    /// Sets the progress (builder; `None` for indeterminate). It does not
    /// mark: a copy shares the marks of the original, so a copy painted with
    /// another value leaves the original alone.
    pub fn with_progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }

    /// A new progress (`None` for indeterminate); repaints the bar.
    pub fn set_progress(&mut self, progress: Option<f32>) {
        if self.progress.map(f32::to_bits) != progress.map(f32::to_bits) {
            self.progress = progress;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Widget layout style.
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::row()
            .with_height(CssValue::Dp(4.0))
            .with_flex_grow(1.0)
    }
}

impl Widget for Md3LinearProgress {
    fn ignores_position(&self) -> bool {
        true
    }
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    /// Idle only when nothing animates: determinate, or reduced motion.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && (self.progress.is_some() || self.reduced_motion)
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        let determinate = self.progress.is_some();
        advance_phase(&mut self.phase, dt, 1.5, self.reduced_motion, determinate)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        // The whole layout is in the style (`size` included).
        let style = self.flex_style();
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        // Background track
        // style-variant: extras state color (track, drag-over border)
        instances.push(progress_bar(rect, clip, 2.0, s.surface_container_highest));

        // Active progress indicator
        let p = self.progress.unwrap_or(0.3).clamp(0.0, 1.0);
        let active_width = rect.width * p;
        let active_x = rect.x
            + if self.progress.is_none() {
                (rect.width - active_width) * self.phase
            } else {
                0.0
            };
        instances.push(progress_bar(
            LayoutRect::new(active_x, rect.y, active_width, rect.height),
            clip,
            2.0,
            s.primary,
        ));
    }
}

/// Elastic circular progress indicator.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3CircularProgress {
    /// Widget identifier.
    pub id: WidgetId,
    // Progress and diameter are private and changed through
    // setters that mark: the paint is retained by marks alone.
    progress: Option<f32>,
    reduced_motion: bool,
    phase: f32,
    size: f32,
    retained: Retained,
}

impl Default for Md3CircularProgress {
    fn default() -> Self {
        Self {
            id: WidgetId::next(),
            progress: None,
            reduced_motion: false,
            phase: 0.0,
            size: 48.0,
            retained: Retained::new(),
        }
    }
}

impl Md3CircularProgress {
    /// Creates the indicator in indeterminate mode.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn indeterminate() -> Self {
        Self::default()
    }

    /// Creates the indicator with determinate progress `val`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn determined(val: f32) -> Self {
        Self {
            id: WidgetId::next(),
            progress: Some(val.clamp(0.0, 1.0)),
            reduced_motion: false,
            phase: 0.0,
            size: 48.0,
            retained: Retained::new(),
        }
    }

    /// Progress from 0.0 to 1.0; `None` for indeterminate.
    pub fn progress(&self) -> Option<f32> {
        self.progress
    }

    /// Sets the progress (builder; `None` for indeterminate). It does not
    /// mark: a copy shares the marks of the original, so a copy painted with
    /// another value leaves the original alone.
    pub fn with_progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }

    /// A new progress (`None` for indeterminate); repaints the indicator.
    pub fn set_progress(&mut self, progress: Option<f32>) {
        if self.progress.map(f32::to_bits) != progress.map(f32::to_bits) {
            self.progress = progress;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Indicator diameter, in dp.
    pub fn size(&self) -> f32 {
        self.size
    }

    /// A new diameter, in dp (lays the indicator out again).
    pub fn set_size(&mut self, size: f32) {
        if self.size.to_bits() != size.to_bits() {
            self.size = size;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Sets the diameter, in dp (builder).
    pub fn with_size(mut self, size: f32) -> Self {
        self.set_size(size);
        self
    }

    /// Widget layout style.
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::center()
            .with_width(CssValue::Dp(self.size))
            .with_height(CssValue::Dp(self.size))
    }

    /// SVG path of the arc with the given start angle and sweep.
    pub fn get_arc_path(&self, start_angle: f32, sweep_angle: f32) -> String {
        let half = self.size / 2.0;
        let radius = half - 4.0;
        MorphPathEngine::circular_arc(half, half, radius, start_angle, sweep_angle)
    }
}

impl Widget for Md3CircularProgress {
    fn ignores_position(&self) -> bool {
        true
    }
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    /// Idle only when nothing animates: determinate, or reduced motion.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && (self.progress.is_some() || self.reduced_motion)
    }
    fn is_hit_testable(&self) -> bool {
        false
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced_motion != reduced {
            self.reduced_motion = reduced;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }
    fn tick(&mut self, dt: f32) -> bool {
        let determinate = self.progress.is_some();
        advance_phase(&mut self.phase, dt, 1.5, self.reduced_motion, determinate)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        // The whole layout is in the style (`size` included).
        let style = self.flex_style();
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let color = theme.scheme().primary;
        let diameter = rect.width.min(rect.height);
        let radius = (diameter * 0.5 - 2.0).max(0.0);
        let center_x = rect.x + rect.width * 0.5;
        let center_y = rect.y + rect.height * 0.5;
        let progress = self.progress.unwrap_or(0.28).clamp(0.0, 1.0);
        let start = if self.progress.is_none() {
            self.phase * std::f32::consts::TAU
        } else {
            0.0
        };
        let steps = (progress * 96.0).ceil() as usize;
        for i in 0..steps {
            let a = start - std::f32::consts::FRAC_PI_2 + i as f32 / 96.0 * std::f32::consts::TAU;
            instances.push(progress_dot(
                center_x + radius * a.cos(),
                center_y + radius * a.sin(),
                4.0,
                clip.intersect(rect),
                color,
            ));
        }
    }
}

/// Callback of [`Md3FileDropZone::with_on_drop`].
type ZoneDropFn = Callback<dyn Fn(&FileDropBatch, DropInfo)>;

/// File drag-and-drop zone (FileDropZone). Files dragged in from the
/// operating system and dropped here are listed in the zone and handed to
/// [`with_on_drop`](Self::with_on_drop). The zone is the drop target: a
/// `FileDropTarget` (`iron-components`) around it does not receive what is
/// dropped on the zone. With [`with_file_extensions`](Self::with_file_extensions)
/// it takes only files of those extensions: files none of which passes go
/// on to a target around it, and of a drop it lists the files that pass.
///
/// Its callbacks have the shape of every target of files (`Md3DropTarget`,
/// `FileDropTarget`): `with_on_drop(Fn(&FileDropBatch, DropInfo))`,
/// `with_on_hover(Fn(bool))` and `is_over()`.
#[derive(Debug, Clone, PartialEq)]
pub struct Md3FileDropZone {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    // The drag highlight and the dropped list are private and
    // changed through setters that mark: layout and paint are retained by
    // marks alone (they were compared through keys on every query of
    // `layout_clean`, the paint key hashing every dropped path).
    over: bool,
    dropped_files: Vec<String>,
    filter: ExtensionFilter,
    on_drop: ZoneDropFn,
    on_hover: Callback<dyn Fn(bool)>,
    retained: Retained,
}

impl Default for Md3FileDropZone {
    fn default() -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            over: false,
            dropped_files: Vec::new(),
            filter: ExtensionFilter::any(),
            on_drop: Callback::none(),
            on_hover: Callback::none(),
            retained: Retained::new(),
        }
    }
}

impl Md3FileDropZone {
    /// Calls `callback` with the files of each drop on the zone and where
    /// they were dropped, as `FileDropTarget::with_on_drop` and
    /// `Md3DropTarget::with_on_drop::<FileDropBatch>` do (one call per
    /// gesture, the files [`with_file_extensions`](Self::with_file_extensions)
    /// turns down in [`FileDropBatch::rejected`]), after the zone lists them.
    #[must_use]
    pub fn with_on_drop(mut self, callback: impl Fn(&FileDropBatch, DropInfo) + 'static) -> Self {
        self.on_drop.set(std::rc::Rc::new(callback));
        self
    }

    /// Called with `true` when files come over the zone and with `false`
    /// when they leave or are dropped.
    #[must_use]
    pub fn with_on_hover(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_hover.set(std::rc::Rc::new(callback));
        self
    }

    /// Takes only files of these extensions (`["png", "jpg"]`); the others
    /// go to [`FileDropBatch::rejected`].
    #[must_use]
    pub fn with_file_extensions<S: AsRef<str>>(
        mut self,
        extensions: impl IntoIterator<Item = S>,
    ) -> Self {
        self.filter = ExtensionFilter::of(extensions);
        self
    }

    /// Whether files are over the drop zone (its border is highlighted).
    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Highlights the zone as if files were over it, or clears it
    /// (repaints). The hover callback hears only files that move.
    pub fn set_over(&mut self, over: bool) {
        if self.over != over {
            self.over = over;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Highlights the zone as if files were over it (builder).
    #[must_use]
    pub fn with_over(mut self, over: bool) -> Self {
        self.set_over(over);
        self
    }

    /// Files came over the zone or left it: the highlight and the hover
    /// callback.
    fn hover(&mut self, over: bool) -> bool {
        if self.over == over {
            return false;
        }
        self.set_over(over);
        self.on_hover.call(over);
        true
    }

    /// Paths of the files dropped on the zone, oldest first.
    pub fn dropped_files(&self) -> &[String] {
        &self.dropped_files
    }

    /// Replaces the dropped list (the label lists it: lays the zone out again).
    pub fn set_dropped_files(&mut self, files: Vec<String>) {
        if self.dropped_files != files {
            self.dropped_files = files;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Replaces the dropped list (builder).
    pub fn with_dropped_files(mut self, files: Vec<String>) -> Self {
        self.set_dropped_files(files);
        self
    }

    /// Appends paths to the dropped list, as if they were dropped.
    pub fn add_dropped_files(&mut self, files: impl IntoIterator<Item = String>) {
        let before = self.dropped_files.len();
        self.dropped_files.extend(files);
        if self.dropped_files.len() != before {
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }
    fn label(&self, s: &UiStrings) -> String {
        if self.dropped_files.is_empty() {
            s.drop_zone_text.into()
        } else {
            let names: Vec<_> = self
                .dropped_files
                .iter()
                .rev()
                .take(3)
                .map(|p| {
                    std::path::Path::new(p)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
                .collect();
            format!("{} file(s): {}", self.dropped_files.len(), names.join(", "))
        }
    }
    /// Widget layout style.
    pub fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::center()
            .with_height(CssValue::Dp(120.0))
            .with_padding_all(24.0)
    }
}

impl Widget for Md3FileDropZone {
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

    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(
        &mut self,
        event: &iron_engine_core::js::events::DomEvent,
        _rect: LayoutRect,
    ) -> iron_engine_core::core::widget::EventResponse {
        use iron_engine_core::core::coords::LogicalPoint;
        use iron_engine_core::core::drag_drop::{
            accept_drag, drag_data, drag_effect, drag_source, DragEffect,
        };
        use iron_engine_core::{core::widget::EventResponse, js::events::DomEventKind};
        // Files dragged in from the operating system come as a drag session
        // with a `FileDropBatch` payload, like any other drag. Files none
        // of which passes the extensions are not the zone's.
        let files = || {
            drag_data().filter(|data| {
                data.get::<FileDropBatch>()
                    .is_some_and(|batch| batch.may_pass(&self.filter))
            })
        };
        match &event.kind {
            DomEventKind::DragOver if files().is_some() => {
                accept_drag(self.id, DragEffect::Copy);
                EventResponse::Handled
            }
            DomEventKind::DragEnter if files().is_some() => {
                self.hover(true);
                EventResponse::Handled
            }
            DomEventKind::DragLeave => {
                if self.hover(false) {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Drop => {
                let Some(data) = files() else {
                    return EventResponse::Ignored;
                };
                self.hover(false);
                if let Some(batch) = data.get::<FileDropBatch>() {
                    let position = LogicalPoint::new(event.client_x, event.client_y);
                    let mut batch = batch.filtered(&self.filter);
                    batch.position = position;
                    self.add_dropped_files(
                        batch
                            .files
                            .iter()
                            .map(|file| file.path.to_string_lossy().into_owned()),
                    );
                    if let Some(callback) = self.on_drop.get() {
                        callback(
                            &batch,
                            DropInfo {
                                position,
                                effect: drag_effect().unwrap_or(DragEffect::Copy),
                                source: drag_source(),
                                keyboard: false,
                            },
                        );
                    }
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let body = self
            .metrics
            .type_style(iron_engine_core::core::metrics::TypeRole::BodyMedium);
        let lines = iron_engine_core::text::layout::wrap_lines_weighted(
            &self.label(UiStrings::of_theme(theme)),
            body.size,
            body.weight,
            (rect.width - 48.0).max(1.0),
        );
        let lh = body.line_height;
        let top = rect.y + (rect.height - lines.len() as f32 * lh) * 0.5;
        for (i, line) in lines.iter().enumerate() {
            out.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                line,
                rect.x + 24.0,
                top + (i as f32 + 0.5) * lh + baseline_offset(body.size),
                &body,
                theme.scheme().on_surface.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
            ));
        }
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // New metrics are a repaint. The strings reach the label, which is
        // in the layout key.
        if self.metrics != ctx.ui_metrics {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.metrics = ctx.ui_metrics;
        let label = self.label(ctx.strings());
        let metrics = self.metrics;
        let body = metrics.type_style(iron_engine_core::core::metrics::TypeRole::BodyMedium);
        let mut style = self.flex_style();
        style.height = CssValue::Auto;
        // Key = everything the closure captures (metrics stay with the engine).
        let key = iron_engine_core::layout::layout_key(&label);
        // The label (dropped files) is the only input beside `style` and `ctx`.
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_keyed_height_node(&style, ctx, key, || {
                move |width| {
                    (iron_engine_core::text::layout::wrap_lines_weighted(
                        &label,
                        body.size,
                        body.weight,
                        width.max(1.0),
                    )
                    .len() as f32
                        * body.line_height
                        + 2.0 * metrics.padding(24.0)
                        - 48.0)
                        .max(72.0)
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
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let border_col = if self.over {
            s.primary
        } else {
            s.outline_variant // style-variant: extras state color (track, drag-over border)
        };
        let panel = crate::widget_kit::style::resolve(
            theme,
            md3_design::app_style::StyleSlot::ExtrasPanel,
            &crate::widget_kit::style::StyleOverride::NONE,
            rect.height,
        );
        instances.push(GpuPrimitiveInstance {
            bounds: rect.to_array(),
            clip_bounds: clip.to_array(),
            corner_radii: panel.radii.to_array(),
            bg_color: panel.fill.to_linear_f32_rgba(),
            state_color: [0.0, 0.0, 0.0, 0.0],
            border_color: border_col.to_linear_f32_rgba(),
            ripple_data: [0.0, 0.0, 0.0, 0.0],
            shadow_data: [0.0, 0.0, 0.0, 0.0],
            shadow_key: [0.0; 4],
            notch_data: [0.0, 0.0, panel.border.map_or(0.0, |b| b.1), 0.0],
        });
    }
}
