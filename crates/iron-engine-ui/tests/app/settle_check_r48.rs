//! The settled-frame check. A window at rest draws one frame for an
//! event and stops, so a frame that is only right after a second one stays
//! wrong on the screen. With the check on, the host draws each such
//! frame again from scratch and records a `frame_not_settled` fault when the
//! two differ.
use iron_engine_ui::core::widget::TextDrawCommand;
use iron_engine_ui::layout::engine::LayoutRect;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

/// A text that takes a new position one frame late: it draws where it was
/// told the frame before, as a widget does that places its content by what
/// its last paint left behind.
#[derive(Debug)]
struct OneFrameLate {
    inner: Md3Text,
    wanted: Rc<Cell<f32>>,
    applied: Cell<f32>,
}

impl Widget for OneFrameLate {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn layout(
        &mut self,
        e: &mut iron_engine_ui::layout::LayoutEngine,
        c: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        self.inner.layout(e, c)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let at = LayoutRect::new(rect.x, rect.y + self.applied.get(), rect.width, rect.height);
        self.inner.render_text(at, clip, theme, out);
        self.applied.set(self.wanted.get());
    }
}

fn faults_about(text: &str) -> Vec<String> {
    iron_engine_runtime::observe::faults()
        .into_iter()
        .filter(|f| f.kind == "frame_not_settled" && f.message.contains(text))
        .map(|f| f.message)
        .collect()
}

struct Page {
    app: WinitApp,
    start: Instant,
    frames: u64,
}

impl Page {
    fn new(root: impl Widget + 'static) -> Self {
        let mut app = WinitApp::new("R48-01", 400, 300).with_root(root);
        app.set_settle_check(true);
        Self {
            app,
            start: Instant::now(),
            frames: 0,
        }
    }
    fn frames(&mut self, count: u64) {
        for _ in 0..count {
            self.frames += 1;
            self.app.drain_pending_tasks();
            self.app
                .step_frame_with_now(self.start + Duration::from_millis(16 * self.frames));
            assert!(self.app.build_main_scene(400, 300));
        }
    }
}

/// The conditions of that failure: motion reduced (one frame per wheel notch, no
/// animation to bring a second one) and a widget that is right only on the
/// frame after.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_frame_that_a_second_frame_repairs_is_reported() {
    let wanted = Rc::new(Cell::new(0.0));
    let mut lines = FlexContainer::col();
    for i in 0..40 {
        lines.add_child(Md3Text::new(format!("line {i}")));
    }
    let mut scroll = iron_engine_ui::widgets::Md3ScrollView::new(lines);
    scroll.style.height = CssValue::Dp(200.0);
    let mut col = FlexContainer::col();
    col.add_child(OneFrameLate {
        inner: Md3Text::new("atrasado-r48"),
        wanted: wanted.clone(),
        applied: Cell::new(0.0),
    });
    col.add_child(scroll);
    let mut page = Page::new(col);
    page.app.theme_manager_mut().set_reduced_motion(true);
    page.frames(6);
    assert_eq!(faults_about("atrasado-r48"), Vec::<String>::new());
    wanted.set(30.0);
    assert!(page
        .app
        .inject_wheel(LogicalPoint::new(40.0, 150.0), 0.0, -120.0));
    // The frame of the wheel, then the redraw the check asks for.
    page.frames(2);
    let faults = faults_about("atrasado-r48");
    assert_eq!(faults.len(), 1, "{faults:?}");
    // Without the check the same sequence records nothing: the second frame
    // repairs the picture and nobody compares.
    page.app.set_settle_check(false);
    wanted.set(60.0);
    assert!(page
        .app
        .inject_wheel(LogicalPoint::new(40.0, 100.0), 0.0, -120.0));
    page.frames(2);
    assert_eq!(faults_about("atrasado-r48").len(), 1, "no new fault");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_page_that_settles_in_one_frame_raises_nothing() {
    let label = Signal::new("ok-r48 one".to_string());
    let mut col = FlexContainer::col();
    col.add_child(Md3Text::new(Prop::derived(move || label.get())));
    for i in 0..40 {
        col.add_child(Md3Text::new(format!("ok-r48 line {i}")));
    }
    let mut page = Page::new(iron_engine_ui::widgets::Md3ScrollView::new(col));
    page.frames(6);
    label.set("ok-r48 two".to_string());
    page.frames(3);
    assert!(page
        .app
        .inject_wheel(LogicalPoint::new(40.0, 100.0), 0.0, -120.0));
    page.frames(60);
    assert_eq!(faults_about("certo-r48"), Vec::<String>::new());
}

/// Off (the default) the host draws no extra frame and compares nothing.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn off_by_default() {
    let app = WinitApp::new("R48-01", 400, 300).with_root(Md3Text::new("x"));
    assert!(!app.settle_check());
}

/// A widget that notes, in order, when it is visited and when it paints.
#[derive(Debug)]
struct Order {
    inner: Md3Text,
    log: Rc<std::cell::RefCell<Vec<&'static str>>>,
}

impl Widget for Order {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn layout(
        &mut self,
        e: &mut iron_engine_ui::layout::LayoutEngine,
        c: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        self.inner.layout(e, c)
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.log.borrow_mut().push("paint");
    }
    fn tick(&mut self, _: f32) -> bool {
        self.log.borrow_mut().push("tick");
        false
    }
}

/// The order of a real redraw after an event: the tree is visited, then
/// painted. The window used to paint first (the visit came when the loop went
/// idle), the reverse of every headless test.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_redraw_after_an_event_visits_the_tree_before_painting() {
    let log = Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut page = Page::new(Order {
        inner: Md3Text::new("ordem"),
        log: log.clone(),
    });
    page.app.set_settle_check(false);
    page.frames(4);
    log.borrow_mut().clear();
    // An event at rest: it asks for one visit and a redraw.
    page.app
        .inject_wheel(LogicalPoint::new(10.0, 10.0), 0.0, -40.0);
    page.app
        .tick_before_paint(page.start + Duration::from_millis(16 * 100));
    assert!(page.app.build_main_scene(400, 300));
    let seen = log.borrow().clone();
    assert_eq!(seen.first(), Some(&"tick"), "{seen:?}");
    assert!(seen.contains(&"paint"), "{seen:?}");
}
