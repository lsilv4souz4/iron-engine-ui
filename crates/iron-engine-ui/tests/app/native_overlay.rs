//! Native child pages (WebView) hide while anything floats above the canvas.
//! A nested popover reports neither `has_open_popup` at the root nor a focus
//! scope, so the host reads the overlay layer itself (found on macOS with the
//! gallery settings popover).
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{ButtonVariant, Md3Button, Md3Popover, Md3Text, PopoverController};
use iron_engine_ui::window::WinitApp;
use std::cell::Cell;
use std::rc::Rc;

fn app(controller: &PopoverController, seen: &Rc<Cell<Option<bool>>>) -> WinitApp {
    let popover = Md3Popover::new(
        Md3Button::new("Settings", ButtonVariant::Text),
        Md3Text::new("painel"),
    )
    .with_controller(controller.clone());
    let root = FlexContainer::new(FlexDivStyle::col()).with_child(popover);
    let seen = seen.clone();
    WinitApp::new("native-overlay", 600, 400)
        .with_root(root)
        .with_frame_observer(Box::new(move |info| seen.set(Some(info.overlay_open))))
}

#[test]
fn nested_open_popover_counts_as_an_overlay_for_native_pages() {
    let controller = PopoverController::new();
    let seen = Rc::new(Cell::new(None));
    let mut app = app(&controller, &seen);
    assert!(app.build_main_scene(600, 400));
    assert_eq!(seen.get(), Some(false), "closed: the page stays visible");
    controller.open();
    for _ in 0..3 {
        assert!(app.build_main_scene(600, 400));
    }
    assert_eq!(seen.get(), Some(true), "open: the page must hide");
}
