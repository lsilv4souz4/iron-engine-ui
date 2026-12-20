//! Browser entry point: `wasm-bindgen --target web` runs `start` when
//! the module is instantiated. The router owns the address
//! (`/inputs?tab=code`), the browser's Back and Forward and the page title
//! (`routes::browser_routing`); the old `?page=<id>` (the ids of the desktop
//! `--page=` flag) still opens its page and is rewritten to the new address.
//!
//! The run telemetry lives here; `web/index.html` reads it with
//! [`iron_telemetry_json`] when the page is hidden or left and sends it to the
//! local dev server (`tools/serve-web.mjs`, `POST /__telemetry`).
use crate::load_probe::LoadProbe;
use crate::timer_probe::TimerProbe;
use iron_engine_ui::core::telemetry::TelemetryRecorder;
use std::cell::RefCell;
use wasm_bindgen::prelude::*;

thread_local! {
    static TELEMETRY: RefCell<Option<TelemetryRecorder>> = const { RefCell::new(None) };
    static TIMER_PROBE: RefCell<Option<TimerProbe>> = const { RefCell::new(None) };
    static LOAD_PROBE: RefCell<Option<LoadProbe>> = const { RefCell::new(None) };
    static BROWSER: RefCell<Option<String>> = const { RefCell::new(None) };
    static MCP_HANDLE: RefCell<Option<iron_engine_ui::core::conductor::MainHandle>> = const { RefCell::new(None) };
}

/// One MCP JSON-RPC message from the page (only with `?mcp=1`).
/// Resolves with the answer ("" for notifications); rejects a bad token.
#[wasm_bindgen]
pub fn iron_mcp_request(text: String, token: String) -> js_sys::Promise {
    match MCP_HANDLE.with(|slot| slot.borrow().clone()) {
        Some(handle) => iron_engine_ui::mcp::web::request(&handle, text, &token),
        None => js_sys::Promise::reject(&JsValue::from_str("MCP is off (open with ?mcp=1)")),
    }
}

/// Value of `?name=...` in the page URL, if any, decoded (`%XX` and `+`).
fn query_param(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    iron_engine_ui::platform::uri::form_decode(search.trim_start_matches('?'))
        .into_iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

/// Base path the page declares in `<meta name="iron-router-base">`, for a
/// copy published under a subfolder (GitHub Pages: `/iron-engine-ui`).
fn page_router_base() -> Option<String> {
    web_sys::window()?
        .document()?
        .query_selector("meta[name='iron-router-base']")
        .ok()??
        .get_attribute("content")
        .filter(|base| !base.is_empty())
}

fn launch() -> Result<(), Box<dyn std::error::Error>> {
    // The page clocks must exist before the session starts.
    iron_host_web::init();
    let telemetry = TelemetryRecorder::new("iron-gallery", env!("CARGO_PKG_VERSION"));
    telemetry.set_git_commit(option_env!("IRON_GIT_COMMIT"));
    // Only the browser family and major version leave the user agent.
    let user_agent = web_sys::window().and_then(|w| w.navigator().user_agent().ok());
    let browser = user_agent
        .as_deref()
        .and_then(iron_engine_ui::core::telemetry::browser_from_user_agent);
    telemetry.set_browser(browser.as_deref());
    BROWSER.with(|slot| *slot.borrow_mut() = browser);
    TELEMETRY.with(|slot| *slot.borrow_mut() = Some(telemetry.clone()));
    // F2 toggles light/dark (the desktop gallery follows the system).
    let window = crate::launch::window().with_f2_theme_toggle(true);
    // `?flat-damage=1` repaints only what changed (as `IRON_FLAT_DAMAGE=1`
    // on the desktop); the diagnostics page shows its state. Off by default on
    // the web (it doubled the GPU time per frame in Chrome).
    let window = window.with_flat_damage(query_param("flat-damage").as_deref() == Some("1"));
    let (mut app, root) = crate::launch::shell(window, None)?;
    // The router joins the page's history; the route in the address
    // (or an old `?page=`) opens first.
    let history = iron_engine_ui::platform::platform_browser_history();
    let location = history.location();
    let page_base = page_router_base();
    let routing = crate::routes::browser_routing(&location, page_base.as_deref());
    let root = root.with_browser_history(history.clone(), routing);
    // winit writes the window title to `document.title` when it creates the
    // window: it starts with the route's.
    app.set_title(&history.title());
    // The navigation of the last visit (`localStorage`), unless the
    // address names a page, which wins.
    let explicit = crate::routes::address_names_a_place(&location, page_base.as_deref());
    let root = root.with_saved_navigation(explicit);
    let app = app.with_saved_state("iron-gallery");
    let (mut app, root) = crate::launch::with_telemetry(app, root, &telemetry);
    let mcp_hooks = root.mcp_hooks();
    // The stress rebuild of tests recreates the demo every frame, with
    // its state kept (named signals), as an app rebuilds its view from its model.
    let driver = root.probe_driver();
    app = app.with_on_stress_rebuild(move |_| driver.rebuild_demo());
    app.set_root(root);
    // `?mcp=1` exposes the MCP server to the page's automation
    // through `iron_mcp_request(text, token)`; the token goes to the console.
    // The link only asks; the app's configuration
    // decides (the gallery allows it), and the token goes to the app's
    // storage, never to the console (`iron test` reads the storage).
    let search = web_sys::window()
        .and_then(|w| w.location().search().ok())
        .unwrap_or_default();
    if iron_engine_ui::mcp::link_asks_for_mcp(&search) {
        let config = crate::mcp_config(query_param("mcp-confirm").as_deref() == Some("1"))?;
        if config.link_enables(&search) {
            let kept = match iron_engine_ui::mcp::deliver_token(crate::MCP_APP, &config.token) {
                Ok(delivery) => format!("token in {}", delivery.place),
                Err(why) => format!("the token could not be saved ({why})"),
            };
            let line = format!("[Iron Gallery] MCP on; {kept}");
            web_sys::console::info_1(&JsValue::from_str(&line));
            MCP_HANDLE.with(|slot| *slot.borrow_mut() = Some(app.main_handle()));
            app = iron_engine_ui::mcp::install(app, config, mcp_hooks);
        } else {
            web_sys::console::warn_1(&JsValue::from_str(
                "[Iron Gallery] the address asks for MCP, but this app does not allow it",
            ));
        }
    }
    // ?timer-probe=N runs the timer precision probe (no exit).
    if let Some(seconds) = query_param("timer-probe") {
        let probe = TimerProbe::from_arg(&seconds)?;
        probe.start(&app.main_handle(), false)?;
        TIMER_PROBE.with(|slot| *slot.borrow_mut() = Some(probe));
    }
    // ?load-probe=N (&load-lane=normal, &load-ui-us=N) runs the load probe with
    // no threads: compute jobs run inline on the page thread.
    if let Some(seconds) = query_param("load-probe") {
        let mut probe = LoadProbe::from_arg(&seconds)?;
        if query_param("load-lane").as_deref() == Some("normal") {
            probe = probe.with_lane(iron_engine_ui::core::conductor::Priority::Normal);
        }
        if let Some(us) = query_param("load-ui-us").and_then(|us| us.parse().ok()) {
            probe = probe.with_ui_cost(std::time::Duration::from_micros(us));
        }
        probe.start_inline(&app.main_handle())?;
        LOAD_PROBE.with(|slot| *slot.borrow_mut() = Some(probe));
    }
    iron_host_web::run(app)
}

/// Runs once, at module instantiation. An error rejects the page's `init()`,
/// so the loading screen can say it instead of waiting for a frame.
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    // Without the full fonts, the bar icons come from the subset.
    #[cfg(not(feature = "symbol-fonts"))]
    crate::icon_subset::register_icon_fonts();
    launch().map_err(|error| {
        js_sys::Error::new(&format!("[Iron Gallery] could not start: {error}")).into()
    })
}

/// The run so far as a compact `iron-telemetry/1` document (`""` before
/// `start`). Called by the page outside the frame loop.
#[wasm_bindgen]
pub fn iron_telemetry_json() -> String {
    TELEMETRY.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|t| t.to_json_compact(None))
            .unwrap_or_default()
    })
}

/// `sendBeacon` refuses bodies above about 64 KiB; the compact document aims
/// below this.
const BEACON_BUDGET_BYTES: usize = 60 * 1024;

/// Same document keeping only the last `max_events` raw events and slow
/// frames, for `sendBeacon`'s size limit. The `evidence` section
/// (every dead click and rage burst) stays complete; above the budget the
/// raw events go first, then the evidence context windows.
#[wasm_bindgen]
pub fn iron_telemetry_json_compact(max_events: u32) -> String {
    TELEMETRY.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|t| t.to_json_within(Some(max_events as usize), BEACON_BUDGET_BYTES))
            .unwrap_or_default()
    })
}

/// Result of `?timer-probe=N` as JSON (`""` while it runs or without it).
#[wasm_bindgen]
pub fn iron_timer_probe_json() -> String {
    let browser = BROWSER.with(|slot| match &*slot.borrow() {
        Some(name) => format!("\"{name}\""),
        None => "null".to_owned(),
    });
    TIMER_PROBE.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(TimerProbe::result)
            .map(|result| {
                result.to_json(&[
                    ("environment", "\"web\"".to_owned()),
                    ("browser", browser),
                    ("wake_source", "\"set_timeout\"".to_owned()),
                ])
            })
            .unwrap_or_default()
    })
}

/// Result of `?load-probe=N` as JSON (`""` while it runs or without it).
#[wasm_bindgen]
pub fn iron_load_probe_json() -> String {
    let browser = BROWSER.with(|slot| match &*slot.borrow() {
        Some(name) => format!("\"{name}\""),
        None => "null".to_owned(),
    });
    LOAD_PROBE.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(LoadProbe::result)
            .map(|result| {
                result.to_json(&[("environment", "\"web\"".to_owned()), ("browser", browser)])
            })
            .unwrap_or_default()
    })
}

/// `document.visibilityState` changed (hidden tabs get throttled timers).
#[wasm_bindgen]
pub fn iron_page_visibility(visible: bool) {
    TELEMETRY.with(|slot| {
        if let Some(t) = slot.borrow().as_ref() {
            t.page_visibility(visible);
        }
    });
}
