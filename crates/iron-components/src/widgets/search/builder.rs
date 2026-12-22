//! Constructors and configuration (`with_*`) of `Md3SearchBar`.

use super::*;

impl Md3SearchBar {
    /// Creates a search bar with the given placeholder text.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(placeholder: impl Into<String>) -> Self {
        let owner = Owner::new();
        let picked = Rc::new(Cell::new(None));
        // Default text of the locale; the layout reconciles the list name.
        let strings = UiStrings::of(Locale::default());
        Self {
            max_width: None,
            motion_seen: Default::default(),
            metrics: UiMetrics::default(),
            id: WidgetId::next(),
            placeholder: placeholder.into(),
            edit: TextEditState::new().with_single_line(true),
            blink: CaretBlink::new(),
            wake: None,
            selecting: false,
            marks: Retained::new(),
            expanded: false,
            variant: SearchViewVariant::Docked,
            leading_icon: Md3IconPaths::SEARCH,
            actions: Vec::new(),
            action_ids: Vec::new(),
            clear_id: WidgetId::next(),
            back_id: WidgetId::next(),
            disabled: false,
            list: Self::build_list(Vec::new(), &picked, strings.suggestions_list),
            suggestions: 0,
            picked,
            in_list: false,
            scroll: 0.0,
            fill_query: true,
            focused: false,
            hovered: None,
            pressed: None,
            anchor: Cell::new(LayoutRect::default()),
            viewport: Cell::new(LayoutRect::default()),
            reveal: InteractiveTransition::new(0.0, SpringPreset::DefaultEffects),
            wake_binding: WidgetWakeBinding::default(),
            signal: Signal::new_in(&owner, false),
            _owner: owner,
            value_bind: None,
            was_expanded: false,
            on_query_change: None,
            on_submit: None,
            on_suggestion: None,
            on_action: None,
            on_expanded_change: None,
            strings,
            style: StyleOverride::NONE,
            fade: StateFade::default(),
            input_traits: iron_controls::widget_kit::text_input::TextInputOverrides::NONE,
        }
    }

    with_id_builder!();
    iron_controls::text_input_builders!(field input_traits);
    iron_controls::style_override_builders!(marks);

    with_max_width_builder!(
        /// The widest the bar gets, in dp. The default is the one of
        /// the theme's metrics; `None` lets it take all the room its
        /// container gives.
        themed field max_width, default |this| this.sizes().bar_max_width
    );

    pub(super) fn build_list(
        items: Vec<ListItem>,
        picked: &Rc<Cell<Option<usize>>>,
        name: &'static str,
    ) -> Md3List {
        let picked = picked.clone();
        Md3List::new(name, items).with_on_click(move |i| picked.set(Some(i)))
    }

    /// Sets the search variant (builder).
    pub fn with_variant(mut self, variant: SearchViewVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Sets the initial query text (builder).
    pub fn with_value(mut self, query: impl Into<String>) -> Self {
        self.set_query(query);
        self
    }

    /// Initial text, or a text source (a reactive signal replaces the
    /// query). Without `on_query_change`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_value_prop(mut self, query: impl Into<Prop<String>>) -> Self {
        let (query, bind) = query.into().into_parts();
        self.set_query(query);
        self.value_bind = bind.map(|b| b.marking(self.marks.handle(), Dirty::PAINT | Dirty::TICK));
        self
    }

    /// Sets the leading icon of the search bar (builder).
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.leading_icon = icon;
        self
    }

    /// Sets the actions shown in the search bar (builder).
    pub fn with_actions(mut self, actions: Vec<SearchAction>) -> Self {
        self.action_ids = actions.iter().map(|_| WidgetId::next()).collect();
        self.actions = actions;
        self
    }

    /// Sets the suggestions shown (builder).
    pub fn with_suggestions(mut self, items: Vec<ListItem>) -> Self {
        self.set_suggestions(items);
        self
    }

    with_disabled_builder!(
        /// Sets whether the search bar is disabled (builder).
        field disabled
    );

    /// Fills the field with the title of the chosen suggestion (default: yes).
    pub fn with_fill_query_on_suggestion(mut self, fill: bool) -> Self {
        self.fill_query = fill;
        self
    }

    /// Sets whether the search bar animates the reveal when expanding (builder).
    pub fn with_animated_reveal(mut self, enabled: bool) -> Self {
        self.reveal.set_enabled(enabled);
        self
    }

    /// Called on every text edit made by the user.
    pub fn with_on_query_change(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_query_change = Some(Rc::new(callback));
        self
    }

    /// Called when Enter is pressed in the field.
    pub fn with_on_submit(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_submit = Some(Rc::new(callback));
        self
    }

    /// Sets the callback called with the index of the chosen suggestion (builder).
    pub fn with_on_suggestion(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_suggestion = Some(Rc::new(callback));
        self
    }

    /// Sets the callback called with the index of the triggered action (builder).
    pub fn with_on_action(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_action = Some(Rc::new(callback));
        self
    }

    /// Called when the user opens or closes the search view.
    pub fn with_on_expanded_change(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_expanded_change = Some(Rc::new(callback));
        self
    }
}
