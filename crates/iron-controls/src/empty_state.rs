//! # Empty state
//!
//! `Md3EmptyState` is the "nothing here yet" screen: an icon, a title, an
//! optional supporting text and up to two actions, centered. Two sizes:
//! [`EmptyStateVariant::Page`] fills a page or a large panel;
//! [`EmptyStateVariant::Inline`] fits inside a card, a list or a grid.
//!
//! Title and text are [`Prop`]s: bind them to a signal and the text changes in
//! place, without rebuilding the widget (only the text node is marked).
//!
//! Accessibility: a `Status` node named by the title (and the text), so a
//! list that becomes empty is announced without interrupting. The actions are
//! ordinary buttons in the tab order.
//!
//! Structure: a centered column (icon, title, text, action row) mounted once,
//! in the first layout pass; configure it through the builders before mounting.

use std::rc::Rc;

use iron_engine_core::layout::NodeId;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::RetainedContainer;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::Prop;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::actions::{ButtonVariant, Md3Button};
use super::text::{Md3Text, TextAlign};
use crate::widget_kit::primitives::Md3Icon;

/// Size of an empty state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EmptyStateVariant {
    /// Fills a page or a large panel: 48 dp icon, `TitleLarge` title.
    #[default]
    Page,
    /// Inside a card, a list or a grid: 32 dp icon, `TitleMedium` title.
    Inline,
}

impl EmptyStateVariant {
    fn icon_size(self) -> f32 {
        match self {
            Self::Page => 48.0,
            Self::Inline => 32.0,
        }
    }

    fn title_role(self) -> TypeRole {
        match self {
            Self::Page => TypeRole::TitleLarge,
            Self::Inline => TypeRole::TitleMedium,
        }
    }

    fn padding(self) -> f32 {
        match self {
            Self::Page => 32.0,
            Self::Inline => 16.0,
        }
    }

    fn gap(self) -> f32 {
        match self {
            Self::Page => 16.0,
            Self::Inline => 8.0,
        }
    }
}

struct Action {
    label: Prop<String>,
    on_click: Rc<dyn Fn()>,
}

/// "Nothing here yet": icon, title, text and up to two actions, centered.
///
/// ```ignore
/// let empty = Md3EmptyState::new("No files")
///     .with_icon("folder_open")
///     .with_text("Drag files here or create a new one.")
///     .with_primary_action("New file", || println!("new"));
/// ```
pub struct Md3EmptyState {
    /// A limit of the app, over the one of the variant.
    max_width: Option<iron_engine_core::css::MaxWidth>,
    id: WidgetId,
    variant: EmptyStateVariant,
    icon: &'static str,
    title: Prop<String>,
    text: Option<Prop<String>>,
    primary: Option<Action>,
    secondary: Option<Action>,
    assembled: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
    /// Metrics of the last layout; the theme sizes of the block read it.
    metrics: UiMetrics,
}

impl std::fmt::Debug for Md3EmptyState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3EmptyState")
            .field("variant", &self.variant)
            .field("icon", &self.icon)
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

impl Md3EmptyState {
    /// Creates an empty state with a title (fixed text or a signal).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(title: impl Into<Prop<String>>) -> Self {
        Self {
            max_width: None,
            id: WidgetId::next(),
            variant: EmptyStateVariant::Page,
            icon: "inbox",
            title: title.into(),
            text: None,
            primary: None,
            secondary: None,
            assembled: false,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
            metrics: UiMetrics::default(),
        }
    }

    with_id_builder!();

    with_max_width_builder!(
        /// The widest the block gets, in dp. The default is 360 for
        /// the text plus the padding of the variant; `None` lets it take
        /// all the room its container gives.
        themed field max_width, default |this| this.metrics.components().empty_state.max_text_width
            + 2.0 * this.variant.padding()
    );

    /// Page (default) or inline size.
    pub fn with_variant(mut self, variant: EmptyStateVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Material Symbols icon name (default `inbox`).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = icon;
        self
    }

    /// Supporting text below the title (fixed text or a signal).
    pub fn with_text(mut self, text: impl Into<Prop<String>>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Main action, a filled tonal button.
    pub fn with_primary_action(
        mut self,
        label: impl Into<Prop<String>>,
        on_click: impl Fn() + 'static,
    ) -> Self {
        self.primary = Some(Action {
            label: label.into(),
            on_click: Rc::new(on_click),
        });
        self
    }

    /// Second action, a text button after the main one.
    pub fn with_secondary_action(
        mut self,
        label: impl Into<Prop<String>>,
        on_click: impl Fn() + 'static,
    ) -> Self {
        self.secondary = Some(Action {
            label: label.into(),
            on_click: Rc::new(on_click),
        });
        self
    }

    /// Size of the empty state.
    pub fn variant(&self) -> EmptyStateVariant {
        self.variant
    }

    /// Mounts icon, texts and actions once, in the first layout pass.
    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let variant = self.variant;
        let muted = md3_design::ColorRole::OnSurfaceVariant;

        let icon = match md3_icons::find_symbol(self.icon) {
            Some(symbol) => Md3Icon::from_symbol(symbol),
            None => Md3Icon::from_path(""),
        };
        let mut children: Vec<Box<dyn Widget>> = vec![Box::new(
            icon.with_size(variant.icon_size()).with_color_role(muted),
        )];
        children.push(Box::new(
            Md3Text::new(self.title.clone())
                .with_role(variant.title_role())
                .with_align(TextAlign::Center)
                .with_heading_level(2),
        ));
        if let Some(text) = &self.text {
            children.push(Box::new(
                Md3Text::new(text.clone())
                    .with_role(TypeRole::BodyMedium)
                    .with_align(TextAlign::Center)
                    .with_color_role(muted),
            ));
        }
        if self.primary.is_some() || self.secondary.is_some() {
            let mut row = FlexContainer::row();
            row.style = self.action_row_style();
            for (action, variant) in [
                (self.primary.take(), ButtonVariant::Tonal),
                (self.secondary.take(), ButtonVariant::Text),
            ] {
                if let Some(Action { label, on_click }) = action {
                    row.add_child(Md3Button::new(label, variant).with_on_click(move || on_click()));
                }
            }
            children.push(Box::new(row));
        }
        self.children = children;
    }

    /// Row of the actions, centered; the second goes below the first when
    /// both do not fit in one line.
    fn action_row_style(&self) -> FlexDivStyle {
        let mut style = FlexDivStyle::row()
            .with_gap(self.metrics.components().empty_state.action_gap)
            .with_justify_content(iron_engine_core::layout::JustifyContent::Center);
        style.wrap = iron_engine_core::layout::FlexWrap::Wrap;
        style
    }

    /// Applies the theme's gap to the row of actions, which is built once.
    fn sync_action_gap(&mut self) {
        let style = self.action_row_style();
        // Looked at without the mutable access, which counts as a change of
        // the child: at rest nothing is touched and the frame is skipped.
        let stale = self
            .children
            .last()
            .and_then(|child| child.downcast_ref::<FlexContainer>())
            .is_some_and(|row| row.style != style);
        if !stale {
            return;
        }
        if let Some(row) = self
            .children
            .last_mut()
            .and_then(|child| child.downcast_mut::<FlexContainer>())
        {
            if row.style != style {
                row.style = style;
            }
        }
    }

    fn flex_style(&self) -> FlexDivStyle {
        // Centered block (auto side margins) with its content centered too.
        FlexDivStyle {
            max_width: self.effective_max_width().css(),
            margin_left: CssValue::Auto,
            margin_right: CssValue::Auto,
            ..FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_padding_all(self.variant.padding())
                .with_gap(self.variant.gap())
                .with_align_items(iron_engine_core::layout::AlignItems::Center)
        }
    }
}

impl Widget for Md3EmptyState {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.assemble();
        self.sync_action_gap();
        let style = self.flex_style();
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let child_node = child.laid_out(engine, ctx);
            self.child_node_ids.push(child_node);
        }
        let parent_node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(parent_node, &self.child_node_ids);
        self.retained
            .record(engine, start, parent_node, ctx, &style, key)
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
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let title = self.title.try_get().unwrap_or_default();
        let label = match self.text.as_ref().and_then(Prop::try_get) {
            Some(text) if !text.is_empty() => format!("{title}. {text}"),
            _ => title,
        };
        Some(AccessibleNode::new(self.id, AccessibilityRole::Status, rect).with_label(label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::graph::Signal;

    fn texts(widget: &dyn Widget, out: &mut Vec<String>) {
        if let Some(text) = widget.as_any().downcast_ref::<Md3Text>() {
            out.push(text.text().to_string());
        }
        for child in widget.children() {
            texts(child.as_ref(), out);
        }
    }

    #[test]
    fn mounts_icon_title_text_and_two_actions() {
        let mut empty = Md3EmptyState::new("No files")
            .with_text("Create a new one.")
            .with_primary_action("New", || {})
            .with_secondary_action("Import", || {});
        empty.assemble();
        // icon, title, text, action row
        assert_eq!(empty.children.len(), 4);
        assert_eq!(empty.children[3].children().len(), 2);
        let mut found = Vec::new();
        texts(&empty, &mut found);
        assert!(found.contains(&"No files".to_string()), "{found:?}");
        assert!(
            found.contains(&"Create a new one.".to_string()),
            "{found:?}"
        );
    }

    #[test]
    fn without_text_or_actions_only_icon_and_title() {
        let mut empty = Md3EmptyState::new("Empty").with_variant(EmptyStateVariant::Inline);
        empty.assemble();
        assert_eq!(empty.children.len(), 2);
        assert_eq!(empty.variant(), EmptyStateVariant::Inline);
    }

    #[test]
    fn accessible_status_follows_the_title_signal() {
        let title = Signal::new("No results".to_string());
        let empty = Md3EmptyState::new(title).with_text("Try another search.");
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 100.0);
        let node = empty.accessibility_node(rect);
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::Status)
        );
        assert_eq!(
            node.and_then(|n| n.label),
            Some("No results. Try another search.".to_string())
        );
        title.set("Empty folder".to_string());
        assert_eq!(
            empty.accessibility_node(rect).and_then(|n| n.label),
            Some("Empty folder. Try another search.".to_string())
        );
    }
}
