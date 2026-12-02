//! B4: an item without a shortcut, chosen in the system menu bar, fires on
//! the next frame, with no user input to wake the tick scheduler (found on the
//! Mac, C1: it waited for the next key or scroll).
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::native_menu::set_native_menu_supported;
use iron_engine_ui::widgets::{Md3MenuBar, MenuModel};
use iron_engine_ui::window::WinitApp;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[test]
fn a_system_menu_item_without_shortcut_fires_on_the_next_frame() {
    set_native_menu_supported(true);
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = log.clone();
    let bar = Md3MenuBar::new(vec![MenuModel::new(
        "E&xibir",
        vec![Md3MenuItem::checkbox("grid", "&Grade", false)],
    )])
    .with_native_menu(true)
    .with_on_action(move |id| sink.borrow_mut().push(id.into()));
    let root = FlexContainer::new(FlexDivStyle::col()).with_child(bar);
    let mut app = WinitApp::new("native-menu", 600, 400).with_root(root);
    let mut now = Instant::now();
    let mut frame = |app: &mut WinitApp| {
        now += Duration::from_millis(17);
        let (_, animating) = app.step_frame_with_now(now);
        assert!(app.build_main_scene(600, 400));
        animating
    };
    // Settle: nothing animates, so the host stops visiting ticks.
    assert!((0..60).any(|_| !frame(&mut app)), "a barra repousa");
    frame(&mut app);
    assert!(log.borrow().is_empty());

    app.native_menu_activated("grid");
    frame(&mut app);
    assert_eq!(*log.borrow(), ["grid"], "o item dispara no quadro seguinte");
}
