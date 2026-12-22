//! # Message list
//!
//! `Md3MessageList` shows a `Signal<Vec<ChatMessage>>` (any
//! `Prop<Vec<ChatMessage>>`) in a variable-height [`VirtualList`]: only the
//! visible rows (plus overscan) are mounted, so 100 000 messages cost the
//! same as 30. Rows are keyed by the message id; a row whose message and
//! place in its run did not change is handed back as it was, and a new
//! version of the same message (state, reactions, edited text, time, upload
//! progress, or a corner change in its run) updates the mounted row in place,
//! keeping its widgets, text selection and focus
//! ([`Md3ChatMessage::set_message`]).
//!
//! Between the messages the list inserts a date separator at each new day
//! and an "Unread messages" line before
//! [`with_unread_from`](Md3MessageList::with_unread_from); consecutive
//! messages of one author form a run (avatar and name once, joined corners).
//!
//! Scrolling:
//! - **sticks to the bottom** while the user is at the bottom: a new message
//!   scrolls into view and is announced politely;
//! - **scrolled up**, new messages do not move the view: the first visible
//!   row keeps its place, and a floating "{0} new messages" button
//!   (`chat_new_messages_template`) appears; it jumps to the end;
//! - **reaching the top** calls [`with_load_older`](Md3MessageList::with_load_older)
//!   once; the prepended messages keep the visible anchor (the same row
//!   stays under the same pixel);
//! - a list rebuilt by the app with the same id (`with_id`, or inside
//!   `keyed`) less than half a second later keeps its scroll position, as an
//!   open popup does (`popup_carry`).
//!
//! Accessibility: the virtual list is a `List` named `chat_messages_label`;
//! each row is a virtual item read "author, time, text" (markers read their
//! text). Announcements happen only while the list is at the bottom.
//!
//! Zero work at rest: nothing ticks; data changes arrive through the bind,
//! scrolling is paint only inside the mounted window.

use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use iron_engine_core::layout::NodeId;
use md3_design::motion::CalendarDate;

use iron_engine_core::core::accessibility::{announce, AccessibleLive, AccessibleNode};
use iron_engine_core::core::dirty::{Dirty, RetainedContainer};
use iron_engine_core::core::prop::{Bind, Prop};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::{LayoutEngine, LayoutRect};
use iron_engine_core::locale::Locale;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;

use super::bubble::{BubbleCallbacks, IdCallback};
use super::marker::Md3ChatMarker;
use super::message::Md3ChatMessage;
use super::model::{
    chat_date_label, hash_key, new_messages_label, utc_today, ChatMessage, GroupPosition,
};
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::virtual_list::{ItemExtent, VirtualItemProvider, VirtualList};
use iron_controls::widget_kit::popup_carry::RebuildSlots;

/// Distance from the bottom (dp) that still counts as "at the bottom".
pub const STICK_SLOP: f32 = 24.0;
/// Distance from the top (dp) that asks for older messages.
const LOAD_SLOP: f32 = 48.0;
/// Rows handed back and kept for reuse.
const POOL_LIMIT: usize = 64;

/// One row of the list.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Row {
    Date(CalendarDate),
    Unread,
    Message(usize),
}

/// The data the provider reads (shared with the widget).
struct Feed {
    messages: Vec<ChatMessage>,
    rows: Vec<Row>,
    keys: Vec<u64>,
    positions: Vec<GroupPosition>,
    unread_from: Option<String>,
    today: CalendarDate,
    locale: Locale,
    callbacks: BubbleCallbacks,
    on_open: Option<IdCallback>,
    on_download: Option<IdCallback>,
    /// Rows handed back by the list: (message, position, widget) by key.
    pool: HashMap<u64, (ChatMessage, GroupPosition, Box<dyn Widget>)>,
    /// False while the content policy changes: rows handed back are dropped
    /// and none is reused, so every row is read again under the new policy.
    reuse_rows: bool,
}

impl Feed {
    fn rebuild(&mut self) {
        let mut rows = Vec::with_capacity(self.messages.len() + 8);
        let mut day: Option<CalendarDate> = None;
        for (index, message) in self.messages.iter().enumerate() {
            if day != Some(message.timestamp.date) {
                day = Some(message.timestamp.date);
                rows.push(Row::Date(message.timestamp.date));
            }
            if self.unread_from.as_deref() == Some(message.id.as_str()) {
                rows.push(Row::Unread);
            }
            rows.push(Row::Message(index));
        }
        let author = |row: Option<&Row>| match row {
            Some(Row::Message(i)) => self.messages.get(*i).map(|m| m.author.id.as_str()),
            _ => None,
        };
        let mut positions = Vec::with_capacity(rows.len());
        let mut keys = Vec::with_capacity(rows.len());
        for (i, row) in rows.iter().enumerate() {
            let here = author(Some(row));
            let before = i.checked_sub(1).and_then(|p| author(rows.get(p)));
            let after = author(rows.get(i + 1));
            positions.push(match here {
                Some(id) => GroupPosition::from_neighbors(before == Some(id), after == Some(id)),
                None => GroupPosition::Single,
            });
            // A marker is keyed by the message it precedes: when older
            // messages of the same day arrive, the separator moves up and
            // is a new row, so it never steals the scroll anchor.
            let next_message = || {
                rows.iter().skip(i + 1).find_map(|r| match r {
                    Row::Message(m) => self.messages.get(*m).map(|m| m.id.as_str()),
                    _ => None,
                })
            };
            keys.push(match row {
                Row::Date(d) => hash_key(("chat-date", d.year, d.month, d.day, next_message())),
                Row::Unread => hash_key(("chat-unread", next_message())),
                Row::Message(i) => self.messages.get(*i).map_or(0, ChatMessage::key),
            });
        }
        self.rows = rows;
        self.positions = positions;
        self.keys = keys;
    }

    fn summary(&self, index: usize) -> String {
        match self.rows.get(index) {
            Some(Row::Date(date)) => chat_date_label(*date, self.today, self.locale),
            Some(Row::Unread) => self.locale.strings().chat_unread.to_owned(),
            Some(Row::Message(i)) => self
                .messages
                .get(*i)
                .map(|m| m.accessible_label_with_policy(self.locale, &self.callbacks.policy))
                .unwrap_or_default(),
            None => String::new(),
        }
    }
}

struct ChatProvider(Rc<RefCell<Feed>>);

impl VirtualItemProvider for ChatProvider {
    fn len(&self) -> usize {
        self.0.borrow().rows.len()
    }

    fn key(&self, index: usize) -> u64 {
        self.0.borrow().keys.get(index).copied().unwrap_or(0)
    }

    fn estimate_height(&self, index: usize) -> f32 {
        let feed = self.0.borrow();
        match feed.rows.get(index) {
            Some(Row::Message(i)) => {
                let Some(message) = feed.messages.get(*i) else {
                    return 48.0;
                };
                let first = feed.positions.get(index).is_some_and(|p| p.starts_group());
                let mut height = if first { 68.0 } else { 48.0 };
                if message.reply_to.is_some() {
                    height += 48.0;
                }
                if !message.reactions.is_empty() {
                    height += 36.0;
                }
                height + 68.0 * message.attachments.len() as f32
            }
            _ => 36.0,
        }
    }

    fn build(&mut self, index: usize) -> Box<dyn Widget> {
        let mut feed = self.0.borrow_mut();
        let key = feed.keys.get(index).copied().unwrap_or(0);
        let position = feed.positions.get(index).copied().unwrap_or_default();
        match feed.rows.get(index).copied() {
            Some(Row::Date(date)) => Box::new(Md3ChatMarker::date(date).with_today(feed.today)),
            Some(Row::Unread) => Box::new(Md3ChatMarker::unread()),
            Some(Row::Message(i)) => {
                let Some(message) = feed.messages.get(i).cloned() else {
                    return Box::new(FlexContainer::col());
                };
                let pooled = if feed.reuse_rows {
                    feed.pool.remove(&key)
                } else {
                    None
                };
                if let Some((kept, kept_position, mut widget)) = pooled {
                    if kept == message && kept_position == position {
                        return widget;
                    }
                    // Same message id: a new state, reactions, text or
                    // progress update the row in place (selection and focus
                    // survive); only a new author, quote or attachments
                    // remount it.
                    if let Some(chat) = widget.as_any_mut().downcast_mut::<Md3ChatMessage>() {
                        if chat.set_group_position(position) && chat.set_message(message.clone()) {
                            return widget;
                        }
                    }
                }
                Box::new(
                    Md3ChatMessage::new(message)
                        .with_group_position(position)
                        .with_shared_callbacks(
                            feed.callbacks.clone(),
                            feed.on_open.clone(),
                            feed.on_download.clone(),
                        ),
                )
            }
            None => Box::new(FlexContainer::col()),
        }
    }

    fn release(&mut self, key: u64, widget: Box<dyn Widget>) {
        let Some(chat) = widget.as_any().downcast_ref::<Md3ChatMessage>() else {
            return;
        };
        let entry = (chat.message().clone(), chat.group_position());
        let mut feed = self.0.borrow_mut();
        if !feed.reuse_rows {
            return;
        }
        if feed.pool.len() >= POOL_LIMIT {
            feed.pool.clear();
        }
        feed.pool.insert(key, (entry.0, entry.1, widget));
    }

    fn accessibility_summary(&self, index: usize) -> String {
        self.0.borrow().summary(index)
    }
}

/// Scroll state carried across the app's rebuild.
#[derive(Debug, Clone, Copy)]
struct Carried {
    /// Exact (`f64`), so a rebuilt list comes back to the dp.
    offset: f64,
    /// The first visible message row (key) and the offset inside it.
    anchor: Option<(u64, f32)>,
    stick: bool,
    unseen: usize,
}

iron_thread_store::thread_store! {
    // The rebuild is told by layout runs, as `OpenCarry`.
    static CARRIED: RefCell<RebuildSlots<Carried>> = const { RefCell::new(RebuildSlots::new()) };
}

/// A chat history in a virtual list (see the module).
pub struct Md3MessageList {
    id: WidgetId,
    feed: Rc<RefCell<Feed>>,
    items: Option<Bind<Vec<ChatMessage>>>,
    unread: Option<Bind<Option<String>>>,
    on_load_older: Option<Rc<dyn Fn()>>,
    loading_older: bool,
    stick: bool,
    unseen: usize,
    jump: Rc<Cell<bool>>,
    fresh: bool,
    restore: Option<Carried>,
    /// Row (key) kept under the same pixel while the list is scrolled up.
    pin: Option<(u64, f32)>,
    locale: Option<Locale>,
    /// Sizes of the theme the measured heights belong to.
    measured_for: Option<(md3_design::ChatMetrics, md3_design::RichTextMetrics)>,
    height: Option<f32>,
    children: Vec<Box<dyn Widget>>,
    child_node_ids: Vec<NodeId>,
    retained: RetainedContainer,
}

impl std::fmt::Debug for Md3MessageList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Md3MessageList")
            .field("id", &self.id)
            .field("messages", &self.feed.borrow().messages.len())
            .field("stick", &self.stick)
            .field("unseen", &self.unseen)
            .finish_non_exhaustive()
    }
}

impl Md3MessageList {
    /// A list of `messages` (fixed, or a signal the app appends to).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(messages: impl Into<Prop<Vec<ChatMessage>>>) -> Self {
        let retained = RetainedContainer::new();
        let (initial, bind) = messages.into().into_parts();
        let items = bind.map(|bind| bind.marking(retained.flags().clone(), Dirty::LAYOUT));
        let feed = Rc::new(RefCell::new(Feed {
            messages: initial,
            rows: Vec::new(),
            keys: Vec::new(),
            positions: Vec::new(),
            unread_from: None,
            today: utc_today(),
            locale: Locale::default(),
            callbacks: BubbleCallbacks::default(),
            on_open: None,
            on_download: None,
            pool: HashMap::new(),
            reuse_rows: true,
        }));
        feed.borrow_mut().rebuild();
        let list = VirtualList::new(ChatProvider(feed.clone()), ItemExtent::Variable)
            .with_label(Locale::default().strings().chat_messages_label);
        Self {
            id: WidgetId::next(),
            feed,
            items,
            unread: None,
            on_load_older: None,
            loading_older: false,
            stick: true,
            unseen: 0,
            jump: Rc::default(),
            fresh: true,
            restore: None,
            pin: None,
            locale: None,
            measured_for: None,
            height: None,
            children: vec![Box::new(list)],
            child_node_ids: Vec::new(),
            retained,
        }
    }

    with_id_builder!();

    /// Inserts the "Unread messages" line before the message with this id
    /// (a signal moves it).
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn with_unread_from(mut self, id: impl Into<Prop<Option<String>>>) -> Self {
        let (initial, bind) = id.into().into_parts();
        self.unread = bind.map(|bind| bind.marking(self.retained.flags().clone(), Dirty::LAYOUT));
        self.feed.borrow_mut().unread_from = initial;
        self.refresh_rows();
        self
    }

    /// Called once each time the user reaches the top; prepend the older
    /// messages to the signal (the view keeps its anchor).
    pub fn with_load_older(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_load_older = Some(Rc::new(callback));
        self
    }

    /// The local "today" of the date separators (default: the UTC day).
    pub fn with_today(self, today: CalendarDate) -> Self {
        self.feed.borrow_mut().today = today;
        self
    }

    /// Fixed viewport height (default: 100% of the parent).
    pub fn with_height(mut self, height: f32) -> Self {
        self.height = Some(height);
        if let Some(list) = self.list_mut() {
            list.style.height = CssValue::Dp(height);
        }
        self
    }

    /// What the Markdown messages may let through (links, images, embedded
    /// HTML), the same policy as `Md3Markdown`: the default is the safe one.
    /// Rows are read again with it, and their labels read the text shown
    /// under it.
    pub fn with_content_policy(mut self, policy: iron_text::ContentPolicy) -> Self {
        self.set_content_policy(policy);
        self
    }

    /// Changes the content policy while the list is shown. The mounted rows
    /// are built again once; the same policy again does nothing.
    pub fn set_content_policy(&mut self, policy: iron_text::ContentPolicy) {
        if self.feed.borrow().callbacks.policy == policy {
            return;
        }
        {
            let mut feed = self.feed.borrow_mut();
            feed.callbacks.policy = policy;
            feed.reuse_rows = false;
        }
        // `invalidate` releases the mounted rows (dropped, see `reuse_rows`)
        // and remounts the window with rows read under the new policy.
        if let Some(list) = self.list_mut() {
            list.invalidate();
        }
        let mut feed = self.feed.borrow_mut();
        feed.reuse_rows = true;
        feed.pool.clear();
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// "Retry" of a failed message, called with its id.
    pub fn with_on_retry(self, callback: impl Fn(&str) + 'static) -> Self {
        self.feed.borrow_mut().callbacks.on_retry = Some(Rc::new(callback));
        self
    }

    /// "Reply" from a bubble's context menu, called with the message id.
    pub fn with_on_reply(self, callback: impl Fn(&str) + 'static) -> Self {
        self.feed.borrow_mut().callbacks.on_reply = Some(Rc::new(callback));
        self
    }

    /// A reaction toggled, called with the message id and the emoji.
    pub fn with_on_react(self, callback: impl Fn(&str, &str) + 'static) -> Self {
        self.feed.borrow_mut().callbacks.on_react = Some(Rc::new(callback));
        self
    }

    /// "Open" of an attachment, called with the attachment id.
    pub fn with_on_open_attachment(self, callback: impl Fn(&str) + 'static) -> Self {
        self.feed.borrow_mut().on_open = Some(Rc::new(callback));
        self
    }

    /// "Download" of an attachment, called with the attachment id.
    pub fn with_on_download_attachment(self, callback: impl Fn(&str) + 'static) -> Self {
        self.feed.borrow_mut().on_download = Some(Rc::new(callback));
        self
    }

    /// Number of messages.
    pub fn len(&self) -> usize {
        self.feed.borrow().messages.len()
    }

    /// No messages.
    pub fn is_empty(&self) -> bool {
        self.feed.borrow().messages.is_empty()
    }

    /// Rows (messages and markers) mounted now.
    pub fn mounted_count(&self) -> usize {
        self.list().map_or(0, VirtualList::mounted_count)
    }

    /// Rows in the list (messages and markers).
    pub fn row_count(&self) -> usize {
        self.list().map_or(0, VirtualList::len)
    }

    /// Scroll offset from the top (dp), rounded to `f32` (see
    /// [`scroll_offset_precise`](Self::scroll_offset_precise)).
    pub fn scroll_offset(&self) -> f32 {
        self.scroll_offset_precise() as f32
    }

    /// The scroll offset from the top, exactly. A long conversation
    /// passes the 2^24 dp an `f32` holds exactly.
    pub fn scroll_offset_precise(&self) -> f64 {
        self.list().map_or(0.0, VirtualList::scroll_offset)
    }

    /// Largest scroll offset (dp).
    pub fn max_scroll_offset(&self) -> f32 {
        self.list().map_or(0.0, |l| l.controller().max_offset().1)
    }

    /// The view follows new messages (the user is at the bottom).
    pub fn is_at_bottom(&self) -> bool {
        self.stick
    }

    /// Messages that arrived while scrolled up (the button's count).
    pub fn new_message_count(&self) -> usize {
        if self.stick {
            0
        } else {
            self.unseen
        }
    }

    /// The "{0} new messages" button shows now.
    pub fn shows_new_messages_button(&self) -> bool {
        self.children.len() > 1
    }

    /// Id of the message on the first visible row (the scroll anchor).
    pub fn first_visible_message(&self) -> Option<String> {
        let list = self.list()?;
        let row = list.index_at_precise(list.scroll_offset());
        let feed = self.feed.borrow();
        let index = (row..feed.rows.len()).find_map(|r| match feed.rows.get(r) {
            Some(Row::Message(i)) => Some(*i),
            _ => None,
        })?;
        feed.messages.get(index).map(|m| m.id.clone())
    }

    /// Top of the row of message `id` relative to the viewport (dp).
    pub fn message_offset(&self, id: &str) -> Option<f32> {
        let list = self.list()?;
        let feed = self.feed.borrow();
        let row = feed.rows.iter().position(|r| match r {
            Row::Message(i) => feed.messages.get(*i).is_some_and(|m| m.id == id),
            _ => false,
        })?;
        // The distance to the view is taken in `f64`.
        Some((list.offset_of_precise(row) - list.scroll_offset()) as f32)
    }

    /// Scrolls to `offset` (dp) as the user would.
    pub fn scroll_to(&mut self, offset: f32) {
        if let Some(list) = self.list_mut() {
            list.scroll_to(offset);
        }
        self.after_scroll();
    }

    /// Jumps to the newest message and follows the new ones again.
    pub fn scroll_to_bottom(&mut self) {
        if let Some(list) = self.list_mut() {
            let end = list.total_height_precise();
            list.scroll_to_precise(end);
        }
        self.stick = true;
        self.unseen = 0;
        self.sync_button();
    }

    fn list(&self) -> Option<&VirtualList> {
        self.children
            .first()?
            .as_any()
            .downcast_ref::<VirtualList>()
    }

    fn list_mut(&mut self) -> Option<&mut VirtualList> {
        self.children
            .first_mut()?
            .as_any_mut()
            .downcast_mut::<VirtualList>()
    }

    /// Rows changed shape (unread marker): rebuild and remount in place.
    fn refresh_rows(&mut self) {
        self.feed.borrow_mut().rebuild();
        let anchor = self.anchor();
        if let Some(list) = self.list_mut() {
            list.invalidate();
        }
        self.restore_anchor(anchor);
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// The first visible row (key) and the offset inside it.
    fn anchor(&self) -> Option<(u64, f32)> {
        let list = self.list()?;
        if list.is_empty() {
            return None;
        }
        // Positions in `f64`; only the offset inside the row is `f32`.
        let top = list.scroll_offset();
        let first = list.index_at_precise(top);
        // Anchor on a message row (markers move when history arrives).
        let row = {
            let feed = self.feed.borrow();
            (first..feed.rows.len())
                .find(|r| matches!(feed.rows.get(*r), Some(Row::Message(_))))
                .unwrap_or(first)
        };
        Some((
            list.item_key(row),
            (top - list.offset_of_precise(row)) as f32,
        ))
    }

    /// Keeps the anchor row under the same pixel, or follows the bottom.
    fn restore_anchor(&mut self, anchor: Option<(u64, f32)>) {
        if self.stick {
            if let Some(list) = self.list_mut() {
                let end = list.total_height_precise();
                list.scroll_to_precise(end);
            }
            return;
        }
        // Pinned until the user scrolls: rows above the anchor measured
        // later must not move it either (see `prepare_layout`).
        self.pin = anchor;
        let _ = self.apply_pin();
    }

    /// Scrolls so the pinned row sits where it was. `true` when it moved.
    fn apply_pin(&mut self) -> bool {
        let Some((key, within)) = self.pin else {
            return false;
        };
        let row = self.feed.borrow().keys.iter().position(|k| *k == key);
        let Some(row) = row else {
            self.pin = None;
            return false;
        };
        // Read first: `list_mut` marks the virtual list for layout.
        let Some(list) = self.list() else {
            return false;
        };
        let target = (list.offset_of_precise(row) + f64::from(within)).max(0.0);
        if (list.scroll_offset() - target).abs() <= 0.5 {
            return false;
        }
        if let Some(list) = self.list_mut() {
            list.scroll_to_precise(target);
        }
        true
    }

    /// New data: rows, anchor, new-message count and announcement.
    fn apply_messages(&mut self, messages: Vec<ChatMessage>) {
        let anchor = (!self.stick).then(|| self.anchor()).flatten();
        let appended = {
            let feed = self.feed.borrow();
            // The newest old message still in the new list (the last one may
            // have been removed): what comes after it is new.
            let at: HashMap<&str, usize> = messages
                .iter()
                .enumerate()
                .map(|(index, m)| (m.id.as_str(), index))
                .collect();
            feed.messages
                .iter()
                .rev()
                .find_map(|old| at.get(old.id.as_str()).copied())
                .map_or(0, |pos| messages.len() - 1 - pos)
        };
        {
            let mut feed = self.feed.borrow_mut();
            feed.messages = messages;
            feed.rebuild();
        }
        if let Some(list) = self.list_mut() {
            list.invalidate();
        }
        self.restore_anchor(anchor);
        self.loading_older = false;
        if appended > 0 {
            if self.stick {
                let locale = self.locale.unwrap_or_default();
                let feed = self.feed.borrow();
                let label = feed
                    .messages
                    .last()
                    .map(|m| m.accessible_label_with_policy(locale, &feed.callbacks.policy));
                if let Some(label) = label {
                    announce(label, AccessibleLive::Polite);
                }
            } else {
                self.unseen += appended;
                self.sync_button();
            }
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// After any scroll: follow the bottom again, ask for older messages.
    fn after_scroll(&mut self) {
        let Some(list) = self.list() else {
            return;
        };
        let top = list.scroll_offset();
        let max = list.controller().max_offset_precise().1;
        // The user moved away from the pinned row: stop holding it.
        if let Some((key, within)) = self.pin {
            let row = self.feed.borrow().keys.iter().position(|k| *k == key);
            let held = row.is_some_and(|r| {
                (list.offset_of_precise(r) + f64::from(within) - top).abs() <= 0.5
            });
            if !held {
                self.pin = None;
            }
        }
        let at_bottom = top >= max - f64::from(STICK_SLOP);
        if at_bottom != self.stick {
            self.stick = at_bottom;
            if at_bottom {
                self.unseen = 0;
            }
            self.sync_button();
        }
        if top > f64::from(LOAD_SLOP * 4.0) {
            self.loading_older = false;
        }
        if max > 0.0 && top <= f64::from(LOAD_SLOP) && !self.loading_older {
            if let Some(load) = self.on_load_older.clone() {
                self.loading_older = true;
                load();
            }
        }
    }

    /// Shows, relabels or hides the floating "new messages" button.
    fn sync_button(&mut self) {
        let want = !self.stick && self.unseen > 0;
        let strings = self.locale.unwrap_or_default().strings();
        let label = new_messages_label(strings, self.unseen);
        match (want, self.children.len() > 1) {
            (true, true) => {
                let button = self
                    .children
                    .get_mut(1)
                    .and_then(|layer| layer.children_mut().first_mut())
                    .and_then(|b| b.as_any_mut().downcast_mut::<Md3Button>());
                if let Some(button) = button {
                    if button.label() != label {
                        button.set_label(label);
                    }
                }
            }
            (true, false) => {
                let jump = self.jump.clone();
                let flags = self.retained.handle();
                let button = Md3Button::new(label, ButtonVariant::Tonal)
                    .with_icon("arrow_downward")
                    .with_on_click(move || {
                        jump.set(true);
                        flags.mark(Dirty::TICK);
                    });
                let mut layer = FlexContainer::row().with_child(button);
                layer.style = FlexDivStyle::row()
                    .with_position(iron_engine_core::css::LayoutPosition::Absolute)
                    .with_inset(
                        CssValue::Auto,
                        CssValue::Dp(0.0),
                        CssValue::Dp(16.0),
                        CssValue::Dp(0.0),
                    )
                    .with_justify_content(iron_engine_core::layout::JustifyContent::Center);
                self.children.push(Box::new(layer));
                self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
            }
            (false, true) => {
                self.children.truncate(1);
                self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
            }
            (false, false) => {}
        }
    }

    /// The button was clicked.
    fn serve_jump(&mut self) {
        if self.jump.replace(false) {
            self.scroll_to_bottom();
        }
    }

    /// First layout of a keyed instance: adopt the dropped twin's scroll.
    fn adopt(&mut self) {
        if !std::mem::take(&mut self.fresh) || !self.id.is_keyed() {
            return;
        }
        let id = self.id;
        self.restore = CARRIED.with(|c| c.try_borrow_mut().ok()?.take(id));
    }

    fn flex_style(&self) -> FlexDivStyle {
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        style.height = match self.height {
            Some(h) => CssValue::Dp(h),
            None => CssValue::Percent(100.0),
        };
        style.min_height = CssValue::Dp(0.0);
        style
    }
}

impl Drop for Md3MessageList {
    fn drop(&mut self) {
        if !self.id.is_keyed() || self.fresh {
            return;
        }
        let carried = Carried {
            offset: self.scroll_offset_precise(),
            anchor: self.anchor(),
            stick: self.stick,
            unseen: self.unseen,
        };
        let id = self.id;
        CARRIED.with(|c| {
            if let Ok(mut slots) = c.try_borrow_mut() {
                slots.keep(id, carried);
            }
        });
    }
}

impl Widget for Md3MessageList {
    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    fn layout_clean(&self) -> bool {
        !self.items.as_ref().is_some_and(Bind::has_pending)
            && !self.unread.as_ref().is_some_and(Bind::has_pending)
            && self.retained.clean(&self.children)
    }

    fn tick_idle(&self) -> bool {
        !self.jump.get() && self.retained.idle(&self.children)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_hit_testable(&self) -> bool {
        false
    }

    fn paints_self(&self) -> bool {
        false
    }

    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.items.as_ref(), &wake);
        Bind::wake(self.unread.as_ref(), &wake);
        for child in &mut self.children {
            child.set_wakeup_notifier(wake.clone());
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.adopt();
        if self.locale != Some(ctx.locale) {
            self.locale = Some(ctx.locale);
            self.feed.borrow_mut().locale = ctx.locale;
            let label = ctx.strings().chat_messages_label;
            if let Some(list) = self.list_mut() {
                list.set_label(label);
            }
            self.sync_button();
        }
        // A change of the sizes of the theme changes the height of the rows: the
        // heights measured under the old ones are dropped (the mounted rows
        // keep theirs and are measured again below).
        let sizes = (
            ctx.ui_metrics.components().chat,
            ctx.ui_metrics.components().rich_text,
        );
        if self.measured_for != Some(sizes) {
            let first = self.measured_for.is_none();
            self.measured_for = Some(sizes);
            if !first {
                if let Some(list) = self.list_mut() {
                    list.invalidate();
                }
            }
        }
        if let Some(unread) = self.unread.as_ref().and_then(Bind::take) {
            self.feed.borrow_mut().unread_from = unread;
            self.refresh_rows();
        }
        if let Some(messages) = self.items.as_ref().and_then(Bind::take) {
            self.apply_messages(messages);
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

    fn prepare_layout(&mut self, boxes: &LayoutBoxes) -> bool {
        let mut again = false;
        for child in &mut self.children {
            again |= child.prepare_layout(boxes);
        }
        let Some(list) = self.list() else {
            return again;
        };
        if list.viewport().height <= 0.0 {
            return again;
        }
        if let Some(carried) = self.restore.take() {
            self.stick = carried.stick;
            self.unseen = carried.unseen;
            if !carried.stick {
                if let Some(list) = self.list_mut() {
                    list.scroll_to_precise(carried.offset);
                }
                self.pin = carried.anchor;
            }
            self.sync_button();
            again = true;
        }
        if !self.stick {
            again |= self.apply_pin();
        }
        if self.stick {
            // Read first: `list_mut` marks the virtual list for layout, and
            // at rest nothing must be marked.
            let max = self.list().and_then(|list| {
                let max = list.controller().max_offset_precise().1;
                (list.scroll_offset() < max - 0.5).then_some(max)
            });
            if let Some(max) = max {
                if let Some(list) = self.list_mut() {
                    list.scroll_to_precise(max);
                    again = true;
                }
            }
        }
        again
    }

    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn on_child_event_handled(&mut self, _rect: LayoutRect) {
        self.serve_jump();
        self.after_scroll();
    }

    fn dispatch_event_to_target(
        &mut self,
        target: WidgetId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        for child in &mut self.children {
            let response = child.dispatch_event_to_target(target, event, rect);
            if response != EventResponse::Ignored {
                self.on_child_event_handled(rect);
                return response;
            }
        }
        EventResponse::Ignored
    }

    fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for child in &mut self.children {
            active |= tick_child(child.as_mut(), dt);
        }
        self.serve_jump();
        active
    }

    fn accessibility_node(&self, _rect: LayoutRect) -> Option<AccessibleNode> {
        None
    }
}

#[cfg(test)]
mod tests;
