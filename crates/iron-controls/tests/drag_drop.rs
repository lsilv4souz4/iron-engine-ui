//! `Md3DragSource` and `Md3DropTarget` over the drag session of the core:
//! typed payloads, the order of what a target hears, the keyboard path and
//! its announcements, files of the operating system, and the long press of
//! a finger.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use iron_controls::drag_drop::{DropInfo, Md3DragSource, Md3DropTarget};
use iron_controls::text::Md3Text;
use iron_engine_core::core::accessibility::take_announcements;
use iron_engine_core::core::conductor::VirtualClock;
use iron_engine_core::core::coords::LogicalPoint;
use iron_engine_core::core::drag_drop::{
    drag_active, drag_session, drag_snapshot, end_host_drag, set_host_drag_data, start_host_drag,
    DragData, DragEffect, DragEffects, DragMode,
};
use iron_engine_core::core::feedback::{take_feedback_requests, FeedbackKind};
use iron_engine_core::core::file_drop::{FileDropBatch, FileDropBatcher};
use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::interaction::{InteractionManager, WidgetHitBox};
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, EventResponse, FlexContainer, Widget, WidgetId};
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::CssValue;
use iron_engine_core::js::events::{set_pointer_is_touch, DomEvent, DomEventKind};
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::render;

#[derive(Debug, Clone, PartialEq)]
struct Track(u32);

const SOURCE: WidgetId = WidgetId(9_100_001);
const PLAYLIST: WidgetId = WidgetId(9_100_002);
const NOTES: WidgetId = WidgetId(9_100_003);
const OUTER: WidgetId = WidgetId(9_100_004);
const INNER: WidgetId = WidgetId(9_100_005);
const FILES: WidgetId = WidgetId(9_100_006);
const COPIES: WidgetId = WidgetId(9_100_007);

type Log = Rc<RefCell<Vec<String>>>;

fn say(log: &Log, what: impl Into<String>) {
    log.borrow_mut().push(what.into());
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

/// A window with a tree, driven through an interaction manager.
struct Page {
    root: Box<dyn Widget>,
    manager: InteractionManager,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

impl Page {
    fn new(root: impl Widget + 'static) -> Self {
        let mut root: Box<dyn Widget> = Box::new(root);
        let frame = render(&mut root, &ThemeManager::default());
        Self {
            root,
            manager: InteractionManager::new(),
            hits: frame.hits,
            boxes: frame.boxes,
        }
    }
    fn center(&self, id: WidgetId) -> LogicalPoint {
        let r = self.boxes.get(&id).expect("the widget has a box");
        LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5)
    }
    fn down(&mut self, at: LogicalPoint) {
        self.manager
            .on_pointer_down(at, 0, &self.hits, &mut self.root, &self.boxes);
    }
    fn mv(&mut self, at: LogicalPoint) {
        self.manager
            .on_cursor_moved(at, &self.hits, &mut self.root, &self.boxes);
    }
    fn up(&mut self, at: LogicalPoint) {
        self.manager
            .on_pointer_up(at, 0, &self.hits, &mut self.root, &self.boxes);
    }
    /// Presses the source and drags far enough to start.
    fn pick(&mut self) {
        let at = self.center(SOURCE);
        self.down(at);
        self.mv(LogicalPoint::new(at.x + 2.0, at.y));
        self.mv(LogicalPoint::new(at.x + 12.0, at.y));
    }
    fn key(&mut self, key_code: u32, shift: bool) -> EventResponse {
        let event = DomEvent::new(DomEventKind::KeyDown {
            key_code,
            shift,
            ctrl: false,
            alt: false,
        });
        self.manager
            .dispatch_keyboard_event(&event, &mut self.root, &self.hits, &self.boxes)
    }
    fn step(&mut self) -> bool {
        tick_child(self.root.as_mut(), 0.016)
    }
}

/// A box big enough to aim at.
fn sized() -> FlexDivStyle {
    FlexDivStyle::col()
        .with_width(CssValue::Dp(240.0))
        .with_height(CssValue::Dp(48.0))
}

fn source(log: &Log) -> Md3DragSource {
    let (started, ended) = (log.clone(), log.clone());
    Md3DragSource::new(Md3Text::new("Track 7"))
        .with_id(SOURCE)
        .with_layout_style(sized())
        .with_label("Track 7")
        .with_data(|| DragData::new(Track(7)).with_label("Track 7"))
        .with_on_drag_start(move || say(&started, "start"))
        .with_on_drag_end(move |dropped| say(&ended, format!("end {dropped}")))
}

fn target(id: WidgetId, name: &'static str, log: &Log) -> Md3DropTarget {
    let (hover, over, drop) = (log.clone(), log.clone(), log.clone());
    Md3DropTarget::new(Md3Text::new(name))
        .with_id(id)
        .with_layout_style(sized())
        .with_label(name)
        .with_on_hover(move |on| say(&hover, format!("{name} hover {on}")))
        .with_on_drag_over(move |_: &Track, _| say(&over, format!("{name} over")))
        .with_on_drop(move |track: &Track, info: DropInfo| {
            say(
                &drop,
                format!(
                    "{name} drop {} {:?} from {:?}",
                    track.0,
                    info.effect,
                    info.source.map(|s| s == SOURCE)
                ),
            );
        })
}

/// A source, a target for tracks and a target for text.
fn page(log: &Log) -> Page {
    let notes = log.clone();
    Page::new(
        FlexContainer::col()
            .with_child(source(log))
            .with_child(target(PLAYLIST, "Playlist", log))
            .with_child(
                Md3DropTarget::new(Md3Text::new("Notes"))
                    .with_id(NOTES)
                    .with_layout_style(sized())
                    .with_on_hover(move |on| say(&notes, format!("Notes hover {on}")))
                    .accepting::<String>(),
            ),
    )
}

#[test]
fn a_dragged_value_reaches_the_target_that_takes_its_type() {
    let log = Log::default();
    let mut page = page(&log);
    let signals = drag_session();
    let _ = take_feedback_requests();

    let at = page.center(SOURCE);
    page.down(at);
    // Below the system's drag distance nothing starts.
    page.mv(LogicalPoint::new(at.x + 2.0, at.y));
    assert!(!drag_active());
    page.mv(LogicalPoint::new(at.x + 12.0, at.y));
    assert_eq!(take(&log), ["start"]);
    assert!(signals.active.get());
    assert_eq!(signals.source.get(), Some(SOURCE));
    assert_eq!(signals.label.get(), "Track 7");
    assert_eq!(take_feedback_requests(), [FeedbackKind::DragStart]);

    // Enter, then over on every move, in this order.
    page.mv(page.center(PLAYLIST));
    assert_eq!(take(&log), ["Playlist hover true", "Playlist over"]);
    assert_eq!(signals.target.get(), Some(PLAYLIST));
    assert_eq!(signals.effect.get(), Some(DragEffect::Move));
    let mut near = page.center(PLAYLIST);
    near.x += 3.0;
    page.mv(near);
    assert_eq!(take(&log), ["Playlist over"]);

    // A target of another type is not a target: the playlist leaves.
    page.mv(page.center(NOTES));
    assert_eq!(take(&log), ["Playlist hover false"]);
    assert_eq!(signals.target.get(), None);

    page.mv(page.center(PLAYLIST));
    take(&log);
    page.up(page.center(PLAYLIST));
    assert_eq!(
        take(&log),
        [
            "Playlist over",
            "Playlist hover false",
            "Playlist drop 7 Move from Some(true)",
            "end true"
        ]
    );
    assert!(!drag_active() && !signals.active.get());
    assert_eq!(take_feedback_requests(), [FeedbackKind::Drop]);
}

#[test]
fn a_release_over_nothing_ends_without_a_drop() {
    let log = Log::default();
    let mut page = page(&log);
    page.pick();
    page.mv(page.center(NOTES));
    page.up(page.center(NOTES));
    assert_eq!(take(&log), ["start", "end false"]);
    assert!(!drag_active());
    // Nothing happens to the targets without a session.
    page.mv(page.center(PLAYLIST));
    page.down(page.center(PLAYLIST));
    page.up(page.center(PLAYLIST));
    assert!(take(&log).is_empty());
}

#[test]
fn escape_cancels_and_the_target_leaves() {
    let log = Log::default();
    let mut page = page(&log);
    page.pick();
    page.mv(page.center(PLAYLIST));
    take(&log);
    assert_eq!(page.key(vk::Escape, false), EventResponse::Consumed);
    assert_eq!(take(&log), ["Playlist hover false", "end false"]);
    assert!(!drag_active());
}

#[test]
fn the_innermost_target_that_takes_the_payload_wins() {
    let log = Log::default();
    let mut page = Page::new(
        FlexContainer::col().with_child(source(&log)).with_child(
            Md3DropTarget::new(
                FlexContainer::col()
                    .with_child(Md3Text::new("Album"))
                    .with_child(target(INNER, "Inner", &log)),
            )
            .with_id(OUTER)
            .with_layout_style(
                FlexDivStyle::col()
                    .with_width(CssValue::Dp(320.0))
                    .with_padding_all(16.0),
            )
            .with_on_hover({
                let log = log.clone();
                move |on| say(&log, format!("Outer hover {on}"))
            })
            .accepting::<Track>(),
        ),
    );
    page.pick();
    take(&log);
    page.mv(page.center(INNER));
    assert_eq!(take(&log), ["Inner hover true", "Inner over"]);
    // Out of the inner one, still inside the outer one.
    let outer = *page.boxes.get(&OUTER).unwrap();
    page.mv(LogicalPoint::new(outer.x + 2.0, outer.y + 2.0));
    assert_eq!(take(&log), ["Inner hover false", "Outer hover true"]);
    page.up(LogicalPoint::new(outer.x + 2.0, outer.y + 2.0));
    assert_eq!(take(&log), ["Outer hover false", "end true"]);
}

#[test]
fn effects_and_conditions_decide_what_is_accepted() {
    let log = Log::default();
    let drop = log.clone();
    let allow = Signal::new(false);
    let mut page = Page::new(
        FlexContainer::col()
            .with_child(source(&log).with_effects(DragEffect::Move | DragEffect::Copy))
            .with_child(
                // Asks for a link: this source does not allow it.
                target(PLAYLIST, "Playlist", &log).with_effect(DragEffect::Link),
            )
            .with_child(
                Md3DropTarget::new(Md3Text::new("Copies"))
                    .with_id(COPIES)
                    .with_layout_style(sized())
                    .with_effect(DragEffect::Copy)
                    .with_accept(move |track: &Track| allow.get() && track.0 == 7)
                    .with_on_drop(move |_: &Track, info| say(&drop, format!("{:?}", info.effect))),
            ),
    );
    page.pick();
    take(&log);
    page.mv(page.center(PLAYLIST));
    assert!(take(&log).is_empty());
    page.mv(page.center(COPIES));
    assert_eq!(drag_snapshot().unwrap().target, None);
    allow.set(true);
    page.mv(page.center(COPIES));
    assert_eq!(drag_snapshot().unwrap().effect, Some(DragEffect::Copy));
    page.up(page.center(COPIES));
    assert_eq!(take(&log), ["Copy", "end true"]);
    assert_eq!(
        DragEffects::from(DragEffect::Copy),
        DragEffects::COPY,
        "one effect is a set of one"
    );
}

#[test]
fn the_keyboard_picks_up_chooses_a_target_and_drops_with_announcements() {
    let log = Log::default();
    let mut page = page(&log);
    let _ = take_announcements();
    page.manager.focused_widget = Some(SOURCE);
    assert_eq!(page.key(vk::Space, false), EventResponse::Consumed);
    assert_eq!(take(&log), ["start"]);
    assert_eq!(drag_snapshot().unwrap().mode, DragMode::Keyboard);
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("Track 7 picked up."), "{said:?}");

    // Only the target that takes a track is offered.
    page.key(vk::Tab, false);
    assert_eq!(take(&log), ["Playlist hover true", "Playlist over"]);
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said, ["Drop on Playlist"]);
    page.key(vk::Tab, false);
    assert!(take(&log).is_empty(), "the only target stays the target");
    assert_eq!(page.manager.focused_widget, Some(SOURCE));

    page.key(vk::Enter, false);
    assert_eq!(
        take(&log),
        [
            "Playlist hover false",
            "Playlist drop 7 Move from Some(true)",
            "end true"
        ]
    );
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said, ["Track 7 dropped"]);

    // Escape cancels and says so.
    page.key(vk::Enter, false);
    page.key(vk::ArrowDown, false);
    take(&log);
    let _ = take_announcements();
    page.key(vk::Escape, false);
    assert_eq!(take(&log), ["Playlist hover false", "end false"]);
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said, ["Track 7: drag cancelled"]);
    assert!(!drag_active());
}

#[test]
fn a_source_is_focusable_named_and_tinted_while_its_payload_is_away() {
    let log = Log::default();
    let mut page = page(&log);
    let rect = *page.boxes.get(&SOURCE).unwrap();
    let node = iron_engine_core::core::widget::find_widget(page.root.as_ref(), SOURCE)
        .and_then(|w| w.accessibility_node(rect))
        .expect("a focusable source has a node");
    assert_eq!(node.label.as_deref(), Some("Track 7"));
    assert!(page.hits.iter().any(|h| h.id == SOURCE && h.is_focusable));
    let theme = ThemeManager::default();
    let ghost = |page: &Page| {
        let mut out = Vec::new();
        iron_engine_core::core::widget::find_widget(page.root.as_ref(), SOURCE)
            .unwrap()
            .render_overlay(rect, rect, &theme, &mut out);
        out.len()
    };
    assert_eq!(ghost(&page), 0);
    page.pick();
    assert_eq!(ghost(&page), 1);
    // The target under the payload shows its highlight.
    page.mv(page.center(PLAYLIST));
    let target_rect = *page.boxes.get(&PLAYLIST).unwrap();
    let mut out = Vec::new();
    iron_engine_core::core::widget::find_widget(page.root.as_ref(), PLAYLIST)
        .unwrap()
        .render_overlay(target_rect, target_rect, &theme, &mut out);
    assert_eq!(out.len(), 1);
    assert!(out[0].border_color[3] > 0.0, "the outline is the theme's");
    page.up(page.center(PLAYLIST));
    assert_eq!(ghost(&page), 0);
    // A source without a payload is no tab stop.
    let mut plain: Box<dyn Widget> = Box::new(Md3DragSource::new(Md3Text::new("x")));
    assert!(!plain.is_focusable());
    assert!(render(&mut plain, &theme)
        .hits
        .iter()
        .all(|h| !h.is_focusable));
}

#[test]
fn files_of_the_system_reach_the_same_target_once_per_gesture() {
    let log = Log::default();
    let (hover, drop) = (log.clone(), log.clone());
    let mut page = Page::new(
        FlexContainer::col().with_child(
            Md3DropTarget::new(Md3Text::new("Drop files"))
                .with_id(FILES)
                .with_layout_style(sized())
                .with_file_extensions(["mp4"])
                .with_on_hover(move |on| say(&hover, format!("hover {on}")))
                .with_on_drop(move |files: &FileDropBatch, info: DropInfo| {
                    let names: Vec<&str> = files.files.iter().map(|f| f.name.as_str()).collect();
                    say(
                        &drop,
                        format!(
                            "{names:?} rejected {} {:?} {:?}",
                            files.rejected.len(),
                            info.effect,
                            info.source
                        ),
                    );
                }),
        ),
    );
    // The host opens a session with no source while the files hover; the
    // browser does not name them yet.
    let at = page.center(FILES);
    assert!(start_host_drag(at, FileDropBatch::default().drag_start()));
    page.manager
        .drag_over(at, &page.hits, &mut page.root, &page.boxes);
    assert_eq!(take(&log), ["hover true"]);
    // At the drop the host hands over every file of the gesture at once.
    let mut gesture = FileDropBatcher::default();
    for path in ["C:/clips/a.mp4", "C:/clips/b.mp4", "C:/clips/notes.txt"] {
        gesture.push(path, at);
    }
    assert!(set_host_drag_data(gesture.take().unwrap().drag_data()));
    assert!(page
        .manager
        .drag_drop_at(at, &page.hits, &mut page.root, &page.boxes));
    assert!(end_host_drag());
    assert_eq!(
        take(&log),
        ["hover false", "[\"a.mp4\", \"b.mp4\"] rejected 1 Copy None"]
    );
    page.step();
    assert!(take(&log).is_empty(), "one call per gesture");
    // Files the platform names while they hover, none of the target's
    // extensions: it does not take them.
    let mut notes = FileDropBatcher::default();
    notes.push("C:/clips/notes.txt", at);
    assert!(start_host_drag(at, notes.take().unwrap().drag_start()));
    page.manager
        .drag_over(at, &page.hits, &mut page.root, &page.boxes);
    assert!(take(&log).is_empty());
    assert_eq!(drag_snapshot().unwrap().target, None);
    assert!(end_host_drag());
    // Files that leave the window: the target leaves too.
    assert!(start_host_drag(at, FileDropBatch::default().drag_start()));
    page.manager
        .drag_over(at, &page.hits, &mut page.root, &page.boxes);
    page.manager.drag_exit(&mut page.root, &page.boxes);
    assert!(end_host_drag());
    assert_eq!(take(&log), ["hover true", "hover false"]);
    assert!(!drag_active());
}

#[test]
fn the_file_drop_zone_has_the_shape_of_every_file_target() {
    use iron_controls::extras::Md3FileDropZone;
    const ZONE: WidgetId = WidgetId(9_100_008);
    let log = Log::default();
    let (hover, drop) = (log.clone(), log.clone());
    let mut zone = Md3FileDropZone::default()
        .with_file_extensions(["png"])
        .with_on_hover(move |on| say(&hover, format!("hover {on}")))
        .with_on_drop(move |files: &FileDropBatch, info: DropInfo| {
            let names: Vec<&str> = files.files.iter().map(|f| f.name.as_str()).collect();
            say(
                &drop,
                format!(
                    "{names:?} rejected {} at {},{} {:?} {:?}",
                    files.rejected.len(),
                    files.position.x,
                    files.position.y,
                    info.effect,
                    info.source
                ),
            );
        });
    zone.id = ZONE;
    let mut page = Page::new(FlexContainer::col().with_child(zone));
    let at = page.center(ZONE);
    // Files named while they hover, none a png: not the zone's.
    let mut notes = FileDropBatcher::default();
    notes.push("C:/clips/notes.txt", at);
    assert!(start_host_drag(at, notes.take().unwrap().drag_start()));
    page.manager
        .drag_over(at, &page.hits, &mut page.root, &page.boxes);
    assert_eq!(drag_snapshot().unwrap().target, None);
    assert!(end_host_drag());
    assert!(take(&log).is_empty());
    // Not named yet: the zone takes them, says so, and sorts the drop.
    assert!(start_host_drag(at, FileDropBatch::default().drag_start()));
    page.manager
        .drag_over(at, &page.hits, &mut page.root, &page.boxes);
    assert_eq!(drag_snapshot().unwrap().target, Some(ZONE));
    assert_eq!(take(&log), ["hover true"]);
    let mut gesture = FileDropBatcher::default();
    for path in ["C:/img/a.png", "C:/img/b.txt"] {
        gesture.push(path, at);
    }
    assert!(set_host_drag_data(gesture.take().unwrap().drag_data()));
    assert!(page
        .manager
        .drag_drop_at(at, &page.hits, &mut page.root, &page.boxes));
    assert!(end_host_drag());
    assert_eq!(
        take(&log),
        [
            "hover false".to_owned(),
            format!("[\"a.png\"] rejected 1 at {},{} Copy None", at.x, at.y)
        ]
    );
}

#[test]
fn a_finger_drags_after_a_long_press_and_scrolls_before_it() {
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let log = Log::default();
    let mut page = page(&log);
    page.manager.touch_input = true;
    let at = page.center(SOURCE);
    page.down(at);
    // Moving at once is a pan: no drag, now or later.
    page.mv(LogicalPoint::new(at.x, at.y + 30.0));
    clock.advance(Duration::from_millis(600));
    page.step();
    assert!(!drag_active());
    page.up(LogicalPoint::new(at.x, at.y + 30.0));
    assert!(take(&log).is_empty());

    page.down(at);
    assert!(!page.root.tick_idle());
    clock.advance(Duration::from_millis(499));
    page.step();
    assert!(!drag_active());
    clock.advance(Duration::from_millis(1));
    page.step();
    assert!(drag_active());
    assert_eq!(take(&log), ["start"]);
    page.mv(page.center(PLAYLIST));
    page.up(page.center(PLAYLIST));
    assert_eq!(
        take(&log),
        [
            "Playlist hover true",
            "Playlist over",
            "Playlist over",
            "Playlist hover false",
            "Playlist drop 7 Move from Some(true)",
            "end true"
        ]
    );
    set_pointer_is_touch(false);
}

#[test]
fn content_built_from_the_target_state_follows_the_drag() {
    let log = Log::default();
    let seen: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
    let keep = seen.clone();
    let mut page = Page::new(
        FlexContainer::col().with_child(source(&log)).with_child(
            Md3DropTarget::build(move |over| {
                *keep.borrow_mut() = Some(over);
                Md3Text::new("Playlist")
            })
            .with_id(PLAYLIST)
            .with_layout_style(sized())
            .accepting::<Track>(),
        ),
    );
    let over = seen.borrow().expect("the builder ran");
    assert!(!over.get());
    page.pick();
    page.mv(page.center(PLAYLIST));
    assert!(over.get());
    page.up(page.center(PLAYLIST));
    assert!(!over.get());
}

/// A finger that picks the payload up with a long press and lifts without
/// moving ends the drag; the content under it is not clicked.
#[test]
fn lifting_the_finger_after_the_pick_up_does_not_click_the_content() {
    use iron_controls::actions::{ButtonVariant, Md3Button};
    const BUTTON: WidgetId = WidgetId(9_100_008);
    struct Finger;
    impl Drop for Finger {
        fn drop(&mut self) {
            set_pointer_is_touch(false);
        }
    }
    let clock = VirtualClock::new();
    let _time = clock.enter();
    let _finger = Finger;
    let log = Log::default();
    let (clicked, started, ended) = (log.clone(), log.clone(), log.clone());
    let mut button = Md3Button::new("Track 7", ButtonVariant::Text)
        .with_on_click(move || say(&clicked, "click"));
    button.id = BUTTON;
    let mut page = Page::new(
        FlexContainer::col().with_child(
            Md3DragSource::new(button)
                .with_id(SOURCE)
                // The button under the finger takes the press, not the
                // focusable box of the source around it.
                .with_keyboard(false)
                .with_data(|| DragData::new(Track(7)).with_label("Track 7"))
                .with_on_drag_start(move || say(&started, "start"))
                .with_on_drag_end(move |dropped| say(&ended, format!("end {dropped}"))),
        ),
    );
    page.manager.touch_input = true;
    let at = page.center(BUTTON);
    page.down(at);
    clock.advance(Duration::from_millis(500));
    page.step();
    assert!(drag_active());
    page.up(at);
    assert!(!drag_active());
    assert_eq!(take(&log), ["start", "end false"]);
    // The next tap is an ordinary one.
    page.down(at);
    page.up(at);
    assert_eq!(take(&log), ["click"]);
}
