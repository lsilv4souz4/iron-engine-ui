//! Tools of [`super::AUTOMATION_TOOLS`]: what automated tests
//! need to replace manual ones. A child module of `server`, like `dev` and
//! `tester`: every call already passed the lock.

use super::{LifecycleEvent, McpHost, McpServer, Pending, SystemChange};
use crate::json::Json;
use iron_platform::dialogs::MessageResponse;
use iron_platform::scripted_dialogs::{queue_dialog_answer, queued_dialog_answers, DialogAnswer};
use md3_design::motion::{self as motion, AnimationInfo};
use std::path::PathBuf;
use std::time::Duration;

/// Frames `clock advance` waits at most for animations to play the time.
const ADVANCE_FRAMES: u32 = 60 * 60;
/// Longest single `clock advance`.
const MAX_ADVANCE_MS: f64 = 10.0 * 60.0 * 1000.0;

impl McpServer {
    /// Runs a tool of [`super::AUTOMATION_TOOLS`]; `None` for any other tool.
    pub(super) fn run_automation(
        &mut self,
        host: &mut dyn McpHost,
        name: &str,
        args: &Json,
    ) -> Option<Result<String, String>> {
        Some(match name {
            "assert_perf" => self.assert_perf(args),
            "read_metrics" => self.read_metrics(host, args),
            "diagnose" => self.diagnose(host, args),
            "compare_metrics" => self.compare_metrics(host, args),
            "clock" => {
                // What this client froze, the end of its session thaws.
                let was_frozen = iron_engine_runtime::conductor::time_frozen();
                let result = clock(host, args);
                if result.is_ok() {
                    match args.get("action").and_then(Json::as_str) {
                        Some("freeze") if !was_frozen => {
                            self.state.froze_clock = Some(self.request_channel());
                        }
                        Some("resume") => self.state.froze_clock = None,
                        _ => {}
                    }
                }
                result
            }
            "set_system" => {
                let result = set_system(host, args);
                if let (true, Some(on)) = (
                    result.is_ok(),
                    args.get("stress_rebuild").and_then(Json::as_bool),
                ) {
                    self.state.stress_on = on.then(|| self.request_channel());
                }
                result
            }
            "lifecycle" => {
                let action = args
                    .get("action")
                    .and_then(Json::as_str)
                    .unwrap_or_default();
                let navigation = self.hooks.navigation_state.clone();
                match self.state.states.handle(action, args, navigation.as_ref()) {
                    Some(result) => {
                        if result.is_ok() && action == "restore_state" {
                            host.request_frame();
                        }
                        result
                    }
                    None => lifecycle(host, args),
                }
            }
            "dialog_answer" => dialog_answer(args),
            "windows" => self.windows(host, args),
            "animation_list" => animation_list(args),
            "animation_control" => match args.get("action").and_then(Json::as_str) {
                Some("seek") => animation_seek(host, args),
                Some("speed") => animation_speed(host, args),
                Some("pause") => animation_pause(host, args, true),
                Some("resume") => animation_pause(host, args, false),
                _ => Err("action must be \"seek\", \"speed\", \"pause\" or \"resume\"".to_owned()),
            },
            "read_platform_accessibility" => {
                if args.get("check").and_then(Json::as_bool) == Some(true) {
                    platform_check(host, args)
                } else {
                    host.platform_accessibility()
                        .ok_or_else(|| "this host has no platform accessibility bridge".to_owned())
                }
            }
            _ => return None,
        })
    }

    /// One frame of `clock advance`: answers once the animations played the
    /// advanced time, `None` to wait for another frame.
    pub(super) fn clock_check(
        &self,
        host: &mut dyn McpHost,
        pending: &Pending,
    ) -> Option<Result<String, String>> {
        if !host.animation_time_pending() {
            return Some(Ok(format!(
                "advanced; animations played it in {} frame(s)",
                pending.waited
            )));
        }
        (pending.waited >= ADVANCE_FRAMES)
            .then(|| Err("animations did not play the advanced time".to_owned()))
    }
}

/// `read_platform_accessibility` with `check`: what the screen reader
/// receives against what the widgets declared.
fn platform_check(host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
    let (checked, problems) = host
        .platform_accessibility_mismatches()
        .ok_or_else(|| "this host has no platform accessibility bridge".to_owned())?;
    let report = Json::object([
        ("checked", Json::Number(checked as f64)),
        ("clean", Json::Bool(problems.is_empty())),
        (
            "problems",
            Json::Array(problems.iter().cloned().map(Json::str).collect()),
        ),
    ])
    .to_text();
    if !problems.is_empty() && args.get("expect_clean").and_then(Json::as_bool) == Some(true) {
        return Err(format!(
            "{} difference(s) between the widgets and the screen reader: {report}",
            problems.len()
        ));
    }
    Ok(report)
}

/// Whether `args` is a `clock advance` (it waits for frames).
pub(super) fn is_clock_advance(name: &str, args: &Json) -> bool {
    name == "clock" && args.get("action").and_then(Json::as_str) == Some("advance")
}

fn animation_json(info: &AnimationInfo) -> Json {
    let labels = info.labels.iter().map(|(name, time)| {
        Json::object([
            ("name", Json::str(name.clone())),
            ("time", Json::Number(f64::from(*time))),
        ])
    });
    Json::object([
        ("id", Json::Number(info.id as f64)),
        ("name", Json::str(info.name.clone())),
        ("kind", Json::str(info.kind)),
        ("state", Json::str(info.state.name())),
        ("time", Json::Number(f64::from(info.time))),
        ("duration", Json::Number(f64::from(info.duration))),
        ("speed", Json::Number(f64::from(info.speed))),
        ("seekable", Json::Bool(info.seekable)),
        ("labels", Json::Array(labels.collect())),
    ])
}

fn animation_list(args: &Json) -> Result<String, String> {
    let finished = args
        .get("include_finished")
        .and_then(Json::as_bool)
        .unwrap_or(false);
    let list = motion::list_animations(finished);
    Ok(Json::object([
        (
            "global_speed",
            Json::Number(f64::from(motion::global_time_scale())),
        ),
        ("paused", Json::Bool(motion::animations_paused())),
        (
            "animations",
            Json::Array(list.iter().map(animation_json).collect()),
        ),
    ])
    .to_text())
}

/// The animation named by `id` or `name`; `None` when the call names none.
fn animation_target(args: &Json) -> Result<Option<AnimationInfo>, String> {
    let id = args.get("id").and_then(Json::as_f64);
    let name = args.get("name").and_then(Json::as_str);
    if id.is_none() && name.is_none() {
        return Ok(None);
    }
    motion::list_animations(true)
        .into_iter()
        .find(|a| match id {
            Some(id) => a.id as f64 == id,
            None => name == Some(a.name.as_str()),
        })
        .map(Some)
        .ok_or_else(|| "no animation with that id or name (see animation_list)".to_owned())
}

fn animation_seek(host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
    let info = animation_target(args)?.ok_or("id or name is required")?;
    if !info.seekable {
        return Err(format!("animation {} cannot be moved", info.id));
    }
    let moved = if let Some(label) = args.get("label").and_then(Json::as_str) {
        if !motion::seek_animation_label(info.id, label) {
            return Err(format!("no label {label:?} in animation {}", info.id));
        }
        format!("label {label}")
    } else {
        let time = match (
            args.get("time").and_then(Json::as_f64),
            args.get("progress").and_then(Json::as_f64),
        ) {
            (Some(time), _) => time as f32,
            (None, Some(progress)) => progress.clamp(0.0, 1.0) as f32 * info.duration,
            (None, None) => return Err("time, progress or label is required".to_owned()),
        };
        if !motion::seek_animation(info.id, time) {
            return Err(format!("time must be a number, not {time}"));
        }
        format!("{time} s")
    };
    host.request_frame();
    Ok(format!("animation {} moved to {moved}", info.id))
}

fn animation_speed(host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
    let scale = args
        .get("scale")
        .and_then(Json::as_f64)
        .filter(|s| s.is_finite() && *s >= 0.0)
        .ok_or("scale must be 0 or more")? as f32;
    let answer = match animation_target(args)? {
        Some(info) => {
            if !motion::set_animation_speed(info.id, scale) {
                return Err(format!("the speed of animation {} is fixed", info.id));
            }
            format!("animation {} at speed {scale}", info.id)
        }
        None => {
            motion::set_global_time_scale(scale);
            format!("global speed {scale}")
        }
    };
    host.request_frame();
    Ok(answer)
}

fn animation_pause(host: &mut dyn McpHost, args: &Json, paused: bool) -> Result<String, String> {
    let word = if paused { "paused" } else { "resumed" };
    let answer = match animation_target(args)? {
        Some(info) => {
            if !motion::set_animation_paused(info.id, paused) {
                return Err(format!("animation {} cannot be paused", info.id));
            }
            format!("animation {} {word}", info.id)
        }
        None => {
            if paused {
                motion::pause_all_animations();
            } else {
                motion::resume_all_animations();
            }
            format!("every animation {word}")
        }
    };
    host.request_frame();
    Ok(answer)
}

fn clock(host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
    match args
        .get("action")
        .and_then(Json::as_str)
        .unwrap_or("status")
    {
        "freeze" => {
            iron_engine_runtime::conductor::freeze_time();
            host.request_frame();
            Ok("clock frozen: animations and timers wait for clock advance".to_owned())
        }
        "advance" => {
            let ms = args
                .get("ms")
                .and_then(Json::as_f64)
                .filter(|ms| ms.is_finite() && *ms > 0.0 && *ms <= MAX_ADVANCE_MS)
                .ok_or("ms must be above 0 and at most 600000")?;
            let by = Duration::from_secs_f64(ms / 1000.0);
            iron_engine_runtime::conductor::advance_time(by);
            if iron_engine_runtime::conductor::time_frozen() && !host.advance_animations(by) {
                return Err("this host cannot play animation time".to_owned());
            }
            host.request_frame();
            Ok(format!("advanced {ms} ms"))
        }
        "resume" => {
            iron_engine_runtime::conductor::resume_time();
            host.request_frame();
            Ok("clock running".to_owned())
        }
        "status" => Ok(if iron_engine_runtime::conductor::time_frozen() {
            "clock frozen".to_owned()
        } else {
            "clock running".to_owned()
        }),
        other => Err(format!(
            "action must be freeze, advance, resume or status, not {other:?}"
        )),
    }
}

fn set_system(host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
    // A switch given as anything but true or false is a mistake to
    // name, not an absent key (`"stress_rebuild": "on"` fell into the generic
    // "give ..." answer).
    for key in [
        "high_contrast",
        "reduced_transparency",
        "animations",
        "stress_rebuild",
        "flat_damage",
        "settle_check",
    ] {
        if let Some(v) = args.get(key) {
            if v.as_bool().is_none() && !matches!(v, Json::Null) {
                return Err(format!("{key} must be true or false"));
            }
        }
    }
    let flag = |key: &str| args.get(key).and_then(Json::as_bool);
    let text_scale = match args.get("text_scale") {
        None | Some(Json::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|s| (0.5..=3.0).contains(s))
                .ok_or("text_scale must be 0.5 to 3")? as f32,
        ),
    };
    let scale = match args.get("scale") {
        None => None,
        Some(Json::Null) => Some(None),
        Some(v) => Some(Some(
            v.as_f64()
                .filter(|s| (0.5..=4.0).contains(s))
                .ok_or("scale must be 0.5 to 4, or null")? as f32,
        )),
    };
    // The reversed ones, and `unspecified` to give the screen back to
    // the sensor.
    let orientation = match args.get("orientation").and_then(Json::as_str) {
        None => None,
        Some(name) => Some(
            orientation_named(name).ok_or_else(|| {
                format!(
                    "orientation must be portrait, landscape, reverse_portrait, reverse_landscape or unspecified, not {name:?}"
                )
            })?,
        ),
    };
    let landscape = orientation.and_then(iron_platform::ScreenOrientation::is_landscape);
    let change = SystemChange {
        high_contrast: flag("high_contrast"),
        text_scale,
        reduced_transparency: flag("reduced_transparency"),
        animations: flag("animations"),
        scale,
        landscape,
        orientation,
    };
    // The app rebuilds its screen every frame while a script runs.
    let stress = flag("stress_rebuild");
    // Partial repaint on or off, to compare it with whole frames.
    let flat_damage = flag("flat_damage");
    // Each frame at rest is drawn again from scratch and compared.
    let settle_check = flag("settle_check");
    // An on-screen keyboard of this height (0 hides it).
    let keyboard = match args.get("keyboard_inset") {
        None | Some(Json::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|h| (0.0..=2000.0).contains(h))
                .ok_or("keyboard_inset must be 0 to 2000 dp")? as f32,
        ),
    };
    if change == SystemChange::default()
        && stress.is_none()
        && keyboard.is_none()
        && flat_damage.is_none()
        && settle_check.is_none()
    {
        return Err(
            "give high_contrast, text_scale, reduced_transparency, animations, scale, orientation, stress_rebuild, keyboard_inset, flat_damage or settle_check".to_owned(),
        );
    }
    let mut done = Vec::new();
    if change != SystemChange::default() {
        done.push(host.set_system(&change)?);
    }
    if let Some(on) = stress {
        done.push(host.set_stress_rebuild(on)?);
    }
    if let Some(height) = keyboard {
        done.push(host.set_keyboard_inset(height)?);
    }
    if let Some(on) = flat_damage {
        done.push(host.set_flat_damage(on)?);
    }
    if let Some(on) = settle_check {
        done.push(host.set_settle_check(on)?);
    }
    host.request_frame();
    Ok(done.join(", "))
}

fn lifecycle(host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
    let event = match args.get("action").and_then(Json::as_str) {
        Some("background") => LifecycleEvent::BackgroundAndBack,
        Some("memory_warning") => LifecycleEvent::MemoryWarning,
        Some("gpu_exhausted") => LifecycleEvent::GpuExhausted,
        Some("close") => LifecycleEvent::CloseRequested,
        _ => {
            return Err(
                "action must be background, memory_warning, gpu_exhausted, close, list_state, save_state, restore_state or diff_state".to_owned(),
            )
        }
    };
    let done = host.lifecycle(event)?;
    host.request_frame();
    Ok(done)
}

fn dialog_answer(args: &Json) -> Result<String, String> {
    if iron_platform_detect::enable_dialog_automation()
        == iron_platform_detect::DialogAutomation::NeedsRestart
    {
        return Err(super::DIALOG_AUTOMATION_RESTART.to_owned());
    }
    let paths = || -> Vec<PathBuf> {
        args.get("paths")
            .and_then(Json::as_array)
            .map(|p| {
                p.iter()
                    .filter_map(Json::as_str)
                    .map(PathBuf::from)
                    .collect()
            })
            .unwrap_or_default()
    };
    let answer = match args.get("kind").and_then(Json::as_str) {
        Some("open") => DialogAnswer::Open(paths().into_iter().next()),
        Some("save") => DialogAnswer::Save(paths().into_iter().next()),
        Some("pick") => DialogAnswer::Pick(paths()),
        Some("message") => DialogAnswer::Message(
            match args.get("button").and_then(Json::as_str).unwrap_or("ok") {
                "ok" => MessageResponse::Ok,
                "cancel" => MessageResponse::Cancel,
                "yes" => MessageResponse::Yes,
                "no" => MessageResponse::No,
                other => {
                    return Err(format!(
                        "button must be ok, cancel, yes or no, not {other:?}"
                    ))
                }
            },
        ),
        _ => return Err("kind must be open, save, pick or message".to_owned()),
    };
    queue_dialog_answer(answer);
    Ok(format!(
        "queued; {} answer(s) wait for dialogs",
        queued_dialog_answers()
    ))
}

/// The limits `assert_perf` takes, in the order it reports them.
const BUDGETS: [&str; 16] = [
    "max_frame_ms_p95",
    "max_frame_ms_max",
    "max_jank",
    "max_action_ms_p95",
    "max_rss_mib",
    "max_gpu_mib",
    "max_cpu_percent",
    "max_threads",
    "max_gpu_busy_percent",
    "max_private_mib",
    "max_gpu_dedicated_mib",
    "max_gpu_utilization_percent",
    "max_cache_mib",
    "max_rss_growth_mib",
    "max_allocs_per_frame",
    "max_frames_since_mark",
];

/// The first point of a measure between two points (`assert_perf` with
/// `mark: true`).
#[derive(Clone, Copy, Debug)]
pub(super) struct PerfMark {
    /// Resident memory of the process then, in bytes.
    rss_bytes: Option<u64>,
    /// Frames the observer had recorded then.
    frames: u64,
    /// Heap allocations made by then, where the app counts them.
    allocations: Option<u64>,
}

const MIB: f64 = 1024.0 * 1024.0;

impl McpServer {
    /// `assert_perf`: fails when the run so far breaks a budget. Also
    /// the CPU of the process, its threads, the GPU's busy share, and two
    /// measures between two points (`mark: true` is the first): the growth of
    /// memory and the frames drawn since, which is what a screen at rest must
    /// keep at zero. The answer says how many frames a percentile is made of.
    fn assert_perf(&mut self, args: &Json) -> Result<String, String> {
        let observer = iron_engine_runtime::observe::global();
        if !observer.is_enabled() {
            return Err(
                "recording is off: call observe_control with enabled: true (and reset: true) before the steps"
                    .to_owned(),
            );
        }
        let wants_mark = args.get("mark").and_then(Json::as_bool) == Some(true);
        // Memory is sampled now: the host samples it only now and then.
        if args.get("max_rss_mib").is_some()
            || args.get("max_rss_growth_mib").is_some()
            || wants_mark
        {
            let rss = iron_platform_detect::shared().process.resident_bytes();
            observer.sample_process(iron_engine_runtime::observe::now_ms(), None, rss, None);
        }
        let wants = |keys: &[&str]| keys.iter().any(|k| args.get(k).is_some());
        let process = &iron_platform_detect::shared().process;
        // Read only when asked: each costs a question to the system.
        let sample = wants(&["max_private_mib", "max_threads"]).then(|| process.sample());
        let gpu = wants(&["max_gpu_dedicated_mib", "max_gpu_utilization_percent"])
            .then(|| process.gpu_usage())
            .flatten();
        let s = observer.snapshot();
        let mib = |b: Option<u64>| b.map(|b| b as f64 / MIB);
        let mut checked = Vec::new();
        let mut broken = Vec::new();
        for key in BUDGETS {
            let Some(limit) = args.get(key).and_then(Json::as_f64) else {
                continue;
            };
            // The value, what it measures (for "no ... number recorded"),
            // how many decimals to show, and what it is made of.
            let (value, what, decimals, basis) = match key {
                "max_frame_ms_p95" => (
                    s.frame_ms.p95,
                    "frame",
                    1,
                    format!("p95 of {} frame(s)", s.frame_ms.count),
                ),
                "max_frame_ms_max" => (
                    s.frame_ms.max,
                    "frame",
                    1,
                    format!("slowest of {} frame(s)", s.frame_ms.count),
                ),
                "max_jank" => (
                    Some(s.jank_frames as f64),
                    "frame",
                    0,
                    format!("of {} frame(s)", s.frames),
                ),
                "max_action_ms_p95" => (
                    s.action_latency_ms.p95,
                    "action",
                    1,
                    format!("p95 of {} action(s)", s.action_latency_ms.count),
                ),
                "max_rss_mib" => (mib(s.rss_bytes), "memory", 1, String::new()),
                "max_gpu_mib" => (mib(s.gpu_memory_bytes), "gpu", 1, String::new()),
                "max_cpu_percent" => (
                    s.cpu_percent_of_one_core,
                    "cpu",
                    1,
                    "percent of one core".to_owned(),
                ),
                "max_threads" => (
                    s.threads
                        .or_else(|| sample.as_ref()?.threads)
                        .map(f64::from),
                    "threads",
                    0,
                    String::new(),
                ),
                "max_private_mib" => (
                    mib(sample.as_ref().and_then(|p| p.private_resident_bytes)),
                    "private memory",
                    1,
                    String::new(),
                ),
                "max_gpu_dedicated_mib" => (
                    mib(gpu.as_ref().and_then(|g| g.dedicated_bytes)),
                    "gpu memory of the process",
                    1,
                    String::new(),
                ),
                "max_gpu_utilization_percent" => (
                    gpu.as_ref().and_then(|g| g.utilization).map(|u| u * 100.0),
                    "gpu share (the first reading gives none)",
                    1,
                    "since the previous reading".to_owned(),
                ),
                "max_cache_mib" => (
                    mib(Some(
                        iron_engine_runtime::guardian::caches()
                            .iter()
                            .map(|c| c.usage.bytes)
                            .sum(),
                    )),
                    "cache",
                    1,
                    String::new(),
                ),
                "max_allocs_per_frame" => {
                    let now = iron_platform_detect::alloc::stats().map(|a| a.allocations);
                    let before = self.state.perf_mark;
                    let frames = before.map_or(0, |m| s.frames.saturating_sub(m.frames));
                    let made = before
                        .and_then(|m| m.allocations)
                        .zip(now)
                        .filter(|_| frames > 0)
                        .map(|(then, now)| now.saturating_sub(then) as f64 / frames as f64);
                    (
                        made,
                        "allocation (it needs a mark, frames since it and CountingAllocator)",
                        1,
                        format!("over {frames} frame(s) since the mark"),
                    )
                }
                "max_gpu_busy_percent" => (s.gpu_busy_percent, "gpu busy", 1, String::new()),
                "max_rss_growth_mib" => {
                    let Some(mark) = self.state.perf_mark else {
                        broken.push(format!(
                            "{key}: no mark: call assert_perf with mark: true at the first point"
                        ));
                        continue;
                    };
                    let grown = match (s.rss_bytes, mark.rss_bytes) {
                        (Some(now), Some(then)) => Some((now as f64 - then as f64) / MIB),
                        _ => None,
                    };
                    (grown, "memory", 1, "since the mark, MiB".to_owned())
                }
                _ => {
                    let Some(mark) = self.state.perf_mark else {
                        broken.push(format!(
                            "{key}: no mark: call assert_perf with mark: true at the first point"
                        ));
                        continue;
                    };
                    (
                        Some(s.frames.saturating_sub(mark.frames) as f64),
                        "frame",
                        0,
                        "drawn since the mark".to_owned(),
                    )
                }
            };
            let Some(value) = value else {
                broken.push(format!("{key}: no {what} number recorded"));
                continue;
            };
            let basis = if basis.is_empty() {
                String::new()
            } else {
                format!(" ({basis})")
            };
            checked.push(format!("{key} {value:.decimals$} <= {limit}{basis}"));
            if value > limit {
                broken.push(format!("{key}: {value:.decimals$} > {limit}{basis}"));
            }
        }
        let marked = wants_mark.then(|| {
            self.state.perf_owner = self.request_channel();
            self.state.perf_mark = Some(PerfMark {
                rss_bytes: s.rss_bytes,
                frames: s.frames,
                allocations: iron_platform_detect::alloc::stats().map(|a| a.allocations),
            });
            format!(
                "marked at {} frame(s) recorded, memory {}",
                s.frames,
                mib(s.rss_bytes).map_or_else(|| "unknown".to_owned(), |m| format!("{m:.1} MiB"))
            )
        });
        if checked.is_empty() && broken.is_empty() {
            return marked.ok_or_else(|| {
                format!("give at least one of {}, or mark: true", BUDGETS.join(", "))
            });
        }
        let marked = marked.map(|m| format!("; {m}")).unwrap_or_default();
        if broken.is_empty() {
            Ok(format!("within budget: {}{marked}", checked.join("; ")))
        } else {
            Err(format!("over budget: {}{marked}", broken.join("; ")))
        }
    }

    /// `windows`: the app's other native windows.
    pub(super) fn windows(
        &mut self,
        host: &mut dyn McpHost,
        args: &Json,
    ) -> Result<String, String> {
        use iron_engine_core::core::accessibility::SemanticAction;
        let action = args.get("action").and_then(Json::as_str).unwrap_or("list");
        if action == "list" {
            let list = host
                .secondary_windows()
                .into_iter()
                .map(|(id, title)| {
                    Json::object([
                        ("window", Json::Number(id as f64)),
                        ("title", Json::String(title)),
                    ])
                })
                .collect();
            return Ok(Json::Array(list).to_text());
        }
        let window = pick_window(host, args)?;
        if action == "close" {
            return if host.close_secondary(window) {
                Ok(format!("window {window} closed"))
            } else {
                Err(format!(
                    "window {window} did not close (gone, or its workspace kept it)"
                ))
            };
        }
        // As the title bar buttons.
        if action == "minimize" || action == "restore" {
            let minimized = action == "minimize";
            return if host.minimize_secondary(window, minimized) {
                Ok(format!(
                    "window {window} {}",
                    if minimized { "minimized" } else { "restored" }
                ))
            } else {
                Err(format!("no secondary window {window} to {action}"))
            };
        }
        let tree = host
            .secondary_tree(window)
            .ok_or_else(|| format!("no secondary window {window}"))?;
        if action == "tree" {
            return Ok(iron_engine_core::inspector::Snapshot::capture(&tree).to_text());
        }
        let node = match args.get("id").and_then(Json::as_u64) {
            Some(id) => tree
                .nodes
                .get(&iron_engine_core::core::widget::WidgetId(id))
                .ok_or_else(|| format!("no node {id} in window {window}"))?,
            None => {
                let label = args
                    .get("label")
                    .and_then(Json::as_str)
                    .ok_or("give id or label")?
                    .to_lowercase();
                let label_of = |n: &&iron_engine_core::core::accessibility::AccessibleNode| {
                    n.label.clone().unwrap_or_default().to_lowercase()
                };
                let exact: Vec<_> = tree
                    .nodes
                    .values()
                    .filter(|n| label_of(n) == label)
                    .collect();
                let found = if exact.is_empty() {
                    tree.nodes
                        .values()
                        .filter(|n| !label.is_empty() && label_of(n).contains(&label))
                        .collect()
                } else {
                    exact
                };
                match found.as_slice() {
                    [one] => *one,
                    [] => return Err(format!("no node labeled {label:?} in window {window}")),
                    many => return Err(format!("{} nodes labeled {label:?}; use id", many.len())),
                }
            }
        };
        let semantic = match action {
            "click" => SemanticAction::Click(node.id),
            "focus" => SemanticAction::Focus(node.id),
            other => {
                return Err(format!(
                    "action must be list, tree, click, focus, capture or close, not {other:?}"
                ))
            }
        };
        if host.secondary_action(window, &semantic) {
            host.request_frame();
            Ok(format!("{action} node {} in window {window}", node.id.0))
        } else {
            Err(format!(
                "node {} in window {window} refused {action}",
                node.id.0
            ))
        }
    }
}

/// The orientation `set_system` names.
fn orientation_named(name: &str) -> Option<iron_platform::ScreenOrientation> {
    use iron_platform::ScreenOrientation as O;
    Some(match name {
        "portrait" => O::Portrait,
        "landscape" => O::Landscape,
        "reverse_portrait" => O::ReversePortrait,
        "reverse_landscape" => O::ReverseLandscape,
        "unspecified" => O::Unspecified,
        _ => return None,
    })
}

/// The `window` of a `windows` call; without one, the app's only
/// secondary window.
pub(super) fn pick_window(host: &mut dyn McpHost, args: &Json) -> Result<u64, String> {
    if let Some(window) = args.get("window").and_then(Json::as_u64) {
        return Ok(window);
    }
    match host.secondary_windows().as_slice() {
        [(only, _)] => Ok(*only),
        [] => Err("the app has no secondary window open".to_owned()),
        many => Err(format!(
            "{} secondary windows are open: give window (see action list)",
            many.len()
        )),
    }
}

/// Distinct colors of an RGBA image, counted up to `limit`.
pub(super) fn distinct_colors(rgba: &[u8], limit: usize) -> usize {
    let mut seen = std::collections::HashSet::new();
    let (pixels, _) = rgba.as_chunks::<4>();
    for [r, g, b, _] in pixels {
        seen.insert([*r, *g, *b]);
        if seen.len() >= limit {
            break;
        }
    }
    seen.len()
}
