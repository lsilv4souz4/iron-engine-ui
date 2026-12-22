//! # N-pane split pane
//!
//! `Md3SplitPane` divides the area into N panes side by side (`Horizontal`) or
//! stacked (`Vertical`), with a divider between neighboring panes. Each
//! pane has a minimum and a maximum (dp); the initial ratios come from
//! `with_ratios` and can be saved through `ratios()` and restored through
//! `with_ratios`/`set_ratios`; `on_change` receives the new ratios on every
//! user change.
//!
//! Divider: 4 dp line (`dock.splitter_size`) with the MD3 visual handle
//! ("drag handle", 4 × 32 dp, `outline`; `on_surface` on hover, focus or
//! drag) and a centered 8 dp capture strip (the same as `DockSplitView`).
//! Dragging moves only the two neighboring panes, respecting their limits.
//!
//! Keyboard per the APG "window splitter" (one active divider at a time): arrows of the
//! axis (Left/Right when horizontal, Up/Down when vertical) move 8 px,
//! with Shift 1 px; Enter collapses the pane before the divider and, again,
//! restores the previous size; Home/End take the previous pane to the minimum and
//! to the maximum. F6/Shift+F6 switch the active divider (the widget is a single
//! Tab stop). Each divider is a `Splitter` node with a value in percent (the
//! size of the previous pane) and `controls` pointing to it.
//!
//! The docking `DockSplitView` stays the same.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{
    AccessibilityRole, AccessibleNode, AccessibleOrientation, AccessibleRange,
};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::metrics::UiMetrics;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::shape;
use super::rtl_support::mirrored;

/// Capture strip of the divider (dp), like that of `DockSplitView`.
pub const SPLIT_PANE_GRAB_DP: f32 = 8.0;
/// Arrow step (px) and with Shift.
pub const SPLIT_PANE_KEY_STEP: f32 = 8.0;
/// Fine-adjustment step of the divider with the keyboard arrows, in dp.
pub const SPLIT_PANE_FINE_STEP: f32 = 1.0;

/// Split axis: `Horizontal` places the panes side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitPaneAxis {
    #[default]
    /// Horizontal split, with panes side by side.
    Horizontal,
    /// Vertical split, with panes stacked.
    Vertical,
}

type ChangeCallback = Rc<dyn Fn(&[f32])>;

#[derive(Debug, Clone)]
struct Drag {
    handle: usize,
    start: f32,
    /// Sizes of all panes at the start of the drag.
    sizes: Vec<f32>,
}

/// N-pane split pane.
pub struct Md3SplitPane {
    id: WidgetId,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    name: String,
    axis: SplitPaneAxis,
    panes: Vec<Box<dyn Widget>>,
    labels: Vec<String>,
    ratios: Vec<f32>,
    mins: Vec<f32>,
    maxs: Vec<f32>,
    /// Per pane: ratio before collapsing (`Some` = collapsed).
    collapsed: Vec<Option<f32>>,
    handle_ids: Vec<WidgetId>,
    active: usize,
    focused: bool,
    hovered: Option<usize>,
    drag: Option<Drag>,
    rect: Cell<LayoutRect>,
    /// Text direction of the last layout. In RTL the layout engine
    /// lays a horizontal row from the right, so pane 0 is the rightmost.
    rtl: bool,
    on_change: Option<ChangeCallback>,
    /// Retained layout of the container (retained children leave it clean).
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3SplitPane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SplitPane")
            .field("id", &self.id)
            .field("axis", &self.axis)
            .field("panes", &self.panes.len())
            .field("ratios", &self.ratios)
            .finish_non_exhaustive()
    }
}

impl Md3SplitPane {
    /// `name` is the accessible name; the ratios start equal.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(name: impl Into<String>, axis: SplitPaneAxis, panes: Vec<Box<dyn Widget>>) -> Self {
        let n = panes.len();
        let min = md3_design::ComponentMetrics::MATERIAL3.dock.min_pane_size;
        Self {
            id: WidgetId::next(),
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            name: name.into(),
            axis,
            labels: (1..=n).map(|i| format!("pane {i}")).collect(),
            ratios: vec![1.0 / n.max(1) as f32; n],
            mins: vec![min; n],
            maxs: vec![f32::INFINITY; n],
            collapsed: vec![None; n],
            handle_ids: (1..n).map(|_| WidgetId::next()).collect(),
            panes,
            active: 0,
            focused: false,
            hovered: None,
            drag: None,
            rect: Cell::new(LayoutRect::default()),
            rtl: false,
            on_change: None,
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// Initial ratios (normalized); ignored if the count does not match or
    /// if the sum is not positive.
    pub fn with_ratios(mut self, ratios: &[f32]) -> Self {
        self.set_ratios(ratios);
        self
    }

    /// Minimum and maximum (dp) of pane `index`.
    pub fn with_pane_limits(mut self, index: usize, min: f32, max: f32) -> Self {
        if index < self.panes.len() {
            let min = min.max(0.0);
            if let Some(slot) = self.mins.get_mut(index) {
                *slot = min;
            }
            if let Some(slot) = self.maxs.get_mut(index) {
                *slot = max.max(min);
            }
            self.retained.mark(Dirty::ALL);
        }
        self
    }

    /// Names of the panes (used in the divider labels).
    pub fn with_pane_labels(mut self, labels: &[&str]) -> Self {
        for (slot, l) in self.labels.iter_mut().zip(labels) {
            *slot = (*l).to_string();
        }
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Sets the callback called with the new ratios on resize (builder).
    pub fn with_on_change(mut self, callback: impl Fn(&[f32]) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Current ratios (sum 1), to persist.
    pub fn ratios(&self) -> &[f32] {
        &self.ratios
    }

    /// Restores saved ratios, without a callback.
    pub fn set_ratios(&mut self, ratios: &[f32]) {
        // Proportions and limits shape the layout: marking everything is the only
        // safe route (the container's `clean` does not re-read the proportions).
        let sum: f32 = ratios.iter().sum();
        if ratios.len() == self.panes.len()
            && sum > 0.0
            && ratios.iter().all(|r| r.is_finite() && *r >= 0.0)
        {
            self.ratios = ratios.iter().map(|r| r / sum).collect();
            self.collapsed.iter_mut().for_each(|c| *c = None);
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Split axis.
    pub fn axis(&self) -> SplitPaneAxis {
        self.axis
    }

    /// Widget ids of the dividers.
    pub fn handle_ids(&self) -> &[WidgetId] {
        &self.handle_ids
    }

    /// Active divider (the one that receives the keyboard).
    pub fn active_handle(&self) -> usize {
        self.active
    }

    /// Sets the active divider by index.
    pub fn set_active_handle(&mut self, handle: usize) {
        if handle < self.handle_ids.len() {
            self.active = handle;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Indicates whether the pane at index `pane` is collapsed.
    pub fn is_collapsed(&self, pane: usize) -> bool {
        self.collapsed.get(pane).is_some_and(Option::is_some)
    }

    fn line(&self) -> f32 {
        self.metrics.components().dock.splitter_size
    }

    fn length(&self, r: LayoutRect) -> f32 {
        match self.axis {
            SplitPaneAxis::Horizontal => r.width,
            SplitPaneAxis::Vertical => r.height,
        }
    }

    fn origin(&self, r: LayoutRect) -> f32 {
        match self.axis {
            SplitPaneAxis::Horizontal => r.x,
            SplitPaneAxis::Vertical => r.y,
        }
    }

    fn available(&self, r: LayoutRect) -> f32 {
        (self.length(r) - self.line() * self.handle_ids.len() as f32).max(0.0)
    }

    /// Ratio of pane `i` (0 out of range).
    fn ratio_at(&self, i: usize) -> f32 {
        self.ratios.get(i).copied().unwrap_or(0.0)
    }

    /// Records the collapse state of pane `i` (no-op out of range).
    fn set_collapsed(&mut self, i: usize, value: Option<f32>) {
        if let Some(c) = self.collapsed.get_mut(i) {
            *c = value;
        }
    }

    fn min_of(&self, i: usize) -> f32 {
        if self.is_collapsed(i) {
            0.0
        } else {
            self.mins.get(i).copied().unwrap_or(0.0)
        }
    }

    fn max_of(&self, i: usize) -> f32 {
        if self.is_collapsed(i) {
            0.0
        } else {
            self.maxs.get(i).copied().unwrap_or(0.0)
        }
    }

    /// Sizes (dp) of the panes in `rect`, already within the limits.
    pub fn pane_sizes(&self, rect: LayoutRect) -> Vec<f32> {
        let avail = self.available(rect);
        let n = self.panes.len();
        let mut sizes: Vec<f32> = self.ratios.iter().map(|r| r * avail).collect();
        // Clamps and redistributes the remainder among the free panes, in proportion.
        for _ in 0..=n {
            let mut free = Vec::new();
            for (i, s) in sizes.iter_mut().enumerate() {
                let c = s.clamp(self.min_of(i), self.max_of(i).max(self.min_of(i)));
                *s = c;
                let room = if c <= self.min_of(i) + 0.001 {
                    1
                } else if c >= self.max_of(i) - 0.001 {
                    -1
                } else {
                    0
                };
                free.push(room);
            }
            let diff = avail - sizes.iter().sum::<f32>();
            if diff.abs() < 0.01 {
                break;
            }
            let takers: Vec<usize> = (0..n)
                .filter(|i| {
                    if diff > 0.0 {
                        free.get(*i) != Some(&-1)
                    } else {
                        free.get(*i) != Some(&1)
                    }
                })
                .filter(|i| !self.is_collapsed(*i))
                .collect();
            let weight: f32 = takers.iter().map(|i| self.ratio_at(*i).max(0.0001)).sum();
            if takers.is_empty() || weight <= 0.0 {
                break;
            }
            for i in takers {
                let ratio = self.ratio_at(i).max(0.0001);
                if let Some(size) = sizes.get_mut(i) {
                    *size += diff * ratio / weight;
                }
            }
        }
        sizes
    }

    /// Whether the horizontal geometry is mirrored (RTL, side by side).
    fn is_mirrored(&self) -> bool {
        self.rtl && self.axis == SplitPaneAxis::Horizontal
    }

    /// Rectangles of the panes (in RTL, side by side, pane 0 is the
    /// rightmost, where the layout engine places it).
    pub fn pane_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        mirrored(self.ltr_pane_rects(rect), rect, self.is_mirrored())
    }

    fn ltr_pane_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let sizes = self.pane_sizes(rect);
        let mut pos = self.origin(rect);
        sizes
            .iter()
            .map(|s| {
                let r = match self.axis {
                    SplitPaneAxis::Horizontal => LayoutRect::new(pos, rect.y, *s, rect.height),
                    SplitPaneAxis::Vertical => LayoutRect::new(rect.x, pos, rect.width, *s),
                };
                pos += s + self.line();
                r
            })
            .collect()
    }

    /// Visual lines of the dividers.
    pub fn handle_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let line = self.line();
        let panes = self.ltr_pane_rects(rect);
        let lines = panes
            .iter()
            .take(self.handle_ids.len())
            .map(|p| match self.axis {
                SplitPaneAxis::Horizontal => {
                    LayoutRect::new(p.x + p.width, rect.y, line, rect.height)
                }
                SplitPaneAxis::Vertical => {
                    LayoutRect::new(rect.x, p.y + p.height, rect.width, line)
                }
            })
            .collect();
        mirrored(lines, rect, self.is_mirrored())
    }

    /// Capture strips (8 dp centered on the line).
    pub fn grab_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let extra = ((SPLIT_PANE_GRAB_DP - self.line()) * 0.5).max(0.0);
        self.handle_rects(rect)
            .into_iter()
            .map(|b| match self.axis {
                SplitPaneAxis::Horizontal => {
                    LayoutRect::new(b.x - extra, b.y, b.width + 2.0 * extra, b.height)
                }
                SplitPaneAxis::Vertical => {
                    LayoutRect::new(b.x, b.y - extra, b.width, b.height + 2.0 * extra)
                }
            })
            .collect()
    }

    /// MD3 visual handle (4 × 32 dp) of divider `handle`.
    fn drag_handle_rect(&self, line: LayoutRect) -> LayoutRect {
        let sheet = self.metrics.components().sheet;
        let (w, h) = (sheet.drag_handle_height, sheet.drag_handle_width);
        let cx = line.x + line.width * 0.5;
        let cy = line.y + line.height * 0.5;
        match self.axis {
            SplitPaneAxis::Horizontal => LayoutRect::new(cx - w * 0.5, cy - h * 0.5, w, h),
            SplitPaneAxis::Vertical => LayoutRect::new(cx - h * 0.5, cy - w * 0.5, h, w),
        }
    }

    fn known_rect(&self, rect: LayoutRect) -> LayoutRect {
        let known = self.rect.get();
        if known.width > 0.0 && known.height > 0.0 {
            known
        } else {
            rect
        }
    }

    /// Moves divider `handle` by `delta` px from `(a, b)` (sizes
    /// of the neighbors), limited by both; returns whether anything changed.
    fn shift(&mut self, rect: LayoutRect, handle: usize, sizes: &[f32], delta: f32) -> bool {
        let (i, j) = (handle, handle + 1);
        let (Some(a), Some(b)) = (sizes.get(i).copied(), sizes.get(j).copied()) else {
            return false;
        };
        let lo = (self.min_of(i) - a).max(b - self.max_of(j));
        let hi = (self.max_of(i) - a).min(b - self.min_of(j));
        let d = if lo > hi { 0.0 } else { delta.clamp(lo, hi) };
        self.apply(rect, sizes, i, a + d, b - d)
    }

    /// Records the earlier sizes (`sizes`) with the new neighbors `a` and `b`.
    fn apply(&mut self, rect: LayoutRect, sizes: &[f32], i: usize, a: f32, b: f32) -> bool {
        let avail = self.available(rect);
        if avail <= 0.0 {
            return false;
        }
        let mut sizes = sizes.to_vec();
        let before = self.ratios.clone();
        if let Some(size) = sizes.get_mut(i) {
            *size = a;
        }
        if let Some(size) = sizes.get_mut(i + 1) {
            *size = b;
        }
        self.ratios = sizes.iter().map(|s| (s / avail).max(0.0)).collect();
        self.retained.mark(Dirty::ALL);
        let sum: f32 = self.ratios.iter().sum();
        if sum > 0.0 {
            self.ratios.iter_mut().for_each(|r| *r /= sum);
        }
        let changed = before
            .iter()
            .zip(&self.ratios)
            .any(|(x, y)| (x - y).abs() > 1e-6);
        if changed {
            if let Some(cb) = &self.on_change {
                cb(&self.ratios);
            }
        }
        changed
    }

    /// Moves divider `handle` by `delta` px (positive grows the previous pane).
    pub fn move_handle(&mut self, rect: LayoutRect, handle: usize, delta: f32) -> bool {
        self.retained.mark(Dirty::ALL);
        let sizes = self.pane_sizes(rect);
        if handle + 1 >= sizes.len() {
            return false;
        }
        if self.is_collapsed(handle) && delta > 0.0 {
            if let Some(c) = self.collapsed.get_mut(handle) {
                *c = None;
            }
        }
        self.shift(rect, handle, &sizes, delta)
    }

    /// Collapses the pane before the divider or restores the earlier size.
    pub fn toggle_collapse(&mut self, rect: LayoutRect, handle: usize) -> bool {
        self.retained.mark(Dirty::ALL);
        let sizes = self.pane_sizes(rect);
        let Some(a) = sizes
            .get(handle)
            .copied()
            .filter(|_| handle + 1 < sizes.len())
        else {
            return false;
        };
        let avail = self.available(rect);
        match self.collapsed.get_mut(handle).and_then(|c| c.take()) {
            Some(saved) => {
                let target = saved * avail;
                self.shift(rect, handle, &sizes, target - a)
            }
            None => {
                let saved = self.ratio_at(handle);
                self.set_collapsed(handle, Some(saved));
                let changed = self.shift(rect, handle, &sizes, -a);
                if !changed {
                    self.set_collapsed(handle, None);
                }
                changed
            }
        }
    }

    fn key_delta(&self, code: KeyCode) -> Option<f32> {
        // In RTL pane `h` is right of its divider: ArrowLeft grows it.
        let code = match (self.is_mirrored(), code) {
            (true, KeyCode::ArrowLeft) => KeyCode::ArrowRight,
            (true, KeyCode::ArrowRight) => KeyCode::ArrowLeft,
            (_, code) => code,
        };
        match (self.axis, code) {
            (SplitPaneAxis::Horizontal, KeyCode::ArrowLeft)
            | (SplitPaneAxis::Vertical, KeyCode::ArrowUp) => Some(-1.0),
            (SplitPaneAxis::Horizontal, KeyCode::ArrowRight)
            | (SplitPaneAxis::Vertical, KeyCode::ArrowDown) => Some(1.0),
            _ => None,
        }
    }

    fn hit_handle(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        self.grab_rects(rect)
            .iter()
            .position(|r| r.contains_point(x, y))
    }

    /// Position along the axis, growing toward the later panes (leftward
    /// in RTL), so a drag delta keeps its meaning.
    fn axis_pos(&self, x: f32, y: f32) -> f32 {
        match self.axis {
            SplitPaneAxis::Horizontal if self.is_mirrored() => -x,
            SplitPaneAxis::Horizontal => x,
            SplitPaneAxis::Vertical => y,
        }
    }

    fn handle_label(&self, h: usize) -> String {
        let a = self.labels.get(h).map_or("", String::as_str);
        let b = self.labels.get(h + 1).map_or("", String::as_str);
        fill(self.strings.splitter_template, &[a, b])
    }
}

impl Md3SplitPane {
    /// Container key style: axis and spacing between panes.
    fn container_flex_style(&self) -> FlexDivStyle {
        let line = CssValue::Dp(self.line());
        let mut style = if self.axis == SplitPaneAxis::Horizontal {
            FlexDivStyle::row()
        } else {
            FlexDivStyle::col()
        };
        style.gap_row = line.clone();
        style.gap_col = line;
        style.width = CssValue::Percent(100.0);
        style.height = CssValue::Percent(100.0);
        style
    }

    /// Layout key: children and the limits and ratios that shape the nodes.
    fn layout_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        RetainedContainer::children_key(&self.panes).hash(&mut hasher);
        for v in self.ratios.iter().chain(&self.mins).chain(&self.maxs) {
            v.to_bits().hash(&mut hasher);
        }
        hasher.finish()
    }

    fn build_layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let horizontal = self.axis == SplitPaneAxis::Horizontal;
        let mut nodes = Vec::with_capacity(self.panes.len());
        for i in 0..self.panes.len() {
            let node = match self.panes.get_mut(i) {
                Some(pane) => pane.laid_out(engine, ctx),
                None => continue,
            };
            if let Some(mut style) = engine.node_style(node) {
                let (min, max) = (self.min_of(i), self.max_of(i));
                let max = if max.is_finite() {
                    iron_engine_core::layout::Length::Points(max)
                } else {
                    iron_engine_core::layout::Length::Auto
                };
                let min = iron_engine_core::layout::Length::Points(min);
                if horizontal {
                    style.size.width = iron_engine_core::layout::Length::Auto;
                    style.size.height = iron_engine_core::layout::Length::Percent(100.0);
                    style.min_size.width = min;
                    style.max_size.width = max;
                } else {
                    style.size.width = iron_engine_core::layout::Length::Percent(100.0);
                    style.size.height = iron_engine_core::layout::Length::Auto;
                    style.min_size.height = min;
                    style.max_size.height = max;
                }
                style.flex_grow = self.ratio_at(i);
                style.flex_shrink = 1.0;
                style.flex_basis = iron_engine_core::layout::Length::Points(0.0);
                let _ = engine.set_style(node, style);
            }
            nodes.push(node);
        }
        let gap = iron_engine_core::layout::Length::Points(self.line());
        let none = iron_engine_core::layout::Length::Points(0.0);
        let style = iron_engine_core::layout::LayoutStyle {
            display: iron_engine_core::layout::Display::Flex,
            position_type: iron_engine_core::layout::PositionType::Relative,
            flex_direction: if horizontal {
                iron_engine_core::layout::FlexDirection::Row
            } else {
                iron_engine_core::layout::FlexDirection::Column
            },
            gap: iron_engine_core::layout::Gap {
                column: if horizontal { gap } else { none },
                row: if horizontal { none } else { gap },
            },
            size: iron_engine_core::layout::Size {
                width: iron_engine_core::layout::Length::Percent(100.0),
                height: iron_engine_core::layout::Length::Percent(100.0),
            },
            ..Default::default()
        };
        engine.new_container_node(style, &nodes)
    }
}

impl Widget for Md3SplitPane {
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        use iron_engine_core::core::cursor::CursorIcon;
        let rect = self.known_rect(rect);
        let on_divider = self.drag.is_some() || self.hit_handle(rect, point.x, point.y).is_some();
        on_divider.then_some(match self.axis {
            SplitPaneAxis::Horizontal => CursorIcon::ColResize,
            SplitPaneAxis::Vertical => CursorIcon::RowResize,
        })
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_container!(retained, panes);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::PAINT);
        }
        let style = self.container_flex_style();
        let key = self.layout_key();
        if self.retained.clean(&self.panes) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let node = self.build_layout(engine, ctx);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn z_layer(&self) -> u32 {
        5
    }

    // Like `DockSplitView`: only the divider strips are hit boxes.
    fn is_hit_testable(&self) -> bool {
        false
    }

    fn is_focusable(&self) -> bool {
        !self.handle_ids.is_empty()
    }

    /// The active handle paints its own pill ring; the central one is skipped
    /// so no layout-box ring is drawn around the grab band.
    fn focus_ring(
        &self,
        _rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        iron_engine_core::core::widget::FocusRing::Own
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _boxes: &mut LayoutBoxes,
    ) {
        self.rect.set(rect);
        for grab in self.grab_rects(rect) {
            hits.push(WidgetHitBox {
                geometry: None,
                id: self.id,
                rect: grab,
                clip: clip.intersect(rect),
                z_layer: self.z_layer(),
                is_focusable: true,
            });
        }
    }

    fn update_layout_boxes(&mut self, box_map: &LayoutBoxes) {
        if let Some(rect) = box_map.get(&self.id) {
            self.rect.set(*rect);
        }
        for child in self.children_mut() {
            child.update_layout_boxes(box_map);
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // The rectangle events use is taken in `update_layout_boxes`
        // (and with the hit boxes), not here: a retained paint skips `render`.
        let s = theme.scheme();
        let clip = clip.intersect(rect);
        let none = Argb::TRANSPARENT;
        for (h, line) in self.handle_rects(rect).into_iter().enumerate() {
            // Focus-visible.
            let lit = self.drag.as_ref().is_some_and(|d| d.handle == h)
                || self.hovered == Some(h)
                || (self.focused
                    && self.active == h
                    && iron_engine_core::core::interaction::focus_visible());
            out.push(shape(line, clip, [0.0; 4], s.outline_variant, none, 0.0));
            let handle = self.drag_handle_rect(line);
            let color = if lit { s.on_surface } else { s.outline };
            out.push(shape(
                handle,
                clip,
                [handle.width.min(handle.height) * 0.5; 4],
                color,
                none,
                0.0,
            ));
            // Focus-visible.
            if self.focused
                && self.active == h
                && iron_engine_core::core::interaction::focus_visible()
            {
                let ring = handle.inset(-3.0, -3.0);
                out.push(shape(
                    ring,
                    clip,
                    [ring.width.min(ring.height) * 0.5; 4],
                    none,
                    s.secondary,
                    2.0,
                ));
            }
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.panes
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.panes
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Marks only what the event changed. New proportions (a
        // drag, a key, a collapse) lay out again; focus, hover and the
        // active divider only repaint; an ignored event marks nothing.
        // Before, every event marked everything, so hovering the divider
        // laid out the panes on every move.
        let before = (self.ratios.clone(), self.collapsed.clone());
        let response = 'respond: {
            // The hit box is only the divider strip: the geometry is the one of the last paint.
            let rect = self.known_rect(rect);
            match event.kind {
                DomEventKind::Focus => {
                    self.focused = true;
                    EventResponse::Handled
                }
                DomEventKind::Blur => {
                    self.focused = false;
                    self.drag = None;
                    EventResponse::Handled
                }
                DomEventKind::PointerDown { x, y, .. } => match self.hit_handle(rect, x, y) {
                    Some(h) => {
                        let sizes = self.pane_sizes(rect);
                        self.active = h;
                        self.drag = Some(Drag {
                            handle: h,
                            start: self.axis_pos(x, y),
                            sizes,
                        });
                        EventResponse::Consumed
                    }
                    None => EventResponse::Ignored,
                },
                DomEventKind::PointerMove { x, y } => {
                    if let Some(d) = self.drag.take() {
                        let delta = self.axis_pos(x, y) - d.start;
                        if self.is_collapsed(d.handle) && delta > 0.0 {
                            self.set_collapsed(d.handle, None);
                        }
                        self.shift(rect, d.handle, &d.sizes, delta);
                        self.drag = Some(d);
                        break 'respond EventResponse::Consumed;
                    }
                    let now = self.hit_handle(rect, x, y);
                    if std::mem::replace(&mut self.hovered, now) != now {
                        EventResponse::Handled
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::PointerLeave if self.drag.is_none() => {
                    if self.hovered.take().is_some() {
                        EventResponse::Handled
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                    if self.drag.take().is_some() {
                        EventResponse::Consumed
                    } else {
                        EventResponse::Ignored
                    }
                }
                DomEventKind::AccessibilityItem { target, .. } => {
                    match self.handle_ids.iter().position(|id| *id == target) {
                        Some(h) => {
                            self.active = h;
                            EventResponse::Handled
                        }
                        None => EventResponse::Ignored,
                    }
                }
                DomEventKind::KeyDown {
                    key_code, shift, ..
                } if !self.handle_ids.is_empty() => {
                    let Some(code) = KeyCode::from_vk(key_code) else {
                        break 'respond EventResponse::Ignored;
                    };
                    let h = self.active.min(self.handle_ids.len() - 1);
                    let sizes = self.pane_sizes(rect);
                    let Some(a) = sizes.get(h).copied() else {
                        break 'respond EventResponse::Ignored;
                    };
                    if let Some(sign) = self.key_delta(code) {
                        let step = if shift {
                            SPLIT_PANE_FINE_STEP
                        } else {
                            SPLIT_PANE_KEY_STEP
                        };
                        self.move_handle(rect, h, sign * step);
                        break 'respond EventResponse::Consumed;
                    }
                    match code {
                        KeyCode::Enter => {
                            self.toggle_collapse(rect, h);
                            EventResponse::Consumed
                        }
                        KeyCode::Home => {
                            self.set_collapsed(h, None);
                            let min_h = self.mins.get(h).copied().unwrap_or(0.0);
                            self.move_handle(rect, h, min_h - a);
                            EventResponse::Consumed
                        }
                        KeyCode::End => {
                            self.set_collapsed(h, None);
                            let target = match self.maxs.get(h).copied() {
                                Some(max_h) if max_h.is_finite() => max_h,
                                _ => f32::MAX / 4.0,
                            };
                            self.move_handle(rect, h, target - a);
                            EventResponse::Consumed
                        }
                        KeyCode::F6 => {
                            let n = self.handle_ids.len();
                            self.active = if shift { (h + n - 1) % n } else { (h + 1) % n };
                            EventResponse::Consumed
                        }
                        _ => EventResponse::Ignored,
                    }
                }
                _ => EventResponse::Ignored,
            }
        };
        if (&self.ratios, &self.collapsed) != (&before.0, &before.1) {
            self.retained.mark(Dirty::ALL);
        } else if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
            .with_label(self.name.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused);
        node.active_descendant = self.handle_ids.get(self.active).copied();
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let avail = self.available(rect).max(1.0);
        let sizes = self.pane_sizes(rect);
        self.grab_rects(rect)
            .into_iter()
            .enumerate()
            .filter_map(|(h, r)| {
                let id = self.handle_ids.get(h).copied()?;
                let size = sizes.get(h).copied().unwrap_or(0.0);
                let pct = (size / avail * 100.0).clamp(0.0, 100.0);
                let lo = (self.min_of(h) / avail * 100.0).clamp(0.0, 100.0);
                let hi = (self.max_of(h) / avail * 100.0).clamp(lo, 100.0);
                Some(
                    AccessibleNode::new(id, AccessibilityRole::Splitter, r)
                        .with_orientation(match self.axis {
                            // Panes side by side: the divider is a vertical bar.
                            SplitPaneAxis::Horizontal => AccessibleOrientation::Vertical,
                            SplitPaneAxis::Vertical => AccessibleOrientation::Horizontal,
                        })
                        .with_label(self.handle_label(h))
                        .with_value(format!("{pct:.0}%"))
                        .with_range(
                            AccessibleRange::new(pct as f64, lo as f64, hi as f64)
                                .with_step((SPLIT_PANE_KEY_STEP / avail * 100.0) as f64),
                        )
                        .with_controls(self.panes.get(h).map(|p| p.id()).into_iter().collect())
                        .with_focusable(true)
                        .with_expanded(!self.is_collapsed(h)),
                )
            })
            .collect()
    }
}
