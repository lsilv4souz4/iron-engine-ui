//! Constructors and configuration (`with_*`) of the `Md3TreeView`.

use super::*;

impl Md3TreeView {
    /// Creates the tree view from the node provider.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(provider: impl TreeProvider + 'static) -> Self {
        Self::from_box(Box::new(provider))
    }

    with_id_builder!();

    /// Same as `new`, but takes the provider already boxed.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn from_box(provider: Box<dyn TreeProvider>) -> Self {
        let metrics = UiMetrics::default();
        let shared = Rc::new(RefCell::new(TreeShared::new(provider, metrics)));
        let row_height = shared.borrow().row_height();
        let mut tree = Self {
            id: WidgetId::next(),
            style: FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Dp(400.0)),
            list: Vec::new(),
            shared,
            label: None,
            strings: UiStrings::of(Locale::default()),
            row_height,
            bounds: LayoutRect::default(),
            boxes_missing: false,
            type_ahead: TypeAhead::default(),
            expanded_bind: None,
            on_expand: None,
            on_select: None,
            on_activate: None,
            on_check: None,
            reduced: false,
            wake: None,
            retained: RetainedContainer::new(),
            item_style: iron_controls::widget_kit::style::StyleOverride::NONE,
            drop: None,
            drag: None,
            suppress_click: false,
        };
        tree.shared.borrow_mut().refresh();
        tree.rebuild_list(0.0);
        tree
    }

    /// Tree label: the one given by `with_label` or the locale's.
    pub(super) fn label_text(&self) -> String {
        self.label
            .as_ref()
            .and_then(Prop::get_untracked)
            .unwrap_or_else(|| self.strings.tree_default_label.to_string())
    }

    /// Builds the list again, keeping the scroll `offset` (exact).
    pub(super) fn rebuild_list(&mut self, offset: f64) {
        let mut list = VirtualList::new(
            TreeRows {
                shared: self.shared.clone(),
            },
            ItemExtent::Fixed(self.row_height),
        )
        .with_label(
            self.label
                .clone()
                .unwrap_or_else(|| Prop::from(self.strings.tree_default_label)),
        )
        .with_roles(AccessibilityRole::Tree, AccessibilityRole::TreeItem)
        .with_focusable(false);
        list.style.height = CssValue::Percent(100.0);
        list.scroll_to_precise(offset);
        self.list = vec![Box::new(list)];
    }

    pub(super) fn list(&self) -> Option<&VirtualList> {
        self.list.first()?.as_any().downcast_ref()
    }

    pub(super) fn list_mut(&mut self) -> Option<&mut VirtualList> {
        self.list.first_mut()?.as_any_mut().downcast_mut()
    }

    // ---------------------------------------------------------- builders

    /// Sets the accessible label of the tree (builder): a fixed text or a
    /// signal the tree follows.
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        self.label = Some(label.into());
        let offset = self.scroll_offset();
        self.rebuild_list(offset);
        self
    }

    /// Viewport height (dp). Default 400.
    pub fn with_height(mut self, height: f32) -> Self {
        self.style.height = CssValue::Dp(height);
        self
    }

    /// Sets the selection mode (builder).
    pub fn with_selection(self, selection: TreeSelection) -> Self {
        self.shared.borrow_mut().selection = selection;
        self
    }

    /// Tri-state checkbox on each row (Space and click toggle it).
    pub fn with_checkboxes(self, checkboxes: bool) -> Self {
        self.shared.borrow_mut().checkboxes = checkboxes;
        self
    }

    /// Vertical level guides.
    pub fn with_guide_lines(self, guides: bool) -> Self {
        self.shared.borrow_mut().guides = guides;
        self
    }

    /// Expanded nodes: a list or a signal (a writable signal receives the
    /// user's expansions).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_expanded(mut self, expanded: impl Into<Prop<Vec<NodeId>>>) -> Self {
        let (value, bind) = expanded.into().into_parts();
        self.expanded_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::LAYOUT));
        if let Some(wake) = &self.wake {
            Bind::wake(self.expanded_bind.as_ref(), wake);
        }
        self.apply_expanded(&value);
        self
    }

    /// `(node, open)` on each expand or collapse by the user.
    pub fn with_on_expand(mut self, callback: impl Fn(NodeId, bool) + 'static) -> Self {
        self.on_expand = Some(Rc::new(callback));
        self
    }

    /// `(node, selected)` on each selection change by the user.
    pub fn with_on_select(mut self, callback: impl Fn(NodeId, bool) + 'static) -> Self {
        self.on_select = Some(Rc::new(callback));
        self
    }

    /// Alias of [`with_on_select`](Self::with_on_select) (naming convention).
    pub fn with_on_change(self, callback: impl Fn(NodeId, bool) + 'static) -> Self {
        self.with_on_select(callback)
    }

    /// Enter, click or accessibility action on a node.
    pub fn with_on_activate(mut self, callback: impl Fn(NodeId) + 'static) -> Self {
        self.on_activate = Some(Rc::new(callback));
        self
    }

    /// Lets the user drag a row onto another (before, inside or
    /// after it, by where it is dropped) or move the focused node with
    /// Ctrl+arrows. The provider's [`TreeProvider::move_node`] is asked
    /// first; when it accepts, the rows reload. `callback` runs after
    /// every drop, accepted or not, so an owner with its own model can
    /// apply it and call [`Md3TreeView::refresh`].
    pub fn with_drag_drop(mut self, callback: impl Fn(TreeDrop) + 'static) -> Self {
        self.drop = Some(Rc::new(callback));
        self
    }

    /// `(node, new state)` when the user toggles a checkbox.
    pub fn with_on_check(mut self, callback: impl Fn(NodeId, CheckState) + 'static) -> Self {
        self.on_check = Some(Rc::new(callback));
        self
    }
}
