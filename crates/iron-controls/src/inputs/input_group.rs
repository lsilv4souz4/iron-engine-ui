use iron_engine_core::layout::engine::LayoutBoxes;
use iron_engine_core::layout::NodeId;

use iron_engine_core::core::dirty::{Dirty, DirtyFlags, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::text::layout::TextLayout;

use super::*;

/// Fixed text beside the field inside an [`Md3InputGroup`]
/// ("https://", ".com.br"). `BodyLarge`, aligned with the input line.
#[derive(Debug, Clone)]
struct InputAddonText {
    id: WidgetId,
    text: String,
    metrics: iron_engine_core::core::metrics::UiMetrics,
    retained: iron_engine_core::core::dirty::Retained,
}

impl InputAddonText {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(text: impl Into<String>) -> Self {
        Self {
            id: WidgetId::next(),
            text: text.into(),
            metrics: Default::default(),
            retained: iron_engine_core::core::dirty::Retained::new(),
        }
    }
    fn style(&self) -> TypeStyle {
        self.metrics.type_style(TypeRole::BodyLarge)
    }
}

impl Widget for InputAddonText {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        let width = TextLayout::shape(&self.text, self.style().size).width + 24.0;
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(width.ceil()))
            .with_height(CssValue::Dp(field_body_height(self.metrics, true)));
        style.flex_shrink = 0.0;
        let key = iron_engine_core::layout::layout_key(&self.text);
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        let style = self.style();
        let block_top = rect.y + (rect.height - self.metrics.text_height(40.0)) * 0.5;
        let center = block_top + self.metrics.text_height(28.0);
        text_commands.push(iron_engine_core::core::widget::TextDrawCommand::styled(
            self.text.clone(),
            rect.x + 12.0,
            center + style.size as f32 * 0.4,
            &style,
            theme.scheme().on_surface_variant.to_linear_f32_rgba(),
            clip.intersect(rect).to_array(),
        ));
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        Some(
            iron_engine_core::core::accessibility::AccessibleNode::new(
                self.id,
                iron_engine_core::core::accessibility::AccessibilityRole::StaticText,
                rect,
            )
            .with_label(self.text.clone()),
        )
    }
}

/// Input group: an [`Md3TextField`] with addons before and
/// after (fixed text, buttons, any widget) inside a shared outer shape
/// — the Outlined outline or the Filled container and indicator,
/// depending on the field variant —, with 1 dp dividers between the
/// parts. The field's supporting text, error and counter sit under the group.
///
/// The field label stays inside the body (as in Filled). The buttons
/// remain focusable in Tab order; use the container-less variants
/// (`ButtonVariant::Text`, `IconButtonVariant::Standard`) to match the
/// shared shape.
///
/// ```
/// use iron_controls::actions::{ButtonVariant, Md3Button};
/// use iron_controls::inputs::{Md3InputGroup, Md3TextField};
/// let site = Md3InputGroup::new(Md3TextField::new("Site"))
///     .with_leading_text("https://")
///     .with_trailing(Md3Button::new("Ir", ButtonVariant::Text));
/// assert_eq!(site.field().map(|f| f.label()), Some("Site"));
/// ```
pub struct Md3InputGroup {
    id: WidgetId,
    /// Addons and the field in a wrapping row, then the support row (the
    /// last child, full width, so it wraps under the body).
    children: Vec<Box<dyn Widget>>,
    field_index: usize,
    retained: iron_engine_core::core::dirty::RetainedContainer,
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Child boxes of the last layout (dividers sit on their edges).
    child_rects: Vec<LayoutRect>,
    max_width: iron_engine_core::css::MaxWidth,
    /// Text direction of the last layout. The engine runs the row from
    /// the right in RTL; the dividers follow the boundaries.
    rtl: bool,
}

impl std::fmt::Debug for Md3InputGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3InputGroup")
            .field("id", &self.id)
            .field("children", &self.children.len())
            .field("field_index", &self.field_index)
            .finish_non_exhaustive()
    }
}

/// The [`Md3TextField`] of an [`Md3InputGroup`], retained from
/// the outside (like the chips field's inline input). Every way the field
/// reaches the slot marks it (events, ticks that change its props, the group's
/// mutable access), and the group's own marks too, since the group paints the
/// field's shape and support row.
#[derive(Debug)]
struct GroupField {
    field: Md3TextField,
    retained: Retained,
    /// The group's marks: its shape and support row follow the field.
    group: DirtyFlags,
}

impl GroupField {
    fn mark(&self, kinds: Dirty) {
        self.retained.mark(kinds);
        self.group.mark(kinds);
    }

    /// What the group lays out from the field (its shape, the
    /// disabled state and the text, which the counter reads) and what the
    /// field draws, as hashes.
    fn keys(&self) -> (u64, u64) {
        let (laid, painted) = self.field.retained_keys();
        let shape = iron_engine_core::layout::layout_key(&(
            laid,
            self.field.is_disabled(),
            &self.field.value(),
        ));
        (shape, painted)
    }

    /// Everything when the shape changed; the paint when what is drawn
    /// changed or `moved` (an event taken, a spring or caret in motion).
    fn mark_changes(&self, before: (u64, u64), moved: bool) {
        let (shape, painted) = self.keys();
        if shape != before.0 {
            self.mark(Dirty::ALL);
        } else if moved || painted != before.1 {
            self.mark(Dirty::PAINT);
        }
    }
}

impl Widget for GroupField {
    fn id(&self) -> WidgetId {
        self.field.id
    }
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        self.field.cursor_at(point, rect)
    }

    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }

    /// Idle when the field is (its caret, springs and binds mark it) and no
    /// mark is pending here.
    fn tick_idle(&self) -> bool {
        self.field.tick_idle() && !self.retained.flags().needs_tick()
    }

    fn is_focusable(&self) -> bool {
        self.field.is_focusable()
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        self.field.focus_ring(rect, theme)
    }

    fn ime_caret_area(&self, rect: LayoutRect) -> Option<LayoutRect> {
        self.field.ime_caret_area(rect)
    }

    fn text_input_traits(&self) -> Option<iron_engine_core::core::text_input::TextInputTraits> {
        self.field.text_input_traits()
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // Everything the field's layout reads changes through a marked path;
        // `recall` also compares `ctx`.
        let style = FlexDivStyle::default();
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = self.field.laid_out(engine, ctx);
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.field.render(rect, clip, theme, instances);
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        self.field.render_text(rect, clip, theme, text_commands);
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.field.set_wakeup_notifier(wake);
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.field.set_reduced_motion(reduced);
        self.mark(Dirty::PAINT);
    }

    /// Caret and springs only repaint; a bound source that changes the text or
    /// the disabled state relayouts. An idle tick marks nothing (it
    /// marked the paint on every tick).
    fn tick(&mut self, dt: f32) -> bool {
        let before = self.keys();
        let active = self.field.tick(dt);
        self.mark_changes(before, active);
        active
    }

    /// Marks what the event changed (it marked everything on every
    /// event, a pointer move too).
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let before = self.keys();
        let hovered = self.field.is_hovered();
        let response = self.field.handle_event(event, rect);
        self.mark_changes(before, response != EventResponse::Ignored);
        // A hover that starts a state style: the field ticks and the group
        // repaints the shape.
        if self.field.is_hovered() != hovered && self.field.has_state_style() {
            self.mark(Dirty::PAINT);
        }
        response
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        self.field.accessibility_node(rect)
    }

    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        self.field.virtual_accessibility_nodes(rect)
    }
}

/// Reserves the height of a group's support row; the group paints it.
#[derive(Debug, Clone)]
struct GroupSupportRow {
    id: WidgetId,
    support: Option<String>,
    counter: Option<String>,
    /// Retained; the group marks it when the texts change.
    retained: Retained,
}

impl GroupSupportRow {
    fn set(&mut self, support: Option<String>, counter: Option<String>) {
        if self.support != support || self.counter != counter {
            self.support = support;
            self.counter = counter;
            self.retained.mark(Dirty::LAYOUT);
        }
    }
}

impl Widget for GroupSupportRow {
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        let metrics = ctx.ui_metrics;
        let key = iron_engine_core::layout::layout_key(&(&self.support, &self.counter));
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        style.flex_shrink = 0.0;
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let (support, counter) = (&self.support, &self.counter);
        let node = engine
            .create_keyed_height_node(&style, ctx, key, || {
                let (support, counter) = (support.clone(), counter.clone());
                move |width| {
                    support_row_height(metrics, support.as_deref(), counter.as_deref(), width)
                }
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
}

impl Md3InputGroup {
    /// Wraps a text field in an input group.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(mut field: Md3TextField) -> Self {
        field.set_grouped(true);
        let support = GroupSupportRow {
            id: WidgetId::next(),
            support: None,
            counter: None,
            retained: Retained::new(),
        };
        let retained = iron_engine_core::core::dirty::RetainedContainer::new();
        let field = GroupField {
            field,
            retained: Retained::new(),
            group: retained.handle(),
        };
        Self {
            id: WidgetId::next(),
            children: vec![Box::new(field), Box::new(support)],
            field_index: 0,
            retained,
            metrics: Default::default(),
            child_rects: Vec::new(),
            max_width: iron_engine_core::css::MaxWidth::dp(480.0),
            rtl: false,
        }
    }

    /// Widget before the field (a button, an icon button...).
    pub fn with_leading(mut self, widget: impl Widget + 'static) -> Self {
        self.children.insert(self.field_index, Box::new(widget));
        self.field_index += 1;
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
        self
    }

    /// Widget after the field.
    pub fn with_trailing(mut self, widget: impl Widget + 'static) -> Self {
        let at = self.children.len().saturating_sub(1);
        self.children.insert(at, Box::new(widget));
        self.retained
            .mark(iron_engine_core::core::dirty::Dirty::LAYOUT);
        self
    }

    /// Fixed text before the field ("https://").
    pub fn with_leading_text(self, text: impl Into<String>) -> Self {
        self.with_leading(InputAddonText::new(text))
    }

    /// Fixed text after the field (".com.br").
    pub fn with_trailing_text(self, text: impl Into<String>) -> Self {
        self.with_trailing(InputAddonText::new(text))
    }

    with_max_width_builder!(
        /// The widest the group gets, in dp. The default is 480; `None`
        /// lets it take all the room its container gives.
        field max_width
    );

    /// The field of the group.
    pub fn field(&self) -> Option<&Md3TextField> {
        self.children
            .get(self.field_index)?
            .downcast_ref::<GroupField>()
            .map(|slot| &slot.field)
    }

    /// The field of the group, to read or change its state. Marks the field
    /// and the group: the caller may change anything.
    pub fn field_mut(&mut self) -> Option<&mut Md3TextField> {
        let slot = self
            .children
            .get_mut(self.field_index)?
            .downcast_mut::<GroupField>()?;
        slot.mark(Dirty::ALL);
        Some(&mut slot.field)
    }

    fn style(&self) -> FlexDivStyle {
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_align_items(iron_engine_core::layout::AlignItems::Center);
        style.wrap = iron_engine_core::layout::FlexWrap::Wrap;
        style.align_content = Some(iron_engine_core::layout::AlignContent::FlexStart);
        self.max_width.apply(&mut style);
        style.flex_shrink = 0.0;
        style
    }
}

impl Widget for Md3InputGroup {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::PAINT);
        }
        // The support row follows the field's supporting/error text and counter.
        let support = self
            .field()
            .and_then(Md3TextField::support_text)
            .map(str::to_owned);
        let counter = self
            .field()
            .and_then(|f| f.max_length())
            .map(|max| format!("{max}/{max}"));
        if let Some(row) = self
            .children
            .last_mut()
            .and_then(|c| c.downcast_mut::<GroupSupportRow>())
        {
            row.set(support, counter);
        }
        let style = self.style();
        let key = iron_engine_core::core::dirty::RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let mut nodes = Vec::with_capacity(self.children.len());
        for child in &mut self.children {
            nodes.push(child.laid_out(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn update_layout_boxes(&mut self, box_map: &LayoutBoxes) {
        self.child_rects.clear();
        let parts = self.children.len().saturating_sub(1);
        for child in self.children.get(..parts).unwrap_or_default() {
            self.child_rects
                .push(box_map.get(&child.id()).copied().unwrap_or_default());
        }
        for child in &mut self.children {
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
        let Some(field) = self.field() else {
            return;
        };
        let body = LayoutRect::new(
            rect.x,
            rect.y,
            rect.width,
            field_body_height(self.metrics, true),
        );
        field.paint_shape(body, None, clip, theme, instances);
        // 1 dp dividers between the parts, inset 8 dp from the body edges.
        // The boundary is the start edge of the next part: its left edge,
        // or its right edge in RTL (the row runs from the right).
        let divider = theme.scheme().outline_variant.to_linear_f32_rgba();
        for pair in self.child_rects.windows(2) {
            let [_, next] = pair else {
                continue;
            };
            let x = if self.rtl {
                next.x + next.width
            } else {
                next.x
            };
            if x <= body.x || x >= body.x + body.width {
                continue;
            }
            instances.push(GpuPrimitiveInstance {
                bounds: [x - 0.5, body.y + 8.0, 1.0, (body.height - 16.0).max(0.0)],
                clip_bounds: clip.to_array(),
                bg_color: divider,
                ..Default::default()
            });
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        if let Some(field) = self.field() {
            let top = rect.y + field_body_height(self.metrics, true);
            field.paint_support(rect, top, clip, theme, text_commands);
        }
    }

    fn handle_event(&mut self, _event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        EventResponse::Ignored
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        Some(
            iron_engine_core::core::accessibility::AccessibleNode::new(
                self.id,
                iron_engine_core::core::accessibility::AccessibilityRole::Group,
                rect,
            )
            .with_label(
                self.field()
                    .map(|f| f.label().to_owned())
                    .unwrap_or_default(),
            ),
        )
    }
}
