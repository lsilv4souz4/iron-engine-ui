//! # Split Layout and Interactive Dividers (Task 12)
//!
//! Horizontal and vertical splits with resizable bars, normalized proportions,
//! respect for minimum size constraints and Material Design 3 visual feedback.

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, FocusRing, Widget, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::docking::SplitAxis;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::layout::NodeId;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

// Material 3 defaults from IronDesign `ComponentMetrics` (the split view
// has no theme at construction; `splitter_size` and `min_size_*` stay editable).
/// Default divider thickness, in dp.
pub const DEFAULT_SPLITTER_SIZE_DP: f32 =
    md3_design::ComponentMetrics::MATERIAL3.dock.splitter_size;
/// Minimum size of each split pane, in dp.
pub const MIN_PANE_SIZE_DP: f32 = md3_design::ComponentMetrics::MATERIAL3.dock.min_pane_size;
/// Minimum width (dp) of the divider's pointer area, centred on the
/// bar. The 4 dp bar alone is hard to grab; 8 dp keeps the panes' edges
/// almost whole.
pub const SPLITTER_GRAB_DP: f32 = 8.0;

/// Smallest proportion a split can give to its first pane.
pub const MIN_RATIO: f32 = 0.05;
/// Largest proportion a split can give to its first pane.
pub const MAX_RATIO: f32 = 0.95;
/// Proportion used when a value is not a finite number.
const DEFAULT_RATIO: f32 = 0.5;
/// Proportion moved by one press of an arrow key on the divider.
pub const SPLITTER_KEY_STEP: f32 = 0.05;

/// The one rule for a split proportion: a finite value is kept inside
/// [`MIN_RATIO`, `MAX_RATIO`]; NaN or an infinity (which `clamp` would pass
/// through unchanged) becomes [`DEFAULT_RATIO`].
fn valid_ratio(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(MIN_RATIO, MAX_RATIO)
    } else {
        DEFAULT_RATIO
    }
}

/// Interactive state of the divider bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitterState {
    /// Divider at rest.
    Normal,
    /// Divider under the pointer.
    Hovered,
    /// Divider being dragged.
    Dragging,
}

/// A two-node split container with a resize bar in the middle.
#[derive(Debug)]
pub struct DockSplitView {
    id: WidgetId,
    /// Id of the split node in the workspace model.
    pub split_id: Option<iron_engine_core::docking::NodeIndex>,
    /// Axis of the split.
    pub axis: SplitAxis,
    /// Proportion occupied by the first pane.
    pub ratio: f32,
    /// Divider thickness.
    pub splitter_size: f32,
    /// Child widgets of the split.
    pub children: Vec<Box<dyn Widget>>,
    /// Interaction state of the divider.
    pub state: SplitterState,
    /// Whether the divider holds the keyboard focus.
    focused: bool,
    drag_start_pos: f32,
    drag_start_ratio: f32,
    last_splitter_rect: LayoutRect,
    /// Whole split area seen by the last layout (the hit box is only the bar).
    split_rect: std::cell::Cell<LayoutRect>,
    /// Minimum size of the first pane.
    pub min_size_first: f32,
    /// Minimum size of the second pane.
    pub min_size_second: f32,
    /// Retained layout. A drag of the divider marks the layout, a
    /// hover the paint; the public fields of a mounted split are only
    /// reached through `downcast_mut` (the workspace does so), which marks
    /// everything.
    retained: RetainedContainer,
    /// Texts of the last layout's locale (the divider's name).
    strings: &'static iron_engine_core::locale::UiStrings,
}

impl DockSplitView {
    /// Creates a split with the two panes on the given axis.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(axis: SplitAxis, first: Box<dyn Widget>, second: Box<dyn Widget>) -> Self {
        Self {
            id: WidgetId::next(),
            split_id: None,
            axis,
            ratio: 0.5,
            splitter_size: DEFAULT_SPLITTER_SIZE_DP,
            children: vec![first, second],
            state: SplitterState::Normal,
            focused: false,
            drag_start_pos: 0.0,
            drag_start_ratio: 0.5,
            last_splitter_rect: LayoutRect::default(),
            split_rect: std::cell::Cell::new(LayoutRect::default()),
            min_size_first: MIN_PANE_SIZE_DP,
            min_size_second: MIN_PANE_SIZE_DP,
            retained: RetainedContainer::new(),
            strings: iron_engine_core::locale::UiStrings::of(
                iron_engine_core::locale::Locale::default(),
            ),
        }
    }

    /// What the layout reads besides the children (the node is a plain
    /// layout style, so these go in the key of the record).
    fn layout_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        RetainedContainer::children_key(&self.children).hash(&mut hasher);
        (self.axis == SplitAxis::Horizontal).hash(&mut hasher);
        for value in [
            self.ratio,
            self.splitter_size,
            self.min_size_first,
            self.min_size_second,
        ] {
            value.to_bits().hash(&mut hasher);
        }
        hasher.finish()
    }

    with_id_builder!();

    /// Associates the split with a model node.
    pub fn with_split_id(mut self, split_id: iron_engine_core::docking::NodeIndex) -> Self {
        self.split_id = Some(split_id);
        self
    }

    /// Sets the proportion of the first pane.
    pub fn with_ratio(mut self, ratio: f32) -> Self {
        self.ratio = valid_ratio(ratio);
        self
    }

    /// Sets the minimum sizes of both panes.
    pub fn with_min_sizes(mut self, min_first: f32, min_second: f32) -> Self {
        self.min_size_first = min_first;
        self.min_size_second = min_second;
        self
    }

    /// Computes the divider rectangle inside `total_rect`.
    pub fn compute_splitter_rect(&self, total_rect: LayoutRect) -> LayoutRect {
        match self.axis {
            SplitAxis::Horizontal => {
                let avail = (total_rect.width - self.splitter_size).max(0.0);
                let ideal_left = avail * self.ratio;
                let left_w = if avail >= self.min_size_first + self.min_size_second {
                    ideal_left.clamp(
                        self.min_size_first,
                        (avail - self.min_size_second).max(self.min_size_first),
                    )
                } else if self.min_size_first + self.min_size_second > 0.0 {
                    avail * (self.min_size_first / (self.min_size_first + self.min_size_second))
                } else {
                    ideal_left
                };
                let x = total_rect.x + left_w;
                LayoutRect::new(x, total_rect.y, self.splitter_size, total_rect.height)
            }
            SplitAxis::Vertical => {
                let avail = (total_rect.height - self.splitter_size).max(0.0);
                let ideal_top = avail * self.ratio;
                let top_h = if avail >= self.min_size_first + self.min_size_second {
                    ideal_top.clamp(
                        self.min_size_first,
                        (avail - self.min_size_second).max(self.min_size_first),
                    )
                } else if self.min_size_first + self.min_size_second > 0.0 {
                    avail * (self.min_size_first / (self.min_size_first + self.min_size_second))
                } else {
                    ideal_top
                };
                let y = total_rect.y + top_h;
                LayoutRect::new(total_rect.x, y, total_rect.width, self.splitter_size)
            }
        }
    }

    /// Pointer area of the divider: the bar widened to [`SPLITTER_GRAB_DP`]
    /// across the split axis.
    pub fn splitter_grab_rect(&self, total_rect: LayoutRect) -> LayoutRect {
        let bar = self.compute_splitter_rect(total_rect);
        let extra = ((SPLITTER_GRAB_DP - self.splitter_size) / 2.0).max(0.0);
        match self.axis {
            SplitAxis::Horizontal => {
                LayoutRect::new(bar.x - extra, bar.y, bar.width + 2.0 * extra, bar.height)
            }
            SplitAxis::Vertical => {
                LayoutRect::new(bar.x, bar.y - extra, bar.width, bar.height + 2.0 * extra)
            }
        }
    }
}

impl Widget for DockSplitView {
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        use iron_engine_core::core::cursor::CursorIcon;
        let known = self.split_rect.get();
        let rect = if known.width > 0.0 && known.height > 0.0 {
            known
        } else {
            rect
        };
        let on_divider = self.state == SplitterState::Dragging
            || self
                .splitter_grab_rect(rect)
                .contains_point(point.x, point.y);
        on_divider.then_some(match self.axis {
            SplitAxis::Horizontal => CursorIcon::ColResize,
            SplitAxis::Vertical => CursorIcon::RowResize,
        })
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    /// The divider takes keyboard focus, so arrow keys reach it.
    fn is_focusable(&self) -> bool {
        true
    }

    /// The ring surrounds the divider's bar, not the whole split.
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> FocusRing {
        FocusRing::role(
            theme,
            self.splitter_grab_rect(self.current_area(rect)),
            md3_design::tokens::CornerRole::ExtraSmall,
            md3_design::shape::CornerSides::All,
        )
    }

    /// A separator whose value is the first pane's share, in percent.
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let bar = self.compute_splitter_rect(self.current_area(rect));
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Splitter, bar)
                .with_label(self.strings.dock_splitter)
                .with_value(format!("{:.0}%", self.ratio * 100.0))
                .with_focusable(true)
                .with_focused(self.focused),
        )
    }

    iron_engine_core::retained_container!(retained, children);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        let flex = iron_engine_core::css::flexbox::FlexDivStyle::row();
        let key = self.layout_key();
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &flex, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let child1 = if let Some(first) = self.children.get_mut(0) {
            first.laid_out(engine, ctx)
        } else {
            engine.fallback_leaf_node()
        };

        let child2 = if let Some(second) = self.children.get_mut(1) {
            second.laid_out(engine, ctx)
        } else {
            engine.fallback_leaf_node()
        };

        // Reads and keeps the layout style already set on the children, updating the sizing proportionally
        // and subtracting the splitter thickness via flex_grow and flex_basis: 0.0 (avoids geometric overflow)
        if let Some(mut cur_style1) = engine.node_style(child1) {
            match self.axis {
                SplitAxis::Horizontal => {
                    cur_style1.size.width = iron_engine_core::layout::Length::Auto;
                    cur_style1.size.height = iron_engine_core::layout::Length::Percent(100.0);
                    cur_style1.min_size.width =
                        iron_engine_core::layout::Length::Points(self.min_size_first);
                    cur_style1.flex_grow = self.ratio;
                    cur_style1.flex_shrink = 1.0;
                    cur_style1.flex_basis = iron_engine_core::layout::Length::Points(0.0);
                }
                SplitAxis::Vertical => {
                    cur_style1.size.width = iron_engine_core::layout::Length::Percent(100.0);
                    cur_style1.size.height = iron_engine_core::layout::Length::Auto;
                    cur_style1.min_size.height =
                        iron_engine_core::layout::Length::Points(self.min_size_first);
                    cur_style1.flex_grow = self.ratio;
                    cur_style1.flex_shrink = 1.0;
                    cur_style1.flex_basis = iron_engine_core::layout::Length::Points(0.0);
                }
            }
            let _ = engine.set_style(child1, cur_style1);
        }

        if let Some(mut cur_style2) = engine.node_style(child2) {
            match self.axis {
                SplitAxis::Horizontal => {
                    cur_style2.size.width = iron_engine_core::layout::Length::Auto;
                    cur_style2.size.height = iron_engine_core::layout::Length::Percent(100.0);
                    cur_style2.min_size.width =
                        iron_engine_core::layout::Length::Points(self.min_size_second);
                    cur_style2.flex_grow = 1.0 - self.ratio;
                    cur_style2.flex_shrink = 1.0;
                    cur_style2.flex_basis = iron_engine_core::layout::Length::Points(0.0);
                }
                SplitAxis::Vertical => {
                    cur_style2.size.width = iron_engine_core::layout::Length::Percent(100.0);
                    cur_style2.size.height = iron_engine_core::layout::Length::Auto;
                    cur_style2.min_size.height =
                        iron_engine_core::layout::Length::Points(self.min_size_second);
                    cur_style2.flex_grow = 1.0 - self.ratio;
                    cur_style2.flex_shrink = 1.0;
                    cur_style2.flex_basis = iron_engine_core::layout::Length::Points(0.0);
                }
            }
            let _ = engine.set_style(child2, cur_style2);
        }

        let parent_style = iron_engine_core::layout::LayoutStyle {
            display: iron_engine_core::layout::Display::Flex,
            // The engine needs every container to be
            // the containing block of its absolute children.
            position_type: iron_engine_core::layout::PositionType::Relative,
            flex_direction: match self.axis {
                SplitAxis::Horizontal => iron_engine_core::layout::FlexDirection::Row,
                SplitAxis::Vertical => iron_engine_core::layout::FlexDirection::Column,
            },
            gap: iron_engine_core::layout::Gap {
                column: if self.axis == SplitAxis::Horizontal {
                    iron_engine_core::layout::Length::Points(self.splitter_size)
                } else {
                    iron_engine_core::layout::Length::Points(0.0)
                },
                row: if self.axis == SplitAxis::Vertical {
                    iron_engine_core::layout::Length::Points(self.splitter_size)
                } else {
                    iron_engine_core::layout::Length::Points(0.0)
                },
            },
            size: iron_engine_core::layout::Size {
                width: iron_engine_core::layout::Length::Percent(100.0),
                height: iron_engine_core::layout::Length::Percent(100.0),
            },
            ..Default::default()
        };

        let node = engine.new_container_node(parent_style, &[child1, child2]);
        self.retained.record(engine, start, node, ctx, &flex, key)
    }

    fn z_layer(&self) -> u32 {
        5
    }

    // The split used to register its whole area as a hit box on
    // layer 5, above both panes (layer 0): every press on a tab, a close
    // button or the content of a split workspace reached the divider, which
    // ignored it. Only the divider's grab area is a hit box now.
    fn is_hit_testable(&self) -> bool {
        false
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<iron_engine_core::core::interaction::WidgetHitBox>,
        _boxes: &mut LayoutBoxes,
    ) {
        self.split_rect.set(rect);
        let grab = self.splitter_grab_rect(rect);
        hits.push(iron_engine_core::core::interaction::WidgetHitBox {
            geometry: None,
            id: self.id,
            rect: grab,
            clip: clip.intersect(rect),
            z_layer: self.z_layer(),
            is_focusable: true,
        });
    }

    fn update_layout_boxes(&mut self, box_map: &LayoutBoxes) {
        if let Some(rect) = box_map.get(&self.id) {
            self.split_rect.set(*rect);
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
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let splitter_rect = self.compute_splitter_rect(rect);
        let eff_clip = clip.intersect(rect);
        let s = theme.scheme();

        let color = match self.state {
            SplitterState::Dragging => s.primary,
            SplitterState::Hovered => s.primary.with_alpha(150),
            SplitterState::Normal => s.outline_variant.with_alpha(80),
        };

        instances.push(GpuPrimitiveInstance {
            bounds: [
                splitter_rect.x,
                splitter_rect.y,
                splitter_rect.width,
                splitter_rect.height,
            ],
            clip_bounds: eff_clip.to_array(),
            corner_radii: [1.0, 1.0, 1.0, 1.0], // geometry: splitter handle
            bg_color: color.to_linear_f32_rgba(),
            state_color: [0.0; 4],
            border_color: [0.0; 4],
            ripple_data: [0.0; 4],
            shadow_data: [0.0; 4],
            shadow_key: [0.0; 4],
            notch_data: [0.0; 4],
        });
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // The divider's state is painted (also after a move answered
        // `Ignored`), the ratio is laid out.
        let (ratio, state, focused) = (self.ratio, self.state, self.focused);
        let response = self.handle(event, rect);
        if self.ratio != ratio {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        } else if self.state != state || self.focused != focused {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }
}

impl DockSplitView {
    /// The whole split area seen by the last layout, or `rect` before one.
    fn current_area(&self, rect: LayoutRect) -> LayoutRect {
        let known = self.split_rect.get();
        if known.width > 0.0 && known.height > 0.0 {
            known
        } else {
            rect
        }
    }

    fn handle(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // A press arrives with the rect of the hit box (only the grab area):
        // the geometry comes from the whole split seen by the last frame.
        let known = self.split_rect.get();
        let rect = if known.width > 0.0 && known.height > 0.0 {
            known
        } else {
            rect
        };
        self.last_splitter_rect = self.splitter_grab_rect(rect);

        match event.kind {
            DomEventKind::PointerDown { x, y, .. } => {
                if self.last_splitter_rect.contains_point(x, y) {
                    self.state = SplitterState::Dragging;
                    self.drag_start_pos = match self.axis {
                        SplitAxis::Horizontal => x,
                        SplitAxis::Vertical => y,
                    };
                    self.drag_start_ratio = self.ratio;
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerMove { x, y } => {
                if self.state == SplitterState::Dragging {
                    let cur = match self.axis {
                        SplitAxis::Horizontal => x,
                        SplitAxis::Vertical => y,
                    };
                    let delta = cur - self.drag_start_pos;
                    let total_len = match self.axis {
                        SplitAxis::Horizontal => rect.width.max(1.0),
                        SplitAxis::Vertical => rect.height.max(1.0),
                    };

                    let delta_ratio = delta / total_len;
                    self.ratio = valid_ratio(self.drag_start_ratio + delta_ratio);
                    EventResponse::Consumed
                } else if self.last_splitter_rect.contains_point(x, y) {
                    self.state = SplitterState::Hovered;
                    EventResponse::Ignored
                } else {
                    self.state = SplitterState::Normal;
                    EventResponse::Ignored
                }
            }
            // The pointer left the grab area (it is the only hit box now).
            DomEventKind::PointerLeave if self.state == SplitterState::Hovered => {
                self.state = SplitterState::Normal;
                EventResponse::Ignored
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                if self.state == SplitterState::Dragging {
                    self.state = SplitterState::Normal;
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            // Keyboard focus. The arrows of the divider's own axis
            // move the proportion one fixed step; the limits are the same ones
            // the pointer obeys.
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                EventResponse::Handled
            }
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } if self.focused => {
                let step = match (self.axis, key_code) {
                    (SplitAxis::Horizontal, vk::ArrowLeft) | (SplitAxis::Vertical, vk::ArrowUp) => {
                        -SPLITTER_KEY_STEP
                    }
                    (SplitAxis::Horizontal, vk::ArrowRight)
                    | (SplitAxis::Vertical, vk::ArrowDown) => SPLITTER_KEY_STEP,
                    _ => return EventResponse::Ignored,
                };
                self.ratio = valid_ratio(self.ratio + step);
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }
}
