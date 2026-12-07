//! # Material 3 Expressive button groups and split button
//!
//! `Md3ButtonGroup` (standard or connected) draws its buttons and reacts as
//! in Compose: in the standard group the pressed button grows 15% of the width
//! (`ExpandedRatio`) and the neighbors yield the space, on an Expressive spring; in the
//! connected one the buttons sit 2 dp apart, with full outer corners and small
//! inner ones, and the selected one becomes a pill. `Md3SplitButton` joins a primary
//! action and a menu button (2 dp gap, 4 dp inner corner that grows
//! to 12 dp when pressed; the menu button becomes a circle when open).
//!
//! Sizes on the `IconButtonSize` scale (32/40/56/96/136 dp). Exact Compose
//! values for the Small size (12 dp gap in the standard group, 2 dp
//! in the connected one and in the split; split paddings 16/12 and 13/13 dp; menu
//! icon 22 dp); the other sizes follow the Expressive button scale
//! and are marked as an approximation in the README.

use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::app_style::StyleSlot;
use md3_design::color::{Argb, DynamicScheme};
use md3_design::motion::SpringPreset;
use md3_design::tokens::CornerRole;
use md3_icons::Md3IconPaths;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::{TypeRole, TypeStyle, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    disabled_container_with, disabled_content_with, is_activation_key, key_code, shape,
    state_layer, styled_label_command, styled_text_width, ExpressiveSpring, InteractionFlags,
    KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT,
};
use super::group_support::{GroupEvent, GroupFocus};
use super::icon_button::IconButtonSize;
use super::rtl_support::{mirror_radii, mirror_rect, mirror_x, mirrored, spec_radii};

/// Fraction of its width a pressed button grows by in a standard group.
pub const BUTTON_GROUP_EXPANDED_RATIO: f32 = 0.15;
/// Gap between buttons of a connected group and the two halves of a split button.
pub const CONNECTED_GAP_DP: f32 = 2.0;

/// Per-size tokens of Expressive buttons, in dp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExpressiveButtonMetrics {
    /// Button height, in dp.
    pub height: f32,
    /// Horizontal padding of the button, in dp.
    pub padding: f32,
    /// Icon size, in px.
    pub icon: u32,
    /// Space between the icon and the text, in dp.
    pub icon_gap: f32,
    /// Font size, in pt.
    pub font: u32,
    /// MD3 Expressive label role for this size (XS/S LabelLarge, M TitleMedium,
    /// L HeadlineSmall, XL HeadlineLarge); `font` is its baseline size.
    pub role: TypeRole,
    /// Gap between buttons of a standard group.
    pub group_gap: f32,
    /// Inner corner of connected groups.
    pub connected_inner: CornerRole,
    /// Inner radius of the connected buttons when pressed.
    pub connected_inner_pressed: CornerRole,
    /// Square (selected) and pressed corners of standard groups.
    pub square: CornerRole,
    /// Radius of the pressed state.
    pub pressed: CornerRole,
}

/// Expressive button metrics for the given size.
pub fn expressive_button_metrics(size: IconButtonSize) -> ExpressiveButtonMetrics {
    use CornerRole::{
        ExtraLarge as XL, ExtraSmall as XS, Large as L, LargeIncreased as LI, Medium as M,
        Small as S,
    };
    // (height, padding, icon, icon gap, font, group gap, inner, inner pressed, square, pressed)
    let (height, padding, icon, icon_gap, font, group_gap, inner, inner_pressed, square, pressed) =
        match size {
            IconButtonSize::ExtraSmall => (32.0, 12.0, 20, 4.0, 14, 18.0, XS, XS, M, S),
            IconButtonSize::Small => (40.0, 16.0, 20, 8.0, 14, 12.0, S, XS, M, S),
            IconButtonSize::Medium => (56.0, 24.0, 24, 8.0, 16, 8.0, S, XS, L, M),
            IconButtonSize::Large => (96.0, 48.0, 32, 12.0, 24, 8.0, L, S, XL, L),
            IconButtonSize::ExtraLarge => (136.0, 64.0, 40, 16.0, 32, 8.0, LI, M, XL, L),
        };
    ExpressiveButtonMetrics {
        height,
        padding,
        icon,
        icon_gap,
        font,
        role: match size {
            IconButtonSize::ExtraSmall | IconButtonSize::Small => TypeRole::LabelLarge,
            IconButtonSize::Medium => TypeRole::TitleMedium,
            IconButtonSize::Large => TypeRole::HeadlineSmall,
            IconButtonSize::ExtraLarge => TypeRole::HeadlineLarge,
        },
        group_gap,
        connected_inner: inner,
        connected_inner_pressed: inner_pressed,
        square,
        pressed,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Visual variant of the button group.
pub enum ButtonGroupVariant {
    /// Separate round buttons; the pressed one widens.
    #[default]
    Standard,
    /// Buttons joined by a 2 dp gap with small inner corners.
    Connected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Selection mode of the button group.
pub enum ButtonGroupSelection {
    /// Plain actions (`on_click`).
    #[default]
    None,
    /// At most one selected; selecting another moves the selection.
    Single,
    /// Each button toggles independently.
    Multi,
}

#[derive(Debug, Clone, PartialEq)]
/// Button group item.
pub struct ButtonGroupItem {
    /// Item label, if any.
    pub label: Option<String>,
    /// Item icon, if any.
    pub icon: Option<&'static str>,
    /// Accessible name of the item.
    pub accessible_name: String,
}

impl ButtonGroupItem {
    /// Creates a text-only item.
    pub fn text(label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            accessible_name: label.clone(),
            label: Some(label),
            icon: None,
        }
    }

    /// Icon-only button; `accessible_name` is required.
    pub fn icon(icon: &'static str, accessible_name: impl Into<String>) -> Self {
        Self {
            label: None,
            icon: Some(icon),
            accessible_name: accessible_name.into(),
        }
    }

    /// Sets the icon of the item.
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
}

type IndexCallback = Rc<dyn Fn(usize)>;
type SelectionCallback = Rc<dyn Fn(&[usize])>;

/// Button group. One focus stop: arrows/Home/End move between buttons and
/// Enter/Space activates the focused one.
pub struct Md3ButtonGroup {
    /// The motion policy last taken from the layout engine.
    motion_seen: iron_engine_core::core::animation::MotionPolicySeen,
    /// Id of the group.
    pub id: WidgetId,
    // What the group draws is private and changed through setters
    // that mark it, so its paint is retained.
    name: String,
    variant: ButtonGroupVariant,
    selection: ButtonGroupSelection,
    size: IconButtonSize,
    disabled: bool,
    items: Vec<ButtonGroupItem>,
    selected: Vec<bool>,
    item_ids: Vec<WidgetId>,
    expansion: Vec<ExpressiveSpring>,
    /// Focus, hover and press shared with `Md3SegmentedButton`.
    nav: GroupFocus,
    on_click: Option<IndexCallback>,
    on_change: Option<SelectionCallback>,
    metrics: UiMetrics,
    /// Shape changes on selection (M3 Expressive); default off.
    expressive_selection: bool,
    /// Retained layout (a single node; selection and interaction are paint).
    retained: Retained,
    /// The last `tick` reported a spring still moving.
    animating: bool,
    /// The natural widths of the buttons for a size and the metrics
    /// (the items never change after construction). Every pointer move,
    /// paint and focus ring shaped every label again.
    natural_memo: std::cell::RefCell<Option<NaturalWidths>>,
}

/// Natural widths of a button group, with what they were measured for.
type NaturalWidths = (IconButtonSize, UiMetrics, Vec<f32>);

impl std::fmt::Debug for Md3ButtonGroup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ButtonGroup")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("variant", &self.variant)
            .field("selection", &self.selection)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

impl Md3ButtonGroup {
    /// Creates a button group with the given items.
    pub fn new(
        name: impl Into<String>,
        items: Vec<ButtonGroupItem>,
        variant: ButtonGroupVariant,
    ) -> Self {
        let n = items.len();
        Self {
            motion_seen: Default::default(),
            id: WidgetId::next(),
            name: name.into(),
            variant,
            selection: ButtonGroupSelection::None,
            size: IconButtonSize::Small,
            disabled: false,
            selected: vec![false; n],
            item_ids: (0..n).map(|_| WidgetId::next()).collect(),
            expansion: (0..n)
                .map(|_| ExpressiveSpring::new(0.0, SpringPreset::FastSpatial, 0.001))
                .collect(),
            items,
            nav: GroupFocus::default(),
            on_click: None,
            on_change: None,
            metrics: UiMetrics::default(),
            expressive_selection: false,
            retained: Retained::new(),
            animating: false,
            natural_memo: Default::default(),
        }
    }

    with_id_builder!();

    /// What the layout reads (the key of the retained node).
    fn layout_sig(&self) -> u64 {
        ((self.variant as u64) << 8) | self.size as u64
    }

    /// Name of the group.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A new accessible name (not painted).
    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.name != name {
            self.name = name;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Visual variant of the group.
    pub fn variant(&self) -> ButtonGroupVariant {
        self.variant
    }

    /// A new visual variant (lays the group out again: the gap changes).
    pub fn set_variant(&mut self, variant: ButtonGroupVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Selection mode of the group.
    pub fn selection(&self) -> ButtonGroupSelection {
        self.selection
    }

    /// A new selection mode (repaints). `None` clears the selection and
    /// `Single` keeps only the first selected item.
    pub fn set_selection(&mut self, selection: ButtonGroupSelection) {
        if self.selection != selection {
            let kept = self.selected_indices();
            self.selection = selection;
            self.set_selected_indices(&kept);
        }
    }

    /// Size of the buttons.
    pub fn size(&self) -> IconButtonSize {
        self.size
    }

    /// A new size of the buttons (lays the group out again).
    pub fn set_size(&mut self, size: IconButtonSize) {
        if self.size != size {
            self.size = size;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Whether the group is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Disables or enables the group (repaints it).
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Turns on the official M3 expressive selection: on selecting, the shape changes
    /// (round -> square). Default
    /// off: the shape stays fixed and the selected item is indicated by color only.
    pub fn with_expressive_selection(mut self, on: bool) -> Self {
        self.expressive_selection = on;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Sets the selection mode.
    pub fn with_selection(mut self, selection: ButtonGroupSelection) -> Self {
        self.selection = selection;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        if selection == ButtonGroupSelection::None {
            self.selected.iter_mut().for_each(|s| *s = false);
        }
        self
    }

    /// Sets the size of the buttons.
    pub fn with_size(mut self, size: IconButtonSize) -> Self {
        self.size = size;
        self.retained.mark(Dirty::ALL);
        self
    }

    with_disabled_builder!(
        /// Sets whether the group is disabled.
        field disabled, mark Dirty::PAINT | Dirty::TEXT
    );

    /// Initial selection (ignored without a selection mode).
    pub fn with_selected(mut self, indices: &[usize]) -> Self {
        self.set_selected_indices(indices);
        self
    }

    /// Sets the callback called when an item is clicked.
    pub fn with_on_click(mut self, callback: impl Fn(usize) + 'static) -> Self {
        self.on_click = Some(Rc::new(callback));
        self
    }

    /// Sets the callback called when the selection changes.
    pub fn with_on_change(mut self, callback: impl Fn(&[usize]) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Programmatic selection; does not invoke callbacks.
    pub fn set_selected_indices(&mut self, indices: &[usize]) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self.selected.iter_mut().for_each(|s| *s = false);
        let limit = match self.selection {
            ButtonGroupSelection::None => 0,
            ButtonGroupSelection::Single => 1,
            ButtonGroupSelection::Multi => usize::MAX,
        };
        for &i in indices
            .iter()
            .filter(|i| **i < self.items.len())
            .take(limit)
        {
            if let Some(s) = self.selected.get_mut(i) {
                *s = true;
            }
        }
    }

    /// Whether item `i` is selected (out of range counts as not).
    fn is_selected(&self, i: usize) -> bool {
        self.selected.get(i).copied().unwrap_or(false)
    }

    /// Indices of the selected items.
    pub fn selected_indices(&self) -> Vec<usize> {
        self.selected
            .iter()
            .enumerate()
            .filter(|(_, s)| **s)
            .map(|(i, _)| i)
            .collect()
    }

    /// Items of the group.
    pub fn items(&self) -> &[ButtonGroupItem] {
        &self.items
    }

    /// Ids of the group items.
    pub fn item_ids(&self) -> &[WidgetId] {
        &self.item_ids
    }

    /// Index of the item with focus.
    pub fn focus_index(&self) -> usize {
        self.nav.focus_index
    }

    /// Button metrics used by the group.
    pub fn button_metrics(&self) -> ExpressiveButtonMetrics {
        expressive_button_metrics(self.size)
    }

    fn gap(&self) -> f32 {
        match self.variant {
            ButtonGroupVariant::Standard => self.button_metrics().group_gap,
            ButtonGroupVariant::Connected => CONNECTED_GAP_DP,
        }
    }

    fn font(&self) -> TypeStyle {
        self.metrics.type_style(self.button_metrics().role)
    }

    /// Natural width of each button (padding, icon, gap and label).
    pub fn natural_widths(&self) -> Vec<f32> {
        if let Ok(memo) = self.natural_memo.try_borrow() {
            if let Some((size, metrics, widths)) = memo.as_ref() {
                if *size == self.size && *metrics == self.metrics {
                    return widths.clone();
                }
            }
        }
        let widths = self.measure_natural_widths();
        if let Ok(mut memo) = self.natural_memo.try_borrow_mut() {
            *memo = Some((self.size, self.metrics, widths.clone()));
        }
        widths
    }

    fn measure_natural_widths(&self) -> Vec<f32> {
        let m = self.button_metrics();
        self.items
            .iter()
            .map(|item| {
                let icon = item.icon.map_or(0.0, |_| m.icon as f32);
                let label = item
                    .label
                    .as_ref()
                    .map_or(0.0, |l| styled_text_width(l, &self.font()));
                let gap = if icon > 0.0 && label > 0.0 {
                    m.icon_gap
                } else {
                    0.0
                };
                let padding = if label > 0.0 {
                    m.padding * 2.0
                } else {
                    (m.height - icon).max(0.0)
                };
                (padding + icon + gap + label)
                    .max(self.metrics.components().touch_target.min(m.height))
            })
            .collect()
    }

    fn natural_width(&self) -> f32 {
        let widths = self.natural_widths();
        widths.iter().sum::<f32>() + self.gap() * widths.len().saturating_sub(1) as f32
    }

    /// Current button rectangles (the pressed one widened in standard groups).
    pub fn button_rects(&self, rect: LayoutRect) -> Vec<LayoutRect> {
        let mut widths = self.natural_widths();
        let n = widths.len();
        if self.variant == ButtonGroupVariant::Standard {
            let base = widths.clone();
            for i in 0..n {
                let Some(expansion) = self.expansion.get(i) else {
                    continue;
                };
                let e = expansion.value();
                if e.abs() < 1e-4 {
                    continue;
                }
                let Some(&base_w) = base.get(i) else {
                    continue;
                };
                let grow = base_w * BUTTON_GROUP_EXPANDED_RATIO * e;
                if let Some(w) = widths.get_mut(i) {
                    *w += grow;
                }
                let neighbours: Vec<usize> = [i.checked_sub(1), (i + 1 < n).then_some(i + 1)]
                    .into_iter()
                    .flatten()
                    .collect();
                if neighbours.is_empty() {
                    continue;
                }
                let share = grow / neighbours.len() as f32;
                for j in neighbours {
                    if let Some(w) = widths.get_mut(j) {
                        *w -= share;
                    }
                }
            }
        }
        let total = widths.iter().sum::<f32>() + self.gap() * n.saturating_sub(1) as f32;
        let scale = if total > rect.width && total > 0.0 {
            rect.width / total
        } else {
            1.0
        };
        let height = self.button_metrics().height;
        let y = rect.y + (rect.height - height) * 0.5;
        let mut x = rect.x;
        let rects = widths
            .into_iter()
            .map(|w| {
                let r = LayoutRect::new(x, y, (w * scale).max(1.0), height);
                x += (w + self.gap()) * scale;
                r
            })
            .collect();
        // In RTL button 0 is the rightmost (hit testing, paint and
        // accessibility all read these rectangles).
        mirrored(rects, rect, self.nav.rtl)
    }

    fn index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        self.button_rects(rect).iter().position(|r| {
            let touch = LayoutRect::new(r.x, rect.y, r.width, rect.height);
            touch.contains_point(x, y)
        })
    }

    /// Corners `[tl, tr, br, bl]` of button `i`: `None` is the radius of the
    /// `ButtonGroup` slot, `Some` a role of the corner scale.
    fn corner_spec(&self, i: usize) -> [Option<CornerRole>; 4] {
        let m = self.button_metrics();
        // Pressing changes the shape only in expressive mode (like selecting).
        let pressed = self.nav.pressed == Some(i) && !self.disabled && self.expressive_selection;
        match self.variant {
            ButtonGroupVariant::Standard => {
                let r = if pressed {
                    Some(m.pressed)
                } else if self.is_selected(i) && self.expressive_selection {
                    Some(m.square)
                } else {
                    None
                };
                [r; 4]
            }
            ButtonGroupVariant::Connected => {
                if self.is_selected(i) && self.expressive_selection {
                    return [None; 4];
                }
                let inner = Some(if pressed {
                    m.connected_inner_pressed
                } else {
                    m.connected_inner
                });
                let last = self.items.len().saturating_sub(1);
                let start = if i == 0 { None } else { inner };
                let end = if i == last { None } else { inner };
                // In RTL the start side is the right one.
                mirror_radii([start, end, end, start], self.nav.rtl)
            }
        }
    }

    /// Corner radii `[tl, tr, br, bl]` of button `i`, from the theme.
    pub fn corner_radii(&self, i: usize, height: f32, theme: &ThemeManager) -> [f32; 4] {
        spec_radii(theme, StyleSlot::ButtonGroup, height, self.corner_spec(i))
    }

    fn colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        selected: bool,
    ) -> (Argb, Argb) {
        if self.disabled {
            return (
                disabled_container_with(s.on_surface, levels),
                disabled_content_with(s.on_surface, levels),
            );
        }
        match (self.selection, selected) {
            (ButtonGroupSelection::None, _) => (s.secondary_container, s.on_secondary_container),
            (_, true) => (s.primary, s.on_primary),
            // style-variant: button group variant colors
            (_, false) => (s.surface_container, s.on_surface_variant),
        }
    }

    fn activate(&mut self, index: usize) -> EventResponse {
        if index >= self.items.len() || self.disabled {
            return EventResponse::Ignored;
        }
        self.nav.focus_index = index;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        let changed = match self.selection {
            ButtonGroupSelection::None => false,
            ButtonGroupSelection::Single => {
                let was = self.is_selected(index);
                self.selected.iter_mut().for_each(|s| *s = false);
                if let Some(s) = self.selected.get_mut(index) {
                    *s = !was;
                }
                true
            }
            ButtonGroupSelection::Multi => {
                if let Some(s) = self.selected.get_mut(index) {
                    *s = !*s;
                }
                true
            }
        };
        if let Some(cb) = &self.on_click {
            cb(index);
        }
        if changed {
            if let Some(cb) = &self.on_change {
                cb(&self.selected_indices());
            }
        }
        EventResponse::Consumed
    }
}

impl Widget for Md3ButtonGroup {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.is_clean()
    }
    /// Idle when no spring is moving; hover/press/focus mark the widget.
    fn tick_idle(&self) -> bool {
        !self.animating && !self.retained.flags().needs_tick()
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.nav.rtl = ctx.is_rtl();
        // Only a change of the engine's policy is applied here.
        if let Some(reduced) = self.motion_seen.take_change(engine.reduced_motion) {
            self.set_reduced_motion(reduced);
        }
        // The widened button takes its growth from its neighbours, so the
        // total width (and the layout) never changes while pressed.
        let width = self.natural_width();
        let height = self
            .button_metrics()
            .height
            .max(self.metrics.components().touch_target);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.max_width = CssValue::Percent(100.0);
        style.flex_shrink = 0.0;
        let key = self.layout_sig();
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let i = self.nav.focus_index;
        match self.button_rects(rect).get(i) {
            Some(&r) => iron_engine_core::core::widget::FocusRing::slot_corners(
                theme,
                r,
                StyleSlot::ButtonGroup,
                self.corner_spec(i),
            ),
            None => iron_engine_core::core::widget::FocusRing::Own,
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        for (i, r) in self.button_rects(rect).into_iter().enumerate() {
            let (container, content) = self.colors(s, &theme.state_layers(), self.is_selected(i));
            let mut p = shape(
                r,
                clip,
                self.corner_radii(i, r.height, theme),
                container,
                Argb::TRANSPARENT,
                0.0,
            );
            let opacity = InteractionFlags {
                hovered: self.nav.hovered == Some(i),
                pressed: self.nav.pressed == Some(i),
                focused: self.nav.focused && self.nav.focus_index == i,
            }
            .opacity_with(self.disabled, &theme.state_layers());
            p.state_color = state_layer(content, opacity);
            out.push(p);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let m = self.button_metrics();
        let font = self.font();
        for (i, r) in self.button_rects(rect).into_iter().enumerate() {
            let Some(item) = self.items.get(i) else {
                continue;
            };
            let (_, content) = self.colors(s, &theme.state_layers(), self.is_selected(i));
            let icon_w = item.icon.map_or(0.0, |_| m.icon as f32);
            let label = item.label.as_ref().map(|l| {
                // The gap exists only next to an icon, as in `natural_widths`.
                let icon_gap = if icon_w > 0.0 { m.icon_gap } else { 0.0 };
                let room = (r.width - m.padding * 2.0 - icon_w - icon_gap).max(1.0);
                iron_engine_core::text::layout::ellipsize_weighted(l, font.size, font.weight, room)
            });
            let label_w = label.as_ref().map_or(0.0, |l| styled_text_width(l, &font));
            let gap = if icon_w > 0.0 && label_w > 0.0 {
                m.icon_gap
            } else {
                0.0
            };
            let start = r.x + ((r.width - icon_w - gap - label_w) * 0.5).max(0.0);
            let c = clip.intersect(r);
            // In RTL the icon follows the label (it stays at the start side).
            let content_box = LayoutRect::new(start, r.y, icon_w + gap + label_w, r.height);
            let rtl = self.nav.rtl;
            if let Some(icon) = item.icon {
                let at = mirror_rect(
                    LayoutRect::new(start, r.y, icon_w, r.height),
                    content_box,
                    rtl,
                );
                out.push(TextDrawCommand::icon(
                    icon,
                    at.x,
                    r.y + (r.height - m.icon as f32) * 0.5,
                    m.icon,
                    content.to_linear_f32_rgba(),
                    c.to_array(),
                ));
            }
            if let Some(label) = label {
                let label_x = mirror_rect(
                    LayoutRect::new(start + icon_w + gap, r.y, label_w, r.height),
                    content_box,
                    rtl,
                )
                .x;
                out.push(styled_label_command(&label, label_x, r, &font, content, c));
            }
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let hit = self.index_at(rect, event.client_x, event.client_y);
        let response =
            match self
                .nav
                .handle(event, hit, &self.item_ids, self.items.len(), self.disabled)
            {
                GroupEvent::Done(response) => response,
                GroupEvent::Activate(i) => self.activate(i),
            };
        // Hover, press, focus and selection changes all answer something other than Ignored.
        if !matches!(response, EventResponse::Ignored) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled && !self.items.is_empty()
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.retained.mark(Dirty::PAINT);
        for spring in &mut self.expansion {
            spring.set_reduced_motion(reduced);
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        let standard = self.variant == ButtonGroupVariant::Standard;
        let mut active = false;
        for (i, spring) in self.expansion.iter_mut().enumerate() {
            let target = if standard && self.nav.pressed == Some(i) && !self.disabled {
                1.0
            } else {
                0.0
            };
            spring.set_target(target);
            active |= spring.tick(dt);
        }
        self.animating = active;
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let role = match self.selection {
            ButtonGroupSelection::Single => AccessibilityRole::RadioGroup,
            _ => AccessibilityRole::Toolbar,
        };
        let node = self
            .nav
            .root_node(
                self.id,
                role,
                rect,
                &self.name,
                self.disabled,
                &self.item_ids,
            )
            .with_focusable(self.is_focusable());
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let rects = self.button_rects(rect);
        self.items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let id = self.item_ids.get(i).copied()?;
                let rect = rects.get(i).copied()?;
                let role = match self.selection {
                    ButtonGroupSelection::Single => AccessibilityRole::RadioButton,
                    _ => AccessibilityRole::Button,
                };
                let mut node = AccessibleNode::new(id, role, rect)
                    .with_label(item.accessible_name.clone())
                    .with_position(i + 1, self.items.len())
                    .with_focusable(!self.disabled)
                    .with_disabled(self.disabled);
                match self.selection {
                    ButtonGroupSelection::None => {}
                    ButtonGroupSelection::Single => node = node.with_selected(self.is_selected(i)),
                    ButtonGroupSelection::Multi => node = node.with_toggled(self.is_selected(i)),
                }
                Some(node)
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Visual variant of the split button.
pub enum SplitButtonVariant {
    #[default]
    /// Filled button.
    Filled,
    /// Tonal button.
    Tonal,
    /// Outlined button.
    Outlined,
    /// Elevated button.
    Elevated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Part of the split button.
pub enum SplitButtonPart {
    /// Primary part, which fires the action.
    Leading,
    /// Part that opens the menu.
    Trailing,
}

/// Split button: leading action and trailing menu toggle. One focus stop;
/// Left/Right move between the halves, Enter/Space activates.
pub struct Md3SplitButton {
    /// Widget identifier.
    pub id: WidgetId,
    // What the button draws is private and changed through setters
    // that mark it, so its paint is retained.
    label: String,
    icon: Option<&'static str>,
    menu_name: String,
    variant: SplitButtonVariant,
    size: IconButtonSize,
    disabled: bool,
    expanded: bool,
    focus: SplitButtonPart,
    focused: bool,
    hovered: Option<SplitButtonPart>,
    pressed: Option<SplitButtonPart>,
    leading_id: WidgetId,
    trailing_id: WidgetId,
    on_click: Option<Rc<dyn Fn()>>,
    on_menu: Option<Rc<dyn Fn(bool)>>,
    metrics: UiMetrics,
    /// Text direction of the last layout: mirrors Left/Right.
    rtl: bool,
    /// Shape changes on press and when the menu opens (M3 Expressive); default off.
    expressive_selection: bool,
    /// Retained layout (a single node; state is paint).
    retained: Retained,
}

impl std::fmt::Debug for Md3SplitButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SplitButton")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("variant", &self.variant)
            .field("expanded", &self.expanded)
            .finish_non_exhaustive()
    }
}

impl Md3SplitButton {
    /// `menu_name` is the accessible name of the trailing menu button.
    pub fn new(label: impl Into<String>, menu_name: impl Into<String>) -> Self {
        Self {
            id: WidgetId::next(),
            label: label.into(),
            icon: None,
            menu_name: menu_name.into(),
            variant: SplitButtonVariant::Filled,
            size: IconButtonSize::Small,
            disabled: false,
            expanded: false,
            focus: SplitButtonPart::Leading,
            focused: false,
            hovered: None,
            pressed: None,
            leading_id: WidgetId::next(),
            trailing_id: WidgetId::next(),
            on_click: None,
            on_menu: None,
            metrics: UiMetrics::default(),
            rtl: false,
            expressive_selection: false,
            retained: Retained::new(),
        }
    }

    with_id_builder!();

    /// Label of the primary button.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// A new label of the primary button (lays the button out again).
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if self.label != label {
            self.label = label;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Icon of the primary button, if any.
    pub fn icon(&self) -> Option<&'static str> {
        self.icon
    }

    /// A new icon of the primary button, or none (lays the button out again).
    pub fn set_icon(&mut self, icon: Option<&'static str>) {
        if self.icon != icon {
            self.icon = icon;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Accessible name of the menu.
    pub fn menu_name(&self) -> &str {
        &self.menu_name
    }

    /// A new accessible name of the menu button (not painted).
    pub fn set_menu_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.menu_name != name {
            self.menu_name = name;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Visual variant of the button.
    pub fn variant(&self) -> SplitButtonVariant {
        self.variant
    }

    /// A new visual variant (repaints the button).
    pub fn set_variant(&mut self, variant: SplitButtonVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Size of the button.
    pub fn size(&self) -> IconButtonSize {
        self.size
    }

    /// A new size (lays the button out again).
    pub fn set_size(&mut self, size: IconButtonSize) {
        if self.size != size {
            self.size = size;
            self.retained.mark(Dirty::ALL);
        }
    }

    /// Whether the button is disabled.
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    /// Disables or enables the button (repaints it).
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// What the layout reads (the key of the retained node).
    fn layout_sig(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.label.hash(&mut hasher);
        self.icon.is_some().hash(&mut hasher);
        (self.size as u8).hash(&mut hasher);
        hasher.finish()
    }

    /// Turns on the official M3 expressive shape: the inner corner changes on
    /// press and the menu button becomes a circle when open. Default
    /// off: the shape stays fixed.
    pub fn with_expressive_selection(mut self, on: bool) -> Self {
        self.expressive_selection = on;
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self
    }

    /// Sets the icon of the primary button.
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.set_icon(Some(icon));
        self
    }

    /// Sets the visual variant.
    pub fn with_variant(mut self, variant: SplitButtonVariant) -> Self {
        self.set_variant(variant);
        self
    }

    /// Sets the size of the buttons.
    pub fn with_size(mut self, size: IconButtonSize) -> Self {
        self.set_size(size);
        self
    }

    with_disabled_builder!(
        /// Sets whether the button is disabled.
        field disabled, mark Dirty::PAINT | Dirty::TEXT
    );

    /// Leading action.
    pub fn with_on_click(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(callback));
        self
    }

    /// Trailing button; receives the new expanded state.
    pub fn with_on_menu_toggle(mut self, callback: impl Fn(bool) + 'static) -> Self {
        self.on_menu = Some(Rc::new(callback));
        self
    }

    /// Programmatic (for example when the menu closes); no callback.
    pub fn set_expanded(&mut self, expanded: bool) {
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        self.expanded = expanded;
    }

    /// Whether the menu is expanded.
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// Part of the button that has focus.
    pub fn focused_part(&self) -> SplitButtonPart {
        self.focus
    }

    /// Semantic ids of the leading and trailing buttons.
    pub fn part_ids(&self) -> (WidgetId, WidgetId) {
        (self.leading_id, self.trailing_id)
    }

    fn m(&self) -> ExpressiveButtonMetrics {
        expressive_button_metrics(self.size)
    }

    /// (leading start padding, leading end padding, trailing icon, trailing padding, inner, inner pressed)
    fn split_tokens(&self) -> (f32, f32, u32, f32, CornerRole, CornerRole) {
        use CornerRole::{
            ExtraSmall as XS, Large as L, LargeIncreased as LI, Medium as M, Small as S,
        };
        match self.size {
            IconButtonSize::ExtraSmall => (12.0, 10.0, 22, 13.0, XS, S),
            IconButtonSize::Small => (16.0, 12.0, 22, 13.0, XS, M),
            IconButtonSize::Medium => (24.0, 24.0, 26, 15.0, XS, M),
            IconButtonSize::Large => (48.0, 48.0, 38, 29.0, S, L),
            IconButtonSize::ExtraLarge => (64.0, 64.0, 50, 43.0, M, LI),
        }
    }

    fn trailing_width(&self) -> f32 {
        let (_, _, icon, pad, _, _) = self.split_tokens();
        (icon as f32 + pad * 2.0).max(self.metrics.components().touch_target)
    }

    fn leading_width(&self) -> f32 {
        let m = self.m();
        let (start, end, _, _, _, _) = self.split_tokens();
        let icon = self.icon.map_or(0.0, |_| m.icon as f32 + m.icon_gap);
        (start + end + icon + styled_text_width(&self.label, &self.metrics.type_style(m.role)))
            .max(self.metrics.components().touch_target)
    }

    /// (leading, trailing) container rectangles. The leading segment is
    /// at the start edge, the right in RTL.
    pub fn part_rects(&self, rect: LayoutRect) -> (LayoutRect, LayoutRect) {
        let h = self.m().height;
        let y = rect.y + (rect.height - h) * 0.5;
        let trailing = self.trailing_width();
        let leading = (rect.width - trailing - CONNECTED_GAP_DP).max(1.0);
        (
            mirror_rect(LayoutRect::new(rect.x, y, leading, h), rect, self.rtl),
            mirror_rect(
                LayoutRect::new(rect.x + leading + CONNECTED_GAP_DP, y, trailing, h),
                rect,
                self.rtl,
            ),
        )
    }

    fn part_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<SplitButtonPart> {
        let (l, t) = self.part_rects(rect);
        let tall = |r: LayoutRect| LayoutRect::new(r.x, rect.y, r.width, rect.height);
        if tall(l).contains_point(x, y) {
            Some(SplitButtonPart::Leading)
        } else if tall(t).contains_point(x, y) {
            Some(SplitButtonPart::Trailing)
        } else {
            None
        }
    }

    /// Corners of a part `[tl, tr, br, bl]`: `None` is the radius of the
    /// `SplitButton` slot (outer), `Some` a role (the connected inner corners).
    fn corner_spec(&self, part: SplitButtonPart) -> [Option<CornerRole>; 4] {
        let (_, _, _, _, inner, inner_pressed) = self.split_tokens();
        let inner = Some(
            if self.pressed == Some(part) && !self.disabled && self.expressive_selection {
                inner_pressed
            } else {
                inner
            },
        );
        let spec = match part {
            SplitButtonPart::Leading => [None, inner, inner, None],
            SplitButtonPart::Trailing if self.expanded && self.expressive_selection => [None; 4],
            SplitButtonPart::Trailing => [inner, None, None, inner],
        };
        mirror_radii(spec, self.rtl)
    }

    /// Corner radii of a part `[tl, tr, br, bl]`: the outer corners are the
    /// slot's, the connected ones inner (left and right swap in RTL).
    pub fn corner_radii(&self, part: SplitButtonPart, theme: &ThemeManager) -> [f32; 4] {
        let height = self.m().height;
        spec_radii(
            theme,
            StyleSlot::SplitButton,
            height,
            self.corner_spec(part),
        )
    }

    fn colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
    ) -> (Argb, Argb, Argb) {
        if self.disabled {
            let container = match self.variant {
                SplitButtonVariant::Outlined => Argb::TRANSPARENT,
                _ => disabled_container_with(s.on_surface, levels),
            };
            let outline = if self.variant == SplitButtonVariant::Outlined {
                disabled_container_with(s.on_surface, levels)
            } else {
                Argb::TRANSPARENT
            };
            return (
                container,
                disabled_content_with(s.on_surface, levels),
                outline,
            );
        }
        match self.variant {
            SplitButtonVariant::Filled => (s.primary, s.on_primary, Argb::TRANSPARENT),
            SplitButtonVariant::Tonal => (
                s.secondary_container,
                s.on_secondary_container,
                Argb::TRANSPARENT,
            ),
            SplitButtonVariant::Outlined => {
                // style-variant: button group variant colors
                (Argb::TRANSPARENT, s.on_surface_variant, s.outline_variant)
            }
            // style-variant: button group variant colors
            SplitButtonVariant::Elevated => (s.surface_container_low, s.primary, Argb::TRANSPARENT),
        }
    }

    fn trigger(&mut self, part: SplitButtonPart) -> EventResponse {
        if self.disabled {
            return EventResponse::Ignored;
        }
        self.focus = part;
        match part {
            SplitButtonPart::Leading => {
                if let Some(cb) = &self.on_click {
                    cb();
                }
            }
            SplitButtonPart::Trailing => {
                self.expanded = !self.expanded;
                if let Some(cb) = &self.on_menu {
                    cb(self.expanded);
                }
            }
        }
        EventResponse::Consumed
    }
}

impl Md3SplitButton {
    /// Pointer, focus and key handling of the two halves.
    fn handle_split_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let part = self.part_at(rect, event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Blur => {
                self.focused = false;
                self.pressed = None;
                self.hovered = None;
                return EventResponse::Handled;
            }
            _ if self.disabled => return EventResponse::Ignored,
            DomEventKind::Focus => {
                self.focused = true;
                return EventResponse::Handled;
            }
            _ => {}
        }
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.hovered, part);
                if previous != part {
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
            DomEventKind::PointerDown { .. } if part.is_some() => {
                self.pressed = part;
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
            DomEventKind::Click => match part {
                Some(p) => self.trigger(p),
                None => EventResponse::Ignored,
            },
            DomEventKind::AccessibilityItem { target, activate } => {
                let part = if target == self.leading_id {
                    SplitButtonPart::Leading
                } else if target == self.trailing_id {
                    SplitButtonPart::Trailing
                } else {
                    return EventResponse::Ignored;
                };
                if activate {
                    self.trigger(part)
                } else {
                    self.focus = part;
                    EventResponse::Handled
                }
            }
            _ if is_activation_key(event) => self.trigger(self.focus),
            _ => match key_code(event) {
                Some(KEY_HOME) => {
                    self.focus = SplitButtonPart::Leading;
                    EventResponse::Consumed
                }
                Some(KEY_END) => {
                    self.focus = SplitButtonPart::Trailing;
                    EventResponse::Consumed
                }
                Some(KEY_LEFT) => {
                    self.focus = if self.rtl {
                        SplitButtonPart::Trailing
                    } else {
                        SplitButtonPart::Leading
                    };
                    EventResponse::Consumed
                }
                Some(KEY_RIGHT) => {
                    self.focus = if self.rtl {
                        SplitButtonPart::Leading
                    } else {
                        SplitButtonPart::Trailing
                    };
                    EventResponse::Consumed
                }
                _ => EventResponse::Ignored,
            },
        }
    }
}

impl Widget for Md3SplitButton {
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
        !self.retained.flags().needs_tick()
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        // The segments are mirrored in paint, so a direction change
        // repaints.
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        let width = self.leading_width() + CONNECTED_GAP_DP + self.trailing_width();
        let height = self.m().height.max(self.metrics.components().touch_target);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.max_width = CssValue::Percent(100.0);
        style.flex_shrink = 0.0;
        let key = self.layout_sig();
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let (container, content, outline) = self.colors(theme.scheme(), &theme.state_layers());
        let (l, t) = self.part_rects(rect);
        for (part, r) in [
            (SplitButtonPart::Leading, l),
            (SplitButtonPart::Trailing, t),
        ] {
            let mut p = shape(
                r,
                clip,
                self.corner_radii(part, theme),
                container,
                outline,
                1.0,
            );
            if self.variant == SplitButtonVariant::Elevated && !self.disabled {
                // style-variant: button group variant colors
                p = p.with_elevation(md3_design::tokens::Elevation::Level1);
            }
            let opacity = InteractionFlags {
                hovered: self.hovered == Some(part),
                pressed: self.pressed == Some(part),
                focused: self.focused && self.focus == part,
            }
            .opacity_with(self.disabled, &theme.state_layers());
            p.state_color = state_layer(content, opacity);
            out.push(p);
        }
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let (_, content, _) = self.colors(theme.scheme(), &theme.state_layers());
        let m = self.m();
        let (start, end, trailing_icon, _, _, _) = self.split_tokens();
        let (l, t) = self.part_rects(rect);
        let font = self.metrics.type_style(m.role);
        // Laid out from the left of the leading segment; in RTL the
        // icon and the label are reflected inside it (the icon on the right).
        let mut x = l.x + start;
        if let Some(icon) = self.icon {
            let icon_x = if self.rtl {
                mirror_x(x, l, true) - m.icon as f32
            } else {
                x
            };
            out.push(TextDrawCommand::icon(
                icon,
                icon_x,
                l.y + (l.height - m.icon as f32) * 0.5,
                m.icon,
                content.to_linear_f32_rgba(),
                clip.intersect(l).to_array(),
            ));
            x += m.icon as f32 + m.icon_gap;
        }
        let label = iron_engine_core::text::layout::ellipsize_weighted(
            &self.label,
            font.size,
            font.weight,
            (l.x + l.width - end - x).max(1.0),
        );
        let label_x = if self.rtl {
            mirror_x(x, l, true) - styled_text_width(&label, &font)
        } else {
            x
        };
        out.push(styled_label_command(
            &label,
            label_x,
            l,
            &font,
            content,
            clip.intersect(l),
        ));
        // The chevron flips when the menu is open (Compose rotates it 180°).
        let chevron = if self.expanded {
            Md3IconPaths::ARROW_DROP_UP
        } else {
            Md3IconPaths::ARROW_DROP_DOWN
        };
        out.push(TextDrawCommand::icon(
            chevron,
            t.x + (t.width - trailing_icon as f32) * 0.5,
            t.y + (t.height - trailing_icon as f32) * 0.5,
            trailing_icon,
            content.to_linear_f32_rgba(),
            clip.intersect(t).to_array(),
        ));
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let response = self.handle_split_event(event, rect);
        // Hover, press, focus and expansion changes all answer something other than Ignored.
        if !matches!(response, EventResponse::Ignored) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The focused part is painted as its own container with `corner_radii`.
        let (leading, trailing) = self.part_rects(rect);
        let part_rect = match self.focus {
            SplitButtonPart::Leading => leading,
            SplitButtonPart::Trailing => trailing,
        };
        iron_engine_core::core::widget::FocusRing::slot_corners(
            theme,
            part_rect,
            StyleSlot::SplitButton,
            self.corner_spec(self.focus),
        )
    }

    fn tick(&mut self, _dt: f32) -> bool {
        false
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
            .with_label(self.label.clone())
            .with_focusable(!self.disabled)
            .with_focused(self.focused && !self.disabled)
            .with_disabled(self.disabled);
        node.active_descendant = Some(match self.focus {
            SplitButtonPart::Leading => self.leading_id,
            SplitButtonPart::Trailing => self.trailing_id,
        });
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let (l, t) = self.part_rects(rect);
        vec![
            AccessibleNode::new(self.leading_id, AccessibilityRole::Button, l)
                .with_label(self.label.clone())
                .with_focusable(!self.disabled)
                .with_disabled(self.disabled),
            AccessibleNode::new(self.trailing_id, AccessibilityRole::Button, t)
                .with_label(self.menu_name.clone())
                .with_expanded(self.expanded)
                .with_focusable(!self.disabled)
                .with_disabled(self.disabled),
        ]
    }
}
