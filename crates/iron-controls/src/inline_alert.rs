//! # Inline alert
//!
//! `Md3InlineAlert` shows a severity message inside the screen, in a
//! tonal container. Four severities: `Info` (secondary), `Success` (tertiary),
//! `Warning` (amber hue with tertiary chroma, see [`Severity::colors`]) and `Error`
//! (error). Optional title in `TitleSmall`, text in `BodyMedium`, icon on the
//! left, optional actions and optional close button.
//!
//! Accessibility: `Alert` for `Warning` and `Error` (announces with priority);
//! `Status` for `Info` and `Success` (does not interrupt). The node label is the title
//! followed by the text. The close button is named "Close alert" in en-US.
//!
//! Structure: the container is a row (icon, body in a column, optional button).
//! The children are mounted in the first layout pass; configure the alert
//! through the constructors before mounting it.
//!
//! Warning color choice: `DynamicScheme` has no warning role. The
//! `Warning` container uses a fixed amber hue (75) and the chroma of `tertiary`
//! (minimum 36), in HCT tones 90/10 (light) and 30/90 (dark). This way the warning is not
//! confused with success, which uses `tertiary_container` directly.
//!
//! Limitations: the fixed amber does not follow the theme hue; the close button uses the
//! standard icon button role, not the on-container one; the body does not ellipsize.

use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::{ColorRole, InlineAlertMetrics};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::RetainedContainer;
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::icon_button::{IconButtonVariant, Md3IconButton};
use super::text::Md3Text;
use crate::widget_kit::expressive_support::shape;
use crate::widget_kit::primitives::Md3Icon;

/// Alert severity; chooses the tonal container, the default icon and the accessibility
/// role. Shared with the notification queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Severity {
    #[default]
    /// Information.
    Info,
    /// Success.
    Success,
    /// Warning.
    Warning,
    /// Error.
    Error,
}

impl Severity {
    /// All severities, in declaration order.
    pub const ALL: [Severity; 4] = [Self::Info, Self::Success, Self::Warning, Self::Error];

    /// Default timeout of a notification; `None` for error (never closes
    /// on its own).
    pub fn default_duration(self) -> Option<std::time::Duration> {
        use std::time::Duration;
        match self {
            Self::Success => Some(Duration::from_secs(4)),
            Self::Info => Some(Duration::from_secs(5)),
            Self::Warning => Some(Duration::from_secs(6)),
            Self::Error => None,
        }
    }

    /// The weight of a message of this severity for the feedback asked
    /// when it is shown (`widget_kit::feedback::status`): information asks
    /// for none.
    pub const fn tone(self) -> crate::widget_kit::feedback::StatusTone {
        use crate::widget_kit::feedback::StatusTone;
        match self {
            Self::Info => StatusTone::Neutral,
            Self::Success => StatusTone::Success,
            Self::Warning => StatusTone::Warning,
            Self::Error => StatusTone::Error,
        }
    }

    /// Announcement priority: `Polite` for info/success, `Assertive`
    /// for warning/error.
    pub fn live(self) -> iron_engine_core::core::accessibility::AccessibleLive {
        use iron_engine_core::core::accessibility::AccessibleLive;
        match self {
            Self::Info | Self::Success => AccessibleLive::Polite,
            Self::Warning | Self::Error => AccessibleLive::Assertive,
        }
    }

    /// Default Material Symbols icon for the severity.
    pub fn default_icon(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Success => "check_circle",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    /// `Alert` for warning and error; `Status` for the rest.
    pub fn role(self) -> AccessibilityRole {
        match self {
            Self::Warning | Self::Error => AccessibilityRole::Alert,
            Self::Info | Self::Success => AccessibilityRole::Status,
        }
    }

    /// (container, on-container) pair for the given scheme.
    pub fn colors(self, scheme: &DynamicScheme) -> (Argb, Argb) {
        match self {
            Self::Info => (scheme.secondary_container, scheme.on_secondary_container),
            Self::Success => (scheme.tertiary_container, scheme.on_tertiary_container),
            Self::Warning => (
                ColorRole::WarningContainer.color(scheme),
                ColorRole::OnWarningContainer.color(scheme),
            ),
            Self::Error => (scheme.error_container, scheme.on_error_container),
        }
    }

    fn on_container_role(self) -> ColorRole {
        match self {
            Self::Info => ColorRole::OnSecondaryContainer,
            Self::Success => ColorRole::OnTertiaryContainer,
            Self::Warning => ColorRole::OnWarningContainer,
            Self::Error => ColorRole::OnErrorContainer,
        }
    }
}

/// Inline alert: severity message inside the screen.
///
/// ```ignore
/// let alert = Md3InlineAlert::new(Severity::Warning, "Session expires in 5 min")
///     .with_title("Warning")
///     .with_closable(true)
///     .with_on_close(|| println!("closed"));
/// ```
pub struct Md3InlineAlert {
    id: WidgetId,
    severity: Severity,
    title: Option<String>,
    text: String,
    icon: &'static str,
    closable: bool,
    on_close: Option<Rc<dyn Fn()>>,
    actions: Vec<Box<dyn Widget>>,
    assembled: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
    strings: &'static UiStrings,
    metrics: UiMetrics,
    /// Sizes the mounted children carry; they follow the theme at layout.
    applied: Option<InlineAlertMetrics>,
    /// The body ends with a row of actions.
    has_actions: bool,
}

impl std::fmt::Debug for Md3InlineAlert {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3InlineAlert")
            .field("severity", &self.severity)
            .field("title", &self.title)
            .field("text", &self.text)
            .field("icon", &self.icon)
            .field("closable", &self.closable)
            .finish_non_exhaustive()
    }
}

impl Md3InlineAlert {
    /// Creates an alert with a severity and text.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(severity: Severity, text: impl Into<String>) -> Self {
        Self {
            id: WidgetId::next(),
            severity,
            title: None,
            text: text.into(),
            icon: severity.default_icon(),
            closable: false,
            on_close: None,
            actions: Vec::new(),
            assembled: false,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
            strings: UiStrings::of(Locale::default()),
            metrics: UiMetrics::default(),
            applied: None,
            has_actions: false,
        }
    }

    with_id_builder!();

    /// Title in `TitleSmall`, above the text.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Material Symbols icon name (default: the severity's).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = icon;
        self
    }

    /// Shows the close button ("Close alert" in en-US).
    pub fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Called when the close button is triggered.
    pub fn with_on_close(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_close = Some(Rc::new(callback));
        self
    }

    /// Actions on the row below the text (buttons or links).
    pub fn with_actions(mut self, actions: Vec<Box<dyn Widget>>) -> Self {
        self.actions = actions;
        self
    }

    /// Alert severity.
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// Mounts icon, body and button once, in the first layout pass.
    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let sizes = self.metrics.components().inline_alert;
        let role = self.severity.on_container_role();

        let icon = match md3_icons::find_symbol(self.icon) {
            Some(symbol) => Md3Icon::from_symbol(symbol),
            None => Md3Icon::from_path(""),
        };
        let mut children: Vec<Box<dyn Widget>> =
            vec![Box::new(icon.with_size(sizes.icon).with_color_role(role))];

        let mut body = FlexContainer::col();
        body.style = FlexDivStyle::col()
            .with_flex_grow(1.0)
            .with_gap(sizes.body_gap);
        if let Some(title) = &self.title {
            body.add_child(
                Md3Text::new(title.clone())
                    .with_role(TypeRole::TitleSmall)
                    .with_color_role(role),
            );
        }
        body.add_child(
            Md3Text::new(self.text.clone())
                .with_role(TypeRole::BodyMedium)
                .with_color_role(role),
        );
        self.has_actions = !self.actions.is_empty();
        if self.has_actions {
            let mut row = FlexContainer::row();
            row.style = action_row_style(sizes.action_gap);
            for action in std::mem::take(&mut self.actions) {
                row.add_child_box(action);
            }
            body.add_child(row);
        }
        children.push(Box::new(body));

        if self.closable {
            let callback = self.on_close.clone();
            let close = Md3IconButton::new("close", self.strings.close_alert)
                .with_symbol("close")
                .with_variant(IconButtonVariant::Standard)
                .with_on_click(move || {
                    if let Some(callback) = &callback {
                        callback();
                    }
                });
            children.push(Box::new(close));
        }
        self.children = children;
        self.applied = Some(sizes);
    }

    /// Gives the mounted children (icon, body column, action row) the sizes of
    /// the theme when they are not the ones they carry.
    fn follow_theme(&mut self, sizes: InlineAlertMetrics) {
        if self.applied == Some(sizes) {
            return;
        }
        self.applied = Some(sizes);
        if let Some(icon) = self
            .children
            .get_mut(0)
            .and_then(|c| c.downcast_mut::<Md3Icon>())
        {
            icon.size = sizes.icon.clamp(8.0, 256.0);
        }
        let has_actions = self.has_actions;
        let Some(body) = self
            .children
            .get_mut(1)
            .and_then(|c| c.downcast_mut::<FlexContainer>())
        else {
            return;
        };
        body.style = FlexDivStyle::col()
            .with_flex_grow(1.0)
            .with_gap(sizes.body_gap);
        if has_actions {
            if let Some(row) = body
                .children
                .last_mut()
                .and_then(|c| c.downcast_mut::<FlexContainer>())
            {
                row.style = action_row_style(sizes.action_gap);
            }
        }
    }

    fn flex_style(&self) -> FlexDivStyle {
        let sizes = self.metrics.components().inline_alert;
        FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_padding_all(sizes.padding)
            .with_gap(sizes.gap)
    }
}

/// Row of the actions: what does not fit beside the first goes below it.
fn action_row_style(gap: f32) -> FlexDivStyle {
    let mut style = FlexDivStyle::row().with_gap(gap);
    style.wrap = iron_engine_core::layout::FlexWrap::Wrap;
    style
}

impl Widget for Md3InlineAlert {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        self.metrics = ctx.ui_metrics;
        self.assemble();
        self.follow_theme(ctx.ui_metrics.components().inline_alert);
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
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (container, _) = self.severity.colors(theme.scheme());
        let radius = theme.tokens().shape.medium;
        out.push(shape(
            rect,
            clip.intersect(rect),
            [radius; 4],
            container,
            Argb::TRANSPARENT,
            0.0,
        ));
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let label = match &self.title {
            Some(title) => format!("{title}. {}", self.text),
            None => self.text.clone(),
        };
        Some(AccessibleNode::new(self.id, self.severity.role(), rect).with_label(label))
    }
}
