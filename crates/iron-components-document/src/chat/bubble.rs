//! # Chat bubble
//!
//! `Md3ChatBubble` draws the body of one [`ChatMessage`]:
//! - **alignment by author:** my messages sit on the trailing side and the
//!   others on the leading side (auto margin), mirrored under RTL;
//! - **grouping:** consecutive messages of one author share a run; the
//!   corners on the author's side shrink from 20 dp to 4 dp where the bubble
//!   joins its neighbors ([`GroupPosition`]: first, middle, last);
//! - **M3 colors:** mine on `primary_container` / `on_primary_container`,
//!   others on `surface_container_high` / `on_surface`;
//! - **state:** my messages show a state icon (sending, sent, read, failed);
//!   a failed one also shows a "Retry" text button (`chat_retry`, `on_retry`);
//! - **reactions:** filter chips (`Md3Chip`) under the text, toggled by click,
//!   named by `chat_reaction_template` ("👍: 3 reactions");
//! - **context menu:** right click, Shift+F10 or the Menu key open a menu
//!   with Copy (`copy_action`, through the widgets' clipboard, as
//!   `Md3CopyButton`) and Reply (`chat_reply`, `on_reply`).
//!
//! The text is selectable (`Md3Text` / `Md3Markdown` with selection). The
//! menu is a `PopupHost` with an `Md3ContextMenu`, like `Md3MenuButton`.
//!
//! Updates in place: a new state, new reactions or an edited text
//! (`with_state`, `with_reactions`, `with_content`, or a new version of the
//! message in `Md3MessageList`) keep the bubble and its text widget, so a
//! text selection and the focus survive. Reaction chips are matched by emoji:
//! the surviving ones keep their widget (and focus) and are relabeled, new
//! emojis add a chip and removed ones drop out. The state icon keeps its
//! widget (new symbol and color); "Retry" comes and goes with the failed
//! state.
//!
//! Zero work at rest: nothing ticks while the menu is closed and its fade has
//! ended.

use iron_engine_core::core::keyboard::vk;
use iron_engine_core::layout::engine::LayoutBoxes;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::color::Argb;

use iron_engine_core::core::accessibility::{
    announce, AccessibilityRole, AccessibleLive, AccessibleNode,
};
use iron_engine_core::core::dirty::{Dirty, DirtyFlags, RetainedContainer};
use iron_engine_core::core::interaction::WidgetHitBox;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{
    EventResponse, FlexContainer, TextDrawCommand, Widget, WidgetId,
};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::model::{
    reaction_label, ChatContent, ChatMessage, ChatReaction, GroupPosition, MessageState,
};
use crate::rich_text::Md3Markdown;
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::menus::menu::{Md3ContextMenu, Md3MenuItem};
use iron_controls::menus::menu_a11y::MenuIds;
use iron_controls::popup_host::PopupHost;
use iron_controls::selection::Md3Chip;
use iron_controls::text::Md3Text;
use iron_controls::widget_kit::expressive_support::shape;
use iron_controls::widget_kit::menu_nodes::{link_trigger, MenuNodes as _};
use iron_controls::widget_kit::primitives::Md3Icon;

// Virtual-key code of the Menu (context menu) key.
use iron_controls::widget_kit::expressive_support::KEY_CONTEXT_MENU as VK_APPS;
/// Virtual-key code of F10 (Shift+F10 opens the context menu).
const VK_F10: u32 = vk::F10;

const COPY_ITEM: &str = "copy";
const REPLY_ITEM: &str = "reply";

pub(crate) type IdCallback = Rc<dyn Fn(&str)>;
pub(crate) type ReactCallback = Rc<dyn Fn(&str, &str)>;

/// The callbacks a bubble (and a message, and the list) hands out, and the
/// content policy its Markdown is read with (the list's policy).
#[derive(Clone, Default)]
pub(crate) struct BubbleCallbacks {
    pub(crate) on_retry: Option<IdCallback>,
    pub(crate) on_reply: Option<IdCallback>,
    pub(crate) on_react: Option<ReactCallback>,
    pub(crate) policy: iron_text::ContentPolicy,
}

/// Corner radii `[top-left, top-right, bottom-right, bottom-left]` of a
/// bubble at `position` in its run, for its author's side. A bubble is the
/// `LargeIncreased` role; where it joins its neighbor in a run it is
/// `ExtraSmall`.
pub fn bubble_corner_radii(
    shape: &md3_design::shape::ShapeTokens,
    is_me: bool,
    position: GroupPosition,
    rtl: bool,
) -> [f32; 4] {
    let (full, joined_radius) = (
        shape.radius(md3_design::tokens::CornerRole::LargeIncreased, 0.0),
        shape.radius(md3_design::tokens::CornerRole::ExtraSmall, 0.0),
    );
    let (top, bottom) = match position {
        GroupPosition::Single => (false, false),
        GroupPosition::First => (false, true),
        GroupPosition::Middle => (true, true),
        GroupPosition::Last => (true, false),
    };
    let r = |joined: bool| {
        if joined {
            joined_radius
        } else {
            full
        }
    };
    // The author's side is the physical right for mine in LTR and for the
    // others in RTL.
    if is_me != rtl {
        [full, r(top), r(bottom), full]
    } else {
        [r(top), full, full, r(bottom)]
    }
}

/// Visible text of a reaction chip ("👍 3").
fn reaction_text(reaction: &ChatReaction) -> String {
    format!("{} {}", reaction.emoji, reaction.count)
}

/// The bubble's box: background, content, reactions and state row.
struct BubbleBody {
    id: WidgetId,
    is_me: bool,
    position: GroupPosition,
    rtl: bool,
    focused: bool,
    /// Where a context menu was asked for (pointer or keyboard).
    menu_request: Option<(f32, f32, bool)>,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for BubbleBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BubbleBody")
            .field("id", &self.id)
            .field("is_me", &self.is_me)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

impl BubbleBody {
    fn flex_style(&self) -> FlexDivStyle {
        let mut style = FlexDivStyle::col()
            .with_gap(4.0)
            .with_padding(10.0, 14.0, 10.0, 14.0);
        style.max_width = CssValue::Percent(80.0);
        style.min_width = CssValue::Dp(48.0);
        style.flex_shrink = 1.0;
        // Trailing: an auto margin on the physical left (LTR) pushes the
        // bubble to the right; RTL mirrors.
        if self.is_me != self.rtl {
            style.margin_left = CssValue::Auto;
        } else {
            style.margin_right = CssValue::Auto;
        }
        style
    }
}

impl Widget for BubbleBody {
    iron_engine_core::retained_container!(retained, children);

    fn id(&self) -> WidgetId {
        self.id
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        if self.rtl != ctx.is_rtl() {
            self.rtl = ctx.is_rtl();
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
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
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let scheme = theme.scheme();
        let fill = if self.is_me {
            scheme.primary_container
        } else {
            scheme.surface_container_high // style-variant: bubble fill by author (variant)
        };
        out.push(shape(
            rect,
            clip,
            bubble_corner_radii(&theme.tokens().shape, self.is_me, self.position, self.rtl),
            fill,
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

    fn is_focusable(&self) -> bool {
        true
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 2 } if rect.contains_point(x, y) => {
                self.menu_request = Some((x, y, false));
                EventResponse::Consumed
            }
            DomEventKind::KeyDown {
                key_code, shift, ..
            } if key_code == VK_APPS || (key_code == VK_F10 && shift) => {
                self.menu_request = Some((rect.x, rect.y + rect.height, true));
                EventResponse::Consumed
            }
            DomEventKind::Focus => {
                self.focused = true;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            _ => EventResponse::Ignored,
        }
    }
}

/// The bubble of one chat message (see the module).
pub struct Md3ChatBubble {
    host: PopupHost<BubbleBody, Md3ContextMenu>,
    message_id: String,
    content: ChatContent,
    content_bind: Option<Bind<ChatContent>>,
    reactions: Vec<ChatReaction>,
    reactions_bind: Option<Bind<Vec<ChatReaction>>>,
    state: MessageState,
    state_bind: Option<Bind<MessageState>>,
    callbacks: BubbleCallbacks,
    strings: &'static UiStrings,
    locale: Locale,
    /// Content, reactions or state changed since the parts were synced.
    pending: bool,
    /// What the mounted parts show (`None` before the first layout).
    mounted: Option<Mounted>,
    menu_ids: MenuIds,
}

/// What the mounted parts of a bubble show.
#[derive(Debug, Clone, PartialEq)]
struct Mounted {
    locale: Locale,
    /// Emojis of the reaction chips, in order (empty: no reaction row).
    emojis: Vec<String>,
}

impl std::fmt::Debug for Md3ChatBubble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3ChatBubble")
            .field("message_id", &self.message_id)
            .field("state", &self.state)
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

impl Md3ChatBubble {
    /// The bubble of `message` (alone in its run; see
    /// [`with_group_position`](Self::with_group_position)).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(message: &ChatMessage) -> Self {
        let body = BubbleBody {
            id: WidgetId::next(),
            is_me: message.author.is_me,
            position: GroupPosition::Single,
            rtl: false,
            focused: false,
            menu_request: None,
            children: Vec::new(),
            child_node_ids: Vec::new(),
            retained: RetainedContainer::new(),
        };
        Self {
            host: PopupHost::new(body, Md3ContextMenu::new(Vec::new())),
            message_id: message.id.clone(),
            content: message.content.clone(),
            content_bind: None,
            reactions: message.reactions.clone(),
            reactions_bind: None,
            state: message.state,
            state_bind: None,
            callbacks: BubbleCallbacks::default(),
            strings: UiStrings::of(Locale::default()),
            locale: Locale::default(),
            pending: true,
            mounted: None,
            menu_ids: MenuIds::default(),
        }
    }

    /// Fixes the widget id, so a rebuilt tree keeps focus and an open
    /// context menu.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.host.anchor_mut().id = id;
        self
    }

    /// Place in a run of consecutive messages of one author (corners).
    pub fn with_group_position(mut self, position: GroupPosition) -> Self {
        self.host.anchor_mut().position = position;
        self
    }

    /// Live delivery state (a signal updates the icon and the Retry action).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_state(mut self, state: impl Into<Prop<MessageState>>) -> Self {
        let (initial, bind) = state.into().into_parts();
        self.state = initial;
        let flags = self.host.anchor().retained.flags().clone();
        self.state_bind = bind.map(|bind| bind.marking(flags, Dirty::LAYOUT));
        self
    }

    /// Live text (a signal edits it in place: the text widget, its
    /// selection and its focus are kept while the kind, plain text or
    /// Markdown, stays the same).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_content(mut self, content: impl Into<Prop<ChatContent>>) -> Self {
        let (initial, bind) = content.into().into_parts();
        self.content = initial;
        let flags = self.host.anchor().retained.flags().clone();
        self.content_bind = bind.map(|bind| bind.marking(flags, Dirty::LAYOUT));
        self
    }

    /// Live reactions (a signal updates the chips in place while the emojis
    /// stay the same; a new or removed emoji rebuilds only the chip row).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_reactions(mut self, reactions: impl Into<Prop<Vec<ChatReaction>>>) -> Self {
        let (initial, bind) = reactions.into().into_parts();
        self.reactions = initial;
        let flags = self.host.anchor().retained.flags().clone();
        self.reactions_bind = bind.map(|bind| bind.marking(flags, Dirty::LAYOUT));
        self
    }

    /// Takes the text, reactions and state of a new version of the same
    /// message (same id), updating the mounted parts in place at the next
    /// layout.
    pub(crate) fn update(&mut self, message: &ChatMessage) {
        let mut changed = false;
        if self.content != message.content {
            self.content = message.content.clone();
            changed = true;
        }
        if self.reactions != message.reactions {
            self.reactions = message.reactions.clone();
            changed = true;
        }
        if self.state != message.state {
            self.state = message.state;
            changed = true;
        }
        if changed {
            self.pending = true;
            self.host
                .anchor()
                .retained
                .mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// Moves the bubble in its run (corners only).
    pub(crate) fn set_group_position(&mut self, position: GroupPosition) {
        let body = self.host.anchor_mut();
        if body.position != position {
            body.position = position;
            body.retained.mark(Dirty::PAINT);
        }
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

    /// A reaction chip toggled, called with the message id and the emoji.
    pub fn with_on_react(mut self, callback: impl Fn(&str, &str) + 'static) -> Self {
        self.callbacks.on_react = Some(Rc::new(callback));
        self
    }

    pub(crate) fn with_callbacks(mut self, callbacks: BubbleCallbacks) -> Self {
        self.callbacks = callbacks;
        self
    }

    /// Delivery state shown now.
    pub fn state(&self) -> MessageState {
        self.state
    }

    /// The bubble sits on the trailing side (my message).
    pub fn is_trailing(&self) -> bool {
        self.host.anchor().is_me
    }

    /// Corner radii `[tl, tr, br, bl]` for the direction of the last layout.
    pub fn corner_radii(&self, shape: &md3_design::shape::ShapeTokens) -> [f32; 4] {
        let body = self.host.anchor();
        bubble_corner_radii(shape, body.is_me, body.position, body.rtl)
    }

    /// The context menu is open.
    pub fn is_menu_open(&self) -> bool {
        self.host.is_open()
    }

    /// Opens the context menu (as the Menu key does).
    pub fn open_menu(&mut self) {
        self.host.anchor_mut().menu_request = Some((0.0, 0.0, true));
        self.serve_menu_request();
    }

    /// Runs a context-menu item by id (`"copy"` or `"reply"`).
    pub fn run_menu_item(&mut self, id: &str) {
        self.host.close();
        match id {
            COPY_ITEM => {
                let text = self.content.text().to_owned();
                if iron_controls::widget_kit::services::widget_clipboard()
                    .set_text(&text)
                    .is_ok()
                {
                    announce(self.strings.copied_notice, AccessibleLive::Polite);
                }
            }
            REPLY_ITEM => {
                if let Some(on_reply) = &self.callbacks.on_reply {
                    on_reply(&self.message_id);
                }
            }
            _ => {}
        }
        self.host.anchor().retained.mark(Dirty::PAINT);
    }

    fn menu_items(&self) -> Vec<Md3MenuItem> {
        let mut items =
            vec![Md3MenuItem::new(COPY_ITEM, self.strings.copy_action)
                .with_leading_icon("content_copy")];
        if self.callbacks.on_reply.is_some() {
            items.push(
                Md3MenuItem::new(REPLY_ITEM, self.strings.chat_reply).with_leading_icon("reply"),
            );
        }
        items
    }

    fn content_color(&self) -> md3_design::ColorRole {
        if self.host.anchor().is_me {
            md3_design::ColorRole::OnPrimaryContainer
        } else {
            md3_design::ColorRole::OnSurface
        }
    }

    /// Mounts the parts the first time and afterwards updates them in place:
    /// the content widget is kept (selection and focus survive) unless its
    /// kind changes, the reaction chips are matched by emoji (survivors keep
    /// their widget and focus), and the state row keeps its icon widget.
    fn sync(&mut self) {
        let is_me = self.host.anchor().is_me;
        let previous = self.mounted.take();
        let mut parts = std::mem::take(&mut self.host.anchor_mut().children).into_iter();
        let (old_content, old_reactions, old_state) = match &previous {
            Some(mounted) => (
                parts.next(),
                (!mounted.emojis.is_empty()).then(|| parts.next()).flatten(),
                is_me.then(|| parts.next()).flatten(),
            ),
            None => (None, None, None),
        };
        let mut children: Vec<Box<dyn Widget>> = Vec::with_capacity(3);
        children.push(match old_content {
            Some(mut content) => {
                if self.update_content(content.as_mut()) {
                    content
                } else {
                    self.build_content()
                }
            }
            None => self.build_content(),
        });
        let emojis: Vec<String> = self.reactions.iter().map(|r| r.emoji.clone()).collect();
        match old_reactions {
            Some(mut row) if !self.reactions.is_empty() => {
                let old = previous.as_ref().map_or(&[][..], |m| m.emojis.as_slice());
                self.update_chips(row.as_mut(), old);
                children.push(row);
            }
            // The last reaction went away: the row goes with it.
            Some(_) => {}
            None => children.extend(self.build_reactions()),
        }
        if is_me {
            children.push(match old_state {
                Some(mut row) => {
                    self.update_state_row(row.as_mut());
                    row
                }
                None => self.build_state_row(),
            });
        }
        self.mounted = Some(Mounted {
            locale: self.locale,
            emojis,
        });
        if previous.as_ref().is_none_or(|m| m.locale != self.locale) {
            let menu = self.menu_items();
            self.host.popup_mut().set_items(menu);
        }
        let body = self.host.anchor_mut();
        body.children = children;
        body.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Writes the current content into the mounted widget; `false` when the
    /// kind changed (plain text and Markdown use different widgets).
    fn update_content(&self, widget: &mut dyn Widget) -> bool {
        match &self.content {
            ChatContent::Text(text) => match widget.as_any().downcast_ref::<Md3Text>() {
                Some(label) => {
                    label.set_text(text.clone());
                    true
                }
                None => false,
            },
            ChatContent::Markdown(markdown) => {
                match widget.as_any_mut().downcast_mut::<Md3Markdown>() {
                    Some(view) => {
                        view.set_markdown(markdown);
                        true
                    }
                    None => false,
                }
            }
        }
    }

    fn build_content(&self) -> Box<dyn Widget> {
        match &self.content {
            ChatContent::Text(text) => Box::new(
                Md3Text::new(text.clone())
                    .with_role(TypeRole::BodyLarge)
                    .with_color_role(self.content_color())
                    .with_selectable(true),
            ),
            ChatContent::Markdown(markdown) => Box::new(
                Md3Markdown::new(markdown)
                    .with_content_policy(self.callbacks.policy.clone())
                    .with_selectable(true),
            ),
        }
    }

    /// Updates the chip row by key (the emoji): surviving chips keep their
    /// widget (and focus) and are relabeled, new emojis get a new chip and
    /// removed ones drop out; the row itself is kept.
    fn update_chips(&self, row: &mut dyn Widget, old_emojis: &[String]) {
        let Some(row) = row.as_any_mut().downcast_mut::<FlexContainer>() else {
            return;
        };
        let mut kept: Vec<(String, Box<dyn Widget>)> = old_emojis
            .iter()
            .cloned()
            .zip(std::mem::take(&mut row.children))
            .collect();
        let mut chips: Vec<Box<dyn Widget>> = Vec::with_capacity(self.reactions.len());
        for reaction in &self.reactions {
            let mut chip = match kept.iter().position(|(emoji, _)| *emoji == reaction.emoji) {
                Some(index) => kept.swap_remove(index).1,
                None => Box::new(self.build_chip(reaction)),
            };
            if let Some(chip) = chip.as_any_mut().downcast_mut::<Md3Chip>() {
                chip.set_label(reaction_text(reaction));
                chip.set_is_selected(reaction.mine);
                chip.set_accessible_label(Some(reaction_label(self.strings, reaction)));
            }
            chips.push(chip);
        }
        row.children = chips;
        row.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
    }

    fn build_chip(&self, reaction: &ChatReaction) -> Md3Chip {
        let id = self.message_id.clone();
        let emoji = reaction.emoji.clone();
        let on_react = self.callbacks.on_react.clone();
        Md3Chip::filter(reaction_text(reaction))
            .with_selected(reaction.mine)
            .with_accessible_label(reaction_label(self.strings, reaction))
            .with_on_change(move |_| {
                if let Some(on_react) = &on_react {
                    on_react(&id, &emoji);
                }
            })
    }

    fn build_reactions(&self) -> Option<Box<dyn Widget>> {
        if self.reactions.is_empty() {
            return None;
        }
        let mut row = FlexContainer::row();
        row.style = FlexDivStyle::row().with_gap(4.0);
        row.style.wrap = iron_engine_core::layout::FlexWrap::Wrap;
        for reaction in &self.reactions {
            row.add_child(self.build_chip(reaction));
        }
        Some(Box::new(row))
    }

    fn build_retry(&self) -> Md3Button {
        let id = self.message_id.clone();
        let on_retry = self.callbacks.on_retry.clone();
        Md3Button::new(self.strings.chat_retry, ButtonVariant::Text)
            .with_icon("refresh")
            .with_on_click(move || {
                if let Some(on_retry) = &on_retry {
                    on_retry(&id);
                }
            })
    }

    /// Symbol and color role of the state icon.
    fn state_icon(&self) -> (Option<char>, md3_design::ColorRole) {
        let symbol = md3_icons::find_symbol(self.state.icon()).map(|s| s.codepoint);
        let color = if self.state == MessageState::Failed {
            md3_design::ColorRole::Error
        } else {
            md3_design::ColorRole::OnPrimaryContainer
        };
        (symbol, color)
    }

    /// State icon, and "Retry" when the message failed (my messages).
    fn build_state_row(&self) -> Box<dyn Widget> {
        let mut row = FlexContainer::row();
        row.style = FlexDivStyle::row()
            .with_gap(4.0)
            .with_align_items(iron_engine_core::layout::AlignItems::Center);
        row.style.margin_left = CssValue::Auto;
        if self.state == MessageState::Failed {
            row.add_child(self.build_retry());
        }
        let icon = match md3_icons::find_symbol(self.state.icon()) {
            Some(symbol) => Md3Icon::from_symbol(symbol),
            None => Md3Icon::from_path(""),
        };
        let (_, color) = self.state_icon();
        row.add_child(icon.with_size(16.0).with_color_role(color));
        Box::new(row)
    }

    /// Updates the state row in place: the icon widget is kept (new symbol
    /// and color), "Retry" comes and goes with the failed state and is
    /// relabeled on a language change.
    fn update_state_row(&self, row: &mut dyn Widget) {
        let Some(row) = row.as_any_mut().downcast_mut::<FlexContainer>() else {
            return;
        };
        let failed = self.state == MessageState::Failed;
        let has_retry = row
            .children
            .first()
            .is_some_and(|c| c.as_any().is::<Md3Button>());
        if failed && !has_retry {
            row.children.insert(0, Box::new(self.build_retry()));
        } else if !failed && has_retry {
            row.children.remove(0);
        }
        if let Some(button) = row
            .children
            .first_mut()
            .and_then(|c| c.as_any_mut().downcast_mut::<Md3Button>())
        {
            if button.label() != self.strings.chat_retry {
                button.set_label(self.strings.chat_retry);
            }
        }
        let (symbol, color) = self.state_icon();
        if let Some(icon) = row
            .children
            .last_mut()
            .and_then(|c| c.as_any_mut().downcast_mut::<Md3Icon>())
        {
            let style = icon
                .material_symbol
                .map_or(md3_icons::MaterialSymbolStyle::Outlined, |(_, s)| s);
            icon.material_symbol = symbol.map(|codepoint| (codepoint, style));
            icon.color_role = Some(color);
            icon.color = None;
            icon.mark_dirty(Dirty::PAINT | Dirty::TEXT);
        }
        row.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Opens the menu asked for by the body (pointer or keyboard).
    fn serve_menu_request(&mut self) {
        let Some((x, y, keyboard)) = self.host.anchor_mut().menu_request.take() else {
            return;
        };
        if self.host.is_open() {
            return;
        }
        let menu = self.host.popup_mut();
        menu.set_x(x);
        menu.set_y(y);
        self.host.open();
        if keyboard {
            self.host.popup_mut().set_hovered_index(Some(0));
        }
        self.host.anchor().retained.mark(Dirty::PAINT);
    }

    /// A menu item chosen by the popup itself.
    fn serve_selection(&mut self) {
        if self.host.is_open() {
            return;
        }
        if let Some(id) = self.host.popup_mut().take_selected() {
            self.run_menu_item(&id);
        }
    }

    fn label(&self) -> String {
        self.content.shown_text(&self.callbacks.policy)
    }
}

impl Widget for Md3ChatBubble {
    fn dirty_flags(&self) -> Option<&DirtyFlags> {
        self.host.anchor().dirty_flags()
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        !self.state_bind.as_ref().is_some_and(Bind::has_pending)
            && !self.content_bind.as_ref().is_some_and(Bind::has_pending)
            && !self.reactions_bind.as_ref().is_some_and(Bind::has_pending)
            && self.host.anchor().layout_clean()
    }

    fn retains_paint(&self) -> bool {
        false
    }

    fn tick_idle(&self) -> bool {
        self.host.anchor().tick_idle() && !self.host.reveal_pending()
    }

    fn id(&self) -> WidgetId {
        self.host.anchor().id
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.state_bind.as_ref(), &wake);
        Bind::wake(self.content_bind.as_ref(), &wake);
        Bind::wake(self.reactions_bind.as_ref(), &wake);
        self.host.anchor_mut().set_wakeup_notifier(wake);
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.host.service_carry();
        self.host.popup_mut().set_ui_metrics(ctx.ui_metrics);
        self.host
            .set_glass(ctx.is_glass(md3_design::StyleSlot::Menu));
        if let Some(reduced) = engine.reduced_motion {
            self.host.set_reveal_reduced_motion(reduced);
        }
        if let Some(state) = self.state_bind.as_ref().and_then(Bind::take) {
            if state != self.state {
                self.state = state;
                self.pending = true;
            }
        }
        if let Some(content) = self.content_bind.as_ref().and_then(Bind::take) {
            if content != self.content {
                self.content = content;
                self.pending = true;
            }
        }
        if let Some(reactions) = self.reactions_bind.as_ref().and_then(Bind::take) {
            if reactions != self.reactions {
                self.reactions = reactions;
                self.pending = true;
            }
        }
        self.strings = ctx.strings();
        self.locale = ctx.locale;
        let relabel = self
            .mounted
            .as_ref()
            .is_none_or(|m| m.locale != self.locale);
        if std::mem::take(&mut self.pending) || relabel {
            self.sync();
        }
        self.host.anchor_mut().laid_out(engine, ctx)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.host.anchor().render(rect, clip, theme, out);
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        self.host.anchor().children()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.host.anchor_mut().children_mut()
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn requires_ordered_paint(&self) -> bool {
        self.host.visible()
    }

    fn ordered_paint(
        &self,
        _: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
    ) {
        self.host
            .ordered_popup_paint_themed(clip, theme, primitives, text, overlay, out);
    }

    fn has_open_popup(&self) -> bool {
        self.host.is_open()
    }

    fn overlay_uses_window_viewport(&self) -> bool {
        true
    }

    fn set_reduced_motion(&mut self, reduced: bool) {
        self.host.set_reveal_reduced_motion(reduced);
        self.host.anchor_mut().set_reduced_motion(reduced);
    }

    fn tick(&mut self, dt: f32) -> bool {
        self.host.tick_reveal(dt) | self.host.anchor_mut().tick(dt)
    }

    fn render_overlay(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.host.paint_popup(rect, clip, theme, out);
    }

    fn render_overlay_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        self.host.paint_popup_text(rect, clip, theme, out);
    }

    fn collect_overlay_hit_boxes(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        hits: &mut Vec<WidgetHitBox>,
        _: &mut LayoutBoxes,
    ) {
        self.host.popup_hit_boxes(rect, clip, hits);
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if let DomEventKind::AccessibilityItem { target, activate } = event.kind {
            let Some(index) = self
                .menu_ids
                .key_of(target)
                .and_then(|path| path.first().copied())
            else {
                return EventResponse::Ignored;
            };
            if !self.host.is_open() {
                return EventResponse::Ignored;
            }
            let Some(id) = self.host.popup().items().get(index).map(|i| i.id.clone()) else {
                return EventResponse::Ignored;
            };
            if activate {
                self.run_menu_item(&id);
            } else {
                self.host.popup_mut().set_hovered_index(Some(index));
            }
            return EventResponse::Consumed;
        }
        if matches!(event.kind, DomEventKind::Blur) {
            self.host.close();
        }
        let response = self.host.route_event(event, rect);
        self.serve_menu_request();
        self.serve_selection();
        response
    }

    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let body = self.host.anchor();
        let description = body
            .is_me
            .then(|| self.state.label(self.strings).to_owned());
        // The message opens its actions menu and keeps the focus while it is
        // open: it controls the menu and points to the lit item.
        let link = self.host.is_open().then(|| {
            self.host
                .popup()
                .menu_link(&mut |k: &[usize]| self.menu_ids.id(k))
        });
        let node = link_trigger(
            AccessibleNode::new(body.id, AccessibilityRole::Group, rect)
                .with_label(self.label())
                .with_description(description)
                .with_focusable(true)
                .with_focused(body.focused),
            link,
        );
        Some(match link {
            Some(link) => link.lead_focus(node),
            None => node,
        })
    }

    fn virtual_accessibility_nodes(&self, rect: LayoutRect) -> Vec<AccessibleNode> {
        let mut nodes = Vec::new();
        if self.host.is_open() {
            let menu = self.host.placed(rect, self.host.viewport());
            let mut id_of = |k: &[usize]| self.menu_ids.id(k);
            menu.push_menu_nodes(self.strings.menu, &mut id_of, &mut nodes);
        }
        nodes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::model::{ChatAuthor, ChatReaction, ChatTimestamp};
    use iron_controls::widget_kit::services::{
        install_widget_clipboard, widget_clipboard, ClipboardService,
    };
    use iron_engine_core::core::accessibility::take_announcements;
    use iron_engine_core::core::graph::Signal;
    use iron_engine_core::core::theme::TextDirection;
    use iron_engine_core::core::widget::tick_child;
    use md3_design::motion::CalendarDate;
    use std::cell::RefCell;

    fn message(is_me: bool) -> ChatMessage {
        let author = if is_me {
            ChatAuthor::me("me", "Me")
        } else {
            ChatAuthor::new("ana", "Ana")
        };
        ChatMessage::text(
            "m1",
            author,
            ChatTimestamp::new(CalendarDate::new(2026, 11, 4), 14, 5),
            "Hello!",
        )
    }

    fn lay_out(bubble: &mut Md3ChatBubble, locale: Locale, rtl: bool) -> LayoutBoxes {
        let mut parent = FlexContainer::col();
        parent.style = FlexDivStyle::col().with_width(CssValue::Dp(400.0));
        let mut ctx = CssContext::new(400.0, 600.0).with_locale(locale);
        if rtl {
            ctx.direction = TextDirection::Rtl;
        }
        let mut engine = LayoutEngine::default();
        engine.begin_pass(Some(ctx.ui_metrics));
        let child = bubble.layout(&mut engine, &ctx);
        let root = engine
            .create_flex_node(&parent.style, &ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(root, &[child]);
        let _ = engine.compute_layout(root, 400.0, 600.0);
        let rect = engine
            .get_layout_rect(child, iron_engine_core::layout::Point { x: 0.0, y: 0.0 })
            .unwrap_or_default();
        let mut boxes = LayoutBoxes::default();
        boxes.insert(bubble.id(), rect);
        boxes
    }

    #[test]
    fn chat_bubble_aligns_by_author_and_mirrors_in_rtl() {
        let mut mine = Md3ChatBubble::new(&message(true));
        let rect = lay_out(&mut mine, Locale::EnUs, false)[&mine.id()];
        assert!(
            (rect.x + rect.width - 400.0).abs() < 0.5,
            "mine trailing: {rect:?}"
        );
        let rect = lay_out(&mut mine, Locale::EnUs, true)[&mine.id()];
        assert!(rect.x.abs() < 0.5, "mine on the left in RTL: {rect:?}");

        let mut other = Md3ChatBubble::new(&message(false));
        let rect = lay_out(&mut other, Locale::EnUs, false)[&other.id()];
        assert!(rect.x.abs() < 0.5, "other leading: {rect:?}");
        let rect = lay_out(&mut other, Locale::EnUs, true)[&other.id()];
        assert!(
            (rect.x + rect.width - 400.0).abs() < 0.5,
            "other on the right in RTL: {rect:?}"
        );
    }

    #[test]
    fn chat_bubble_grouping_adjusts_the_corners() {
        let shape = md3_design::shape::ShapeTokens::default();
        let (r, j) = (20.0, 4.0);
        // Mine, LTR: the right side joins.
        assert_eq!(
            bubble_corner_radii(&shape, true, GroupPosition::Single, false),
            [r, r, r, r]
        );
        assert_eq!(
            bubble_corner_radii(&shape, true, GroupPosition::First, false),
            [r, r, j, r]
        );
        assert_eq!(
            bubble_corner_radii(&shape, true, GroupPosition::Middle, false),
            [r, j, j, r]
        );
        assert_eq!(
            bubble_corner_radii(&shape, true, GroupPosition::Last, false),
            [r, j, r, r]
        );
        // Others, LTR: the left side joins.
        assert_eq!(
            bubble_corner_radii(&shape, false, GroupPosition::First, false),
            [r, r, r, j]
        );
        assert_eq!(
            bubble_corner_radii(&shape, false, GroupPosition::Middle, false),
            [j, r, r, j]
        );
        assert_eq!(
            bubble_corner_radii(&shape, false, GroupPosition::Last, false),
            [j, r, r, r]
        );
        // RTL mirrors.
        assert_eq!(
            bubble_corner_radii(&shape, true, GroupPosition::Middle, true),
            [j, r, r, j]
        );
        let mut bubble =
            Md3ChatBubble::new(&message(true)).with_group_position(GroupPosition::Middle);
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        assert_eq!(bubble.corner_radii(&shape), [r, j, j, r]);
    }

    #[test]
    fn chat_bubble_paints_m3_role_colors() {
        let theme = ThemeManager::default();
        let rect = LayoutRect::new(0.0, 0.0, 200.0, 40.0);
        for (is_me, want) in [
            (true, theme.scheme().primary_container),
            (false, theme.scheme().surface_container_high),
        ] {
            let mut bubble = Md3ChatBubble::new(&message(is_me));
            let _ = lay_out(&mut bubble, Locale::EnUs, false);
            let mut out = Vec::new();
            bubble.render(rect, rect, &theme, &mut out);
            assert_eq!(
                out.first().map(|p| p.bg_color),
                Some(want.to_linear_f32_rgba())
            );
        }
    }

    fn texts(widget: &dyn Widget, out: &mut Vec<String>) {
        if let Some(button) = widget.as_any().downcast_ref::<Md3Button>() {
            out.push(button.label().to_owned());
        }
        for child in widget.children() {
            texts(child.as_ref(), out);
        }
    }

    fn find<T: 'static>(widget: &mut dyn Widget) -> Option<&mut T> {
        if widget.as_any().is::<T>() {
            return widget.as_any_mut().downcast_mut::<T>();
        }
        for child in widget.children_mut() {
            if let Some(found) = find::<T>(child.as_mut()) {
                return Some(found);
            }
        }
        None
    }

    #[test]
    fn chat_bubble_failed_state_offers_retry() {
        let retried = Rc::new(RefCell::new(Vec::<String>::new()));
        let log = retried.clone();
        let state = Signal::new(MessageState::Sending);
        let mut bubble = Md3ChatBubble::new(&message(true))
            .with_state(state)
            .with_on_retry(move |id| log.borrow_mut().push(id.to_owned()));
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        let mut found = Vec::new();
        texts(&bubble, &mut found);
        assert!(found.is_empty(), "no Retry while sending: {found:?}");
        let node = bubble.accessibility_node(LayoutRect::default());
        assert_eq!(node.and_then(|n| n.description).as_deref(), Some("Sending"));

        state.set(MessageState::Failed);
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        assert_eq!(bubble.state(), MessageState::Failed);
        let mut found = Vec::new();
        texts(&bubble, &mut found);
        assert_eq!(found, ["Retry"]);
        let node = bubble.accessibility_node(LayoutRect::default());
        assert_eq!(
            node.and_then(|n| n.description).as_deref(),
            Some("Not sent")
        );
        let retry = find::<Md3Button>(&mut bubble).map(|b| b.id());
        let rect = LayoutRect::new(0.0, 0.0, 100.0, 40.0);
        if let Some(id) = retry {
            bubble.dispatch_event_to_target(id, &DomEvent::click(10.0, 10.0), rect);
        }
        assert_eq!(*retried.borrow(), ["m1"]);

        let _ = lay_out(&mut bubble, Locale::PtBr, false);
        let mut found = Vec::new();
        texts(&bubble, &mut found);
        assert_eq!(found, ["Tentar de novo"]);
    }

    #[test]
    fn chat_bubble_reaction_chip_toggles_and_reports() {
        let reacted = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
        let log = reacted.clone();
        let msg = message(false).with_reactions(vec![
            ChatReaction::new("👍", 3, false),
            ChatReaction::new("❤", 1, true),
        ]);
        let mut bubble = Md3ChatBubble::new(&msg).with_on_react(move |id, emoji| {
            log.borrow_mut().push((id.to_owned(), emoji.to_owned()))
        });
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        let chip =
            find::<Md3Chip>(&mut bubble).map(|c| (c.id, c.label().to_owned(), c.is_selected()));
        assert!(chip.is_some(), "a reaction chip");
        let Some((chip_id, label, selected)) = chip else {
            return;
        };
        assert_eq!(label, "👍 3");
        assert!(!selected);
        let node =
            find::<Md3Chip>(&mut bubble).and_then(|c| c.accessibility_node(LayoutRect::default()));
        assert_eq!(
            node.as_ref().map(|n| n.role),
            Some(AccessibilityRole::CheckBox)
        );
        assert_eq!(
            node.and_then(|n| n.label).as_deref(),
            Some("👍: 3 reactions")
        );
        let rect = LayoutRect::new(0.0, 0.0, 80.0, 32.0);
        bubble.dispatch_event_to_target(chip_id, &DomEvent::click(10.0, 10.0), rect);
        assert_eq!(*reacted.borrow(), [("m1".to_owned(), "👍".to_owned())]);
        assert_eq!(
            find::<Md3Chip>(&mut bubble).map(|c| c.is_selected()),
            Some(true)
        );

        let _ = lay_out(&mut bubble, Locale::PtBr, false);
        let node =
            find::<Md3Chip>(&mut bubble).and_then(|c| c.accessibility_node(LayoutRect::default()));
        assert_eq!(node.and_then(|n| n.label).as_deref(), Some("👍: 3 reações"));
    }

    #[test]
    fn chat_bubble_context_menu_copies_and_replies() {
        install_widget_clipboard(ClipboardService::new_isolated());
        let _ = take_announcements();
        let replied = Rc::new(RefCell::new(Vec::<String>::new()));
        let log = replied.clone();
        let mut bubble = Md3ChatBubble::new(&message(false))
            .with_on_reply(move |id| log.borrow_mut().push(id.to_owned()));
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        let rect = LayoutRect::new(0.0, 0.0, 200.0, 40.0);
        let id = bubble.id();
        bubble.dispatch_event_to_target(id, &DomEvent::pointer_down(10.0, 10.0, 2), rect);
        assert!(bubble.is_menu_open());
        let labels: Vec<String> = bubble
            .host
            .popup()
            .items()
            .iter()
            .map(|i| i.label.clone())
            .collect();
        assert_eq!(labels, ["Copy", "Reply"]);
        let nodes = bubble.virtual_accessibility_nodes(rect);
        // The `Menu` (APG menu button), then its two items inside it.
        assert_eq!(nodes.len(), 3, "menu and items published while open");
        assert_eq!(nodes[0].role, AccessibilityRole::Menu);
        assert!(nodes[1..]
            .iter()
            .all(|n| n.virtual_parent == Some(nodes[0].id)));
        bubble.run_menu_item("copy");
        assert!(!bubble.is_menu_open());
        assert_eq!(
            widget_clipboard().get_text().ok().as_deref(),
            Some("Hello!")
        );
        let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
        assert_eq!(said, ["Copied"]);

        // Shift+F10 opens it from the keyboard; Reply calls back.
        bubble.dispatch_event_to_target(
            id,
            &DomEvent::new(DomEventKind::KeyDown {
                key_code: 121,
                ctrl: false,
                shift: true,
                alt: false,
            }),
            rect,
        );
        assert!(bubble.is_menu_open());
        let reply_id = nodes.get(2).map(|n| n.id);
        if let Some(target) = reply_id {
            bubble.dispatch_event_to_target(
                id,
                &DomEvent::new(DomEventKind::AccessibilityItem {
                    target,
                    activate: true,
                }),
                rect,
            );
        }
        assert_eq!(*replied.borrow(), ["m1"]);
        assert!(!bubble.is_menu_open());
    }

    fn text_id(bubble: &Md3ChatBubble) -> Option<(WidgetId, String)> {
        bubble
            .children()
            .first()
            .and_then(|c| c.as_any().downcast_ref::<Md3Text>())
            .map(|t| (t.id(), t.text()))
    }

    fn chip(bubble: &Md3ChatBubble) -> Option<(WidgetId, String, bool)> {
        bubble
            .children()
            .get(1)
            .and_then(|row| row.children().first())
            .and_then(|c| c.as_any().downcast_ref::<Md3Chip>())
            .map(|c| (c.id, c.label().to_owned(), c.is_selected()))
    }

    /// (id, label, focused) of every reaction chip.
    fn chips(bubble: &Md3ChatBubble) -> Vec<(WidgetId, String, Option<bool>)> {
        fn walk(w: &dyn Widget, out: &mut Vec<(WidgetId, String, Option<bool>)>) {
            if let Some(c) = w.as_any().downcast_ref::<Md3Chip>() {
                let focused = c
                    .accessibility_node(LayoutRect::default())
                    .map(|n| n.is_focused);
                out.push((c.id, c.label().to_owned(), focused));
            }
            for child in w.children() {
                walk(child.as_ref(), out);
            }
        }
        let mut out = Vec::new();
        walk(bubble, &mut out);
        out
    }

    /// The state icon: id and symbol.
    fn state_icon(bubble: &Md3ChatBubble) -> Option<(WidgetId, Option<char>)> {
        bubble
            .children()
            .last()
            .and_then(|row| row.children().last())
            .and_then(|c| c.as_any().downcast_ref::<Md3Icon>())
            .map(|i| (i.id, i.material_symbol.map(|s| s.0)))
    }

    #[test]
    fn chat_bubble_state_row_updates_in_place() {
        let state = Signal::new(MessageState::Sending);
        let mut bubble = Md3ChatBubble::new(&message(true)).with_state(state);
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        let symbol = |name| md3_icons::find_symbol(name).map(|s| s.codepoint);
        let icon = state_icon(&bubble);
        assert_eq!(icon.map(|i| i.1), Some(symbol("schedule")));
        let icon_id = icon.map(|i| i.0);
        let row = bubble.children().last().map(|r| r.id());

        state.set(MessageState::Failed);
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        assert_eq!(state_icon(&bubble), icon_id.map(|id| (id, symbol("error"))));
        assert_eq!(bubble.children().last().map(|r| r.id()), row, "same row");
        let mut found = Vec::new();
        texts(&bubble, &mut found);
        assert_eq!(found, ["Retry"]);
        let _ = lay_out(&mut bubble, Locale::PtBr, false);
        let mut found = Vec::new();
        texts(&bubble, &mut found);
        assert_eq!(found, ["Tentar de novo"], "relabeled in place");

        state.set(MessageState::Read);
        let _ = lay_out(&mut bubble, Locale::PtBr, false);
        assert_eq!(
            state_icon(&bubble),
            icon_id.map(|id| (id, symbol("done_all")))
        );
        let mut found = Vec::new();
        texts(&bubble, &mut found);
        assert!(found.is_empty(), "Retry goes away: {found:?}");
    }

    #[test]
    fn chat_bubble_signals_update_state_reactions_and_text_in_place() {
        let state = Signal::new(MessageState::Sending);
        let reactions = Signal::new(vec![ChatReaction::new("👍", 1, false)]);
        let content = Signal::new(ChatContent::Text("Hello!".into()));
        let mut bubble = Md3ChatBubble::new(&message(true))
            .with_state(state)
            .with_reactions(reactions)
            .with_content(content);
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        let text = text_id(&bubble).map(|t| t.0);
        let first_chip = chip(&bubble);
        assert_eq!(first_chip.as_ref().map(|c| c.1.as_str()), Some("👍 1"));

        state.set(MessageState::Read);
        reactions.set(vec![ChatReaction::new("👍", 2, true)]);
        content.set(ChatContent::Text("Hello, edited".into()));
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        assert_eq!(bubble.state(), MessageState::Read);
        assert_eq!(
            text_id(&bubble),
            text.map(|id| (id, "Hello, edited".to_owned())),
            "same text widget, new text"
        );
        assert_eq!(
            chip(&bubble),
            first_chip.as_ref().map(|c| (c.0, "👍 2".to_owned(), true)),
            "same chip, relabeled"
        );

        // Emojis come and go by key: the row and the surviving chip stay,
        // and the focused chip keeps its focus.
        let thumbs = first_chip.as_ref().map(|c| c.0);
        let row = bubble.children().get(1).map(|r| r.id());
        if let Some(id) = thumbs {
            bubble.dispatch_event_to_target(
                id,
                &DomEvent::new(DomEventKind::Focus),
                LayoutRect::new(0.0, 0.0, 80.0, 32.0),
            );
        }
        let focused = |bubble: &Md3ChatBubble, emoji: &str| {
            chips(bubble)
                .into_iter()
                .find(|c| c.1.starts_with(emoji))
                .and_then(|c| c.2)
        };
        assert_eq!(focused(&bubble, "👍"), Some(true));
        reactions.set(vec![
            ChatReaction::new("❤", 1, false),
            ChatReaction::new("👍", 2, true),
        ]);
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        assert_eq!(text_id(&bubble).map(|t| t.0), text);
        assert_eq!(bubble.children().get(1).map(|r| r.id()), row, "same row");
        let now = chips(&bubble);
        assert_eq!(
            now.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(),
            ["❤ 1", "👍 2"]
        );
        assert_eq!(now.get(1).map(|c| c.0), thumbs, "the 👍 chip survives");
        assert_eq!(focused(&bubble, "👍"), Some(true), "and keeps its focus");
        let heart = now.first().map(|c| c.0);
        reactions.set(vec![ChatReaction::new("❤", 3, false)]);
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        let now = chips(&bubble);
        assert_eq!(
            now.iter().map(|c| (c.0, c.1.as_str())).collect::<Vec<_>>(),
            heart.map(|id| (id, "❤ 3")).into_iter().collect::<Vec<_>>()
        );
        assert_eq!(bubble.children().get(1).map(|r| r.id()), row);
        reactions.set(Vec::new());
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        assert!(chips(&bubble).is_empty(), "no reactions: no row");

        // Markdown needs another widget.
        content.set(ChatContent::Markdown("**x**".into()));
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        assert!(bubble
            .children()
            .first()
            .is_some_and(|c| c.as_any().is::<Md3Markdown>()));
    }

    #[test]
    fn chat_bubble_tick_is_false_at_rest() {
        let mut bubble = Md3ChatBubble::new(
            &message(true).with_reactions(vec![ChatReaction::new("👍", 1, false)]),
        );
        let _ = lay_out(&mut bubble, Locale::EnUs, false);
        for _ in 0..3 {
            let _ = tick_child(&mut bubble, 1.0 / 60.0);
        }
        assert!(!tick_child(&mut bubble, 1.0 / 60.0));
    }
}
