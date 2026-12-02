//! Passing the pointer over a page must not
//! cost a frame that paints exactly what the previous one painted. The host
//! runs headless in the order of the real loop (event, tick, frame) and every
//! frame is compared with the one before it, opacity and transforms included.
use iron_engine_ui::prelude::*;
use std::time::{Duration, Instant};

const WIDTH: u32 = 1000;
const HEIGHT: u32 = 650;

/// Pages where the web telemetry of 21/10 counted hover frames without paint.
pub(super) const HOVER_PAGES: &[&str] = &[
    "docking",
    "fab_toolbar",
    "bottom_sheet",
    "materials",
    "navigation",
    "side_sheet",
    "date_range",
    "lists",
    "surfaces",
];

struct Host {
    app: WinitApp,
    now: Instant,
    last: String,
}

impl Host {
    fn new(page: &str) -> Result<Self, String> {
        let root = crate::GalleryApp::new().with_initial_page(page)?;
        let app = WinitApp::new("Quadros", WIDTH, HEIGHT).with_root(root);
        let mut host = Self {
            app,
            now: Instant::now(),
            last: String::new(),
        };
        // Mount and let the page settle.
        let mut frames = 0;
        while host.redraw().1 {
            frames += 1;
            if frames > 2000 {
                return Err(format!("{page}: never settled"));
            }
        }
        Ok(host)
    }
    fn paint(&self) -> String {
        let (a, b, c, d) = self.app.frame_commands();
        format!("{a:?}{b:?}{c:?}{d:?}{:?}", self.app.scene_commands())
    }
    /// One loop turn after a redraw request: tick, then draw. Returns whether
    /// the picture changed and whether something still animates.
    fn redraw(&mut self) -> (bool, bool) {
        self.now += Duration::from_millis(16);
        let animating = self.app.step_frame_with_now(self.now).1;
        self.app.build_main_scene(WIDTH, HEIGHT);
        let paint = self.paint();
        let changed = paint != self.last;
        self.last = paint;
        (changed, animating)
    }
}

/// Frames drawn and frames that repeated the previous paint while the pointer
/// sweeps `page` row by row.
fn sweep(page: &str) -> Result<(usize, Vec<(f32, f32)>), String> {
    let mut host = Host::new(page)?;
    let (mut frames, mut unchanged) = (0, Vec::new());
    let mut row = 0;
    let mut y = 12.0;
    while y < HEIGHT as f32 {
        let xs: Vec<f32> = (0..(WIDTH / 6)).map(|i| 3.0 + i as f32 * 6.0).collect();
        let ordered: Box<dyn Iterator<Item = &f32>> = if row % 2 == 0 {
            Box::new(xs.iter())
        } else {
            Box::new(xs.iter().rev())
        };
        for &x in ordered {
            if !host.app.pointer_moved(LogicalPoint::new(x, y)) {
                continue;
            }
            loop {
                let (changed, animating) = host.redraw();
                frames += 1;
                if !changed {
                    unchanged.push((x, y));
                }
                if !animating {
                    break;
                }
                if frames > 100_000 {
                    return Err(format!("{page}: never settled"));
                }
            }
        }
        row += 1;
        y += 10.0;
    }
    Ok((frames, unchanged))
}

#[test]
fn sweeping_the_pointer_over_the_hover_pages_costs_no_unchanged_frame() -> Result<(), String> {
    let mut report = Vec::new();
    for page in HOVER_PAGES {
        let (frames, unchanged) = sweep(page)?;
        assert!(
            frames > 100,
            "{page}: the sweep lit almost nothing ({frames})"
        );
        if !unchanged.is_empty() {
            report.push(format!(
                "{page}: {} of {frames} frames unchanged, first at {:?}",
                unchanged.len(),
                &unchanged[..unchanged.len().min(4)]
            ));
        }
    }
    assert!(report.is_empty(), "{}", report.join("\n"));
    Ok(())
}

/// On the timers page a running interval updates a
/// text on every fire. Each fire costs the frame that shows the new text and
/// nothing else: the settle frame after it used to reproduce that frame
/// exactly (`cause:other` rest frames in the telemetry).
#[test]
fn a_timer_fire_costs_one_frame_and_no_identical_settle_frame() -> Result<(), String> {
    use iron_engine_ui::core::conductor::TestRuntime;
    // The counter this test reads is below the fold of the window: every
    // widget draws, shown or not.
    iron_engine_ui::core::widget::set_paint_culling(false);
    let rt = TestRuntime::new();
    let mut host = Host::new("timers")?;
    let label = "Start 100 ms";
    let start = host
        .app
        .frame_commands()
        .1
        .iter()
        .find(|t| t.text == label)
        .map(|t| LogicalPoint::new(t.x + 4.0, t.baseline_y - 6.0))
        .ok_or("no start button")?;
    host.app.pointer_moved(start);
    host.app.pointer_button(true, 0);
    host.app.pointer_button(false, 0);
    while host.redraw().1 {}
    host.app
        .pointer_moved(LogicalPoint::new(WIDTH as f32 - 4.0, HEIGHT as f32 - 4.0));
    while host.redraw().1 {}
    let (mut frames, mut identical, mut fires) = (0, 0, 0);
    for _ in 0..10 {
        rt.advance(Duration::from_millis(100));
        // The loop wakes for the timer: the drain runs the job, the tick
        // applies the new text and asks for a frame.
        loop {
            host.now += Duration::from_millis(16);
            let animating = host.app.step_frame_with_now(host.now).1;
            if !animating && !host.app.settle_frame_requested() {
                break;
            }
            host.app.build_main_scene(WIDTH, HEIGHT);
            let paint = host.paint();
            frames += 1;
            identical += usize::from(paint == host.last);
            host.last = paint;
            assert!(frames < 1000, "never settled");
        }
        fires += 1;
    }
    let text = host
        .app
        .frame_commands()
        .1
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(text.contains("fires"), "the interval ran: {text}");
    assert_eq!(
        identical, 0,
        "{identical} of {frames} frames for {fires} fires repeated the previous one"
    );
    Ok(())
}
