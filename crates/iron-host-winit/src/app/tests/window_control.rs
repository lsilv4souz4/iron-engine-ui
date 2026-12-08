use super::*;
use iron_engine_core::core::conductor::CloseDecision;
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn title_changes_at_runtime_without_a_window() {
    let mut app = WinitApp::new("Antes", 800, 600);
    assert_eq!(app.title(), "Antes");
    MainContext::set_window_title(&mut app, "Depois *");
    assert_eq!(MainContext::window_title(&app), "Depois *");
}

#[test]
fn close_handler_can_veto_and_allow() {
    let answer = Rc::new(Cell::new(CloseDecision::Cancel));
    let asked = Rc::new(Cell::new(0));
    let (a, n) = (answer.clone(), asked.clone());
    let mut app = WinitApp::new("Fechar", 800, 600).with_on_close_requested(move |_| {
        n.set(n.get() + 1);
        a.get()
    });
    assert!(app.close_vetoed(), "Cancel keeps the window open");
    answer.set(CloseDecision::Close);
    assert!(!app.close_vetoed());
    assert_eq!(asked.get(), 2, "the handler stays installed");
}

#[test]
fn no_handler_never_vetoes() {
    let mut app = WinitApp::new("Livre", 800, 600);
    assert!(!app.close_vetoed());
}

#[test]
fn fullscreen_flag_and_startup_options() {
    let mut app = WinitApp::new("Tela", 800, 600)
        .with_maximized(true)
        .with_min_size(640, 480);
    assert!(app.start_maximized);
    assert_eq!(app.min_size, Some((640, 480)));
    assert!(!MainContext::is_fullscreen(&app));
    MainContext::set_fullscreen(&mut app, true);
    assert!(MainContext::is_fullscreen(&app));
}

#[test]
#[allow(deprecated)]
fn deprecated_on_close_requested_behaves_as_with_on_close_requested() {
    let answer = Rc::new(Cell::new(CloseDecision::Cancel));
    let a = answer.clone();
    let mut app = WinitApp::new("Fechar", 800, 600).on_close_requested(move |_| a.get());
    assert!(app.close_vetoed(), "Cancel keeps the window open");
    answer.set(CloseDecision::Close);
    assert!(!app.close_vetoed());
}
