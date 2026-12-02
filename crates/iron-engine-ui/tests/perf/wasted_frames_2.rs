//! Frames: waste left over. Each test runs
//! the windowless host (`WinitApp` with diagnostics) through the same path as
//! real events, or the widget directly, and checks that whatever does not change the screen
//! costs no `tick`, frame or layout.
use crate::support::widgets::center;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::{
    core::diagnostics::{UiDiagnostics, WorkCounters},
    layout::LayoutRect,
    prelude::*,
};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;
const FRAME: Duration = Duration::from_millis(16);

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static) -> Self {
        let diagnostics = UiDiagnostics::new(4096);
        let app = WinitApp::new("Frames", WIDTH, HEIGHT)
            .with_root(root)
            .with_diagnostics(diagnostics.clone());
        let mut host = Self {
            app,
            diagnostics,
            now: Instant::now(),
        };
        host.settle();
        host
    }
    fn work(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    fn step(&mut self) -> bool {
        self.now += FRAME;
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(WIDTH, HEIGHT), "layout rejected");
    }
    /// Draws and ticks until nothing animates; returns the frames drawn.
    fn settle(&mut self) -> usize {
        let mut frames = 0;
        loop {
            frames += 1;
            self.frame();
            if !self.step() {
                return frames;
            }
            assert!(frames < 2000, "never settled");
        }
    }
}

// ------------------------------------------------------------- achado 1

/// Every gesture on a menu button (open, close on the trigger, light dismiss
/// outside, choosing an item) handles both halves of the click: a release
/// nobody handles shows up as a dead click in the telemetry.
#[test]
fn menu_button_handles_press_and_release_of_every_gesture() -> Result<(), String> {
    let button = Md3MenuButton::new(
        "Density",
        vec![
            Md3MenuItem::new("compact", "Compact"),
            Md3MenuItem::new("standard", "Default"),
        ],
    )
    .with_variant(ButtonVariant::Outlined);
    let id = button.id();
    let mut root = FlexContainer::col();
    root.add_child(button);
    let mut host = Host::new(root);
    let rect = host.app.widget_rect(id).ok_or("button not laid out")?;
    let click = |host: &mut Host, at: LogicalPoint, what: &str| {
        host.app.pointer_moved(at);
        host.settle();
        let down = host.app.pointer_button(true, 0);
        let up = host.app.pointer_button(false, 0);
        assert_ne!(down, EventResponse::Ignored, "{what}: press ignored");
        assert_ne!(up, EventResponse::Ignored, "{what}: release ignored");
        host.settle();
    };
    let trigger = center(rect);
    click(&mut host, trigger, "open");
    click(&mut host, trigger, "close on the trigger");
    click(&mut host, trigger, "open again");
    click(
        &mut host,
        LogicalPoint::new(700.0, 500.0),
        "dismiss outside",
    );
    click(&mut host, trigger, "open for an item");
    click(
        &mut host,
        LogicalPoint::new(rect.x + 20.0, rect.y + rect.height + 30.0),
        "choose an item",
    );
    // Closed and settled: nothing ticks, and moving away asks for no frame.
    assert!(!host.step(), "something still ticks");
    host.app.pointer_moved(LogicalPoint::new(700.0, 520.0));
    host.settle();
    let before = host.work();
    assert!(!host.app.pointer_moved(LogicalPoint::new(702.0, 520.0)));
    assert!(!host.step());
    assert_eq!(host.work().layout_solves, before.layout_solves);
    Ok(())
}

// ------------------------------------------------------------- achado 2

/// What the switch paints at `rect`.
fn switch_paint(switch: &Md3Switch, rect: LayoutRect) -> Vec<GpuPrimitiveInstance> {
    let mut out = Vec::new();
    switch.render(rect, rect, &ThemeManager::default(), &mut out);
    out
}

/// After a toggle the switch stops ticking at most 2 ticks after the last
/// tick that changed its picture (the clamp on the thumb used to hide the
/// overshoot of the spring for 7–10 identical frames).
#[test]
fn switch_settles_within_two_ticks_of_its_last_visible_change() {
    let rect = LayoutRect::new(0.0, 0.0, 52.0, 32.0);
    for from in [false, true] {
        let mut switch = Md3Switch::new(from);
        assert!(!switch.tick(1.0 / 60.0));
        switch.toggle();
        let mut last = switch_paint(&switch, rect);
        let (mut ticks, mut last_change) = (0, 0);
        while switch.tick(1.0 / 60.0) {
            ticks += 1;
            let now = switch_paint(&switch, rect);
            if now != last {
                last_change = ticks;
            }
            last = now;
            assert!(ticks < 600, "the switch never settled");
        }
        assert!(last_change > 3, "the thumb animated ({last_change} ticks)");
        assert!(
            ticks - last_change <= 2,
            "{} identical ticks after the visual end (from {from})",
            ticks - last_change
        );
    }
}

// ------------------------------------------------------------- achado 3

/// Opening a modal animates opacity and transform only: layout is solved on
/// the first frame of the animation and reused on every other one.
#[test]
fn modal_open_animation_solves_layout_only_on_its_first_frame() {
    let controller = ModalController::new();
    let modal = Md3Modal::new(
        FlexContainer::col().with_child(Md3Button::new("Background", ButtonVariant::Filled)),
        FlexContainer::col()
            .with_child(Md3Text::new("Discard draft?"))
            .with_child(Md3Button::new("Cancel", ButtonVariant::Text)),
        controller.clone(),
    )
    .with_size(300.0, 200.0);
    let mut host = Host::new(modal);
    controller.open();
    let start = host.work();
    host.frame();
    let first = host.work();
    assert!(host.step(), "the open animation runs");
    let mut frames = 1;
    loop {
        host.frame();
        frames += 1;
        if !host.step() {
            break;
        }
        assert!(frames < 400, "never settled");
    }
    let end = host.work();
    assert!(frames > 3, "animated over {frames} frames");
    assert!(
        first.layout_solves > start.layout_solves,
        "the first frame lays the dialog out"
    );
    assert_eq!(
        end.layout_solves - first.layout_solves,
        0,
        "layout solved again during {frames} animation frames"
    );
}
