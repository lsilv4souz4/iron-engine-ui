//! Autocomplete with delay (conductor timer), minimum number of
//! characters, async source discarding stale responses, list through
//! `PopupHost` and the "n results" announcement.

use crate::support;
use crate::support::widgets::focus;
use support::*;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_engine_ui::core::accessibility::{
    take_announcements, AccessibilityRole, AccessibleHasPopup,
};
use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    match_range, Md3Autocomplete, Suggestion, SuggestionResponder, SuggestionSource,
};

const COUNTRIES: [&str; 6] = [
    "Brasil",
    "Bolívia",
    "Bélgica",
    "Chile",
    "Colômbia",
    "Argentina",
];
const ESCAPE: u32 = 27;

fn alt_down() -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: DOWN,
        shift: false,
        ctrl: false,
        alt: true,
    })
}

/// Sync list source counting its queries.
fn counted_source() -> (Rc<RefCell<Vec<String>>>, SuggestionSource) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let source = SuggestionSource::sync(move |q| {
        sink.borrow_mut().push(q.to_owned());
        COUNTRIES
            .iter()
            .filter(|c| match_range(c, q).is_some())
            .map(|c| Suggestion::new(*c))
            .collect()
    });
    (log, source)
}

#[test]
fn two_keys_within_100_ms_make_one_query() -> Result<(), String> {
    let rt = TestRuntime::new();
    let mut host = HeadlessHost::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let (log, source) = counted_source();
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(250)
        .with_source(source);
    a.set_wakeup_notifier(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }));
    let r = std_layout(&mut a, 320.0)?;
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("b"));
    assert!(a.is_pending());
    rt.advance(Duration::from_millis(60));
    let _ = host.drain();
    assert!(
        !a.tick(FRAME),
        "the delay is a timer: no ticking while it runs"
    );
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("r"));
    rt.advance(Duration::from_millis(200));
    let _ = host.drain();
    a.tick(FRAME);
    assert!(
        log.borrow().is_empty(),
        "260 ms after b, 200 ms after r: nothing yet"
    );
    assert_eq!(wakes.load(Ordering::Relaxed), 0, "b's timer was cancelled");
    rt.advance(Duration::from_millis(60));
    let _ = host.drain();
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert!(a.tick(FRAME));
    assert_eq!(*log.borrow(), vec!["br".to_owned()]);
    assert_eq!(a.query_count(), 1);
    assert!(a.is_open());
    assert_eq!(a.suggestions(), &[Suggestion::new("Brasil")]);
    assert!(!a.is_pending());
    assert_idle(&mut a, r)?;
    Ok(())
}

#[test]
fn minimum_length_gates_queries_and_closes() -> Result<(), String> {
    let (log, source) = counted_source();
    let mut a = Md3Autocomplete::new("Country")
        .with_min_length(2)
        .with_delay_ms(0)
        .with_source(source);
    let r = std_layout(&mut a, 320.0)?;
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("c"));
    assert!(log.borrow().is_empty() && !a.is_pending() && !a.is_open());
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("o"));
    assert_eq!(*log.borrow(), vec!["co".to_owned()]);
    assert!(a.is_open());
    assert_eq!(a.suggestions().len(), 1);
    a.handle_event(&key(BACKSPACE), r);
    assert!(!a.is_open(), "below the minimum the list closes");
    assert!(a.suggestions().is_empty());
    assert_eq!(log.borrow().len(), 1);
    Ok(())
}

#[test]
fn stale_response_never_replaces_the_newest() -> Result<(), String> {
    let responders: Rc<RefCell<Vec<SuggestionResponder>>> = Rc::default();
    let keep = responders.clone();
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(SuggestionSource::callback(move |_, responder| {
            keep.borrow_mut().push(responder)
        }));
    let r = std_layout(&mut a, 320.0)?;
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("b"));
    assert!(a.is_loading());
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("o"));
    let mut pending: Vec<SuggestionResponder> = responders.borrow_mut().drain(..).collect();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[1].query(), "bo");
    let newest = pending.remove(1);
    let oldest = pending.remove(0);
    // The old answer arrives first: dropped, still loading.
    oldest.respond(vec![Suggestion::new("Brasil"), Suggestion::new("Bélgica")]);
    a.tick(FRAME);
    assert!(a.suggestions().is_empty() && a.is_loading());
    assert_eq!(a.stale_discarded(), 1);
    newest.respond(vec![Suggestion::new("Bolívia")]);
    a.tick(FRAME);
    assert_eq!(a.suggestions(), &[Suggestion::new("Bolívia")]);
    assert!(!a.is_loading() && a.is_open());
    Ok(())
}

#[test]
fn stale_answer_after_newest_is_ignored_and_loading_paints_indicator() -> Result<(), String> {
    let responders: Rc<RefCell<Vec<SuggestionResponder>>> = Rc::default();
    let keep = responders.clone();
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(SuggestionSource::callback(move |_, responder| {
            keep.borrow_mut().push(responder)
        }));
    let r = std_layout(&mut a, 320.0)?;
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("ch"));
    let (_, text) = {
        let theme = ThemeManager::default();
        let (mut p, mut t) = (Vec::new(), Vec::new());
        a.render_overlay(r, r, &theme, &mut p);
        a.render_overlay_text(r, r, &theme, &mut t);
        (p, t)
    };
    assert_eq!(text.len(), 1, "loading indicator in the trailing area");
    let mut all: Vec<SuggestionResponder> = responders.borrow_mut().drain(..).collect();
    let newest = all.pop().ok_or("no newest")?;
    newest.respond(vec![Suggestion::new("Chile")]);
    a.tick(FRAME);
    for old in all {
        old.respond(vec![Suggestion::new("Velho")]);
    }
    a.tick(FRAME);
    assert_eq!(a.suggestions(), &[Suggestion::new("Chile")]);
    assert_eq!(a.stale_discarded(), 1);
    assert_idle(&mut a, r)?;
    Ok(())
}

#[test]
fn compute_source_delivers_on_the_ui_thread() -> Result<(), String> {
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(SuggestionSource::compute(|q| {
            COUNTRIES
                .iter()
                .filter(|c| match_range(c, q).is_some())
                .map(|c| Suggestion::new(*c))
                .collect()
        }));
    let r = std_layout(&mut a, 320.0)?;
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("ia"));
    for _ in 0..500 {
        a.tick(FRAME);
        if !a.is_loading() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!a.is_loading());
    assert_eq!(a.suggestions().len(), 2, "Bolívia, Colômbia");
    Ok(())
}

#[test]
fn apg_keyboard_and_selection() -> Result<(), String> {
    let chosen = Rc::new(RefCell::new(Vec::new()));
    let sink = chosen.clone();
    let changes = Rc::new(Cell::new(0));
    let c = changes.clone();
    let (_, source) = counted_source();
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(source)
        .with_on_change(move |_| c.set(c.get() + 1))
        .with_on_select(move |s| sink.borrow_mut().push(s));
    let r = std_layout(&mut a, 320.0)?;
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("b"));
    assert_eq!(changes.get(), 1);
    assert_eq!(a.suggestions().len(), 4);
    assert!(
        a.is_open() && a.highlighted().is_none(),
        "focus stays in the input"
    );
    assert_eq!(a.handle_event(&key(DOWN), r), EventResponse::Consumed);
    assert_eq!(a.highlighted(), Some(0));
    a.handle_event(&key(DOWN), r);
    assert_eq!(a.highlighted(), Some(1));
    a.handle_event(&key(UP), r);
    a.handle_event(&key(UP), r);
    assert_eq!(a.highlighted(), Some(3), "Up wraps to the last");
    // Esc closes, then clears.
    assert_eq!(a.handle_event(&key(ESCAPE), r), EventResponse::Consumed);
    assert!(!a.is_open());
    assert_eq!(a.text(), "b");
    // Alt+Down opens without moving; Down then moves.
    a.handle_event(&alt_down(), r);
    assert!(a.is_open() && a.highlighted().is_none());
    a.handle_event(&key(DOWN), r);
    a.handle_event(&key(DOWN), r);
    assert_eq!(a.handle_event(&key(ENTER), r), EventResponse::Consumed);
    assert_eq!(a.text(), "Bolívia");
    assert!(!a.is_open());
    assert_eq!(*chosen.borrow(), vec![Suggestion::new("Bolívia")]);
    assert_eq!(a.query_count(), 1, "accepting does not query");
    a.handle_event(&key(ESCAPE), r);
    assert_eq!(a.text(), "", "second Esc clears");
    Ok(())
}

#[test]
fn click_on_row_accepts_and_outside_click_dismisses() -> Result<(), String> {
    let (_, source) = counted_source();
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(source);
    let r = std_layout(&mut a, 320.0)?;
    let viewport = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    let theme = ThemeManager::default();
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("b"));
    let mut prims = Vec::new();
    a.render_overlay(r, viewport, &theme, &mut prims);
    let panel = a.panel(r, viewport);
    assert!(
        panel.rect().width >= r.width - 0.5,
        "at least the field's width"
    );
    assert!(panel.rect().y >= r.y + r.height, "below the field");
    let row = panel.row_rect(1);
    let (x, y) = center(row);
    click(&mut a, r, x, y);
    assert_eq!(a.text(), "Bolívia");
    assert!(!a.is_open());
    // Outside click: light dismiss.
    KeyDsl::send(&mut a, r, &KeyDsl::type_text(" "));
    a.handle_event(&key(BACKSPACE), r);
    assert!(a.is_open());
    a.render_overlay(r, viewport, &theme, &mut prims);
    click(&mut a, r, 790.0, 590.0);
    assert!(!a.is_open());
    Ok(())
}

#[test]
fn matched_substring_is_bold() -> Result<(), String> {
    assert_eq!(match_range("Colômbia", "LÔM"), Some(2..6));
    assert_eq!(match_range("Brasil", "x"), None);
    let (_, source) = counted_source();
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(source);
    let r = std_layout(&mut a, 320.0)?;
    let viewport = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("bra"));
    let theme = ThemeManager::default();
    let mut text = Vec::new();
    a.render_overlay_text(r, viewport, &theme, &mut text);
    let bold = text
        .iter()
        .find(|t| t.text.as_ref() == "Bra")
        .ok_or("no match segment")?;
    let rest = text
        .iter()
        .find(|t| t.text.as_ref() == "sil")
        .ok_or("no rest")?;
    assert!(bold.weight > rest.weight && bold.weight >= 700);
    Ok(())
}

#[test]
fn accessibility_combobox_listbox_and_announce() -> Result<(), String> {
    let _ = take_announcements();
    let (_, source) = counted_source();
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(source);
    let r = std_layout(&mut a, 320.0)?;
    let node = a.accessibility_node(r).ok_or("no node")?;
    assert_eq!(node.role, AccessibilityRole::ComboBox);
    assert_eq!(node.has_popup, Some(AccessibleHasPopup::ListBox));
    assert_eq!(node.expanded, Some(false));
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("b"));
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said, vec!["4 results".to_owned()]);
    a.handle_event(&key(DOWN), r);
    let q = A11yQuery::of_widget(&a, r);
    q.assert_tree_valid()?;
    let options = q.by_role(AccessibilityRole::ListBoxOption);
    assert_eq!(options.len(), 4);
    assert!(options
        .iter()
        .enumerate()
        .all(|(i, o)| o.pos_in_set == Some(i + 1) && o.set_size == Some(4)));
    let active = q
        .active_descendant_of(a.id())
        .ok_or("no active descendant")?;
    assert_eq!(active.label.as_deref(), Some("Brasil"));
    let node = a.accessibility_node(r).ok_or("no node")?;
    assert_eq!(node.expanded, Some(true));
    // Same count again: no second announcement; a new count announces once.
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("r"));
    a.handle_event(&key(BACKSPACE), r);
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said, vec!["1 result".to_owned(), "4 results".to_owned()]);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("o"));
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("l"));
    let said: Vec<String> = take_announcements().into_iter().map(|a| a.text).collect();
    assert_eq!(said, vec!["1 result".to_owned()], "bo and bol both 1");
    Ok(())
}

#[test]
fn idle_without_pending_work() -> Result<(), String> {
    let _rt = TestRuntime::new();
    let _host = HeadlessHost::new();
    let (_, source) = counted_source();
    let mut a = Md3Autocomplete::new("Country").with_source(source);
    let r = std_layout(&mut a, 320.0)?;
    assert_idle(&mut a, r)?;
    assert!(!a.tick(FRAME));
    Ok(())
}

/// The wheel over the suggestion panel moves the window of rows (the
/// list shows six; before, only the keyboard moved it).
#[test]
fn the_wheel_scrolls_the_suggestion_list() -> Result<(), String> {
    let names: Vec<String> = (0..20).map(|i| format!("Opção {i:02}")).collect();
    let mut a = Md3Autocomplete::new("Country")
        .with_delay_ms(0)
        .with_source(SuggestionSource::from_list(names));
    let r = std_layout(&mut a, 320.0)?;
    focus(&mut a, r);
    KeyDsl::send(&mut a, r, &KeyDsl::type_text("o"));
    assert!(a.is_open());
    assert_eq!(a.suggestion_window(), 0..6);
    // The panel is placed on the first routed pointer event.
    let mut hover = DomEvent::new(DomEventKind::PointerMove {
        x: r.x + 10.0,
        y: r.y + r.height + 10.0,
    });
    hover.client_x = r.x + 10.0;
    hover.client_y = r.y + r.height + 10.0;
    a.handle_event(&hover, r);
    let panel = a.suggestion_panel_rect();
    assert!(panel.height > 0.0, "placed: {panel:?}");
    let mut wheel = DomEvent::new(DomEventKind::Wheel {
        delta_x: 0.0,
        delta_y: -100.0,
    });
    wheel.client_x = panel.x + panel.width * 0.5;
    wheel.client_y = panel.y + panel.height * 0.5;
    let response = a.handle_event(&wheel, r);
    assert_eq!(
        response,
        EventResponse::Consumed,
        "the panel takes the wheel"
    );
    let window = a.suggestion_window();
    assert!(
        window.start >= 2 && window.start <= 3,
        "two or three rows down: {window:?}"
    );
    for _ in 0..20 {
        a.handle_event(&wheel, r);
    }
    assert_eq!(a.suggestion_window(), 14..20, "stops at the last page");
    wheel.kind = DomEventKind::Wheel {
        delta_x: 0.0,
        delta_y: 100.0,
    };
    for _ in 0..20 {
        a.handle_event(&wheel, r);
    }
    assert_eq!(a.suggestion_window(), 0..6, "and back to the top");
    Ok(())
}
