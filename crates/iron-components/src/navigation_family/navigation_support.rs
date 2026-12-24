//! Shared core of the navigation bar, rail and drawer: destination model,
//! selection/focus/hover/press, per-item
//! indicator spring and painting of the indicator, icon, label and badge.
//! Each component only computes the item geometry.

use iron_controls::widget_kit::expressive_support::baseline_offset;
use std::rc::Rc;

use md3_design::app_style::{InteractionState, StyleOverride, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, WidgetId};
use iron_engine_core::css::values::CssContext;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use iron_controls::badge::{
    BadgeContent, BADGE_DEFAULT_MAX, BADGE_LARGE_DP, BADGE_PADDING_DP, BADGE_SMALL_DP,
};
use iron_controls::widget_kit::expressive_support::{
    centered, disabled_content_with, is_activation_key, key_code, shape, state_layer,
    styled_label_command, styled_text_width, symbol_command, with_opacity, ExpressiveSpring,
    InteractionFlags, KEY_END, KEY_HOME,
};
use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, VariantMode};

/// A navigation destination: label, icon (and selected icon) and badge.
#[derive(Debug, Clone, PartialEq)]
pub struct NavDestination {
    /// Label of the destination.
    pub label: String,
    /// Icon name of the unselected destination.
    pub icon: &'static str,
    /// Icon shown when the destination is selected, if any.
    pub selected_icon: Option<&'static str>,
    /// Material symbol drawn in place of `icon` when the font is embedded.
    pub symbol: Option<char>,
    /// Symbol shown when selected, if any.
    pub selected_symbol: Option<char>,
    /// Style of the symbol font.
    pub symbol_style: md3_icons::MaterialSymbolStyle,
    /// Badge of the destination, if any.
    pub badge: Option<BadgeContent>,
    /// Whether the destination is disabled.
    pub disabled: bool,
}

impl NavDestination {
    /// Creates a destination with a label and icon.
    pub fn new(label: impl Into<String>, icon: &'static str) -> Self {
        Self {
            label: label.into(),
            icon,
            selected_icon: None,
            symbol: None,
            selected_symbol: None,
            symbol_style: md3_icons::MaterialSymbolStyle::Outlined,
            badge: None,
            disabled: false,
        }
    }

    /// Icon used when the destination is selected (for example the filled one).
    pub fn with_selected_icon(mut self, icon: &'static str) -> Self {
        self.selected_icon = Some(icon);
        self
    }

    /// Material symbol by name (e.g. `"home"`); the `icon` SVG stays as a fallback.
    pub fn with_symbol(mut self, name: &str) -> Self {
        self.symbol = md3_icons::find_symbol(name).map(|s| s.codepoint);
        self
    }

    /// Symbol shown when the destination is selected.
    pub fn with_selected_symbol(mut self, name: &str) -> Self {
        self.selected_symbol = md3_icons::find_symbol(name).map(|s| s.codepoint);
        self
    }

    /// Symbol font style of the destination.
    pub fn with_symbol_style(mut self, style: md3_icons::MaterialSymbolStyle) -> Self {
        self.symbol_style = style;
        self
    }

    /// Sets the badge of the destination.
    pub fn with_badge(mut self, badge: BadgeContent) -> Self {
        self.badge = Some(badge);
        self
    }

    with_disabled_builder!(
                /// Disables (or enables) the destination.
        field disabled
    );
}

/// Geometry of an item computed by the component.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ItemGeometry {
    /// Hit area of the item.
    pub item: LayoutRect,
    /// Indicator (pill) at full size.
    pub indicator: LayoutRect,
    /// 24 dp icon box.
    pub icon: LayoutRect,
    /// Horizontal start of the label and the row it sits on; `None` without a label.
    pub label: Option<(f32, LayoutRect)>,
}

pub(crate) type SelectCallback = Rc<dyn Fn(usize)>;

pub(crate) struct NavCore {
    pub name: String,
    pub destinations: Vec<NavDestination>,
    pub ids: Vec<WidgetId>,
    pub selected: usize,
    /// Labels to the left of the icon (RTL) are truncated before the icon.
    pub rtl_labels: bool,
    /// Opacity of the labels: they leave as the bar shrinks.
    pub label_opacity: f32,
    pub focus: usize,
    pub hovered: Option<usize>,
    pub pressed: Option<usize>,
    pub focused: bool,
    pub disabled: bool,
    pub max_badge: u32,
    reveal: Vec<ExpressiveSpring>,
    reduced: bool,
    /// Per-instance changes over the theme's `NavigationItem` slot.
    pub style: StyleOverride,
    /// Style of the interaction state of each destination; the fade follows
    /// the destination under the pointer or the keyboard.
    fade: ItemFade<usize>,
    /// Whether the last `tick` moved the state style (the owner repaints).
    pub fading: bool,
    pub on_selected: Option<SelectCallback>,
    /// Fixed locale texts of the last layout (pt-BR until the first layout).
    pub strings: &'static UiStrings,
}

impl NavCore {
    pub fn new(name: impl Into<String>, destinations: Vec<NavDestination>) -> Self {
        let n = destinations.len();
        let selected = destinations.iter().position(|d| !d.disabled).unwrap_or(0);
        let mut core = Self {
            name: name.into(),
            ids: (0..n).map(|_| WidgetId::next()).collect(),
            reveal: (0..n)
                .map(|_| ExpressiveSpring::new(0.0, SpringPreset::DefaultSpatial, 0.002))
                .collect(),
            destinations,
            selected,
            rtl_labels: false,
            label_opacity: 1.0,
            focus: selected,
            hovered: None,
            pressed: None,
            focused: false,
            disabled: false,
            max_badge: BADGE_DEFAULT_MAX,
            reduced: false,
            style: StyleOverride::NONE,
            fade: ItemFade::default(),
            fading: false,
            on_selected: None,
            strings: UiStrings::of(Locale::default()),
        };
        core.snap_reveal();
        core
    }

    fn snap_reveal(&mut self) {
        for (i, spring) in self.reveal.iter_mut().enumerate() {
            spring.snap_to(if i == self.selected { 1.0 } else { 0.0 });
        }
    }

    pub fn set_selected(&mut self, index: usize) {
        if index < self.destinations.len() {
            self.selected = index;
            self.focus = index;
            self.snap_reveal();
        }
    }

    /// Programmatic selection: animates the indicator, without a callback.
    pub fn select(&mut self, index: usize) {
        if index < self.destinations.len() {
            self.selected = index;
            self.focus = index;
        }
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        for spring in &mut self.reveal {
            spring.set_reduced_motion(reduced);
        }
        self.fade.set_reduced_motion(reduced);
        self.retarget();
    }

    /// Call from `layout`: records whether the `NavigationItem` slot has
    /// state patches and takes the springs of the theme. Returns `true` when
    /// the presence of patches changed (the owner repaints).
    pub fn sync_style(&mut self, ctx: &CssContext) -> bool {
        for spring in &mut self.reveal {
            spring.set_motion(&ctx.motion);
        }
        self.fade.sync(StyleSlot::NavigationItem, &self.style, ctx)
    }

    /// The interaction state of destination `i`.
    fn item_state(&self, i: usize) -> InteractionState {
        self.flags(i).interaction(
            !self.item_enabled(i),
            InteractionState::REST.selected(i == self.selected),
        )
    }

    /// The destination the pointer or the keyboard is on, with its state.
    fn hot_item(&self) -> Option<(usize, InteractionState)> {
        let focus = (self.focused && iron_engine_core::core::interaction::focus_visible())
            .then_some(self.focus);
        let i = self.pressed.or(self.hovered).or(focus)?;
        self.item_enabled(i).then(|| (i, self.item_state(i)))
    }

    /// The look of destination `i` over what it paints by itself (`own`):
    /// the theme's `NavigationItem` slot, the instance style and the style of
    /// its interaction state. `height` is the indicator height.
    fn item_look(
        &self,
        theme: &ThemeManager,
        i: usize,
        height: f32,
        own: OwnLook,
    ) -> (OwnLook, StateMix) {
        let slot = StyleSlot::NavigationItem;
        let mix = self
            .fade
            .mix(theme, slot, &self.style, height, i, || self.item_state(i));
        let mode = VariantMode::of(!self.item_enabled(i), i == self.selected);
        (
            own.styled(theme, slot, &self.style, mode, height, &mix),
            mix,
        )
    }

    /// The content color of destination `i` over `base`, the one it paints
    /// by itself.
    fn item_content(&self, theme: &ThemeManager, i: usize, height: f32, base: Argb) -> Argb {
        let own = OwnLook {
            fill: Argb::TRANSPARENT,
            border: None,
            elevation: md3_design::tokens::Elevation::Level0,
            radii: [height * 0.5; 4],
            content: base,
        };
        self.item_look(theme, i, height, own).0.content
    }

    fn retarget(&mut self) {
        for (i, spring) in self.reveal.iter_mut().enumerate() {
            spring.set_target(if i == self.selected { 1.0 } else { 0.0 });
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        self.retarget();
        let mut active = false;
        for spring in &mut self.reveal {
            active |= spring.tick(dt);
        }
        let hot = if self.fade.is_styled() {
            self.hot_item()
        } else {
            None
        };
        self.fading = self.fade.tick(|| hot, dt);
        active | self.fading
    }

    /// Indicator progress of the item (0 to 1).
    pub fn reveal(&self, index: usize) -> f32 {
        self.reveal
            .get(index)
            .map_or(0.0, |s| s.value().clamp(0.0, 1.0))
    }

    pub fn is_focusable(&self) -> bool {
        !self.disabled && self.destinations.iter().any(|d| !d.disabled)
    }

    /// Painted focus shape of the focused destination: its pill indicator,
    /// the same rect and radius that `paint` uses for the state layer.
    pub(crate) fn focus_indicator(&self, geos: &[ItemGeometry]) -> Option<(LayoutRect, [f32; 4])> {
        let ind = geos.get(self.focus)?.indicator;
        Some((ind, [ind.height * 0.5; 4]))
    }

    fn item_enabled(&self, index: usize) -> bool {
        !self.disabled && self.destinations.get(index).is_some_and(|d| !d.disabled)
    }

    fn move_focus(&mut self, forward: bool) -> bool {
        let n = self.destinations.len();
        let mut i = self.focus;
        for _ in 0..n {
            i = if forward {
                (i + 1) % n
            } else {
                (i + n - 1) % n
            };
            if self.destinations.get(i).is_some_and(|d| !d.disabled) {
                self.focus = i;
                return true;
            }
        }
        false
    }

    pub fn activate(&mut self, index: usize) -> EventResponse {
        if !self.item_enabled(index) {
            return EventResponse::Ignored;
        }
        self.focus = index;
        if index != self.selected {
            iron_controls::widget_kit::feedback::selection();
            self.selected = index;
            if let Some(cb) = &self.on_selected {
                cb(index);
            }
        }
        EventResponse::Consumed
    }

    /// Common events. `prev`/`next` are the arrow keys of the component's
    /// axis. Returns `None` for events that the component handles.
    pub fn handle(
        &mut self,
        event: &DomEvent,
        rects: &[LayoutRect],
        prev: u32,
        next: u32,
    ) -> Option<EventResponse> {
        self.handle_mirrored(event, rects, prev, next, false)
    }

    /// Like [`Self::handle`], with direction: in RTL (`rtl`) the `prev`
    /// and `next` keys swap roles, so that the forward arrow follows the
    /// visual direction of the bar. With `rtl = false` it is identical to `handle`.
    pub fn handle_mirrored(
        &mut self,
        event: &DomEvent,
        rects: &[LayoutRect],
        prev: u32,
        next: u32,
        rtl: bool,
    ) -> Option<EventResponse> {
        let (prev, next) = if rtl { (next, prev) } else { (prev, next) };
        let hit = rects
            .iter()
            .position(|r| r.contains_point(event.client_x, event.client_y))
            .filter(|i| self.item_enabled(*i));
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                return Some(EventResponse::Handled);
            }
            _ if self.disabled || self.destinations.is_empty() => {
                return Some(EventResponse::Ignored)
            }
            DomEventKind::Focus => {
                self.focused = true;
                return Some(EventResponse::Handled);
            }
            _ => {}
        }
        Some(match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, hit);
                if previous != hit {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered.take().is_some() {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if hit.is_some() => {
                self.pressed = hit;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.pressed.is_some() => {
                self.pressed = None;
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.pressed = None;
                self.hovered = None;
                EventResponse::Handled
            }
            DomEventKind::Click => match hit {
                Some(i) => self.activate(i),
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                match self.ids.iter().position(|id| *id == target) {
                    Some(i) if activate => self.activate(i),
                    Some(i) if self.item_enabled(i) => {
                        self.focus = i;
                        EventResponse::Handled
                    }
                    _ => EventResponse::Ignored,
                }
            }
            _ if is_activation_key(event) => self.activate(self.focus),
            _ => match key_code(event) {
                Some(k) if k == next => Self::consume(self.move_focus(true)),
                Some(k) if k == prev => Self::consume(self.move_focus(false)),
                Some(KEY_HOME) => {
                    self.focus = self.destinations.len() - 1;
                    Self::consume(self.move_focus(true))
                }
                Some(KEY_END) => {
                    self.focus = 0;
                    Self::consume(self.move_focus(false))
                }
                _ => return None,
            },
        })
    }

    fn consume(moved: bool) -> EventResponse {
        if moved {
            EventResponse::Consumed
        } else {
            EventResponse::Ignored
        }
    }

    fn flags(&self, i: usize) -> InteractionFlags {
        InteractionFlags {
            hovered: self.hovered == Some(i),
            pressed: self.pressed == Some(i),
            focused: self.focused && self.focus == i,
        }
    }

    fn icon_color(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        i: usize,
    ) -> Argb {
        if self.disabled || self.destinations.get(i).is_some_and(|d| d.disabled) {
            disabled_content_with(s.on_surface, levels)
        } else if i == self.selected {
            s.on_secondary_container
        } else {
            s.on_surface_variant
        }
    }

    fn label_color(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        i: usize,
        active: Argb,
    ) -> Argb {
        if self.disabled || self.destinations.get(i).is_some_and(|d| d.disabled) {
            disabled_content_with(s.on_surface, levels)
        } else if i == self.selected {
            active
        } else {
            s.on_surface_variant
        }
    }

    /// Indicator and state layer.
    pub fn paint(
        &self,
        geos: &[ItemGeometry],
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let none = Argb::TRANSPARENT;
        for (i, g) in geos.iter().enumerate() {
            let disabled = !self.item_enabled(i);
            let reveal = self.reveal(i);
            let ind = g.indicator;
            let revealed = reveal > 0.001;
            let own_fill = if !revealed {
                none
            } else if disabled {
                iron_controls::widget_kit::expressive_support::disabled_container_with(
                    s.on_surface,
                    &theme.state_layers(),
                )
            } else {
                s.secondary_container
            };
            let tint = if i == self.selected {
                s.on_secondary_container
            } else {
                s.on_surface
            };
            let (look, mix) = self.item_look(
                theme,
                i,
                ind.height,
                OwnLook {
                    fill: own_fill,
                    border: None,
                    elevation: md3_design::tokens::Elevation::Level0,
                    radii: [ind.height * 0.5; 4],
                    content: tint,
                },
            );
            let (border, border_width) = look.border.unwrap_or((none, 0.0));
            // The indicator grows with the selection; a destination with no
            // indicator paints the whole pill when a style gives it a fill
            // or a border.
            let pill = if revealed {
                let width = ind.width * reveal;
                Some(LayoutRect::new(
                    ind.x + (ind.width - width) * 0.5,
                    ind.y,
                    width,
                    ind.height,
                ))
            } else if look.fill.a() > 0 || border_width > 0.0 {
                Some(ind)
            } else {
                None
            };
            if let Some(rect) = pill {
                let mut p = shape(rect, clip, look.radii, look.fill, border, border_width);
                if look.elevation != md3_design::tokens::Elevation::Level0 {
                    p = p.with_elevation(look.elevation);
                }
                out.push(p);
            }
            let opacity =
                mix.layer_opacity(self.flags(i).opacity_with(disabled, &theme.state_layers()));
            if opacity > 0.0 {
                let mut p = shape(ind, clip, look.radii, none, none, 0.0);
                p.state_color = state_layer(mix.layer_color(tint), opacity);
                out.push(p);
            }
        }
    }

    /// Whether a destination shows a badge. Icons are painted after every
    /// shape of their layer, so the badges go in a later step: the top layer,
    /// as in `Md3BadgedBox`, or the end of an ordered paint.
    pub fn has_badge(&self) -> bool {
        self.destinations.iter().any(|d| {
            d.badge
                .as_ref()
                .is_some_and(|badge| !matches!(badge, BadgeContent::Count(0)))
        })
    }

    /// The badges, over the icons.
    pub fn paint_badges(
        &self,
        geos: &[ItemGeometry],
        clip: LayoutRect,
        theme: &ThemeManager,
        metrics: UiMetrics,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        for (i, g) in geos.iter().enumerate() {
            if let Some((rect, _)) = self.badge_geometry(i, g.icon, metrics) {
                let color = if self.item_enabled(i) {
                    s.error
                } else {
                    disabled_content_with(s.on_surface, &theme.state_layers())
                };
                let radii = [rect.height * 0.5; 4];
                out.push(shape(rect, clip, radii, color, Argb::TRANSPARENT, 0.0));
            }
        }
    }

    /// The texts of the badges.
    pub fn paint_badge_text(
        &self,
        geos: &[ItemGeometry],
        clip: LayoutRect,
        theme: &ThemeManager,
        metrics: UiMetrics,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let badge = metrics.type_style(TypeRole::LabelSmall);
        for (i, g) in geos.iter().enumerate() {
            if let Some((rect, Some(text))) = self.badge_geometry(i, g.icon, metrics) {
                let w = styled_text_width(&text, &badge);
                out.push(TextDrawCommand::styled(
                    text,
                    rect.x + (rect.width - w) * 0.5,
                    rect.y + rect.height * 0.5 + baseline_offset(badge.size),
                    &badge,
                    theme.scheme().on_error.to_linear_f32_rgba(),
                    clip.to_array(),
                ));
            }
        }
    }

    /// Rectangle and text of the destination's badge, by the `Md3BadgedBox` rule.
    pub fn badge_geometry(
        &self,
        index: usize,
        icon: LayoutRect,
        metrics: UiMetrics,
    ) -> Option<(LayoutRect, Option<String>)> {
        let badge = self.destinations.get(index)?.badge.as_ref()?;
        let text = match badge {
            BadgeContent::Dot => None,
            BadgeContent::Count(0) => return None,
            BadgeContent::Count(n) if *n > self.max_badge => Some(format!("{}+", self.max_badge)),
            BadgeContent::Count(n) => Some(n.to_string()),
            BadgeContent::Text(t) => Some(t.clone()),
        };
        let right = icon.x + icon.width;
        Some(match text {
            None => (
                LayoutRect::new(right - 6.0, icon.y, BADGE_SMALL_DP, BADGE_SMALL_DP),
                None,
            ),
            Some(t) => {
                let badge = metrics.type_style(TypeRole::LabelSmall);
                let h = BADGE_LARGE_DP.max(badge.line_height);
                let w = (styled_text_width(&t, &badge) + BADGE_PADDING_DP * 2.0).max(h);
                (
                    LayoutRect::new(right - 12.0, icon.y - h + 14.0, w, h),
                    Some(t),
                )
            }
        })
    }

    /// Icons and labels.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_text(
        &self,
        geos: &[ItemGeometry],
        clip: LayoutRect,
        theme: &ThemeManager,
        active_label: Argb,
        icon_size: f32,
        label: TypeStyle,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        for (i, g) in geos.iter().enumerate() {
            let Some(d) = self.destinations.get(i) else {
                continue;
            };
            let icon = if i == self.selected {
                d.selected_icon.unwrap_or(d.icon)
            } else {
                d.icon
            };
            let c = clip.intersect(g.item);
            let icon_box = centered(g.icon, icon_size, icon_size);
            let symbol = if i == self.selected {
                d.selected_symbol.or(d.symbol)
            } else {
                d.symbol
            };
            let height = g.indicator.height;
            let color = self
                .item_content(
                    theme,
                    i,
                    height,
                    self.icon_color(s, &theme.state_layers(), i),
                )
                .to_linear_f32_rgba();
            match symbol_command(
                symbol,
                d.symbol_style,
                icon_box.x,
                icon_box.y,
                icon_size as u32,
                color,
                clip.to_array(),
            ) {
                Some(cmd) => out.push(cmd),
                None => out.push(TextDrawCommand::icon(
                    icon,
                    icon_box.x,
                    icon_box.y,
                    icon_size as u32,
                    color,
                    clip.to_array(),
                )),
            }
            if let Some((x, row)) = g.label.filter(|_| self.label_opacity > 0.01) {
                let max = label_max_width(g, x, self.rtl_labels);
                let text = iron_engine_core::text::layout::ellipsize_weighted(
                    &d.label,
                    label.size,
                    label.weight,
                    max,
                );
                out.push(styled_label_command(
                    &text,
                    x,
                    row,
                    &label,
                    with_opacity(
                        self.item_content(
                            theme,
                            i,
                            height,
                            self.label_color(s, &theme.state_layers(), i, active_label),
                        ),
                        self.label_opacity,
                    ),
                    c,
                ));
            }
        }
    }

    pub fn node(&self, id: WidgetId, rect: LayoutRect) -> AccessibleNode {
        let mut node = AccessibleNode::new(id, AccessibilityRole::Navigation, rect)
            .with_label(self.name.clone())
            .with_focusable(self.is_focusable())
            .with_focused(self.focused && !self.disabled)
            .with_disabled(self.disabled);
        node.active_descendant = self.ids.get(self.focus).copied();
        node
    }

    /// Virtual nodes with the fixed texts of locale `strings`.
    pub fn virtual_nodes_in(
        &self,
        geos: &[ItemGeometry],
        bounds: LayoutRect,
        strings: &UiStrings,
    ) -> Vec<AccessibleNode> {
        geos.iter()
            .enumerate()
            .filter_map(|(i, g)| {
                let d = self.destinations.get(i)?;
                let id = *self.ids.get(i)?;
                let description = match &d.badge {
                    None | Some(BadgeContent::Count(0)) => None,
                    Some(BadgeContent::Dot) => Some(strings.badge_new.to_string()),
                    Some(BadgeContent::Count(n)) if *n > self.max_badge => {
                        Some(format!("{}+", self.max_badge))
                    }
                    Some(BadgeContent::Count(n)) => Some(n.to_string()),
                    Some(BadgeContent::Text(t)) => Some(t.clone()),
                };
                let mut node =
                    AccessibleNode::new(id, AccessibilityRole::Button, g.item.intersect(bounds))
                        .with_label(d.label.clone())
                        .with_description(description)
                        .with_focusable(self.item_enabled(i))
                        .with_disabled(self.disabled || d.disabled);
                node.selected = Some(i == self.selected);
                Some(node)
            })
            .collect()
    }
}

/// Width available for the label that starts at `x`. In LTR the label sits
/// after the icon and extends to the right edge of the item; in RTL (label before the
/// icon) it ends at the left edge of the icon, so as not to paint
/// over it.
pub(crate) fn label_max_width(g: &ItemGeometry, x: f32, rtl: bool) -> f32 {
    // Only a label beside the icon (expanded rail, drawer) stops at it; one
    // centred below the icon (collapsed rail, bar) keeps the item width
    // (the collapsed rail cut its labels in RTL: found on the Mac, C3).
    let beside = g
        .label
        .is_some_and(|(_, row)| row.y < g.icon.y + g.icon.height && row.y + row.height > g.icon.y);
    let end = if rtl && beside && x < g.icon.x {
        g.icon.x
    } else {
        g.item.x + g.item.width
    };
    (end - x).max(1.0)
}

/// Linear interpolation of rectangles.
pub(crate) fn lerp_rect(a: LayoutRect, b: LayoutRect, t: f32) -> LayoutRect {
    let l = |x: f32, y: f32| x + (y - x) * t;
    LayoutRect::new(
        l(a.x, b.x),
        l(a.y, b.y),
        l(a.width, b.width),
        l(a.height, b.height),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrow(code: u32) -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: code,
            shift: false,
            ctrl: false,
            alt: false,
        })
    }

    #[test]
    fn rtl_label_below_the_icon_keeps_the_item_width() {
        // Collapsed rail: 80 dp item, icon centred at the top, label row below.
        let item = LayoutRect::new(0.0, 0.0, 80.0, 56.0);
        let below = ItemGeometry {
            item,
            indicator: item,
            icon: LayoutRect::new(28.0, 4.0, 24.0, 24.0),
            label: Some((6.0, LayoutRect::new(0.0, 36.0, 80.0, 16.0))),
        };
        assert_eq!(
            label_max_width(&below, 6.0, true),
            label_max_width(&below, 6.0, false)
        );
        assert_eq!(label_max_width(&below, 6.0, true), 74.0);
    }

    #[test]
    fn rtl_label_truncates_before_icon_ltr_unchanged() {
        let item = LayoutRect::new(0.0, 0.0, 300.0, 56.0);
        // RTL: icon on the right, label clamped at the start of the indicator.
        let rtl = ItemGeometry {
            item,
            indicator: item,
            icon: LayoutRect::new(260.0, 16.0, 24.0, 24.0),
            label: Some((16.0, item)),
        };
        assert_eq!(label_max_width(&rtl, 16.0, true), 244.0);
        assert!(16.0 + label_max_width(&rtl, 16.0, true) <= rtl.icon.x);
        // Label centered under the icon in LTR (bar, collapsed rail): no change.
        assert_eq!(label_max_width(&rtl, 16.0, false), 284.0);
        // LTR: up to the item's right edge.
        let ltr = ItemGeometry {
            icon: LayoutRect::new(16.0, 16.0, 24.0, 24.0),
            label: Some((52.0, item)),
            ..rtl
        };
        assert_eq!(label_max_width(&ltr, 52.0, false), 248.0);
    }

    #[test]
    fn handle_mirrored_swaps_arrows_only_in_rtl() {
        const LEFT: u32 = 37;
        const RIGHT: u32 = 39;
        let dests = || {
            (0..3)
                .map(|i| NavDestination::new(format!("d{i}"), "icon"))
                .collect::<Vec<_>>()
        };
        let mut ltr = NavCore::new("n", dests());
        ltr.focus = 1;
        ltr.handle_mirrored(&arrow(RIGHT), &[], LEFT, RIGHT, false);
        assert_eq!(ltr.focus, 2, "LTR: Right advances");
        let mut rtl = NavCore::new("n", dests());
        rtl.focus = 1;
        rtl.handle_mirrored(&arrow(RIGHT), &[], LEFT, RIGHT, true);
        assert_eq!(rtl.focus, 0, "RTL: Right goes back");
        let mut plain = NavCore::new("n", dests());
        plain.focus = 1;
        plain.handle(&arrow(RIGHT), &[], LEFT, RIGHT);
        assert_eq!(plain.focus, 2, "handle delegates with rtl = false");
    }
}
