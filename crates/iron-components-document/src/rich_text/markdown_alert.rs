//! Box of a GitHub alert (`> [!NOTE]`) inside the [`Md3Markdown`].
//!
//! Composition of existing widgets: a row with the icon ([`Md3Icon`]) and the
//! title ([`Md3Text`], in the interface language) and the body in [`Md3RichText`].
//! The box paints the background and a 4 dp border on the start side (left in
//! LTR, right in RTL), with colors from theme roles only
//! ([`MarkdownAlert::color_role`] and [`MarkdownAlert::background_role`]). The accessibility
//! node is a group with the title as its name: the alert type is
//! spoken, not only shown by color.
//!
//! [`Md3Markdown`]: super::Md3Markdown

use super::{MarkdownAlert, Md3RichText};
use iron_controls::text::Md3Text;
use iron_controls::widget_kit::primitives::Md3Icon;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::paint::{
    ALERT_BORDER, ALERT_GAP, ALERT_HEADER_GAP, ALERT_ICON as ICON, ALERT_PAD_X, ALERT_PAD_Y,
};

/// Markdown alert box (see the module).
pub(crate) struct MarkdownAlertBox {
    inner: FlexContainer,
    retained: RetainedContainer,
    kind: MarkdownAlert,
    strings: &'static UiStrings,
    rtl: bool,
}

impl std::fmt::Debug for MarkdownAlertBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarkdownAlertBox")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl MarkdownAlertBox {
    /// Box for the alert `kind` with the body `body` (`None` shows only the title).
    pub(crate) fn new(kind: MarkdownAlert, body: Option<Md3RichText>) -> Self {
        let strings = UiStrings::of(Locale::default());
        let icon = match md3_icons::find_symbol(kind.icon()) {
            Some(symbol) => Md3Icon::from_symbol(symbol),
            None => Md3Icon::from_path(""),
        }
        .with_size(ICON)
        .with_color_role(kind.color_role());
        let mut header = FlexContainer::row();
        header.style.gap_col = CssValue::Dp(ALERT_GAP);
        header.style.align_items = Some(iron_engine_core::layout::AlignItems::Center);
        header.style.flex_shrink = 0.0;
        header.add_child(icon);
        header.add_child(Self::title_text(kind, strings));
        let mut inner = FlexContainer::col();
        inner.style.width = CssValue::Percent(100.0);
        inner.style.flex_shrink = 0.0;
        inner.style.gap_row = CssValue::Dp(ALERT_HEADER_GAP);
        inner.style = inner.style.with_padding(
            ALERT_PAD_Y,
            ALERT_PAD_X,
            ALERT_PAD_Y,
            ALERT_PAD_X + ALERT_BORDER,
        );
        inner.add_child(header);
        if let Some(body) = body {
            inner.add_child(body);
        }
        Self {
            inner,
            retained: RetainedContainer::new(),
            kind,
            strings,
            rtl: false,
        }
    }

    fn title_text(kind: MarkdownAlert, strings: &UiStrings) -> Md3Text {
        Md3Text::new(kind.title(strings))
            .with_role(TypeRole::TitleSmall)
            .with_color_role(kind.color_role())
    }

    /// Title in the language of the last layout.
    pub(crate) fn title(&self) -> &'static str {
        self.kind.title(self.strings)
    }

    /// Padding with the border on the start side (right in RTL).
    fn apply_direction(&mut self) {
        let (left, right) = if self.rtl {
            (ALERT_PAD_X, ALERT_PAD_X + ALERT_BORDER)
        } else {
            (ALERT_PAD_X + ALERT_BORDER, ALERT_PAD_X)
        };
        self.inner.style =
            self.inner
                .style
                .clone()
                .with_padding(ALERT_PAD_Y, right, ALERT_PAD_Y, left);
    }
}

impl Widget for MarkdownAlertBox {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }
    fn retained_layout(&self) -> bool {
        true
    }
    fn layout_clean(&self) -> bool {
        self.retained.clean(self.inner.children())
    }
    fn tick_idle(&self) -> bool {
        self.retained.idle(self.inner.children())
    }

    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn paint_effects(&self) -> Option<&std::sync::Arc<iron_engine_core::scene::GroupEffects>> {
        self.inner.paint_effects()
    }
    fn cursor_at(
        &self,
        point: ::iron_engine_core::core::coords::LogicalPoint,
        rect: ::iron_engine_core::layout::engine::LayoutRect,
    ) -> Option<::iron_engine_core::core::cursor::CursorIcon> {
        self.inner.cursor_at(point, rect)
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_core::layout::NodeId {
        let strings = c.strings();
        if !std::ptr::eq(strings, self.strings) {
            self.strings = strings;
            let title = Self::title_text(self.kind, strings);
            if let Some(header) = self
                .inner
                .children
                .first_mut()
                .and_then(|h| h.as_any_mut().downcast_mut::<FlexContainer>())
            {
                if let Some(slot) = header.children.get_mut(1) {
                    *slot = Box::new(title);
                    header.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
                }
            }
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        if c.is_rtl() != self.rtl {
            self.rtl = c.is_rtl();
            self.apply_direction();
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let style = self.inner.style.clone();
        let key = RetainedContainer::children_key(self.inner.children());
        if self.retained.clean(self.inner.children()) {
            if let Some(node) = self.retained.recall(e, c, &style, key) {
                return node;
            }
        }
        let start = e.slot_cursor();
        let node = self.inner.layout(e, c);
        self.retained.record(e, start, node, c, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // The same box that Md3DocumentEditor paints for the alert.
        super::paint::alert_frame(
            self.kind,
            rect,
            clip.intersect(rect),
            self.rtl,
            theme.scheme(),
            out,
        );
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.inner.tick(dt)
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id(), AccessibilityRole::Group, rect).with_label(self.title()),
        )
    }
}
