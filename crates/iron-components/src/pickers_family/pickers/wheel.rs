//! Wheel pickers (iOS style): [`Md3Wheel`], [`Md3DateWheel`] and
//! [`Md3TimeWheel`].
//!
//! A wheel is a column of texts that spins vertically: the chosen item
//! sits in the center, inside a highlighted band, and the neighbors fade out
//! gradually toward the edges. Dragging follows the finger and, on release, the column
//! snaps to the nearest item with a spring (or immediately, with reduced
//! motion). The mouse wheel moves one item per click; the keyboard uses
//! Up/Down/PageUp/PageDown/Home/End. At rest, the wheel costs nothing:
//! `tick` returns `false` as soon as it settles.

use super::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;

use iron_engine_core::core::dirty::{Dirty, Retained};
use md3_design::motion::{SpringPreset, SpringSolver};

/// Item-change callback of a wheel: the chosen index.
pub type WheelChangeCallback = Arc<dyn Fn(usize)>;
/// Date-change callback of a [`Md3DateWheel`].
pub type DateWheelChangeCallback = Arc<dyn Fn(CalendarDate)>;
/// Time-change callback of a [`Md3TimeWheel`]: `(hours 0..23, minutes)`.
pub type TimeWheelChangeCallback = Arc<dyn Fn(u32, u32)>;

/// Visible rows (the middle one is the chosen one).
const VISIBLE_ROWS: usize = 5;
/// Minimum distance, in dp, for a touch to become a drag.
const DRAG_SLOP: f32 = 4.0;
/// How far a non-cyclic column may go past the end when dragging, in items.
const OVERSCROLL: f32 = 0.4;
/// Half-visible rows drawn beyond the 5, so the spin does not "flicker".
const EXTRA_ROWS: i64 = 1;

use iron_controls::widget_kit::expressive_support::{
    KEY_DOWN, KEY_END, KEY_HOME, KEY_LEFT, KEY_PAGE_DOWN, KEY_PAGE_UP, KEY_RIGHT, KEY_UP,
};

/// Height of the wheel for rows of `row_height` dp.
fn wheel_height(row_height: f32) -> f32 {
    row_height * VISIBLE_ROWS as f32
}

fn quad(
    bounds: [f32; 4],
    clip: LayoutRect,
    radius: f32,
    bg: [f32; 4],
    border: [f32; 4],
) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds,
        clip_bounds: clip.to_array(),
        corner_radii: [radius; 4],
        bg_color: bg,
        state_color: [0.0; 4],
        border_color: border,
        ripple_data: [0.0; 4],
        shadow_data: [0.0; 4],
        shadow_key: [0.0; 4],
        notch_data: [0.0; 4],
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct DragState {
    start_y: f32,
    start_pos: f32,
    moved: bool,
}

/// A wheel column with texts.
///
/// The continuous position of the column (in items) lives in a spring; the chosen index
/// ([`selected`](Md3Wheel::selected)) only changes when the choice settles: on
/// drag release, on each key press, wheel click or tap on a row.
#[derive(Clone)]
pub struct Md3Wheel {
    id: WidgetId,
    items: Vec<String>,
    selected: usize,
    cyclic: bool,
    label: String,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    on_change: Option<WheelChangeCallback>,
    metrics: UiMetrics,
    spring: SpringSolver,
    drag: Option<DragState>,
    swallow_click: bool,
    is_focused: bool,
    reduced_motion: bool,
    retained: Retained,
}

impl std::fmt::Debug for Md3Wheel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Wheel")
            .field("id", &self.id)
            .field("items", &self.items.len())
            .field("selected", &self.selected)
            .field("cyclic", &self.cyclic)
            .finish()
    }
}

impl Default for Md3Wheel {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Md3Wheel {
    /// Creates a wheel with the texts `items`, with the first one chosen.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(items: Vec<String>) -> Self {
        Self {
            id: WidgetId::next(),
            items,
            selected: 0,
            cyclic: false,
            label: String::new(),
            label_bind: None,
            on_change: None,
            metrics: UiMetrics::default(),
            spring: SpringSolver::new(0.0, SpringPreset::DefaultSpatial).with_rest_threshold(0.002),
            drag: None,
            swallow_click: false,
            is_focused: false,
            reduced_motion: false,
            retained: Retained::new(),
        }
    }

    /// Wraps back to the start after the last item (for example, minutes).
    pub fn with_cyclic(mut self, cyclic: bool) -> Self {
        self.cyclic = cyclic;
        self
    }

    /// Accessible label of the wheel: a fixed text or a signal the wheel
    /// follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(
        mut self,
        label: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = label;
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// Initial index (builder; does not call the callback).
    pub fn with_selected(mut self, index: usize) -> Self {
        self.set_selected(index);
        self
    }

    /// Callback invoked once per settled change of the chosen item.
    pub fn with_on_change(mut self, f: impl Fn(usize) + 'static) -> Self {
        self.on_change = Some(Arc::new(f));
        self
    }

    /// Index of the chosen item.
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Text of the chosen item, if there are items.
    pub fn selected_text(&self) -> Option<&str> {
        self.items.get(self.selected).map(String::as_str)
    }

    /// Items of the wheel.
    pub fn items(&self) -> &[String] {
        &self.items
    }

    /// Changes the chosen item programmatically (clamped; does not call the callback).
    pub fn set_selected(&mut self, index: usize) {
        self.selected = index.min(self.items.len().saturating_sub(1));
        self.jump_to(self.selected as f32);
    }

    /// Changes the items; the choice is clamped to the new size (no callback).
    pub fn set_items(&mut self, items: Vec<String>) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self.items = items;
        self.set_selected(self.selected);
    }

    /// Whether the wheel is at rest (no spring or drag).
    pub fn is_settled(&self) -> bool {
        self.drag.is_none()
            && self.spring.position == self.spring.target
            && self.spring.velocity == 0.0
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn jump_to(&mut self, pos: f32) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self.spring.position = pos;
        self.spring.target = pos;
        self.spring.velocity = 0.0;
    }

    fn wrap(&self, index: i64) -> Option<usize> {
        let n = self.len() as i64;
        if n == 0 {
            None
        } else if self.cyclic {
            Some(index.rem_euclid(n) as usize)
        } else if (0..n).contains(&index) {
            Some(index as usize)
        } else {
            None
        }
    }

    /// Takes the column to the integer position `target` and settles the choice.
    fn commit_to(&mut self, target: i64, notify: bool) {
        let n = self.len() as i64;
        if n == 0 {
            return;
        }
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        let target = if self.cyclic {
            target
        } else {
            target.clamp(0, n - 1)
        };
        self.spring.set_target(target as f32);
        if self.reduced_motion {
            self.jump_to(target as f32);
        }
        if let Some(index) = self.wrap(target) {
            if index != self.selected {
                self.selected = index;
                if notify {
                    iron_controls::widget_kit::feedback::selection();
                    if let Some(cb) = &self.on_change {
                        cb(index);
                    }
                }
            }
        }
    }

    fn step_by(&mut self, delta: i64) {
        let base = self.spring.target.round() as i64;
        self.commit_to(base.saturating_add(delta), true);
    }

    fn center_y(rect: LayoutRect) -> f32 {
        rect.y + rect.height * 0.5
    }

    /// Height of each row, from the theme.
    fn row_height(&self) -> f32 {
        self.metrics.components().wheel.row_height
    }

    fn band(&self, rect: LayoutRect) -> [f32; 4] {
        let inset = 4.0_f32.min(rect.width * 0.25);
        [
            rect.x + inset,
            Self::center_y(rect) - self.row_height() * 0.5,
            (rect.width - inset * 2.0).max(0.0),
            self.row_height(),
        ]
    }

    /// Visible rows: `(item index, offset in rows from the center)`.
    fn visible_rows(&self) -> Vec<(usize, f32)> {
        let pos = self.spring.position;
        let base = pos.round() as i64;
        let half = (VISIBLE_ROWS / 2) as i64 + EXTRA_ROWS;
        (-half..=half)
            .filter_map(|k| {
                let raw = base + k;
                self.wrap(raw).map(|i| (i, raw as f32 - pos))
            })
            .collect()
    }

    fn accessible_range(&self) -> iron_engine_core::core::accessibility::AccessibleRange {
        iron_engine_core::core::accessibility::AccessibleRange::new(
            self.selected as f64,
            0.0,
            self.len().saturating_sub(1) as f64,
        )
        .with_step(1.0)
    }

    fn node_at(&self, rect: LayoutRect) -> iron_engine_core::core::accessibility::AccessibleNode {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        AccessibleNode::new(self.id, AccessibilityRole::Slider, rect)
            .with_label(self.label.clone())
            .with_value(self.selected_text().unwrap_or_default().to_string())
            .with_range(self.accessible_range())
            .with_focusable(true)
            .with_focused(self.is_focused)
    }

    fn paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
        highlight: bool,
    ) {
        let s = theme.scheme();
        let border = if highlight {
            s.primary.to_linear_f32_rgba()
        } else {
            [0.0; 4]
        };
        out.push(quad(
            self.band(rect),
            clip.intersect(rect),
            12.0,
            s.secondary_container.to_linear_f32_rgba(),
            border,
        ));
    }

    fn paint_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let center = self.metrics.type_style(TypeRole::TitleLarge);
        let side = self.metrics.type_style(TypeRole::BodyLarge);
        let clip = clip.intersect(rect).to_array();
        let cy = Self::center_y(rect);
        let max_dist = (VISIBLE_ROWS / 2) as f32 + 0.5;
        for (index, offset) in self.visible_rows() {
            let Some(text) = self.items.get(index) else {
                continue;
            };
            let dist = offset.abs();
            let style = if dist < 0.5 { &center } else { &side };
            let base = if dist < 0.5 {
                s.on_secondary_container
            } else {
                s.on_surface_variant
            };
            let mut color = base.to_linear_f32_rgba();
            let fade = (1.0 - dist / max_dist).clamp(0.0, 1.0);
            if let Some(a) = color.get_mut(3) {
                *a *= fade * fade.max(0.35);
            }
            let w = TextLayout::shape_styled(text, style).width;
            let y = cy + offset * self.row_height();
            out.push(TextDrawCommand::styled(
                text.clone(),
                rect.x + (rect.width - w) * 0.5,
                y + baseline_offset(style.size),
                style,
                color,
                clip,
            ));
        }
    }

    fn step_spring(&mut self, dt: f32) -> bool {
        if self.drag.is_some() {
            return false;
        }
        if self.is_settled() {
            return false;
        }
        let moving = self.spring.step(dt);
        if !moving {
            let target = self.spring.target;
            // Cyclic: brings the position back near 0..n, with no visible jumps.
            let rebased = match self.wrap(target.round() as i64) {
                Some(i) if self.cyclic => i as f32,
                _ => target,
            };
            self.jump_to(rebased);
        }
        moving
    }

    fn on_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, drag, hover rows and the spring target all change the picture.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        match &event.kind {
            DomEventKind::Focus => {
                self.is_focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.is_focused = false;
                if self.drag.take().is_some() {
                    self.commit_to(self.spring.position.round() as i64, true);
                }
                EventResponse::Handled
            }
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } => {
                let n = self.len() as i64;
                if n == 0 {
                    return EventResponse::Ignored;
                }
                let current = self.spring.target.round() as i64;
                match *key_code {
                    KEY_UP => self.step_by(-1),
                    KEY_DOWN => self.step_by(1),
                    KEY_PAGE_UP => self.step_by(-(VISIBLE_ROWS as i64)),
                    KEY_PAGE_DOWN => self.step_by(VISIBLE_ROWS as i64),
                    KEY_HOME => {
                        let delta = -(self.selected as i64);
                        self.commit_to(current + delta, true);
                    }
                    KEY_END => {
                        let delta = n - 1 - self.selected as i64;
                        self.commit_to(current + delta, true);
                    }
                    _ => return EventResponse::Ignored,
                }
                EventResponse::Consumed
            }
            DomEventKind::Wheel { .. } => {
                let (_, down) = event.kind.wheel_travel().unwrap_or_default();
                if down == 0.0 || self.len() == 0 {
                    return EventResponse::Ignored;
                }
                self.step_by(if down > 0.0 { 1 } else { -1 });
                EventResponse::Consumed
            }
            DomEventKind::AccessibilitySetValue(text) => match text.trim().parse::<f64>() {
                Ok(v) if v.is_finite() && self.len() > 0 => {
                    let target = (v.round().max(0.0) as usize).min(self.len() - 1);
                    let delta = target as i64 - self.selected as i64;
                    let current = self.spring.target.round() as i64;
                    self.commit_to(current + delta, true);
                    EventResponse::Consumed
                }
                _ => EventResponse::Ignored,
            },
            DomEventKind::PointerDown { x, y, .. } => {
                self.swallow_click = false;
                if !rect.contains_point(*x, *y) || self.len() == 0 {
                    return EventResponse::Ignored;
                }
                let pos = self.spring.position;
                self.jump_to(pos);
                self.drag = Some(DragState {
                    start_y: *y,
                    start_pos: pos,
                    moved: false,
                });
                EventResponse::Consumed
            }
            DomEventKind::PointerMove { y, .. } => {
                let Some(mut drag) = self.drag else {
                    return EventResponse::Ignored;
                };
                let dy = *y - drag.start_y;
                if dy.abs() > DRAG_SLOP {
                    drag.moved = true;
                }
                if drag.moved {
                    let mut pos = drag.start_pos - dy / self.row_height();
                    if !self.cyclic {
                        let last = self.len().saturating_sub(1) as f32;
                        pos = pos.clamp(-OVERSCROLL, last + OVERSCROLL);
                    }
                    self.jump_to(pos);
                }
                self.drag = Some(drag);
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { y, .. } => {
                let Some(drag) = self.drag.take() else {
                    return EventResponse::Ignored;
                };
                self.swallow_click = true;
                if drag.moved {
                    self.commit_to(self.spring.position.round() as i64, true);
                } else {
                    let row = ((*y - Self::center_y(rect)) / self.row_height()).round() as i64;
                    if row != 0 {
                        self.step_by(row);
                    }
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                if self.drag.take().is_some() {
                    self.commit_to(self.spring.position.round() as i64, true);
                    return EventResponse::Consumed;
                }
                EventResponse::Ignored
            }
            DomEventKind::Click => {
                if std::mem::take(&mut self.swallow_click) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            _ => EventResponse::Ignored,
        }
    }
}

/// Node of a wheel or a row of wheels. The height comes from the theme, which
/// the retained layout already tracks, so the style (with the minimum width)
/// is the whole layout key.
fn wheel_layout(
    engine: &mut LayoutEngine,
    ctx: &CssContext,
    min_width: f32,
    retained: &mut Retained,
) -> NodeId {
    let row_height = ctx.ui_metrics.components().wheel.row_height;
    let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
    style.min_width = CssValue::Dp(min_width);
    style.flex_shrink = 0.0;
    if let Some(node) = retained.recall(engine, ctx, &style, u64::from(row_height.to_bits())) {
        return node;
    }
    let start = engine.slot_cursor();
    let node = engine
        .create_height_measured_node(&style, ctx, move |_| wheel_height(row_height))
        .unwrap_or_else(|_| engine.fallback_leaf_node());
    retained.record(
        engine,
        start,
        node,
        ctx,
        &style,
        u64::from(row_height.to_bits()),
    )
}

impl Widget for Md3Wheel {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::role(
            theme,
            rect,
            md3_design::tokens::CornerRole::Medium,
            md3_design::shape::CornerSides::All,
        )
    }
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        Some(self.node_at(rect))
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.drag.is_some().then_some(self.id)
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = reduced;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        if reduced {
            self.jump_to(self.spring.target);
        }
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
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.is_settled()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        iron_controls::widget_kit::expressive_support::sync_spring(
            &mut self.spring,
            SpringPreset::DefaultSpatial,
            &ctx.motion,
        );
        if self.metrics != ctx.ui_metrics {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.metrics = ctx.ui_metrics;
        wheel_layout(engine, ctx, 64.0, &mut self.retained)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.paint(rect, clip, theme, instances, false);
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.paint_text(rect, clip, theme, text_commands);
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.label_bind.as_ref(), &wake);
    }
    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self
            .label_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.label = label;
        }
        self.step_spring(dt)
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.on_event(event, rect)
    }
}

/// Row of wheels with one column in focus; base of the date and time pickers.
#[derive(Clone, Debug)]
struct WheelRow {
    /// Wheels in display order (left to right).
    wheels: Vec<Md3Wheel>,
    /// Width weight of each column.
    weights: Vec<f32>,
    focus_col: usize,
    pressed_col: Option<usize>,
    is_focused: bool,
}

impl WheelRow {
    fn new() -> Self {
        Self {
            wheels: Vec::new(),
            weights: Vec::new(),
            focus_col: 0,
            pressed_col: None,
            is_focused: false,
        }
    }

    fn col_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let total: f32 = self.weights.iter().sum::<f32>().max(f32::EPSILON);
        let gap = 4.0;
        let free = (rect.width - gap * self.weights.len().saturating_sub(1) as f32).max(0.0);
        let mut x = rect.x;
        self.weights
            .iter()
            .map(|w| {
                let width = free * w / total;
                let r = LayoutRect {
                    x,
                    y: rect.y,
                    width,
                    height: rect.height,
                };
                x += width + gap;
                r
            })
            .collect()
    }

    fn col_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        self.col_rects(rect)
            .iter()
            .position(|r| r.contains_point(x, y))
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        for (col, (w, r)) in self.wheels.iter().zip(self.col_rects(rect)).enumerate() {
            w.paint(
                r,
                clip,
                theme,
                out,
                self.is_focused && col == self.focus_col,
            );
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        for (w, r) in self.wheels.iter().zip(self.col_rects(rect)) {
            w.paint_text(r, clip, theme, out);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        // All columns advance in this frame (no short-circuit).
        let mut active = false;
        for w in &mut self.wheels {
            active |= w.step_spring(dt);
        }
        active
    }

    fn virtual_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        self.wheels
            .iter()
            .zip(self.col_rects(rect))
            .enumerate()
            .map(|(col, (w, r))| {
                w.node_at(r)
                    .with_focusable(false)
                    .with_focused(false)
                    .with_selected(self.is_focused && col == self.focus_col)
            })
            .collect()
    }

    fn forward(&mut self, col: usize, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let rects = self.col_rects(rect);
        match (self.wheels.get_mut(col), rects.get(col)) {
            (Some(w), Some(r)) => w.on_event(event, *r),
            _ => EventResponse::Ignored,
        }
    }

    fn handle(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let n = self.wheels.len();
        if n == 0 {
            return EventResponse::Ignored;
        }
        match &event.kind {
            DomEventKind::Focus => {
                self.is_focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.is_focused = false;
                if let Some(col) = self.pressed_col.take() {
                    self.forward(col, event, rect);
                }
                EventResponse::Handled
            }
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if matches!(*key_code, KEY_LEFT | KEY_RIGHT) => {
                let step = if *key_code == KEY_RIGHT { 1 } else { n - 1 };
                self.focus_col = (self.focus_col + step) % n;
                EventResponse::Consumed
            }
            DomEventKind::KeyDown { .. } => self.forward(self.focus_col, event, rect),
            DomEventKind::AccessibilityItem { target, .. } => {
                match self.wheels.iter().position(|w| w.id == *target) {
                    Some(col) => {
                        self.focus_col = col;
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                }
            }
            DomEventKind::Wheel { .. } => {
                let col = self
                    .col_at(rect, event.client_x, event.client_y)
                    .unwrap_or(self.focus_col);
                self.forward(col, event, rect)
            }
            DomEventKind::PointerDown { x, y, .. } => match self.col_at(rect, *x, *y) {
                Some(col) => {
                    self.focus_col = col;
                    self.pressed_col = Some(col);
                    self.forward(col, event, rect)
                }
                None => EventResponse::Ignored,
            },
            DomEventKind::PointerMove { .. } => match self.pressed_col {
                Some(col) => self.forward(col, event, rect),
                None => EventResponse::Ignored,
            },
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                match self.pressed_col.take() {
                    Some(col) => self.forward(col, event, rect),
                    None => EventResponse::Ignored,
                }
            }
            DomEventKind::Click | DomEventKind::AccessibilitySetValue(_) => {
                let col = if matches!(event.kind, DomEventKind::Click) {
                    self.col_at(rect, event.client_x, event.client_y)
                        .unwrap_or(self.focus_col)
                } else {
                    self.focus_col
                };
                self.forward(col, event, rect)
            }
            _ => EventResponse::Ignored,
        }
    }

    fn capturing(&self) -> bool {
        self.pressed_col.is_some()
    }

    /// Every column is at rest (no spring moving, no drag).
    fn settled(&self) -> bool {
        self.wheels.iter().all(Md3Wheel::is_settled)
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        for w in &mut self.wheels {
            w.set_reduced_motion(reduced);
        }
    }

    fn selected(&self, col: usize) -> usize {
        self.wheels.get(col).map(Md3Wheel::selected).unwrap_or(0)
    }
}

/// Part of a date in a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DatePart {
    Day,
    Month,
    Year,
}

fn date_parts(order: DateOrder) -> [DatePart; 3] {
    match order {
        DateOrder::DayMonthYear => [DatePart::Day, DatePart::Month, DatePart::Year],
        DateOrder::MonthDayYear => [DatePart::Month, DatePart::Day, DatePart::Year],
        DateOrder::YearMonthDay => [DatePart::Year, DatePart::Month, DatePart::Day],
    }
}

fn date_labels(locale: Locale) -> [&'static str; 3] {
    match locale {
        Locale::PtBr => ["Dia", "Mês", "Ano"],
        Locale::EnUs => ["Day", "Month", "Year"],
        Locale::DeDe => ["Tag", "Monat", "Jahr"],
        Locale::FrFr => ["Jour", "Mois", "Année"],
        Locale::EsEs => ["Día", "Mes", "Año"],
        Locale::JaJp => ["日", "月", "年"],
    }
}

/// Date picker with three wheels (day, month name, year) in the order of the
/// locale. The day is limited to the size of the month (with leap years).
///
/// The wheels offer only what may be chosen: the years of the year range
/// (`with_year_range`), the months with some day inside the limits
/// (`with_min_date`, `with_max_date`) and the days that are not unavailable
/// (`with_date_unavailable`). With [`with_calendar`](Self::with_calendar)
/// the months and days are those of another calendar system (the value
/// stays a Gregorian date).
#[derive(Clone)]
pub struct Md3DateWheel {
    id: WidgetId,
    row: WheelRow,
    parts: [DatePart; 3],
    calendar: CalendarLocale,
    explicit_locale: bool,
    /// Calendar system chosen with `with_calendar`, over the locale's.
    explicit_calendar: Option<md3_design::motion::CalendarKind>,
    locale: Locale,
    /// Calendar system, limits and year range.
    rules: DateRules,
    /// What each wheel offers, in the calendar system: years, months of
    /// the chosen year and days of the chosen month.
    columns: DateColumns,
    date: CalendarDate,
    on_change: Option<DateWheelChangeCallback>,
    metrics: UiMetrics,
    retained: Retained,
}

/// The values the three wheels of an [`Md3DateWheel`] offer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct DateColumns {
    years: Vec<i32>,
    months: Vec<u8>,
    days: Vec<u8>,
}

impl std::fmt::Debug for Md3DateWheel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3DateWheel")
            .field("id", &self.id)
            .field("date", &self.date)
            .field("parts", &self.parts)
            .finish()
    }
}

impl Md3DateWheel {
    /// Creates the picker at date `date` (years 1900 to 2100, pt-BR conventions until
    /// the layout reads the interface locale, or until [`with_locale`](Self::with_locale)).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(date: CalendarDate) -> Self {
        let mut me = Self {
            id: WidgetId::next(),
            row: WheelRow::new(),
            parts: date_parts(DateOrder::DayMonthYear),
            calendar: CalendarLocale::for_locale(Locale::default()),
            explicit_locale: false,
            explicit_calendar: None,
            locale: Locale::default(),
            rules: DateRules::default(),
            columns: DateColumns::default(),
            date,
            on_change: None,
            metrics: UiMetrics::default(),
            retained: Retained::new(),
        };
        me.rebuild();
        me
    }

    crate::pickers_family::limits::date_limits_builders!();

    fn update_date_limits(
        &mut self,
        change: impl FnOnce(&mut crate::pickers_family::limits::DateLimits),
    ) {
        change(&mut self.rules.limits);
        self.rebuild();
    }

    fn read_date_limits(&self) -> crate::pickers_family::limits::DateLimits {
        self.rules.limits.clone()
    }

    /// Fixed calendar conventions (column order, month names).
    pub fn with_locale(mut self, calendar: CalendarLocale) -> Self {
        self.set_locale(calendar);
        self
    }

    /// Changes the calendar conventions (keeps the date). A calendar chosen
    /// with [`with_calendar`](Self::with_calendar) is kept.
    pub fn set_locale(&mut self, calendar: CalendarLocale) {
        self.explicit_locale = true;
        self.apply_locale(calendar);
    }

    fn apply_locale(&mut self, mut calendar: CalendarLocale) {
        let kind = self.explicit_calendar.unwrap_or(calendar.calendar);
        calendar.set_calendar(kind);
        self.rules.calendar = kind;
        self.calendar = calendar;
        self.rebuild();
    }

    // The wheel has no week: no first day of the week.
    crate::pickers_family::limits::calendar_view_builders!(no_first_weekday);

    /// Applies one calendar setting: the months and days are those of the
    /// calendar system (kept over the locale's), and the date is kept
    /// inside the year range.
    fn change_calendar_view(&mut self, change: crate::pickers_family::limits::CalendarViewChange) {
        use crate::pickers_family::limits::CalendarViewChange;
        match change {
            CalendarViewChange::YearRange(range) => {
                self.rules.year_range = range;
                self.rebuild();
            }
            CalendarViewChange::Calendar(calendar) => {
                self.explicit_calendar = Some(calendar);
                self.apply_locale(self.calendar.clone());
            }
            CalendarViewChange::FirstWeekday(_) => {}
        }
    }

    fn read_calendar_view(&self) -> crate::pickers_family::limits::CalendarView {
        crate::pickers_family::limits::CalendarView {
            calendar: self.rules.calendar,
            year_range: self.rules.year_range,
            first_weekday: self.calendar.first_weekday,
        }
    }

    /// Callback invoked once per settled change of the date.
    pub fn with_on_change(mut self, f: impl Fn(CalendarDate) + 'static) -> Self {
        self.on_change = Some(Arc::new(f));
        self
    }

    /// Chosen date.
    pub fn date(&self) -> CalendarDate {
        self.date
    }

    /// Changes the date programmatically (moved to the nearest date that
    /// may be chosen; does not call the callback).
    pub fn set_date(&mut self, date: CalendarDate) {
        self.date = date;
        self.rebuild();
    }

    fn col_of(&self, part: DatePart) -> usize {
        self.parts.iter().position(|p| *p == part).unwrap_or(0)
    }

    /// `d` moved inside the bounds, then to the nearest day that is not
    /// unavailable (forward first).
    fn clamp_date(&self, d: CalendarDate) -> CalendarDate {
        let d = self.rules.clamp(d);
        self.rules.seek(d, 1).unwrap_or(d)
    }

    /// What the wheels offer around `date`: every year of the range, the
    /// months of its year with some day inside the bounds and the days of
    /// its month that may be chosen.
    fn columns_for(&self, date: CalendarDate) -> DateColumns {
        let (first, last) = self.rules.years();
        let shown = self.rules.calendar.date_of(date);
        let months = (1..=self.rules.months_in_year(shown.year))
            .filter(|m| self.rules.month_visible(shown.year, *m))
            .collect();
        let system = self.rules.calendar.system();
        let days = (1..=system.days_in_month(shown.year, shown.month))
            .filter(|d| {
                self.rules.allows(self.rules.calendar.to_gregorian(
                    md3_design::motion::SystemDate::new(shown.year, shown.month, *d),
                ))
            })
            .collect();
        DateColumns {
            years: (first..=last).collect(),
            months,
            days,
        }
    }

    fn year_items(&self) -> Vec<String> {
        self.columns
            .years
            .iter()
            .map(|y| self.rules.year_label(&self.calendar, *y))
            .collect()
    }

    fn month_items(&self, year: i32) -> Vec<String> {
        self.columns
            .months
            .iter()
            .map(|m| self.calendar.month_name_in(year, *m).to_string())
            .collect()
    }

    fn day_items(&self) -> Vec<String> {
        self.columns.days.iter().map(|d| d.to_string()).collect()
    }

    /// Index of the chosen value of each wheel.
    fn indices(&self) -> [usize; 3] {
        let shown = self.rules.calendar.date_of(self.date);
        let at = |list: &[u8], v: u8| list.iter().position(|x| *x == v).unwrap_or(0);
        [
            at(&self.columns.days, shown.day),
            at(&self.columns.months, shown.month),
            self.columns
                .years
                .iter()
                .position(|y| *y == shown.year)
                .unwrap_or(0),
        ]
    }

    fn rebuild(&mut self) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self.date = self.clamp_date(self.date);
        self.columns = self.columns_for(self.date);
        let year = self.rules.calendar.date_of(self.date).year;
        let [day_i, month_i, year_i] = self.indices();
        let labels = date_labels(self.locale);
        let [day_l, month_l, year_l] = labels;
        self.parts = date_parts(self.calendar.date_order);
        let old: Vec<Md3Wheel> = std::mem::take(&mut self.row.wheels);
        let reduced = old.first().is_some_and(|w| w.reduced_motion);
        let mut wheels = Vec::with_capacity(3);
        let mut weights = Vec::with_capacity(3);
        for part in self.parts {
            let (items, index, label, weight, cyclic) = match part {
                DatePart::Day => (self.day_items(), day_i, day_l, 1.0, true),
                DatePart::Month => (self.month_items(year), month_i, month_l, 2.2, true),
                DatePart::Year => (self.year_items(), year_i, year_l, 1.4, false),
            };
            let mut w = Md3Wheel::new(items)
                .with_cyclic(cyclic)
                .with_label(label)
                .with_selected(index);
            w.metrics = self.metrics;
            w.reduced_motion = reduced;
            wheels.push(w);
            weights.push(weight);
        }
        self.row.wheels = wheels;
        self.row.weights = weights;
        self.row.focus_col = self.row.focus_col.min(2);
    }

    /// Reads the wheels, keeps the day in the month and inside the limits,
    /// updates the months and days offered and notifies if the date changed.
    fn sync(&mut self) {
        let before = self.date;
        let pick = |list: &[u8], col: usize| list.get(self.row.selected(col)).copied();
        let shown = self.rules.calendar.date_of(self.date);
        let year = self
            .columns
            .years
            .get(self.row.selected(self.col_of(DatePart::Year)))
            .copied()
            .unwrap_or(shown.year);
        let month = pick(&self.columns.months, self.col_of(DatePart::Month)).unwrap_or(shown.month);
        let day = pick(&self.columns.days, self.col_of(DatePart::Day)).unwrap_or(shown.day);
        let system = self.rules.calendar.system();
        // The month wheel lists the months of the shown year: in another
        // year the same month is the one with its name (Nisan is month 8
        // of a Hebrew leap year and month 7 of a common one).
        let month = self.rules.calendar.same_month_in(shown.year, month, year);
        let target = self
            .rules
            .calendar
            .to_gregorian(md3_design::motion::SystemDate::new(
                year,
                month,
                day.min(system.days_in_month(year, month)),
            ));
        let date = self.clamp_date(target);
        let columns = self.columns_for(date);
        if columns != self.columns {
            // The year or the month changed what the other wheels offer.
            let changed_months = columns.months != self.columns.months
                || self.rules.calendar.date_of(date).year != shown.year;
            let changed_days = columns.days != self.columns.days;
            self.columns = columns;
            let [day_i, month_i, year_i] = {
                let saved = self.date;
                self.date = date;
                let i = self.indices();
                self.date = saved;
                i
            };
            let new_year = self.rules.calendar.date_of(date).year;
            let (month_col, day_col, year_col) = (
                self.col_of(DatePart::Month),
                self.col_of(DatePart::Day),
                self.col_of(DatePart::Year),
            );
            let months = self.month_items(new_year);
            let days = self.day_items();
            if let Some(w) = self
                .row
                .wheels
                .get_mut(month_col)
                .filter(|_| changed_months)
            {
                w.set_items(months);
                w.set_selected(month_i);
            }
            if let Some(w) = self.row.wheels.get_mut(day_col).filter(|_| changed_days) {
                w.set_items(days);
                w.set_selected(day_i);
            }
            if let Some(w) = self.row.wheels.get_mut(year_col) {
                if w.selected() != year_i {
                    w.set_selected(year_i);
                }
            }
        }
        if date != before {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        if date != self.date {
            self.date = date;
            if let Some(cb) = &self.on_change {
                cb(date);
            }
        }
    }
}

impl Default for Md3DateWheel {
    /// Today (system UTC).
    fn default() -> Self {
        Self::new(utc_today())
    }
}

impl Widget for Md3DateWheel {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::role(
            theme,
            rect,
            md3_design::tokens::CornerRole::Medium,
            md3_design::shape::CornerSides::All,
        )
    }
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.calendar.picker_label.clone())
                .with_value(self.calendar.format_date(self.date))
                .with_focusable(true)
                .with_focused(self.row.is_focused),
        )
    }
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        self.row.virtual_nodes(rect)
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.row.capturing().then_some(self.id)
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.row.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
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
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.row.settled()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        let locale_changed = self.locale != ctx.locale;
        self.locale = ctx.locale;
        if !self.explicit_locale && locale_changed {
            self.apply_locale(CalendarLocale::for_locale(ctx.locale));
        } else if locale_changed {
            self.rebuild();
        }
        for w in &mut self.row.wheels {
            w.metrics = ctx.ui_metrics;
            // The spring of the theme (and of a `ThemeScope`).
            iron_controls::widget_kit::expressive_support::sync_spring(
                &mut w.spring,
                SpringPreset::DefaultSpatial,
                &ctx.motion,
            );
        }
        wheel_layout(engine, ctx, 240.0, &mut self.retained)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.row.render(rect, clip, theme, instances);
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.row.render_text(rect, clip, theme, text_commands);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let active = self.row.tick(dt);
        self.sync();
        active
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        let r = self.row.handle(event, rect);
        self.sync();
        r
    }
}

/// Time picker with wheels: hours, minutes and (in 12 h) AM/PM.
/// The minutes wrap around.
#[derive(Clone)]
pub struct Md3TimeWheel {
    id: WidgetId,
    row: WheelRow,
    h24: bool,
    /// Earliest and latest times and the minute step.
    limits: crate::pickers_family::limits::TimeLimits,
    /// The time the wheels' lists were built for.
    shown: (u32, u32),
    hours_24: u32,
    minutes: u32,
    on_change: Option<TimeWheelChangeCallback>,
    strings: &'static UiStrings,
    metrics: UiMetrics,
    retained: Retained,
}

impl std::fmt::Debug for Md3TimeWheel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3TimeWheel")
            .field("id", &self.id)
            .field("hours_24", &self.hours_24)
            .field("minutes", &self.minutes)
            .field("h24", &self.h24)
            .finish()
    }
}

impl Default for Md3TimeWheel {
    fn default() -> Self {
        Self::new(12, 0)
    }
}

impl Md3TimeWheel {
    /// Creates the picker at hour `hours_24` (0 to 23) and `minutes` (0 to 59), in 24 h.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(hours_24: u32, minutes: u32) -> Self {
        let mut me = Self {
            id: WidgetId::next(),
            row: WheelRow::new(),
            h24: true,
            limits: crate::pickers_family::limits::TimeLimits::default(),
            shown: (0, 0),
            hours_24: hours_24.min(23),
            minutes: minutes.min(59),
            on_change: None,
            strings: UiStrings::of(Locale::default()),
            metrics: UiMetrics::default(),
            retained: Retained::new(),
        };
        me.rebuild();
        me
    }

    /// 24 h (`true`) or 12 h with an AM/PM column (`false`).
    pub fn with_24h(mut self, h24: bool) -> Self {
        self.h24 = h24;
        self.rebuild();
        self
    }

    /// Switches between 24 h and 12 h with AM/PM, keeping the time
    /// (does not call the callback).
    pub fn set_24h(&mut self, h24: bool) {
        if h24 != self.h24 {
            self.h24 = h24;
            self.rebuild();
            self.retained.mark(Dirty::LAYOUT);
        }
    }

    /// 24 h mode active.
    pub fn is_24h(&self) -> bool {
        self.h24
    }

    crate::pickers_family::limits::time_limits_builders!();

    fn update_time_limits(
        &mut self,
        change: impl FnOnce(&mut crate::pickers_family::limits::TimeLimits),
    ) {
        change(&mut self.limits);
        self.rebuild();
    }

    fn read_time_limits(&self) -> crate::pickers_family::limits::TimeLimits {
        self.limits
    }

    /// The hours the hour wheel offers (0..23), and the minutes it offers
    /// in hour `hours_24`: only times inside the limits, on the step.
    fn offered(&self, hours_24: u32) -> (Vec<u32>, Vec<u32>) {
        (
            self.limits.hours().collect(),
            self.limits.minutes_of_hour(hours_24).collect(),
        )
    }

    /// Callback invoked once per settled change: `(hours 0..23, minutes)`.
    pub fn with_on_change(mut self, f: impl Fn(u32, u32) + 'static) -> Self {
        self.on_change = Some(Arc::new(f));
        self
    }

    /// Chosen hour, from 0 to 23.
    pub fn hours_24(&self) -> u32 {
        self.hours_24
    }

    /// Chosen minutes.
    pub fn minutes(&self) -> u32 {
        self.minutes
    }

    /// Changes the hour programmatically (does not call the callback).
    pub fn set_time(&mut self, hours_24: u32, minutes: u32) {
        self.hours_24 = hours_24.min(23);
        self.minutes = minutes.min(59);
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        (self.hours_24, self.minutes) = self.limits.clamp(self.hours_24, self.minutes);
        let reduced = self.row.wheels.first().is_some_and(|w| w.reduced_motion);
        let (hour_values, minute_values) = self.offered(self.hours_24);
        // In 12 h the hour wheel shows the hours of the chosen period.
        let pm = self.hours_24 >= 12;
        let hour_values: Vec<u32> = if self.h24 {
            hour_values
        } else {
            hour_values
                .into_iter()
                .filter(|h| (*h >= 12) == pm)
                .collect()
        };
        let hours: Vec<String> = hour_values
            .iter()
            .map(|h| {
                if self.h24 {
                    format!("{h:02}")
                } else {
                    match h % 12 {
                        0 => 12,
                        h => h,
                    }
                    .to_string()
                }
            })
            .collect();
        let hour_index = hour_values
            .iter()
            .position(|h| *h == self.hours_24)
            .unwrap_or(0);
        let minute_index = minute_values
            .iter()
            .position(|m| *m == self.minutes)
            .unwrap_or(0);
        let minutes: Vec<String> = minute_values.iter().map(|m| format!("{m:02}")).collect();
        // Without limits the columns wrap around, as a clock does.
        let free = self.limits.min.is_none() && self.limits.max.is_none();
        let mut wheels = vec![
            Md3Wheel::new(hours)
                .with_cyclic(free)
                .with_label(self.strings.time_picker_hour)
                .with_selected(hour_index),
            Md3Wheel::new(minutes)
                .with_cyclic(free)
                .with_label(self.strings.time_picker_minute)
                .with_selected(minute_index),
        ];
        let mut weights = vec![1.0, 1.0];
        if !self.h24 {
            wheels.push(
                Md3Wheel::new(vec!["AM".to_string(), "PM".to_string()])
                    .with_label(self.strings.time_picker_period)
                    .with_selected(usize::from(pm)),
            );
            weights.push(1.0);
        }
        for w in &mut wheels {
            w.metrics = self.metrics;
            w.reduced_motion = reduced;
        }
        self.row.focus_col = self.row.focus_col.min(wheels.len() - 1);
        self.row.wheels = wheels;
        self.row.weights = weights;
        self.shown = (self.hours_24, self.minutes);
    }

    /// Reads the wheels, keeps the time inside the limits and notifies if
    /// it changed.
    fn sync(&mut self) {
        let (hour_values, minute_values) = self.offered(self.hours_24);
        let pm = self.hours_24 >= 12;
        let hour_values: Vec<u32> = if self.h24 {
            hour_values
        } else {
            hour_values
                .into_iter()
                .filter(|h| (*h >= 12) == pm)
                .collect()
        };
        let mut hours_24 = hour_values
            .get(self.row.selected(0))
            .copied()
            .unwrap_or(self.hours_24);
        let minutes = minute_values
            .get(self.row.selected(1))
            .copied()
            .unwrap_or(self.minutes);
        if !self.h24 {
            // The period wheel moves the hour to the other half of the day.
            let wants_pm = self.row.selected(2) == 1;
            if wants_pm != (hours_24 >= 12) {
                hours_24 = hours_24 % 12 + if wants_pm { 12 } else { 0 };
            }
        }
        let (hours_24, minutes) = self.limits.clamp(hours_24, minutes);
        if (hours_24, minutes) != (self.hours_24, self.minutes) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
            self.hours_24 = hours_24;
            self.minutes = minutes;
            // The minutes (and, in 12 h, the hours) offered follow the hour.
            if self.offered(hours_24) != self.offered(self.shown.0)
                || (!self.h24 && (hours_24 >= 12) != (self.shown.0 >= 12))
                || (hours_24, minutes) != self.limits.clamp(hours_24, minutes)
            {
                self.rebuild();
            } else {
                self.shown = (hours_24, minutes);
            }
            if let Some(cb) = &self.on_change {
                cb(hours_24, minutes);
            }
        }
    }
}

impl Widget for Md3TimeWheel {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::role(
            theme,
            rect,
            md3_design::tokens::CornerRole::Medium,
            md3_design::shape::CornerSides::All,
        )
    }
    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        let value = if self.h24 {
            format!("{:02}:{:02}", self.hours_24, self.minutes)
        } else {
            let h = match self.hours_24 % 12 {
                0 => 12,
                h => h,
            };
            let period = if self.hours_24 >= 12 { "PM" } else { "AM" };
            format!("{h:02}:{:02} {period}", self.minutes)
        };
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.strings.time_label)
                .with_value(value)
                .with_focusable(true)
                .with_focused(self.row.is_focused),
        )
    }
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        self.row.virtual_nodes(rect)
    }
    fn active_capture_widget(&self) -> Option<WidgetId> {
        self.row.capturing().then_some(self.id)
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.row.set_reduced_motion(reduced);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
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
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick() && self.row.settled()
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        let strings = ctx.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            self.rebuild();
        }
        for w in &mut self.row.wheels {
            w.metrics = ctx.ui_metrics;
            // The spring of the theme (and of a `ThemeScope`).
            iron_controls::widget_kit::expressive_support::sync_spring(
                &mut w.spring,
                SpringPreset::DefaultSpatial,
                &ctx.motion,
            );
        }
        wheel_layout(engine, ctx, 160.0, &mut self.retained)
    }
    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.row.render(rect, clip, theme, instances);
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        self.row.render_text(rect, clip, theme, text_commands);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let active = self.row.tick(dt);
        self.sync();
        active
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        let r = self.row.handle(event, rect);
        self.sync();
        r
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    /// Row height of the built-in theme.
    const ROW_H: f32 = md3_design::ComponentMetrics::MATERIAL3.wheel.row_height;
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn rect() -> LayoutRect {
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 120.0,
            height: wheel_height(ROW_H),
        }
    }

    fn items(n: usize) -> Vec<String> {
        (0..n).map(|i| i.to_string()).collect()
    }

    fn key(code: u32) -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: code,
            shift: false,
            ctrl: false,
            alt: false,
        })
    }

    fn settle(w: &mut dyn Widget) -> usize {
        let mut frames = 0;
        while w.tick(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 600, "wheel never settled");
        }
        frames
    }

    fn drag(w: &mut dyn Widget, r: LayoutRect, x: f32, from: f32, to: f32) {
        w.handle_event(
            &DomEvent::new(DomEventKind::PointerDown {
                x,
                y: from,
                button: 0,
            }),
            r,
        );
        let steps = 8;
        for i in 1..=steps {
            let y = from + (to - from) * i as f32 / steps as f32;
            w.handle_event(&DomEvent::new(DomEventKind::PointerMove { x, y }), r);
        }
        w.handle_event(
            &DomEvent::new(DomEventKind::PointerUp {
                x,
                y: to,
                button: 0,
            }),
            r,
        );
    }

    fn counting_wheel(n: usize) -> (Md3Wheel, Rc<RefCell<Vec<usize>>>) {
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = log.clone();
        let w = Md3Wheel::new(items(n)).with_on_change(move |i| sink.borrow_mut().push(i));
        (w, log)
    }

    #[test]
    fn wheel_drag_follows_and_snaps_to_nearest_item() {
        let (mut w, log) = counting_wheel(20);
        // Drag 2.3 lines up: advances 2 items and snaps.
        drag(&mut w, rect(), 60.0, 100.0, 100.0 - ROW_H * 2.3);
        assert_eq!(w.selected(), 2);
        settle(&mut w);
        assert!(w.is_settled());
        assert_eq!(w.spring.position, 2.0);
        assert_eq!(*log.borrow(), vec![2]);
    }

    #[test]
    fn wheel_drag_mid_way_does_not_notify_until_release() {
        let (mut w, log) = counting_wheel(20);
        let r = rect();
        w.handle_event(
            &DomEvent::new(DomEventKind::PointerDown {
                x: 60.0,
                y: 100.0,
                button: 0,
            }),
            r,
        );
        w.handle_event(
            &DomEvent::new(DomEventKind::PointerMove {
                x: 60.0,
                y: 100.0 - ROW_H * 3.0,
            }),
            r,
        );
        assert!(log.borrow().is_empty());
        assert_eq!(w.active_capture_widget(), Some(w.id()));
        assert!(!w.tick(0.016), "no animation while the finger holds it");
    }

    #[test]
    fn wheel_mouse_wheel_moves_one_item_per_notch() {
        let (mut w, log) = counting_wheel(10);
        w.handle_event(
            &DomEvent::new(DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: -120.0,
            }),
            rect(),
        );
        w.handle_event(
            &DomEvent::new(DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: -3.0,
            }),
            rect(),
        );
        assert_eq!(w.selected(), 2);
        w.handle_event(
            &DomEvent::new(DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: 1.0,
            }),
            rect(),
        );
        assert_eq!(w.selected(), 1);
        settle(&mut w);
        assert_eq!(w.spring.position, 1.0);
        assert_eq!(*log.borrow(), vec![1, 2, 1]);
    }

    #[test]
    fn wheel_keys_move_selection() {
        let (mut w, log) = counting_wheel(12);
        w.handle_event(&key(KEY_DOWN), rect());
        assert_eq!(w.selected(), 1);
        w.handle_event(&key(KEY_PAGE_DOWN), rect());
        assert_eq!(w.selected(), 6);
        w.handle_event(&key(KEY_UP), rect());
        assert_eq!(w.selected(), 5);
        w.handle_event(&key(KEY_END), rect());
        assert_eq!(w.selected(), 11);
        w.handle_event(&key(KEY_PAGE_DOWN), rect());
        assert_eq!(w.selected(), 11, "non-cyclic clamps at the end");
        w.handle_event(&key(KEY_HOME), rect());
        assert_eq!(w.selected(), 0);
        w.handle_event(&key(KEY_PAGE_UP), rect());
        assert_eq!(w.selected(), 0);
        assert_eq!(*log.borrow(), vec![1, 6, 5, 11, 0]);
        settle(&mut w);
        assert!(w.is_settled());
    }

    #[test]
    fn wheel_tap_on_other_row_selects_it() {
        let (mut w, log) = counting_wheel(10);
        w.set_selected(4);
        let r = rect();
        let y = Md3Wheel::center_y(r) + ROW_H; // the row below the center
        w.handle_event(
            &DomEvent::new(DomEventKind::PointerDown {
                x: 60.0,
                y,
                button: 0,
            }),
            r,
        );
        w.handle_event(
            &DomEvent::new(DomEventKind::PointerUp {
                x: 60.0,
                y,
                button: 0,
            }),
            r,
        );
        assert_eq!(w.selected(), 5);
        // Tapping the chosen row changes nothing.
        let c = Md3Wheel::center_y(r);
        w.handle_event(
            &DomEvent::new(DomEventKind::PointerDown {
                x: 60.0,
                y: c,
                button: 0,
            }),
            r,
        );
        w.handle_event(
            &DomEvent::new(DomEventKind::PointerUp {
                x: 60.0,
                y: c,
                button: 0,
            }),
            r,
        );
        assert_eq!(w.selected(), 5);
        assert_eq!(*log.borrow(), vec![5]);
    }

    #[test]
    fn wheel_programmatic_changes_do_not_notify() {
        let (mut w, log) = counting_wheel(10);
        w.set_selected(7);
        assert_eq!(w.selected(), 7);
        w.set_items(items(3));
        assert_eq!(w.selected(), 2, "selection clamps to the new length");
        w.set_selected(99);
        assert_eq!(w.selected(), 2);
        assert!(log.borrow().is_empty());
        assert!(!w.tick(0.016));
    }

    #[test]
    fn wheel_cyclic_wraps_both_ways() {
        let (w, log) = counting_wheel(60);
        let mut w = w.with_cyclic(true);
        w.set_selected(59);
        w.handle_event(&key(KEY_DOWN), rect());
        assert_eq!(w.selected(), 0);
        w.handle_event(&key(KEY_UP), rect());
        w.handle_event(&key(KEY_UP), rect());
        assert_eq!(w.selected(), 58);
        settle(&mut w);
        assert_eq!(w.spring.position, 58.0, "position rebased into 0..n");
        // Dragging past the start also wraps around.
        w.set_selected(1);
        drag(&mut w, rect(), 60.0, 50.0, 50.0 + ROW_H * 3.0);
        assert_eq!(w.selected(), 58);
        assert_eq!(*log.borrow(), vec![0, 59, 58, 58]);
    }

    #[test]
    fn wheel_reduced_motion_snaps_without_spring() {
        let mut w = Md3Wheel::new(items(10));
        w.set_reduced_motion(true);
        w.handle_event(&key(KEY_DOWN), rect());
        assert_eq!(w.spring.position, 1.0);
        assert!(!w.tick(0.016));
    }

    #[test]
    fn wheel_settles_to_idle() {
        let mut w = Md3Wheel::new(items(10));
        assert!(!w.tick(0.016), "idle at rest");
        w.handle_event(&key(KEY_PAGE_DOWN), rect());
        assert!(w.tick(0.016), "animates after a change");
        let frames = settle(&mut w);
        assert!(frames > 0);
        assert!(!w.tick(0.016));
        assert!(!w.tick(0.016));
    }

    #[test]
    fn wheel_accessibility_is_a_slider_with_value_text() {
        use iron_engine_core::core::accessibility::AccessibilityRole;
        let mut w = Md3Wheel::new(vec!["a".into(), "b".into(), "c".into()]).with_label("Letter");
        w.set_selected(1);
        let node = w.accessibility_node(rect()).unwrap();
        assert_eq!(node.role, AccessibilityRole::Slider);
        assert_eq!(node.value.as_deref(), Some("b"));
        assert!(w.is_focusable());
        // Increment arrives as a numeric value (index).
        w.handle_event(
            &DomEvent::new(DomEventKind::AccessibilitySetValue("2".into())),
            rect(),
        );
        assert_eq!(w.selected(), 2);
    }

    fn date_rect() -> LayoutRect {
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: wheel_height(ROW_H),
        }
    }

    #[test]
    fn date_wheel_clamps_day_to_february() {
        let mut d =
            Md3DateWheel::new(CalendarDate::new(2024, 1, 31)).with_locale(CalendarLocale::pt_br());
        let month_col = d.col_of(DatePart::Month);
        d.row.focus_col = month_col;
        d.handle_event(&key(KEY_DOWN), date_rect());
        assert_eq!(d.date(), CalendarDate::new(2024, 2, 29), "leap year");
        d.set_date(CalendarDate::new(2023, 1, 31));
        d.handle_event(&key(KEY_DOWN), date_rect());
        assert_eq!(d.date(), CalendarDate::new(2023, 2, 28));
        let day_col = d.col_of(DatePart::Day);
        assert_eq!(d.row.wheels[day_col].items().len(), 28);
    }

    #[test]
    fn date_wheel_orders_columns_per_locale() {
        let d = CalendarDate::new(2026, 3, 9);
        let pt = Md3DateWheel::new(d).with_locale(CalendarLocale::pt_br());
        assert_eq!(pt.parts, [DatePart::Day, DatePart::Month, DatePart::Year]);
        let en = Md3DateWheel::new(d).with_locale(CalendarLocale::en_us());
        assert_eq!(en.parts, [DatePart::Month, DatePart::Day, DatePart::Year]);
        let ja = Md3DateWheel::new(d).with_locale(CalendarLocale::ja_jp());
        assert_eq!(ja.parts, [DatePart::Year, DatePart::Month, DatePart::Day]);
        let month_col = pt.col_of(DatePart::Month);
        assert_eq!(
            pt.row.wheels[month_col].selected_text(),
            Some(CalendarLocale::pt_br().month_name(3))
        );
    }

    #[test]
    fn date_wheel_notifies_once_per_change_and_settles() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = log.clone();
        let mut d = Md3DateWheel::new(CalendarDate::new(2026, 5, 10))
            .with_locale(CalendarLocale::pt_br())
            .with_year_range(2000, 2030)
            .with_on_change(move |date| sink.borrow_mut().push(date));
        d.handle_event(&key(KEY_RIGHT), date_rect());
        d.handle_event(&key(KEY_RIGHT), date_rect()); // year column
        d.handle_event(&key(KEY_END), date_rect());
        assert_eq!(d.date(), CalendarDate::new(2030, 5, 10));
        settle(&mut d);
        assert_eq!(*log.borrow(), vec![CalendarDate::new(2030, 5, 10)]);
        assert!(!d.tick(0.016));
    }

    #[test]
    fn date_wheel_drag_on_day_column() {
        let mut d =
            Md3DateWheel::new(CalendarDate::new(2026, 5, 10)).with_locale(CalendarLocale::pt_br());
        let r = date_rect();
        let day_rect = d.row.col_rects(r)[d.col_of(DatePart::Day)];
        let x = day_rect.x + day_rect.width * 0.5;
        drag(&mut d, r, x, 100.0, 100.0 - ROW_H * 3.0);
        assert_eq!(d.date(), CalendarDate::new(2026, 5, 13));
        assert_eq!(d.active_capture_widget(), None);
        settle(&mut d);
    }

    #[test]
    fn time_wheel_12h_shows_period_and_maps_hours() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = log.clone();
        let mut t = Md3TimeWheel::new(23, 30)
            .with_24h(false)
            .with_on_change(move |h, m| sink.borrow_mut().push((h, m)));
        assert_eq!(t.row.wheels.len(), 3);
        assert_eq!(t.row.wheels[0].selected_text(), Some("11"));
        assert_eq!(t.row.wheels[2].selected_text(), Some("PM"));
        // Hour 11 -> 12 (cyclic): 12 PM = 12h.
        t.handle_event(&key(KEY_DOWN), rect());
        assert_eq!((t.hours_24(), t.minutes()), (12, 30));
        assert_eq!(t.row.wheels[0].selected_text(), Some("12"));
        // PM -> AM: 12 AM = 0h.
        t.row.focus_col = 2;
        t.handle_event(&key(KEY_UP), rect());
        assert_eq!(t.hours_24(), 0);
        assert_eq!(*log.borrow(), vec![(12, 30), (0, 30)]);
        settle(&mut t);
        assert!(!t.tick(0.016));
    }

    #[test]
    fn time_wheel_24h_minutes_cyclic_with_step() {
        let mut t = Md3TimeWheel::new(8, 47).with_minute_step(15);
        assert_eq!(t.row.wheels.len(), 2);
        assert_eq!(t.minutes(), 45);
        t.row.focus_col = 1;
        t.handle_event(&key(KEY_DOWN), rect());
        assert_eq!(
            (t.hours_24(), t.minutes()),
            (8, 0),
            "minutes wrap, hour stays"
        );
        t.set_time(17, 5);
        assert_eq!((t.hours_24(), t.minutes()), (17, 0));
        assert_eq!(t.row.wheels[0].selected_text(), Some("17"));
    }

    /// The wheels offer only what may be chosen: the years and months with
    /// some allowed day and the days that are not unavailable.
    #[test]
    fn date_wheel_lists_only_allowed_values() {
        let d = CalendarDate::new;
        let mut w = Md3DateWheel::new(d(2026, 1, 20))
            .with_locale(CalendarLocale::pt_br())
            .with_min_date(d(2026, 1, 10))
            .with_max_date(d(2026, 3, 5))
            .with_date_unavailable(|date| date.day == 15);
        assert_eq!(w.columns.years, vec![2026]);
        assert_eq!(w.columns.months, vec![1, 2, 3]);
        let january: Vec<u8> = (10..=31).filter(|d| *d != 15).collect();
        assert_eq!(w.columns.days, january);
        let day_col = w.col_of(DatePart::Day);
        assert_eq!(w.row.wheels[day_col].items().len(), january.len());
        // March: up to the 5th.
        w.row.focus_col = w.col_of(DatePart::Month);
        w.handle_event(&key(KEY_END), date_rect());
        assert_eq!(w.date(), d(2026, 3, 5), "the 20th is after the latest date");
        assert_eq!(w.columns.days, vec![1, 2, 3, 4, 5]);
        assert_eq!(w.row.wheels[day_col].items().len(), 5);
        // An unavailable date set by the app moves to the next allowed one.
        w.set_date(d(2026, 2, 15));
        assert_eq!(w.date(), d(2026, 2, 16));
    }

    /// In the Hebrew calendar a leap year has 13 months on the wheel, with
    /// their names, and the value stays Gregorian.
    #[test]
    fn date_wheel_follows_the_calendar_system() {
        let w = Md3DateWheel::new(CalendarDate::new(2024, 3, 15))
            .with_locale(CalendarLocale::en_us())
            .with_calendar(md3_design::motion::CalendarKind::Hebrew);
        assert_eq!(w.calendar(), md3_design::motion::CalendarKind::Hebrew);
        assert_eq!(w.columns.months.len(), 13, "5784 is a leap year");
        let month_col = w.col_of(DatePart::Month);
        assert_eq!(w.row.wheels[month_col].selected_text(), Some("Adar II"));
        assert_eq!(w.date(), CalendarDate::new(2024, 3, 15));
    }

    /// Moving the year keeps the month by its name in a lunisolar
    /// calendar: 15 Nisan 5784 (month 8 of a leap year) goes to 15 Nisan
    /// 5785 (month 7), not to Iyar.
    #[test]
    fn date_wheel_keeps_the_hebrew_month_across_years() {
        let mut w = Md3DateWheel::new(CalendarDate::new(2024, 4, 23))
            .with_locale(CalendarLocale::en_us())
            .with_calendar(md3_design::motion::CalendarKind::Hebrew);
        w.row.focus_col = w.col_of(DatePart::Year);
        w.handle_event(&key(KEY_DOWN), date_rect());
        assert_eq!(w.date(), CalendarDate::new(2025, 4, 13), "15 Nisan 5785");
        let month_col = w.col_of(DatePart::Month);
        assert_eq!(w.row.wheels[month_col].selected_text(), Some("Nisan"));
        // And back into the leap year.
        w.handle_event(&key(KEY_UP), date_rect());
        assert_eq!(w.date(), CalendarDate::new(2024, 4, 23));
        assert_eq!(w.year_range(), (1900, 2100));
        assert_eq!(w.calendar(), md3_design::motion::CalendarKind::Hebrew);
    }

    /// The time wheel offers only the hours and minutes inside the limits.
    #[test]
    fn time_wheel_offers_only_times_inside_the_limits() {
        let mut t = Md3TimeWheel::new(7, 0)
            .with_min_time((8, 30))
            .with_max_time((17, 0))
            .with_minute_step(15);
        assert_eq!((t.hours_24(), t.minutes()), (8, 30));
        assert_eq!(t.row.wheels[0].items().len(), 10, "08 to 17");
        assert_eq!(t.row.wheels[1].items(), ["30", "45"]);
        t.row.focus_col = 0;
        t.handle_event(&key(KEY_END), rect());
        assert_eq!((t.hours_24(), t.minutes()), (17, 0));
        assert_eq!(t.row.wheels[1].items(), ["00"]);
    }

    /// The minute wheel offers the grid of the hour for any step (45 is a
    /// step of its own, not 30), and its time is one the limits allow.
    #[test]
    fn time_wheel_offers_the_step_grid_of_the_limits() {
        let t = Md3TimeWheel::new(9, 50).with_minute_step(45);
        assert_eq!(t.row.wheels[1].items(), ["00", "45"]);
        assert_eq!((t.hours_24(), t.minutes()), (9, 45));
        let t = Md3TimeWheel::new(7, 10)
            .with_min_time((8, 30))
            .with_minute_step(25);
        assert_eq!((t.hours_24(), t.minutes()), (8, 50));
        assert!(t.time_limits().allows(t.hours_24(), t.minutes()));
        assert_eq!(t.row.wheels[1].items(), ["50"]);
    }
}
