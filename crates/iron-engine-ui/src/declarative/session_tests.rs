//! Events raised inside a handler, a handler that panics, the
//! slots of retyped keys, and the handle that does not keep the session alive.

use super::*;
use crate::declarative::hot_reload_tests::frame;
use crate::declarative::{load_str, Format};

fn session(text: &str) -> Result<Session, String> {
    let screen = load_str(text, Format::Json).map_err(|e| e.to_string())?;
    Ok(Session::new(screen))
}

/// What the user does in a field: write the signal the widget writes.
fn user_types(session: &Session, key: &str, value: &str) -> Result<(), String> {
    match session.slot(key).map_err(|e| e.to_string())? {
        Slot::Text(s) => s.set(value.to_owned()),
        _ => return Err(format!("{key} is not text")),
    }
    Ok(())
}

type Log = Rc<RefCell<Vec<(EventKind, String)>>>;

const TWO_FIELDS: &str = r#"{"state":{"a":"","b":""},
  "root":{"type":"column","children":[
    {"type":"text_field","id":"fa","label":"A","bind":"a"},
    {"type":"text_field","id":"fb","label":"B","bind":"b"},
    {"type":"button","id":"go","label":"Go","on_click":"go"}]}}"#;

#[test]
fn set_inside_a_change_handler_raises_no_extra_change() -> Result<(), String> {
    let session = session(TWO_FIELDS)?;
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&log);
    let inside = session.clone();
    session.set_handler(move |e| {
        sink.borrow_mut().push((e.kind, e.source.clone()));
        if e.kind == EventKind::Change && e.source == "a" {
            // The handler mirrors `a` into `b`: not a user edit of `b`.
            let _ = inside.set_text("b", &e.value);
        }
    });
    user_types(&session, "a", "hello")?;
    assert_eq!(
        *log.borrow(),
        vec![(EventKind::Change, "a".to_owned())],
        "only the user's edit is a Change"
    );
    assert_eq!(session.get_text("b"), Ok("hello".to_owned()));
    // The next user edit still reports.
    user_types(&session, "b", "mine")?;
    assert_eq!(log.borrow().len(), 2, "{:?}", log.borrow());
    session.clear_handler();
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))] // wasm32 aborts on panic: nothing to catch
fn a_panicking_handler_does_not_stop_later_events() -> Result<(), String> {
    let session = session(TWO_FIELDS)?;
    let seen = Rc::new(Cell::new(0u32));
    let count = Rc::clone(&seen);
    session.set_handler(move |_| {
        count.set(count.get() + 1);
        if count.get() == 1 {
            std::panic::resume_unwind(Box::new("handler failed on purpose"));
        }
    });
    let first = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| session.activate("go")));
    assert!(first.is_err(), "the first event panics");
    // The session still works: the handler is back and gets the next event.
    session.activate("go").map_err(|e| e.to_string())?;
    assert_eq!(seen.get(), 2, "the second event reached the handler");
    session.clear_handler();
    Ok(())
}

#[test]
fn retyping_a_key_disposes_its_old_slot_and_effect() -> Result<(), String> {
    let as_number = r#"{"state":{"x":1},"root":{"type":"text","bind":"x"}}"#;
    let as_text = r#"{"state":{"x":"a"},"root":{"type":"text","bind":"x"}}"#;
    let session = session(as_number)?;
    let mut root = session.root_widget();
    let _ = frame(&mut root);
    let flip = |text: &str, root: &mut Box<dyn Widget>| -> Result<(), String> {
        session.replace_screen(load_str(text, Format::Json).map_err(|e| e.to_string())?);
        let _ = frame(root);
        Ok(())
    };
    for i in 0..4 {
        flip(if i % 2 == 0 { as_text } else { as_number }, &mut root)?;
    }
    let before = crate::core::graph::live_node_count();
    for i in 0..20 {
        flip(if i % 2 == 0 { as_text } else { as_number }, &mut root)?;
    }
    let after = crate::core::graph::live_node_count();
    assert_eq!(
        after, before,
        "20 more retypes must not leave signals and effects behind"
    );
    Ok(())
}

#[test]
fn a_handler_that_holds_the_session_is_a_cycle_until_cleared() -> Result<(), String> {
    let session = session(TWO_FIELDS)?;
    let weak = session.downgrade();
    let inside = session.clone();
    session.set_handler(move |_| {
        let _ = inside.get_text("a");
    });
    drop(session);
    assert!(
        weak.upgrade().is_some(),
        "the documented cycle: the handler keeps the session alive"
    );
    // `clear_handler` breaks it.
    if let Some(s) = weak.upgrade() {
        s.clear_handler();
    }
    assert!(weak.upgrade().is_none(), "freed once the handler is gone");
    Ok(())
}

#[test]
fn a_handler_with_a_weak_session_lets_it_drop() -> Result<(), String> {
    let nodes_before = crate::core::graph::live_node_count();
    let session = session(TWO_FIELDS)?;
    let seen = Rc::new(Cell::new(0u32));
    let count = Rc::clone(&seen);
    let weak = session.downgrade();
    session.set_handler(move |e| {
        count.set(count.get() + 1);
        if let Some(s) = weak.upgrade() {
            if e.kind == EventKind::Click {
                let _ = s.set_text("a", "clicked");
            }
        }
    });
    session.activate("go").map_err(|e| e.to_string())?;
    assert_eq!(seen.get(), 1);
    assert_eq!(session.get_text("a"), Ok("clicked".to_owned()));
    let alive = session.downgrade();
    drop(session);
    assert!(alive.upgrade().is_none(), "no cycle: the session is freed");
    assert_eq!(
        crate::core::graph::live_node_count(),
        nodes_before,
        "its signals and effects went with it"
    );
    Ok(())
}

#[test]
fn the_same_title_is_kept_once() {
    let a = intern_title("interned title");
    let b = intern_title("interned title");
    assert!(std::ptr::eq(a, b));
    assert!(!std::ptr::eq(a, intern_title("another interned title")));
}
