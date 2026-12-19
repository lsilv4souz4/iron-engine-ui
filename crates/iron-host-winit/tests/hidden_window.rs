//! A hidden window (a tray app, a launcher) gives back its
//! swapchain after a few seconds, takes it again when shown, and the app still ends when it
//! asks to: the system sends no redraw to a hidden window, so nothing else
//! wakes the event loop. Opens a real window for about twelve seconds, on
//! Windows only.

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod support;

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod live {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use iron_engine_core::core::conductor::{MainContext, MainHandle};
    use iron_engine_core::core::widget::FlexContainer;
    use iron_host_winit::app::{host_job, WinitApp};
    use iron_host_winit::GraphicsApi;

    // Declared here: only the per-platform crates may depend on a system one.
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(window: isize, command: i32) -> i32;
    }
    const SW_HIDE: i32 = 0;
    const SW_SHOWNOACTIVATE: i32 = 4;

    const LIMIT: Duration = Duration::from_secs(10);

    /// Bytes of the swapchain of the window.
    fn window_bytes(handle: &MainHandle) -> Result<u64, String> {
        let (send, receive) = mpsc::channel();
        handle
            .post(host_job(move |app: &mut WinitApp| {
                let _ = send.send(app.memory_report().swapchain_estimate);
            }))
            .map_err(|e| format!("{e:?}"))?;
        receive.recv_timeout(LIMIT).map_err(|e| e.to_string())
    }

    fn wait_bytes(handle: &MainHandle, held: bool) -> Result<(), String> {
        let start = Instant::now();
        loop {
            let swapchain = window_bytes(handle)?;
            if (swapchain > 0) == held {
                return Ok(());
            }
            if start.elapsed() > LIMIT {
                return Err(format!("expected held={held}: swapchain {swapchain}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn still_held(handle: &MainHandle) -> Result<(), String> {
        match window_bytes(handle)? {
            0 => Err("the swapchain went away at once".to_owned()),
            _ => Ok(()),
        }
    }

    fn drive(handle: &MainHandle, window: isize, api: GraphicsApi) -> Result<(), String> {
        let show = |visible: bool| {
            let command = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
            // SAFETY: a window of this process, alive until the exit below.
            unsafe { ShowWindow(window, command) };
        };
        wait_bytes(handle, true)?;
        show(false);
        std::thread::sleep(Duration::from_millis(500));
        // Hidden for a moment: shown again now, it would come back whole.
        still_held(handle)?;
        wait_bytes(handle, false)?;
        show(true);
        wait_bytes(handle, true)?;
        show(false);
        wait_bytes(handle, false)?;
        // Lets the messages of the hide go by, so none of them wakes the loop.
        std::thread::sleep(Duration::from_millis(300));
        crate::support::only_the_chosen_is_loaded(api)?;
        handle
            .post(|ctx| ctx.request_exit())
            .map_err(|e| format!("{e:?}"))?;
        std::thread::sleep(LIMIT);
        Err(format!("still running {LIMIT:?} after the exit request"))
    }

    pub fn run() -> Result<(), Box<dyn std::error::Error>> {
        let app = WinitApp::new("hidden window", 240, 160).with_root(FlexContainer::col());
        let handle = app.main_handle();
        app.with_on_renderer_ready(move |app, api| {
            // Only wgpu has a device to lend; asking with the other warns once.
            #[cfg(feature = "wgpu")]
            {
                assert_eq!(app.gpu_context().is_some(), api == GraphicsApi::Wgpu);
                let _ = app.gpu_context();
            }
            let window = app.main_window_handle();
            let handle = handle.clone();
            std::thread::spawn(move || {
                let failure = match window {
                    Some(window) => drive(&handle, window, api).err(),
                    None => Some("no native window".to_owned()),
                };
                eprintln!("FAILED: {failure:?}");
                std::process::exit(1);
            });
        })
        .run()?;
        println!("hidden_window: ok");
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    support::with_each_api(live::run)
}

#[cfg(not(target_os = "windows"))]
fn main() {}
