//! # Material Design 3 Buttons and Actions
//!
//! Md3Button (five variants) and Md3Fab (regular and large), with flexbox layout.

use crate::widget_kit::interaction_events::{InteractionEvents, InteractionSnapshot};
use iron_engine_core::layout::NodeId;
use md3_design::app_style::{ResolvedSlot, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::tokens::{Elevation, StateLayerOpacity};

use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Visual variant of the button.
pub enum ButtonVariant {
    #[default]
    /// Filled button, for the primary action.
    Filled,
    /// Elevated button.
    Elevated,
    /// Tonal button.
    Tonal,
    /// Outlined button.
    Outlined,
    /// Text-only button.
    Text,
}

/// Material 3 Expressive button sizes (container height 32/40/56/96/136 dp,
/// the scale shared with the icon button).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ButtonSize {
    /// 32 dp.
    ExtraSmall,
    /// 40 dp, the common button.
    #[default]
    Small,
    /// 56 dp.
    Medium,
    /// 96 dp.
    Large,
    /// 136 dp.
    ExtraLarge,
}

/// Token row of one button size, all lengths in dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonMetrics {
    /// Container height (from the shared size scale).
    pub container_height: f32,
    /// Icon size.
    pub icon_size: u32,
    /// Gap between an icon and the label.
    pub icon_label_space: f32,
    /// Side padding with the label alone.
    pub padding: f32,
    /// Side padding with an icon beside the label.
    pub padding_with_icon: f32,
    /// Type role of the label.
    pub label_role: TypeRole,
    /// Line height of that role at text scale 1.
    pub label_line_height: f32,
    /// Corner role while pressed (from the shared size scale).
    pub pressed_corner: md3_design::tokens::CornerRole,
    /// Outline width of the outlined variant (from the shared size scale).
    pub outline_width: f32,
}

impl ButtonSize {
    /// Index of this size in the shared scale
    /// ([`size_scale`](crate::widget_kit::size_scale)).
    pub fn scale_index(self) -> usize {
        match self {
            Self::ExtraSmall => 0,
            Self::Small => 1,
            Self::Medium => 2,
            Self::Large => 3,
            Self::ExtraLarge => 4,
        }
    }

    /// The token row of this size.
    ///
    /// Source: Compose Material 3 `ButtonDefaults` (ExtraSmall..ExtraLarge
    /// `ContainerHeight`, `IconSize`, `IconSpacing`, `ContentPadding`) and the
    /// tokens `ButtonXSmallTokens` .. `ButtonXLargeTokens`: icon 20/20/24/32/40,
    /// icon-label space 4/8/8/12/16, leading and trailing space
    /// 12/16/24/48/64, label LabelLarge/LabelLarge/TitleMedium/HeadlineSmall/
    /// HeadlineLarge. The height, pressed corner and outline come from the
    /// scale shared with the icon button.
    ///
    /// `Small` keeps the common M3 button this library drew before the
    /// sizes: 18 dp icons with an 8 dp gap, 24 dp padding (16 dp beside an
    /// icon), so a default button is unchanged; the Expressive Small tokens
    /// ask for 20 dp icons and 16 dp padding.
    pub fn metrics(self) -> ButtonMetrics {
        let (icon_size, icon_label_space, padding, padding_with_icon, label_role, line) = match self
        {
            Self::ExtraSmall => (20, 4.0, 12.0, 12.0, TypeRole::LabelLarge, 20.0),
            Self::Small => (
                crate::widget_kit::label_icons::LABEL_ICON_DP,
                crate::widget_kit::label_icons::IconGeometry::DEFAULT.gap,
                24.0,
                16.0,
                TypeRole::LabelLarge,
                20.0,
            ),
            Self::Medium => (24, 8.0, 24.0, 24.0, TypeRole::TitleMedium, 24.0),
            Self::Large => (32, 12.0, 48.0, 48.0, TypeRole::HeadlineSmall, 32.0),
            Self::ExtraLarge => (40, 16.0, 64.0, 64.0, TypeRole::HeadlineLarge, 40.0),
        };
        let step = crate::widget_kit::size_scale::step(self.scale_index());
        ButtonMetrics {
            container_height: step.container_height,
            icon_size,
            icon_label_space,
            padding,
            padding_with_icon,
            label_role,
            label_line_height: line,
            pressed_corner: step.pressed_corner,
            outline_width: step.outline_width,
        }
    }
}

#[derive(Clone)]
/// Material 3 style button.
pub struct Md3Button {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    state_motion: iron_engine_core::core::animation::InteractiveTransition,
    /// Central state-layer opacities, cached from the theme in `layout`.
    state_layers: StateLayerOpacity,
    /// Animated change between the styles of two interaction states.
    fade: crate::widget_kit::state_fade::StateFade,
    /// Widget identifier.
    pub id: WidgetId,
    // What the button draws is private, read through getters and
    // changed through setters that mark (or by its own events): the paint
    // is retained by marks alone (it was compared field by field with the
    // last layout's on every query of `layout_clean`).
    label: String,
    variant: ButtonVariant,
    icon_path: Option<&'static str>,
    /// Icon after the label.
    trailing_icon: Option<&'static str>,
    disabled: bool,
    is_hovered: bool,
    is_pressed: bool,
    is_focused: bool,
    style: crate::widget_kit::style::StyleOverride,
    /// Callback run on click.
    pub on_click: Option<std::rc::Rc<dyn Fn()>>,
    /// "selected/current" state exposed to the screen reader
    /// (catalogs, navigation). `None` = ordinary button.
    selected: Option<bool>,
    /// Destructive action painted in the error colors (`error`,
    /// `on_error`) instead of the primary ones.
    destructive: bool,
    /// Fills the width of its parent instead of hugging the label
    /// ([`with_full_width`](Self::with_full_width)).
    full_width: bool,
    /// Cursor over the widget while enabled and disabled
    /// ([`with_cursor`](Self::with_cursor)).
    pub cursor: iron_engine_core::core::cursor::WidgetCursor,
    /// Reactive sources of `label`, `disabled` and `selected` (None = fixed).
    label_bind: Option<Bind<String>>,
    disabled_bind: Option<Bind<bool>>,
    selected_bind: Option<Bind<bool>>,
    /// MD3 press ripple.
    ripple: crate::widget_kit::ripple::Ripple,
    reduced_motion: bool,
    /// Retained layout and tick scheduling state.
    retained: Retained,
    /// Accessible name when it must differ from the visible text,
    /// and its reactive source.
    accessible_label: Option<String>,
    accessible_label_bind: Option<Bind<String>>,
    /// Container color replacing the variant's, and its reactive source.
    container_color: Option<Argb>,
    container_color_bind: Option<Bind<Argb>>,
    /// Plain tooltip shown while hovered or focused ([`with_tooltip`](Self::with_tooltip)).
    tooltip: Option<crate::menus::menu::Md3Tooltip>,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The loading state: a spinner in the leading icon's place, no activation.
    loading: crate::widget_kit::loading::Loading,
    /// Size of the button ([`with_size`](Self::with_size)).
    size: ButtonSize,
    /// Round to pressed corner morph (0 at rest, 1 pressed).
    shape_motion: crate::widget_kit::expressive_support::ExpressiveSpring,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: crate::widget_kit::autofocus::Autofocus,
}

impl std::fmt::Debug for Md3Button {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Button")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("variant", &self.variant)
            .field("disabled", &self.disabled)
            .field("is_hovered", &self.is_hovered)
            .field("is_pressed", &self.is_pressed)
            .field("is_focused", &self.is_focused)
            .field("size", &self.size)
            .finish()
    }
}

impl PartialEq for Md3Button {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.label == other.label
            && self.variant == other.variant
            && self.disabled == other.disabled
            && self.is_hovered == other.is_hovered
            && self.is_pressed == other.is_pressed
            && self.is_focused == other.is_focused
            && self.style == other.style
            && self.selected == other.selected
            && self.destructive == other.destructive
            && self.full_width == other.full_width
            && self.tooltip_text() == other.tooltip_text()
            && self.loading == other.loading
            && self.size == other.size
    }
}

impl Md3Button {
    /// `label` may be a string, a `Signal`/`Computed` or
    /// `Prop::derived(..)`; a reactive label wakes only this button's window.
    /// ```
    /// use iron_controls::actions::{ButtonVariant, Md3Button};
    ///
    /// let save = Md3Button::new("Save", ButtonVariant::Filled);
    /// assert_eq!(save.label(), "Save");
    /// assert_eq!(save.variant(), ButtonVariant::Filled);
    /// ```
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(label: impl Into<Prop<String>>, variant: ButtonVariant) -> Self {
        let retained = Retained::new();
        let (label, label_bind) = label.into().into_parts();
        let label_bind =
            label_bind.map(|b| b.marking(retained.handle(), Dirty::LAYOUT | Dirty::PAINT));
        Self {
            metrics: Default::default(),
            state_motion: Default::default(),
            state_layers: StateLayerOpacity::DEFAULT,
            fade: Default::default(),
            id: WidgetId::next(),
            label,
            label_bind,
            disabled_bind: None,
            selected_bind: None,
            variant,
            icon_path: None,
            trailing_icon: None,
            disabled: false,
            is_hovered: false,
            is_pressed: false,
            is_focused: false,
            style: crate::widget_kit::style::StyleOverride::NONE,
            cursor: iron_engine_core::core::cursor::WidgetCursor::new(Some(
                iron_engine_core::core::cursor::CursorIcon::Default,
            )),
            on_click: None,
            interaction: InteractionEvents::NONE,
            loading: crate::widget_kit::loading::Loading::new(),
            selected: None,
            destructive: false,
            full_width: false,
            ripple: Default::default(),
            reduced_motion: false,
            retained,
            accessible_label: None,
            accessible_label_bind: None,
            container_color: None,
            container_color_bind: None,
            tooltip: None,
            size: ButtonSize::Small,
            shape_motion: crate::widget_kit::expressive_support::ExpressiveSpring::new(
                0.0,
                md3_design::motion::SpringPreset::FastSpatial,
                0.001,
            ),
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
        }
    }

    with_id_builder!();
    crate::autofocus!(builders field autofocus);

    /// Sets the size (builder): height, icon, padding, label type and the
    /// pressed shape follow the M3 Expressive scale ([`ButtonSize::metrics`]).
    /// The default, `Small`, is the common 40 dp button.
    pub fn with_size(mut self, size: ButtonSize) -> Self {
        self.set_size(size);
        self
    }

    /// Changes the size and marks the button for layout and painting, but
    /// only if it changed.
    pub fn set_size(&mut self, size: ButtonSize) {
        if self.size != size {
            self.size = size;
            self.retained
                .mark(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// The size of the button.
    pub fn size(&self) -> ButtonSize {
        self.size
    }

    /// The token row of the size. The common size takes its padding, icons
    /// and outline from the theme; the other sizes keep their own scale.
    fn size_metrics(&self) -> ButtonMetrics {
        let mut m = self.size.metrics();
        if self.size == ButtonSize::Small {
            let base = self.metrics.components().button;
            m.icon_size = base.icon_size.round().max(1.0) as u32;
            m.icon_label_space = base.icon_gap;
            m.padding = base.padding;
            m.padding_with_icon = base.padding_with_icon;
            m.outline_width = base.outline_width;
        }
        m
    }

    /// The icons' side and gap for the size.
    fn icon_geometry(&self) -> crate::widget_kit::label_icons::IconGeometry {
        let m = self.size_metrics();
        crate::widget_kit::label_icons::IconGeometry {
            side: m.icon_size,
            gap: m.icon_label_space,
        }
    }

    /// Side padding of the content for the size and the icons.
    fn padding(&self) -> f32 {
        let m = self.size_metrics();
        if self.icons().any() {
            m.padding_with_icon
        } else {
            m.padding
        }
    }

    /// Height of the container: the theme's button height for `Small`,
    /// the scale's for the other sizes, grown for large text.
    fn container_height(&self) -> f32 {
        let m = self.size_metrics();
        // The common button keeps its 10 dp text padding; the other sizes
        // centre their label line in the scale's height.
        let (standard, padding) = if self.size == ButtonSize::Small {
            let c = self.metrics.components();
            (c.control.button_height, c.button.text_padding)
        } else {
            (
                m.container_height,
                (m.container_height - m.label_line_height) * 0.5,
            )
        };
        self.metrics
            .row_height(standard, m.label_line_height, padding)
    }

    /// Current corner radii of the container, `height` dp tall: the
    /// theme's `Button` slot (round) at rest, morphing on press to the
    /// size's pressed corner (or the theme's pressed radii). A style that
    /// sets the radii keeps them.
    pub fn corner_radii(
        &self,
        theme: &ThemeManager,
        height: f32,
    ) -> md3_design::tokens::CornerRadius4 {
        use crate::widget_kit::style::resolve;
        let slot = resolve(theme, StyleSlot::Button, &self.style, height);
        let progress = self.shape_motion.value();
        if self.style.radii.is_some() || progress <= 0.0 {
            return slot.radii;
        }
        let pressed = slot.radii_pressed.unwrap_or_else(|| {
            md3_design::tokens::CornerRadius4::all(
                theme
                    .tokens()
                    .shape
                    .radius(self.size_metrics().pressed_corner, height),
            )
        });
        slot.radii.interpolate(pressed, progress.min(1.0))
    }

    /// Plain tooltip (the library's [`Md3Tooltip`](crate::menus::menu::Md3Tooltip))
    /// shown below the button while it is hovered or has keyboard focus, as
    /// [`Md3IconButton::with_tooltip`](crate::icon_button::Md3IconButton::with_tooltip).
    /// Screen readers get it as the button's description unless it repeats
    /// the label.
    /// ```
    /// use iron_controls::actions::{ButtonVariant, Md3Button};
    ///
    /// let send = Md3Button::new("Send", ButtonVariant::Filled).with_tooltip("Send the message");
    /// assert_eq!(send.tooltip_text(), Some("Send the message"));
    /// ```
    pub fn with_tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(crate::menus::menu::Md3Tooltip::new(text));
        self
    }

    /// Tooltip with a keyboard shortcut, shown as `"Send (Ctrl+Enter)"`.
    pub fn with_tooltip_shortcut(self, text: impl Into<String>, shortcut: &str) -> Self {
        let text = text.into();
        self.with_tooltip(format!("{text} ({shortcut})"))
    }

    /// The tooltip text, if any.
    pub fn tooltip_text(&self) -> Option<&str> {
        self.tooltip.as_ref().map(|t| t.text())
    }

    /// The tooltip placed for the button at `anchor`, when it shows.
    pub fn visible_tooltip(
        &self,
        anchor: LayoutRect,
        clip: LayoutRect,
    ) -> Option<crate::menus::menu::Md3Tooltip> {
        if self.disabled || !(self.is_hovered || self.is_focused) {
            return None;
        }
        Some(self.tooltip.as_ref()?.placed_for(anchor, clip))
    }

    /// Paints the container in this color instead of the variant's,
    /// fixed or reactive (a `Signal`, or a `MotionValue` to animate it). A
    /// change only repaints this button. The disabled look still wins.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_container_color(mut self, color: impl Into<Prop<Argb>>) -> Self {
        let (color, bind) = color.into().into_parts();
        self.container_color = Some(color);
        self.container_color_bind =
            bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT | Dirty::TICK));
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// Accessible name different from the visible text, for buttons
    /// whose text repeats or is a symbol ("+1 s" for the start and for the
    /// end: "Start one second later"). Screen readers and tests read it; the
    /// button still shows its text.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_accessible_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.accessible_label = Some(label);
        // Only the semantics change: a repaint, no layout.
        self.accessible_label_bind =
            bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT | Dirty::TICK));
        self
    }

    /// Button text.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Visual variant of the button.
    pub fn variant(&self) -> ButtonVariant {
        self.variant
    }

    /// Icon path, if any.
    pub fn icon_path(&self) -> Option<&'static str> {
        self.icon_path
    }

    /// The icon after the label, if any.
    pub fn trailing_icon(&self) -> Option<&'static str> {
        self.trailing_icon
    }

    /// Both icons, with the room and the drawing every button-like
    /// widget shares.
    ///
    /// A loading button keeps the room of its leading icon for the spinner;
    /// without a leading icon it takes one icon slot before the label, so
    /// the width never changes by more than that slot.
    fn icons(&self) -> crate::widget_kit::label_icons::LabelIcons {
        let icons = crate::widget_kit::label_icons::LabelIcons {
            leading: self.icon_path,
            trailing: self.trailing_icon,
        };
        if self.loading.is_loading() {
            icons.with_spinner_room()
        } else {
            icons
        }
    }

    crate::loading_builders!(field loading, retained retained);

    /// Whether the button is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Disables or enables the button and marks it for painting, but only if
    /// it changed.
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Whether the pointer is over the button.
    pub fn is_hovered(&self) -> bool {
        self.is_hovered
    }

    /// Whether the button is pressed.
    pub fn is_pressed(&self) -> bool {
        self.is_pressed
    }

    /// Whether the button has focus.
    pub fn is_focused(&self) -> bool {
        self.is_focused
    }

    /// The "selected/current" state exposed to the screen reader, if any.
    pub fn selected(&self) -> Option<bool> {
        self.selected
    }

    /// Sets or clears the "selected/current" state and marks the button for
    /// painting, but only if it changed.
    pub fn set_selected(&mut self, selected: Option<bool>) {
        if self.selected != selected {
            self.selected = selected;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Whether the action is destructive (painted in the error colors).
    pub fn is_destructive(&self) -> bool {
        self.destructive
    }

    /// Changes the visual variant and marks the button for layout and painting, but only if it changed.
    pub fn set_variant(&mut self, variant: ButtonVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Changes the visual variant (builder).
    pub fn with_variant(mut self, variant: ButtonVariant) -> Self {
        self.set_variant(variant);
        self
    }

    /// Changes the icon (`None` removes it) and marks the button for layout and painting, but only if it changed.
    pub fn set_icon_path(&mut self, icon_path: Option<&'static str>) {
        if self.icon_path != icon_path {
            self.icon_path = icon_path;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Changes the icon after the label (`None` removes it) and marks the button for layout and painting, but only if it changed.
    pub fn set_trailing_icon(&mut self, icon: Option<&'static str>) {
        if self.trailing_icon != icon {
            self.trailing_icon = icon;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Sets or clears the destructive action and marks the button for painting, but only if it changed.
    pub fn set_destructive(&mut self, destructive: bool) {
        if self.destructive != destructive {
            self.destructive = destructive;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Whether the button fills the width of its parent.
    pub fn is_full_width(&self) -> bool {
        self.full_width
    }

    /// Makes the button fill the width of its parent (or hug its label
    /// again) and marks it for layout, but only if it changed.
    pub fn set_full_width(&mut self, full_width: bool) {
        if self.full_width != full_width {
            self.full_width = full_width;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Changes the button text.
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.label != label {
            self.label = label;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    style_override_builders!();

    /// Marks the button as the selected/current item of a set.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected(mut self, selected: impl Into<Prop<bool>>) -> Self {
        let (selected, bind) = selected.into().into_parts();
        self.selected = Some(selected);
        self.selected_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// Paints the button in the error colors (confirming a
    /// destructive action).
    pub fn with_destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self.retained.mark(Dirty::PAINT);
        self
    }

    /// Fills the width of its parent (100 %) instead of taking the width
    /// of its label: a column of buttons then has one straight edge on each
    /// side. The content stays centred, and a label that does not fit wraps
    /// onto centred lines.
    /// ```
    /// use iron_controls::actions::{ButtonVariant, Md3Button};
    ///
    /// let wide = Md3Button::new("Black and white", ButtonVariant::Tonal).with_full_width(true);
    /// assert!(wide.is_full_width());
    /// ```
    pub fn with_full_width(mut self, full_width: bool) -> Self {
        self.set_full_width(full_width);
        self
    }

    with_cursor_builders!(field cursor, default "the arrow, like the native buttons");

    with_disabled_prop_builder!(
        /// Sets whether the button is disabled, with a fixed or reactive value.
        bind_mark Dirty::PAINT, mark Dirty::PAINT
    );

    /// Applies a new accessible name; only the semantics change (the
    /// text on screen stays), so it asks for a repaint, not a layout.
    fn sync_accessible_label(&mut self) -> bool {
        let Some(label) = self.accessible_label_bind.as_ref().and_then(Bind::take) else {
            return false;
        };
        let changed = self.accessible_label.as_deref() != Some(label.as_str());
        self.accessible_label = Some(label);
        if changed {
            self.retained.mark(Dirty::PAINT);
        }
        changed
    }

    /// Applies pending changes of reactive properties; true when something changed.
    fn sync_props(&mut self) -> bool {
        let mut changed = Bind::sync(self.label_bind.as_ref(), &mut self.label);
        changed |= Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        changed |= self.loading.sync();
        if let Some(selected) = self.selected_bind.as_ref().and_then(Bind::take) {
            changed |= self.selected != Some(selected);
            self.selected = Some(selected);
        }
        changed
    }

    /// Applies a pending container color; paint only, no layout.
    fn sync_container_color(&mut self) -> bool {
        let Some(color) = self.container_color_bind.as_ref().and_then(Bind::take) else {
            return false;
        };
        let changed = self.container_color != Some(color);
        self.container_color = Some(color);
        if changed {
            self.retained.mark(Dirty::PAINT);
        }
        changed
    }

    /// Current state of the press ripple (for tests and composition).
    pub fn ripple_state(&self) -> md3_design::motion::RippleState {
        self.ripple.state()
    }

    /// Sets the click callback.
    pub fn with_on_click<F>(mut self, callback: F) -> Self
    where
        F: Fn() + 'static,
    {
        self.on_click = Some(std::rc::Rc::new(callback));
        self
    }

    /// Sets the button icon: an SVG path (`Md3IconPaths::*`) or a
    /// Material Symbol name (`"dashboard"`).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon_path = Some(icon);
        self
    }

    /// An icon after the label (a menu arrow, "open in a new window"),
    /// with or without the one of [`with_icon`](Self::with_icon) before it;
    /// an SVG path or a Material Symbol name, like `with_icon`.
    pub fn with_trailing_icon(mut self, icon: &'static str) -> Self {
        self.trailing_icon = Some(icon);
        self
    }

    /// Enables or disables the state animation.
    pub fn with_animated_states(mut self, enabled: bool) -> Self {
        self.state_motion.set_enabled(enabled);
        self
    }

    /// The interaction state the style by state answers to.
    fn interaction_state(&self) -> md3_design::app_style::InteractionState {
        use md3_design::app_style::InteractionState;
        let base = InteractionState::REST.selected(self.selected == Some(true));
        if self.disabled {
            return base.disabled(true);
        }
        base.hovered(self.is_hovered)
            .pressed(self.is_pressed)
            .focused(self.is_focused && iron_engine_core::core::interaction::focus_visible())
    }

    fn state_opacity(&self) -> f32 {
        // The focus layer follows focus-visible, like the ring.
        self.state_layers.interaction(
            self.disabled,
            self.is_pressed,
            self.is_focused && iron_engine_core::core::interaction::focus_visible(),
            self.is_hovered,
        )
    }

    /// Inline Flexbox inner div structure for [leading_icon, label]
    pub fn flex_style(&self) -> FlexDivStyle {
        let pad_h = self.padding();
        let text_w = iron_engine_core::text::layout::TextLayout::shape_styled(
            &self.label,
            &self.metrics.type_style(self.size_metrics().label_role),
        )
        .width
        .ceil();
        let min_w = if self.size == ButtonSize::Small {
            self.metrics.components().button.min_width
        } else {
            self.size_metrics().container_height
        };
        let total_w =
            (text_w + (pad_h * 2.0) + self.icons().space_in(self.icon_geometry())).max(min_w);

        let width = if self.full_width {
            CssValue::Percent(100.0)
        } else {
            CssValue::Dp(total_w)
        };
        let mut style = FlexDivStyle::center()
            .with_width(width)
            .with_height(CssValue::Dp(self.container_height()))
            .with_padding(0.0, pad_h, 0.0, pad_h)
            .with_gap(8.0);
        style.min_height = CssValue::Dp(self.container_height());
        style.flex_shrink = 0.0;
        style.max_width = CssValue::Percent(100.0);
        style
    }

    /// Resolves the button colors, the state opacity and the elevation.
    pub fn resolve_colors(&self, s: &DynamicScheme) -> (Argb, Argb, Argb, f32, Elevation) {
        if self.disabled {
            // Only container variants get on_surface 12 %;
            // Outlined keeps only the 12 % outline and Text has no container.
            // The opacities are the theme's state layers (12% and
            // 38% by default), not literals.
            let alpha = |opacity: f32| (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
            let container = s
                .on_surface
                .with_alpha(alpha(self.state_layers.disabled_container));
            let (bg, border) = match self.variant {
                ButtonVariant::Filled | ButtonVariant::Elevated | ButtonVariant::Tonal => {
                    (container, Argb::TRANSPARENT)
                }
                ButtonVariant::Outlined => (Argb::TRANSPARENT, container),
                ButtonVariant::Text => (Argb::TRANSPARENT, Argb::TRANSPARENT),
            };
            return (
                bg,
                s.on_surface
                    .with_alpha(alpha(self.state_layers.disabled_content)),
                border,
                0.0,
                Elevation::Level0, // style-variant: button variant table (fill, border, elevation)
            );
        }

        let (bg, fg, border, base_elev) = match self.variant {
            ButtonVariant::Filled => (
                s.primary,
                s.on_primary,
                Argb::TRANSPARENT,
                Elevation::Level0, // style-variant: button variant table (fill, border, elevation)
            ),
            ButtonVariant::Elevated => (
                // style-variant: button variant table (fill, border, elevation)
                s.surface_container_low,
                s.primary,
                Argb::TRANSPARENT,
                Elevation::Level1, // style-variant: button variant table (fill, border, elevation)
            ),
            ButtonVariant::Tonal => (
                s.secondary_container,
                s.on_secondary_container,
                Argb::TRANSPARENT,
                Elevation::Level0, // style-variant: button variant table (fill, border, elevation)
            ),
            // style-variant: button variant table (fill, border, elevation)
            ButtonVariant::Outlined => (Argb::TRANSPARENT, s.primary, s.outline, Elevation::Level0),
            ButtonVariant::Text => (
                Argb::TRANSPARENT,
                s.primary,
                Argb::TRANSPARENT,
                Elevation::Level0, // style-variant: button variant table (fill, border, elevation)
            ),
        };
        // A destructive action trades the primary role for the error one.
        let (bg, fg, border) = if self.destructive {
            match self.variant {
                ButtonVariant::Filled => (s.error, s.on_error, border),
                ButtonVariant::Tonal => (s.error_container, s.on_error_container, border),
                ButtonVariant::Outlined => (bg, s.error, s.error),
                ButtonVariant::Elevated | ButtonVariant::Text => (bg, s.error, border),
            }
        } else {
            (bg, fg, border)
        };

        let state_opacity = self.state_layers.interaction(
            false,
            self.is_pressed,
            self.is_focused && iron_engine_core::core::interaction::focus_visible(),
            self.is_hovered,
        );

        let elev = if self.variant == ButtonVariant::Elevated {
            if self.is_hovered {
                Elevation::Level2 // style-variant: button variant table (fill, border, elevation)
            } else {
                base_elev
            }
        } else if self.variant == ButtonVariant::Filled && self.is_hovered {
            Elevation::Level1 // style-variant: button variant table (fill, border, elevation)
        } else {
            base_elev
        };

        (
            self.container_color.unwrap_or(bg),
            fg,
            border,
            state_opacity,
            elev,
        )
    }

    /// What the button paints for a box `height` dp tall, and its content
    /// color. The variant table gives fill, border and elevation while the
    /// slot keeps its built-in values; whatever the theme or this button's
    /// [`StyleOverride`] moved in the slot wins over the table. What the theme
    /// or the instance sets for the current interaction state goes on top
    /// (the returned mix also carries the state-layer fields).
    fn painted(
        &self,
        theme: &ThemeManager,
        height: f32,
    ) -> (ResolvedSlot, Argb, crate::widget_kit::state_fade::StateMix) {
        use crate::widget_kit::style::{resolve, with_variant, VariantMode};
        let slot = resolve(theme, StyleSlot::Button, &self.style, height);
        let (bg, fg, border, _, elev) = self.resolve_colors(theme.scheme());
        let width = slot.border.map_or(0.0, |b| b.1);
        let variant_border = (border.a() > 0 && width > 0.0).then_some((border, width));
        // An error button or an explicit container keeps its own fill.
        let state = self.destructive || self.container_color.is_some();
        let mode = VariantMode::of(self.disabled, state);
        let (mut out, m) = with_variant(
            theme,
            StyleSlot::Button,
            &slot,
            mode,
            bg,
            variant_border,
            Some(elev),
        );
        if m.elevation && self.is_hovered {
            out.elevation = slot.elevation.raise(slot.hover_raise);
        }
        // The press morph (at rest the slot's own radii stay untouched).
        if self.shape_motion.value() > 0.0 {
            out.radii = self.corner_radii(theme, height);
        }
        // The outline follows the size (1 dp for the common button).
        if let Some((color, width)) = out.border {
            if self.size != ButtonSize::Small && !m.border {
                out.border = Some((color, width.max(self.size_metrics().outline_width)));
            }
        }
        let fg = if m.fill { slot.on_fill } else { fg };
        let mix = self
            .fade
            .mix(theme, StyleSlot::Button, &self.style, height, || {
                self.interaction_state()
            });
        mix.apply(&mut out);
        (out, mix.content(fg), mix)
    }

    /// Generates the GPU instance of the button's container, with its state
    /// layer and its press ripple. A ripple the theme or the instance gave
    /// another color than the state layer's is a primitive of its own, which
    /// `render` pushes after this one.
    pub fn to_gpu_instance(
        &self,
        bounds: [f32; 4],
        clip: [f32; 4],
        theme: &ThemeManager,
    ) -> GpuPrimitiveInstance {
        self.container_and_wave(bounds, clip, theme).0
    }

    /// The container primitive and, when the ripple cannot ride in it, the
    /// wave as a second primitive.
    fn container_and_wave(
        &self,
        bounds: [f32; 4],
        clip: [f32; 4],
        theme: &ThemeManager,
    ) -> (GpuPrimitiveInstance, crate::widget_kit::ripple::PressPaint) {
        let (slot, fg, mix) = self.painted(theme, bounds[3]);
        let opacity = mix.layer_opacity(if self.disabled {
            0.0
        } else {
            self.state_motion.value()
        });
        let mut state_rgba = mix.layer_color(fg).to_linear_f32_rgba();
        state_rgba[3] *= opacity;
        let mut instance = crate::widget_kit::style::paint_surface(
            theme,
            &slot,
            LayoutRect::new(bounds[0], bounds[1], bounds[2], bounds[3]),
            LayoutRect::new(clip[0], clip[1], clip[2], clip[3]),
            1.0,
        );
        instance.state_color = state_rgba;
        let wave = if self.disabled {
            crate::widget_kit::ripple::PressPaint::default()
        } else {
            self.ripple.paint(
                theme,
                &mut instance,
                LayoutRect::new(bounds[0], bounds[1], bounds[2], bounds[3]),
                mix.layer_color(fg),
            )
        };
        (instance, wave)
    }
}

impl Md3Button {
    crate::interaction_event_builders!(field interaction, repeat);

    /// Runs the click callback.
    fn click(&self) {
        if let Some(callback) = &self.on_click {
            callback();
        }
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let inside = rect.contains_point(event.client_x, event.client_y);
        // The wave starts on a press or an activation key and fades on the
        // release, a cancelled pointer and the loss of focus.
        self.ripple.track(event, rect, self.disabled);
        if matches!(event.kind, DomEventKind::Blur) {
            self.is_focused = false;
            self.is_pressed = false;
            self.is_hovered = false;
            return EventResponse::Handled;
        }
        if self.disabled {
            return EventResponse::Ignored;
        }
        match event.kind {
            DomEventKind::Focus => {
                self.is_focused = true;
                EventResponse::Handled
            }
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let prev = self.is_hovered;
                self.is_hovered = inside;
                if prev != self.is_hovered {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.is_hovered {
                    self.is_hovered = false;
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if inside => {
                self.is_pressed = true;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } => {
                if self.is_pressed {
                    self.is_pressed = false;
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            // Blur was handled above (the dead arm was removed).
            DomEventKind::PointerCancel => {
                self.is_pressed = false;
                self.is_hovered = false;
                EventResponse::Handled
            }
            _ if crate::widget_kit::expressive_support::activation_key(event).is_key() => {
                // A held Enter or Space clicks once; the system's
                // repeats are taken (they would reach a parent) but do nothing.
                if crate::widget_kit::expressive_support::is_activation_repeat(event) {
                    return EventResponse::Consumed;
                }
                crate::widget_kit::feedback::tap();
                if let Some(cb) = &self.on_click {
                    cb();
                }
                EventResponse::Consumed
            }
            DomEventKind::Click if inside => {
                crate::widget_kit::feedback::tap();
                if let Some(cb) = &self.on_click {
                    cb();
                }
                EventResponse::Consumed
            }
            _ => EventResponse::Ignored,
        }
    }

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        // PAINT only when something visible changed (the state layer
        // moved, the ripple advances or a reactive value was applied).
        let opacity_before = self.state_motion.value();
        let shape_before = self.shape_motion.value();
        self.shape_motion
            .set_target(if self.is_pressed && !self.disabled {
                1.0
            } else {
                0.0
            });
        let shape = self.shape_motion.tick(dt);
        let mut reactive = self.sync_props();
        if reactive {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        reactive |= self.sync_accessible_label();
        reactive |= self.sync_container_color();
        self.state_motion.set_target(self.state_opacity());
        let state = self.state_motion.tick(dt);
        // Like the spring, the wave says whether more frames are needed after
        // this one: expanding and fading ask for them; holding (finger still)
        // and idle do not. It does not advance on a `dt` that is not finite
        // or not positive.
        let wave = self.ripple.tick(dt);
        let (rippling_before, ripple) = (wave.repaint, wave.more);
        let live = self.fade.is_styled().then(|| self.interaction_state());
        let fading = self.fade.tick(|| live.unwrap_or_default(), dt);
        // The spinner asks for frames only while the button loads.
        let spinning = self.loading.tick(dt, self.reduced_motion);
        if state
            || fading
            || spinning
            || rippling_before
            || ripple
            || self.state_motion.value() != opacity_before
            || self.shape_motion.value() != shape_before
        {
            self.retained.mark(Dirty::PAINT);
        }
        reactive || state || ripple || fading || spinning || shape
    }

    /// The label's lines with their widths, the widest of them and where
    /// the content (the leading icon, or the label without one) starts.
    fn content_lines(&self, rect: LayoutRect) -> (Vec<String>, Vec<f32>, f32, f32) {
        let label = self.metrics.type_style(self.size_metrics().label_role);
        let icons = self.icons();
        let icon_space = icons.space_in(self.icon_geometry());
        let pad = self.padding();
        let width = (rect.width - 2.0 * pad - icon_space).max(0.0);
        let lines = iron_engine_core::text::layout::wrap_lines_weighted(
            &self.label,
            label.size,
            label.weight,
            width.max(1.0),
        );
        let widths: Vec<f32> = lines
            .iter()
            .map(|line| {
                iron_engine_core::text::layout::TextLayout::shape_styled(line, &label).width
            })
            .collect();
        let text_w = widths.iter().copied().fold(0.0, f32::max);
        let start_x = (rect.x + (rect.width - text_w - icon_space) * 0.5)
            .max(rect.x + pad.min(rect.width * 0.5));
        (lines, widths, text_w, start_x)
    }

    /// Where the spinner of a loading button goes: the leading icon's box,
    /// or the centre of a button with no label.
    fn spinner_rect(&self, rect: LayoutRect) -> LayoutRect {
        use crate::widget_kit::label_icons::LabelIcons;
        let geometry = self.icon_geometry();
        if self.label.is_empty() {
            let side = geometry.side as f32;
            return LabelIcons::leading_rect_in(geometry, rect.x + (rect.width - side) * 0.5, rect);
        }
        let (_, _, _, start_x) = self.content_lines(rect);
        LabelIcons::leading_rect_in(geometry, start_x, rect)
    }
}

impl Widget for Md3Button {
    fn ignores_position(&self) -> bool {
        true
    }
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        let _ = (point, rect);
        self.cursor.resolve(self.disabled)
    }
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    fn tick_idle(&self) -> bool {
        self.interaction.is_idle() && !self.retained.flags().needs_tick()
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        self.reduced_motion = reduced;
        self.ripple.set_reduced_motion(reduced);
        self.state_motion.set_reduced_motion(reduced);
        self.state_motion.set_target(self.state_opacity());
        self.fade.set_reduced_motion(reduced);
        self.shape_motion.set_reduced_motion(reduced);
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.label_bind.as_ref(), &wake);
        Bind::wake(self.accessible_label_bind.as_ref(), &wake);
        Bind::wake(self.disabled_bind.as_ref(), &wake);
        Bind::wake(self.selected_bind.as_ref(), &wake);
        Bind::wake(self.container_color_bind.as_ref(), &wake);
        self.loading.set_wake(&wake);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let hold = self.interaction.tick(self.disabled);
        if hold.repeat && !self.loading.is_loading() {
            self.click();
        }
        self.tick_inner(dt) || hold.waiting
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        self.tooltip.is_some()
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        if let Some(tip) = self.visible_tooltip(rect, clip) {
            tip.render(tip.bounds(), clip, theme, out);
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        if let Some(tip) = self.visible_tooltip(rect, clip) {
            tip.render_text(tip.bounds(), clip, theme, out);
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        self.sync_props();
        self.sync_accessible_label();
        self.sync_container_color();
        if let Some(tip) = &mut self.tooltip {
            tip.set_ui_metrics(ctx.ui_metrics);
        }
        self.metrics = ctx.ui_metrics;
        self.loading.set_strings(ctx.strings());
        self.loading.set_motion(&ctx.motion);
        // The motion and the ripple of the theme (and of a `ThemeScope`).
        self.state_motion.set_motion(&ctx.motion);
        self.shape_motion.set_motion(&ctx.motion);
        if self.ripple.sync(ctx, &self.style) {
            self.retained.mark(Dirty::PAINT);
        }
        // The theme's central state-layer opacities.
        if self.state_layers != ctx.state_layers {
            self.state_layers = ctx.state_layers;
            self.state_motion.set_target(self.state_opacity());
            self.state_motion.finish();
            self.retained.mark(Dirty::PAINT);
        }
        let state = self.interaction_state();
        if self
            .fade
            .sync(StyleSlot::Button, &self.style, ctx, || state)
        {
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            if reduced != self.reduced_motion {
                self.set_reduced_motion(reduced);
            }
        }
        let mut style = self.flex_style();
        style.height = CssValue::Auto;
        let key = iron_engine_core::layout::engine::layout_key(&(
            self.label.as_str(),
            self.icons(),
            self.full_width,
            self.size,
        ));
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_text_node(
                &style,
                ctx,
                iron_engine_core::layout::engine::TextMeasure {
                    wrap: iron_engine_core::layout::engine::TextMeasureWrap::PLAIN,
                    text: self.label.clone(),
                    size_dp: self.metrics.type_style(self.size_metrics().label_role).size,
                    weight: self
                        .metrics
                        .type_style(self.size_metrics().label_role)
                        .weight,
                    line_height: self
                        .metrics
                        .type_style(self.size_metrics().label_role)
                        .line_height,
                    horizontal_padding: self.icons().space_in(self.icon_geometry()),
                    fixed_height: self.container_height()
                        - self
                            .metrics
                            .text_height(self.size_metrics().label_line_height),
                },
            )
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The ring follows the shape the button paints at its size (the
        // press morph included).
        let ring = iron_engine_core::core::widget::FocusRing::Shape {
            rect,
            radii: self.corner_radii(theme, rect.height).to_array(),
        };
        // A filled or tonal button paints its fill in the focus color: its
        // ring goes outside, where it shows against the surface around.
        match self.variant {
            ButtonVariant::Filled | ButtonVariant::Tonal => ring.outside(theme),
            _ => ring,
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (container, wave) = self.container_and_wave(rect.to_array(), clip.to_array(), theme);
        instances.push(container);
        instances.extend(wave);
        if self.loading.is_loading() {
            // The spinner takes the leading icon's place, in the content color.
            let (_, fg, _) = self.painted(theme, rect.height);
            self.loading
                .paint(self.spinner_rect(rect), fg, clip.intersect(rect), instances);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        if self.label.is_empty() {
            return;
        }
        let (_, fg, _) = self.painted(theme, rect.height);
        let label = self.metrics.type_style(self.size_metrics().label_role);
        let font_size = label.size as f32;
        let icons = self.icons();
        let geometry = self.icon_geometry();
        let width = (rect.width - 2.0 * self.padding() - icons.space_in(geometry)).max(0.0);
        let (lines, widths, text_w, start_x) = self.content_lines(rect);
        if self.loading.is_loading() {
            icons.paint_beside_spinner_in(
                geometry,
                start_x,
                text_w,
                rect,
                fg.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
                text_commands,
            );
        } else {
            icons.paint_in(
                geometry,
                start_x,
                text_w,
                rect,
                fg.to_linear_f32_rgba(),
                clip.intersect(rect).to_array(),
                text_commands,
            );
        }
        let line_height = label.line_height;
        let top = rect.y + (rect.height - lines.len() as f32 * line_height) * 0.5;
        if width > 0.0 {
            for (i, (line, line_w)) in lines.into_iter().zip(widths).enumerate() {
                // Each line centred in the block (a wrapped label read
                // ragged on the right, IMM-V1).
                text_commands.push(iron_engine_core::core::widget::TextDrawCommand::styled(
                    line,
                    start_x + icons.leading_space_in(geometry) + (text_w - line_w) * 0.5,
                    top + (i as f32 + 0.5) * line_height + font_size * 0.35 - 1.0,
                    &label,
                    fg.to_linear_f32_rgba(),
                    clip.intersect(rect).to_array(),
                ));
            }
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        // A loading button takes the activation and does nothing with it.
        if !self.disabled && self.loading.blocks(event) {
            return EventResponse::Consumed;
        }
        let response = self.handle_event_inner(event, rect);
        let again = self.interaction.observe(
            event,
            InteractionSnapshot::new(self.is_hovered, self.is_pressed, self.is_focused),
            self.disabled,
            Some(self.retained.flags()),
        );
        if again && !self.loading.is_loading() {
            self.click();
        }
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    crate::autofocus!(widget field autofocus);

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::Button,
            rect,
        )
        .with_label(
            self.accessible_label
                .clone()
                .unwrap_or_else(|| self.label.clone()),
        )
        .with_focusable(!self.disabled)
        .with_focused(self.is_focused && !self.disabled)
        .with_disabled(self.disabled);
        node.selected = self.selected;
        // The tooltip describes the button (`aria-describedby`),
        // unless it only repeats the name.
        if let Some(tip) = self.tooltip_text() {
            if node.label.as_deref() != Some(tip) {
                node = node.with_description(Some(tip.to_owned()));
            }
        }
        Some(self.loading.annotate(node))
    }
}

/// Floating Action Button (FAB).
///
/// Accessible name (`with_label`), Button role, states
/// disabled/hover/pressed/focus with MD3 state layer (8/10/10 %).
#[derive(Clone)]
pub struct Md3Fab {
    /// Callback run on click.
    pub on_click: Option<std::rc::Rc<dyn Fn()>>,
    /// Widget identifier.
    pub id: WidgetId,
    /// Icon path.
    pub icon_path: &'static str,
    /// Whether the button uses the large size.
    pub is_large: bool,
    /// Whether the pointer is over the button.
    pub is_hovered: bool,
    /// Accessible name. An icon-only FAB needs it for the screen reader.
    pub label: String,
    /// Whether the button is disabled.
    pub disabled: bool,
    /// Material symbol drawn in place of `icon_path` with the embedded font (APP-S03).
    pub symbol: Option<char>,
    /// Style of the FAB symbol font.
    pub symbol_style: md3_icons::MaterialSymbolStyle,
    /// Explicit changes over the theme's FAB slot.
    style: crate::widget_kit::style::StyleOverride,
    layer: crate::widget_kit::state_layer::StateLayer,
    /// Glass on the navigation layer, read from the layout context.
    glass: bool,
    /// Cursor over the widget while enabled and disabled
    /// ([`with_cursor`](Self::with_cursor)).
    pub cursor: iron_engine_core::core::cursor::WidgetCursor,
    /// Retained layout, paint and tick scheduling state. The public
    /// fields are only reachable on a mounted FAB through `downcast_mut`,
    /// which marks everything.
    retained: Retained,
    /// Reduced motion last applied from the layout engine.
    reduced_motion: Option<bool>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    /// The interaction events reported to the app (hover, focus, press,
    /// long press, double click) and the signals they are published to.
    interaction: InteractionEvents,
    /// The loading state: a spinner in the icon's place, no activation.
    loading: crate::widget_kit::loading::Loading,
    /// The initial focus ([`with_autofocus`](Self::with_autofocus)).
    autofocus: crate::widget_kit::autofocus::Autofocus,
}

impl std::fmt::Debug for Md3Fab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3Fab")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("is_large", &self.is_large)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}
impl PartialEq for Md3Fab {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.icon_path == other.icon_path
            && self.is_large == other.is_large
            && self.is_hovered == other.is_hovered
            && self.label == other.label
            && self.disabled == other.disabled
            && self.style == other.style
            && self.layer == other.layer
            && self.loading == other.loading
    }
}
impl Md3Fab {
    /// Sets the click callback.
    pub fn with_on_click(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_click = Some(std::rc::Rc::new(callback));
        self
    }

    /// Accessible name of the FAB (e.g. "New document"): a fixed text or a
    /// signal the FAB follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = label;
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self.retained.mark(Dirty::PAINT);
        self
    }

    with_disabled_builder!(
        /// Sets whether the button is disabled.
        field disabled, mark Dirty::PAINT
    );

    with_cursor_builders!(field cursor, default "the arrow, like the native buttons");

    /// Material symbol by name (e.g. `"add"`); `icon_path` stays as a fallback (APP-S03).
    pub fn with_symbol(mut self, name: &str) -> Self {
        self.symbol = md3_icons::find_symbol(name).map(|s| s.codepoint);
        self.retained.mark(Dirty::PAINT);
        self
    }

    style_override_builders!();

    /// Style of the FAB symbol font (default Outlined).
    pub fn with_symbol_style(mut self, style: md3_icons::MaterialSymbolStyle) -> Self {
        self.symbol_style = style;
        self.retained.mark(Dirty::PAINT);
        self
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn build(icon_path: &'static str, is_large: bool) -> Self {
        Self {
            id: WidgetId::next(),
            icon_path,
            on_click: None,
            is_large,
            is_hovered: false,
            label: String::new(),
            disabled: false,
            symbol: None,
            symbol_style: md3_icons::MaterialSymbolStyle::Outlined,
            style: crate::widget_kit::style::StyleOverride::NONE,
            layer: Default::default(),
            interaction: InteractionEvents::NONE,
            loading: crate::widget_kit::loading::Loading::new(),
            cursor: iron_engine_core::core::cursor::WidgetCursor::new(Some(
                iron_engine_core::core::cursor::CursorIcon::Default,
            )),
            glass: false,
            retained: Retained::new(),
            reduced_motion: None,
            label_bind: None,
            autofocus: crate::widget_kit::autofocus::Autofocus::NONE,
        }
    }

    /// FAB in the default size. `label` is the name the screen reader
    /// announces: the FAB shows only an icon, so it has no other (as
    /// [`Md3IconButton::new`](crate::icon_button::Md3IconButton::new) asks).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn regular(icon_path: &'static str, label: impl Into<Prop<String>>) -> Self {
        Self::build(icon_path, false).with_label(label)
    }

    /// FAB in the large size; `label` as in [`regular`](Self::regular).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn large(icon_path: &'static str, label: impl Into<Prop<String>>) -> Self {
        Self::build(icon_path, true).with_label(label)
    }

    with_id_builder!();
    crate::autofocus!(builders field autofocus);

    /// Whether the button is pressed.
    pub fn is_pressed(&self) -> bool {
        self.layer.pressed
    }
    /// Whether the button has focus.
    pub fn is_focused(&self) -> bool {
        self.layer.focused
    }

    /// Flex style used in the button layout.
    pub fn flex_style(&self) -> FlexDivStyle {
        let size = if self.is_large { 96.0 } else { 56.0 };
        let mut style = FlexDivStyle::center()
            .with_width(CssValue::Dp(size))
            .with_height(CssValue::Dp(size));
        style.min_width = CssValue::Dp(size);
        style.min_height = CssValue::Dp(size);
        style.flex_shrink = 0.0;
        style
    }

    /// Content color, and `slot` adjusted for the state: the fill, border and
    /// elevation come from the slot (hover raises it); disabled is
    /// on_surface 12 %/38 % with no border and no shadow.
    ///
    /// What the theme or the instance sets for the current interaction state
    /// goes on top; the returned mix also carries the state-layer fields.
    fn painted(
        &self,
        theme: &ThemeManager,
        slot: &mut md3_design::app_style::ResolvedSlot,
        height: f32,
    ) -> (Argb, crate::widget_kit::state_fade::StateMix) {
        use crate::widget_kit::expressive_support::with_opacity;
        let fg = if self.disabled {
            // The theme's central opacities, cached in `layout`.
            let levels = self.layer.levels();
            let on_surface = theme.scheme().on_surface;
            slot.fill = with_opacity(on_surface, levels.disabled_container);
            slot.border = None;
            // style-variant: a disabled FAB casts no shadow
            slot.elevation = Elevation::Level0;
            with_opacity(on_surface, levels.disabled_content)
        } else {
            if self.is_hovered {
                slot.elevation = slot.elevation.raise(slot.hover_raise);
            }
            slot.on_fill
        };
        let mix = self
            .layer
            .mix(theme, self.slot(), &self.style, height, self.disabled);
        mix.apply(slot);
        (mix.content(fg), mix)
    }
}

impl Md3Fab {
    /// Style slot of the painted container.
    fn slot(&self) -> md3_design::app_style::StyleSlot {
        if self.is_large {
            md3_design::app_style::StyleSlot::FabLarge
        } else {
            md3_design::app_style::StyleSlot::Fab
        }
    }
}

impl Md3Fab {
    crate::interaction_event_builders!(field interaction, repeat);
    crate::loading_builders!(field loading, retained retained);

    /// Side of the icon (and of the spinner that replaces it while loading).
    fn icon_side(&self) -> u32 {
        if self.is_large {
            36
        } else {
            24
        }
    }

    /// Runs the click callback.
    fn click(&self) {
        if let Some(callback) = &self.on_click {
            callback();
        }
    }

    /// The component's own handling of an event, before the interaction
    /// events are reported.
    fn handle_event_inner(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let before = self.layer.clone();
        let (response, activate) = self.layer.control_event(self.disabled, event, rect);
        self.is_hovered = self.layer.hovered;
        if response != EventResponse::Ignored || self.layer != before {
            // Hover, press or focus: repaint and let the state layer tick.
            self.retained.mark(Dirty::PAINT);
        }
        if activate {
            crate::widget_kit::feedback::tap();
            if let Some(cb) = &self.on_click {
                cb();
            }
        }
        response
    }

    /// The component's own tick, besides the hold of the interaction events.
    fn tick_inner(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.label = label;
        }
        let loading = self.loading.sync();
        // The spinner asks for frames only while the FAB loads.
        let spinning = self.loading.tick(dt, self.reduced_motion.unwrap_or(false));
        if loading || spinning {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        // The scheduler marks the paint after every tick (`tick_child`).
        self.layer.tick(dt, self.disabled) || loading || spinning
    }
}

impl Widget for Md3Fab {
    fn ignores_position(&self) -> bool {
        true
    }
    fn cursor_at(
        &self,
        point: iron_engine_core::core::coords::LogicalPoint,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::cursor::CursorIcon> {
        let _ = (point, rect);
        self.cursor.resolve(self.disabled)
    }
    crate::interactive_leaf!(retained, interaction);
    fn id(&self) -> WidgetId {
        self.id
    }

    fn requires_ordered_paint(&self) -> bool {
        self.glass
    }

    fn ordered_paint(
        &self,
        _rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[iron_engine_core::core::widget::TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        if self.glass && !overlay {
            crate::widget_kit::glass_chrome::paint_glass_chrome(
                &[0],
                clip,
                theme,
                primitives,
                text,
                out,
            );
        } else {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
        }
    }
    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.autofocus.on_layout(self.id, !self.disabled);
        // What the layout reads from the context and only changes
        // the paint (glass chrome, motion, state-layer opacities) marks it.
        self.loading.sync();
        self.loading.set_strings(ctx.strings());
        self.loading.set_motion(&ctx.motion);
        let glass = ctx.is_glass(md3_design::StyleSlot::Fab)
            || ctx.is_glass(md3_design::StyleSlot::FabLarge);
        if glass != self.glass {
            self.glass = glass;
            self.retained.mark(Dirty::PAINT);
        }
        if let Some(reduced) = engine.reduced_motion {
            if self.reduced_motion != Some(reduced) {
                self.set_reduced_motion(reduced);
            }
        }
        // The theme's central state-layer opacities.
        if self.layer.set_levels(ctx.state_layers, self.disabled) {
            self.retained.mark(Dirty::PAINT);
        }
        if self
            .layer
            .sync_styles(self.slot(), &self.style, ctx, self.disabled)
        {
            self.retained.mark(Dirty::PAINT);
        }
        // The box is a fixed square: only the size flag (in the style) and
        // the context can change it.
        let style = self.flex_style();
        if let Some(node) = self.retained.recall(engine, ctx, &style, 0) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, 0)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // A FAB paints its container in the focus color: the ring goes outside.
        crate::widget_kit::style::focus_ring(theme, rect, self.slot(), &self.style).outside(theme)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let mut slot =
            crate::widget_kit::style::resolve(theme, self.slot(), &self.style, rect.height);
        let (fg, mix) = self.painted(theme, &mut slot, rect.height);
        let mut instance = crate::widget_kit::style::paint_surface(theme, &slot, rect, clip, 1.0);
        instance.state_color = self.layer.layer_rgba(&mix, fg);
        let wave = self
            .layer
            .paint_ripple(theme, &mut instance, rect, mix.layer_color(fg));
        instances.push(instance);
        instances.extend(wave);
        if self.loading.is_loading() {
            // The spinner takes the icon's place, in the content color.
            let side = self.icon_side() as f32;
            let icon = LayoutRect::new(
                rect.x + (rect.width - side) * 0.5,
                rect.y + (rect.height - side) * 0.5,
                side,
                side,
            );
            self.loading.paint(icon, fg, clip, instances);
        }
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }
    crate::autofocus!(widget field autofocus);
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<iron_engine_core::core::widget::TextDrawCommand>,
    ) {
        if self.loading.is_loading() {
            return;
        }
        let size = self.icon_side();
        let mut slot =
            crate::widget_kit::style::resolve(theme, self.slot(), &self.style, rect.height);
        let (fg, _) = self.painted(theme, &mut slot, rect.height);
        let x = rect.x + (rect.width - size as f32) * 0.5;
        let y = rect.y + (rect.height - size as f32) * 0.5;
        if let Some(cmd) = crate::widget_kit::expressive_support::symbol_command(
            self.symbol,
            self.symbol_style,
            x,
            y,
            size,
            fg.to_linear_f32_rgba(),
            clip.to_array(),
        ) {
            out.push(cmd);
            return;
        }
        out.push(iron_engine_core::core::widget::TextDrawCommand::icon(
            self.icon_path,
            x,
            y,
            size,
            fg.to_linear_f32_rgba(),
            clip.to_array(),
        ));
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced_motion = Some(reduced);
        self.layer.set_reduced_motion(reduced, self.disabled);
        self.retained.mark(Dirty::PAINT);
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.interaction.set_wake(&wake);
        Bind::wake(self.label_bind.as_ref(), &wake);
        self.loading.set_wake(&wake);
    }
    fn tick(&mut self, dt: f32) -> bool {
        let hold = self.interaction.tick(self.disabled);
        if hold.repeat && !self.loading.is_loading() {
            self.click();
        }
        self.tick_inner(dt) || hold.waiting
    }
    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.interaction.intercepts(event) {
            return EventResponse::Consumed;
        }
        // A loading FAB takes the activation and does nothing with it.
        if !self.disabled && self.loading.blocks(event) {
            return EventResponse::Consumed;
        }
        let response = self.handle_event_inner(event, rect);
        let again = self.interaction.observe(
            event,
            self.layer.snapshot(),
            self.disabled,
            Some(self.retained.flags()),
        );
        if again && !self.loading.is_loading() {
            self.click();
        }
        response
    }

    fn accessibility_node(
        &self,
        rect: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        let mut node = iron_engine_core::core::accessibility::AccessibleNode::new(
            self.id,
            iron_engine_core::core::accessibility::AccessibilityRole::Button,
            rect,
        )
        .with_focusable(!self.disabled)
        .with_focused(self.layer.focused && !self.disabled)
        .with_disabled(self.disabled);
        if !self.label.is_empty() {
            node.label = Some(self.label.clone());
        }
        Some(self.loading.annotate(node))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tooltip_tests {
    use super::*;

    fn hover(button: &mut Md3Button, rect: LayoutRect) {
        let at = DomEvent::with_coords(
            DomEventKind::PointerMove {
                x: rect.x + 10.0,
                y: rect.y + 10.0,
            },
            rect.x + 10.0,
            rect.y + 10.0,
        );
        button.handle_event(&at, rect);
    }

    #[test]
    fn a_button_tooltip_shows_on_hover_and_describes_the_button() {
        let rect = LayoutRect::new(100.0, 40.0, 120.0, 40.0);
        let clip = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
        let mut send =
            Md3Button::new("Send", ButtonVariant::Filled).with_tooltip("Send the message");
        assert_eq!(send.tooltip_text(), Some("Send the message"));
        assert!(send.overlay_uses_window_viewport());
        let node = send.accessibility_node(rect).expect("a node");
        assert_eq!(node.description.as_deref(), Some("Send the message"));
        // Hidden until hovered or focused.
        assert!(send.visible_tooltip(rect, clip).is_none());
        let mut out = Vec::new();
        send.render_overlay(rect, clip, &ThemeManager::default(), &mut out);
        assert!(out.is_empty(), "nothing drawn while hidden");
        hover(&mut send, rect);
        let tip = send.visible_tooltip(rect, clip).expect("shown on hover");
        let b = tip.bounds();
        assert!(b.y >= rect.y + rect.height, "below the button: {b:?}");
        assert!(
            (b.x + b.width * 0.5 - (rect.x + rect.width * 0.5)).abs() < 0.5,
            "centered: {b:?}"
        );
        send.render_overlay(rect, clip, &ThemeManager::default(), &mut out);
        assert!(!out.is_empty(), "the tooltip draws in the overlay");
        let mut text = Vec::new();
        send.render_overlay_text(rect, clip, &ThemeManager::default(), &mut text);
        assert!(!text.is_empty(), "and its text");
    }

    #[test]
    fn a_tooltip_that_repeats_the_label_is_not_a_description_and_a_disabled_button_hides_it() {
        let rect = LayoutRect::new(0.0, 0.0, 120.0, 40.0);
        let clip = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
        let same = Md3Button::new("Send", ButtonVariant::Text).with_tooltip("Send");
        assert_eq!(
            same.accessibility_node(rect).expect("node").description,
            None
        );
        let mut keyed =
            Md3Button::new("Send", ButtonVariant::Text).with_tooltip_shortcut("Send", "Ctrl+Enter");
        assert_eq!(keyed.tooltip_text(), Some("Send (Ctrl+Enter)"));
        hover(&mut keyed, rect);
        assert!(keyed.visible_tooltip(rect, clip).is_some());
        keyed.set_disabled(true);
        assert!(keyed.visible_tooltip(rect, clip).is_none(), "disabled");
        // Without a tooltip the button keeps its overlay off.
        assert!(!Md3Button::new("Plain", ButtonVariant::Text).overlay_uses_window_viewport());
    }
}
