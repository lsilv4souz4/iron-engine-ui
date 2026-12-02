//! Leftovers in `Md3Modal` and `Md3CommandPalette`, each pinned
//! by a count that failed before its fix.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_ui::core::graph::Signal;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::ModalController;

/// Counts the layouts of the widget it wraps (it is that widget's node).
#[derive(Debug)]
struct LayoutProbe {
    inner: Box<dyn Widget>,
    layouts: Rc<Cell<u32>>,
}

impl Widget for LayoutProbe {
    iron_engine_ui::delegate_widget! {
        inner;
        fn layout(
            &mut self,
            engine: &mut iron_engine_ui::layout::engine::LayoutEngine,
            ctx: &iron_engine_ui::css::values::CssContext,
        ) -> iron_engine_ui::layout::NodeId {
            self.layouts.set(self.layouts.get() + 1);
            self.inner.layout(engine, ctx)
        }
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }
    }
}

/// One frame of `app` at `now` (+16 ms).
fn step(app: &mut WinitApp, now: &mut Instant) {
    *now += Duration::from_millis(16);
    app.drain_pending_tasks();
    app.step_frame_with_now(*now);
    assert!(app.build_main_scene(800, 600));
}

// ---- The modal lays its content out once per pass ----

/// An open modal whose content is a column of lines, the first bound to
/// `text`; the content's layouts are counted.
fn counted_modal(text: Signal<String>, lines: usize) -> (Md3Modal, ModalController, Rc<Cell<u32>>) {
    let layouts = Rc::new(Cell::new(0));
    let mut content = FlexContainer::col();
    content.add_child(Md3Text::new(text));
    for i in 0..lines {
        content.add_child(Md3Text::new(format!("R53 line {i}")));
    }
    let probe = LayoutProbe {
        inner: Box::new(content),
        layouts: layouts.clone(),
    };
    let controller = ModalController::new();
    let modal = Md3Modal::new(Md3Text::new("R53 page"), probe, controller.clone());
    (modal, controller, layouts)
}

/// A change in the open dialog that keeps its height lays the content out
/// once in that frame (it was laid out at the largest height, then again
/// at the fitted one); reopening it does too; a change of height still
/// fits the dialog; the page rests after each.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn an_open_modal_lays_its_content_out_once_per_pass() {
    for lines in [3, 40] {
        let text = Signal::new("R53 short".to_owned());
        let (modal, controller, layouts) = counted_modal(text, lines);
        let mut app = WinitApp::new("R53-20", 800, 600).with_root(modal);
        app.theme_manager_mut().set_reduced_motion(true);
        let mut now = Instant::now();
        for _ in 0..5 {
            step(&mut app, &mut now);
        }
        controller.open();
        for _ in 0..30 {
            step(&mut app, &mut now);
        }
        layouts.set(0);
        for _ in 0..10 {
            step(&mut app, &mut now);
        }
        assert_eq!(layouts.get(), 0, "{lines} lines: an open modal at rest");
        for (frame, value) in ["R53 other", "R53 short", "R53 one more"]
            .iter()
            .enumerate()
        {
            text.set((*value).to_owned());
            layouts.set(0);
            step(&mut app, &mut now);
            assert_eq!(
                layouts.get(),
                1,
                "{lines} lines, change {frame}: content layouts in the frame"
            );
        }
        controller.close();
        for _ in 0..30 {
            step(&mut app, &mut now);
        }
        layouts.set(0);
        controller.open();
        for _ in 0..5 {
            step(&mut app, &mut now);
        }
        // Same width, same content: the kept layout may even be recalled.
        assert!(
            layouts.get() <= 1,
            "{lines} lines: reopened: {}",
            layouts.get()
        );
        for _ in 0..30 {
            step(&mut app, &mut now);
        }
        assert!(
            app.root_widget().is_some_and(|r| r.tick_idle()),
            "{lines} lines: rests"
        );
    }
}

/// The fitted height still follows the content: growing and shrinking it
/// gives the dialog the height a modal built with that content has.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_fitted_height_follows_the_content_as_a_fresh_modal() {
    let long = "R53 a text much longer, which wraps into several lines inside the \
                dialog and changes the content height, R53 a text much longer, \
                which wraps into several lines";
    let height_of = |app: &mut WinitApp| {
        app.root_widget()
            .and_then(|r| r.as_any().downcast_ref::<Md3Modal>())
            .map(|m| m.dialog_height())
            .unwrap()
    };
    let fresh = |value: &str, lines: usize| {
        let (modal, controller, _) = counted_modal(Signal::new(value.to_owned()), lines);
        let mut app = WinitApp::new("R53-20", 800, 600).with_root(modal);
        app.theme_manager_mut().set_reduced_motion(true);
        let mut now = Instant::now();
        controller.open();
        for _ in 0..10 {
            step(&mut app, &mut now);
        }
        height_of(&mut app)
    };
    for lines in [2, 6, 40] {
        let text = Signal::new("R53 short".to_owned());
        let (modal, controller, _) = counted_modal(text, lines);
        let mut app = WinitApp::new("R53-20", 800, 600).with_root(modal);
        app.theme_manager_mut().set_reduced_motion(true);
        let mut now = Instant::now();
        controller.open();
        for _ in 0..10 {
            step(&mut app, &mut now);
        }
        for value in [long, "R53 short", long] {
            text.set(value.to_owned());
            for _ in 0..3 {
                step(&mut app, &mut now);
            }
            assert_eq!(
                height_of(&mut app),
                fresh(value, lines),
                "{lines} lines: {value}"
            );
        }
    }
}
