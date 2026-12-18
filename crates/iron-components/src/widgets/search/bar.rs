//! Structure of `Md3SearchBar` and its debug output.

use super::*;

/// Search bar with search view.
pub struct Md3SearchBar {
    /// A limit of the app, over the one of the theme.
    pub(super) max_width: Option<iron_engine_core::css::MaxWidth>,
    /// The motion policy last taken from the layout engine.
    pub(super) motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    pub(super) metrics: UiMetrics,
    /// Id of the search widget.
    pub id: WidgetId,
    pub(super) placeholder: String,
    pub(super) edit: TextEditState,
    pub(super) blink: CaretBlink,
    pub(super) wake: Option<HostWake>,
    pub(super) selecting: bool,
    pub(super) marks: Retained,
    pub(super) expanded: bool,
    pub(super) variant: SearchViewVariant,
    pub(super) leading_icon: &'static str,
    pub(super) actions: Vec<SearchAction>,
    pub(super) action_ids: Vec<WidgetId>,
    pub(super) clear_id: WidgetId,
    pub(super) back_id: WidgetId,
    pub(super) disabled: bool,
    pub(super) list: Md3List,
    pub(super) suggestions: usize,
    pub(super) picked: Rc<Cell<Option<usize>>>,
    pub(super) in_list: bool,
    pub(super) scroll: f32,
    pub(super) fill_query: bool,
    pub(super) focused: bool,
    pub(super) hovered: Option<Part>,
    pub(super) pressed: Option<Part>,
    pub(super) anchor: Cell<LayoutRect>,
    pub(super) viewport: Cell<LayoutRect>,
    pub(super) reveal: InteractiveTransition,
    pub(super) wake_binding: WidgetWakeBinding,
    pub(super) signal: Signal<bool>,
    /// Owns `signal`: freed with the widget.
    pub(super) _owner: Owner,
    /// Text bound to a reactive signal (`with_value_prop`).
    pub(super) value_bind: Option<Bind<String>>,
    pub(super) was_expanded: bool,
    pub(super) on_query_change: Option<QueryCallback>,
    pub(super) on_submit: Option<QueryCallback>,
    pub(super) on_suggestion: Option<IndexCallback>,
    pub(super) on_action: Option<IndexCallback>,
    pub(super) on_expanded_change: Option<ToggleCallback>,
    pub(super) strings: &'static UiStrings,
    /// Per-instance changes over the theme's `SearchBar` slot.
    pub(super) style: StyleOverride,
    /// Style of the current interaction state, and the change between states.
    pub(super) fade: StateFade,
    /// What the app set over the derived text-input traits.
    pub(super) input_traits: iron_controls::widget_kit::text_input::TextInputOverrides,
}

impl std::fmt::Debug for Md3SearchBar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SearchBar")
            .field("id", &self.id)
            .field("query", &self.query())
            .field("expanded", &self.expanded)
            .field("variant", &self.variant)
            .finish_non_exhaustive()
    }
}
