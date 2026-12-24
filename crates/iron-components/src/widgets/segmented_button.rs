//! # Material 3 segmented button
//!
//! Single or multiple selection, 2 to 5 segments of equal width, outlined
//! container with a connected shape (only the first and last segments have
//! rounded corners) and a check icon on the selected segment.

use std::rc::Rc;

use iron_controls::widget_kit::index_selection::{self, SelectIndexError};
use iron_controls::widget_kit::ripple::RippleTarget;
use iron_controls::widget_kit::state_fade::{ItemFade, StateMix};
use iron_controls::widget_kit::style::{OwnLook, StyleOverride, VariantMode};
use iron_engine_core::layout::NodeId;
use iron_engine_core::locale::{fill, Locale, UiStrings};
use md3_design::app_style::{InteractionState, StyleSlot};
use md3_design::color::{Argb, DynamicScheme};
use md3_design::tokens::{CornerRole, Elevation};
use md3_icons::Md3IconPaths;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, Retained};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{EventResponse, TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::expressive_support::{
    disabled_container_with, disabled_content_with, shape, state_layer, styled_label_command,
    styled_text_width, InteractionFlags,
};
use super::group_support::{GroupEvent, GroupFocus};
use super::rtl_support::{mirror_radii, mirror_rect, mirror_x, spec_radii};

type SelectionCallback = Rc<dyn Fn(&[usize])>;

const ICON: u32 = 18;
/// Side padding left in a segment narrower than its label wants, in dp: the
/// label takes the rest before it is cut.
const SQUEEZED_PADDING: f32 = 4.0;
/// Minimum number of segments accepted by the segmented button.
pub const SEGMENTED_BUTTON_MIN_SEGMENTS: usize = 2;
/// Maximum number of segments accepted by the segmented button.
pub const SEGMENTED_BUTTON_MAX_SEGMENTS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Selection mode: one option at a time or several.
pub enum SegmentedButtonMode {
    #[default]
    /// Allows only one selected segment.
    Single,
    /// Allows several selected segments.
    Multi,
}

#[derive(Debug, Clone, PartialEq)]
/// Button segment, with a label and an optional icon.
pub struct SegmentedButtonSegment {
    /// Label of the segment.
    pub label: String,
    /// Shown while unselected; the selected segment shows the check icon.
    pub icon: Option<&'static str>,
}

impl SegmentedButtonSegment {
    /// Creates a segment with the given label.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
        }
    }

    /// Sets the icon of the segment (builder).
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
}

/// Segmented button. One focus stop: arrows move between segments, Enter or
/// Space toggles the focused one. `on_change` receives the selected indices
/// once per user change.
pub struct Md3SegmentedButton {
    metrics: iron_engine_core::core::metrics::UiMetrics,
    /// Widget id of the segmented button.
    pub id: WidgetId,
    // What the group draws is private and changed through setters
    // that mark it, so its paint is retained.
    name: String,
    mode: SegmentedButtonMode,
    disabled: bool,
    segments: Vec<SegmentedButtonSegment>,
    selected: Vec<bool>,
    segment_ids: Vec<WidgetId>,
    /// Focus, hover and press shared with `Md3ButtonGroup`.
    nav: GroupFocus,
    on_change: Option<SelectionCallback>,
    /// The selection's source, written back on a user change.
    selected_bind: Option<iron_engine_core::core::prop::Bind<Vec<usize>>>,
    /// Per-instance state styles over the theme's `SegmentedButton` slot,
    /// for every segment.
    style: StyleOverride,
    /// Style of each segment's interaction state; the fade follows the
    /// segment that is hovered, pressed or focused.
    items_fade: ItemFade<usize>,
    /// MD3 press ripple, on the segment that was pressed.
    ripple: iron_controls::widget_kit::ripple::ItemRipple<usize>,
    /// The error and the required flag of the whole group.
    status: iron_controls::widget_kit::field_status::FieldStatus,
    /// Retained layout and scheduler.
    retained: Retained,
}

impl std::fmt::Debug for Md3SegmentedButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3SegmentedButton")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("mode", &self.mode)
            .field("segments", &self.segments)
            .field("selected", &self.selected)
            .field("focus_index", &self.nav.focus_index)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

/// [`Md3SegmentedButton::new`] with a segment count Material 3 does not
/// allow (fewer than [`SEGMENTED_BUTTON_MIN_SEGMENTS`] or more than
/// [`SEGMENTED_BUTTON_MAX_SEGMENTS`]): no button was made.
/// ```
/// use iron_components::widgets::{
///     Md3SegmentedButton, SegmentedButtonError, SegmentedButtonMode, SegmentedButtonSegment,
/// };
///
/// let one = vec![SegmentedButtonSegment::new("Day")];
/// assert_eq!(
///     Md3SegmentedButton::new("View", one, SegmentedButtonMode::Single).err(),
///     Some(SegmentedButtonError { segments: 1 })
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SegmentedButtonError {
    /// How many segments were given.
    pub segments: usize,
}

impl SegmentedButtonError {
    /// The fault in the language of `locale` (`segmented_count_template`).
    pub fn to_string_in(&self, locale: Locale) -> String {
        fill(
            UiStrings::of(locale).segmented_count_template,
            &[
                &SEGMENTED_BUTTON_MIN_SEGMENTS.to_string(),
                &SEGMENTED_BUTTON_MAX_SEGMENTS.to_string(),
                &self.segments.to_string(),
            ],
        )
    }
}

impl std::fmt::Display for SegmentedButtonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_string_in(Locale::default()))
    }
}

impl std::error::Error for SegmentedButtonError {}

impl Md3SegmentedButton {
    /// `name` is the accessible name of the whole group. Material 3 allows
    /// 2 to 5 segments; another count is a [`SegmentedButtonError`].
    pub fn new(
        name: impl Into<String>,
        segments: Vec<SegmentedButtonSegment>,
        mode: SegmentedButtonMode,
    ) -> Result<Self, SegmentedButtonError> {
        if !(SEGMENTED_BUTTON_MIN_SEGMENTS..=SEGMENTED_BUTTON_MAX_SEGMENTS)
            .contains(&segments.len())
        {
            return Err(SegmentedButtonError {
                segments: segments.len(),
            });
        }
        Ok(Self {
            metrics: Default::default(),
            id: WidgetId::next(),
            name: name.into(),
            mode,
            disabled: false,
            selected: vec![false; segments.len()],
            segment_ids: segments.iter().map(|_| WidgetId::next()).collect(),
            segments,
            nav: GroupFocus::default(),
            on_change: None,
            selected_bind: None,
            style: StyleOverride::NONE,
            items_fade: ItemFade::default(),
            ripple: Default::default(),
            status: iron_controls::widget_kit::field_status::FieldStatus::new(),
            retained: Retained::new(),
        })
    }

    with_id_builder!();
    iron_controls::style_override_builders!();
    // The group has no line under it: the message reaches assistive
    // technology and the app's own text; the outline shows the error.
    iron_controls::field_status_builders!(field status, retained retained, no_supporting);

    /// The interaction state the style of segment `index` follows.
    fn segment_state(&self, index: usize) -> InteractionState {
        self.status.state(self.nav.item_state(
            index,
            self.disabled,
            InteractionState::REST.selected(self.is_selected(index)),
        ))
    }

    /// What the theme and the instance set for the state of segment `index`,
    /// `height` dp tall.
    fn segment_mix(&self, theme: &ThemeManager, index: usize, height: f32) -> StateMix {
        self.items_fade.mix(
            theme,
            StyleSlot::SegmentedButton,
            &self.style,
            height,
            index,
            || self.segment_state(index),
        )
    }

    /// The selected indices: fixed indices or a signal the segmented button follows
    /// (the same builder as `Md3Select`, `Md3List`, `Md3ButtonGroup` and
    /// `Md3SegmentedButton`). Each user change writes the new indices back
    /// into a writable signal (two-way), before `on_change` runs.
    /// Single-select mode keeps only the first index.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_selected_indices(
        mut self,
        selected: impl Into<iron_engine_core::core::prop::Prop<Vec<usize>>>,
    ) -> Self {
        let (initial, bind) = selected.into().into_parts();
        self.apply_bound_indices(&initial);
        self.selected_bind = bind.map(|b| {
            b.marking(
                self.retained.handle(),
                Dirty::PAINT | Dirty::TEXT | Dirty::TICK,
            )
        });
        self
    }

    /// Programmatic selection (empty clears it); single-select mode keeps
    /// only the first index. The keyboard focus moves to the first selected
    /// segment. Does not invoke `on_change` nor write a bound signal.
    ///
    /// One index with no segment refuses the whole call and leaves the
    /// selection as it was, the same rule as `Md3Select`, `Md3List` and
    /// `Md3ButtonGroup`.
    pub fn set_selected_indices(&mut self, indices: &[usize]) -> Result<(), SelectIndexError> {
        let limit = self.selection_limit();
        index_selection::select_flags(&mut self.selected, indices, limit)?;
        self.selection_changed();
        Ok(())
    }

    /// Applies indices a bound signal brought; indices with no segment are
    /// skipped.
    fn apply_bound_indices(&mut self, indices: &[usize]) {
        let limit = self.selection_limit();
        index_selection::apply_flags(&mut self.selected, indices, limit);
        self.selection_changed();
    }

    /// How many segments the mode keeps.
    fn selection_limit(&self) -> usize {
        match self.mode {
            SegmentedButtonMode::Single => 1,
            SegmentedButtonMode::Multi => usize::MAX,
        }
    }

    /// After a new set of indices: focus on the first selected segment.
    fn selection_changed(&mut self) {
        self.nav.focus_index = self.selected_indices().first().copied().unwrap_or(0);
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
    }

    with_disabled_builder!(
        /// Sets whether the group is disabled (builder).
        field disabled, mark Dirty::PAINT | Dirty::TEXT
    );

    /// Accessible name of the group.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A new accessible name of the group (not painted).
    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.name != name {
            self.name = name;
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Selection mode of the group.
    pub fn mode(&self) -> SegmentedButtonMode {
        self.mode
    }

    /// A new selection mode. Going to single selection keeps only the first
    /// selected segment (repaints).
    pub fn set_mode(&mut self, mode: SegmentedButtonMode) {
        if self.mode != mode {
            self.mode = mode;
            if mode == SegmentedButtonMode::Single {
                let mut seen = false;
                for slot in &mut self.selected {
                    *slot = *slot && !seen;
                    seen |= *slot;
                }
            }
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
    }

    /// Indicates whether the group is disabled.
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

    /// Sets the callback called with the selected indices (builder).
    pub fn with_on_change(mut self, callback: impl Fn(&[usize]) + 'static) -> Self {
        self.on_change = Some(Rc::new(callback));
        self
    }

    /// Segments of the group.
    pub fn segments(&self) -> &[SegmentedButtonSegment] {
        &self.segments
    }

    /// Widget ids of each segment.
    pub fn segment_ids(&self) -> &[WidgetId] {
        &self.segment_ids
    }

    /// Indices of the selected segments.
    pub fn selected_indices(&self) -> Vec<usize> {
        self.selected
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.then_some(i))
            .collect()
    }

    /// Indicates whether the segment at index `index` is selected.
    pub fn is_selected(&self, index: usize) -> bool {
        self.selected.get(index).copied().unwrap_or(false)
    }

    /// Index of the segment with keyboard focus.
    pub fn focus_index(&self) -> usize {
        self.nav.focus_index
    }

    /// Selects or clears the one segment at `index`, leaving the others
    /// (in single-select mode, selecting it clears the others). Does not
    /// invoke `on_change` nor write a bound signal. An index with no segment
    /// is a [`SelectIndexError`] and changes nothing. To set the whole
    /// selection at once, use
    /// [`set_selected_indices`](Self::set_selected_indices).
    /// ```
    /// use iron_components::widgets::{
    ///     Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment, SelectIndexError,
    /// };
    ///
    /// let segments = ["Day", "Week", "Month"].map(SegmentedButtonSegment::new).to_vec();
    /// let mut b = Md3SegmentedButton::new("View", segments, SegmentedButtonMode::Multi)?;
    /// b.set_segment_selected(0, true)?;
    /// b.set_segment_selected(2, true)?;
    /// assert_eq!(b.selected_indices(), vec![0, 2]);
    /// assert_eq!(
    ///     b.set_segment_selected(3, true),
    ///     Err(SelectIndexError { index: 3, len: 3 })
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_segment_selected(
        &mut self,
        index: usize,
        selected: bool,
    ) -> Result<(), SelectIndexError> {
        index_selection::check_indices(&[index], self.selected.len())?;
        self.toggle_segment(index, selected);
        Ok(())
    }

    /// Sets segment `index` (already checked) without telling anyone.
    fn toggle_segment(&mut self, index: usize, selected: bool) {
        if self.mode == SegmentedButtonMode::Single && selected {
            self.selected.iter_mut().for_each(|s| *s = false);
        }
        if let Some(slot) = self.selected.get_mut(index) {
            *slot = selected;
        }
        self.retained.mark(Dirty::PAINT);
    }

    /// Height of the group container, in dp.
    pub fn container_height(&self) -> f32 {
        self.metrics
            .row_height(self.metrics.components().control.button_height, 20.0, 10.0)
    }

    /// Outlined container, vertically centered in the 48 dp touch target.
    pub fn container_rect(&self, rect: LayoutRect) -> LayoutRect {
        let h = self.container_height().min(rect.height);
        LayoutRect::new(rect.x, rect.y + (rect.height - h) * 0.5, rect.width, h)
    }

    /// Painted bounds of segment `index`: its rect, overlapping the shared
    /// 1 dp border with the previous segment (on its left in LTR, on its
    /// right in RTL).
    fn segment_bounds(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        let seg = self.ltr_segment_rect(rect, index);
        let bounds = if index == 0 {
            seg
        } else {
            LayoutRect::new(seg.x - 1.0, seg.y, seg.width + 1.0, seg.height)
        };
        mirror_rect(bounds, self.container_rect(rect), self.nav.rtl)
    }

    /// Equal-width segment inside the container, laid out from the left.
    fn ltr_segment_rect(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        let c = self.container_rect(rect);
        let w = c.width / self.segments.len().max(1) as f32;
        LayoutRect::new(c.x + w * index as f32, c.y, w, c.height)
    }

    /// Rectangle of the segment at index `index`, computed from `rect`.
    /// In RTL segment 0 is the rightmost (hit testing, paint and the
    /// accessibility tree all read this rectangle).
    pub fn segment_rect(&self, rect: LayoutRect, index: usize) -> LayoutRect {
        mirror_rect(
            self.ltr_segment_rect(rect, index),
            self.container_rect(rect),
            self.nav.rtl,
        )
    }

    fn index_at(&self, rect: LayoutRect, x: f32, y: f32) -> Option<usize> {
        if !rect.contains_point(x, y) {
            return None;
        }
        let c = self.container_rect(rect);
        let w = c.width / self.segments.len().max(1) as f32;
        // The LTR geometry, read at the point reflected for RTL.
        let x = mirror_x(x, c, self.nav.rtl);
        (w > 0.0).then(|| (((x - c.x) / w).floor().max(0.0) as usize).min(self.segments.len() - 1))
    }

    /// Outer corners are the slot's; the joined ones are square.
    fn corner_spec(&self, index: usize) -> [Option<CornerRole>; 4] {
        let square = Some(CornerRole::None);
        let first = if index == 0 { None } else { square };
        let last = if index + 1 == self.segments.len() {
            None
        } else {
            square
        };
        mirror_radii([first, last, last, first], self.nav.rtl)
    }

    /// Corner radii `[tl, tr, br, bl]` of segment `index`, from the theme.
    pub fn corner_radii(&self, index: usize, height: f32, theme: &ThemeManager) -> [f32; 4] {
        spec_radii(
            theme,
            StyleSlot::SegmentedButton,
            height,
            self.corner_spec(index),
        )
    }

    fn colors(
        &self,
        s: &DynamicScheme,
        levels: &md3_design::tokens::StateLayerOpacity,
        selected: bool,
    ) -> (Argb, Argb, Argb) {
        // (container, content, outline)
        let colors = if self.disabled {
            (
                if selected {
                    disabled_container_with(s.on_surface, levels)
                } else {
                    Argb::TRANSPARENT
                },
                disabled_content_with(s.on_surface, levels),
                disabled_container_with(s.on_surface, levels),
            )
        } else if selected {
            // style-variant: segmented button variant colors
            (s.secondary_container, s.on_secondary_container, s.outline)
        } else {
            // style-variant: segmented button variant colors
            (Argb::TRANSPARENT, s.on_surface, s.outline)
        };
        if self.status.is_invalid() && !self.disabled {
            return (colors.0, colors.1, s.error);
        }
        colors
    }

    fn activate(&mut self, index: usize) -> EventResponse {
        if index >= self.segments.len() {
            return EventResponse::Ignored;
        }
        self.nav.focus_index = index;
        let changed = match self.mode {
            SegmentedButtonMode::Single if self.selected.get(index).copied().unwrap_or(false) => {
                false
            }
            SegmentedButtonMode::Single => {
                self.toggle_segment(index, true);
                true
            }
            SegmentedButtonMode::Multi => {
                if let Some(slot) = self.selected.get_mut(index) {
                    *slot = !*slot;
                }
                true
            }
        };
        if changed {
            iron_controls::widget_kit::feedback::selection();
            let selected = self.selected_indices();
            if let Some(bind) = &self.selected_bind {
                bind.write(selected.clone());
            }
            if let Some(cb) = &self.on_change {
                cb(&selected);
            }
        }
        EventResponse::Consumed
    }

    fn natural_segment_width(&self) -> f32 {
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        self.segments
            .iter()
            .map(|s| {
                self.metrics.components().segmented.padding * 2.0
                    + ICON as f32
                    + self.metrics.components().segmented.icon_gap
                    + styled_text_width(&s.label, &style)
            })
            .fold(self.metrics.components().touch_target, f32::max)
    }
}

impl Widget for Md3SegmentedButton {
    fn ignores_position(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.status.set_wake(&wake);
        iron_engine_core::core::prop::Bind::wake(self.selected_bind.as_ref(), &wake);
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.nav.rtl = ctx.is_rtl();
        self.status.sync();
        if self
            .items_fade
            .sync(StyleSlot::SegmentedButton, &self.style, ctx)
            | self.ripple.sync(ctx, &self.style)
        {
            self.retained.mark(Dirty::PAINT);
        }
        let width = self.natural_segment_width() * self.segments.len() as f32;
        let height = self
            .container_height()
            .max(self.metrics.components().touch_target);
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Dp(width))
            .with_height(CssValue::Dp(height));
        style.min_height = CssValue::Dp(height);
        style.max_width = CssValue::Percent(100.0);
        style.flex_shrink = 0.0;
        // No children: the style (width, height) and the context are all the inputs.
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
        let i = self.nav.focus_index;
        if i >= self.segments.len() {
            return iron_engine_core::core::widget::FocusRing::Own;
        }
        iron_engine_core::core::widget::FocusRing::slot_corners(
            theme,
            self.segment_bounds(rect, i),
            StyleSlot::SegmentedButton,
            self.corner_spec(i),
        )
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        for i in 0..self.segments.len() {
            let seg = self.segment_rect(rect, i);
            let bounds = self.segment_bounds(rect, i);
            let selected = self.selected.get(i).copied().unwrap_or(false);
            let (container, content, outline) = self.colors(s, &theme.state_layers(), selected);
            let mix = self.segment_mix(theme, i, seg.height);
            let look = OwnLook {
                fill: container,
                border: Some((outline, 1.0)),
                elevation: Elevation::Level0,
                radii: self.corner_radii(i, seg.height, theme),
                content,
            }
            .styled(
                theme,
                StyleSlot::SegmentedButton,
                &self.style,
                VariantMode::of(self.disabled, selected),
                seg.height,
                &mix,
            );
            let (outline, width) = look.border.unwrap_or((Argb::TRANSPARENT, 0.0));
            let mut p = shape(bounds, clip, look.radii, look.fill, outline, width);
            if look.elevation != Elevation::Level0 {
                p = p.with_elevation(look.elevation);
            }
            let opacity = InteractionFlags {
                hovered: self.nav.hovered == Some(i),
                pressed: self.nav.pressed == Some(i),
                focused: self.nav.focused && self.nav.focus_index == i,
            }
            .opacity_with(self.disabled, &theme.state_layers());
            p.state_color = state_layer(mix.layer_color(look.content), mix.layer_opacity(opacity));
            let wave = self
                .ripple
                .paint(theme, i, &mut p, seg, mix.layer_color(look.content));
            out.push(p);
            out.extend(wave);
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
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        for (i, segment) in self.segments.iter().enumerate() {
            let seg = self.segment_rect(rect, i);
            let selected = self.selected.get(i).copied().unwrap_or(false);
            let (_, content, _) = self.colors(s, &theme.state_layers(), selected);
            let content = self.segment_mix(theme, i, seg.height).content(content);
            let padding = self
                .metrics
                .components()
                .segmented
                .padding
                .min(SQUEEZED_PADDING);
            let available = (seg.width - padding * 2.0).max(0.0);
            let with_icon = ICON as f32 + self.metrics.components().segmented.icon_gap;
            // Without room for both, the label stays whole and the icon goes:
            // the fill still tells the selected segment.
            let icon = if selected {
                Some(Md3IconPaths::CHECK)
            } else {
                segment.icon
            }
            .filter(|_| {
                segment.label.is_empty()
                    || styled_text_width(&segment.label, &style) + with_icon <= available
            });
            let icon_space = if icon.is_some() { with_icon } else { 0.0 };
            let label = iron_engine_core::text::layout::ellipsize_weighted(
                &segment.label,
                style.size,
                style.weight,
                (available - icon_space).max(1.0),
            );
            let label_w = styled_text_width(&label, &style);
            let content_w = icon_space + label_w;
            let start = seg.x + ((seg.width - content_w) * 0.5).max(padding.min(seg.width * 0.5));
            let clip_seg = clip.intersect(seg);
            // In RTL the icon follows the label (it stays at the start side).
            let content_box = LayoutRect::new(start, seg.y, content_w, seg.height);
            let rtl = self.nav.rtl;
            if let Some(icon) = icon {
                let at = mirror_rect(
                    LayoutRect::new(start, seg.y, ICON as f32, seg.height),
                    content_box,
                    rtl,
                );
                out.push(TextDrawCommand::icon(
                    icon,
                    at.x,
                    seg.y + (seg.height - ICON as f32) * 0.5,
                    ICON,
                    content.to_linear_f32_rgba(),
                    clip_seg.to_array(),
                ));
            }
            let label_x = mirror_rect(
                LayoutRect::new(start + icon_space, seg.y, label_w, seg.height),
                content_box,
                rtl,
            )
            .x;
            out.push(styled_label_command(
                &label, label_x, seg, &style, content, clip_seg,
            ));
        }
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        // Focus, hover and press change the paint, activation the
        // selection; an ignored event (a move over the same segment) marks
        // nothing.
        let response = {
            let hit = self.index_at(rect, event.client_x, event.client_y);
            let item = match self.ripple.target(event, self.disabled) {
                RippleTarget::None => None,
                RippleTarget::Pointed => hit,
                RippleTarget::Focused => {
                    Some(self.nav.focus_index).filter(|i| *i < self.segments.len())
                }
            }
            .map(|i| (i, self.segment_rect(rect, i)));
            if self.ripple.track(event, item) {
                self.retained.mark(Dirty::PAINT);
            }
            match self.nav.handle(
                event,
                hit,
                &self.segment_ids,
                self.segments.len(),
                self.disabled,
            ) {
                GroupEvent::Done(response) => response,
                GroupEvent::Activate(i) => self.activate(i),
            }
        };
        if response != EventResponse::Ignored {
            self.retained.mark(Dirty::PAINT);
        }
        response
    }

    fn is_focusable(&self) -> bool {
        !self.disabled
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.items_fade.set_reduced_motion(reduced);
        self.ripple.set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        let bound = self
            .selected_bind
            .as_ref()
            .and_then(iron_engine_core::core::prop::Bind::take);
        if let Some(indices) = &bound {
            self.apply_bound_indices(indices);
        }
        let hot = if self.items_fade.is_styled() {
            self.nav
                .hot(self.disabled)
                .map(|i| (i, self.segment_state(i)))
        } else {
            None
        };
        let fading = self.items_fade.tick(|| hot, dt);
        let wave = self.ripple.tick(dt);
        if fading || wave.repaint {
            self.retained.mark(Dirty::PAINT);
        }
        let status = self.status.sync();
        if status {
            self.retained
                .mark(iron_controls::widget_kit::field_status::STATUS_DIRTY);
        }
        bound.is_some() || fading || status || wave.more
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        // Single selection is a radio group; multiple is a toolbar
        // of toggle buttons (WAI-ARIA pattern for segmented buttons).
        let role = match self.mode {
            SegmentedButtonMode::Single => AccessibilityRole::RadioGroup,
            SegmentedButtonMode::Multi => AccessibilityRole::Toolbar,
        };
        let node = self
            .nav
            .root_node(
                self.id,
                role,
                rect,
                &self.name,
                self.disabled,
                &self.segment_ids,
            )
            .with_focusable(!self.disabled);
        Some(self.status.annotate(node))
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let role = match self.mode {
            SegmentedButtonMode::Single => AccessibilityRole::RadioButton,
            SegmentedButtonMode::Multi => AccessibilityRole::CheckBox,
        };
        self.segments
            .iter()
            .enumerate()
            .filter_map(|(i, segment)| {
                let id = *self.segment_ids.get(i)?;
                let selected = self.selected.get(i).copied().unwrap_or(false);
                let mut node = AccessibleNode::new(id, role, self.segment_rect(rect, i))
                    // The state is in `toggled`/`selected` (the reader
                    // speaks it in its own language); no English value.
                    .with_label(segment.label.clone())
                    .with_toggled(selected)
                    .with_position(i + 1, self.segments.len())
                    .with_focusable(!self.disabled)
                    .with_disabled(self.disabled);
                node.selected = Some(selected);
                Some(node)
            })
            .collect()
    }
}
