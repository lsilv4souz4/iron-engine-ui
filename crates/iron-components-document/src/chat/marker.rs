//! # Chat marker
//!
//! `Md3ChatMarker` is the thin row between messages:
//! - [`ChatMarkerKind::Date`]: "Today", "Yesterday" or the long local date
//!   (`DateFormat::long` of the locale calendar), centered between two
//!   `outline_variant` lines;
//! - [`ChatMarkerKind::Unread`]: "Unread messages" in `primary`;
//! - [`ChatMarkerKind::Typing`]: "Ana is typing…" after three dots that bounce
//!   by an M3 spring (`FastSpatial`).
//!
//! Zero work at rest: date and unread markers never tick. The typing dots
//! advance only while the marker is painted visible (`PaintVisibility`); when
//! it is scrolled out, unpainted or under reduced motion, `tick` returns
//! `false` before doing anything, and the dots rest on the baseline. A host
//! wake-up brings the animation back when it is painted again.
//!
//! Accessibility: date and unread markers are a `StaticText` node; typing is
//! a polite `Status` node. The inner text is presentation.

use iron_engine_core::layout::engine::LayoutBoxes;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;
use md3_design::motion::{CalendarDate, SpringPreset, SpringSolver};

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleLive, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::visibility::PaintVisibility;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{fill, Locale};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::model::{chat_date_label, utc_today};
use iron_controls::text::{Md3Text, TextAlign};
use iron_controls::widget_kit::expressive_support::shape;

/// How high a dot jumps (dp).
const DOT_JUMP: f32 = 4.0;
/// One bounce cycle of the three dots (s).
const TYPING_PERIOD: f32 = 1.2;
/// Delay between consecutive dots (s).
const DOT_DELAY: f32 = 0.15;
/// How long a dot stays up in a cycle (s).
const DOT_UP: f32 = 0.3;

/// What a marker shows.
#[derive(Debug, Clone)]
pub enum ChatMarkerKind {
    /// A day separator.
    Date(CalendarDate),
    /// "Unread messages", before the first unread one.
    Unread,
    /// "{name} is typing…" with animated dots.
    Typing(Prop<String>),
}

/// A day separator, the unread line or the typing indicator (see the module).
pub struct Md3ChatMarker {
    id: WidgetId,
    kind: ChatMarkerKind,
    today: Option<CalendarDate>,
    name: Option<Bind<String>>,
    name_value: String,
    locale: Option<Locale>,
    label: String,
    visibility: PaintVisibility,
    reduced: bool,
    clock: f32,
    dots: [SpringSolver; 3],
    dots_box: Option<WidgetId>,
    boxes: LayoutBoxes,
    /// The metrics of the theme, from the last layout.
    metrics: UiMetrics,
    assembled: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3ChatMarker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ChatMarker")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

impl Md3ChatMarker {
    /// A marker of the given kind.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(kind: ChatMarkerKind) -> Self {
        let (name, name_value) = match &kind {
            ChatMarkerKind::Typing(name) => {
                let (value, bind) = name.clone().into_parts();
                (bind, value)
            }
            _ => (None, String::new()),
        };
        let dot = || SpringSolver::new(0.0, SpringPreset::FastSpatial).with_rest_threshold(0.05);
        Self {
            id: WidgetId::next(),
            kind,
            today: None,
            name,
            name_value,
            locale: None,
            label: String::new(),
            visibility: PaintVisibility::optimistic(),
            reduced: false,
            clock: 0.0,
            dots: [dot(), dot(), dot()],
            dots_box: None,
            boxes: LayoutBoxes::default(),
            metrics: UiMetrics::default(),
            assembled: false,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    /// Day separator for `date`.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn date(date: CalendarDate) -> Self {
        Self::new(ChatMarkerKind::Date(date))
    }

    /// "Unread messages".
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn unread() -> Self {
        Self::new(ChatMarkerKind::Unread)
    }

    /// "{name} is typing…" (the name may be a signal).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn typing(name: impl Into<Prop<String>>) -> Self {
        Self::new(ChatMarkerKind::Typing(name.into()))
    }

    with_id_builder!();

    /// The local "today" for date markers (default: the UTC day of the
    /// system clock).
    pub fn with_today(mut self, today: CalendarDate) -> Self {
        self.today = Some(today);
        self
    }

    /// What the marker shows.
    pub fn kind(&self) -> &ChatMarkerKind {
        &self.kind
    }

    /// The text shown (resolved in layout).
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The typing dots are moving now.
    pub fn is_animating(&self) -> bool {
        matches!(self.kind, ChatMarkerKind::Typing(_))
            && !self.reduced
            && self.assembled
            && self.visibility.is_visible()
    }

    /// Vertical offsets of the three typing dots (dp, negative is up).
    pub fn dot_offsets(&self) -> [f32; 3] {
        [
            self.dots[0].position,
            self.dots[1].position,
            self.dots[2].position,
        ]
    }

    fn resolve_label(&self, locale: Locale) -> String {
        let strings = locale.strings();
        match &self.kind {
            ChatMarkerKind::Date(date) => {
                chat_date_label(*date, self.today.unwrap_or_else(utc_today), locale)
            }
            ChatMarkerKind::Unread => strings.chat_unread.to_owned(),
            ChatMarkerKind::Typing(_) => {
                fill(strings.chat_typing_template, &[self.name_value.as_str()])
            }
        }
    }

    fn text_color(&self) -> md3_design::ColorRole {
        match self.kind {
            ChatMarkerKind::Unread => md3_design::ColorRole::Primary,
            _ => md3_design::ColorRole::OnSurfaceVariant,
        }
    }

    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let text = Md3Text::new(self.label.clone())
            .with_role(TypeRole::LabelMedium)
            .with_align(TextAlign::Center)
            .with_color_role(self.text_color());
        let mut children: Vec<Box<dyn Widget>> = Vec::new();
        if matches!(self.kind, ChatMarkerKind::Typing(_)) {
            let mut dots = FlexContainer::row();
            let chat = self.metrics.components().chat;
            dots.style.width = CssValue::Dp(3.0 * chat.typing_dot + 2.0 * chat.typing_dot_gap);
            dots.style.height = CssValue::Dp(chat.typing_dot + DOT_JUMP);
            dots.style.flex_shrink = 0.0;
            self.dots_box = Some(dots.id());
            children.push(Box::new(dots));
        }
        children.push(Box::new(text));
        self.children = children;
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Gives the box of the dots the size of the theme in force.
    fn sync_dots_box(&mut self) {
        let chat = self.metrics.components().chat;
        let width = CssValue::Dp(3.0 * chat.typing_dot + 2.0 * chat.typing_dot_gap);
        let height = CssValue::Dp(chat.typing_dot + DOT_JUMP);
        let Some(target) = self.dots_box else {
            return;
        };
        // Looked at without the mutable access, which counts as a change of
        // the child: at rest nothing is touched and the frame is skipped.
        let stale = self.children.iter().any(|child| {
            child.id() == target
                && child
                    .downcast_ref::<FlexContainer>()
                    .is_some_and(|dots| dots.style.width != width || dots.style.height != height)
        });
        if !stale {
            return;
        }
        let mut changed = false;
        for child in &mut self.children {
            if child.id() != target {
                continue;
            }
            if let Some(dots) = child.as_any_mut().downcast_mut::<FlexContainer>() {
                if dots.style.width != width || dots.style.height != height {
                    dots.style.width = width.clone();
                    dots.style.height = height.clone();
                    dots.mark_dirty(Dirty::LAYOUT);
                    changed = true;
                }
            }
        }
        if changed {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    fn set_label(&mut self, label: String) {
        if label == self.label {
            return;
        }
        if let Some(text) = self
            .children
            .last()
            .and_then(|c| c.as_any().downcast_ref::<Md3Text>())
        {
            text.set_text(label.clone());
        }
        self.label = label;
        self.retained.mark(Dirty::PAINT);
    }

    fn flex_style(&self) -> FlexDivStyle {
        let typing = matches!(self.kind, ChatMarkerKind::Typing(_));
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_gap(8.0)
            .with_align_items(iron_engine_core::layout::AlignItems::Center)
            .with_padding(8.0, 16.0, 8.0, 16.0);
        style.justify_content = Some(if typing {
            iron_engine_core::layout::JustifyContent::FlexStart
        } else {
            iron_engine_core::layout::JustifyContent::Center
        });
        style
    }

    /// Restarts the dots from the baseline.
    fn rest_dots(&mut self) {
        for dot in &mut self.dots {
            dot.position = 0.0;
            dot.velocity = 0.0;
            dot.set_target(0.0);
        }
    }
}

impl Widget for Md3ChatMarker {
    // Its `render` records whether it is on screen.
    fn renders_out_of_sight(&self) -> bool {
        true
    }
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Some(bind) = &self.name {
            bind.set_wake(wake.clone());
        }
        self.visibility.set_wakeup(wake.clone());
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        // The springs of the theme (and of a `ThemeScope`).
        for dot in &mut self.dots {
            iron_controls::widget_kit::expressive_support::sync_spring(
                dot,
                SpringPreset::FastSpatial,
                &ctx.motion,
            );
        }
        if let Some(reduced) = engine.reduced_motion {
            self.set_reduced_motion(reduced);
        }
        self.metrics = ctx.ui_metrics;
        self.sync_dots_box();
        if let Some(name) = self.name.as_ref().and_then(Bind::take) {
            self.name_value = name;
            self.locale = None;
        }
        if self.locale != Some(ctx.locale) {
            self.locale = Some(ctx.locale);
            let label = self.resolve_label(ctx.locale);
            if self.assembled {
                self.set_label(label);
            } else {
                // The text is built with it: no change to apply later.
                self.label = label;
            }
        }
        self.assemble();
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
            let node = child.laid_out(engine, ctx);
            self.child_node_ids.push(node);
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_node_ids);
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn layout_clean(&self) -> bool {
        !self.name.as_ref().is_some_and(Bind::has_pending) && self.retained.clean(&self.children)
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        self.boxes.clear();
        for child in &self.children {
            if let Some(rect) = boxes.get(&child.id()) {
                self.boxes.insert(child.id(), *rect);
            }
        }
        for child in &mut self.children {
            child.update_layout_boxes(boxes);
        }
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.visibility.note(rect, clip);
        let scheme = theme.scheme();
        match self.kind {
            ChatMarkerKind::Typing(_) => {
                let Some(area) = self.dots_box.and_then(|id| self.boxes.get(&id)) else {
                    return;
                };
                let color = scheme.on_surface_variant;
                let (dot_size, dot_gap) = (
                    self.metrics.components().chat.typing_dot,
                    self.metrics.components().chat.typing_dot_gap,
                );
                for (i, dot) in self.dots.iter().enumerate() {
                    let x = area.x + i as f32 * (dot_size + dot_gap);
                    let y = area.y + DOT_JUMP + dot.position.clamp(-DOT_JUMP, DOT_JUMP);
                    let bounds = LayoutRect::new(x, y, dot_size, dot_size);
                    out.push(shape(
                        bounds,
                        clip,
                        [dot_size * 0.5; 4],
                        color,
                        Argb::TRANSPARENT,
                        0.0,
                    ));
                }
            }
            _ => {
                let Some(text) = self.children.last().and_then(|c| self.boxes.get(&c.id())) else {
                    return;
                };
                let color = match self.kind {
                    ChatMarkerKind::Unread => scheme.primary,
                    _ => scheme.outline_variant,
                };
                let y = text.y + text.height * 0.5;
                let inner = 16.0;
                let segments = [
                    (rect.x + inner, text.x - 8.0),
                    (text.x + text.width + 8.0, rect.x + rect.width - inner),
                ];
                for (from, to) in segments {
                    if to - from >= 1.0 {
                        let bounds = LayoutRect::new(from, y, to - from, 1.0);
                        out.push(shape(bounds, clip, [0.0; 4], color, Argb::TRANSPARENT, 0.0));
                    }
                }
            }
        }
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    /// The text is presentation: the marker's own node reads it.
    fn semantic_children(&self) -> Vec<&dyn Widget> {
        Vec::new()
    }

    fn visit_semantic_children<'a>(
        &'a self,
        _visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        if self.reduced != reduced {
            self.reduced = reduced;
            if reduced {
                self.rest_dots();
            }
            self.retained.mark(Dirty::PAINT);
        }
    }

    fn tick_idle(&self) -> bool {
        !self.is_animating() && self.retained.idle(&self.children)
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in &mut self.children {
            active |= iron_engine_core::core::widget::tick_child(child.as_mut(), dt);
        }
        // Hidden, unmounted or reduced motion: no work at all.
        if !self.is_animating() || !dt.is_finite() || dt <= 0.0 {
            return active;
        }
        self.clock = (self.clock + dt.min(0.1)) % TYPING_PERIOD;
        for (i, dot) in self.dots.iter_mut().enumerate() {
            let local = (self.clock - i as f32 * DOT_DELAY).rem_euclid(TYPING_PERIOD);
            let target = if local < DOT_UP { -DOT_JUMP } else { 0.0 };
            if dot.target != target {
                dot.set_target(target);
            }
            let _ = dot.step(dt.min(0.1));
        }
        self.retained.mark(Dirty::PAINT);
        true
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let node = match self.kind {
            ChatMarkerKind::Typing(_) => {
                AccessibleNode::new(self.id, AccessibilityRole::Status, rect)
                    .with_live(AccessibleLive::Polite)
            }
            _ => AccessibleNode::new(self.id, AccessibilityRole::StaticText, rect),
        };
        Some(node.with_label(self.label.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::graph::Signal;
    use iron_engine_core::core::widget::tick_child;

    #[cfg_attr(feature = "inspector", track_caller)]
    fn mounted(mut marker: Md3ChatMarker, locale: Locale) -> Md3ChatMarker {
        let mut engine = LayoutEngine::new();
        marker.layout(
            &mut engine,
            &CssContext::new(400.0, 300.0).with_locale(locale),
        );
        marker
    }

    const TODAY: CalendarDate = CalendarDate::new(2026, 11, 4);

    #[test]
    fn chat_marker_date_reads_today_yesterday_and_the_long_date() {
        let label = |date, locale| {
            mounted(Md3ChatMarker::date(date).with_today(TODAY), locale)
                .label()
                .to_owned()
        };
        assert_eq!(label(TODAY, Locale::EnUs), "Today");
        assert_eq!(label(TODAY, Locale::PtBr), "Hoje");
        assert_eq!(
            label(CalendarDate::new(2026, 11, 3), Locale::EnUs),
            "Yesterday"
        );
        assert_eq!(label(CalendarDate::new(2026, 11, 3), Locale::PtBr), "Ontem");
        let long = label(CalendarDate::new(2026, 10, 1), Locale::PtBr);
        assert_eq!(
            long,
            DateFormat::long(&Locale::PtBr.calendar()).format(CalendarDate::new(2026, 10, 1))
        );
        assert!(long.contains("2026"), "{long}");
    }

    use iron_engine_core::locale::DateFormat;

    #[test]
    fn chat_marker_unread_and_typing_labels_in_en_and_pt() {
        let unread = mounted(Md3ChatMarker::unread(), Locale::EnUs);
        assert_eq!(unread.label(), "Unread messages");
        let node = unread.accessibility_node(LayoutRect::default());
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::StaticText)
        );
        let typing = mounted(Md3ChatMarker::typing("Ana"), Locale::PtBr);
        assert_eq!(typing.label(), "Ana está digitando…");
        let node = typing.accessibility_node(LayoutRect::default());
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::Status)
        );
        assert_eq!(
            node.and_then(|n| n.label).as_deref(),
            Some("Ana está digitando…")
        );
    }

    #[test]
    fn chat_marker_typing_name_follows_its_signal() {
        let name = Signal::new("Ana".to_string());
        let mut marker = mounted(Md3ChatMarker::typing(name), Locale::EnUs);
        assert_eq!(marker.label(), "Ana is typing…");
        name.set("Bruno".to_string());
        let mut engine = LayoutEngine::new();
        marker.layout(
            &mut engine,
            &CssContext::new(400.0, 300.0).with_locale(Locale::EnUs),
        );
        assert_eq!(marker.label(), "Bruno is typing…");
    }

    #[test]
    fn chat_marker_date_and_unread_never_tick() {
        for mut marker in [
            mounted(Md3ChatMarker::date(TODAY).with_today(TODAY), Locale::EnUs),
            mounted(Md3ChatMarker::unread(), Locale::EnUs),
        ] {
            assert!(!tick_child(&mut marker, 1.0 / 60.0));
            assert!(marker.tick_idle());
        }
    }

    #[test]
    fn chat_marker_typing_dots_move_while_visible() {
        let mut marker = mounted(Md3ChatMarker::typing("Ana"), Locale::EnUs);
        let rect = LayoutRect::new(0.0, 0.0, 400.0, 32.0);
        let theme = ThemeManager::default();
        marker.render(rect, rect, &theme, &mut Vec::new());
        assert!(marker.is_animating());
        assert!(!marker.tick_idle());
        let mut moved = false;
        for _ in 0..30 {
            assert!(marker.tick(1.0 / 60.0));
            moved |= marker.dot_offsets().iter().any(|y| y.abs() > 0.5);
        }
        assert!(moved, "the dots bounce");
    }

    #[test]
    fn chat_marker_typing_does_no_work_when_hidden_or_reduced() {
        let theme = ThemeManager::default();
        let rect = LayoutRect::new(0.0, 0.0, 400.0, 32.0);
        let empty = LayoutRect::new(0.0, 500.0, 0.0, 0.0);

        // Painted outside the clip (scrolled out): nothing ticks.
        let mut hidden = mounted(Md3ChatMarker::typing("Ana"), Locale::EnUs);
        hidden.render(rect, empty, &theme, &mut Vec::new());
        assert!(!hidden.is_animating());
        assert!(!hidden.tick(1.0 / 60.0), "hidden: no frames");
        assert!(!tick_child(&mut hidden, 1.0 / 60.0));
        assert!(hidden.tick_idle());
        assert_eq!(hidden.dot_offsets(), [0.0; 3], "no state advanced");

        // Reduced motion: static dots.
        let mut reduced = mounted(Md3ChatMarker::typing("Ana"), Locale::EnUs);
        reduced.render(rect, rect, &theme, &mut Vec::new());
        for _ in 0..10 {
            let _ = reduced.tick(1.0 / 60.0);
        }
        reduced.set_reduced_motion(true);
        assert_eq!(reduced.dot_offsets(), [0.0; 3], "back on the baseline");
        assert!(!reduced.tick(1.0 / 60.0), "reduced motion: no frames");
        assert!(!tick_child(&mut reduced, 1.0 / 60.0));
        assert!(reduced.tick_idle());

        // Not mounted yet (never laid out): no work either.
        let mut fresh = Md3ChatMarker::typing("Ana");
        assert!(!fresh.tick(1.0 / 60.0));
    }
}
