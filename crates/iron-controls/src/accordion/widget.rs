//! Structure of `Md3Accordion` and the widget implementation.

use super::*;

pub(super) type ToggleCallback = Rc<dyn Fn(usize, bool)>;

/// APG accordion of Material 3 list-item headers. Several sections may be
/// open at once (P-37); [`with_exclusive(true)`](Self::with_exclusive) keeps
/// at most one open.
///
/// ```
/// use iron_controls::accordion::{AccordionItem, Md3Accordion};
/// use iron_controls::text::Md3Text;
///
/// let faq = Md3Accordion::new(vec![
///     AccordionItem::new("Shipping", Md3Text::new("Within 5 business days.")),
///     AccordionItem::new("Returns", Md3Text::new("Within 30 days."))
///         .with_supporting_text("Return policy"),
/// ])
/// .with_exclusive(true)
/// .with_expanded(vec![true, false]);
/// assert_eq!(faq.expanded(), vec![true, false]);
/// ```
pub struct Md3Accordion {
    pub(super) id: WidgetId,
    pub(super) exclusive: bool,
    pub(super) children: Vec<Box<dyn Widget>>,
    pub(super) child_nodes: Vec<NodeId>,
    pub(super) header_ids: Vec<WidgetId>,
    pub(super) body_ids: Vec<WidgetId>,
    pub(super) expanded_bind: Option<Bind<Vec<bool>>>,
    pub(super) on_toggle: Option<ToggleCallback>,
    pub(super) retained: RetainedContainer,
}

impl std::fmt::Debug for Md3Accordion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Accordion")
            .field("id", &self.id)
            .field("exclusive", &self.exclusive)
            .field("expanded", &self.expanded())
            .finish_non_exhaustive()
    }
}

impl Widget for Md3Accordion {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if let Some(states) = self.expanded_bind.as_ref().and_then(Bind::take) {
            self.apply_states(&states);
        }
        let mut style = FlexDivStyle::col();
        style.flex_shrink = 0.0;
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_nodes.clear();
        for child in &mut self.children {
            let node = child.laid_out(engine, ctx);
            self.child_nodes.push(node);
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_nodes);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        let mut actions = Vec::new();
        for i in 0..self.len() {
            if let Some(action) = self.section_mut(i).and_then(ExpansionSection::take_pending) {
                actions.push((i, action));
            }
        }
        for (i, action) in actions {
            match action {
                HeaderAction::Toggle => self.toggle(i),
                HeaderAction::Key(key) => self.move_focus(i, key),
            }
        }
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.expanded_bind.as_ref(), &wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        if let Some(states) = self.expanded_bind.as_ref().and_then(Bind::take) {
            self.apply_states(&states);
            active = true;
        }
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        active
    }
}
