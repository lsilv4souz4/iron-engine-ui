//! Accordion navigation menu ([`Md3PanelMenu`]).

use super::*;

// ----------------------------------------------------------------- PanelMenu

type ActionSlot = Rc<RefCell<Option<Rc<ActionCallback>>>>;

/// Accordion navigation menu (see the module). Same id, layout and
/// semantics as the inner [`Md3Accordion`].
pub struct Md3PanelMenu {
    inner: Md3Accordion,
    slot: ActionSlot,
    menu_ids: Vec<WidgetId>,
    strings: &'static UiStrings,
}

impl std::fmt::Debug for Md3PanelMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3PanelMenu")
            .field("inner", &self.inner)
            .finish_non_exhaustive()
    }
}

impl Md3PanelMenu {
    /// Creates the panel menu from the given sections.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(sections: Vec<PanelMenuSection>) -> Self {
        let slot: ActionSlot = Rc::new(RefCell::new(None));
        let mut menu_ids = Vec::new();
        let items = sections
            .into_iter()
            .map(|section| {
                let sink = slot.clone();
                let menu = Md3TieredMenu::new(section.items).with_on_action(move |id| {
                    let cb = sink.borrow().clone();
                    if let Some(cb) = cb {
                        cb(id);
                    }
                });
                menu_ids.push(menu.id());
                let mut item =
                    AccordionItem::new(section.label, menu).with_expanded(section.expanded);
                if let Some(icon) = section.icon {
                    item = item.with_leading_icon(icon);
                }
                item
            })
            .collect();
        Self {
            inner: Md3Accordion::new(items),
            slot,
            menu_ids,
            strings: UiStrings::of(Locale::default()),
        }
    }

    /// Called with the id of the item activated in any section.
    pub fn with_on_action(self, callback: impl Fn(&str) + 'static) -> Self {
        *self.slot.borrow_mut() = Some(Rc::new(callback));
        self
    }

    /// One section open at a time.
    pub fn with_exclusive(mut self, exclusive: bool) -> Self {
        self.inner = self.inner.with_exclusive(exclusive);
        self
    }

    /// Accordion that controls the expansion of the sections.
    pub fn accordion(&self) -> &Md3Accordion {
        &self.inner
    }

    /// Mutable accordion that controls the expansion of the sections.
    pub fn accordion_mut(&mut self) -> &mut Md3Accordion {
        &mut self.inner
    }

    /// Ids of the lists (`Md3TieredMenu`) of each section.
    pub fn menu_ids(&self) -> &[WidgetId] {
        &self.menu_ids
    }
}

impl Widget for Md3PanelMenu {
    iron_engine_core::delegate_widget! {
        inner;
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }

        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }

        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            self.strings = ctx.strings();
            self.inner.laid_out(engine, ctx)
        }

        fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
            self.inner
                .accessibility_node(rect)
                .map(|n| n.with_label(self.strings.navigation_menu))
        }
    }
}
