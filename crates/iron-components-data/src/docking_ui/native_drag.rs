//! Client-area native panel dragging. Coordinates cross native windows in physical
//! screen pixels; candidate geometry remains in the destination's logical space.
use super::{DockPanelDrag, DropCandidate};
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, TextDrawCommand};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::docking::{DockZone, NodeIndex, PanelId};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::fill;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::{
    core::widget::{Widget, WidgetId},
    layout::LayoutEngine,
};

#[derive(Debug, Clone)]
/// Docking target of a drag coming from a native window.
pub struct NativeDockTarget {
    /// Target workspace.
    pub workspace: WidgetId,
    /// Computed docking candidate.
    pub candidate: DropCandidate,
}
/// Opacity of the drop-zone tint (the fill of the slot at alpha 50/255).
const PREVIEW_FADE: f32 = 50.0 / 255.0;
/// Draws the docking preview over the screen.
pub fn paint_native_drop_preview(
    rect: LayoutRect,
    viewport: LayoutRect,
    theme: &ThemeManager,
    out: &mut Vec<GpuPrimitiveInstance>,
) {
    if rect.is_empty() || rect.intersect(viewport).is_empty() {
        return;
    }
    let look = iron_controls::widget_kit::style::resolve(
        theme,
        md3_design::app_style::StyleSlot::DragPreview,
        &iron_controls::widget_kit::style::StyleOverride::NONE,
        rect.height,
    );
    let mut preview = iron_controls::widget_kit::style::paint_surface(
        theme,
        &look,
        rect,
        rect.intersect(viewport),
        PREVIEW_FADE,
    );
    // Only the tint is faded: the outline of the drop zone stays opaque.
    if let Some((border, _)) = look.border {
        preview.border_color = border.to_linear_f32_rgba();
    }
    out.push(preview);
}
/// Reject a workspace hidden by a sibling/overlay or clipped by an ancestor.
pub fn visible_native_dock_target(
    root: &dyn Widget,
    point: LogicalPoint,
    panel: &PanelId,
    origin: WidgetId,
    hits: &[iron_engine_core::core::interaction::WidgetHitBox],
) -> Option<NativeDockTarget> {
    if super::host::native_docking_blocked(root) {
        return None;
    }
    let mut target = super::host::native_dock_target(root, point, panel, origin)?;
    fn owns(w: &dyn Widget, owner: WidgetId, id: WidgetId) -> bool {
        iron_engine_core::core::widget::find_widget(w, owner)
            .is_some_and(|owner| iron_engine_core::core::widget::find_widget(owner, id).is_some())
    }
    let hit = iron_engine_core::core::interaction::InteractionManager::hit_test(hits, point)?;
    target.candidate.preview_rect = target.candidate.preview_rect.intersect(hit.clip);
    (owns(root, target.workspace, hit.id) && !target.candidate.preview_rect.is_empty())
        .then_some(target)
}

/// Physical client origin, not the outer window/decorations origin.
#[derive(Debug, Clone, Copy)]
pub struct NativeClientGeometry {
    /// Window origin in screen coordinates.
    pub origin: [f64; 2],
    /// Window size in pixels.
    pub size: [u32; 2],
    /// Window scale factor (DPI).
    pub scale: f64,
}
impl NativeClientGeometry {
    /// Converts a screen position to logical coordinates.
    pub fn screen_to_logical(self, screen: [f64; 2]) -> Option<LogicalPoint> {
        if !self.scale.is_finite()
            || self.scale <= 0.0
            || !self
                .origin
                .iter()
                .chain(screen.iter())
                .all(|v| v.is_finite())
        {
            return None;
        }
        let x = screen[0] - self.origin[0];
        let y = screen[1] - self.origin[1];
        if x < 0.0 || y < 0.0 || x >= self.size[0] as f64 || y >= self.size[1] as f64 {
            return None;
        }
        let point = LogicalPoint::new((x / self.scale) as f32, (y / self.scale) as f32);
        (point.x.is_finite() && point.y.is_finite()).then_some(point)
    }
    /// Converts a logical position to screen coordinates.
    pub fn logical_to_screen(self, pos: LogicalPoint) -> Option<[f64; 2]> {
        if !self.scale.is_finite()
            || self.scale <= 0.0
            || !pos.x.is_finite()
            || !pos.y.is_finite()
            || !self.origin.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let point = [
            self.origin[0] + pos.x as f64 * self.scale,
            self.origin[1] + pos.y as f64 * self.scale,
        ];
        point.iter().all(|v| v.is_finite()).then_some(point)
    }
}

/// Small deterministic gesture state; it never owns or removes the live panel.
#[derive(Debug, Clone)]
pub struct NativeDockGesture {
    start: [f64; 2],
    scale: f64,
    dragging: bool,
}
impl NativeDockGesture {
    /// Starts a native drag at screen position `start`, with the given scale.
    pub fn new(start: [f64; 2], scale: f64) -> Option<Self> {
        (scale.is_finite() && scale > 0.0 && start.iter().all(|v| v.is_finite())).then_some(Self {
            start,
            scale,
            dragging: false,
        })
    }
    /// A physical threshold derived from the source's DPI prevents accidental docking.
    pub fn update(&mut self, point: [f64; 2]) -> bool {
        if !point.iter().all(|v| v.is_finite()) {
            return false;
        }
        if (point[0] - self.start[0]).hypot(point[1] - self.start[1]) >= 6.0 * self.scale {
            self.dragging = true;
        }
        self.dragging
    }
    /// Indicates whether the native drag is in progress.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }
}

/// Calculate the same zones used by in-window docking, with a center target for
/// a genuinely empty workspace. Group order must follow visual traversal order.
pub fn native_drop_candidate(
    panel: &PanelId,
    point: LogicalPoint,
    bounds: LayoutRect,
    groups: &[(NodeIndex, LayoutRect)],
) -> Option<DropCandidate> {
    if bounds.is_empty()
        || !bounds.to_array().iter().all(|v| v.is_finite())
        || !point.x.is_finite()
        || !point.y.is_finite()
    {
        return None;
    }
    // The model creates the first group over the entire empty workspace,
    // regardless of the edge under the pointer. Preview that actual operation.
    if groups.is_empty() {
        return bounds
            .contains_point(point.x, point.y)
            .then_some(DropCandidate {
                zone: DockZone::CenterTab,
                target_group: None,
                preview_rect: bounds,
            });
    }
    DockPanelDrag::new(panel.clone(), "", WidgetId(0), point)
        .calculate_candidate(point, bounds, groups)
}

/// Public detached-panel chrome. Hosts can extract the original widget before
/// transfer, so repeated detach/dock does not accumulate wrapper widgets.
#[derive(Debug)]
pub struct NativePanelFrame {
    inner: FlexContainer,
    handle: WidgetId,
}
impl NativePanelFrame {
    /// Creates the handle of a native panel with the title and the content widget.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(title: impl Into<String>, widget: Box<dyn Widget>) -> Self {
        let handle = NativeDockingHandle::new(title);
        let id = handle.id();
        let style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0));
        Self {
            inner: FlexContainer::new(style)
                .with_child(handle)
                .with_child_box(widget),
            handle: id,
        }
    }
    /// Identifier of the handle's widget.
    pub fn handle_id(&self) -> WidgetId {
        self.handle
    }
}
impl Widget for NativePanelFrame {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        let node = self.inner.laid_out(e, c);
        {
            let children = e.node_children(node);
            if let Some(child) = children.get(1) {
                if let Some(mut style) = e.node_style(*child) {
                    style.flex_grow = 1.0;
                    style.flex_shrink = 1.0;
                    style.size.height = iron_engine_core::layout::Length::Auto;
                    let _ = e.set_style(*child, style);
                }
            }
        }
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
}
impl super::DockingHost for NativePanelFrame {
    fn take_native_panel_content(&mut self) -> Option<Box<dyn Widget>> {
        self.inner
            .children_mut()
            .get_mut(1)
            .map(|widget| std::mem::replace(widget, Box::new(FlexContainer::col())))
    }
    fn replace_native_panel_content(
        &mut self,
        widget: Box<dyn Widget>,
    ) -> Result<(), Box<dyn Widget>> {
        if let Some(slot) = self.inner.children_mut().get_mut(1) {
            *slot = widget;
            Ok(())
        } else {
            Err(widget)
        }
    }
}

#[derive(Debug)]
/// Handle of a dockable panel in a native window.
pub struct NativeDockingHandle {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    id: WidgetId,
    title: String,
    /// The handle's texts, in the locale of the last layout context.
    strings: &'static iron_engine_core::locale::UiStrings,
}
impl NativeDockingHandle {
    /// Creates the handle with the given title.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            title: title.into(),
            strings: iron_engine_core::locale::UiStrings::of(
                iron_engine_core::locale::Locale::default(),
            ),
        }
    }
}
impl Widget for NativeDockingHandle {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        self.metrics = c.ui_metrics;
        self.strings = c.strings();
        let metrics = self.metrics;
        let handle = metrics.type_style(TypeRole::LabelLarge);
        let mut style = FlexDivStyle::row();
        style.flex_shrink = 0.0;
        // The text's wrapping depends on the template, so the locale goes in the key.
        let key =
            iron_engine_core::layout::layout_key(&(self.strings.drag_handle_template, &self.title));
        let title =
            iron_engine_core::locale::fill(self.strings.drag_handle_template, &[&self.title]);
        e.create_keyed_height_node(&style, c, key, || {
            move |width| {
                (iron_engine_core::text::layout::wrap_lines_weighted(
                    &title,
                    handle.size,
                    handle.weight,
                    (width - 24.0).max(1.0),
                )
                .len() as f32
                    * handle.line_height
                    + 2.0 * metrics.padding(10.0))
                .max(metrics.row_height(metrics.components().control.button_height, 20.0, 10.0))
            }
        })
        .unwrap_or_else(|_| e.fallback_leaf_node())
    }
    fn render(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        out.push(GpuPrimitiveInstance {
            bounds: r.to_array(),
            clip_bounds: r.intersect(c).to_array(),
            bg_color: t
                .slot(md3_design::app_style::StyleSlot::DragGhost, r.height)
                .fill
                .to_linear_f32_rgba(),
            ..Default::default()
        });
    }
    fn render_text(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let handle = self.metrics.type_style(TypeRole::LabelLarge);
        let lines = iron_engine_core::text::layout::wrap_lines_weighted(
            &fill(self.strings.drag_handle_template, &[&self.title]),
            handle.size,
            handle.weight,
            (r.width - 24.0).max(1.0),
        );
        let lh = handle.line_height;
        let top = r.y + (r.height - lines.len() as f32 * lh) * 0.5;
        for (i, line) in lines.iter().enumerate() {
            out.push(TextDrawCommand::styled(
                line,
                r.x + 12.0,
                top + (i as f32 + 0.5) * lh + baseline_offset(handle.size),
                &handle,
                t.scheme().on_surface.to_linear_f32_rgba(),
                r.intersect(c).to_array(),
            ));
        }
    }

    fn accessibility_node(
        &self,
        r: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::*;
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, r).with_label(fill(
                self.strings.drag_handle_label_template,
                &[&self.title],
            )),
        )
    }
}
