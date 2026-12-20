//! Retained paint must never change a pixel. Every catalog page runs in
//! two hosts that get the same events, one drawing every widget every frame and
//! one copying clean widgets from the previous frame; each frame must match.
use iron_engine_ui::prelude::*;
use std::cell::Cell;
use std::time::{Duration, Instant};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 800;

thread_local! {
    /// End of the last frame either host built on this thread.
    static LAST_FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    /// While blocks mount (see [`keep_clear_of_the_stagger_gap`]).
    static MOUNTING: Cell<bool> = const { Cell::new(false) };
}

/// Staggered `Md3Deferred` blocks (every chart row of the charts page) mount
/// only when 1 ms of real time has passed since the last staggered mount on
/// the thread, and the two hosts of a comparison run on one thread, so they
/// share that timestamp. A fast frame of the first host left the second one
/// inside the gap and it mounted one frame later: the frames differed, by how
/// fast the machine was and how busy (it began once frames got faster than a
/// millisecond). While blocks mount, a frame waits until 1.2 ms after the
/// previous one ended; a frame that already took longer waits for nothing.
fn keep_clear_of_the_stagger_gap() {
    if MOUNTING.with(Cell::get) {
        while LAST_FRAME
            .with(Cell::get)
            .is_some_and(|at| at.elapsed() < Duration::from_micros(1_200))
        {
            std::hint::spin_loop();
        }
    }
}

struct Host {
    app: WinitApp,
    now: Instant,
}

impl Host {
    fn new(page: &str, retained: bool) -> Result<Self, String> {
        let root = crate::GalleryApp::new().with_initial_page(page)?;
        let app = WinitApp::new("Retained paint", WIDTH, HEIGHT)
            .with_retained_paint(retained)
            .with_root(root);
        Ok(Self {
            app,
            now: Instant::now(),
        })
    }
    /// These hosts have no GPU, so every plot of a page is rasterized
    /// by the conductor's compute executor, and a result that arrives between
    /// two frames of one host and not of the other would make them differ by
    /// timing alone. Each step first waits for the executor to finish what
    /// the previous frame started and delivers the wakes, so both hosts adopt
    /// each plot at the same frame.
    fn settle(&mut self) {
        let busy = || {
            let compute = iron_engine_ui::core::conductor::executor_stats().compute;
            compute.queued > 0 || compute.running > 0
        };
        while busy() {
            std::thread::yield_now();
        }
        self.app.drain_pending_tasks();
    }
    fn step(&mut self) -> bool {
        self.settle();
        self.now += Duration::from_millis(16);
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) -> bool {
        keep_clear_of_the_stagger_gap();
        // Two hosts share this thread: the one that paints is the current one
        // (a widget painted before the host bound its wake posts to it).
        iron_engine_ui::core::conductor::install_current_main_handle(self.app.main_handle());
        let built = self.app.build_main_scene(WIDTH, HEIGHT);
        LAST_FRAME.with(|last| last.set(Some(Instant::now())));
        built
    }
}

/// Same step on both hosts; the frames they build must be identical.
fn compare(plain: &mut Host, retained: &mut Host, what: &str) -> Result<(), String> {
    let (a, b) = (plain.step(), retained.step());
    if a != b {
        return Err(format!("{what}: animation state differs"));
    }
    let (ok_a, ok_b) = (plain.frame(), retained.frame());
    if ok_a != ok_b {
        return Err(format!("{what}: layout acceptance differs"));
    }
    let (p, r) = (plain.app.frame_commands(), retained.app.frame_commands());
    if p.0 != r.0 {
        return Err(format!("{what}: instances differ"));
    }
    if p.1 != r.1 {
        return Err(format!("{what}: text differs"));
    }
    if p.2 != r.2 || p.3 != r.3 {
        return Err(format!("{what}: overlay differs"));
    }
    Ok(())
}

#[test]
fn retained_paint_draws_the_same_frames_as_full_paint_on_every_page() -> Result<(), String> {
    let mut reused_total = 0;
    for item in crate::catalog::get_catalog() {
        // It shows the memory of the process now: the two hosts read it at
        // different moments and differ with the same drawing.
        if item.id == "app_metrics" {
            continue;
        }
        // An image decoded in the background is adopted by a host
        // at the first frame after the decode ends, and the decode started
        // by one host can end between its frame and the other's (the JPEGs
        // of the image formats page take long enough for that). A third
        // host loads the page first and stays alive: its textures are the
        // shared ones, so the two compared hosts find every image ready at
        // their first frame.
        let mut warm = Host::new(item.id, false)?;
        for _ in 0..2 {
            warm.step();
            warm.frame();
            warm.settle();
        }
        let mut plain = Host::new(item.id, false)?;
        let mut retained = Host::new(item.id, true)?;
        let page = item.id;
        MOUNTING.with(|m| m.set(true));
        let mounted = (0..40)
            .try_for_each(|i| compare(&mut plain, &mut retained, &format!("{page} mount {i}")));
        MOUNTING.with(|m| m.set(false));
        mounted?;
        // Hover a grid of points, with a few frames after each (animations).
        for row in 0..6 {
            for column in 0..8 {
                let p = LogicalPoint::new(40.0 + column as f32 * 150.0, 40.0 + row as f32 * 120.0);
                plain.app.pointer_moved(p);
                retained.app.pointer_moved(p);
                for k in 0..3 {
                    compare(
                        &mut plain,
                        &mut retained,
                        &format!("{page} hover ({column},{row}) {k}"),
                    )?;
                }
            }
        }
        // Click a few points, then let everything run.
        for (x, y) in [
            (300.0, 200.0),
            (700.0, 300.0),
            (1000.0, 500.0),
            (200.0, 600.0),
        ] {
            let p = LogicalPoint::new(x, y);
            for host in [&mut plain, &mut retained] {
                host.app.pointer_moved(p);
                host.app.pointer_button(true, 0);
                host.app.pointer_button(false, 0);
            }
            for k in 0..6 {
                compare(
                    &mut plain,
                    &mut retained,
                    &format!("{page} click {x},{y} {k}"),
                )?;
            }
        }
        reused_total += retained.app.paint_stats().widgets_reused;
    }
    // The comparison would be vacuous if nothing was ever copied.
    assert!(reused_total > 0, "no widget of any page reused its paint");
    Ok(())
}
