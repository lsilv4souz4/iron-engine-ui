//! `Md3PullToRefresh`: the threshold, letting go before it, a cancelled
//! gesture, the end of the refresh and the way without a finger.
use iron_engine_ui::layout::engine::LayoutBoxes;
use std::cell::Cell;
use std::rc::Rc;

use iron_engine_ui::core::widget::{tick_child, RenderOutput};
use iron_engine_ui::js::events::{set_scroll_gesture_active, DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;

const FRAME: f32 = 1.0 / 60.0;

struct Screen {
    root: Box<dyn Widget>,
    engine: LayoutEngine,
    boxes: LayoutBoxes,
    theme: ThemeManager,
    view: WidgetId,
    scroll: ScrollState,
    refreshing: Signal<bool>,
    asked: Rc<Cell<u32>>,
}

impl Screen {
    fn new(content: f32, theme: ThemeManager) -> Self {
        let scroll = ScrollState::new();
        let refreshing = Signal::new(false);
        let mut block = FlexContainer::col();
        block.style.height = CssValue::Dp(content);
        block.style.min_height = CssValue::Dp(content);
        let view = Md3ScrollView::new(block).with_state(scroll.clone());
        let id = view.id();
        let asked = Rc::new(Cell::new(0));
        let count = asked.clone();
        let pull = Md3PullToRefresh::new(view, scroll.clone(), refreshing)
            .on_refresh(move || count.set(count.get() + 1));
        let mut screen = Self {
            root: Box::new(pull),
            engine: LayoutEngine::new(),
            boxes: LayoutBoxes::default(),
            theme,
            view: id,
            scroll,
            refreshing,
            asked,
        };
        screen.draw();
        screen
    }

    fn draw(&mut self) {
        let (mut p, mut t, mut op, mut ot) = (vec![], vec![], vec![], vec![]);
        let mut hits = vec![];
        self.boxes.clear();
        render_widget_tree(
            &mut self.root,
            &mut self.engine,
            &CssContext::new(300.0, 400.0),
            &self.theme,
            300.0,
            400.0,
            &mut RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut self.boxes),
        );
    }

    fn send(&mut self, kind: DomEventKind) {
        let mut event = DomEvent::new(kind);
        (event.client_x, event.client_y) = (100.0, 100.0);
        let rect = self.boxes.get(&self.view).copied().unwrap_or_default();
        self.root.dispatch_event_to_target(self.view, &event, rect);
    }

    fn drag(&mut self, distance: f32) {
        set_scroll_gesture_active(true);
        self.send(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: distance,
        });
        tick_child(self.root.as_mut(), FRAME);
        self.draw();
    }

    fn let_go(&mut self) {
        set_scroll_gesture_active(false);
        self.send(DomEventKind::ScrollEnd {
            velocity_x: 0.0,
            velocity_y: 0.0,
        });
    }

    /// Runs until nothing moves, or two seconds.
    fn settle(&mut self) {
        for _ in 0..120 {
            if !tick_child(self.root.as_mut(), FRAME) {
                break;
            }
            self.draw();
        }
    }

    fn indicator(&self) -> bool {
        self.root
            .as_any()
            .downcast_ref::<Md3PullToRefresh>()
            .is_some_and(Md3PullToRefresh::is_indicator_visible)
    }
}

#[test]
fn a_pull_past_the_threshold_refreshes_until_the_app_is_done() {
    let mut screen = Screen::new(2000.0, ThemeManager::default());
    assert!(!screen.indicator(), "nothing at rest");
    screen.drag(220.0);
    assert!(screen.scroll.pull() > 72.0, "{}", screen.scroll.pull());
    assert!(screen.indicator());
    assert_eq!(screen.asked.get(), 0, "not before the finger lets go");
    screen.let_go();
    for _ in 0..90 {
        tick_child(screen.root.as_mut(), FRAME);
        screen.draw();
    }
    assert_eq!(screen.asked.get(), 1);
    assert!(screen.refreshing.get());
    assert!((screen.scroll.pull() - 64.0).abs() < 0.1, "room to show it");
    screen.refreshing.set(false);
    screen.settle();
    assert_eq!(screen.scroll.pull(), 0.0);
    assert!(!screen.indicator());
    assert!(!tick_child(screen.root.as_mut(), FRAME), "and it rests");
    assert_eq!(screen.asked.get(), 1);
}

#[test]
fn letting_go_early_and_a_cancelled_gesture_do_nothing() {
    let mut screen = Screen::new(2000.0, ThemeManager::default());
    screen.drag(60.0);
    assert!(screen.indicator());
    screen.let_go();
    screen.settle();
    assert_eq!((screen.asked.get(), screen.scroll.pull()), (0, 0.0));
    assert!(!screen.indicator());
    // The system takes the gesture over: it ends with no release.
    screen.drag(300.0);
    set_scroll_gesture_active(false);
    screen.settle();
    assert_eq!((screen.asked.get(), screen.scroll.pull()), (0, 0.0));
    // A wheel is not a pull, however far it turns.
    for _ in 0..20 {
        screen.send(DomEventKind::Wheel {
            delta_x: 0.0,
            delta_y: 100.0,
        });
    }
    screen.settle();
    assert_eq!(screen.asked.get(), 0);
}

#[test]
fn it_works_with_short_content_and_under_reduced_motion() {
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    for theme in [ThemeManager::default(), theme] {
        let mut screen = Screen::new(100.0, theme);
        screen.drag(260.0);
        screen.let_go();
        screen.settle();
        assert_eq!(screen.asked.get(), 1);
        assert_eq!(screen.scroll.pull(), 64.0);
        screen.refreshing.set(false);
        screen.settle();
        assert_eq!(screen.scroll.pull(), 0.0);
    }
}

#[test]
fn the_app_and_the_keyboard_start_it_too() {
    let mut screen = Screen::new(2000.0, ThemeManager::default());
    screen.refreshing.set(true);
    for _ in 0..60 {
        tick_child(screen.root.as_mut(), FRAME);
    }
    assert!(screen.indicator());
    assert_eq!(screen.asked.get(), 0, "the app started this one");
    screen.refreshing.set(false);
    screen.settle();
    let f5 = DomEventKind::KeyDown {
        key_code: 116,
        ctrl: false,
        shift: false,
        alt: false,
    };
    screen.send(f5.clone());
    assert!(screen.refreshing.get());
    screen.send(f5);
    assert_eq!(screen.asked.get(), 1, "one at a time");
}
