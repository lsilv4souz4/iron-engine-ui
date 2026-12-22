//! # Avatar and avatar group
//!
//! [`Md3Avatar`] identifies a person or an item: initials, icon or image.
//!
//! * **Sizes** ([`AvatarSize`]): `Xs` 24, `Sm` 32, `Md` 40 (default), `Lg`
//!   56 and `Xl` 72 dp, each with its own typographic role for the initials.
//! * **Shape** ([`AvatarShape`]): circle (`ShapeCorner::Full`) or
//!   rounded (`ShapeCorner::Medium`, 12 dp; `Small` below 40 dp).
//! * **Initials**: the color comes from a stable hash (FNV-1a) of the name mapped to an
//!   HCT hue: container at tone 90 (light) or 30 (dark), text at tone 10 or
//!   90 of the same hue, always with contrast >= 7:1. The same name always has the
//!   same color, in any process or platform.
//! * **Icon**: `secondary_container` / `on_secondary_container`.
//! * **Image**: a child [`Md3Image`] (decorative, clipped by the shape), with
//!   its asynchronous decoding; until the image arrives, the
//!   placeholder with the label's initials (or the surface) is shown.
//! * **Badge** (`with_badge`): the same drawing as [`Md3BadgedBox`] (dot or
//!   `error` pill) at the top-right corner, on the top layer; the badge
//!   text goes into the node description.
//! * **Accessibility**: `Image` role with the label (`with_label`, or the name
//!   of the initials); `decorative()` creates no node.
//!
//! [`Md3AvatarGroup`] overlaps the avatars (25 % of the size), each with a
//! `surface` ring, and with `with_max(n)` shows the first `n` and a "+k" chip
//! with the rest. `Group` node with label "n people" (all of them, including the
//! hidden ones). Neither animates: `tick` only forwards to the image child.
//!
//! [`Md3BadgedBox`]: super::badge::Md3BadgedBox

use std::sync::Arc;

use iron_engine_core::layout::NodeId;
use md3_design::color::{Argb, Hct};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{TextDrawCommand, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::shape::CornerSides;
use md3_design::tokens::shape::ShapeCorner;

use super::badge::BadgeContent;
use super::image::{Fit, ImageSource, Md3Image};
use crate::widget_kit::expressive_support::{shape, styled_text_width};

/// Avatar size scale (dp).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AvatarSize {
    /// Extra-small avatar, 24 dp.
    Xs,
    /// Small avatar, 32 dp.
    Sm,
    #[default]
    /// Medium avatar, 40 dp (default).
    Md,
    /// Large avatar, 56 dp.
    Lg,
    /// Extra-large avatar, 72 dp.
    Xl,
}

impl AvatarSize {
    /// Side in dp.
    pub fn dp(self) -> f32 {
        match self {
            Self::Xs => 24.0,
            Self::Sm => 32.0,
            Self::Md => 40.0,
            Self::Lg => 56.0,
            Self::Xl => 72.0,
        }
    }

    /// Type role of the initials.
    pub fn type_role(self) -> TypeRole {
        match self {
            Self::Xs => TypeRole::LabelSmall,
            Self::Sm => TypeRole::LabelMedium,
            Self::Md => TypeRole::TitleMedium,
            Self::Lg => TypeRole::TitleLarge,
            Self::Xl => TypeRole::HeadlineSmall,
        }
    }

    /// Icon size in px.
    fn icon(self) -> u32 {
        (self.dp() * 0.6).round() as u32
    }
}

/// Avatar outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AvatarShape {
    #[default]
    /// Circle.
    Circle,
    /// Rounded rectangle.
    Rounded,
}

impl AvatarShape {
    /// Shape token for an avatar of `size`.
    pub fn corner(self, size: AvatarSize) -> ShapeCorner {
        match self {
            Self::Circle => ShapeCorner::Full,
            Self::Rounded if size.dp() < 40.0 => ShapeCorner::Small,
            Self::Rounded => ShapeCorner::Medium,
        }
    }
}

/// What the avatar shows.
#[derive(Debug, Clone)]
pub enum AvatarContent {
    /// A name (or ready initials): shows up to two initials.
    Initials(String),
    /// Vector icon path.
    Icon(&'static str),
    /// Raster image (decoded off the UI thread by [`Md3Image`]).
    Image(ImageSource),
}

/// Up to two uppercase initials of `name` (first and last word).
pub fn initials_of(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = |w: &str| {
        w.chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>())
    };
    match words.as_slice() {
        [] => String::new(),
        [one] if one.chars().count() <= 2 => one.to_uppercase(),
        [one] => first(one).unwrap_or_default(),
        [a, .., b] => format!(
            "{}{}",
            first(a).unwrap_or_default(),
            first(b).unwrap_or_default()
        ),
    }
}

/// Stable hue (0..360) of a name: FNV-1a over the trimmed, lowercased UTF-8.
pub fn name_hue(name: &str) -> f64 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.trim().to_lowercase().bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    f64::from(h % 360)
}

/// (container, text) colors of the initials avatar for `name`.
pub fn initials_colors(name: &str, dark: bool) -> (Argb, Argb) {
    let hue = name_hue(name);
    let (bg, fg) = if dark { (30.0, 90.0) } else { (90.0, 10.0) };
    (
        Hct::from_hct(hue, 36.0, bg).argb(),
        Hct::from_hct(hue, 36.0, fg).argb(),
    )
}

/// Avatar role inside a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Single,
    /// Inside a group: painted with a `surface` ring.
    Grouped,
    /// The "+k" chip of a group.
    Counter,
}

/// Avatar with initials, icon or image.
#[derive(Debug)]
pub struct Md3Avatar {
    /// Widget identifier.
    pub id: WidgetId,
    content: AvatarContent,
    size: AvatarSize,
    shape: AvatarShape,
    label: Option<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    decorative: bool,
    badge: Option<BadgeContent>,
    role: Role,
    /// The image child (only for [`AvatarContent::Image`]).
    image: Vec<Box<dyn Widget>>,
    metrics: UiMetrics,
    strings: &'static UiStrings,
    /// Negative margin set by a group (overlap).
    margin_left: f32,
    /// Retained layout of the container (the image is a retained child or not).
    retained: RetainedContainer,
}

impl Md3Avatar {
    /// Creates an avatar with the given content.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(content: AvatarContent) -> Self {
        let mut avatar = Self {
            id: WidgetId::next(),
            content,
            size: AvatarSize::default(),
            shape: AvatarShape::default(),
            label: None,
            label_bind: None,
            decorative: false,
            badge: None,
            role: Role::Single,
            image: Vec::new(),
            metrics: UiMetrics::default(),
            strings: UiStrings::of(Locale::default()),
            margin_left: 0.0,
            retained: RetainedContainer::new(),
        };
        avatar.rebuild_image();
        avatar
    }

    with_id_builder!();

    /// Initials of a name (convenience for `new(AvatarContent::Initials)`).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn initials(name: impl Into<String>) -> Self {
        Self::new(AvatarContent::Initials(name.into()))
    }

    /// Sets the size of the avatar.
    pub fn with_size(mut self, size: AvatarSize) -> Self {
        self.size = size;
        self.rebuild_image();
        self
    }

    /// Sets the shape of the avatar.
    pub fn with_shape(mut self, shape: AvatarShape) -> Self {
        self.shape = shape;
        self.rebuild_image();
        self
    }

    /// Accessible name (default: the name of the initials): a fixed text or
    /// a signal the avatar follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// No accessibility node (the avatar repeats text shown next to it).
    pub fn decorative(mut self) -> Self {
        self.decorative = true;
        self
    }

    /// Badge at the top-end corner (dot, count or short text).
    pub fn with_badge(mut self, badge: BadgeContent) -> Self {
        self.badge = Some(badge);
        self
    }

    /// Size of the avatar.
    pub fn size(&self) -> AvatarSize {
        self.size
    }

    /// Content shown by the avatar.
    pub fn content(&self) -> &AvatarContent {
        &self.content
    }

    /// Accessible name, if any.
    pub fn label(&self) -> Option<String> {
        if let Some(l) = &self.label {
            return Some(l.clone());
        }
        match &self.content {
            AvatarContent::Initials(name) => Some(name.clone()),
            _ => None,
        }
    }

    /// Initials painted (empty for icon avatars; for images, the placeholder).
    pub fn initials_text(&self) -> String {
        match (&self.content, self.role) {
            (AvatarContent::Initials(name), Role::Counter) => name.clone(),
            (AvatarContent::Initials(name), _) => initials_of(name),
            (AvatarContent::Image(_), _) => {
                self.label.as_deref().map(initials_of).unwrap_or_default()
            }
            (AvatarContent::Icon(_), _) => String::new(),
        }
    }

    /// (container, content) colors in `theme`.
    pub fn colors(&self, theme: &ThemeManager) -> (Argb, Argb) {
        let s = theme.scheme();
        match (&self.content, self.role) {
            (_, Role::Counter) => (s.surface_container_highest, s.on_surface_variant),
            (AvatarContent::Initials(name), _) => initials_colors(name, s.is_dark),
            (AvatarContent::Icon(_), _) => (s.secondary_container, s.on_secondary_container),
            (AvatarContent::Image(_), _) => match &self.label {
                Some(l) => initials_colors(l, s.is_dark),
                None => (s.surface_container_highest, s.on_surface_variant),
            },
        }
    }

    /// The image child, for [`AvatarContent::Image`].
    pub fn image(&self) -> Option<&Md3Image> {
        self.image
            .first()
            .and_then(|w| w.as_any().downcast_ref::<Md3Image>())
    }

    fn rebuild_image(&mut self) {
        self.image.clear();
        if let AvatarContent::Image(source) = &self.content {
            let side = self.size.dp();
            self.image.push(Box::new(
                Md3Image::new(source.clone())
                    .with_fit(Fit::Cover)
                    .with_size(side, side)
                    .with_shape(self.shape.corner(self.size))
                    .decorative(),
            ));
        }
    }

    fn radius(&self, theme: &ThemeManager) -> f32 {
        theme
            .tokens()
            .shape
            .radii(
                self.shape.corner(self.size),
                CornerSides::All,
                self.size.dp(),
            )
            .to_array()[0]
    }

    fn badge_text(&self) -> Option<String> {
        match self.badge.as_ref()? {
            BadgeContent::Dot | BadgeContent::Count(0) => None,
            BadgeContent::Count(n) if *n > 99 => Some("99+".into()),
            BadgeContent::Count(n) => Some(n.to_string()),
            BadgeContent::Text(t) => Some(t.clone()),
        }
    }

    /// Badge rectangle for the avatar at `rect`.
    pub fn badge_rect(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if matches!(self.badge, None | Some(BadgeContent::Count(0))) {
            return None;
        }
        let right = rect.x + rect.width;
        let sizes = self.metrics.components().badge;
        Some(match self.badge_text() {
            None => LayoutRect::new(right - sizes.small, rect.y, sizes.small, sizes.small),
            Some(text) => {
                let style = self.metrics.type_style(TypeRole::LabelSmall);
                let h = sizes.large.max(style.line_height);
                let w = (styled_text_width(&text, &style) + sizes.padding * 2.0).max(h);
                LayoutRect::new(right - w * 0.5, rect.y - h * 0.25, w, h)
            }
        })
    }
}

impl Widget for Md3Avatar {
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_container!(retained, image);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        self.strings = ctx.strings();
        let side = self.size.dp();
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(side))
            .with_height(CssValue::Dp(side));
        style.flex_shrink = 0.0;
        style.margin_left = CssValue::Dp(self.margin_left);
        // The group sets `margin_left` on its own layout; the style compares it.
        let key = RetainedContainer::children_key(&self.image);
        if self.retained.clean(&self.image) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let kids: Vec<NodeId> = self
            .image
            .iter_mut()
            .map(|c| c.laid_out(engine, ctx))
            .collect();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &kids);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let r = self.radius(theme);
        if self.role != Role::Single {
            let ring = LayoutRect::new(
                rect.x - 2.0,
                rect.y - 2.0,
                rect.width + 4.0,
                rect.height + 4.0,
            );
            out.push(shape(
                ring,
                clip,
                [r + 2.0; 4],
                s.surface,
                Argb::TRANSPARENT,
                0.0,
            ));
        }
        let (fill, _) = self.colors(theme);
        out.push(shape(rect, clip, [r; 4], fill, Argb::TRANSPARENT, 0.0));
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let (_, ink) = self.colors(theme);
        if let AvatarContent::Icon(path) = &self.content {
            let px = self.size.icon();
            out.push(TextDrawCommand::icon(
                path,
                rect.x + (rect.width - px as f32) * 0.5,
                rect.y + (rect.height - px as f32) * 0.5,
                px,
                ink.to_linear_f32_rgba(),
                clip.to_array(),
            ));
            return;
        }
        // Image avatars draw the initials under the image (seen until it loads).
        let text = self.initials_text();
        if text.is_empty() {
            return;
        }
        let style = self.metrics.type_style(self.size.type_role());
        let w = styled_text_width(&text, &style);
        out.push(TextDrawCommand::styled(
            text,
            rect.x + (rect.width - w) * 0.5,
            style.centered_baseline(rect.y, rect.height),
            &style,
            ink.to_linear_f32_rgba(),
            clip.to_array(),
        ));
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        for child in &self.image {
            child.render_overlay(rect, clip, theme, out);
        }
        if let Some(b) = self.badge_rect(rect) {
            out.push(shape(
                b,
                clip,
                [b.height * 0.5; 4],
                theme.scheme().error,
                Argb::TRANSPARENT,
                0.0,
            ));
        }
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        if let (Some(b), Some(text)) = (self.badge_rect(rect), self.badge_text()) {
            let style = self.metrics.type_style(TypeRole::LabelSmall);
            let w = styled_text_width(&text, &style);
            out.push(TextDrawCommand::styled(
                text,
                b.x + (b.width - w) * 0.5,
                style.centered_baseline(b.y, b.height),
                &style,
                theme.scheme().on_error.to_linear_f32_rgba(),
                clip.to_array(),
            ));
        }
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.image
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.image
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
        for child in &mut self.image {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.label = Some(label);
        }
        let mut active = false;
        for child in &mut self.image {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        if self.decorative || self.role == Role::Counter {
            return None;
        }
        let label = self.label()?;
        let mut node =
            AccessibleNode::new(self.id, AccessibilityRole::Image, rect).with_label(label);
        let badge = match &self.badge {
            None | Some(BadgeContent::Count(0)) => None,
            Some(BadgeContent::Dot) => Some(self.strings.badge_new.to_string()),
            Some(_) => self.badge_text(),
        };
        if let Some(b) = badge {
            node = node.with_description(Some(b));
        }
        Some(node)
    }
}

/// Overlap between neighbours in a group (fraction of the side).
pub const AVATAR_GROUP_OVERLAP: f32 = 0.25;

/// Overlapping row of avatars with a "+k" chip past `max`.
#[derive(Debug)]
pub struct Md3AvatarGroup {
    /// Widget identifier.
    pub id: WidgetId,
    /// Visible avatars, then the "+k" chip when some are hidden.
    shown: Vec<Box<dyn Widget>>,
    hidden: Vec<Md3Avatar>,
    total: usize,
    size: AvatarSize,
    label: Option<String>,
    /// The label's source when it is a signal or a computed value.
    label_bind: Option<Bind<String>>,
    /// Retained layout of the container (avatars retained when the image is).
    retained: RetainedContainer,
    strings: &'static UiStrings,
}

impl Md3AvatarGroup {
    /// Creates the group from the given avatars.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(avatars: Vec<Md3Avatar>) -> Self {
        let mut group = Self {
            id: WidgetId::next(),
            shown: Vec::new(),
            hidden: Vec::new(),
            total: avatars.len(),
            size: avatars.first().map(|a| a.size).unwrap_or_default(),
            label: None,
            label_bind: None,
            retained: RetainedContainer::new(),
            strings: UiStrings::of(Locale::default()),
        };
        group.arrange(avatars, usize::MAX);
        group
    }

    with_id_builder!();

    /// Shows at most `max` avatars; the rest become a "+k" chip.
    pub fn with_max(mut self, max: usize) -> Self {
        let all = self.take_all();
        self.arrange(all, max.max(1));
        self
    }

    /// Group label (default: "n people"): a fixed text or a signal the
    /// group follows.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_label(mut self, label: impl Into<Prop<String>>) -> Self {
        let (label, bind) = label.into().into_parts();
        self.label = Some(label);
        self.label_bind = bind.map(|b| b.marking(self.retained.handle(), Dirty::PAINT));
        self
    }

    /// Number of avatars painted (without the chip).
    pub fn visible_count(&self) -> usize {
        self.shown.len() - usize::from(self.overflow() > 0)
    }

    /// Hidden avatars counted by the chip.
    pub fn overflow(&self) -> usize {
        self.hidden.len()
    }

    /// Text of the chip ("+k"), if any.
    pub fn counter_text(&self) -> Option<String> {
        (self.overflow() > 0).then(|| format!("+{}", self.overflow()))
    }

    /// Accessibility label of the group.
    pub fn group_label(&self) -> String {
        self.label.clone().unwrap_or_else(|| match self.total {
            1 => "1 person".to_string(),
            n => format!("{n} people"),
        })
    }

    fn take_all(&mut self) -> Vec<Md3Avatar> {
        let mut all: Vec<Md3Avatar> = Vec::new();
        for mut w in std::mem::take(&mut self.shown) {
            if let Some(a) = w.as_any_mut().downcast_mut::<Md3Avatar>() {
                if a.role != Role::Counter {
                    all.push(std::mem::replace(a, Md3Avatar::initials("")));
                }
            }
        }
        all.append(&mut self.hidden);
        all
    }

    fn arrange(&mut self, mut avatars: Vec<Md3Avatar>, max: usize) {
        let size = self.size;
        let hidden = if avatars.len() > max {
            avatars.split_off(max)
        } else {
            Vec::new()
        };
        for mut a in avatars {
            a.role = Role::Grouped;
            a.size = size;
            a.rebuild_image();
            self.shown.push(Box::new(a));
        }
        if !hidden.is_empty() {
            let mut chip = Md3Avatar::initials(format!("+{}", hidden.len())).with_size(size);
            chip.role = Role::Counter;
            self.shown.push(Box::new(chip));
        }
        self.hidden = hidden;
    }
}

impl Widget for Md3AvatarGroup {
    fn id(&self) -> WidgetId {
        self.id
    }

    iron_engine_core::retained_container!(retained, shown);

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.strings = ctx.strings();
        let overlap = self.size.dp() * AVATAR_GROUP_OVERLAP;
        let mut style = FlexDivStyle::row();
        style.flex_shrink = 0.0;
        // Room for the rings of the first and last avatars.
        style.padding_left = CssValue::Dp(2.0);
        style.padding_right = CssValue::Dp(2.0);
        style.padding_top = CssValue::Dp(2.0);
        style.padding_bottom = CssValue::Dp(2.0);
        let key = RetainedContainer::children_key(&self.shown);
        if self.retained.clean(&self.shown) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let start = engine.slot_cursor();
        let mut kids = Vec::with_capacity(self.shown.len());
        for (i, child) in self.shown.iter_mut().enumerate() {
            // The overlap is the avatar's own negative margin (a wrapper node
            // would break the child/node pairing of the tree walker).
            if let Some(a) = child.as_any_mut().downcast_mut::<Md3Avatar>() {
                a.margin_left = if i > 0 { -overlap } else { 0.0 };
            }
            kids.push(child.laid_out(engine, ctx));
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &kids);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.shown
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.shown
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.label_bind.as_ref(), &wake);
        for child in &mut self.shown {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn tick(&mut self, dt: f32) -> bool {
        if let Some(label) = self.label_bind.as_ref().and_then(Bind::take) {
            self.label = Some(label);
        }
        let mut active = false;
        for child in &mut self.shown {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        active
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
            .with_label(self.group_label());
        if let Some(more) = self.counter_text() {
            node = node.with_description(Some(fill(
                self.strings.avatar_more_hidden_template,
                &[&more.to_string()],
            )));
        }
        Some(node)
    }
}
