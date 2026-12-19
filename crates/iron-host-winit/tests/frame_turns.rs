//! Two windows that animate at once share the event loop: each draws as often
//! as the other, and neither holds the loop while the display takes its frame
//! (a window asked to hide would leave a refresh later). What moves out of
//! view is not drawn, and does not make the loop run faster. Opens two real
//! windows for about four seconds, on Windows only.

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod support;

#[cfg(target_os = "windows")]
mod live {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Mutex};
    use std::time::{Duration, Instant};

    use iron_engine_core::core::conductor::{MainContext, MainHandle, WindowRequest};
    use iron_engine_core::core::diagnostics::UiDiagnostics;
    use iron_engine_core::core::host_window::HostWindowId;
    use iron_engine_core::core::theme::ThemeManager;
    use iron_engine_core::core::widget::{Widget, WidgetId};
    use iron_engine_core::css::flexbox::FlexDivStyle;
    use iron_engine_core::css::values::{CssContext, CssValue};
    use iron_engine_core::layout::{LayoutEngine, LayoutRect, NodeId};
    use iron_engine_core::scene::instance::GpuPrimitiveInstance;
    use iron_host_winit::app::WinitApp;

    /// Where the squares go: animated while `None`, else at that position.
    static GOAL: Mutex<Option<f32>> = Mutex::new(None);

    /// The squares are drawn out of the window.
    static AWAY: AtomicBool = AtomicBool::new(false);

    fn goal() -> Option<f32> {
        *GOAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_goal(x: Option<f32>) {
        *GOAL.lock().unwrap_or_else(|e| e.into_inner()) = x;
    }

    /// A square that moves at every tick, or goes to its goal in one.
    #[derive(Debug)]
    struct Moving {
        id: WidgetId,
        x: f32,
    }

    impl Moving {
        fn new() -> Self {
            Self {
                id: WidgetId::next(),
                x: 0.0,
            }
        }
    }

    impl Widget for Moving {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
            let style = FlexDivStyle::col()
                .with_width(CssValue::Dp(200.0))
                .with_height(CssValue::Dp(100.0));
            engine
                .create_flex_node(&style, ctx)
                .unwrap_or_else(|_| engine.fallback_leaf_node())
        }
        fn tick(&mut self, _: f32) -> bool {
            let x = goal().unwrap_or((self.x + 1.0) % 100.0);
            std::mem::replace(&mut self.x, x) != x
        }
        fn render(
            &self,
            rect: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            out: &mut Vec<GpuPrimitiveInstance>,
        ) {
            let away = match AWAY.load(Ordering::Relaxed) {
                true => 1000.0,
                false => 0.0,
            };
            out.push(GpuPrimitiveInstance {
                bounds: [rect.x + away + self.x, rect.y, 20.0, 20.0],
                clip_bounds: [rect.x, rect.y, rect.width, rect.height],
                bg_color: [1.0, 0.0, 0.0, 1.0],
                ..Default::default()
            });
        }
    }

    /// Longest wait accepted in one frame: well below one refresh at 144 Hz.
    const LONGEST: Duration = Duration::from_millis(4);

    /// The loop answers at once while both windows animate. Held by the
    /// display, it answered after half a refresh on average.
    fn responds(handle: &MainHandle) -> Result<(), String> {
        std::thread::sleep(Duration::from_millis(300));
        let mut answers = Vec::new();
        for _ in 0..150 {
            let (send, receive) = mpsc::channel();
            let asked = Instant::now();
            handle
                .post(move |_| {
                    let _ = send.send(());
                })
                .map_err(|e| format!("{e:?}"))?;
            receive
                .recv_timeout(Duration::from_secs(5))
                .map_err(|e| e.to_string())?;
            answers.push(asked.elapsed());
            std::thread::sleep(Duration::from_millis(7));
        }
        answers.sort_unstable();
        match answers.get(answers.len() / 2) {
            Some(median) if *median <= LONGEST => Ok(()),
            median => Err(format!("the loop answers in {median:?}")),
        }
    }

    /// Frames presented by each window.
    fn presents(diagnostics: &UiDiagnostics) -> HashMap<HostWindowId, u32> {
        let mut presents = HashMap::new();
        for frame in diagnostics.frame_snapshot() {
            *presents.entry(frame.window).or_insert(0) += u32::from(frame.present_called.is_some());
        }
        presents
    }

    /// A change that takes one tick is drawn once in each window.
    fn one_frame_per_change(
        handle: &MainHandle,
        diagnostics: &UiDiagnostics,
    ) -> Result<(), String> {
        const CHANGES: u32 = 10;
        set_goal(Some(0.0));
        std::thread::sleep(Duration::from_millis(300));
        let before = presents(diagnostics);
        for change in 1..=CHANGES {
            set_goal(Some(change as f32));
            handle
                .post(|ctx| ctx.request_redraw())
                .map_err(|e| format!("{e:?}"))?;
            // Time for four frames, so that an extra one is seen.
            std::thread::sleep(Duration::from_millis(130));
        }
        for (window, after) in presents(diagnostics) {
            let drawn = after - before.get(&window).copied().unwrap_or(0);
            if drawn != CHANGES {
                return Err(format!("{drawn} frames for {CHANGES} changes"));
            }
        }
        Ok(())
    }

    /// What moves out of the window is not drawn, and the loop keeps the pace
    /// of the display: nothing waits for it in a frame that is not drawn.
    fn nothing_drawn_for_what_is_out_of_view(
        handle: &MainHandle,
        diagnostics: &UiDiagnostics,
    ) -> Result<(), String> {
        AWAY.store(true, Ordering::Relaxed);
        set_goal(None);
        handle
            .post(|ctx| ctx.request_redraw())
            .map_err(|e| format!("{e:?}"))?;
        // While things move in view, only some frames are compared.
        std::thread::sleep(Duration::from_secs(1));
        let before = diagnostics.frame_counters();
        let asked = Instant::now();
        std::thread::sleep(Duration::from_secs(1));
        let seen = diagnostics.frame_counters().since(before);
        let seconds = asked.elapsed().as_secs_f32();
        println!(
            "out of view: {} drawn, {} not",
            seen.submits, seen.unchanged
        );
        if seen.submits > 0 || seen.unchanged == 0 {
            return Err(format!(
                "{} frames drawn out of view, {} not",
                seen.submits, seen.unchanged
            ));
        }
        // Two windows at 240 Hz, the fastest display expected here.
        if seen.unchanged as f32 / seconds > 500.0 {
            return Err(format!("{} frames in {seconds} s", seen.unchanged));
        }
        // Back in view, it is drawn again.
        AWAY.store(false, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(300));
        let back = diagnostics.frame_counters().since(before).submits;
        if back < 5 {
            return Err(format!("{back} frames back in view"));
        }
        Ok(())
    }

    fn check(diagnostics: &UiDiagnostics) -> Result<(), String> {
        let presents = presents(diagnostics);
        let least = presents.values().min().copied().unwrap_or(0);
        let most = presents.values().max().copied().unwrap_or(0);
        if presents.len() != 2 || least < 10 || least * 4 < most * 3 {
            return Err(format!("frames of each window: {presents:?}"));
        }
        let waits = diagnostics.acquire_wait_snapshot();
        let slow = waits.iter().filter(|w| w.waited > LONGEST).count();
        // The frame right after a swapchain is made may still wait.
        if slow > 2 {
            return Err(format!("{slow} of {} frames held the loop", waits.len()));
        }
        Ok(())
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let diagnostics = UiDiagnostics::new(4096);
        let app = WinitApp::new("frame turns", 240, 160)
            .with_root(Moving::new())
            .with_diagnostics(diagnostics.clone());
        let handle = app.main_handle();
        app.with_on_renderer_ready(move |app, api| {
            let request = WindowRequest::new("second", 240, 160, Box::new(Moving::new()));
            assert!(app.open_window(request).is_ok(), "the second window");
            let (handle, diagnostics) = (handle.clone(), diagnostics.clone());
            std::thread::spawn(move || {
                let result = responds(&handle)
                    .and_then(|()| check(&diagnostics))
                    .and_then(|()| one_frame_per_change(&handle, &diagnostics))
                    .and_then(|()| nothing_drawn_for_what_is_out_of_view(&handle, &diagnostics))
                    .and_then(|()| crate::support::only_the_chosen_is_loaded(api));
                if let Err(failure) = result {
                    eprintln!("FAILED: {failure}");
                    std::process::exit(1);
                }
                let _ = handle.post(|ctx| ctx.request_exit());
                std::thread::sleep(Duration::from_secs(10));
                eprintln!("FAILED: still running after the exit request");
                std::process::exit(1);
            });
        })
        .run()?;
        println!("frame_turns: ok");
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    support::with_each_api(live::run)
}

#[cfg(not(target_os = "windows"))]
fn main() {}
