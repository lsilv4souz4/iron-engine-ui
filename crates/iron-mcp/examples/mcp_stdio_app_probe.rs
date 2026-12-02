//! Test probe for `tests/stdio_transport.rs`: the stdio transport
//! in front of the real window host (`WinitApp`, driven frame by frame with
//! no window, as the loop does: a frame only when one was asked for). Ends
//! when stdin closes.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use iron_components::security::SecurityProfile;
    use iron_components::widgets::{ButtonVariant, Md3Button};
    use std::time::{Duration, Instant};

    let profile = SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    };
    let Ok(config) = iron_mcp::McpConfig::from_profile(&profile) else {
        return;
    };
    let config = config.with_all_tools().with_confirmation(false);
    let app = iron_host_winit::WinitApp::new("stdio probe", 400, 300)
        .with_root(Md3Button::new("Save", ButtonVariant::Filled));
    let mut app = iron_mcp::install(app, config, iron_mcp::AppHooks::default());
    let Ok(thread) = iron_mcp::start_stdio(app.main_handle()) else {
        return;
    };
    let mut now = Instant::now();
    while !thread.is_finished() {
        now += Duration::from_millis(16);
        app.drain_pending_tasks();
        if app.paced_frame_pending() || app.redraw_invalidated {
            app.redraw_invalidated = false;
            app.step_frame_with_now(now);
            let _ = app.build_main_scene(400, 300);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    // The session end (stdin closed) runs on the UI thread: one more turn.
    app.drain_pending_tasks();
}

// There is no stdio on the web host.
#[cfg(target_arch = "wasm32")]
fn main() {}
