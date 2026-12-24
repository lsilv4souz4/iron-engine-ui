//! Desktop entry of the gallery: command line, probes, MCP transports and
//! the native window. The window and root setup shared with the browser
//! entry live in the library (`iron_gallery_lib::launch`).

use crate::{idle_probe, latency_probe, motion_trace, telemetry_file, transition_probe};
use iron_gallery::load_probe::LoadProbe;
use iron_gallery::timer_probe::TimerProbe;
use iron_gallery_lib as iron_gallery;

pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Helper modes come first: they do one job and exit, before the
    // instance check, the window and the GPU.
    let helpers = iron_engine_ui::platform::helper_mode::HelperModes::new().with(
        iron_gallery::launch::LIST_PAGES_FLAG,
        |_| {
            use std::io::Write;
            let listed = std::io::stdout().write_all(iron_gallery::launch::page_list().as_bytes());
            i32::from(listed.is_err())
        },
    )?;
    if let Some(code) = helpers.run_from_env() {
        std::process::exit(code);
    }
    // Automation is a startup mode. With an MCP transport asked for, the
    // native dialogs take the answers a session queues (`dialog_answer`);
    // asked later, after the instance check below touched the platform
    // services, it would need a restart.
    if std::env::args().any(|arg| arg == "--mcp" || arg.starts_with("--mcp-http")) {
        let _ = iron_engine_ui::platform::enable_dialog_automation();
    }
    // `iron-gallery://page/<id>` links. A later run with a link
    // hands it to the open gallery and exits before building anything.
    let mut window = iron_gallery::launch::window()
        .with_url_schemes([iron_gallery::launch::URL_SCHEME])?
        .with_single_instance(iron_gallery::launch::INSTANCE_ID)?;
    if window.hand_off_to_running_instance() {
        return Ok(());
    }
    // The session starts with the process.
    let telemetry = iron_engine_ui::core::telemetry::TelemetryRecorder::new(
        "iron-gallery",
        env!("CARGO_PKG_VERSION"),
    );
    let mut telemetry_enabled = true;
    let mut telemetry_dir = None;
    let mut metrics = iron_engine_ui::prelude::UiMetrics::default();
    let mut page = None;
    let mut dev_state_path: Option<std::path::PathBuf> = None;
    let mut probe = None;
    let mut timer_probe = None;
    let mut transition = false;
    let mut transition_all = false;
    // `--latency-probe=SECONDS` and the experiment `--frames-in-flight=N`.
    let mut latency: Option<latency_probe::LatencyProbe> = None;
    let mut frames_in_flight: Option<u32> = None;
    let mut latency_busy = false;
    // `--motion-trace[=page,...]`: per-step trace of every animation.
    let mut motion_pages: Option<Vec<String>> = None;
    let mut load_probe: Option<LoadProbe> = None;
    let mut load_normal = false;
    let mut load_ui_us: u64 = 0;
    let mut mouse = false;
    // `--rtl` and `--locale=` apply the settings popover's direction and
    // locale at start (used by the idle probe of the toggles).
    let mut rtl = false;
    let mut glass_chrome = false;
    // `--custom-title-bar` draws Md3TitleBar in place of the system one.
    let mut custom_title_bar = false;
    // `--window-material=` wins over the one saved by the System effects page.
    let mut window_material = None;
    let mut locale: Option<&'static str> = None;
    // MCP transports (`--mcp` stdio, `--mcp-http[=port]`) and confirmation.
    let mut mcp_stdio = false;
    let mut mcp_http: Option<u16> = None;
    let mut mcp_confirm = false;
    for arg in std::env::args().skip(1) {
        if arg == "--mcp" {
            mcp_stdio = true;
            continue;
        } else if arg == "--mcp-http" {
            mcp_http = Some(0);
            continue;
        } else if let Some(port) = arg.strip_prefix("--mcp-http=") {
            mcp_http = Some(port.parse()?);
            continue;
        } else if arg == "--mcp-confirm" {
            mcp_confirm = true;
            continue;
        }
        if let Some(scale) = arg.strip_prefix("--text-scale=") {
            metrics = metrics.with_text_scale(scale.parse()?)?;
        } else if let Some(density) = arg.strip_prefix("--density=") {
            metrics = metrics.with_density(match density {
                "compact" => iron_engine_ui::prelude::UiDensity::Compact,
                "standard" => iron_engine_ui::prelude::UiDensity::Standard,
                "comfortable" => iron_engine_ui::prelude::UiDensity::Comfortable,
                _ => return Err("Density must be compact, standard or comfortable".into()),
            });
        } else if arg == "--native-menu" {
            // The menus page puts its bar in the system menu bar (macOS).
            iron_gallery::set_native_menu(true);
        } else if arg == "--glass-chrome" {
            glass_chrome = true;
        } else if arg == "--custom-title-bar" {
            custom_title_bar = true;
        } else if let Some(name) = arg.strip_prefix("--window-material=") {
            window_material =
                Some(iron_gallery::launch::material_named(name).ok_or(
                    "Window material must be solid, wallpaper, wallpaper-strong or blurred",
                )?);
        } else if arg == "--rtl" {
            rtl = true;
        } else if let Some(tag) = arg.strip_prefix("--locale=") {
            locale = Some(match tag {
                "en-US" => "en-US",
                "pt-BR" => "pt-BR",
                _ => return Err("Locale must be pt-BR or en-US".into()),
            });
        } else if let Some(id) = arg.strip_prefix("--page=") {
            page = Some(id.to_owned());
        } else if let Some(path) = arg.strip_prefix("--dev-state=") {
            dev_state_path = Some(std::path::PathBuf::from(path));
        } else if arg == "--no-telemetry" {
            telemetry_enabled = false;
        } else if let Some(dir) = arg.strip_prefix("--telemetry-dir=") {
            telemetry_dir = Some(std::path::PathBuf::from(dir));
        } else if let Some(seconds) = arg.strip_prefix("--latency-probe=") {
            latency = Some(latency_probe::LatencyProbe::from_arg(seconds)?);
        } else if arg == "--latency-probe-busy" {
            latency_busy = true;
        } else if let Some(n) = arg.strip_prefix("--frames-in-flight=") {
            frames_in_flight = Some(n.parse()?);
        } else if arg == "--transition-probe" {
            transition = true;
        } else if arg == "--transition-probe=all" {
            transition = true;
            transition_all = true;
        } else if arg == "--motion-trace" {
            motion_pages = Some(Vec::new());
        } else if let Some(list) = arg.strip_prefix("--motion-trace=") {
            motion_pages = Some(list.split(',').map(str::to_owned).collect());
        } else if arg == "--idle-probe-mouse" {
            mouse = true;
        } else if let Some(seconds) = arg.strip_prefix("--load-probe=") {
            load_probe = Some(LoadProbe::from_arg(seconds)?);
        } else if arg == "--load-probe-normal" {
            load_normal = true;
        } else if let Some(us) = arg.strip_prefix("--load-probe-ui-us=") {
            load_ui_us = us.parse()?;
        } else if let Some(seconds) = arg.strip_prefix("--timer-probe=") {
            timer_probe = Some(TimerProbe::from_arg(seconds)?);
        } else if let Some(seconds) = arg.strip_prefix("--idle-probe=") {
            probe = Some(idle_probe::IdleProbe::from_arg(seconds)?);
        }
    }
    if let Some(probe) = &mut probe {
        probe.page = page.clone();
        probe.mouse = mouse;
    }
    load_probe = load_probe.map(|p| p.with_ui_cost(std::time::Duration::from_micros(load_ui_us)));
    if load_normal {
        load_probe =
            load_probe.map(|p| p.with_lane(iron_engine_ui::core::conductor::Priority::Normal));
    }
    // `--dev-state` (or IRON_DEV_STATE): page and theme of the last run.
    let dev_state_path =
        dev_state_path.or_else(|| std::env::var_os("IRON_DEV_STATE").map(std::path::PathBuf::from));
    let saved = dev_state_path
        .as_deref()
        .and_then(iron_gallery::dev_state::DevState::load)
        .unwrap_or_default();
    let page = page.or_else(|| saved.page.clone());
    // `--page=`, the `--dev-state` page and a link on the command
    // line name the destination: they win over the saved navigation, which
    // is restored only on a launch without one.
    let explicit_destination =
        page.is_some() || iron_gallery::launch::has_link_argument(std::env::args().skip(1));
    // Diagnostics exist before the root is built: the devtools inspector takes them.
    let diagnostics = (probe.is_some()
        || load_probe.is_some()
        || transition
        || latency.is_some()
        || std::env::args().any(|arg| arg == "--diagnostics"))
    .then(|| {
        iron_engine_ui::core::diagnostics::UiDiagnostics::new(
            if transition_all || latency.is_some() {
                32_768
            } else {
                4096
            },
        )
    });
    let window = window.with_ui_metrics(metrics).with_window_icon(
        iron_gallery::WINDOW_ICON_RGBA.to_vec(),
        iron_gallery::WINDOW_ICON_SIZE,
        iron_gallery::WINDOW_ICON_SIZE,
    )?;
    let (mut app, mut root) = iron_gallery::launch::shell(window, page.as_deref())?;
    root = root.with_saved_theme(saved.dark, saved.preset.as_deref());
    root = root.with_direction_and_locale(rtl, locale);
    root = root.with_glass_chrome(glass_chrome);
    // The navigation of the last run, kept in the user's data
    // folder. Probe runs neither restore nor save it: they measure from the
    // page they were given and leave the user's navigation alone.
    let probing = probe.is_some()
        || load_probe.is_some()
        || timer_probe.is_some()
        || transition
        || latency.is_some()
        || motion_pages.is_some();
    if !probing {
        root = root.with_saved_navigation(explicit_destination);
        app = app.with_saved_state("iron-gallery");
    }
    // A probe measures the window of always, unless the command line says so.
    let window_material = window_material.unwrap_or_else(|| {
        if probing {
            Default::default()
        } else {
            iron_gallery::launch::saved_material()
        }
    });
    app = app.with_window_material(window_material);
    if transition {
        transition_probe::install(root.probe_driver());
    }
    let mut motion_switch = None;
    if motion_pages.is_some() {
        let (a, switch) = motion_trace::install(app, root.probe_driver());
        app = a;
        motion_switch = Some(switch);
    }
    if let Some(path) = dev_state_path {
        root = root.with_dev_state(iron_gallery::dev_state::DevStateFile::new(path));
    }
    // The host theme follows the saved values (posted: applied when the loop runs).
    let host_dark = saved.dark;
    let host_preset = saved
        .preset
        .as_deref()
        .and_then(iron_engine_ui::design::presets::ThemePreset::find)
        .copied();
    if host_dark.is_some() || host_preset.is_some() {
        let _ = app.main_handle().post(move |ctx| {
            if let Some(dark) = host_dark {
                ctx.set_dark_mode(dark);
            }
            if let Some(p) = host_preset {
                ctx.set_seed_variant(p.seed, p.variant);
                ctx.set_contrast(p.contrast);
            }
        });
    }
    let telemetry = telemetry_enabled.then_some(telemetry);
    if let Some(t) = &telemetry {
        let cwd = std::env::current_dir()?;
        t.set_git_commit(telemetry_file::git_commit(&cwd).as_deref());
        let exe = std::env::current_exe().ok();
        let dir = telemetry_dir.unwrap_or_else(|| {
            let data = iron_engine_ui::platform::detect_family()
                .user_data_root(&|name| std::env::var_os(name));
            telemetry_file::default_dir(&cwd, exe.as_deref(), data.as_deref())
        });
        telemetry_file::write_on_finish(t, dir);
        (app, root) = iron_gallery::launch::with_telemetry(app, root, t);
    }
    let mcp_hooks = root.mcp_hooks();
    // The stress rebuild of tests recreates the demo every frame, with
    // its state kept (named signals), as an app rebuilds its view from its model.
    let driver = root.probe_driver();
    app = app.with_on_stress_rebuild(move |_| driver.rebuild_demo());
    // A link (on start, or handed over by a later run) goes
    // to the router, which reads it with its aliases and runs its guards.
    let links = root.router();
    app = app.with_on_open_url(move |_, uri| {
        let url = uri.to_string();
        if !iron_gallery::launch::open_link(&links, &url) {
            eprintln!("[iron-gallery] link without a known page: {url}");
        }
    });
    // (devtools feature) F12 / Ctrl+Shift+I open the inspector over the gallery.
    #[cfg(feature = "devtools")]
    let root = {
        let inspector = iron_engine_ui::devtools::Md3Inspector::new(root);
        match &diagnostics {
            Some(d) => inspector.with_diagnostics(d.clone()),
            None => inspector,
        }
    };
    if custom_title_bar {
        app = app.with_custom_title_bar(true);
        let mut framed = iron_engine_ui::core::widget::FlexContainer::col();
        framed.style = iron_engine_ui::css::flexbox::FlexDivStyle::col()
            .with_width(iron_engine_ui::css::values::CssValue::Percent(100.0))
            .with_height(iron_engine_ui::css::values::CssValue::Percent(100.0));
        framed.add_child(iron_engine_ui::prelude::Md3TitleBar::new(
            iron_gallery::launch::WINDOW_TITLE,
        ));
        let mut body = iron_engine_ui::core::widget::FlexContainer::col();
        body.style = iron_engine_ui::css::flexbox::FlexDivStyle::col().with_flex_grow(1.0);
        body.style.min_height = iron_engine_ui::css::values::CssValue::Dp(0.0);
        body.add_child(root);
        framed.add_child(body);
        app.set_root(framed);
    } else {
        app.set_root(root);
    }
    if mcp_stdio || mcp_http.is_some() {
        let config = iron_gallery::mcp_config(mcp_confirm)?;
        let token = config.token.clone();
        let audit = config.audit.clone();
        let handle = app.main_handle();
        app = iron_engine_ui::mcp::install(app, config, mcp_hooks);
        if mcp_stdio {
            // stdout carries the protocol from here on; messages go to stderr.
            let _ = iron_engine_ui::mcp::start_stdio(handle.clone());
            eprintln!("[iron-gallery] MCP on stdio");
        }
        if let Some(port) = mcp_http {
            let (addr, _) = iron_engine_ui::mcp::start_http(handle, port, token.clone(), audit)?;
            // The token goes to a file only the user
            // reads, in the gallery's data folder, and the log names the
            // file, never the token (`iron test` reads the file).
            let kept = match iron_engine_ui::mcp::deliver_token(iron_gallery::MCP_APP, &token) {
                Ok(delivery) => format!("token file: {}", delivery.place),
                Err(why) => format!("the token could not be saved ({why}), no client can sign in"),
            };
            eprintln!("[iron-gallery] MCP at http://{addr}/mcp; {kept}");
        }
    }
    if let Some(d) = &diagnostics {
        app = app.with_diagnostics(d.clone());
    }
    if let Some(n) = frames_in_flight {
        app = app.with_gpu_frame_policy(iron_gpu_wgpu::GpuFramePolicy {
            max_frames_in_flight: n,
            ..Default::default()
        })?;
    }
    let latency_report = match (latency, &diagnostics) {
        (Some(mut probe), Some(d)) => {
            probe.busy = latency_busy;
            Some(probe.start(d.clone(), app.main_handle()))
        }
        _ => None,
    };
    let report = match (&probe, &diagnostics) {
        (Some(probe), Some(d)) => Some(probe.start(d.clone(), app.main_handle())),
        _ => None,
    };
    let transition_report = match (transition, &diagnostics) {
        (true, Some(d)) => Some(transition_probe::TransitionProbe::start(
            d.clone(),
            app.main_handle(),
            transition_all,
        )),
        _ => None,
    };
    let motion_report = match (motion_switch, motion_pages) {
        (Some(switch), Some(pages)) => Some(motion_trace::start(app.main_handle(), switch, pages)),
        _ => None,
    };
    if let Some(timer_probe) = &timer_probe {
        timer_probe
            .start(&app.main_handle(), true)
            .map_err(|e| format!("--timer-probe: {e}"))?;
    }
    if let Some(load_probe) = &load_probe {
        load_probe
            .start(app.main_handle(), diagnostics.clone())
            .map_err(|e| format!("--load-probe: {e}"))?;
    }
    app.run()?;
    if mcp_http.is_some() {
        // Nothing of the session outlives it: the token file and the
        // temporary files `drop_files` made.
        let _ = iron_engine_ui::mcp::remove_token_file(iron_gallery::MCP_APP);
    }
    iron_engine_ui::mcp::cleanup_temp_files();
    if let Some(t) = &telemetry {
        t.finish("exit");
    }
    if let Some(timer_probe) = &timer_probe {
        finish_timer_probe(timer_probe)?;
    }
    if let Some(load_probe) = &load_probe {
        finish_load_probe(load_probe)?;
    }
    if let Some(report) = latency_report {
        report.finish()?;
        return Ok(());
    }
    if let Some(report) = motion_report {
        report.finish()?;
    }
    if let Some(report) = transition_report {
        report.finish()?;
    } else if let Some(report) = report {
        report.finish()?;
    } else if let Some(d) = diagnostics {
        println!(
            "Event receipt → CPU submit (not physical presentation): {:?}",
            d.latency_summary()
        );
    }
    Ok(())
}

/// Prints the load probe report and writes `target/load-probe.json`
/// (`load-probe-normal.json` with `--load-probe-normal`).
fn finish_load_probe(probe: &LoadProbe) -> Result<(), Box<dyn std::error::Error>> {
    let result = probe
        .result()
        .ok_or("the window was closed before the load probe ended")?;
    print!("{}", result.table());
    let json = result.to_json(&[
        ("environment", "\"native\"".to_owned()),
        ("platform", format!("\"{}\"", std::env::consts::OS)),
    ]);
    let dir = std::env::current_dir()?.join("target");
    std::fs::create_dir_all(&dir)?;
    let name = match probe.lane {
        iron_engine_ui::core::conductor::Priority::Urgent => "load-probe.json",
        iron_engine_ui::core::conductor::Priority::Normal => "load-probe-normal.json",
    };
    let name = match probe.ui_cost.as_micros() {
        0 => name.to_owned(),
        us => name.replace(".json", &format!("-ui{us}us.json")),
    };
    std::fs::write(dir.join(&name), &json)?;
    println!("Report written to target/{name}");
    if !result.passed() {
        return Err("the load probe measured no input or no result".into());
    }
    Ok(())
}

/// Prints the timer probe table, writes `target/timer-probe.json` and fails
/// when no timer fired or one fired before its deadline.
fn finish_timer_probe(probe: &TimerProbe) -> Result<(), Box<dyn std::error::Error>> {
    let result = probe
        .result()
        .ok_or("the window was closed before the timer probe ended")?;
    print!("{}", result.table());
    let platform = format!("\"{}\"", std::env::consts::OS);
    let json = result.to_json(&[
        ("environment", "\"native\"".to_owned()),
        ("platform", platform),
        ("wake_source", "\"wait_until\"".to_owned()),
    ]);
    let dir = std::env::current_dir()?.join("target");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("timer-probe.json"), &json)?;
    println!("Report written to target/timer-probe.json");
    if result.stats.early() > 0 {
        return Err(format!(
            "{} timers fired before their deadline",
            result.stats.early()
        )
        .into());
    }
    if result.stats.fires() == 0 {
        return Err("no timer fired".into());
    }
    Ok(())
}
