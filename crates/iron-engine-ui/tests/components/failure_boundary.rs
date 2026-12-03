//! `Md3FailureBoundary`: transparent while healthy; a panicking child is
//! contained, its guardian leases run, a failure close notice is announced, a
//! card replaces it, Reload brings a new child back, and the failed state is idle.

#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use iron_engine_runtime::guardian::{hold, Lease, OwnerId};
use iron_engine_ui::core::close::{
    deliver_close_notices, on_close_notice, remove_close_observer, CloseReason,
};
use iron_engine_ui::core::dirty::Dirty;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3Button;
use md3_design::color::{Argb, ContrastLevel};

const W: f32 = 400.0;
const H: f32 = 300.0;

#[derive(Default)]
struct Probe {
    panic_layout: Cell<bool>,
    panic_event: Cell<bool>,
    events: Cell<u32>,
    cleanups: Cell<u32>,
}

struct TestChild {
    inner: FlexContainer,
    probe: Rc<Probe>,
    _lease: Lease,
}

impl std::fmt::Debug for TestChild {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestChild").finish_non_exhaustive()
    }
}

impl TestChild {
    fn new(probe: &Rc<Probe>) -> Self {
        let mut inner = FlexContainer::col();
        inner.style.width = CssValue::Dp(120.0);
        inner.style.height = CssValue::Dp(40.0);
        let seen = probe.clone();
        let lease = hold(OwnerId(inner.id().0), "test child", move || {
            seen.cleanups.set(seen.cleanups.get() + 1);
        });
        Self {
            inner,
            probe: probe.clone(),
            _lease: lease,
        }
    }
}

#[allow(clippy::panic)]
impl Widget for TestChild {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        if self.probe.panic_layout.get() {
            panic!("layout exploded");
        }
        self.inner.layout(engine, ctx)
    }
    fn render(
        &self,
        _rect: LayoutRect,
        _clip: LayoutRect,
        _theme: &ThemeManager,
        _out: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn handle_event(&mut self, _event: &DomEvent, _rect: LayoutRect) -> EventResponse {
        if self.probe.panic_event.get() {
            panic!("event exploded");
        }
        self.probe.events.set(self.probe.events.get() + 1);
        EventResponse::Handled
    }
}

fn lay_out(w: &mut dyn Widget) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(W, H);
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, W, H)
        .map_err(|e| e.to_string())?;
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or_else(|| "missing layout".to_string())
}

fn texts(w: &dyn Widget, out: &mut Vec<String>) {
    let rect = LayoutRect::new(0.0, 0.0, W, H);
    let theme = ThemeManager::new(Argb::from_rgb(103, 80, 164), false, ContrastLevel::Standard);
    let mut commands = Vec::new();
    w.render_text(rect, rect, &theme, &mut commands);
    out.extend(commands.into_iter().map(|c| c.text.as_str().to_string()));
    w.visit_children(&mut |child| texts(child, out));
}

fn click(w: &mut dyn Widget, target: WidgetId) -> EventResponse {
    w.dispatch_event_to_target(
        target,
        &DomEvent::click(5.0, 5.0),
        LayoutRect::new(0.0, 0.0, 200.0, 48.0),
    )
}

fn find_button(w: &mut dyn Widget) -> Option<WidgetId> {
    if w.is::<Md3Button>() {
        return Some(w.id());
    }
    let mut found = None;
    w.visit_children_mut(&mut |child| {
        if found.is_none() {
            found = find_button(child);
        }
    });
    found
}

#[test]
fn healthy_boundary_is_transparent() -> Result<(), String> {
    let probe = Rc::new(Probe::default());
    let child = TestChild::new(&probe);
    let child_id = child.id();
    let mut alone = TestChild::new(&Rc::new(Probe::default()));
    let alone_rect = lay_out(&mut alone)?;

    let mut boundary = Md3FailureBoundary::new(child).with_label("Inspector");
    let rect = lay_out(&mut boundary)?;
    assert_eq!(rect.height, alone_rect.height);
    assert_ne!(boundary.id(), child_id, "own id, distinct from the child");
    assert_eq!(boundary.children().len(), 1);
    assert_eq!(boundary.children()[0].id(), child_id);
    assert!(boundary.child().is_some());
    assert!(boundary.failed().is_none());

    assert_eq!(click(&mut boundary, child_id), EventResponse::Handled);
    assert_eq!(probe.events.get(), 1, "the event reached the child");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "catch_unwind: a panic aborts on wasm32"
)]
fn a_panicking_layout_is_contained_and_reloaded() -> Result<(), String> {
    let probe = Rc::new(Probe::default());
    let child = TestChild::new(&probe);
    let child_id = child.id();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let sink = heard.clone();
    let observer = on_close_notice(move |n| sink.borrow_mut().push((n.source, n.reason)));

    let next = probe.clone();
    let mut boundary = Md3FailureBoundary::new(child)
        .with_label("Inspector")
        .with_reload(move || Box::new(TestChild::new(&next)) as Box<dyn Widget>);
    lay_out(&mut boundary)?;

    probe.panic_layout.set(true);
    lay_out(&mut boundary)?;
    boundary.tick(0.016);
    let failure = boundary.failed().ok_or("no failure recorded")?;
    assert!(failure.message.contains("layout exploded"));
    assert_eq!(failure.label, "Inspector");
    assert_eq!(
        probe.cleanups.get(),
        1,
        "the guardian ran the child's lease"
    );
    assert!(boundary.child().is_none());

    deliver_close_notices(&mut boundary);
    remove_close_observer(observer);
    assert_eq!(
        *heard.borrow(),
        vec![(boundary.id(), CloseReason::Failure)],
        "a failure notice from the boundary that held the child"
    );

    // The card.
    lay_out(&mut boundary)?;
    let ctx = CssContext::new(W, H);
    let mut found = Vec::new();
    texts(&boundary, &mut found);
    assert!(
        found.iter().any(|t| t == ctx.strings().failure_title),
        "{found:?}"
    );
    assert!(found.iter().any(|t| t == "Inspector"), "{found:?}");
    assert!(found.iter().any(|t| t == ctx.strings().reload), "{found:?}");

    // Reload.
    probe.panic_layout.set(false);
    let button = find_button(&mut boundary).ok_or("no Reload button")?;
    assert_eq!(click(&mut boundary, button), EventResponse::Consumed);
    boundary.tick(0.016);
    lay_out(&mut boundary)?;
    assert!(boundary.failed().is_none());
    let new_id = boundary.child().ok_or("no reloaded child")?.id();
    assert_ne!(new_id, child_id);
    assert_eq!(click(&mut boundary, new_id), EventResponse::Handled);
    assert_eq!(probe.events.get(), 1);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "catch_unwind: a panic aborts on wasm32"
)]
fn a_panicking_event_is_contained_without_reload() -> Result<(), String> {
    let probe = Rc::new(Probe::default());
    let child = TestChild::new(&probe);
    let child_id = child.id();
    let mut boundary = Md3FailureBoundary::new(child);
    lay_out(&mut boundary)?;
    probe.panic_event.set(true);
    assert_eq!(click(&mut boundary, child_id), EventResponse::Ignored);
    boundary.tick(0.016);
    assert!(boundary.failed().is_some());
    assert_eq!(probe.cleanups.get(), 1);
    lay_out(&mut boundary)?;
    assert!(
        find_button(&mut boundary).is_none(),
        "no factory, no button"
    );
    let mut found = Vec::new();
    texts(&boundary, &mut found);
    assert!(found.iter().any(|t| t == "event exploded"), "{found:?}");
    Ok(())
}

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn frame(&mut self) {
        assert!(
            self.app.build_main_scene(W as u32, H as u32),
            "layout rejected"
        );
    }
    fn step(&mut self) -> bool {
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "catch_unwind: a panic aborts on wasm32"
)]
fn the_failed_card_is_idle() {
    let probe = Rc::new(Probe::default());
    let boundary = Md3FailureBoundary::new(TestChild::new(&probe)).with_label("Panel");
    let mut host = Host {
        app: WinitApp::new("failure boundary", W as u32, H as u32).with_root(boundary),
        now: Instant::now(),
    };
    host.frame();
    for _ in 0..5 {
        host.step();
    }
    probe.panic_layout.set(true);
    if let Some(root) = host.app.root_widget() {
        root.mark_dirty(Dirty::LAYOUT);
    }
    for _ in 0..10 {
        host.frame();
        host.step();
    }
    let failed = host
        .app
        .root_widget()
        .and_then(|r| r.downcast_ref::<Md3FailureBoundary>())
        .map(|b| b.failed().is_some());
    assert_eq!(failed, Some(true));
    assert_eq!(probe.cleanups.get(), 1);
    for _ in 0..30 {
        assert!(!host.step(), "the failed card keeps animating");
    }
}

/// The failed card follows a label bound to a signal.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "catch_unwind: a panic aborts on wasm32"
)]
fn the_failed_card_follows_the_label_signal() -> Result<(), String> {
    let probe = Rc::new(Probe::default());
    let label = Signal::new("Inspector".to_string());
    let mut boundary = Md3FailureBoundary::new(TestChild::new(&probe)).with_label(label);
    lay_out(&mut boundary)?;
    probe.panic_layout.set(true);
    lay_out(&mut boundary)?;
    boundary.tick(0.016);
    lay_out(&mut boundary)?;
    let mut found = Vec::new();
    texts(&boundary, &mut found);
    assert!(found.iter().any(|t| t == "Inspector"), "{found:?}");

    label.set("Properties panel".to_string());
    boundary.tick(0.016);
    lay_out(&mut boundary)?;
    let mut found = Vec::new();
    texts(&boundary, &mut found);
    assert!(found.iter().any(|t| t == "Properties panel"), "{found:?}");
    Ok(())
}
