//! # Timeline
//!
//! `Md3Timeline` shows events in order: each event has a marker (a `primary`
//! circle, with an optional icon), a connector line (`outline_variant`) to the
//! next marker, a title (Label Large), a subtitle (Body Small), a time
//! (Label Medium) and, optionally, a content block (a child widget).
//!
//! Vertical: events go down a central axis. `Left` puts the text on the left
//! of the axis (axis on the right edge), `Right` on the right (axis on the left edge) and
//! `Alternate` alternates the sides, with the axis in the center. The content block sits
//! right below the header of its event and on the same side of the axis (in
//! `Alternate`, half the width, as in MD3; in `Left`/`Right`, the full
//! width of that side), the theme's text gap from the axis. Horizontal: events
//! run from left to right, with the text above the axis and the content below
//! (`align` does not apply).
//!
//! Accessibility tree: `List` with one `ListItem` per event (position and
//! set size) and label = title + time. `tick` is forwarded to the
//! event contents and only requests a frame when one of them does.

use iron_engine_core::layout::engine::LayoutBoxes;

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::RetainedContainer;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::TextLayout;

use md3_design::TimelineMetrics;

use super::rtl_support::mirrored;

const ICON_DP: u32 = 14;

/// Side of the text and content relative to the axis (vertical).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimelineAlign {
    #[default]
    /// Side on which the event appears: left.
    Left,
    /// Side on which the event appears: right.
    Right,
    /// Events alternate between left and right.
    Alternate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Timeline orientation.
pub enum TimelineOrientation {
    #[default]
    /// Vertical timeline.
    Vertical,
    /// Horizontal timeline.
    Horizontal,
}

/// An event of the timeline. `content` is an optional widget shown below
/// the header.
pub struct TimelineEvent {
    /// Event title.
    pub title: String,
    /// Optional event subtitle.
    pub subtitle: Option<String>,
    /// Optional event time text.
    pub time_text: Option<String>,
    /// Path of the (vector) icon inside the marker.
    pub icon: Option<&'static str>,
    /// Optional content displayed next to the event.
    pub content: Option<Box<dyn Widget>>,
}

impl TimelineEvent {
    /// Creates an event with the given title.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            time_text: None,
            icon: None,
            content: None,
        }
    }

    /// Sets the event subtitle (builder).
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets the event time (builder).
    pub fn with_time(mut self, time: impl Into<String>) -> Self {
        self.time_text = Some(time.into());
        self
    }

    /// Sets the event icon from the SVG path (builder).
    pub fn with_icon(mut self, path: &'static str) -> Self {
        self.icon = Some(path);
        self
    }

    /// Sets the event content (builder).
    pub fn with_content(mut self, content: impl Widget + 'static) -> Self {
        self.content = Some(Box::new(content));
        self
    }
}

impl std::fmt::Debug for TimelineEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineEvent")
            .field("title", &self.title)
            .field("subtitle", &self.subtitle)
            .field("time_text", &self.time_text)
            .field("icon", &self.icon)
            .field("has_content", &self.content.is_some())
            .finish()
    }
}

/// Margins and padding of one content slot, set by the timeline before layout.
#[derive(Debug, Clone)]
struct SlotSpec {
    /// Top, right and left margins.
    margin: [CssValue; 3],
    width: Option<f32>,
    /// Text gap on the left (`true`) or right side of the content.
    gap_left: bool,
    gap: f32,
}

impl Default for SlotSpec {
    fn default() -> Self {
        Self {
            margin: [CssValue::Dp(0.0), CssValue::Dp(0.0), CssValue::Dp(0.0)],
            width: None,
            gap_left: false,
            gap: 0.0,
        }
    }
}

/// Invisible wrapper that places one event's content block (its only child)
/// beside the spine.
struct TimelineSlot {
    id: WidgetId,
    spec: SlotSpec,
    content: Vec<Box<dyn Widget>>,
}

impl std::fmt::Debug for TimelineSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineSlot")
            .field("id", &self.id)
            .field("spec", &self.spec)
            .finish_non_exhaustive()
    }
}

impl Widget for TimelineSlot {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let mut style = FlexDivStyle::col();
        style.flex_shrink = 0.0;
        let [top, right, left] = self.spec.margin.clone();
        style.margin_top = top;
        style.margin_right = right;
        style.margin_left = left;
        if let Some(w) = self.spec.width {
            style.width = CssValue::Dp(w);
        }
        if self.spec.gap_left {
            style.padding_left = CssValue::Dp(self.spec.gap);
        } else {
            style.padding_right = CssValue::Dp(self.spec.gap);
        }
        let kids: Vec<NodeId> = self
            .content
            .iter_mut()
            .map(|c| c.laid_out(engine, ctx))
            .collect();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &kids);
        node
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.content
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.content
    }
}

/// Header data of an event (without the content, which becomes a child of the widget).
#[derive(Debug, Clone, PartialEq)]
struct Header {
    title: String,
    subtitle: Option<String>,
    time_text: Option<String>,
    icon: Option<&'static str>,
}

/// Timeline with ordered events and configurable alignment and orientation.
pub struct Md3Timeline {
    /// Widget id of the timeline.
    pub id: WidgetId,
    /// Accessible name of the timeline.
    pub name: String,
    /// Label given by the user (`with_label`); `None` uses the locale default.
    name_user: Option<String>,
    /// The label's source when it is a signal or a computed value.
    name_bind: Option<iron_engine_core::core::prop::Bind<String>>,
    /// Text table of the last layout (pt-BR before the first one).
    strings: &'static UiStrings,
    headers: Vec<Header>,
    event_ids: Vec<WidgetId>,
    /// Index in `children` of each event content, if any.
    content_of: Vec<Option<usize>>,
    children: Vec<Box<dyn Widget>>,
    /// Size (width, height) of each child in the last layout pass.
    child_sizes: Vec<(f32, f32)>,
    align: TimelineAlign,
    orientation: TimelineOrientation,
    metrics: UiMetrics,
    /// Text direction of the last layout. RTL mirrors the sides
    /// (`Left` puts the text on the right of the spine) and runs the
    /// horizontal timeline from the right.
    rtl: bool,
    /// Retained layout of the container (content slots are not retained,
    /// so with content the timeline does not settle cleanly).
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3Timeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Timeline")
            .field("id", &self.id)
            .field("events", &self.headers.len())
            .field("align", &self.align)
            .field("orientation", &self.orientation)
            .finish_non_exhaustive()
    }
}

impl Md3Timeline {
    /// Creates a timeline with the given events.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(events: Vec<TimelineEvent>) -> Self {
        let n = events.len();
        let mut headers = Vec::with_capacity(n);
        let mut children: Vec<Box<dyn Widget>> = Vec::new();
        let mut content_of = Vec::with_capacity(n);
        for event in events {
            headers.push(Header {
                title: event.title,
                subtitle: event.subtitle,
                time_text: event.time_text,
                icon: event.icon,
            });
            match event.content {
                Some(content) => {
                    content_of.push(Some(children.len()));
                    children.push(Box::new(TimelineSlot {
                        id: WidgetId::next(),
                        spec: SlotSpec::default(),
                        content: vec![content],
                    }));
                }
                None => content_of.push(None),
            }
        }
        let child_sizes = vec![(0.0, 0.0); children.len()];
        let strings = UiStrings::of(Locale::default());
        Self {
            id: WidgetId::next(),
            name: strings.timeline_label.to_owned(),
            name_user: None,
            name_bind: None,
            strings,
            headers,
            event_ids: (0..n).map(|_| WidgetId::next()).collect(),
            content_of,
            children,
            child_sizes,
            align: TimelineAlign::default(),
            orientation: TimelineOrientation::default(),
            metrics: UiMetrics::default(),
            rtl: false,
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// List label for screen readers: a fixed text or a signal the timeline
    /// follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(
        mut self,
        name: impl Into<iron_engine_core::core::prop::Prop<String>>,
    ) -> Self {
        let (name, bind) = name.into().into_parts();
        self.name = name.clone();
        self.name_user = Some(name);
        self.name_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                iron_engine_core::core::dirty::Dirty::LAYOUT
                    | iron_engine_core::core::dirty::Dirty::PAINT,
            )
        });
        self
    }

    /// Sets the alignment of the events (builder).
    pub fn with_align(mut self, align: TimelineAlign) -> Self {
        self.align = align;
        self
    }

    /// Sets the timeline orientation (builder).
    pub fn with_orientation(mut self, orientation: TimelineOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Number of events.
    pub fn len(&self) -> usize {
        self.headers.len()
    }

    /// Tells whether there are no events.
    pub fn is_empty(&self) -> bool {
        self.headers.is_empty()
    }

    /// Side (left = `true`) of the text of event `i` in the vertical layout,
    /// as drawn: in RTL the sides are mirrored (`Left` is on the right).
    pub fn is_left(&self, i: usize) -> bool {
        let left = match self.align {
            TimelineAlign::Left => true,
            TimelineAlign::Right => false,
            TimelineAlign::Alternate => i.is_multiple_of(2),
        };
        left != self.rtl
    }

    /// Theme sizes of the timeline, as of the last layout.
    fn theme(&self) -> TimelineMetrics {
        self.metrics.components().timeline
    }

    fn content_size(&self, i: usize) -> (f32, f32) {
        self.content_of
            .get(i)
            .copied()
            .flatten()
            .and_then(|k| self.child_sizes.get(k).copied())
            .unwrap_or((0.0, 0.0))
    }

    /// Rectangle of each event (header plus content) within `rect`.
    pub fn item_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        match self.orientation {
            TimelineOrientation::Vertical => {
                let mut y = rect.y;
                (0..self.len())
                    .map(|i| {
                        let h = self.theme().header + self.content_size(i).1;
                        let r = LayoutRect::new(rect.x, y, rect.width, h);
                        y += h;
                        r
                    })
                    .collect()
            }
            // In RTL event 0 is the rightmost column, where the layout
            // engine also puts its content.
            TimelineOrientation::Horizontal => mirrored(
                (0..self.len())
                    .map(|i| {
                        let h = self.theme().header + self.content_size(i).1;
                        LayoutRect::new(
                            rect.x + i as f32 * self.theme().column,
                            rect.y,
                            self.theme().column,
                            h,
                        )
                    })
                    .collect(),
                rect,
                self.rtl,
            ),
        }
    }

    /// Vertical axis (x) or, in the horizontal layout, the connector line (y), and the center
    /// of each marker.
    fn markers(&self, rect: LayoutRect) -> (f32, Vec<(f32, f32)>) {
        let items = self.item_rects(rect);
        match self.orientation {
            TimelineOrientation::Vertical => {
                // The spine is on the side opposite the text.
                let spine = match (self.align, self.rtl) {
                    (TimelineAlign::Left, false) | (TimelineAlign::Right, true) => {
                        rect.x + rect.width - self.theme().edge
                    }
                    (TimelineAlign::Right, false) | (TimelineAlign::Left, true) => {
                        rect.x + self.theme().edge
                    }
                    (TimelineAlign::Alternate, _) => rect.x + rect.width / 2.0,
                };
                let centers = items
                    .iter()
                    .map(|r| (spine, r.y + self.theme().marker_center))
                    .collect();
                (spine, centers)
            }
            TimelineOrientation::Horizontal => {
                let line = rect.y + self.theme().marker_center;
                let centers = items
                    .iter()
                    .map(|r| (r.x + self.theme().column / 2.0, line))
                    .collect();
                (line, centers)
            }
        }
    }

    fn texts(
        &self,
        i: usize,
        item: LayoutRect,
        spine: f32,
    ) -> Vec<(String, f32, f32, TypeRole, bool)> {
        // (text, x, baseline, role, secondary variant)
        let Some(h) = self.headers.get(i) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        match self.orientation {
            TimelineOrientation::Vertical => {
                let lines: Vec<(String, f32, TypeRole, bool)> = [
                    Some((h.title.clone(), 16.0, TypeRole::LabelLarge, false)),
                    h.subtitle
                        .clone()
                        .map(|s| (s, 32.0, TypeRole::BodySmall, true)),
                    h.time_text
                        .clone()
                        .map(|t| (t, 48.0, TypeRole::LabelMedium, true)),
                ]
                .into_iter()
                .flatten()
                .collect();
                let left = self.is_left(i);
                for (text, dy, role, sec) in lines {
                    let style = self.metrics.type_style(role);
                    let w = TextLayout::shape_styled(&text, &style).width;
                    let x = if left {
                        spine - self.theme().text_gap - w
                    } else {
                        spine + self.theme().text_gap
                    };
                    out.push((text, x, item.y + dy, role, sec));
                }
            }
            TimelineOrientation::Horizontal => {
                let lines: Vec<(String, f32, TypeRole, bool)> = [
                    Some((h.title.clone(), 36.0, TypeRole::LabelLarge, false)),
                    h.subtitle
                        .clone()
                        .map(|s| (s, 50.0, TypeRole::BodySmall, true)),
                    h.time_text
                        .clone()
                        .map(|t| (t, 64.0, TypeRole::LabelMedium, true)),
                ]
                .into_iter()
                .flatten()
                .collect();
                let cx = item.x + self.theme().column / 2.0;
                for (text, dy, role, sec) in lines {
                    let style = self.metrics.type_style(role);
                    let w = TextLayout::shape_styled(&text, &style).width;
                    out.push((text, cx - w / 2.0, item.y + dy, role, sec));
                }
            }
        }
        out
    }

    /// Label of an event for the accessibility tree.
    fn a11y_label(&self, i: usize) -> String {
        let Some(h) = self.headers.get(i) else {
            return String::new();
        };
        match &h.time_text {
            Some(t) => format!("{}, {}", h.title, t),
            None => h.title.clone(),
        }
    }
}

impl Widget for Md3Timeline {
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_container!(retained, children);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        let t = self.metrics.components().timeline;
        self.rtl = ctx.is_rtl();
        // The default label follows the locale; the user's label wins. Rewritten only if changed.
        self.strings = ctx.strings();
        let want = self
            .name_user
            .as_deref()
            .unwrap_or(self.strings.timeline_label);
        if self.name != want {
            self.name = want.to_owned();
        }
        let horizontal = self.orientation == TimelineOrientation::Horizontal;
        let mut outer = if horizontal {
            FlexDivStyle::row()
        } else {
            FlexDivStyle::col()
        };
        outer.flex_shrink = 0.0;
        // Trailing spacer: headers after the last event with content.
        let trailing = match self.content_of.iter().rposition(Option::is_some) {
            Some(p) => self.headers.len() - 1 - p,
            None => self.headers.len(),
        } as f32;
        if horizontal {
            // The row runs from the right in RTL: the trailing room is on the left.
            let trailing = CssValue::Dp(trailing * t.column);
            if self.rtl {
                outer.padding_left = trailing;
            } else {
                outer.padding_right = trailing;
            }
            outer.min_height = CssValue::Dp(t.header);
        } else {
            // The vertical timeline fills its container (its sides split it).
            outer.width = CssValue::Percent(100.0);
            outer.padding_bottom = CssValue::Dp(trailing * t.header);
        }
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &outer, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        // The tree walker pairs `children()[k]` with the k-th layout child, so
        // the slots are the node's only children; headers are margins.
        let mut last: Option<usize> = None;
        let mut kids = Vec::with_capacity(self.children.len());
        for i in 0..self.headers.len() {
            let Some(k) = self.content_of.get(i).copied().flatten() else {
                continue;
            };
            let skipped = match last {
                Some(p) => i - p,
                None => i + 1,
            };
            let left = self.is_left(i);
            let spec = if horizontal {
                // The columns of the skipped events come before the slot:
                // on its left in LTR, on its right in RTL.
                let skip = CssValue::Dp((skipped - 1) as f32 * t.column);
                let (right, left) = if self.rtl {
                    (skip, CssValue::Dp(0.0))
                } else {
                    (CssValue::Dp(0.0), skip)
                };
                SlotSpec {
                    margin: [CssValue::Dp(t.header), right, left],
                    width: Some(t.column),
                    gap_left: false,
                    gap: 0.0,
                }
            } else {
                // The content follows its header's side of the spine: the
                // margin reserves the spine side (the edge for Left/Right,
                // half the width for Alternate) and the slot keeps the text
                // gap next to the spine.
                let spine_side = match self.align {
                    TimelineAlign::Alternate => CssValue::Percent(50.0),
                    _ => CssValue::Dp(t.edge),
                };
                let (right, left_m) = if left {
                    (spine_side, CssValue::Dp(0.0))
                } else {
                    (CssValue::Dp(0.0), spine_side)
                };
                SlotSpec {
                    margin: [CssValue::Dp(skipped as f32 * t.header), right, left_m],
                    width: None,
                    gap_left: !left,
                    gap: t.text_gap,
                }
            };
            let Some(child) = self.children.get_mut(k) else {
                continue;
            };
            if let Some(slot) = child.as_any_mut().downcast_mut::<TimelineSlot>() {
                slot.spec = spec;
            }
            kids.push(child.laid_out(engine, ctx));
            last = Some(i);
        }
        let node = engine
            .create_flex_node(&outer, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &kids);
        self.retained.record(engine, start, node, ctx, &outer, key)
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        iron_engine_core::core::prop::Bind::wake(self.name_bind.as_ref(), &wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(name) = self
            .name_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take)
        {
            self.name = name.clone();
            self.name_user = Some(name);
        }
        // Passes the tick on to the content slots; reports work only if a child
        // reports it (zero idle work).
        let mut active = false;
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        active
    }

    fn update_layout_boxes(&mut self, box_map: &LayoutBoxes) {
        for (k, child) in self.children.iter_mut().enumerate() {
            if let Some(r) = box_map.get(&child.id()) {
                if let Some(size) = self.child_sizes.get_mut(k) {
                    *size = (r.width, r.height);
                }
            }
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
        if self.is_empty() {
            return;
        }
        let s = theme.scheme();
        let clip_arr = clip.to_array();
        let push = |instances: &mut Vec<GpuPrimitiveInstance>,
                    r: LayoutRect,
                    color: [f32; 4],
                    radius: f32| {
            instances.push(GpuPrimitiveInstance {
                bounds: r.to_array(),
                clip_bounds: clip_arr,
                corner_radii: [radius; 4],
                bg_color: color,
                state_color: [0.0; 4],
                border_color: [0.0; 4],
                ripple_data: [0.0; 4],
                shadow_data: [0.0; 4],
                shadow_key: [0.0; 4],
                notch_data: [0.0; 4],
            });
        };
        let (_, centers) = self.markers(rect);
        let line = s.outline_variant.to_linear_f32_rgba();
        for pair in centers.windows(2) {
            let &[a, b] = pair else {
                continue;
            };
            let seg = match self.orientation {
                TimelineOrientation::Vertical => LayoutRect::new(
                    a.0 - self.theme().connector / 2.0,
                    a.1,
                    self.theme().connector,
                    b.1 - a.1,
                ),
                // In RTL the next marker is to the left.
                TimelineOrientation::Horizontal => LayoutRect::new(
                    a.0.min(b.0),
                    a.1 - self.theme().connector / 2.0,
                    (b.0 - a.0).abs(),
                    self.theme().connector,
                ),
            };
            push(instances, seg, line, 0.0);
        }
        let primary = s.primary.to_linear_f32_rgba();
        for (cx, cy) in centers {
            let r = LayoutRect::new(
                cx - self.theme().marker / 2.0,
                cy - self.theme().marker / 2.0,
                self.theme().marker,
                self.theme().marker,
            );
            push(instances, r, primary, self.theme().marker / 2.0);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if self.is_empty() {
            return;
        }
        let s = theme.scheme();
        let clip_arr = clip.to_array();
        let items = self.item_rects(rect);
        // Vertical: the marker center is on the axis; horizontal: the axis is
        // the line of the markers. In both, `cx` is the position used by the text.
        let (_, centers) = self.markers(rect);
        for (i, item) in items.iter().enumerate() {
            let Some(&(cx, cy)) = centers.get(i) else {
                continue;
            };
            let Some(header) = self.headers.get(i) else {
                continue;
            };
            if let Some(path) = header.icon {
                out.push(TextDrawCommand::icon(
                    path,
                    cx - ICON_DP as f32 / 2.0,
                    cy - ICON_DP as f32 / 2.0,
                    ICON_DP,
                    s.on_primary.to_linear_f32_rgba(),
                    clip_arr,
                ));
            }
            for (text, x, baseline, role, secondary) in self.texts(i, *item, cx) {
                let style = self.metrics.type_style(role);
                let color = if secondary {
                    s.on_surface_variant
                } else {
                    s.on_surface
                };
                out.push(TextDrawCommand::styled(
                    text,
                    x,
                    baseline,
                    &style,
                    color.to_linear_f32_rgba(),
                    clip_arr,
                ));
            }
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::List, rect)
                .with_label(self.name.clone()),
        )
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let n = self.len();
        self.item_rects(rect)
            .into_iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let id = self.event_ids.get(i).copied()?;
                Some(
                    AccessibleNode::new(id, AccessibilityRole::ListItem, r)
                        .with_position(i + 1, n)
                        .with_label(self.a11y_label(i)),
                )
            })
            .collect()
    }
}
