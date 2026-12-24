//! `read_metrics`, `diagnose` and `compare_metrics` through the protocol: what
//! an AI reads to find a problem, fix it and prove the fix.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::SecurityProfile;
use iron_engine_core::core::accessibility::{AccessibilityTree, SemanticAction};
use iron_engine_core::core::diagnostics::FrameCounters;
use iron_engine_core::core::telemetry::{TelemetryGpu, TelemetryRecorder};
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{AppHooks, McpConfig, McpError, McpHost, McpServer};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};

// The run's allocations are counted here.
#[cfg(not(target_arch = "wasm32"))]
#[global_allocator]
static ALLOCATOR: iron_platform_detect::alloc::CountingAllocator =
    iron_platform_detect::alloc::CountingAllocator;

/// The observer is one per process: one test at a time.
fn alone() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An app whose frames cost `solves` layout solves each.
#[derive(Default)]
struct App {
    counters: FrameCounters,
    solves: u64,
    telemetry: Option<TelemetryRecorder>,
}

impl App {
    fn draw(&mut self, frames: u64) {
        self.counters.submits += frames;
        self.counters.work.layout_solves += frames * self.solves;
    }
}

impl McpHost for App {
    fn dispatch_action(&mut self, _: &SemanticAction) -> bool {
        false
    }
    fn inject_key(&mut self, _: u32, _: bool) -> bool {
        false
    }
    fn inject_text(&mut self, _: String) -> bool {
        false
    }
    fn request_frame(&mut self) {}
    fn theme_json(&self) -> Json {
        Json::Null
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        Err(McpCaptureError::WindowCaptureUnavailable)
    }
    fn telemetry_json(&self) -> Option<String> {
        None
    }
    fn frame_counters(&self) -> Option<FrameCounters> {
        Some(self.counters)
    }
    fn telemetry_recorder(&self) -> Option<&TelemetryRecorder> {
        self.telemetry.as_ref()
    }
}

struct Client {
    server: McpServer,
    app: App,
}

impl Client {
    fn new() -> Result<Self, McpError> {
        let profile = SecurityProfile {
            mcp_allowed: true,
            ..SecurityProfile::default()
        };
        let config = McpConfig::development(&profile)?.with_rate_limit(None);
        let mut server = McpServer::new(config, AppHooks::default());
        server.set_baseline_dir(None);
        Ok(Self {
            server,
            app: App::default(),
        })
    }

    fn rpc(&mut self, method: &str, params: Json) -> Json {
        let text = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::Number(1.0)),
            ("method", Json::str(method)),
            ("params", params),
        ])
        .to_text();
        let reply = Rc::new(RefCell::new(String::new()));
        let to = reply.clone();
        self.server.handle_text(
            &mut self.app,
            &text,
            Box::new(move |r| *to.borrow_mut() = r),
        );
        // `measure` takes a frame per operation and round.
        for _ in 0..400 {
            if !reply.borrow().is_empty() {
                break;
            }
            self.server.on_frame(&AccessibilityTree::new());
            self.server.process_pending(&mut self.app);
        }
        let text = reply.borrow().clone();
        Json::parse(&text).unwrap_or(Json::Null)
    }

    /// The answer's text, and whether it is an error.
    fn call(&mut self, tool: &str, args: &[(&str, &str)]) -> (String, bool) {
        let args = args.iter().map(|(k, v)| (*k, Json::str(*v)));
        self.call_with(tool, Json::object(args))
    }

    fn call_with(&mut self, tool: &str, args: Json) -> (String, bool) {
        let reply = self.rpc(
            "tools/call",
            Json::object([("name", Json::str(tool)), ("arguments", args)]),
        );
        let result = reply.get("result");
        let text = result
            .and_then(|r| r.get("content"))
            .and_then(Json::as_array)
            .and_then(|c| c.first())
            .and_then(|c| c.get("text"))
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        let error = result
            .and_then(|r| r.get("isError"))
            .and_then(Json::as_bool)
            == Some(true);
        (text, error)
    }
}

/// The value of a metric's first point in the summary.
fn value(summary: &str, name: &str) -> Option<f64> {
    values(summary, name)?.first().copied()
}

/// The values of all the points of a metric in the summary.
fn values(summary: &str, name: &str) -> Option<Vec<f64>> {
    Json::parse(summary)
        .ok()?
        .get("metrics")?
        .as_array()?
        .iter()
        .find(|m| m.get("name").and_then(Json::as_str) == Some(name))?
        .get("points")?
        .as_array()?
        .iter()
        .map(|point| point.get("value")?.as_f64())
        .collect()
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the browser does not tell the process"
)]
fn the_metrics_tell_the_process_with_the_names_of_the_standard() -> Result<(), McpError> {
    let _alone = alone();
    let mut c = Client::new()?;
    // The system counts the time in ticks of up to 16 ms, each given whole to
    // the user or to the system: work until one is there.
    let started = std::time::Instant::now();
    let all = loop {
        let (all, error) = c.call("read_metrics", &[]);
        assert!(!error, "{all}");
        let times = values(&all, "process.cpu.time").unwrap_or_default();
        assert_eq!(times.len(), 2, "user and system: {all}");
        if times.iter().sum::<f64>() > 0.0 {
            break all;
        }
        assert!(started.elapsed().as_secs() < 10, "no time counted: {all}");
    };
    for name in ["process.memory.usage", "iron.app.executable.size"] {
        assert!(value(&all, name).is_some_and(|v| v > 0.0), "{name}: {all}");
    }
    assert!(
        value(&all, "iron.alloc.count").is_some_and(|v| v > 100.0),
        "{all}"
    );
    #[cfg(windows)]
    for name in [
        "iron.process.memory.private",
        "iron.process.memory.committed",
        "iron.process.cpu.cycles",
        "process.thread.count",
        "process.windows.handle.count",
        "process.paging.faults",
    ] {
        assert!(value(&all, name).is_some_and(|v| v > 0.0), "{name}: {all}");
    }
    // The second reading has the share since the first.
    let (some, _) = c.call("read_metrics", &[("filter", "process.cpu")]);
    assert!(value(&some, "process.cpu.utilization").is_some(), "{some}");
    assert!(value(&some, "process.memory.usage").is_none());
    assert!(c.call("read_metrics", &[("filter", "no.such")]).1);
    Ok(())
}

/// A host that cannot open the API asked for draws with another one.
#[test]
fn the_metrics_tell_which_graphics_api_draws() -> Result<(), McpError> {
    let _alone = alone();
    let mut c = Client::new()?;
    let recorder = TelemetryRecorder::new("app", "1");
    c.app.telemetry = Some(recorder.clone());
    assert!(c.call("read_metrics", &[("filter", "iron.gpu.device")]).1);
    recorder.set_gpu(TelemetryGpu {
        adapter: "Card".to_owned(),
        backend: "Direct3D 11".to_owned(),
        ..TelemetryGpu::default()
    });
    let (text, error) = c.call("read_metrics", &[("filter", "iron.gpu.device")]);
    assert!(
        !error && text.contains("Direct3D 11") && text.contains("Card"),
        "{text}"
    );
    Ok(())
}

#[test]
fn the_resource_and_the_tool_give_the_payload_of_the_protocol() -> Result<(), McpError> {
    let _alone = alone();
    let mut c = Client::new()?;
    let (tool, error) = c.call("read_metrics", &[("format", "otlp")]);
    assert!(!error);
    let reply = c.rpc(
        "resources/read",
        Json::object([("uri", Json::str("iron://ui/metrics"))]),
    );
    let resource = reply
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(Json::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("text"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned();
    for payload in [tool, resource] {
        let json = Json::parse(&payload).unwrap_or(Json::Null);
        let metrics = json
            .get("resourceMetrics")
            .and_then(Json::as_array)
            .and_then(|r| r.first())
            .and_then(|r| r.get("scopeMetrics"))
            .and_then(Json::as_array)
            .and_then(|s| s.first())
            .and_then(|s| s.get("metrics"))
            .and_then(Json::as_array)
            .map_or(0, <[Json]>::len);
        assert!(metrics > 0, "{payload}");
        assert!(payload.contains("\"telemetry.sdk.language\""), "{payload}");
    }
    Ok(())
}

/// The whole loop: measure, change, measure, be told.
#[test]
fn a_comparison_finds_the_version_that_does_more_work() -> Result<(), McpError> {
    let _alone = alone();
    let mut c = Client::new()?;
    assert!(
        c.call("compare_metrics", &[("action", "save"), ("name", "x")])
            .1,
        "nothing was started"
    );
    for (name, solves) in [("before", 4), ("after", 9), ("same", 4)] {
        c.app.solves = solves;
        c.call("compare_metrics", &[("action", "start")]);
        // Runs of different lengths compare: the cost is per frame.
        for frames in [10, 25, 40, 12] {
            c.app.draw(frames);
            let (said, error) = c.call("compare_metrics", &[("action", "save"), ("name", name)]);
            assert!(!error, "{said}");
        }
    }
    let metric = "iron.work{iron.work.kind=layout_solves} per frame";
    let row = |text: &str| -> Option<Json> {
        Json::parse(text)
            .ok()?
            .get("changes")?
            .as_array()?
            .iter()
            .find(|r| r.get("metric").and_then(Json::as_str) == Some(metric))
            .cloned()
    };
    let compare = |c: &mut Client, from: &str, to: &str| {
        c.call(
            "compare_metrics",
            &[("action", "compare"), ("baseline", from), ("candidate", to)],
        )
        .0
    };
    let worse = row(&compare(&mut c, "before", "after")).unwrap_or(Json::Null);
    let said = worse.to_text();
    for part in [
        "\"verdict\":\"regressed\"",
        "\"baseline\":4",
        "\"candidate\":9",
        "\"change_percent\":125",
    ] {
        assert!(said.contains(part), "{part} not in {said}");
    }
    let better = row(&compare(&mut c, "after", "before")).unwrap_or(Json::Null);
    assert!(better.to_text().contains("\"verdict\":\"improved\""));
    let same = compare(&mut c, "before", "same");
    assert!(row(&same).is_none(), "{same}");
    assert!(same.contains("\"confidence\":\"measured"), "{same}");
    // For a script: a regression is a failure.
    let strict = Json::object([
        ("action", Json::str("compare")),
        ("baseline", Json::str("before")),
        ("candidate", Json::str("after")),
        ("fail_on_regression", Json::Bool(true)),
    ]);
    assert!(c.call_with("compare_metrics", strict).1);
    assert!(
        !c.call(
            "compare_metrics",
            &[("action", "delete"), ("name", "after")]
        )
        .1
    );
    assert!(
        c.call(
            "compare_metrics",
            &[("action", "delete"), ("name", "after")]
        )
        .1
    );
    iron_engine_runtime::observe::global().set_enabled(false);
    Ok(())
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "no files in the browser")]
fn runs_outlive_the_server_on_disk_and_names_stay_in_the_folder() -> Result<(), McpError> {
    let _alone = alone();
    let dir = std::env::temp_dir().join(format!("iron-metric-runs-{}", std::process::id()));
    let mut c = Client::new()?;
    c.server.set_baseline_dir(Some(dir.clone()));
    c.call("compare_metrics", &[("action", "start")]);
    c.app.draw(3);
    let (said, error) = c.call("compare_metrics", &[("action", "save"), ("name", "v1")]);
    assert!(!error && said.contains("on disk"), "{said}");
    assert!(
        c.call("compare_metrics", &[("action", "save"), ("name", "../v1")])
            .1
    );
    // Another process, after a rebuild.
    let mut c = Client::new()?;
    c.server.set_baseline_dir(Some(dir.clone()));
    c.call("compare_metrics", &[("action", "start")]);
    c.app.draw(3);
    let (said, error) = c.call(
        "compare_metrics",
        &[("action", "compare"), ("baseline", "v1")],
    );
    assert!(!error && said.contains("\"baseline_runs\":1"), "{said}");
    assert!(said.contains("\"confidence\":\"low"), "{said}");
    iron_engine_runtime::observe::global().set_enabled(false);
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// A version measured once is what later ones are compared with.
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "no files in the browser")]
fn operations_are_measured_and_compared_with_the_last_reference() -> Result<(), McpError> {
    let _alone = alone();
    let dir = std::env::temp_dir().join(format!("iron-metric-refs-{}", std::process::id()));
    let mut c = Client::new()?;
    c.server.set_baseline_dir(Some(dir.clone()));
    assert!(
        c.call("compare_metrics", &[("action", "compare")]).1,
        "no reference yet"
    );
    let measure = |name: &str, reference: bool| {
        Json::object([
            ("action", Json::str("measure")),
            ("name", Json::str(name)),
            ("filter", Json::str("signals")),
            ("rounds", Json::Number(4.0)),
            ("reference", Json::Bool(reference)),
        ])
    };
    let (said, error) = c.call_with("compare_metrics", measure("0.5.0", true));
    assert!(!error, "{said}");
    for part in [
        "\"rounds\":4",
        "iron.operation.duration{iron.operation.name=signals.read_x1000}",
        "iron.operation.allocations{iron.operation.name=signals.write_x1000}",
        "0.5.0: 4 run(s) kept on disk",
    ] {
        assert!(said.contains(part), "{part} not in {said}");
    }
    // A reference only grows when asked to.
    let (said, error) = c.call_with("compare_metrics", measure("0.5.0", false));
    assert!(error && said.contains("is a reference"), "{said}");
    let (said, error) = c.call_with("compare_metrics", measure("now", false));
    assert!(!error, "{said}");
    let (sets, _) = c.call("compare_metrics", &[("action", "list")]);
    let build = if cfg!(debug_assertions) {
        "\"build\":\"debug\""
    } else {
        "\"build\":\"release\""
    };
    assert!(
        sets.contains("\"name\":\"0.5.0\"") && sets.contains(build),
        "{sets}"
    );
    let (said, error) = c.call(
        "compare_metrics",
        &[("action", "compare"), ("candidate", "now")],
    );
    assert!(!error && said.contains("\"baseline\":\"0.5.0\""), "{said}");
    let (said, error) = c.call(
        "compare_metrics",
        &[("action", "measure"), ("filter", "no such")],
    );
    assert!(error && said.contains("conductor.tell_x1000"), "{said}");
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn a_diagnosis_says_what_it_could_not_measure_and_points_at_the_source() -> Result<(), McpError> {
    let _alone = alone();
    let mut c = Client::new()?;
    iron_engine_runtime::observe::global().set_enabled(false);
    iron_engine_runtime::observe::global().reset();
    let (said, error) = c.call("diagnose", &[]);
    assert!(!error, "{said}");
    // Only the observer is off: the findings about frames stay valid.
    assert!(
        said.contains("the observer's jank") && said.contains("recording is off"),
        "{said}"
    );
    c.call("compare_metrics", &[("action", "start")]);
    // A frame of 90 ms, and allocations in every frame.
    iron_engine_runtime::observe::global().frame(iron_engine_runtime::observe::FrameRecord {
        start_ms: 0.0,
        end_ms: 90.0,
        cpu_layout_ms: 80.0,
        cpu_paint_ms: 5.0,
        cpu_tick_ms: 0.0,
        submit_ms: None,
        present_ms: None,
        cause: "input",
    });
    #[cfg(not(target_arch = "wasm32"))]
    for i in 0..30_000u32 {
        std::hint::black_box(Box::new(i));
    }
    c.app.draw(30);
    let (said, _) = c.call("diagnose", &[]);
    assert!(said.contains("\"id\":\"observe.jank\""), "{said}");
    assert!(said.contains("\"places\":[\"crates/"), "{said}");
    assert!(said.contains("\"verify\":\"assert_perf "), "{said}");
    #[cfg(not(target_arch = "wasm32"))]
    assert!(said.contains("\"id\":\"alloc.per_frame\""), "{said}");
    iron_engine_runtime::observe::global().set_enabled(false);
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the browser does not tell the process"
)]
fn budgets_take_what_the_system_counts() -> Result<(), McpError> {
    let _alone = alone();
    let mut c = Client::new()?;
    iron_engine_runtime::observe::global().set_enabled(true);
    let n = |v: f64| Json::Number(v);
    let (ok, error) = c.call_with(
        "assert_perf",
        Json::object([("max_threads", n(5000.0)), ("max_cache_mib", n(5000.0))]),
    );
    assert!(!error, "{ok}");
    #[cfg(windows)]
    {
        let (said, error) = c.call_with("assert_perf", Json::object([("max_private_mib", n(0.1))]));
        assert!(error && said.contains("max_private_mib"), "{said}");
    }
    let (said, error) = c.call_with(
        "assert_perf",
        Json::object([("max_allocs_per_frame", n(1.0))]),
    );
    assert!(error && said.contains("mark"), "{said}");
    iron_engine_runtime::observe::global().set_enabled(false);
    Ok(())
}
