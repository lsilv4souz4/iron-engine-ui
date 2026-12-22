//! The side mouse buttons (3 Back, 4 Forward) go to the whole tree
//! as the browser Back and Forward keys (`KeyCode::BrowserBack`/
//! `BrowserForward`) through `handle_global_shortcut`, as the keyboard's
//! global shortcuts do, in the main and the secondary windows. What takes
//! them (a router's view) consumes the press; when nothing does, the press
//! reaches the widget under the pointer as before. With a modal open (a
//! focus scope) they stay with the widgets.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::window_input::WindowInput;
use super::*;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::widget::FlexContainer;
use iron_engine_core::css::flexbox::FlexDivStyle;
use iron_engine_core::css::values::{CssContext, CssValue};
use iron_engine_core::layout::engine::LayoutBoxes;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A leaf that records the buttons pressed on it.
#[derive(Debug)]
struct Probe {
    id: WidgetId,
    presses: Rc<RefCell<Vec<u32>>>,
}

impl Widget for Probe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        let style = FlexDivStyle::col()
            .with_width(CssValue::Dp(200.0))
            .with_height(CssValue::Dp(100.0));
        engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node())
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn handle_event(&mut self, event: &DomEvent, _: LayoutRect) -> EventResponse {
        if let DomEventKind::PointerDown { button, .. } = event.kind {
            self.presses.borrow_mut().push(button);
            return EventResponse::Consumed;
        }
        EventResponse::Ignored
    }
}

/// A root that hears the global shortcuts; takes them while `takes`.
#[derive(Debug)]
struct Shortcuts {
    inner: FlexContainer,
    heard: Rc<RefCell<Vec<u32>>>,
    takes: Rc<Cell<bool>>,
}

impl Widget for Shortcuts {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_core::layout::NodeId {
        self.inner.laid_out(engine, ctx)
    }
    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.inner.render(r, clip, t, out);
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
        EventResponse::Ignored
    }
    fn handle_global_shortcut(&mut self, event: &DomEvent, _: &LayoutBoxes) -> EventResponse {
        if let DomEventKind::KeyDown { key_code, .. } = event.kind {
            self.heard.borrow_mut().push(key_code);
            if self.takes.get() {
                return EventResponse::Handled;
            }
        }
        EventResponse::Ignored
    }
}

struct Setup {
    app: WinitApp,
    presses: Rc<RefCell<Vec<u32>>>,
    heard: Rc<RefCell<Vec<u32>>>,
    takes: Rc<Cell<bool>>,
    probe: WidgetId,
}

fn setup() -> Setup {
    let presses = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::new(RefCell::new(Vec::new()));
    let takes = Rc::new(Cell::new(true));
    let probe = Probe {
        id: WidgetId::next(),
        presses: presses.clone(),
    };
    let probe_id = probe.id;
    let mut app = WinitApp::new("Buttons", 400, 300).with_root(Shortcuts {
        inner: FlexContainer::col().with_child(probe),
        heard: heard.clone(),
        takes: takes.clone(),
    });
    app.scale_factor = 1.0;
    assert!(app.build_main_scene(400, 300));
    let rect = *app.box_map.get(&probe_id).unwrap();
    app.pointer_moved(LogicalPoint::new(
        rect.x + rect.width / 2.0,
        rect.y + rect.height / 2.0,
    ));
    Setup {
        app,
        presses,
        heard,
        takes,
        probe: probe_id,
    }
}

const BACK: u32 = KeyCode::BrowserBack.vk();
const FORWARD: u32 = KeyCode::BrowserForward.vk();

#[test]
fn side_buttons_reach_the_tree_as_browser_keys_in_the_main_window() {
    let mut s = setup();
    let (response, _) = s.app.main_pointer_button(true, 3);
    assert_eq!(response, EventResponse::Handled);
    s.app.main_pointer_button(false, 3);
    let (response, _) = s.app.main_pointer_button(true, 4);
    assert_eq!(response, EventResponse::Handled);
    s.app.main_pointer_button(false, 4);
    assert_eq!(*s.heard.borrow(), [BACK, FORWARD]);
    assert!(s.presses.borrow().is_empty(), "taken: no press below");

    // Nothing takes them: the press goes to the widget under the pointer.
    s.takes.set(false);
    s.app.main_pointer_button(true, 3);
    s.app.main_pointer_button(false, 3);
    assert_eq!(*s.heard.borrow(), [BACK, FORWARD, BACK]);
    assert_eq!(*s.presses.borrow(), [3]);

    // Other buttons never become keys.
    s.takes.set(true);
    s.app.main_pointer_button(true, 0);
    s.app.main_pointer_button(false, 0);
    s.app.main_pointer_button(true, 2);
    s.app.main_pointer_button(false, 2);
    assert_eq!(s.heard.borrow().len(), 3);
    assert_eq!(*s.presses.borrow(), [3, 0, 2]);
    let _ = s.probe;
}

#[test]
fn side_buttons_reach_the_tree_in_a_secondary_window() {
    let mut s = setup();
    let app = &mut s.app;
    let mut input = WindowInput {
        root: app.root_widget.as_mut().unwrap(),
        interaction: &mut app.interaction_manager,
        hit_boxes: &app.hit_boxes,
        box_map: &app.box_map,
        cursor: &mut app.last_cursor_logical,
        diagnostics: None,
    };
    assert_eq!(input.pointer_button(true, 4), EventResponse::Handled);
    input.pointer_button(false, 4);
    assert_eq!(*s.heard.borrow(), [FORWARD]);
    assert!(s.presses.borrow().is_empty());
}
