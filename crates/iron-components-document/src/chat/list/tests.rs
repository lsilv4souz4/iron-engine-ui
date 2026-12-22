use super::*;
use crate::chat::model::{ChatAuthor, ChatContent, ChatReaction, ChatTimestamp, MessageState};
use iron_controls::selection::Md3Chip;
use iron_controls::text::Md3Text;
use iron_engine_core::core::accessibility::{take_announcements, AccessibilityRole};
use iron_engine_core::core::graph::Signal;
use iron_engine_core::js::events::DomEventKind;
use iron_engine_core::layout::engine::LayoutBoxes;

const TODAY: CalendarDate = CalendarDate::new(2026, 11, 4);
const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 600.0;

fn author(i: usize) -> ChatAuthor {
    match i % 3 {
        0 => ChatAuthor::me("me", "Me"),
        1 => ChatAuthor::new("ana", "Ana"),
        _ => ChatAuthor::new("bruno", "Bruno"),
    }
}

fn message(i: usize) -> ChatMessage {
    // Ten messages per day, ending today.
    let day = 4 - (i / 10).min(3) as u8;
    ChatMessage::text(
        format!("m{i}"),
        author(i),
        ChatTimestamp::new(CalendarDate::new(2026, 11, day), 9 + (i % 10) as u8, 0),
        format!("message {i}"),
    )
}

fn messages(range: std::ops::Range<usize>) -> Vec<ChatMessage> {
    range.map(message).collect()
}

fn collect(
    widget: &dyn Widget,
    node: NodeId,
    engine: &LayoutEngine,
    x: f32,
    y: f32,
    boxes: &mut LayoutBoxes,
) {
    let rect = engine
        .get_layout_rect(node, iron_engine_core::layout::Point { x, y })
        .unwrap_or_default();
    boxes.insert(widget.id(), rect);
    for (index, child) in widget.children().iter().enumerate() {
        if let Some(child_node) = engine.child_at(node, index) {
            collect(child.as_ref(), child_node, engine, rect.x, rect.y, boxes);
        }
    }
}

/// Lays the list out until `prepare_layout` settles, as the host does.
fn lay_out(list: &mut Md3MessageList, locale: Locale) {
    let ctx = CssContext::new(WIDTH, HEIGHT).with_locale(locale);
    let mut engine = LayoutEngine::default();
    let mut boxes = LayoutBoxes::default();
    for _ in 0..12 {
        engine.begin_pass(Some(ctx.ui_metrics));
        let node = list.layout(&mut engine, &ctx);
        let _ = engine.compute_layout(node, WIDTH, HEIGHT);
        boxes.clear();
        collect(list, node, &engine, 0.0, 0.0, &mut boxes);
        if !list.prepare_layout(&boxes) {
            break;
        }
    }
    list.update_layout_boxes(&boxes);
}

fn list_of(items: Signal<Vec<ChatMessage>>) -> Md3MessageList {
    Md3MessageList::new(items)
        .with_today(TODAY)
        .with_height(HEIGHT)
}

#[test]
fn chat_list_mounts_only_the_visible_rows_of_100k_messages() {
    let items = Signal::new(messages(0..100_000));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::EnUs);
    assert_eq!(list.len(), 100_000);
    assert!(list.row_count() > 100_000, "messages plus date markers");
    let mounted = list.mounted_count();
    assert!(mounted > 0 && mounted < 60, "mounted {mounted}");
    assert!(list.is_at_bottom());
    assert!((list.scroll_offset() - list.max_scroll_offset()).abs() < 0.5);
}

#[test]
fn chat_list_append_at_the_bottom_sticks_and_is_announced() {
    let items = Signal::new(messages(0..40));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::EnUs);
    assert!(list.is_at_bottom());
    let before = list.max_scroll_offset();
    let _ = take_announcements();
    items.update(|v| v.push(message(40)));
    lay_out(&mut list, Locale::EnUs);
    assert!(list.max_scroll_offset() > before, "the content grew");
    assert!(
        (list.scroll_offset() - list.max_scroll_offset()).abs() < 0.5,
        "still at the bottom"
    );
    assert!(list.is_at_bottom());
    assert!(!list.shows_new_messages_button());
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said, ["Ana, 9:00 AM, message 40"]);
}

#[test]
fn chat_list_append_while_scrolled_up_keeps_the_view_and_shows_the_button() {
    let items = Signal::new(messages(0..40));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::PtBr);
    list.scroll_to(300.0);
    lay_out(&mut list, Locale::PtBr);
    assert!(!list.is_at_bottom());
    let anchor = list.first_visible_message();
    assert!(anchor.is_some());
    let anchor = anchor.unwrap_or_default();
    let offset = list.message_offset(&anchor);
    let _ = take_announcements();

    items.update(|v| v.extend(messages(40..43)));
    lay_out(&mut list, Locale::PtBr);
    assert_eq!(
        list.first_visible_message().as_deref(),
        Some(anchor.as_str())
    );
    let after = list.message_offset(&anchor);
    assert!(
        matches!((offset, after), (Some(a), Some(b)) if (a - b).abs() < 0.5),
        "{offset:?} -> {after:?}"
    );
    assert_eq!(list.new_message_count(), 3);
    assert!(list.shows_new_messages_button());
    let label = list.children[1]
        .children()
        .first()
        .and_then(|b| b.as_any().downcast_ref::<Md3Button>())
        .map(|b| b.label().to_owned());
    assert_eq!(label.as_deref(), Some("3 novas mensagens"));
    assert!(
        take_announcements().is_empty(),
        "no announcement while scrolled up"
    );

    // The button jumps to the end and goes away.
    let button = list.children[1].children().first().map(|b| b.id());
    if let Some(id) = button {
        list.dispatch_event_to_target(
            id,
            &DomEvent::click(5.0, 5.0),
            LayoutRect::new(0.0, 0.0, WIDTH, HEIGHT),
        );
    }
    lay_out(&mut list, Locale::PtBr);
    assert!(list.is_at_bottom());
    assert!(!list.shows_new_messages_button());
    assert!((list.scroll_offset() - list.max_scroll_offset()).abs() < 0.5);
}

#[test]
fn chat_list_scrolling_back_down_hides_the_button() {
    let items = Signal::new(messages(0..40));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::EnUs);
    list.scroll_to(200.0);
    items.update(|v| v.push(message(40)));
    lay_out(&mut list, Locale::EnUs);
    assert!(list.shows_new_messages_button());
    let end = list.max_scroll_offset();
    list.scroll_to(end);
    lay_out(&mut list, Locale::EnUs);
    assert!(list.is_at_bottom());
    assert!(!list.shows_new_messages_button());
    assert_eq!(list.new_message_count(), 0);
}

#[test]
fn chat_list_load_older_at_the_top_keeps_the_anchor() {
    let calls = Rc::new(Cell::new(0));
    let counter = calls.clone();
    let items = Signal::new(messages(50..90));
    let mut list = list_of(items).with_load_older(move || counter.set(counter.get() + 1));
    lay_out(&mut list, Locale::EnUs);
    assert_eq!(calls.get(), 0, "not at the top yet");
    list.scroll_to(0.0);
    lay_out(&mut list, Locale::EnUs);
    assert_eq!(calls.get(), 1, "reaching the top asks once");
    list.scroll_to(10.0);
    assert_eq!(calls.get(), 1, "still loading: no second call");
    let anchor = list.first_visible_message().unwrap_or_default();
    let offset = list.message_offset(&anchor);

    items.update(|v| {
        let mut older = messages(20..50);
        older.append(v);
        *v = older;
    });
    lay_out(&mut list, Locale::EnUs);
    assert_eq!(list.len(), 70);
    assert_eq!(anchor, "m50", "the first message before the prepend");
    // The same message stays under the same pixel (older rows now above).
    let after = list.message_offset(&anchor);
    assert!(
        matches!((offset, after), (Some(a), Some(b)) if (a - b).abs() < 0.5),
        "{offset:?} -> {after:?}"
    );
    assert!(
        list.scroll_offset() > 100.0,
        "the view moved down with the prepend"
    );
    assert!(!list.is_at_bottom());
}

#[test]
fn chat_list_inserts_date_and_unread_markers_and_groups_runs() {
    let mut feed_messages = messages(0..4);
    // Two consecutive messages of Ana make a run.
    feed_messages[2].author = ChatAuthor::new("ana", "Ana");
    let items = Signal::new(feed_messages);
    let list = list_of(items).with_unread_from(Some("m2".to_string()));
    let feed = list.feed.borrow();
    assert_eq!(
        feed.rows,
        [
            Row::Date(TODAY),
            Row::Message(0),
            Row::Message(1),
            Row::Unread,
            Row::Message(2),
            Row::Message(3),
        ]
    );
    assert_eq!(
        feed.positions[2],
        GroupPosition::Single,
        "the unread line breaks the run"
    );
    drop(feed);

    let mut run = messages(0..3);
    for m in &mut run {
        m.author = ChatAuthor::new("ana", "Ana");
    }
    let list = list_of(Signal::new(run));
    let feed = list.feed.borrow();
    assert_eq!(
        feed.positions[1..],
        [
            GroupPosition::First,
            GroupPosition::Middle,
            GroupPosition::Last
        ]
    );
}

#[test]
fn chat_list_accessible_labels_in_en_and_pt() {
    let items = Signal::new(messages(0..5));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::EnUs);
    let rect = LayoutRect::new(0.0, 0.0, WIDTH, HEIGHT);
    let node = list.list().and_then(|l| l.accessibility_node(rect));
    assert_eq!(node.as_ref().map(|n| n.role), Some(AccessibilityRole::List));
    assert_eq!(node.and_then(|n| n.label).as_deref(), Some("Messages"));
    let items: Vec<String> = list
        .list()
        .map(|l| l.virtual_accessibility_nodes(rect))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|n| n.label)
        .collect();
    assert_eq!(items.first().map(String::as_str), Some("Today"));
    assert!(
        items.contains(&"Me, 9:00 AM, message 0".to_owned()),
        "{items:?}"
    );

    lay_out(&mut list, Locale::PtBr);
    let node = list.list().and_then(|l| l.accessibility_node(rect));
    assert_eq!(node.and_then(|n| n.label).as_deref(), Some("Mensagens"));
    let items: Vec<String> = list
        .list()
        .map(|l| l.virtual_accessibility_nodes(rect))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|n| n.label)
        .collect();
    assert_eq!(items.first().map(String::as_str), Some("Hoje"));
    assert!(
        items.contains(&"Ana, 10:00, message 1".to_owned()),
        "{items:?}"
    );
}

#[test]
fn chat_list_rebuilt_with_the_same_id_keeps_the_scroll() {
    let key = WidgetId::from_key("chat-history");
    let items = Signal::new(messages(0..40));
    let mut first = list_of(items).with_id(key);
    lay_out(&mut first, Locale::EnUs);
    first.scroll_to(250.0);
    lay_out(&mut first, Locale::EnUs);
    assert!(!first.is_at_bottom());
    let anchor = first.first_visible_message().unwrap_or_default();
    let offset = first.message_offset(&anchor);
    drop(first);

    // The new instance measures its rows again; the same message stays
    // under the same pixel.
    let mut second = list_of(items).with_id(key);
    lay_out(&mut second, Locale::EnUs);
    assert_eq!(
        second.first_visible_message().as_deref(),
        Some(anchor.as_str())
    );
    let after = second.message_offset(&anchor);
    assert!(
        matches!((offset, after), (Some(a), Some(b)) if (a - b).abs() < 0.5),
        "{offset:?} -> {after:?}"
    );
    assert!(!second.is_at_bottom());

    // Another id starts at the bottom.
    let mut other = list_of(items).with_id(WidgetId::from_key("other-history"));
    lay_out(&mut other, Locale::EnUs);
    assert!(other.is_at_bottom());
}

/// The rebuild is told by layout runs, as `OpenCarry`. Two
/// runs after the drop the instance with the same id is another page: it
/// starts at the bottom, however soon it came. Before, a 500 ms wall-clock
/// window decided.
#[test]
fn chat_list_two_runs_after_the_drop_starts_at_the_bottom() {
    let key = WidgetId::from_key("chat-history-later");
    let items = Signal::new(messages(0..40));
    let mut first = list_of(items).with_id(key);
    lay_out(&mut first, Locale::EnUs);
    first.scroll_to(250.0);
    lay_out(&mut first, Locale::EnUs);
    assert!(!first.is_at_bottom());
    drop(first);
    iron_engine_core::core::widget::begin_layout_run();
    iron_engine_core::core::widget::begin_layout_run();
    let mut later = list_of(items).with_id(key);
    lay_out(&mut later, Locale::EnUs);
    assert!(later.is_at_bottom());
}

// Read-only lookups: `as_any_mut` conservatively marks a widget dirty, so
// the checks below never take a mutable path.

/// The mounted row of message `id`.
fn row_of<'a>(widget: &'a dyn Widget, id: &str) -> Option<&'a Md3ChatMessage> {
    if let Some(row) = widget
        .as_any()
        .downcast_ref::<Md3ChatMessage>()
        .filter(|m| m.message().id == id)
    {
        return Some(row);
    }
    widget
        .children()
        .iter()
        .find_map(|c| row_of(c.as_ref(), id))
}

fn text_of<'a>(widget: &'a dyn Widget, text: &str) -> Option<&'a Md3Text> {
    if let Some(found) = widget
        .as_any()
        .downcast_ref::<Md3Text>()
        .filter(|t| t.text() == text)
    {
        return Some(found);
    }
    widget
        .children()
        .iter()
        .find_map(|c| text_of(c.as_ref(), text))
}

fn find_text<'a>(widget: &'a mut dyn Widget, text: &str) -> Option<&'a mut Md3Text> {
    if widget
        .as_any()
        .downcast_ref::<Md3Text>()
        .is_some_and(|t| t.text() == text)
    {
        return widget.as_any_mut().downcast_mut::<Md3Text>();
    }
    for child in widget.children_mut() {
        if let Some(found) = find_text(child.as_mut(), text) {
            return Some(found);
        }
    }
    None
}

fn find_chip(widget: &dyn Widget) -> Option<&Md3Chip> {
    if let Some(chip) = widget.as_any().downcast_ref::<Md3Chip>() {
        return Some(chip);
    }
    widget.children().iter().find_map(|c| find_chip(c.as_ref()))
}

fn chip_of(list: &Md3MessageList, id: &str) -> Option<(WidgetId, String, bool)> {
    row_of(list, id)
        .and_then(|r| find_chip(r).map(|c| (c.id, c.label().to_owned(), c.is_selected())))
}

fn edit(items: Signal<Vec<ChatMessage>>, id: &str, change: impl FnOnce(&mut ChatMessage)) {
    items.update(|v| {
        if let Some(m) = v.iter_mut().find(|m| m.id == id) {
            change(m);
        }
    });
}

#[test]
fn chat_list_state_and_reaction_change_updates_the_row_in_place() {
    // m39 is mine (the state icon shows) and sits at the bottom (mounted).
    let items = Signal::new(messages(0..40));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::EnUs);
    assert!(list.layout_clean(), "the whole list is clean at rest");
    let row_id = row_of(&list, "m39").map(|r| r.id());
    assert!(row_id.is_some(), "m39 is mounted");
    let rect = LayoutRect::new(0.0, 0.0, WIDTH, 40.0);
    let text_id = find_text(&mut list, "message 39").map(|t| {
        t.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        t.handle_event(
            &DomEvent::new(DomEventKind::KeyDown {
                key_code: 65,
                ctrl: true,
                shift: false,
                alt: false,
            }),
            rect,
        );
        t.id()
    });
    assert!(text_id.is_some(), "the text of m39");
    let selected =
        |list: &Md3MessageList, text: &str| text_of(list, text).and_then(|t| t.selected_text());
    assert_eq!(selected(&list, "message 39").as_deref(), Some("message 39"));

    // A new state: the row stays and the whole list settles with no layout
    // left.
    edit(items, "m39", |m| m.state = MessageState::Read);
    lay_out(&mut list, Locale::EnUs);
    assert!(list.layout_clean(), "no layout left at rest");
    assert_eq!(row_of(&list, "m39").map(|r| r.id()), row_id, "same row");
    assert_eq!(selected(&list, "message 39").as_deref(), Some("message 39"));

    // A first reaction arrives for m39.
    edit(items, "m39", |m| {
        m.reactions = vec![ChatReaction::new("👍", 1, false)];
    });
    lay_out(&mut list, Locale::EnUs);
    assert_eq!(row_of(&list, "m39").map(|r| r.id()), row_id, "same row");
    assert_eq!(
        text_of(&list, "message 39").map(|t| t.id()),
        text_id,
        "same text widget"
    );
    assert_eq!(
        selected(&list, "message 39").as_deref(),
        Some("message 39"),
        "the selection survives"
    );
    let chip = chip_of(&list, "m39");
    assert!(chip.is_some(), "the reaction chip");
    let chip_id = chip.map(|c| c.0);

    // The count changes: the same chip is relabeled.
    edit(items, "m39", |m| {
        m.reactions = vec![ChatReaction::new("👍", 2, true)];
    });
    lay_out(&mut list, Locale::EnUs);
    assert_eq!(
        chip_of(&list, "m39"),
        chip_id.map(|id| (id, "👍 2".to_owned(), true))
    );
    assert_eq!(row_of(&list, "m39").map(|r| r.id()), row_id);
    assert_eq!(selected(&list, "message 39").as_deref(), Some("message 39"));

    // An edited text keeps the text widget too.
    edit(items, "m39", |m| {
        m.content = ChatContent::Text("message 39 (edited)".into());
    });
    lay_out(&mut list, Locale::EnUs);
    assert_eq!(
        text_of(&list, "message 39 (edited)").map(|t| t.id()),
        text_id
    );
    assert_eq!(row_of(&list, "m39").map(|r| r.id()), row_id);

    // At rest, with a reaction chip mounted: no layout left, nothing ticks.
    assert!(
        list.layout_clean(),
        "no layout left at rest, chips included"
    );
    for _ in 0..3 {
        let _ = tick_child(&mut list, 1.0 / 60.0);
    }
    assert!(!tick_child(&mut list, 1.0 / 60.0));
}

#[test]
fn chat_list_new_author_still_remounts_the_row() {
    let items = Signal::new(messages(0..40));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::EnUs);
    let row_id = row_of(&list, "m38").map(|r| r.id());
    assert!(row_id.is_some());
    edit(items, "m38", |m| {
        m.author = ChatAuthor::new("carla", "Carla")
    });
    lay_out(&mut list, Locale::EnUs);
    let after = row_of(&list, "m38").map(|r| r.id());
    assert!(after.is_some() && after != row_id, "a new author remounts");
}

#[test]
fn chat_list_tick_is_false_at_rest() {
    let items = Signal::new(messages(0..30));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::EnUs);
    for _ in 0..3 {
        let _ = tick_child(&mut list, 1.0 / 60.0);
    }
    assert!(!tick_child(&mut list, 1.0 / 60.0));
}

#[test]
fn chat_list_new_message_after_a_removed_last_one_is_counted() {
    let items = Signal::new(messages(0..40));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::PtBr);
    list.scroll_to(300.0);
    lay_out(&mut list, Locale::PtBr);
    assert!(!list.is_at_bottom());
    // The last message (m39) goes, and m40 arrives after m38.
    items.set(messages(0..39).into_iter().chain([message(40)]).collect());
    lay_out(&mut list, Locale::PtBr);
    assert_eq!(list.new_message_count(), 1, "m40 is new");
    assert!(list.shows_new_messages_button());
}

/// The content policy of every mounted Markdown view, in row order.
fn markdown_policies(widget: &dyn Widget, out: &mut Vec<crate::rich_text::ContentPolicy>) {
    if let Some(view) = widget
        .as_any()
        .downcast_ref::<crate::rich_text::Md3Markdown>()
    {
        out.push(view.content_policy().clone());
    }
    for child in widget.children() {
        markdown_policies(child.as_ref(), out);
    }
}

/// The ids of the mounted message rows.
fn mounted_rows(widget: &dyn Widget, out: &mut Vec<WidgetId>) {
    if widget.as_any().is::<Md3ChatMessage>() {
        out.push(widget.id());
    }
    for child in widget.children() {
        mounted_rows(child.as_ref(), out);
    }
}

#[test]
fn chat_list_content_policy_reaches_each_markdown_row_and_changes_once() {
    use crate::rich_text::{ContentPolicy, HtmlMode};
    let raw = ContentPolicy::default().with_html_mode(HtmlMode::Text);
    let items = Signal::new(vec![ChatMessage::markdown(
        "m0",
        ChatAuthor::new("ana", "Ana"),
        ChatTimestamp::new(TODAY, 9, 0),
        "<b>oi</b>",
    )]);
    let mut list = list_of(items).with_content_policy(raw.clone());
    lay_out(&mut list, Locale::EnUs);
    let rect = LayoutRect::new(0.0, 0.0, WIDTH, HEIGHT);
    let labels = |list: &Md3MessageList| -> Vec<String> {
        list.list()
            .map(|l| l.virtual_accessibility_nodes(rect))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|n| n.label)
            .collect()
    };
    let mut policies = Vec::new();
    markdown_policies(&list, &mut policies);
    assert_eq!(policies, [raw], "the row renders with the list policy");
    assert!(
        labels(&list).contains(&"Ana, 9:00 AM, <b>oi</b>".to_owned()),
        "the label reads the text shown under the policy: {:?}",
        labels(&list)
    );

    // The default (safe) policy: rows are built again, once.
    let mut rows = Vec::new();
    mounted_rows(&list, &mut rows);
    list.set_content_policy(ContentPolicy::default());
    lay_out(&mut list, Locale::EnUs);
    let mut after = Vec::new();
    mounted_rows(&list, &mut after);
    assert_ne!(after, rows, "a new policy rebuilds the mounted rows");
    let mut policies = Vec::new();
    markdown_policies(&list, &mut policies);
    assert_eq!(policies, [ContentPolicy::default()]);
    assert!(labels(&list).contains(&"Ana, 9:00 AM, oi".to_owned()));

    // The same policy again: nothing is rebuilt.
    list.set_content_policy(ContentPolicy::default());
    lay_out(&mut list, Locale::EnUs);
    let mut same = Vec::new();
    mounted_rows(&list, &mut same);
    assert_eq!(same, after, "the same policy does nothing");
}

/// The first mounted message row, in tree order.
fn first_row(widget: &dyn Widget) -> Option<&Md3ChatMessage> {
    if let Some(row) = widget.as_any().downcast_ref::<Md3ChatMessage>() {
        return Some(row);
    }
    widget.children().iter().find_map(|c| first_row(c.as_ref()))
}

#[test]
fn chat_message_label_follows_the_list_policy() {
    use crate::rich_text::{ContentPolicy, HtmlMode};
    // A link scheme the default policy refuses (`myapp`) is allowed here.
    let policy = ContentPolicy::default().allow_link_scheme("myapp");
    let items = Signal::new(vec![ChatMessage::markdown(
        "m0",
        ChatAuthor::new("ana", "Ana"),
        ChatTimestamp::new(TODAY, 9, 0),
        "[open](myapp://doc/1)",
    )]);
    let mut list = list_of(items).with_content_policy(policy.clone());
    lay_out(&mut list, Locale::EnUs);
    let rect = LayoutRect::new(0.0, 0.0, WIDTH, HEIGHT);
    let row_label = list
        .list()
        .map(|l| l.virtual_accessibility_nodes(rect))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|n| n.label)
        .find(|label| label.starts_with("Ana"));
    let message_label = first_row(&list).map(Md3ChatMessage::accessible_label);
    assert_eq!(row_label.as_deref(), Some("Ana, 9:00 AM, open"));
    assert_eq!(message_label, row_label, "the message reads as the row");
    let mut policies = Vec::new();
    markdown_policies(&list, &mut policies);
    assert_eq!(policies, [policy], "the message renders with the policy");

    // A policy that changes the text shown (HTML read as text): the row and
    // the message still agree, and both show the HTML as written.
    let raw = ContentPolicy::default().with_html_mode(HtmlMode::Text);
    let items = Signal::new(vec![ChatMessage::markdown(
        "m1",
        ChatAuthor::new("ana", "Ana"),
        ChatTimestamp::new(TODAY, 9, 0),
        "<b>oi</b>",
    )]);
    let mut list = list_of(items).with_content_policy(raw);
    lay_out(&mut list, Locale::EnUs);
    let rect = LayoutRect::new(0.0, 0.0, WIDTH, HEIGHT);
    let row_label = list
        .list()
        .map(|l| l.virtual_accessibility_nodes(rect))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|n| n.label)
        .find(|label| label.starts_with("Ana"));
    let message_label = first_row(&list).map(Md3ChatMessage::accessible_label);
    assert_eq!(row_label.as_deref(), Some("Ana, 9:00 AM, <b>oi</b>"));
    assert_eq!(message_label, row_label, "the message reads as the row");
}

/// Half a million messages are about 27 million dp tall, past the
/// 2^24 dp an `f32` holds exactly (2 dp apart there). The list measures a
/// message's place in `f64`, so a 1 dp scroll moves it 1 dp.
const HALF_MILLION: usize = 500_000;

fn long_chat() -> (Signal<Vec<ChatMessage>>, Md3MessageList) {
    let items = Signal::new(messages(0..HALF_MILLION));
    let mut list = list_of(items);
    lay_out(&mut list, Locale::EnUs);
    let total = list.list().map_or(0.0, VirtualList::total_height_precise);
    assert!(total > 16_777_216.0, "past 2^24 dp: {total}");
    (items, list)
}

#[test]
fn chat_list_a_one_dp_scroll_far_down_moves_the_message_one_dp() {
    let (_items, mut list) = long_chat();
    // Off the bottom first, so the list stops following new messages.
    if let Some(inner) = list.list_mut() {
        inner.scroll_by(-1_000.0);
    }
    list.after_scroll();
    lay_out(&mut list, Locale::EnUs);
    assert!(!list.is_at_bottom());
    let id = list.first_visible_message().unwrap_or_default();
    let start = list.message_offset(&id).unwrap_or(f32::NAN);
    for step in 1..=5 {
        if let Some(inner) = list.list_mut() {
            inner.scroll_by(-1.0);
        }
        list.after_scroll();
        lay_out(&mut list, Locale::EnUs);
        let now = list.message_offset(&id).unwrap_or(f32::NAN);
        assert_eq!(now, start + step as f32, "step {step}: {start} -> {now}");
    }
}

#[test]
fn chat_list_older_messages_far_down_keep_the_anchor_to_the_dp() {
    let (items, mut list) = long_chat();
    // Up from the bottom by an odd amount (not a multiple of 2 dp).
    if let Some(inner) = list.list_mut() {
        inner.scroll_by(-1_001.0);
    }
    list.after_scroll();
    lay_out(&mut list, Locale::EnUs);
    assert!(!list.is_at_bottom());
    let anchor = list.first_visible_message().unwrap_or_default();
    let before = list.message_offset(&anchor);
    items.update(|v| {
        let mut older: Vec<ChatMessage> = (0..7)
            .map(|i| {
                let mut m = message(i);
                m.id = format!("older{i}");
                m
            })
            .collect();
        older.append(v);
        *v = older;
    });
    lay_out(&mut list, Locale::EnUs);
    assert_eq!(
        list.first_visible_message().as_deref(),
        Some(anchor.as_str())
    );
    assert_eq!(
        list.message_offset(&anchor),
        before,
        "the anchor did not move"
    );
}
