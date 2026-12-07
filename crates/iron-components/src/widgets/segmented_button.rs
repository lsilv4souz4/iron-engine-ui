//! # Material 3 segmented button
//!
//! Single or multiple selection, 2 to 5 segments of equal width, outlined
//! container with a connected shape (only the first and last segments have
//! rounded corners) and a check icon on the selected segment.

use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::app_style::StyleSlot;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::tokens::CornerRole;
use md3_icons::Md3IconPaths;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    disabled_container_with, disabled_content_with, shape, state_layer, styled_label_command,
    styled_text_width, InteractionFlags,
};
use super::group_support::{GroupEvent, GroupFocus};
use super::rtl_support::{mirror_radii, mirror_rect, mirror_x, spec_radii};

type SelectionCallback = Rc<dyn Fn(&[usize])>;

const PADDING: f32 = 12.0;
const ICON: u32 = 18;
const ICON_GAP: f32 = 8.0;
/// Minimum number of segments accepted by the segmented button.
pub const SEGMENTED_BUTTON_MIN_SEGMENTS: usize = 2;
/// Maximum number of segments accepted by the segmented button.
pub const SEGMENTED_BUTTON_MAX_SEGMENTS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Selection mode: one option at a time or several.
pub enum SegmentedButtonMode {
    #[default]
    /// Allows only one selected segment.
    Single,
    /// Allows several selected segments.
    Multi,
}

#[derive(Debug, Clone, PartialEq)]
/// Button segment, with a label and an optional icon.
pub struct SegmentedButtonSegment {
    /// Label of the segment.
    pub label: String,
    /// Shown while unselected; the selected segment shows the check icon.
    pub icon: Option<&'static str>,
}

impl SegmentedButtonSegment {
    /// Creates a segment with the given label.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
        }
    }

    /// Sets the icon of the segment (builder).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Segmented button. One focus stop: arrows move between segments, Enter or
/// Space toggles the focused one. `on_change` receives the selected indices
/// once per user change.
pub struct Md3SegmentedButton {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget id of the segmented button.
    pub id: WidgetId,
    // What the group draws is private and changed through setters
    // that mark it, so its paint is retained.
    name: String,
    mode: SegmentedButtonMode,
    disabled: bool,
    segments: Vec<SegmentedButtonSegment>,
    selected: Vec<bool>,
    segment_ids: Vec<WidgetId>,
    /// Focus, hover and press shared with `Md3ButtonGroup`.
    nav: GroupFocus,
    on_change: Option<SelectionCallback>,
    /// Retained layout and scheduler.
    retained: Retained,
}

impl std::fmt::Debug for Md3SegmentedButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SegmentedButton")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("mode", &self.mode)
            .field("segments", &self.segments)
            .field("selected", &self.selected)
            .field("focus_index", &self.nav.focus_index)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl Md3SegmentedButton {
    /// `name` is the accessible name of the whole group. Material 3 allows
    /// 2 to 5 segments; other counts are rejected.
    pub fn new(
        name: impl Into<String>,
        segments: Vec<SegmentedButtonSegment>,
        mode: SegmentedButtonMode,
    ) -> Result<Self, &'static str> {
        if !(SEGMENTED_BUTTON_MIN_SEGMENTS..=SEGMENTED_BUTTON_MAX_SEGMENTS)
            .contains(&segments.len())
        {
            return Err("A segmented button needs between 2 and 5 segments");
        }
        Ok(Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            name: name.into(),
            mode,
            disabled: false,
            selected: vec![false; segments.len()],
            segment_ids: segments.iter().map(|_| WidgetId::next()).collect(),
            segments,
            nav: GroupFocus::default(),
            on_change: None,
            retained: Retained::new(),
        })
    }

    with_id_builder!();

    /// Initial selection; single-select mode keeps only the first index.
    pub fn with_selected(mut self, indices: &[usize]) -> Self {
        self.selected.iter_mut().for_each(|s| *s = false);
        for &i in indices {
            if let Some(slot) = self.selected.get_mut(i) {
                *slot = true;
                if self.mode == SegmentedButtonMode::Single {
                    break;
                }
            }
        }
        self.nav.focus_index = self.selected_indices().first().copied().unwrap_or(0);
        self
    }

    with_disabled_builder!(
        /// Sets whether the group is disabled (builder).
        field disabled, mark Dirty::PAINT | Dirty::TEXT
    );

    /// Accessible name of the group.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A new accessible name of the group (not painted).
    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.name != name {
            self.name = name;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Selection mode of the group.
    pub fn mode(&self) -> SegmentedButtonMode {
        self.mode
    }

    /// A new selection mode. Going to single selection keeps only the first
    /// selected segment (repaints).
    pub fn set_mode(&mut self, mode: SegmentedButtonMode) {
        if self.mode != mode {
            self.mode = mode;
            if mode == SegmentedButtonMode::Single {
                let mut seen = false;
                for slot in &mut self.selected {
                    *slot = *slot && !seen;
                    seen |= *slot;
                }
            }
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Indicates whether the group is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Disables or enables the group (repaints it).
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Sets the callback called with the selected indices (builder).
    pub fn with_on_change(mut self, callback: impl Fn(&[usize]) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Segments of the group.
    pub fn segments(&self) -> &[SegmentedButtonSegment] {
        &self.segments
    }

    /// Widget ids of each segment.
    pub fn segment_ids(&self) -> &[WidgetId] {
        &self.segment_ids
    }

    /// Indices of the selected segments.
    pub fn selected_indices(&self) -> Vec<usize> {
        self.selected
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.then_some(i))
            .collect()
    }

    /// Indicates whether the segment at index `index` is selected.
    pub fn is_selected(&self, index: usize) -> bool {
        self.selected.get(index).copied().unwrap_or(false)
    }

    /// Index of the segment with keyboard focus.
    pub fn focus_index(&self) -> usize {
        self.nav.focus_index
    }

    /// Programmatic change; does not invoke `on_change`.
    pub fn set_selected(&mut self, index: usize, selected: bool) {
        if index >= self.selected.len() {
            return;
        }
        if self.mode == SegmentedButtonMode::Single && selected {
            self.selected.iter_mut().for_each(|s| *s = false);
        }
        if let Some(slot) = self.selected.get_mut(index) {
            *slot = selected;
        }
        self.retained.mark(Dirty::PAINT);
    }

    /// Height of the group container, in dp.
    pub fn container_height(&self) -> f32 {
        self.metrics
            .row_height(self.metrics.components().control.button_height, 20.0, 10.0)
    }

    /// Outlined container, vertically centered in the 48 dp touch target.
    pub fn container_rect(&self, rect: LayoutRect) -> LayoutRect {
        let h = self.container_height().min(rect.height);
        LayoutRect::new(rect.x, rect.y + (rect.height - h) * 0.5, rect.width, h)
    }

    /// Painted bounds of segment `index`: its rect, overlapping the shared
    /// 1 dp border with the previous segment (on its left in LTR, on its
    /// right in RTL).
    fn segment_bounds(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        let seg = self.ltr_segment_rect(rect, index);
        let bounds = if index == 0 {
            seg
        } else {
            LayoutRect::new(seg.x - 1.0, seg.y, seg.width + 1.0, seg.height)
        };
        mirror_rect(bounds, self.container_rect(rect), self.nav.rtl)
    }

    /// Equal-width segment inside the container, laid out from the left.
    fn ltr_segment_rect(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        let c = self.container_rect(rect);
        let w = c.width / self.segments.len().max(1) as f32;
        LayoutRect::new(c.x + w * index as f32, c.y, w, c.height)
    }

    /// Rectangle of the segment at index `index`, computed from `rect`.
    /// In RTL segment 0 is the rightmost (hit testing, paint and the
    /// accessibility tree all read this rectangle).
    pub fn segment_rect(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        mirror_rect(
            self.ltr_segment_rect(rect, index),
            self.container_rect(rect),
            self.nav.rtl,
        )
    }

    fn index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        if !rect.contains_point(x, y) {
            return None;
        }
        let c = self.container_rect(rect);
        let w = c.width / self.segments.len().max(1) as f32;
        // The LTR geometry, read at the point reflected for RTL.
        let x = mirror_x(x, c, self.nav.rtl);
        (w > 0.0).then(|| (((x - c.x) / w).floor().max(0.0) as usize).min(self.segments.len() - 1))
    }

    /// Outer corners are the slot's; the joined ones are square.
    fn corner_spec(&self, index: usize) -> [Option<CornerRole>; 4] {
        let square = Some(CornerRole::None);
        let first = if index == 0 { None } else { square };
        let last = if index + 1 == self.segments.len() {
            None
        } else {
            square
        };
        mirror_radii([first, last, last, first], self.nav.rtl)
    }

    /// Corner radii `[tl, tr, br, bl]` of segment `index`, from the theme.
    pub fn corner_radii(&self, index: usize, height: f32, theme: &ThemeManager) -> [f32; 4] {
        spec_radii(
            theme,
            StyleSlot::SegmentedButton,
            height,
            self.corner_spec(index),
        )
    }

    fn colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        selected: bool,
    ) -> (Argb, Argb, Argb) {
        // (container, content, outline)
        if self.disabled {
            (
                if selected {
                    disabled_container_with(s.on_surface, levels)
                } else {
                    Argb::TRANSPARENT
                },
                disabled_content_with(s.on_surface, levels),
                disabled_container_with(s.on_surface, levels),
            )
        } else if selected {
            // style-variant: segmented button variant colors
            (s.secondary_container, s.on_secondary_container, s.outline)
        } else {
            // style-variant: segmented button variant colors
            (Argb::TRANSPARENT, s.on_surface, s.outline)
        }
    }

    fn activate(&mut self, index: usize) -> EventResponse {
        if index >= self.segments.len() {
            return EventResponse::Ignored;
        }
        self.nav.focus_index = index;
        let changed = match self.mode {
            SegmentedButtonMode::Single if self.selected.get(index).copied().unwrap_or(false) => {
                false
            }
            SegmentedButtonMode::Single => {
                self.set_selected(index, true);
                true
            }
            SegmentedButtonMode::Multi => {
                if let Some(slot) = self.selected.get_mut(index) {
                    *slot = !*slot;
                }
                true
            }
        };
        if changed {
            if let Some(cb) = &self.on_change {
                cb(&self.selected_indices());
            }
        }
        EventResponse::Consumed
    }

    fn natural_segment_width(&self) -> f32 {
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        self.segments
            .iter()
            .map(|s| PADDING * 2.0 + ICON as f32 + ICON_GAP + styled_text_width(&s.label, &style))
            .fold(self.metrics.components().touch_target, f32::max)
    }
}

impl Widget for Md3SegmentedButton {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.nav.rtl = ctx.is_rtl();
        let width = self.natural_segment_width() * self.segments.len() as f32;
        let height = self
            .container_height()
            .max(self.metrics.components().touch_target);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.max_width = CssValue::Percent(100.0);
        style.flex_shrink = 0.0;
        // No children: the style (width, height) and the context are all the inputs.
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let i = self.nav.focus_index;
        if i >= self.segments.len() {
            return iron_engine_core::core::widget::FocusRing::Own;
        }
        iron_engine_core::core::widget::FocusRing::slot_corners(
            theme,
            self.segment_bounds(rect, i),
            StyleSlot::SegmentedButton,
            self.corner_spec(i),
        )
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        for i in 0..self.segments.len() {
            let seg = self.segment_rect(rect, i);
            let bounds = self.segment_bounds(rect, i);
            let selected = self.selected.get(i).copied().unwrap_or(false);
            let (container, content, outline) = self.colors(s, &theme.state_layers(), selected);
            let mut p = shape(
                bounds,
                clip,
                self.corner_radii(i, seg.height, theme),
                container,
                outline,
                1.0,
            );
            let opacity = InteractionFlags {
                hovered: self.nav.hovered == Some(i),
                pressed: self.nav.pressed == Some(i),
                focused: self.nav.focused && self.nav.focus_index == i,
            }
            .opacity_with(self.disabled, &theme.state_layers());
            p.state_color = state_layer(content, opacity);
            out.push(p);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        for (i, segment) in self.segments.iter().enumerate() {
            let seg = self.segment_rect(rect, i);
            let selected = self.selected.get(i).copied().unwrap_or(false);
            let (_, content, _) = self.colors(s, &theme.state_layers(), selected);
            let icon = if selected {
                Some(Md3IconPaths::CHECK)
            } else {
                segment.icon
            };
            let available = (seg.width - PADDING * 2.0).max(0.0);
            let icon_space = if icon.is_some() {
                ICON as f32 + ICON_GAP
            } else {
                0.0
            };
            let label = iron_engine_core::text::layout::ellipsize_weighted(
                &segment.label,
                style.size,
                style.weight,
                (available - icon_space).max(1.0),
            );
            let label_w = styled_text_width(&label, &style);
            let content_w = icon_space + label_w;
            let start = seg.x + ((seg.width - content_w) * 0.5).max(PADDING.min(seg.width * 0.5));
            let clip_seg = clip.intersect(seg);
            // In RTL the icon follows the label (it stays at the start side).
            let content_box = LayoutRect::new(start, seg.y, content_w, seg.height);
            let rtl = self.nav.rtl;
            if let Some(icon) = icon {
                let at = mirror_rect(
                    LayoutRect::new(start, seg.y, ICON as f32, seg.height),
                    content_box,
                    rtl,
                );
                out.push(TextDrawCommand::icon(
                    icon,
                    at.x,
                    seg.y + (seg.height - ICON as f32) * 0.5,
                    ICON,
                    content.to_linear_f32_rgba(),
                    clip_seg.to_array(),
                ));
            }
            let label_x = mirror_rect(
                LayoutRect::new(start + icon_space, seg.y, label_w, seg.height),
                content_box,
                rtl,
            )
            .x;
            out.push(styled_label_command(
                &label, label_x, seg, &style, content, clip_seg,
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, hover and press change the paint, activation the
        // selection; an ignored event (a move over the same segment) marks
        // nothing.
        let response = {
            let hit = self.index_at(rect, event.client_x, event.client_y);
            match self.nav.handle(
                event,
                hit,
                &self.segment_ids,
                self.segments.len(),
                self.disabled,
            ) {
                GroupEvent::Done(response) => response,
                GroupEvent::Activate(i) => self.activate(i),
            }
        };
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn tick(&mut self, _dt: f32) -> bool {
        false
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        // Single selection is a radio group; multiple is a toolbar
        // of toggle buttons (WAI-ARIA pattern for segmented buttons).
        let role = match self.mode {
            SegmentedButtonMode::Single => AccessibilityRole::RadioGroup,
            SegmentedButtonMode::Multi => AccessibilityRole::Toolbar,
        };
        let node = self
            .nav
            .root_node(
                self.id,
                role,
                rect,
                &self.name,
                self.disabled,
                &self.segment_ids,
            )
            .with_focusable(!self.disabled);
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let role = match self.mode {
            SegmentedButtonMode::Single => AccessibilityRole::RadioButton,
            SegmentedButtonMode::Multi => AccessibilityRole::CheckBox,
        };
        self.segments
            .iter()
            .enumerate()
            .filter_map(|(i, segment)| {
                let id = *self.segment_ids.get(i)?;
                let selected = self.selected.get(i).copied().unwrap_or(false);
                let mut node = AccessibleNode::new(id, role, self.segment_rect(rect, i))
                    // The state is in `toggled`/`selected` (the reader
                    // speaks it in its own language); no English value.
                    .with_label(segment.label.clone())
                    .with_toggled(selected)
                    .with_position(i + 1, self.segments.len())
                    .with_focusable(!self.disabled)
                    .with_disabled(self.disabled);
                node.selected = Some(selected);
                Some(node)
            })
            .collect()
    }
}
