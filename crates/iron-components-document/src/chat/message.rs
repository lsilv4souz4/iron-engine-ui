//! # Chat message
//!
//! `Md3ChatMessage` lays out one [`ChatMessage`]:
//! - `Md3Avatar` (others only, first of a run; a same-width gap below it);
//! - the author's name and the time (first of a run);
//! - the quoted message it answers (`reply_to`), on a tonal panel with a
//!   `primary` bar;
//! - the [`Md3ChatBubble`] (plain text or `Md3Markdown`, both selectable);
//! - one [`Md3Attachment`] per attachment.
//!
//! RTL mirrors the row (avatar on the right) and the alignment of my
//! messages. The accessible node is a `Group` read "author, time, text".
//! The parts are mounted once; a language change only rewrites the time, and
//! a new version of the same message ([`Md3ChatMessage::set_message`]: state,
//! reactions, text, time, upload progress) updates them in place.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::metrics::{TypeRole, UiMetrics};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::Locale;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::attachment::Md3Attachment;
use super::bubble::{BubbleCallbacks, IdCallback, Md3ChatBubble};
use super::model::{AttachmentInfo, ChatMessage, ChatReply, GroupPosition};
use iron_controls::avatar::{AvatarContent, AvatarSize, Md3Avatar};
use iron_controls::text::{Md3Text, TextOverflow};
use iron_controls::widget_kit::expressive_support::shape;

/// The quoted message: a tonal panel with a `primary` bar on the leading side.
struct QuotePanel {
    id: WidgetId,
    rtl: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for QuotePanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuotePanel")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl QuotePanel {
    #[cfg_attr(feature = "inspector", track_caller)]
    fn new(reply: &ChatReply) -> Self {
        let children: Vec<Box<dyn Widget>> = vec![
            Box::new(
                Md3Text::new(reply.author.clone())
                    .with_role(TypeRole::LabelMedium)
                    .with_color_role(md3_design::ColorRole::Primary),
            ),
            Box::new(
                Md3Text::new(reply.snippet.clone())
                    .with_role(TypeRole::BodySmall)
                    .with_overflow(TextOverflow::Ellipsis)
                    .with_color_role(md3_design::ColorRole::OnSurfaceVariant),
            ),
        ];
        Self {
            id: WidgetId::next(),
            rtl: false,
            children,
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }
}

impl Widget for QuotePanel {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        let (start, end) = (14.0, 10.0);
        let (left, right) = if self.rtl { (end, start) } else { (start, end) };
        let mut style = FlexDivStyle::col()
            .with_gap(2.0)
            .with_padding(6.0, right, 6.0, left);
        style.max_width = CssValue::Percent(80.0);
        style.min_width = CssValue::Dp(0.0);
        let key = RetainedContainer::children_key(&self.children);
        if self.retained.clean(&self.children) {
            if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
                return node;
            }
        }
        let first = engine.slot_cursor();
        self.child_node_ids.clear();
        for child in &mut self.children {
            let node = child.laid_out(engine, ctx);
            self.child_node_ids.push(node);
        }
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &self.child_node_ids);
        self.retained.record(engine, first, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let scheme = theme.scheme();
        out.push(shape(
            rect,
            clip,
            [8.0; 4],
            scheme.surface_container,
            Argb::TRANSPARENT,
            0.0,
        ));
        let bar_x = if self.rtl {
            rect.x + rect.width - 4.0 - 3.0
        } else {
            rect.x + 4.0
        };
        let bar = LayoutRect::new(bar_x, rect.y + 6.0, 3.0, (rect.height - 12.0).max(0.0));
        out.push(shape(
            bar,
            clip,
            [1.5; 4],
            scheme.primary,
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
}

/// One chat message: avatar, name, time, quote, bubble and attachments (see
/// the module).
pub struct Md3ChatMessage {
    id: WidgetId,
    message: ChatMessage,
    position: GroupPosition,
    callbacks: BubbleCallbacks,
    on_open_attachment: Option<IdCallback>,
    on_download_attachment: Option<IdCallback>,
    locale: Locale,
    rtl: bool,
    /// (locale, rtl) the parts were last styled for.
    styled: Option<(Locale, bool)>,
    time: Option<WidgetId>,
    column: Option<WidgetId>,
    /// The spacer that stands in for the avatar of a later message of a run.
    spacer: Option<WidgetId>,
    /// The metrics of the theme, from the last layout.
    metrics: UiMetrics,
    assembled: bool,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3ChatMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ChatMessage")
            .field("id", &self.id)
            .field("message", &self.message.id)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

impl Md3ChatMessage {
    /// The message `message`, alone in its run.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(message: ChatMessage) -> Self {
        Self {
            id: WidgetId::next(),
            message,
            position: GroupPosition::Single,
            callbacks: BubbleCallbacks::default(),
            on_open_attachment: None,
            on_download_attachment: None,
            locale: Locale::default(),
            rtl: false,
            styled: None,
            time: None,
            column: None,
            spacer: None,
            metrics: UiMetrics::default(),
            assembled: false,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        }
    }

    with_id_builder!();

    /// Place in a run of consecutive messages of one author: the first (or a
    /// single) one shows the avatar, the name and the time.
    pub fn with_group_position(mut self, position: GroupPosition) -> Self {
        self.position = position;
        self
    }

    /// "Retry" of a failed message, called with its id.
    pub fn with_on_retry(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.callbacks.on_retry = Some(Rc::new(callback));
        self
    }

    /// "Reply" from the context menu, called with the message id.
    pub fn with_on_reply(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.callbacks.on_reply = Some(Rc::new(callback));
        self
    }

    /// A reaction toggled, called with the message id and the emoji.
    pub fn with_on_react(mut self, callback: impl Fn(&str, &str) + 'static) -> Self {
        self.callbacks.on_react = Some(Rc::new(callback));
        self
    }

    /// "Open" of an attachment, called with the attachment id.
    pub fn with_on_open_attachment(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_open_attachment = Some(Rc::new(callback));
        self
    }

    /// "Download" of an attachment, called with the attachment id.
    pub fn with_on_download_attachment(mut self, callback: impl Fn(&str) + 'static) -> Self {
        self.on_download_attachment = Some(Rc::new(callback));
        self
    }

    pub(crate) fn with_shared_callbacks(
        mut self,
        callbacks: BubbleCallbacks,
        open: Option<IdCallback>,
        download: Option<IdCallback>,
    ) -> Self {
        self.callbacks = callbacks;
        self.on_open_attachment = open;
        self.on_download_attachment = download;
        self
    }

    /// The message shown.
    pub fn message(&self) -> &ChatMessage {
        &self.message
    }

    /// Place in its run.
    pub fn group_position(&self) -> GroupPosition {
        self.position
    }

    /// The accessible reading "author, time, text" in the layout's locale,
    /// with the text as shown under the policy the list hands over.
    pub fn accessible_label(&self) -> String {
        self.message
            .accessible_label_with_policy(self.locale, &self.callbacks.policy)
    }

    /// Shows a new version of the same message in place: its state,
    /// reactions, text, time and upload progress update without remounting,
    /// so a text selection and the focus survive.
    ///
    /// Returns `false` and changes nothing when the change needs a new
    /// widget: another id, author or quoted message, or other attachments
    /// (beyond their progress).
    pub fn set_message(&mut self, message: ChatMessage) -> bool {
        if !self.updatable_to(&message) {
            return false;
        }
        if message == self.message {
            return true;
        }
        if self.assembled {
            let time = (message.timestamp != self.message.timestamp)
                .then(|| message.timestamp.time_label(self.locale));
            let time_id = self.time;
            for part in self.column_parts_mut() {
                if let Some(bubble) = part.as_any_mut().downcast_mut::<Md3ChatBubble>() {
                    bubble.update(&message);
                } else if let Some(card) = part.as_any_mut().downcast_mut::<Md3Attachment>() {
                    let progress = message
                        .attachments
                        .iter()
                        .find(|a| a.id == card.info().id)
                        .and_then(|a| a.progress);
                    card.set_progress(progress);
                } else if let Some(time) = &time {
                    for leaf in part.children() {
                        if Some(leaf.id()) == time_id {
                            if let Some(text) = leaf.as_any().downcast_ref::<Md3Text>() {
                                text.set_text(time.clone());
                            }
                        }
                    }
                }
            }
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
        self.message = message;
        true
    }

    /// Moves the message inside its run in place (corners only).
    ///
    /// Returns `false` and changes nothing when the header (avatar, name and
    /// time) would appear or go away: that needs a new widget.
    pub fn set_group_position(&mut self, position: GroupPosition) -> bool {
        if position == self.position {
            return true;
        }
        if position.starts_group() != self.position.starts_group() {
            return false;
        }
        self.position = position;
        for part in self.column_parts_mut() {
            if let Some(bubble) = part.as_any_mut().downcast_mut::<Md3ChatBubble>() {
                bubble.set_group_position(position);
            }
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        true
    }

    /// The same message, author and quote, and the same attachments apart
    /// from their progress.
    fn updatable_to(&self, message: &ChatMessage) -> bool {
        let without_progress = |a: &AttachmentInfo| AttachmentInfo {
            progress: None,
            ..a.clone()
        };
        message.id == self.message.id
            && message.author == self.message.author
            && message.reply_to == self.message.reply_to
            && message.attachments.len() == self.message.attachments.len()
            && message
                .attachments
                .iter()
                .zip(&self.message.attachments)
                .all(|(a, b)| without_progress(a) == without_progress(b))
    }

    /// Header, quote, bubble and attachments (empty before the first layout).
    fn column_parts_mut(&mut self) -> impl Iterator<Item = &mut Box<dyn Widget>> {
        let column_id = self.column;
        self.children
            .iter_mut()
            .filter(move |child| Some(child.id()) == column_id)
            .flat_map(|column| column.children_mut().iter_mut())
    }

    fn assemble(&mut self) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        let is_me = self.message.author.is_me;
        let first = self.position.starts_group();
        let mut column = FlexContainer::col();
        column.style = FlexDivStyle::col().with_gap(4.0).with_flex_grow(1.0);
        column.style.min_width = CssValue::Dp(0.0);
        column.style.flex_shrink = 1.0;
        if first {
            let mut header = FlexContainer::row();
            header.style = FlexDivStyle::row()
                .with_gap(8.0)
                .with_align_items(iron_engine_core::layout::AlignItems::Baseline);
            header.style.padding_left = CssValue::Dp(4.0);
            header.style.padding_right = CssValue::Dp(4.0);
            if !is_me {
                header.add_child(
                    Md3Text::new(self.message.author.name.clone())
                        .with_role(TypeRole::LabelLarge)
                        .with_color_role(md3_design::ColorRole::OnSurfaceVariant),
                );
            }
            let time = Md3Text::new(self.message.timestamp.time_label(self.locale))
                .with_role(TypeRole::LabelSmall)
                .with_color_role(md3_design::ColorRole::OnSurfaceVariant);
            self.time = Some(time.id());
            header.add_child(time);
            column.add_child(header);
        }
        if let Some(reply) = &self.message.reply_to {
            column.add_child(QuotePanel::new(reply));
        }
        column.add_child(
            Md3ChatBubble::new(&self.message)
                .with_group_position(self.position)
                .with_callbacks(self.callbacks.clone()),
        );
        for info in &self.message.attachments {
            let mut card = Md3Attachment::new(info.clone());
            if let Some(open) = self.on_open_attachment.clone() {
                card = card.with_on_open(move |id| open(id));
            }
            if let Some(download) = self.on_download_attachment.clone() {
                card = card.with_on_download(move |id| download(id));
            }
            column.add_child(card);
        }
        self.column = Some(column.id());
        let mut children: Vec<Box<dyn Widget>> = Vec::new();
        if !is_me {
            if first {
                let content = match &self.message.author.avatar {
                    Some(image) => AvatarContent::Image(image.as_ref().clone()),
                    None => AvatarContent::Initials(self.message.author.name.clone()),
                };
                children.push(Box::new(
                    Md3Avatar::new(content)
                        .with_size(AvatarSize::Sm)
                        .decorative(),
                ));
            } else {
                let mut gap = FlexContainer::row();
                gap.style = FlexDivStyle::row()
                    .with_width(CssValue::Dp(self.metrics.components().chat.avatar));
                gap.style.flex_shrink = 0.0;
                self.spacer = Some(gap.id());
                children.push(Box::new(gap));
            }
        }
        children.push(Box::new(column));
        self.children = children;
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Gives the spacer the avatar width of the theme in force.
    fn sync_spacer(&mut self) {
        let width = CssValue::Dp(self.metrics.components().chat.avatar);
        let spacer = self.spacer;
        // Looked at without the mutable access, which counts as a change of
        // the child: at rest nothing is touched and the frame is skipped.
        let stale = self.children.iter().any(|child| {
            Some(child.id()) == spacer
                && child
                    .downcast_ref::<FlexContainer>()
                    .is_some_and(|gap| gap.style.width != width)
        });
        if !stale {
            return;
        }
        let mut changed = false;
        for child in &mut self.children {
            if spacer.is_none() || Some(child.id()) != spacer {
                continue;
            }
            if let Some(gap) = child.as_any_mut().downcast_mut::<FlexContainer>() {
                if gap.style.width != width {
                    gap.style.width = width.clone();
                    gap.mark_dirty(Dirty::LAYOUT);
                    changed = true;
                }
            }
        }
        if changed {
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Applies the locale (time text) and the direction (column alignment).
    fn restyle(&mut self) {
        let key = (self.locale, self.rtl);
        if self.styled == Some(key) {
            return;
        }
        self.styled = Some(key);
        let time = self.message.timestamp.time_label(self.locale);
        let time_id = self.time;
        let column_id = self.column;
        // Mine hugs the end side: the right in LTR, the left in RTL. The
        // engine mirrors the column in RTL, so the side is logical.
        let align = if self.message.author.is_me {
            iron_engine_core::layout::AlignItems::FlexEnd
        } else {
            iron_engine_core::layout::AlignItems::FlexStart
        };
        for child in &mut self.children {
            if Some(child.id()) != column_id {
                continue;
            }
            if let Some(column) = child.as_any_mut().downcast_mut::<FlexContainer>() {
                column.style.align_items = Some(align);
                column.mark_dirty(Dirty::LAYOUT);
                for part in &column.children {
                    for leaf in part.children() {
                        if Some(leaf.id()) == time_id {
                            if let Some(text) = leaf.as_any().downcast_ref::<Md3Text>() {
                                text.set_text(time.clone());
                            }
                        }
                    }
                }
            }
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    fn flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_gap(8.0)
            .with_padding(
                if self.position.starts_group() {
                    8.0
                } else {
                    2.0
                },
                12.0,
                2.0,
                12.0,
            )
            .with_align_items(iron_engine_core::layout::AlignItems::FlexStart)
    }
}

impl Widget for Md3ChatMessage {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.locale = ctx.locale;
        self.rtl = ctx.is_rtl();
        self.metrics = ctx.ui_metrics;
        self.assemble();
        self.restyle();
        self.sync_spacer();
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

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn update_layout_boxes(&mut self, boxes: &LayoutBoxes) {
        for child in &mut self.children {
            child.update_layout_boxes(boxes);
        }
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, rect)
                .with_label(self.accessible_label()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::model::{AttachmentInfo, ChatAuthor, ChatTimestamp};
    use crate::rich_text::Md3Markdown;
    use iron_engine_core::core::widget::tick_child;
    use md3_design::motion::CalendarDate;

    fn ana(text: &str) -> ChatMessage {
        ChatMessage::text(
            "m1",
            ChatAuthor::new("ana", "Ana"),
            ChatTimestamp::new(CalendarDate::new(2026, 11, 4), 14, 5),
            text,
        )
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    fn mounted(mut message: Md3ChatMessage, locale: Locale) -> Md3ChatMessage {
        let mut engine = LayoutEngine::new();
        message.layout(
            &mut engine,
            &CssContext::new(400.0, 300.0).with_locale(locale),
        );
        message
    }

    fn count<T: 'static>(widget: &dyn Widget) -> usize {
        usize::from(widget.as_any().is::<T>())
            + widget
                .children()
                .iter()
                .map(|c| count::<T>(c.as_ref()))
                .sum::<usize>()
    }

    fn texts(widget: &dyn Widget, out: &mut Vec<String>) {
        if let Some(text) = widget.as_any().downcast_ref::<Md3Text>() {
            out.push(text.text());
        }
        for child in widget.children() {
            texts(child.as_ref(), out);
        }
    }

    #[test]
    fn chat_message_reads_author_time_and_text_in_en_and_pt() {
        let message = mounted(Md3ChatMessage::new(ana("Good morning")), Locale::EnUs);
        assert_eq!(message.accessible_label(), "Ana, 2:05 PM, Good morning");
        let node = message.accessibility_node(LayoutRect::default());
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::Group)
        );
        let message = mounted(Md3ChatMessage::new(ana("Good morning")), Locale::PtBr);
        assert_eq!(
            message
                .accessibility_node(LayoutRect::default())
                .and_then(|n| n.label)
                .as_deref(),
            Some("Ana, 14:05, Good morning")
        );
    }

    #[test]
    fn chat_message_first_of_a_run_shows_avatar_name_and_time() {
        let first = mounted(Md3ChatMessage::new(ana("a")), Locale::PtBr);
        assert_eq!(count::<Md3Avatar>(&first), 1);
        let mut found = Vec::new();
        texts(&first, &mut found);
        assert_eq!(found, ["Ana", "14:05", "a"]);

        let middle = mounted(
            Md3ChatMessage::new(ana("b")).with_group_position(GroupPosition::Middle),
            Locale::PtBr,
        );
        assert_eq!(count::<Md3Avatar>(&middle), 0, "no avatar inside a run");
        let mut found = Vec::new();
        texts(&middle, &mut found);
        assert_eq!(found, ["b"]);

        let mine = ChatMessage {
            author: ChatAuthor::me("me", "Me"),
            ..ana("c")
        };
        let mine = mounted(Md3ChatMessage::new(mine), Locale::PtBr);
        assert_eq!(count::<Md3Avatar>(&mine), 0, "no avatar on my messages");
    }

    #[test]
    fn chat_message_text_is_selectable_and_markdown_uses_md3_markdown() {
        let message = mounted(Md3ChatMessage::new(ana("selecione")), Locale::EnUs);
        let mut found = Vec::new();
        fn selectable(widget: &dyn Widget, out: &mut Vec<bool>) {
            if let Some(text) = widget.as_any().downcast_ref::<Md3Text>() {
                if text.text() == "selecione" {
                    out.push(widget.is_focusable());
                }
            }
            for child in widget.children() {
                selectable(child.as_ref(), out);
            }
        }
        selectable(&message, &mut found);
        assert_eq!(found, [true], "the content text takes selection");

        let md = ChatMessage::markdown(
            "m2",
            ChatAuthor::new("ana", "Ana"),
            ChatTimestamp::default(),
            "**negrito**",
        );
        let message = mounted(Md3ChatMessage::new(md), Locale::EnUs);
        assert_eq!(count::<Md3Markdown>(&message), 1);
    }

    #[test]
    fn chat_message_shows_the_quote_and_the_attachments() {
        let message = ana("look")
            .with_reply_to(ChatReply::new("m0", "Bruno", "the file?"))
            .with_attachments(vec![
                AttachmentInfo::new("a1", "note.pdf").with_size(1_258_291),
                AttachmentInfo::new("a2", "photo.png"),
            ]);
        let message = mounted(Md3ChatMessage::new(message), Locale::PtBr);
        assert_eq!(count::<QuotePanel>(&message), 1);
        assert_eq!(count::<Md3Attachment>(&message), 2);
        let mut found = Vec::new();
        texts(&message, &mut found);
        assert!(found.contains(&"the file?".to_owned()), "{found:?}");
        assert!(found.contains(&"1,2 MB".to_owned()), "{found:?}");
    }

    #[test]
    fn chat_message_tick_is_false_at_rest() {
        let mut message = mounted(Md3ChatMessage::new(ana("x")), Locale::EnUs);
        for _ in 0..3 {
            let _ = tick_child(&mut message, 1.0 / 60.0);
        }
        assert!(!tick_child(&mut message, 1.0 / 60.0));
    }
}
