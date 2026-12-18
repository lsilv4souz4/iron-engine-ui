//! Tools for automated tests that replace manual ones: a
//! controllable clock, system situations, the life cycle, scripted native
//! dialogs and the platform accessibility tree. Its own binary: the clock
//! control is process-wide.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::security::SecurityProfile;
use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibilityTree, AccessibleNode};
use iron_engine_core::core::widget::WidgetId;
use iron_engine_core::layout::engine::LayoutRect;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{AppHooks, LifecycleEvent, McpConfig, McpError, McpHost, McpServer, SystemChange};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// Tests that freeze the process clock run one at a time.
static CLOCK_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn clock_lock() -> std::sync::MutexGuard<'static, ()> {
    CLOCK_TESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Default)]
struct FakeHost {
    log: Vec<String>,
    /// Frames of animation time still to play.
    pending_frames: u32,
    frame_requests: u32,
    platform_tree: Option<String>,
    /// Frames until a requested frame capture is ready (`None`: not asked).
    capture_in: Option<u32>,
    /// Actions delivered to secondary windows.
    secondary_actions: Vec<String>,
    stress: Option<bool>,
    keyboard: Option<f32>,
    flat_damage: Option<bool>,
    /// Secondary window 42 can be copied through the GPU.
    secondary_gpu: bool,
    /// Frames until its copy is ready (`None`: not asked).
    secondary_in: Option<u32>,
    /// Secondary window 42 is minimized.
    secondary_minimized: bool,
}

impl McpHost for FakeHost {
    fn dispatch_action(
        &mut self,
        _: &iron_engine_core::core::accessibility::SemanticAction,
    ) -> bool {
        true
    }
    fn inject_key(&mut self, _: u32, _: bool) -> bool {
        true
    }
    fn inject_text(&mut self, _: String) -> bool {
        true
    }
    fn request_frame(&mut self) {
        self.frame_requests += 1;
    }
    fn theme_json(&self) -> Json {
        Json::Null
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        Err(McpCaptureError::failed("no capture"))
    }
    fn telemetry_json(&self) -> Option<String> {
        None
    }
    fn advance_animations(&mut self, by: Duration) -> bool {
        self.log.push(format!("advance {}ms", by.as_millis()));
        self.pending_frames = (by.as_secs_f32() * 60.0).ceil() as u32;
        true
    }
    fn animation_time_pending(&self) -> bool {
        self.pending_frames > 0
    }
    fn set_system(&mut self, change: &SystemChange) -> Result<String, String> {
        self.log.push(format!("{change:?}"));
        Ok("changed".to_owned())
    }
    fn lifecycle(&mut self, event: LifecycleEvent) -> Result<String, String> {
        self.log.push(format!("{event:?}"));
        Ok(format!("{event:?} done"))
    }
    fn platform_accessibility(&mut self) -> Option<String> {
        self.platform_tree.clone()
    }
    fn set_input_recording(&mut self, _on: bool) -> bool {
        true
    }
    fn secondary_windows(&self) -> Vec<(u64, String)> {
        vec![(42, "Properties".to_owned())]
    }
    fn secondary_tree(&self, window: u64) -> Option<AccessibilityTree> {
        (window == 42).then(|| {
            let mut t = AccessibilityTree::new();
            t.insert_node(
                AccessibleNode::new(
                    WidgetId(500),
                    AccessibilityRole::Window,
                    LayoutRect::new(0.0, 0.0, 200.0, 100.0),
                ),
                None,
            );
            t.insert_node(
                AccessibleNode::new(
                    WidgetId(501),
                    AccessibilityRole::Button,
                    LayoutRect::new(0.0, 0.0, 80.0, 40.0),
                )
                .with_label("Apply"),
                Some(WidgetId(500)),
            );
            t
        })
    }
    fn secondary_action(
        &mut self,
        window: u64,
        action: &iron_engine_core::core::accessibility::SemanticAction,
    ) -> bool {
        self.secondary_actions.push(format!("{window} {action:?}"));
        true
    }
    /// The system's window capture of a desktop that is not composited:
    /// black.
    fn capture_secondary_rgba(
        &mut self,
        _window: u64,
    ) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        Ok((2, 1, vec![0, 0, 0, 255, 0, 0, 0, 255]))
    }
    fn request_secondary_capture(&mut self, window: u64) -> bool {
        if window != 42 || !self.secondary_gpu {
            return false;
        }
        self.secondary_in = Some(3);
        true
    }
    fn take_secondary_capture(
        &mut self,
        _window: u64,
    ) -> Option<Result<iron_mcp::server::FrameImage, McpCaptureError>> {
        match self.secondary_in {
            Some(0) => {
                self.secondary_in = None;
                Some(Ok((2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255])))
            }
            Some(n) => {
                self.secondary_in = Some(n - 1);
                None
            }
            None => None,
        }
    }
    fn minimize_secondary(&mut self, window: u64, minimized: bool) -> bool {
        if window != 42 {
            return false;
        }
        self.secondary_minimized = minimized;
        true
    }
    fn set_stress_rebuild(&mut self, on: bool) -> Result<String, String> {
        self.stress = Some(on);
        Ok(format!("stress_rebuild={on}"))
    }
    fn set_flat_damage(&mut self, on: bool) -> Result<String, String> {
        self.flat_damage = Some(on);
        Ok(format!("flat_damage={on}"))
    }
    fn set_keyboard_inset(&mut self, height: f32) -> Result<String, String> {
        self.keyboard = Some(height);
        Ok(format!("keyboard_inset={height}"))
    }
    fn request_frame_capture(&mut self) -> bool {
        self.capture_in = Some(3);
        true
    }
    fn take_frame_capture(
        &mut self,
    ) -> Option<Result<iron_mcp::server::FrameImage, McpCaptureError>> {
        match self.capture_in {
            Some(0) => {
                self.capture_in = None;
                // 2x1: red, then blue.
                Some(Ok((2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255])))
            }
            Some(n) => {
                self.capture_in = Some(n - 1);
                None
            }
            None => None,
        }
    }
}

/// Every server drains the process-wide record of used dialog answers into
/// its own audit log, so the tests of this binary take turns.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Client {
    _turn: std::sync::MutexGuard<'static, ()>,
    server: McpServer,
    host: FakeHost,
    tree: AccessibilityTree,
    replies: Rc<RefCell<Vec<String>>>,
}

impl Client {
    fn new() -> Result<Self, McpError> {
        let profile = SecurityProfile {
            mcp_allowed: true,
            ..SecurityProfile::default()
        };
        let config = McpConfig::development(&profile)?.with_rate_limit(None);
        let mut tree = AccessibilityTree::new();
        tree.insert_node(
            AccessibleNode::new(
                WidgetId(1),
                AccessibilityRole::Window,
                LayoutRect::new(0.0, 0.0, 400.0, 300.0),
            ),
            None,
        );
        Ok(Self {
            _turn: SERIAL
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            server: McpServer::new(config, AppHooks::default()),
            host: FakeHost::default(),
            tree,
            replies: Rc::default(),
        })
    }
    /// Sends a call and runs frames (each plays one frame of animation
    /// time) until it answers; returns the reply and the frames it took.
    fn call(&mut self, tool: &str, args: Json) -> (Json, usize) {
        let text = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::Number(1.0)),
            ("method", Json::str("tools/call")),
            (
                "params",
                Json::object([("name", Json::str(tool)), ("arguments", args)]),
            ),
        ])
        .to_text();
        let replies = self.replies.clone();
        self.server.handle_text(
            &mut self.host,
            &text,
            Box::new(move |r| replies.borrow_mut().push(r)),
        );
        let mut frames = 0;
        while self.replies.borrow().is_empty() && frames < 500 {
            self.host.pending_frames = self.host.pending_frames.saturating_sub(1);
            self.server.on_frame(&self.tree);
            self.server.process_pending(&mut self.host);
            frames += 1;
        }
        let reply = self.replies.borrow_mut().pop().unwrap_or_default();
        (Json::parse(&reply).unwrap_or(Json::Null), frames)
    }
}

fn text(reply: &Json) -> String {
    reply
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_array)
        .and_then(|c| c.iter().find_map(|c| c.get("text").and_then(Json::as_str)))
        .unwrap_or_default()
        .to_owned()
}

fn is_error(reply: &Json) -> bool {
    reply
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(Json::as_bool)
        .unwrap_or(true)
}

fn args(pairs: &[(&str, Json)]) -> Json {
    Json::object(pairs.iter().cloned())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "the test sleeps; wasm32 cannot block"
)]
fn the_clock_freezes_advances_with_animations_and_resumes() -> Result<(), McpError> {
    let _clock = clock_lock();
    let mut c = Client::new()?;
    let (r, _) = c.call("clock", args(&[("action", Json::str("freeze"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(iron_engine_runtime::conductor::time_frozen());
    let before = iron_engine_core::time::Instant::now();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(iron_engine_core::time::Instant::now(), before, "frozen");
    // 500 ms = 30 frames of animation; the answer waits for them.
    let (r, frames) = c.call(
        "clock",
        args(&[
            ("action", Json::str("advance")),
            ("ms", Json::Number(500.0)),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert!(frames >= 30, "{frames}");
    assert_eq!(c.host.log, ["advance 500ms"]);
    assert_eq!(
        iron_engine_core::time::Instant::now(),
        before + Duration::from_millis(500)
    );
    let (r, _) = c.call("clock", args(&[("action", Json::str("status"))]));
    assert!(text(&r).contains("frozen"), "{}", text(&r));
    let (r, _) = c.call("clock", args(&[("action", Json::str("resume"))]));
    assert!(!is_error(&r));
    assert!(!iron_engine_runtime::conductor::time_frozen());
    let (r, _) = c.call(
        "clock",
        args(&[("action", Json::str("advance")), ("ms", Json::Number(-1.0))]),
    );
    assert!(is_error(&r));
    Ok(())
}

#[test]
fn system_situations_lifecycle_and_platform_tree() -> Result<(), McpError> {
    let mut c = Client::new()?;
    let (r, _) = c.call(
        "set_system",
        args(&[
            ("high_contrast", Json::Bool(true)),
            ("text_scale", Json::Number(1.5)),
            ("scale", Json::Null),
            ("orientation", Json::str("landscape")),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(
        c.host.log.pop(),
        Some(format!(
            "{:?}",
            SystemChange {
                high_contrast: Some(true),
                text_scale: Some(1.5),
                reduced_transparency: None,
                animations: None,
                scale: Some(None),
                landscape: Some(true),
                orientation: Some(iron_platform::ScreenOrientation::Landscape),
            }
        ))
    );
    let (r, _) = c.call("set_system", args(&[("text_scale", Json::Number(9.0))]));
    assert!(is_error(&r));
    let (r, _) = c.call("set_system", Json::Null);
    assert!(is_error(&r));
    let (r, _) = c.call("lifecycle", args(&[("action", Json::str("background"))]));
    assert!(!is_error(&r));
    let (r, _) = c.call(
        "lifecycle",
        args(&[("action", Json::str("memory_warning"))]),
    );
    assert!(!is_error(&r));
    let (r, _) = c.call("lifecycle", args(&[("action", Json::str("gpu_exhausted"))]));
    assert!(!is_error(&r));
    assert_eq!(
        c.host.log,
        ["BackgroundAndBack", "MemoryWarning", "GpuExhausted"]
    );
    let (r, _) = c.call("read_platform_accessibility", Json::Null);
    assert!(is_error(&r));
    c.host.platform_tree = Some("#1 Window\n#2 Button \"Save\" [click, focus]\n".to_owned());
    let (r, _) = c.call("read_platform_accessibility", Json::Null);
    assert!(text(&r).contains("Button \"Save\""));
    Ok(())
}

#[test]
fn dialog_answers_queue_for_the_next_native_dialogs() -> Result<(), McpError> {
    use iron_platform::dialogs::{FileDialogRequest, MessageResponse};
    use iron_platform::scripted_dialogs::{
        clear_dialog_answers, queued_dialog_answers, DialogAnswer,
    };
    clear_dialog_answers();
    let mut c = Client::new()?;
    let (r, _) = c.call(
        "dialog_answer",
        args(&[
            ("kind", Json::str("open")),
            ("paths", Json::Array(vec![Json::str("C:/img/a.png")])),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    c.call(
        "dialog_answer",
        args(&[("kind", Json::str("message")), ("button", Json::str("no"))]),
    );
    c.call(
        "dialog_answer",
        args(&[("kind", Json::str("save")), ("paths", Json::Array(vec![]))]),
    );
    assert_eq!(queued_dialog_answers(), 3);
    let (r, _) = c.call("dialog_answer", args(&[("kind", Json::str("print"))]));
    assert!(is_error(&r));
    // The platform's dialogs take them (no window shows).
    let dialogs = &iron_platform_detect::shared().dialogs;
    assert_eq!(
        dialogs
            .open_file(&FileDialogRequest::default())
            .ok()
            .flatten(),
        Some(std::path::PathBuf::from("C:/img/a.png"))
    );
    assert_eq!(
        dialogs
            .save_file(&FileDialogRequest::default())
            .ok()
            .flatten(),
        None
    );
    assert_eq!(
        dialogs.message(&Default::default()).ok(),
        Some(MessageResponse::No)
    );
    assert_eq!(queued_dialog_answers(), 0);
    // The next request writes every use of an answer to the audit log.
    c.call("dialog_answer", args(&[("kind", Json::str("print"))]));
    let audited: Vec<String> = c
        .server
        .config()
        .audit
        .entries()
        .into_iter()
        .map(|e| e.subject)
        .filter(|s| s.starts_with("dialog answer"))
        .collect();
    assert_eq!(audited.len(), 3, "{audited:?}");
    assert!(audited[0].contains("open"), "{audited:?}");
    assert!(iron_platform::scripted_dialogs::take_consumed_answers().is_empty());
    assert!(!c.server.needs_restart_for_dialog_automation());
    let _ = DialogAnswer::Pick(Vec::new());
    Ok(())
}

#[test]
fn a_long_press_is_recorded_with_its_duration() -> Result<(), McpError> {
    let _clock = clock_lock();
    use iron_engine_core::core::user_input::{UserInput, UserTouch};
    let mut c = Client::new()?;
    let (r, _) = c.call("record", args(&[("action", Json::str("start"))]));
    assert!(!is_error(&r), "{}", text(&r));
    iron_engine_runtime::conductor::freeze_time();
    let touch = |phase| UserInput::Touch {
        finger: 1,
        phase,
        x: 50.0,
        y: 60.0,
    };
    c.server.record_user_input(&touch(UserTouch::Down));
    iron_engine_runtime::conductor::advance_time(Duration::from_millis(800));
    c.server.record_user_input(&touch(UserTouch::Up));
    // A short tap stays a tap.
    c.server.record_user_input(&touch(UserTouch::Down));
    iron_engine_runtime::conductor::advance_time(Duration::from_millis(100));
    c.server.record_user_input(&touch(UserTouch::Up));
    // A mouse button held down too.
    c.server.record_user_input(&UserInput::PointerButton {
        pressed: true,
        button: 0,
        x: 10.0,
        y: 10.0,
    });
    iron_engine_runtime::conductor::advance_time(Duration::from_millis(600));
    c.server.record_user_input(&UserInput::PointerButton {
        pressed: false,
        button: 0,
        x: 10.0,
        y: 10.0,
    });
    iron_engine_runtime::conductor::resume_time();
    let (r, _) = c.call("record", args(&[("action", Json::str("stop"))]));
    let out = Json::parse(&text(&r)).unwrap_or(Json::Null);
    let steps: Vec<String> = out
        .get("steps")
        .and_then(Json::as_array)
        .map(<[Json]>::to_vec)
        .unwrap_or_default()
        .iter()
        .map(|s| {
            let a = s.get("arguments").cloned().unwrap_or(Json::Null);
            let what = a
                .get("gesture")
                .or_else(|| a.get("action"))
                .and_then(Json::as_str)
                .unwrap_or("tap")
                .to_owned();
            let ms = a
                .get("ms")
                .and_then(Json::as_f64)
                .map(|m| format!(" {m}"))
                .unwrap_or_default();
            format!(
                "{} {what}{ms}",
                s.get("tool").and_then(Json::as_str).unwrap_or_default()
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            "touch down",
            "clock advance 800",
            "touch up",
            "touch tap",
            "pointer press",
            "clock advance 600",
            "pointer release",
        ],
        "{out:?}"
    );
    Ok(())
}

#[test]
fn captures_come_from_the_gpu_frame_where_the_window_cannot_be_captured() -> Result<(), McpError> {
    let mut c = Client::new()?;
    c.server.set_baseline_dir(None);
    let (r, frames) = c.call(
        "read_pixel",
        args(&[("x", Json::Number(1.0)), ("y", Json::Number(0.0))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("#0000ffff"), "{}", text(&r));
    assert!(frames >= 3, "{frames}");
    let (r, _) = c.call(
        "capture_screenshot",
        args(&[("baseline", Json::str("gpu"))]),
    );
    assert!(!is_error(&r), "{r:?}");
    let (r, _) = c.call("capture_compare", args(&[("baseline", Json::str("gpu"))]));
    assert!(!is_error(&r), "{}", text(&r));
    Ok(())
}

#[test]
fn secondary_windows_are_listed_read_and_driven() -> Result<(), McpError> {
    let mut c = Client::new()?;
    let (r, _) = c.call("windows", args(&[("action", Json::str("list"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(
        text(&r).contains("Properties") && text(&r).contains("42"),
        "{}",
        text(&r)
    );
    let (r, _) = c.call(
        "windows",
        args(&[
            ("action", Json::str("tree")),
            ("window", Json::Number(42.0)),
        ]),
    );
    assert!(text(&r).contains("Apply"), "{}", text(&r));
    let (r, _) = c.call(
        "windows",
        args(&[
            ("action", Json::str("click")),
            ("window", Json::Number(42.0)),
            ("label", Json::str("apply")),
        ]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.host.secondary_actions, ["42 Click(WidgetId(501))"]);
    let (r, _) = c.call(
        "windows",
        args(&[("action", Json::str("tree")), ("window", Json::Number(7.0))]),
    );
    assert!(is_error(&r));
    let (r, _) = c.call(
        "windows",
        args(&[
            ("action", Json::str("focus")),
            ("window", Json::Number(42.0)),
            ("label", Json::str("nothing")),
        ]),
    );
    assert!(is_error(&r));
    Ok(())
}

/// A secondary window is captured from its next frame copied
/// through the GPU, so a desktop that is not composited (where the
/// system's window capture is black) still shows what was drawn; `from`
/// picks one of the two.
#[test]
fn a_secondary_window_is_captured_through_the_gpu() -> Result<(), McpError> {
    let mut c = Client::new()?;
    c.host.secondary_gpu = true;
    let capture = |from: Option<&str>| {
        let mut a = vec![
            ("action", Json::str("capture")),
            ("expect_drawn", Json::Bool(true)),
        ];
        if let Some(from) = from {
            a.push(("from", Json::str(from)));
        }
        args(&a)
    };
    let (r, frames) = c.call("windows", capture(None));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(text(&r).contains("copied through the GPU"), "{}", text(&r));
    assert!(frames >= 3, "it waited for the copy: {frames} frames");
    let (r, _) = c.call("windows", capture(Some("gpu")));
    assert!(!is_error(&r), "{}", text(&r));
    // The system's window capture, asked for, is the black one.
    let (r, _) = c.call("windows", capture(Some("window")));
    assert!(is_error(&r));
    assert!(text(&r).contains("one color only"), "{}", text(&r));

    // A window whose frames cannot be copied: the window capture, unless
    // the copy was asked for.
    c.host.secondary_gpu = false;
    let (r, _) = c.call("windows", capture(None));
    assert!(text(&r).contains("one color only"), "{}", text(&r));
    let (r, _) = c.call("windows", capture(Some("gpu")));
    assert!(is_error(&r));
    assert!(
        text(&r).contains("cannot be copied through the GPU"),
        "{}",
        text(&r)
    );
    let (r, _) = c.call("windows", capture(Some("screen")));
    assert!(is_error(&r));
    Ok(())
}

/// `windows` minimizes and restores a secondary window, as its
/// title bar buttons do (the gallery script captures it minimized).
#[test]
fn a_secondary_window_is_minimized_and_restored() -> Result<(), McpError> {
    let mut c = Client::new()?;
    let (r, _) = c.call("windows", args(&[("action", Json::str("minimize"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(c.host.secondary_minimized);
    assert!(text(&r).contains("window 42 minimized"), "{}", text(&r));
    let (r, _) = c.call("windows", args(&[("action", Json::str("restore"))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(!c.host.secondary_minimized);
    let (r, _) = c.call(
        "windows",
        args(&[
            ("action", Json::str("minimize")),
            ("window", Json::Number(7.0)),
        ]),
    );
    assert!(is_error(&r));
    Ok(())
}

#[test]
fn stress_rebuild_is_switched_through_set_system() -> Result<(), McpError> {
    let mut c = Client::new()?;
    let (r, _) = c.call("set_system", args(&[("stress_rebuild", Json::Bool(true))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.host.stress, Some(true));
    let (r, _) = c.call("set_system", args(&[("stress_rebuild", Json::Bool(false))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.host.stress, Some(false));
    // A switch that is not true or false is named, not "give ...".
    let (r, _) = c.call("set_system", args(&[("stress_rebuild", Json::str("on"))]));
    assert!(is_error(&r));
    assert!(
        text(&r).contains("stress_rebuild must be a boolean"),
        "{}",
        text(&r)
    );
    Ok(())
}

#[test]
fn the_keyboard_is_set_through_set_system() -> Result<(), McpError> {
    let mut c = Client::new()?;
    let (r, _) = c.call(
        "set_system",
        args(&[("keyboard_inset", Json::Number(300.0))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.host.keyboard, Some(300.0));
    let (r, _) = c.call(
        "set_system",
        args(&[("keyboard_inset", Json::Number(-1.0))]),
    );
    assert!(is_error(&r), "a negative height is refused");
    let (r, _) = c.call("set_system", args(&[("keyboard_inset", Json::Number(0.0))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.host.keyboard, Some(0.0));
    Ok(())
}

/// `set_system orientation` also asks for the
/// reversed orientations and gives the screen back to the sensor.
#[test]
fn set_system_orientation_takes_every_mode() -> Result<(), McpError> {
    use iron_platform::ScreenOrientation as O;
    let mut c = Client::new()?;
    for (name, mode, landscape) in [
        ("reverse_landscape", O::ReverseLandscape, Some(true)),
        ("reverse_portrait", O::ReversePortrait, Some(false)),
        ("unspecified", O::Unspecified, None),
    ] {
        let (r, _) = c.call("set_system", args(&[("orientation", Json::str(name))]));
        assert!(!is_error(&r), "{}", text(&r));
        assert_eq!(
            c.host.log.pop(),
            Some(format!(
                "{:?}",
                SystemChange {
                    landscape,
                    orientation: Some(mode),
                    ..SystemChange::default()
                }
            ))
        );
    }
    let (r, _) = c.call(
        "set_system",
        args(&[("orientation", Json::str("sideways"))]),
    );
    assert!(is_error(&r));
    assert!(text(&r).contains("unspecified"), "{}", text(&r));
    Ok(())
}

#[test]
fn partial_repaint_is_switched_through_set_system() -> Result<(), McpError> {
    let mut c = Client::new()?;
    let (r, _) = c.call("set_system", args(&[("flat_damage", Json::Bool(true))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.host.flat_damage, Some(true));
    let (r, _) = c.call("set_system", args(&[("flat_damage", Json::Bool(false))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(c.host.flat_damage, Some(false));
    let (r, _) = c.call("set_system", args(&[("flat_damage", Json::str("on"))]));
    assert!(is_error(&r));
    assert!(
        text(&r).contains("flat_damage must be a boolean"),
        "{}",
        text(&r)
    );
    Ok(())
}

fn field(reply: &Json) -> Json {
    Json::parse(&text(reply)).unwrap_or(Json::Null)
}

#[test]
fn animations_are_listed_moved_and_paused_through_the_tools() -> Result<(), McpError> {
    use iron_components::widgets::animate::{MotionScope, MotionValue};
    use md3_design::motion::{At, Ease, Timeline};
    let _clock = clock_lock();
    let mut c = Client::new()?;
    let value = MotionValue::new(0.0f32);
    let scope = MotionScope::new();
    let mut line = Timeline::new().with_paused(true).with(
        value
            .from_to(0.0, 100.0)
            .with_duration(2.0)
            .with_ease(Ease::linear()),
        At::End,
    );
    line.label("end", At::End);
    scope.add_named("timeline", line);
    scope.tick(1.0 / 60.0);

    let (r, _) = c.call("animation_list", args(&[]));
    assert!(!is_error(&r), "{}", text(&r));
    let list = field(&r);
    let all = list
        .get("animations")
        .and_then(Json::as_array)
        .map(<[Json]>::to_vec)
        .unwrap_or_default();
    assert_eq!(all.len(), 1, "{}", text(&r));
    assert_eq!(all[0].get("name").and_then(Json::as_str), Some("timeline"));
    assert_eq!(all[0].get("state").and_then(Json::as_str), Some("paused"));
    assert_eq!(list.get("global_speed").and_then(Json::as_f64), Some(1.0));

    let by_name = || Json::str("timeline");
    let (r, _) = c.call(
        "animation_seek",
        args(&[("name", by_name()), ("time", Json::Number(0.5))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(value.get(), 25.0);
    let (r, _) = c.call(
        "animation_seek",
        args(&[("name", by_name()), ("progress", Json::Number(0.5))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(value.get(), 50.0);
    let (r, _) = c.call(
        "animation_seek",
        args(&[("name", by_name()), ("label", Json::str("end"))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert_eq!(value.get(), 100.0);
    let (r, _) = c.call(
        "animation_seek",
        args(&[("name", by_name()), ("label", Json::str("nothing"))]),
    );
    assert!(is_error(&r));
    let (r, _) = c.call(
        "animation_seek",
        args(&[("name", Json::str("other")), ("time", Json::Number(0.0))]),
    );
    assert!(is_error(&r), "unknown name");

    let (r, _) = c.call(
        "animation_speed",
        args(&[("name", by_name()), ("scale", Json::Number(3.0))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    let (r, _) = c.call("animation_list", args(&[]));
    let all = field(&r)
        .get("animations")
        .and_then(Json::as_array)
        .map(<[Json]>::to_vec)
        .unwrap_or_default();
    assert_eq!(all[0].get("speed").and_then(Json::as_f64), Some(3.0));
    let (r, _) = c.call("animation_speed", args(&[("scale", Json::Number(-1.0))]));
    assert!(is_error(&r));

    let (r, _) = c.call("animation_pause", args(&[]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(md3_design::motion::animations_paused());
    let frames = c.host.frame_requests;
    let (r, _) = c.call("animation_pause", args(&[("paused", Json::Bool(false))]));
    assert!(!is_error(&r), "{}", text(&r));
    assert!(!md3_design::motion::animations_paused());
    assert!(c.host.frame_requests > frames, "resuming asks for a frame");

    let (r, _) = c.call(
        "animation_pause",
        args(&[("name", by_name()), ("paused", Json::Bool(false))]),
    );
    assert!(!is_error(&r), "{}", text(&r));
    assert!(scope.is_busy());
    Ok(())
}

#[test]
fn animation_tools_have_scopes_and_schemas() {
    for name in [
        "animation_list",
        "animation_seek",
        "animation_speed",
        "animation_pause",
    ] {
        assert!(iron_mcp::all_tools().any(|(n, _, _)| *n == name), "{name}");
    }
    assert!(iron_mcp::read_only_tools()
        .iter()
        .any(|t| t == "animation_list"));
    assert!(!iron_mcp::read_only_tools()
        .iter()
        .any(|t| t == "animation_seek"));
}
