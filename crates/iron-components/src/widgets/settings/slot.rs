//! A flex container whose visibility (and, for a choice row, the selected
//! option of its `Md3Select`) follows a signal, without rebuilding anything.
//!
//! A hidden slot keeps its children alive (same widgets, same ids, same
//! state) but does not expose them: `children()` is empty, so they are not
//! laid out, painted, hit-tested or read by assistive technology. Showing it
//! again lays the same widgets out.

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::prop::{Bind, HostWake, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use crate::widgets::inputs::Md3Select;

pub(super) struct Slot {
    id: WidgetId,
    style: FlexDivStyle,
    children: Vec<Box<dyn Widget>>,
    visible: bool,
    visible_bind: Option<Bind<bool>>,
    /// Selected index pushed into the `Md3Select` children.
    choice_bind: Option<Bind<usize>>,
    /// Exposed as a `Group` with this name when set.
    group: Option<Prop<String>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slot")
            .field("id", &self.id)
            .field("visible", &self.visible)
            .field("children", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl Slot {
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn new(style: FlexDivStyle) -> Self {
        Self {
            id: WidgetId::next(),
            style,
            children: Vec::new(),
            visible: true,
            visible_bind: None,
            choice_bind: None,
            group: None,
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn col() -> Self {
        Self::new(FlexDivStyle::col())
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn row() -> Self {
        Self::new(
            FlexDivStyle::row()
                .with_align_items(iron_engine_core::layout::AlignItems::Center)
                .with_gap(8.0),
        )
    }

    pub(super) fn with_style(mut self, style: FlexDivStyle) -> Self {
        self.style = style;
        self
    }

    pub(super) fn child(mut self, child: impl Widget + 'static) -> Self {
        self.children.push(Box::new(child));
        self
    }

    /// [`child`](Self::child) for a boxed widget.
    pub(super) fn child_box(mut self, child: Box<dyn Widget>) -> Self {
        self.children.push(child);
        self
    }

    /// Shown while `visible` is true.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn visible_when(mut self, visible: Prop<bool>) -> Self {
        let (visible, bind) = visible.into_parts();
        self.visible = visible;
        self.visible_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::LAYOUT));
        self
    }

    /// Keeps the `Md3Select` children on the index of `selected`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn choice(mut self, selected: Prop<usize>) -> Self {
        let (_, bind) = selected.into_parts();
        self.choice_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::LAYOUT));
        self
    }

    /// Exposes the slot as a group named `label`.
    pub(super) fn group(mut self, label: impl Into<Prop<String>>) -> Self {
        self.group = Some(label.into());
        self
    }

    #[cfg(test)]
    pub(super) fn is_visible(&self) -> bool {
        self.visible
    }

    fn shown(&self) -> &[Box<dyn Widget>] {
        if self.visible {
            &self.children
        } else {
            &[]
        }
    }

    /// Applies pending signal changes.
    fn sync(&mut self) {
        if let Some(visible) = self.visible_bind.as_ref().and_then(Bind::take) {
            if visible != self.visible {
                self.visible = visible;
                self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
            }
        }
        if let Some(index) = self.choice_bind.as_ref().and_then(Bind::take) {
            for child in &mut self.children {
                let current = child
                    .downcast_ref::<Md3Select>()
                    .map(|select| select.selected_index());
                if current.is_some() && current != Some(Some(index)) {
                    if let Some(select) = child.downcast_mut::<Md3Select>() {
                        let _ = select.set_selected_index(Some(index));
                    }
                }
            }
        }
    }

    fn style(&self) -> FlexDivStyle {
        if self.visible {
            self.style.clone()
        } else {
            FlexDivStyle::col()
                .with_width(CssValue::Dp(0.0))
                .with_height(CssValue::Dp(0.0))
        }
    }
}

impl Widget for Slot {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        let pending = self.visible_bind.as_ref().is_some_and(Bind::has_pending)
            || self.choice_bind.as_ref().is_some_and(Bind::has_pending);
        !pending && self.retained.clean(self.shown())
    }
    fn tick_idle(&self) -> bool {
        self.retained.idle(self.shown())
    }
    fn paints_self(&self) -> bool {
        false
    }
    fn is_hit_testable(&self) -> bool {
        false
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.sync();
        let style = self.style();
        let key = RetainedContainer::children_key(self.shown());
        if self.retained.clean(self.shown()) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        if self.visible {
            for child in &mut self.children {
                let node = child.laid_out(engine, ctx);
                self.child_node_ids.push(node);
            }
        }
        let parent = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent, &self.child_node_ids);
        self.retained
            .record(engine, start, parent, ctx, &style, key)
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        self.shown()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        if self.visible {
            &mut self.children
        } else {
            &mut []
        }
    }

    fn visit_children_mut<'a>(&'a mut self, visit: &mut dyn FnMut(&'a mut (dyn Widget + 'static))) {
        for child in &mut self.children {
            visit(child.as_mut());
        }
    }

    fn set_wakeup_notifier(&mut self, wakeup: HostWake) {
        Bind::wake(self.visible_bind.as_ref(), &wakeup);
        Bind::wake(self.choice_bind.as_ref(), &wakeup);
        for child in &mut self.children {
            child.set_wakeup_notifier(wakeup.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        // Visibility changes are applied by `layout` (the bind marked it), so
        // children and layout nodes always match.
        let mut active = false;
        if self.visible {
            for child in &mut self.children {
                active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
            }
        }
        if !active {
            self.retained.flags().settle_tick();
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if !self.visible {
            return None;
        }
        let label = self.group.as_ref()?.try_get().unwrap_or_default();
        Some(AccessibleNode::new(self.id, AccessibilityRole::Group, rect).with_label(label))
    }
}
