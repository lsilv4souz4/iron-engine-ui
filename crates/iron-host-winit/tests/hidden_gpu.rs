//! `with_gpu_released_when_hidden`: with every window hidden the app gives the
//! whole GPU back, and gets it again when a window is shown or opened. The
//! windows opened then show what they were given, read back as pixels. Opens
//! real windows for about fifteen seconds, on Windows only.

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod support;

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod live {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::{Duration, Instant};

    use iron_engine_core::core::conductor::{MainContext, MainHandle, WindowRequest};
    use iron_engine_core::core::widget::FlexContainer;
    use iron_engine_core::css::CssValue;
    use iron_engine_core::recovery::GpuRecoverySnapshot;
    use iron_engine_core::scene::BoxStyle;
    use iron_host_winit::app::{host_job, WinitApp};
    use iron_host_winit::GraphicsApi;
    use md3_design::color::Argb;

    // Declared here: only the per-platform crates may depend on a system one.
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(window: isize, command: i32) -> i32;
    }
    const SW_HIDE: i32 = 0;
    const SW_SHOWNOACTIVATE: i32 = 4;

    const LIMIT: Duration = Duration::from_secs(10);

    /// Whether the app holds a device, and the recovery state.
    fn gpu(handle: &MainHandle) -> Result<(bool, GpuRecoverySnapshot), String> {
        let (send, receive) = mpsc::channel();
        handle
            .post(host_job(move |app: &mut WinitApp| {
                let _ = send.send((app.graphics_api().is_some(), app.gpu_recovery_snapshot()));
            }))
            .map_err(|e| format!("{e:?}"))?;
        receive.recv_timeout(LIMIT).map_err(|e| e.to_string())
    }

    fn wait_gpu(handle: &MainHandle, held: bool) -> Result<(), String> {
        let start = Instant::now();
        loop {
            let (now, recovery) = gpu(handle)?;
            if recovery.last_fault.is_some() || recovery.attempts > 0 {
                return Err(format!("counted as a fault: {recovery:?}"));
            }
            if now == held {
                return Ok(());
            }
            if start.elapsed() > LIMIT {
                return Err(format!("expected held={held}: {recovery:?}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Opens a window filled with one color, at half opacity with `effect`.
    fn open(handle: &MainHandle, title: &'static str, effect: bool) -> Result<u64, String> {
        let (send, receive) = mpsc::channel();
        handle
            .post(host_job(move |app: &mut WinitApp| {
                let mut look = BoxStyle::new().background(Argb(0xFF_C8_28_28));
                if effect {
                    look = look.opacity(0.5);
                }
                let mut root = FlexContainer::col().with_box_style(look);
                root.style.width = CssValue::Px(2000.0);
                root.style.height = CssValue::Px(2000.0);
                let request =
                    WindowRequest::new(title, 240, 160, Box::new(root)).with_on_open(move |id| {
                        let _ = send.send(id);
                    });
                if app.open_window(request).is_err() {
                    eprintln!("the host refused the window");
                }
            }))
            .map_err(|e| format!("{e:?}"))?;
        match receive.recv_timeout(LIMIT) {
            Ok(Some(id)) => Ok(id.0),
            other => Err(format!("the window {title} did not open: {other:?}")),
        }
    }

    /// The color a secondary window shows in its middle.
    fn center(handle: &MainHandle, window: u64) -> Result<[u8; 3], String> {
        let start = Instant::now();
        let mut asked = false;
        while start.elapsed() < LIMIT {
            let (send, receive) = mpsc::channel();
            handle
                .post(host_job(move |app: &mut WinitApp| {
                    let frame = app.take_secondary_capture(window);
                    let asked = asked || app.request_secondary_capture(window);
                    let _ = send.send((asked, frame));
                }))
                .map_err(|e| format!("{e:?}"))?;
            let (now_asked, frame) = receive.recv_timeout(LIMIT).map_err(|e| e.to_string())?;
            asked = now_asked;
            if let Some(frame) = frame {
                let (w, h, rgba) = frame.map_err(|e| e.to_string())?;
                let middle = ((h / 2 * w + w / 2) * 4) as usize;
                return match rgba.get(middle..middle + 3) {
                    Some([r, g, b]) => Ok([*r, *g, *b]),
                    _ => Err(format!("a frame of {w}x{h} with {} bytes", rgba.len())),
                };
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("no frame was captured".into())
    }

    fn shows(handle: &MainHandle, window: u64, expected: [u8; 3]) -> Result<(), String> {
        let shown = center(handle, window)?;
        if shown.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2) {
            return Ok(());
        }
        Err(format!("the window shows {shown:?}, expected {expected:?}"))
    }

    fn drive(
        handle: &MainHandle,
        window: isize,
        ready: &AtomicUsize,
        api: GraphicsApi,
    ) -> Result<(), String> {
        let show = |visible: bool| {
            let command = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
            // SAFETY: a window of this process, alive until the exit below.
            unsafe { ShowWindow(window, command) };
        };
        show(false);
        std::thread::sleep(Duration::from_millis(500));
        if !gpu(handle)?.0 {
            return Err("the GPU went away at once".into());
        }
        wait_gpu(handle, false)?;
        // Waking the loop while hidden does not bring it back.
        std::thread::sleep(Duration::from_millis(300));
        wait_gpu(handle, false)?;
        show(true);
        wait_gpu(handle, true)?;
        show(false);
        wait_gpu(handle, false)?;
        // A window opened from the background waits for the new device.
        let plain = open(handle, "second", false)?;
        wait_gpu(handle, true)?;
        shows(handle, plain, [200, 40, 40])?;
        // With an effect, drawn by the other path: half the color over the
        // theme's background.
        let effect = open(handle, "third", true)?;
        let [r, g, b] = center(handle, effect)?;
        if r <= g || r <= b || [r, g, b] == [200, 40, 40] {
            return Err(format!("the effect was not drawn: {r} {g} {b}"));
        }
        match ready.load(Ordering::Relaxed) {
            3 => {}
            n => return Err(format!("{n} devices, expected 3")),
        }
        crate::support::only_the_chosen_is_loaded(api)?;
        handle
            .post(|ctx| ctx.request_exit())
            .map_err(|e| format!("{e:?}"))?;
        std::thread::sleep(LIMIT);
        Err(format!("still running {LIMIT:?} after the exit request"))
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let app = WinitApp::new("hidden gpu", 240, 160)
            .with_root(FlexContainer::col())
            .with_frame_capture()
            .with_gpu_released_when_hidden(true);
        let handle = app.main_handle();
        let ready = Arc::new(AtomicUsize::new(0));
        app.with_on_renderer_ready(move |app, api| {
            if ready.fetch_add(1, Ordering::Relaxed) > 0 {
                return;
            }
            let window = app.main_window_handle();
            let (handle, ready) = (handle.clone(), ready.clone());
            std::thread::spawn(move || {
                let failure = match window {
                    Some(window) => drive(&handle, window, &ready, api).err(),
                    None => Some("no native window".to_owned()),
                };
                eprintln!("FAILED: {failure:?}");
                std::process::exit(1);
            });
        })
        .run()?;
        println!("hidden_gpu: ok");
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    support::with_each_api(live::run)
}

#[cfg(not(target_os = "windows"))]
fn main() {}
