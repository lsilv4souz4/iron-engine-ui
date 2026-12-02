//! Android entry of the gallery: a `NativeActivity` (no Java) loads this
//! library and calls `android_main`, which `iron_engine_ui::android_main!`
//! exports. It builds the same window and root as the desktop
//! (`launch::shell`) and, in a debug build, turns the MCP server on at
//! `127.0.0.1:7777` with the session token in `<files>/Logs/mcp.txt`:
//! `iron test --android` reads it with `adb shell run-as <package> cat` and
//! reaches the port through `adb forward`.
//!
//! The items below are compiled only for Android; the macro, in the host
//! crate, is the one place that names the system and exports the symbol.

iron_engine_ui::android_main! {
    /// Port of the MCP server in the debug package (`iron test --android` default).
    const MCP_PORT: u16 = 7777;

    fn main(app: AndroidApp) {
        let files = app.internal_data_path();
        if let Err(why) = run(app, files.as_deref()) {
            if let Some(dir) = files.map(|dir| dir.join("Logs")) {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(dir.join("error.txt"), why.to_string());
            }
        }
        // The activity is over: a second event loop cannot start in this process.
        std::process::exit(0);
    }

    fn run(
        app: AndroidApp,
        files: Option<&std::path::Path>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let window = crate::launch::window().with_android_app(app);
        let (mut app, root) = crate::launch::shell(window, None)?;
        let hooks = root.mcp_hooks();
        // The stress rebuild of tests, as on the desktop and the web.
        let driver = root.probe_driver();
        app = app.with_on_stress_rebuild(move |_| driver.rebuild_demo());
        app.set_root(root);
        if cfg!(debug_assertions) {
            let config = crate::mcp_config(false)?;
            let (token, audit) = (config.token.clone(), config.audit.clone());
            let handle = app.main_handle();
            app = iron_engine_ui::mcp::install(app, config, hooks);
            let (addr, _) =
                iron_engine_ui::mcp::start_http(handle, MCP_PORT, token.clone(), audit)?;
            if let Some(dir) = files.map(|dir| dir.join("Logs")) {
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("mcp.txt"), format!("http://{addr}/mcp
{token}
"))?;
            }
        }
        app.run()
    }
}
