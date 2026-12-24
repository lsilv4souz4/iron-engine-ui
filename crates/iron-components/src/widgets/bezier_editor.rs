//! # Bézier curve editor
//!
//! Time x progress square with the reference diagonal, the
//! `cubic-bezier(x1, y1, x2, y2)` curve (the same four numbers as CSS and
//! [`CubicBezier`]) and two handles, each connected by a line to its endpoint
//! ((0, 0) and (1, 1)).
//!
//! - `x1` and `x2` stay in `0..=1`; `y1` and `y2` in a configurable range
//!   (default `-0.5..=1.5`, for curves that overshoot the target and come back). The
//!   unit square is `size` dp on a side and the extra range lies above and
//!   below it.
//! - Mouse, touch and pen drag the grabbed handle (no jump: the point where
//!   it was grabbed stays under the pointer). `on_change` on every distinct value and
//!   `on_commit` once on release, like the `on_release` of sliders.
//! - Each handle is its own focus target (Tab visits both), with a 48 dp
//!   touch target. Arrows move by 0.01 (Shift: 0.1): Left/Right the time,
//!   Up/Down the progress; every key that changes the value also commits.
//! - Screen readers read each handle as "Handle 1" with the value "time 42%,
//!   progress 0%" (texts from [`UiStrings`]).
//!
//! The lines and the curve are a vector scene (like the charts), re-recorded
//! only when the value, the size or the theme change; the handles are primitives.
//!
//! Optional:
//! - [`with_preview`](Md3BezierEditor::with_preview): a dot runs along the
//!   curve in a loop and a marker on a track on the right shows the same
//!   position, to see the acceleration. It does not request frames when off, disabled,
//!   off screen or with "reduce motion".
//! - [`with_presets`](Md3BezierEditor::with_presets): a row of
//!   thumbnails below the square; clicking (or Enter/Space) applies the curve and
//!   calls `on_commit`. The thumbnail equal to the current value is marked.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_core::layout::NodeId;

use md3_design::motion::CubicBezier;
use md3_design::BezierEditorMetrics;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{frame_scale_factor, CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::{
    Canvas2D, CanvasColor, LineCap, LineJoin, PaintCommand, Path2D, StrokeStyle, VectorHandle,
    VectorPaint,
};

use iron_engine_core::core::visibility::PaintVisibility;

use super::expressive_support::{
    is_activation_key, key_code, shape, KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_UP,
};

/// Arrow step (Shift: ten times).
const KEY_STEP: f32 = 0.01;
/// Seconds of the dot going from 0 to 1, and held at the end before restarting.
const PREVIEW_MOVE: f32 = 1.2;
const PREVIEW_HOLD: f32 = 0.6;
/// Thumbnail label, in points.
const PRESET_LABEL_PT: u32 = 11;

type CurveCallback = Rc<dyn Fn(CubicBezier)>;

/// Editor of a `cubic-bezier` curve with two draggable handles.
pub struct Md3BezierEditor {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget identifier.
    pub id: WidgetId,
    handle_ids: [WidgetId; 2],
    /// Accessible name of the control.
    pub name: String,
    strings: &'static UiStrings,
    /// Whether the control is disabled.
    pub disabled: bool,
    disabled_bind: Option<Bind<bool>>,
    /// `[x1, y1, x2, y2]`.
    value: [f32; 4],
    y_range: (f32, f32),
    /// Side set by the app; `None` follows the theme.
    size: Option<f32>,
    active: usize,
    dragging: bool,
    /// Difference between the handle and the pointer at the moment it was grabbed.
    grab: (f32, f32),
    focused: bool,
    on_change: Option<CurveCallback>,
    on_commit: Option<CurveCallback>,
    /// Rectangle of the widget in the last frame (the handle events arrive
    /// with the handle's rectangle).
    last_rect: Cell<LayoutRect>,
    /// Recorded lines and curve, with the key that says when to re-record.
    scene: RefCell<Option<(SceneKey, VectorHandle)>>,
    retained: Retained,
    /// Motion preview turned on.
    preview: bool,
    preview_bind: Option<Bind<bool>>,
    /// Seconds within the preview cycle.
    preview_clock: f32,
    reduced: bool,
    visibility: PaintVisibility,
    /// Thumbnails `(label, curve)` and the id of each one.
    presets: Vec<(String, CubicBezier)>,
    preset_ids: Vec<WidgetId>,
    /// Thumbnail with keyboard focus.
    focused_preset: Option<usize>,
}

/// Width, height, value, range, theme revision and disabled state.
type SceneKey = ([u32; 8], u64, bool, [u32; 5]);

impl std::fmt::Debug for Md3BezierEditor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3BezierEditor")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("value", &self.value)
            .field("y_range", &self.y_range)
            .field("active", &self.active)
            .field("dragging", &self.dragging)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3BezierEditor {
    /// Editor with the CSS `ease` curve, `cubic-bezier(0.25, 0.1, 0.25, 1)`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            motion_seen: Default::default(),
            metrics: Default::default(),
            id: WidgetId::next(),
            handle_ids: [WidgetId::next(), WidgetId::next()],
            name: name.into(),
            strings: UiStrings::of(Locale::default()),
            disabled: false,
            disabled_bind: None,
            value: [0.25, 0.1, 0.25, 1.0],
            y_range: (-0.5, 1.5),
            size: None,
            active: 0,
            dragging: false,
            grab: (0.0, 0.0),
            focused: false,
            on_change: None,
            on_commit: None,
            last_rect: Cell::new(LayoutRect::new(0.0, 0.0, 0.0, 0.0)),
            scene: RefCell::new(None),
            retained: Retained::new(),
            preview: false,
            preview_bind: None,
            preview_clock: 0.0,
            reduced: false,
            visibility: PaintVisibility::optimistic(),
            presets: Vec::new(),
            preset_ids: Vec::new(),
            focused_preset: None,
        }
    }

    /// Turns on the motion preview: a dot runs along the curve in a loop and a
    /// marker on a track on the right shows the same position. Fixed or
    /// reactive value (a switch can turn it on and off).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_preview(mut self, preview: impl Into<Prop<bool>>) -> Self {
        let (value, bind) = preview.into().into_parts();
        self.preview = value;
        let flags = self.retained.flags().clone();
        self.preview_bind = bind.map(|b| b.marking(flags, Dirty::LAYOUT | Dirty::PAINT));
        self
    }

    /// Thumbnails of ready-made curves below the square. Clicking applies the
    /// curve (like [`set_curve`](Self::set_curve)) and calls `on_commit`.
    pub fn with_presets(mut self, presets: Vec<(String, CubicBezier)>) -> Self {
        self.preset_ids = presets.iter().map(|_| WidgetId::next()).collect();
        self.presets = presets;
        self
    }

    /// Ids of the thumbnails, in preset order.
    pub fn preset_ids(&self) -> &[WidgetId] {
        &self.preset_ids
    }

    /// Preset equal to the current value, if any.
    pub fn selected_preset(&self) -> Option<usize> {
        self.presets
            .iter()
            .position(|(_, c)| Self::same(*c, self.curve()))
    }

    /// The preview is running now (on, enabled, visible and without
    /// "reduce motion").
    pub fn is_previewing(&self) -> bool {
        self.preview_active() && self.visibility.is_visible()
    }

    /// Position `(time, progress)` of the preview dot, when it appears.
    pub fn preview_point(&self) -> Option<(f32, f32)> {
        self.preview_active().then(|| {
            let t = (self.preview_clock / PREVIEW_MOVE).min(1.0);
            (t, self.curve().evaluate(t))
        })
    }

    /// Rectangle of thumbnail `index`, inside the widget at `rect`.
    pub fn preset_rect(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        let p = self.plot_rect(rect);
        let n = self.presets.len().max(1) as f32;
        let width = ((p.width + self.theme().preview_track * f32::from(u8::from(self.preview))
            - self.theme().preset_gap * (n - 1.0))
            / n)
            .max(self.theme().preset_width.min(self.touch()));
        LayoutRect::new(
            p.x + index as f32 * (width + self.theme().preset_gap),
            rect.y + rect.height - self.theme().preset_height,
            width,
            self.theme().preset_height,
        )
    }

    fn preview_active(&self) -> bool {
        self.preview && !self.disabled && !self.reduced
    }

    fn presets_height(&self) -> f32 {
        if self.presets.is_empty() {
            0.0
        } else {
            self.theme().preset_height + self.theme().preset_gap
        }
    }

    fn same(a: CubicBezier, b: CubicBezier) -> bool {
        let close = |x: f32, y: f32| (x - y).abs() < 1e-4;
        close(a.x1, b.x1) && close(a.y1, b.y1) && close(a.x2, b.x2) && close(a.y2, b.y2)
    }

    fn apply_preset(&mut self, index: usize) -> bool {
        let Some((_, curve)) = self.presets.get(index).cloned() else {
            return false;
        };
        let next = self.clamped([curve.x1, curve.y1, curve.x2, curve.y2]);
        let changed = next != self.value;
        self.value = next;
        if changed {
            if let Some(cb) = &self.on_change {
                cb(self.curve());
            }
        }
        self.commit();
        self.retained.mark(Dirty::PAINT);
        true
    }

    with_id_builder!();

    with_disabled_prop_builder!(
        /// Disables (or enables) the editor, with a fixed or reactive value.
        bind_mark Dirty::PAINT
    );

    /// Initial value `cubic-bezier(x1, y1, x2, y2)` (clamped to the ranges).
    pub fn with_value(mut self, x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        self.value = self.clamped([x1, y1, x2, y2]);
        self
    }

    /// Initial value from a [`CubicBezier`].
    pub fn with_curve(self, curve: CubicBezier) -> Self {
        self.with_value(curve.x1, curve.y1, curve.x2, curve.y2)
    }

    /// Allowed range of `y1` and `y2` (an inverted one is swapped; it must contain
    /// `0..=1`, which is always added).
    pub fn with_y_range(mut self, min: f32, max: f32) -> Self {
        let (min, max) = if min.is_finite() && max.is_finite() {
            (min.min(max), min.max(max))
        } else {
            (-0.5, 1.5)
        };
        self.y_range = (min.min(0.0), max.max(1.0));
        self.value = self.clamped(self.value);
        self
    }

    /// Side of the unit square in dp (default 200, minimum 96).
    pub fn with_size(mut self, size: f32) -> Self {
        if size.is_finite() {
            self.size = Some(size.max(96.0));
        }
        self
    }

    /// Called on every change during the drag (and on every key).
    pub fn with_on_change(mut self, callback: impl Fn(CubicBezier) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Called once when the handle is released and on every key that changes the value: the
    /// moment to record an undo step.
    pub fn with_on_commit(mut self, callback: impl Fn(CubicBezier) + 'static) -> Self {
        self.on_commit = Some(Rc::new(callback));
        self
    }

    /// Current curve.
    pub fn curve(&self) -> CubicBezier {
        let [x1, y1, x2, y2] = self.value;
        CubicBezier::new(x1, y1, x2, y2)
    }

    /// Current value `[x1, y1, x2, y2]`.
    pub fn value(&self) -> [f32; 4] {
        self.value
    }

    /// Range of `y1` and `y2`.
    pub fn y_range(&self) -> (f32, f32) {
        self.y_range
    }

    /// Programmatic change (clamped to the ranges); silent.
    pub fn set_curve(&mut self, curve: CubicBezier) {
        self.value = self.clamped([curve.x1, curve.y1, curve.x2, curve.y2]);
        self.retained.mark(Dirty::PAINT);
    }

    /// Ids of the handles (focus targets, hit boxes and semantic nodes).
    pub fn handle_ids(&self) -> [WidgetId; 2] {
        self.handle_ids
    }

    /// Handle that receives the keyboard (0 or 1).
    pub fn active_handle(&self) -> usize {
        self.active
    }

    /// Whether a handle is being dragged.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Area of the `0..=1` square x `y` range inside the widget.
    pub fn plot_rect(&self, rect: LayoutRect) -> LayoutRect {
        let m = self.margin();
        let track = if self.preview {
            self.theme().preview_track
        } else {
            0.0
        };
        LayoutRect::new(
            rect.x + m,
            rect.y + m,
            (rect.width - 2.0 * m - track).max(1.0),
            (rect.height - 2.0 * m - self.presets_height()).max(1.0),
        )
    }

    /// Widget point of a curve `(time, progress)` coordinate.
    pub fn point_of(&self, rect: LayoutRect, x: f32, y: f32) -> (f32, f32) {
        let p = self.plot_rect(rect);
        let (lo, hi) = self.y_range;
        (p.x + x * p.width, p.y + (hi - y) / (hi - lo) * p.height)
    }

    /// `(time, progress)` coordinate of a widget point, unclamped.
    pub fn value_at(&self, rect: LayoutRect, px: f32, py: f32) -> (f32, f32) {
        let p = self.plot_rect(rect);
        let (lo, hi) = self.y_range;
        ((px - p.x) / p.width, hi - (py - p.y) / p.height * (hi - lo))
    }

    /// Center of handle `handle` (0 or 1).
    pub fn handle_center(&self, rect: LayoutRect, handle: usize) -> (f32, f32) {
        let (x, y) = self.handle_value(handle);
        self.point_of(rect, x, y)
    }

    /// Touch target of the handle: a 48 dp square around it.
    pub fn handle_hit_rect(&self, rect: LayoutRect, handle: usize) -> LayoutRect {
        let (cx, cy) = self.handle_center(rect, handle);
        let t = self.touch();
        LayoutRect::new(cx - t * 0.5, cy - t * 0.5, t, t)
    }

    /// Theme sizes of the editor, as of the last layout.
    fn theme(&self) -> BezierEditorMetrics {
        self.metrics.components().bezier_editor
    }

    /// Side of the unit square: the app's, or the theme's.
    fn size(&self) -> f32 {
        self.size.unwrap_or(self.theme().size)
    }

    fn touch(&self) -> f32 {
        self.metrics
            .components()
            .touch_target
            .max(self.theme().handle_pressed * 2.0)
    }

    fn margin(&self) -> f32 {
        self.touch() * 0.5
    }

    fn handle_value(&self, handle: usize) -> (f32, f32) {
        if handle == 0 {
            (self.value[0], self.value[1])
        } else {
            (self.value[2], self.value[3])
        }
    }

    fn clamped(&self, v: [f32; 4]) -> [f32; 4] {
        let (lo, hi) = self.y_range;
        let fix = |n: f32, old: f32| if n.is_finite() { n } else { old };
        [
            fix(v[0], self.value[0]).clamp(0.0, 1.0),
            fix(v[1], self.value[1]).clamp(lo, hi),
            fix(v[2], self.value[2]).clamp(0.0, 1.0),
            fix(v[3], self.value[3]).clamp(lo, hi),
        ]
    }

    /// Moves handle `handle` to `(x, y)` (clamped); true when it changed.
    fn move_handle(&mut self, handle: usize, x: f32, y: f32) -> bool {
        let [x1, y1, x2, y2] = self.value;
        let next = self.clamped(if handle == 0 {
            [x, y, x2, y2]
        } else {
            [x1, y1, x, y]
        });
        if next == self.value {
            return false;
        }
        self.value = next;
        if let Some(cb) = &self.on_change {
            cb(self.curve());
        }
        true
    }

    fn commit(&self) {
        if let Some(cb) = &self.on_commit {
            cb(self.curve());
        }
    }

    /// Handle under the point (the top one, the second, wins a tie).
    fn handle_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        let reach = self.touch() * 0.5;
        (0..2)
            .rev()
            .map(|h| {
                let (cx, cy) = self.handle_center(rect, h);
                (h, ((cx - x).powi(2) + (cy - y).powi(2)).sqrt())
            })
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(h, _)| h)
    }

    fn sync_props(&mut self) -> bool {
        let changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        if changed {
            self.retained.mark(Dirty::PAINT);
        }
        let preview = Bind::sync(self.preview_bind.as_ref(), &mut self.preview);
        if preview {
            self.preview_clock = 0.0;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        changed || preview
    }

    fn percent(v: f32) -> String {
        format!("{:.0}%", v * 100.0)
    }

    /// Lines and curve, in widget-local coordinates.
    fn record(&self, rect: LayoutRect, theme: &ThemeManager) -> VectorHandle {
        let s = theme.scheme();
        let local = LayoutRect::new(0.0, 0.0, rect.width, rect.height);
        let color = |argb: md3_design::color::Argb| CanvasColor::from_argb(argb.0);
        let (curve_color, guide) = if self.disabled {
            (color(s.outline), color(s.outline_variant))
        } else {
            (color(s.primary), color(s.outline_variant))
        };
        let mut c = Canvas2D::recording(rect.width, rect.height, frame_scale_factor());
        let p = self.plot_rect(local);
        c.fill_rect(p, color(s.surface_container_highest));
        // Unit square and reference diagonal.
        let (x0, y0) = self.point_of(local, 0.0, 0.0);
        let (x1, y1) = self.point_of(local, 1.0, 1.0);
        let mut unit = Path2D::new();
        unit.rect(LayoutRect::new(x0, y1, x1 - x0, y0 - y1));
        c.stroke_path(&unit, &StrokeStyle::new(1.0), &VectorPaint::Solid(guide));
        c.stroke_line((x0, y0), (x1, y1), 1.0, guide);
        // Lines from the handles to the endpoints.
        let (h0, h1) = (self.handle_center(local, 0), self.handle_center(local, 1));
        let arm = color(s.on_surface_variant);
        c.stroke_line((x0, y0), h0, 1.5, arm);
        c.stroke_line((x1, y1), h1, 1.5, arm);
        // The curve.
        let mut curve = Path2D::new();
        curve
            .move_to(x0, y0)
            .cubic_to(h0.0, h0.1, h1.0, h1.1, x1, y1);
        let mut style = StrokeStyle::new(3.0);
        style.cap = LineCap::Round;
        // The curve becomes many short segments: round joins, no spikes.
        style.join = LineJoin::Round;
        c.stroke_path(&curve, &style, &VectorPaint::Solid(curve_color));
        // Preview track: progress from 0 to 1 on the same scale as the square.
        if self.preview {
            let track_x = p.x + p.width + self.theme().preview_track * 0.5;
            c.stroke_line((track_x, y0), (track_x, y1), 2.0, guide);
        }
        // Thumbnails: background and curve of each preset (the border and label go in the
        // primitives and the text).
        for (index, (_, preset)) in self.presets.iter().enumerate() {
            let tile = self.preset_rect(local, index);
            let thumb = LayoutRect::new(tile.x + 8.0, tile.y + 6.0, tile.width - 16.0, 28.0);
            c.fill_rect(tile, color(s.surface_container));
            let (ax, ay) = (thumb.x, thumb.y + thumb.height);
            let (bx, by) = (thumb.x + thumb.width, thumb.y);
            let at = |x: f32, y: f32| (ax + x * (bx - ax), ay + y * (by - ay));
            let (c1, c2) = (at(preset.x1, preset.y1), at(preset.x2, preset.y2));
            let mut mini = Path2D::new();
            mini.move_to(ax, ay)
                .cubic_to(c1.0, c1.1, c2.0, c2.1, bx, by);
            let mut thin = StrokeStyle::new(2.0);
            thin.cap = LineCap::Round;
            thin.join = LineJoin::Round;
            c.stroke_path(&mini, &thin, &VectorPaint::Solid(curve_color));
        }
        c.finish_recording()
            .unwrap_or_else(|| iron_engine_core::scene::VectorScene::new(rect.width, rect.height))
            .into_handle()
    }

    fn scene_key(&self, rect: LayoutRect, theme: &ThemeManager) -> SceneKey {
        let [a, b, c, d] = self.value;
        let m = self.theme();
        (
            [
                rect.width.to_bits(),
                rect.height.to_bits(),
                a.to_bits(),
                b.to_bits(),
                c.to_bits(),
                d.to_bits(),
                self.y_range.0.to_bits(),
                self.y_range.1.to_bits(),
            ],
            theme.revision(),
            self.disabled,
            [
                m.preview_track.to_bits(),
                m.preset_width.to_bits(),
                m.preset_height.to_bits(),
                m.preset_gap.to_bits(),
                m.handle_pressed.to_bits(),
            ],
        )
    }
}

impl Widget for Md3BezierEditor {
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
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

    /// With the preview running, `tick` is visited every frame (it itself
    /// returns `false` when the widget is off screen).
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && !self.preview_active()
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.sync_props();
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        let m = self.margin() * 2.0;
        let (lo, hi) = self.y_range;
        let track = if self.preview {
            self.theme().preview_track
        } else {
            0.0
        };
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(self.size() + m + track))
            .with_height(CssValue::Dp(
                self.size() * (hi - lo) + m + self.presets_height(),
            ));
        style.flex_shrink = 0.0;
        let key = iron_engine_core::layout::engine::layout_key(&(
            self.size().to_bits(),
            lo.to_bits(),
            hi.to_bits(),
            self.preview,
            self.presets.len(),
        ));
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    /// The handles; the lines and the curve go in [`Widget::ordered_paint`].
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.visibility.note(rect, clip);
        let s = theme.scheme();
        let fill = if self.disabled { s.outline } else { s.primary };
        // Thumbnails: border of the marked one and focus ring.
        let selected = self.selected_preset();
        for index in 0..self.presets.len() {
            let tile = self.preset_rect(rect, index);
            let (border, width) = if selected == Some(index) {
                (s.primary, 2.0)
            } else {
                (s.outline_variant, 1.0)
            };
            out.push(shape(
                tile,
                clip,
                [8.0; 4],
                md3_design::color::Argb::TRANSPARENT,
                border,
                width,
            ));
            if self.focused_preset == Some(index) && !self.disabled {
                let ring = LayoutRect::new(
                    tile.x - 3.0,
                    tile.y - 3.0,
                    tile.width + 6.0,
                    tile.height + 6.0,
                );
                out.push(shape(
                    ring,
                    clip,
                    [11.0; 4],
                    md3_design::color::Argb::TRANSPARENT,
                    s.secondary,
                    2.0,
                ));
            }
        }
        // Preview: the dot on the curve and the marker on the track, at the same height.
        if let Some((t, y)) = self.preview_point() {
            let (px, py) = self.point_of(rect, t, y);
            let plot = self.plot_rect(rect);
            let track_x = plot.x + plot.width + self.theme().preview_track * 0.5;
            for (cx, r) in [(px, 5.0), (track_x, 7.0)] {
                out.push(shape(
                    LayoutRect::new(cx - r, py - r, r * 2.0, r * 2.0),
                    clip,
                    [r; 4],
                    s.tertiary,
                    md3_design::color::Argb::TRANSPARENT,
                    0.0,
                ));
            }
        }
        for handle in 0..2 {
            let (cx, cy) = self.handle_center(rect, handle);
            let pressed = self.dragging && self.active == handle;
            let r = if pressed {
                self.theme().handle_pressed
            } else {
                self.theme().handle
            };
            if self.focused && self.active == handle && !self.disabled {
                let ring = r + 4.0;
                out.push(shape(
                    LayoutRect::new(cx - ring, cy - ring, ring * 2.0, ring * 2.0),
                    clip,
                    [ring; 4],
                    md3_design::color::Argb::TRANSPARENT,
                    s.secondary,
                    2.0,
                ));
            }
            out.push(shape(
                LayoutRect::new(cx - r, cy - r, r * 2.0, r * 2.0),
                clip,
                [r; 4],
                fill,
                s.surface,
                2.0,
            ));
        }
    }

    /// Thumbnail labels.
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let color = theme.scheme().on_surface_variant.to_linear_f32_rgba();
        for (index, (label, _)) in self.presets.iter().enumerate() {
            let tile = self.preset_rect(rect, index);
            out.push(TextDrawCommand::text(
                label.as_str(),
                tile.x + 8.0,
                tile.y + tile.height - 8.0,
                PRESET_LABEL_PT,
                color,
                clip.intersect(tile).to_array(),
            ));
        }
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced != reduced {
            self.reduced = reduced;
            self.retained.mark(Dirty::PAINT);
        }
    }

    fn requires_ordered_paint(&self) -> bool {
        true
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<PaintCommand>,
    ) {
        if !overlay {
            let key = self.scene_key(rect, theme);
            let mut cached = self.scene.borrow_mut();
            if !matches!(cached.as_ref(), Some((k, _)) if *k == key) {
                *cached = Some((key, self.record(rect, theme)));
            }
            if let Some(cmd) = cached
                .as_ref()
                .and_then(|(_, h)| h.paint_command(rect, clip))
            {
                out.push(cmd);
            }
        }
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
    }

    /// The handles have their own hit boxes; the widget itself does not.
    fn is_hit_testable(&self) -> bool {
        false
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hit_boxes: &mut Vec<WidgetHitBox>,
        box_map: &mut LayoutBoxes,
    ) {
        self.last_rect.set(rect);
        for (handle, id) in self.handle_ids.iter().enumerate() {
            let r = self.handle_hit_rect(rect, handle);
            hit_boxes.push(WidgetHitBox {
                geometry: None,
                id: *id,
                rect: r,
                clip,
                z_layer: 0,
                is_focusable: !self.disabled,
            });
            box_map.insert(*id, r);
        }
        for (index, id) in self.preset_ids.iter().enumerate() {
            let r = self.preset_rect(rect, index);
            hit_boxes.push(WidgetHitBox {
                geometry: None,
                id: *id,
                rect: r,
                clip,
                z_layer: 0,
                is_focusable: !self.disabled,
            });
            box_map.insert(*id, r);
        }
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        if let Some(index) = self.preset_ids.iter().position(|id| *id == target) {
            let response = self.preset_event(index, event);
            if response != EventResponse::Ignored {
                self.retained.mark(Dirty::PAINT);
            }
            return response;
        }
        let handle = self.handle_ids.iter().position(|id| *id == target);
        if target != self.id && handle.is_none() {
            return EventResponse::Ignored;
        }
        let rect = match handle {
            Some(i) => {
                if matches!(
                    event.kind,
                    DomEventKind::Focus | DomEventKind::KeyDown { .. }
                ) {
                    self.active = i;
                }
                self.last_rect.get()
            }
            None => rect,
        };
        self.handle_event(event, rect)
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.last_rect.set(rect);
        let response = self.route(event, rect);
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.handle_ids
            .get(self.active)
            .copied()
            .filter(|_| self.dragging)
    }

    fn is_focusable(&self) -> bool {
        false
    }

    /// The two handles and the preset chips take the focus under ids of
    /// their own: a focus trap around the editor holds them.
    fn visit_focus_parts(&self, visit: &mut dyn FnMut(WidgetId)) {
        for id in self.handle_ids.iter().chain(&self.preset_ids) {
            visit(*id);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.sync_props();
        if !self.is_previewing() || !dt.is_finite() || dt <= 0.0 {
            return false;
        }
        self.preview_clock = (self.preview_clock + dt) % (PREVIEW_MOVE + PREVIEW_HOLD);
        self.retained.mark(Dirty::PAINT);
        true
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        Bind::wake(self.preview_bind.as_ref(), &wake);
        // When it becomes visible again, the preview asks for its own frame.
        self.visibility.set_wakeup(wake);
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.name.clone())
                .with_disabled(self.disabled),
        )
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        self.handle_ids
            .iter()
            .enumerate()
            .map(|(handle, id)| {
                let (x, y) = self.handle_value(handle);
                let n = (handle + 1).to_string();
                AccessibleNode::new(
                    *id,
                    AccessibilityRole::Slider,
                    self.handle_hit_rect(rect, handle),
                )
                .with_label(fill(self.strings.bezier_handle_template, &[&n]))
                .with_value(fill(
                    self.strings.bezier_value_template,
                    &[&Self::percent(x), &Self::percent(y)],
                ))
                .with_focusable(!self.disabled)
                .with_focused(self.focused && self.active == handle && !self.disabled)
                .with_disabled(self.disabled)
            })
            .chain(self.presets.iter().zip(&self.preset_ids).enumerate().map(
                |(index, ((label, _), id))| {
                    AccessibleNode::new(
                        *id,
                        AccessibilityRole::RadioButton,
                        self.preset_rect(rect, index),
                    )
                    .with_label(label.clone())
                    .with_selected(self.selected_preset() == Some(index))
                    .with_focusable(!self.disabled)
                    .with_focused(self.focused_preset == Some(index) && !self.disabled)
                    .with_disabled(self.disabled)
                },
            ))
            .collect()
    }
}

impl Md3BezierEditor {
    /// Events of a thumbnail: focus, click (on release) and Enter/Space.
    fn preset_event(&mut self, index: usize, event: &DomEvent) -> EventResponse {
        match event.kind {
            DomEventKind::Focus => {
                self.focused_preset = Some(index);
                return EventResponse::Handled;
            }
            DomEventKind::Blur => {
                self.focused_preset = None;
                return EventResponse::Handled;
            }
            _ => {}
        }
        if self.disabled {
            return EventResponse::Ignored;
        }
        match event.kind {
            // The host sends Click after a PointerUp on the same tile: the
            // preset is applied once, on the click.
            DomEventKind::PointerDown { .. } | DomEventKind::PointerUp { .. } => {
                EventResponse::Consumed
            }
            DomEventKind::Click => {
                self.apply_preset(index);
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { .. } if is_activation_key(event) => {
                self.apply_preset(index);
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }

    fn route(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                if self.dragging {
                    self.dragging = false;
                    self.commit();
                }
                return EventResponse::Handled;
            }
            DomEventKind::PointerCancel => {
                self.dragging = false;
                return EventResponse::Handled;
            }
            _ => {}
        }
        if self.disabled {
            return EventResponse::Ignored;
        }
        match &event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::PointerDown { x, y, .. } => {
                let Some(handle) = self.handle_at(rect, *x, *y) else {
                    return EventResponse::Ignored;
                };
                let (cx, cy) = self.handle_center(rect, handle);
                self.active = handle;
                self.dragging = true;
                self.grab = (cx - x, cy - y);
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { x, y } if self.dragging => {
                let (vx, vy) = self.value_at(rect, x + self.grab.0, y + self.grab.1);
                self.move_handle(self.active, vx, vy);
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.dragging => {
                self.dragging = false;
                self.commit();
                EventResponse::Consumed
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                if let Some(i) = self.handle_ids.iter().position(|id| id == target) {
                    self.active = i;
                    return EventResponse::Handled;
                }
                // A screen reader focusing or activating a preset tile.
                let Some(index) = self.preset_ids.iter().position(|id| id == target) else {
                    return EventResponse::Ignored;
                };
                self.focused_preset = Some(index);
                if *activate && !self.disabled {
                    self.apply_preset(index);
                }
                self.retained.mark(Dirty::PAINT);
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { shift, .. } => {
                let step = if *shift { KEY_STEP * 10.0 } else { KEY_STEP };
                let (dx, dy) = match key_code(event) {
                    Some(KEY_RIGHT) => (step, 0.0),
                    Some(KEY_LEFT) => (-step, 0.0),
                    Some(KEY_UP) => (0.0, step),
                    Some(KEY_DOWN) => (0.0, -step),
                    _ => return EventResponse::Ignored,
                };
                let (x, y) = self.handle_value(self.active);
                // Rounds to the hundredth: ten steps of 0.01 give exactly 0.10.
                let snap = |v: f32| (v * 100.0).round() / 100.0;
                if self.move_handle(self.active, snap(x + dx), snap(y + dy)) {
                    self.commit();
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}
