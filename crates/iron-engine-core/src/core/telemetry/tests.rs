use super::*;
use crate::core::accessibility::AccessibleNode;
use crate::core::widget::FlexContainer;
use crate::layout::engine::LayoutBoxes;
use crate::layout::engine::LayoutRect;

/// Tiny recursive-descent JSON validator (RFC 8259 grammar), enough to prove
/// the hand-written serializer emits well-formed documents.
pub(super) mod validator {
    pub fn validate(text: &str) -> Result<(), String> {
        let bytes = text.as_bytes();
        let mut at = 0;
        value(bytes, &mut at)?;
        skip_ws(bytes, &mut at);
        if at == bytes.len() {
            Ok(())
        } else {
            Err(format!("trailing data at {at}"))
        }
    }
    fn skip_ws(b: &[u8], at: &mut usize) {
        while *at < b.len() && matches!(b[*at], b' ' | b'\n' | b'\r' | b'\t') {
            *at += 1;
        }
    }
    fn expect(b: &[u8], at: &mut usize, c: u8) -> Result<(), String> {
        if b.get(*at) == Some(&c) {
            *at += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at {at}", c as char))
        }
    }
    fn value(b: &[u8], at: &mut usize) -> Result<(), String> {
        skip_ws(b, at);
        match b.get(*at) {
            Some(b'{') => {
                *at += 1;
                skip_ws(b, at);
                if b.get(*at) == Some(&b'}') {
                    *at += 1;
                    return Ok(());
                }
                loop {
                    skip_ws(b, at);
                    string(b, at)?;
                    skip_ws(b, at);
                    expect(b, at, b':')?;
                    value(b, at)?;
                    skip_ws(b, at);
                    match b.get(*at) {
                        Some(b',') => *at += 1,
                        Some(b'}') => {
                            *at += 1;
                            return Ok(());
                        }
                        _ => return Err(format!("bad object at {at}")),
                    }
                }
            }
            Some(b'[') => {
                *at += 1;
                skip_ws(b, at);
                if b.get(*at) == Some(&b']') {
                    *at += 1;
                    return Ok(());
                }
                loop {
                    value(b, at)?;
                    skip_ws(b, at);
                    match b.get(*at) {
                        Some(b',') => *at += 1,
                        Some(b']') => {
                            *at += 1;
                            return Ok(());
                        }
                        _ => return Err(format!("bad array at {at}")),
                    }
                }
            }
            Some(b'"') => string(b, at),
            Some(b't') => literal(b, at, b"true"),
            Some(b'f') => literal(b, at, b"false"),
            Some(b'n') => literal(b, at, b"null"),
            Some(c) if *c == b'-' || c.is_ascii_digit() => number(b, at),
            _ => Err(format!("unexpected value at {at}")),
        }
    }
    fn literal(b: &[u8], at: &mut usize, word: &[u8]) -> Result<(), String> {
        if b[*at..].starts_with(word) {
            *at += word.len();
            Ok(())
        } else {
            Err(format!("bad literal at {at}"))
        }
    }
    fn number(b: &[u8], at: &mut usize) -> Result<(), String> {
        let start = *at;
        if b.get(*at) == Some(&b'-') {
            *at += 1;
        }
        let digits = |at: &mut usize| {
            let s = *at;
            while *at < b.len() && b[*at].is_ascii_digit() {
                *at += 1;
            }
            *at > s
        };
        if b.get(*at) == Some(&b'0') {
            *at += 1;
        } else if !digits(at) {
            return Err(format!("bad number at {start}"));
        }
        if b.get(*at) == Some(&b'.') {
            *at += 1;
            if !digits(at) {
                return Err(format!("bad fraction at {start}"));
            }
        }
        if matches!(b.get(*at), Some(b'e' | b'E')) {
            *at += 1;
            if matches!(b.get(*at), Some(b'+' | b'-')) {
                *at += 1;
            }
            if !digits(at) {
                return Err(format!("bad exponent at {start}"));
            }
        }
        Ok(())
    }
    fn string(b: &[u8], at: &mut usize) -> Result<(), String> {
        expect(b, at, b'"')?;
        while let Some(&c) = b.get(*at) {
            *at += 1;
            match c {
                b'"' => return Ok(()),
                b'\\' => match b.get(*at) {
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => *at += 1,
                    Some(b'u') => {
                        *at += 1;
                        for _ in 0..4 {
                            if !b.get(*at).is_some_and(u8::is_ascii_hexdigit) {
                                return Err(format!("bad \\u escape at {at}"));
                            }
                            *at += 1;
                        }
                    }
                    _ => return Err(format!("bad escape at {at}")),
                },
                c if c < 0x20 => return Err(format!("control character in string at {at}")),
                _ => {}
            }
        }
        Err("unterminated string".into())
    }
}

/// A text field with a label and a secret value, as a component would expose it.
#[derive(Debug)]
struct SecretField {
    id: WidgetId,
    disabled: bool,
}
impl Widget for SecretField {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        _: &mut crate::layout::engine::LayoutEngine,
        _: &crate::css::values::CssContext,
    ) -> crate::layout::NodeId {
        crate::layout::NodeId::PLACEHOLDER
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &crate::core::theme::ThemeManager,
        _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
    ) {
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, AccessibilityRole::TextField, rect);
        node.label = Some("Password \"strong\"\nline 2".to_owned());
        node.value = Some("segredo-123".to_owned());
        node.is_disabled = self.disabled;
        node.is_focusable = true;
        Some(node)
    }
}

fn field_tree(disabled: bool) -> (FlexContainer, WidgetId) {
    let id = WidgetId::next();
    let mut root = FlexContainer::col();
    root.add_child(SecretField { id, disabled });
    (root, id)
}

#[test]
fn ring_buffer_is_bounded_and_counts_what_it_dropped() {
    let t = TelemetryRecorder::with_capacity("test", "0", 10);
    for _ in 0..25 {
        t.key_down(65, false, false, None, false);
    }
    assert_eq!(t.events().len(), 10);
    assert_eq!(t.dropped_events(), 15);
    assert_eq!(t.events().first().map(|e| e.seq), Some(16));
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"events_recorded\": 25"));
    assert!(json.contains("\"events_dropped\": 15"));
    assert!(t
        .findings()
        .iter()
        .any(|f| f.id == "stability.telemetry_dropped"));
    // The compact export keeps only the newest events but every total.
    let compact = t.to_json_compact(Some(3));
    assert!(validator::validate(&compact).is_ok(), "{compact}");
    assert!(compact.starts_with("{\"schema\":\"iron-telemetry/1\""));
    assert_eq!(compact.matches("\"kind\":\"key\"").count(), 3);
}

#[test]
fn keys_text_and_values_never_reach_the_document() {
    let t = TelemetryRecorder::new("test", "0");
    let (root, id) = field_tree(false);
    let target = TelemetryTarget::resolve(&root, id, &LayoutBoxes::default());
    assert_eq!(
        target.as_ref().and_then(|t| t.role),
        Some(AccessibilityRole::TextField)
    );
    assert_eq!(target.as_ref().map(|t| t.type_name), Some("SecretField"));
    for code in [b'Q' as u32, b'7' as u32, 8, 9, 13, 27, 115] {
        t.key_down(code, false, false, target.clone(), true);
    }
    t.key_down(b'V' as u32, true, false, target.clone(), true);
    t.ime_commit("ação secreta".chars().count(), target, true);
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(!json.contains("segredo"), "field value leaked");
    assert!(!json.contains("secreta"), "committed text leaked");
    assert!(!json.contains("key_code"));
    let categories: Vec<_> = t
        .events()
        .iter()
        .filter_map(|e| match e.kind {
            InputKind::Key(c) => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(
        categories,
        vec![
            KeyCategory::Character,
            KeyCategory::Character,
            KeyCategory::Editing,
            KeyCategory::Navigation,
            KeyCategory::Activation,
            KeyCategory::Function,
            KeyCategory::Function,
            KeyCategory::Shortcut,
        ]
    );
    assert!(t
        .events()
        .iter()
        .any(|e| e.kind == InputKind::ImeCommit { chars: 12 }));
    // The label (the control's name) is kept, escaped, never the value.
    assert!(json.contains("Password \\\"strong\\\"\\nline 2"));
}

#[test]
fn rage_dead_and_disabled_clicks_are_detected() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("buttons");
    for dx in [0.0, 5.0, 10.0] {
        t.pointer_button(true, 0, [100.0 + dx, 100.0], None, false);
        t.pointer_button(false, 0, [100.0 + dx, 100.0], None, false);
    }
    let events = t.events();
    assert_eq!(events.iter().filter(|e| e.rage_click).count(), 1);
    assert_eq!(events.iter().filter(|e| e.dead_click).count(), 3);
    // Presses far apart are not rage clicks.
    for x in [0.0, 300.0, 600.0] {
        t.pointer_button(true, 0, [x, 0.0], None, true);
        t.pointer_button(false, 0, [x, 0.0], None, true);
    }
    assert_eq!(t.events().iter().filter(|e| e.rage_click).count(), 1);
    let (root, id) = field_tree(true);
    let disabled = TelemetryTarget::resolve(&root, id, &LayoutBoxes::default());
    assert!(disabled.as_ref().is_some_and(|t| t.disabled));
    t.pointer_button(true, 0, [900.0, 0.0], disabled.clone(), false);
    t.pointer_button(false, 0, [900.0, 0.0], disabled, false);
    assert!(t.events().iter().any(|e| e.disabled_click));
    let findings = t.findings();
    for id in [
        "ux.rage_clicks:buttons",
        "ux.dead_clicks:buttons",
        "ux.disabled_clicks:buttons",
    ] {
        assert!(findings.iter().any(|f| f.id == id), "{id} missing");
    }
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"rage_click\": true"));
}

/// The latency of an input is told in two parts: until the frame that shows
/// it started, and that frame.
#[test]
fn input_latency_is_split_at_the_start_of_its_frame() {
    let t = TelemetryRecorder::new("test", "0");
    t.key_down(13, false, false, None, true);
    let handled = Instant::now();
    t.frame_begin_at(None, handled + Duration::from_millis(20));
    t.frame_end_at(None, handled + Duration::from_millis(26));
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    let mean = |key: &str| {
        let after = json
            .split_once(&format!("\"{key}\""))
            .map(|(_, after)| after)?;
        let (_, after) = after.split_once("\"mean\":")?;
        after
            .split([',', '}'])
            .next()
            .and_then(|number| number.trim().parse::<f64>().ok())
    };
    let (until, within) = (mean("latency_until_frame_ms"), mean("latency_in_frame_ms"));
    assert!(
        until.is_some_and(|ms| (20.0..24.0).contains(&ms)),
        "{until:?}"
    );
    assert!(
        within.is_some_and(|ms| (5.9..6.1).contains(&ms)),
        "{within:?}"
    );
}

#[test]
fn frames_get_a_cause_and_input_gets_a_latency() {
    let t = TelemetryRecorder::new("test", "0");
    t.frame_begin(None);
    t.frame_end(None);
    assert_eq!(t.frames_by_cause(FrameCause::Startup), 1);
    assert!(t.milestone(Milestone::FirstFrame).is_some());
    t.key_down(13, false, false, None, true);
    t.note_cause(FrameCause::Animation);
    assert!(t.frame_begin_if_idle(None));
    assert!(!t.frame_begin_if_idle(None), "a frame is already open");
    t.frame_end(None);
    assert_eq!(t.frames_by_cause(FrameCause::Input), 1);
    let event = t.events().into_iter().find(|e| e.handled);
    assert!(event
        .as_ref()
        .is_some_and(|e| e.frame && e.latency_ms.is_some()));
    t.note_cause(FrameCause::Animation);
    t.note_cause(FrameCause::Resize);
    t.frame_begin(None);
    t.frame_end(None);
    assert_eq!(t.frames_by_cause(FrameCause::Resize), 1);
    t.frame_begin(None);
    t.frame_end(None);
    assert_eq!(t.frames_by_cause(FrameCause::Other), 1);
    // Ignored input waits for no frame.
    t.key_down(65, false, false, None, false);
    t.frame_begin(None);
    t.frame_abort();
    t.frame_end(None);
    assert_eq!(t.frame_count(), 4);
    assert!(t.events().iter().all(|e| e.handled || !e.frame));
}

#[test]
fn hover_signals_and_keyboard_reachability_feed_the_plan() {
    let t = TelemetryRecorder::new("test", "0");
    t.set_known_pages(&["buttons", "inputs", "springs"]);
    t.record_navigation("buttons");
    t.frame_begin(None);
    t.frame_end(None);
    // A hover change that repainted nothing.
    t.pointer_moved([1.0, 1.0], true);
    t.frame_begin(None);
    t.frame_end(None);
    for _ in 0..4 {
        t.key_down(9, false, false, None, true);
    }
    let findings = t.findings();
    assert!(findings
        .iter()
        .any(|f| f.id == "perf.hover_frames_without_paint:buttons"));
    assert!(findings
        .iter()
        .any(|f| f.id == "ux.keyboard_unreachable:buttons" && f.severity == Severity::Critical));
    let coverage = findings.iter().find(|f| f.id == "ux.pages_never_visited");
    assert_eq!(coverage.map(|f| f.value), Some(2.0));
    // Critical findings come first.
    assert_eq!(
        findings.first().map(|f| f.severity),
        Some(Severity::Critical)
    );
}

#[test]
fn finish_runs_the_hook_once_with_a_valid_document() {
    let t = TelemetryRecorder::new("test", "0");
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    t.set_on_finish(move |json| {
        if let Ok(mut docs) = sink.lock() {
            docs.push(json.to_owned());
        }
    });
    t.record_navigation("inputs");
    t.record_issue(
        Severity::Warn,
        Area::Stability,
        "host_warning",
        "aviso\u{1}",
    );
    assert!(t.finish("window_closed"));
    assert!(!t.finish("exit"));
    let docs = seen.lock().map(|d| d.clone()).unwrap_or_default();
    assert_eq!(docs.len(), 1);
    assert!(validator::validate(&docs[0]).is_ok(), "{}", docs[0]);
    assert!(docs[0].contains("\"ended_reason\": \"window_closed\""));
    assert!(docs[0].contains("\\u0001"));
}

#[test]
fn nothing_is_recorded_while_nothing_happens() {
    let t = TelemetryRecorder::new("test", "0");
    let before = t.record_count();
    let _ = t.to_json();
    let _ = t.findings();
    assert_eq!(t.record_count(), before);
    assert_eq!(before, 0);
}

#[test]
fn numbers_and_type_names_are_formatted_for_people() {
    assert_eq!(json::format_number(1.0), "1");
    assert_eq!(json::format_number(16.66666), "16.667");
    assert_eq!(json::format_number(0.5), "0.5");
    assert_eq!(json::format_number(f64::NAN), "null");
    assert_eq!(
        short_type_name("iron_components::widgets::button::Md3Button<alloc::string::String>"),
        "Md3Button"
    );
    assert_eq!(truncate("abcdef", 3), "abc…");
}

fn fire(
    kind: iron_engine_runtime::conductor::timer::TimerKind,
    period_ms: u64,
    late_us: u64,
    coalesced: u32,
) -> iron_engine_runtime::conductor::timer::TimerFire {
    let scheduled = Duration::from_secs(1);
    iron_engine_runtime::conductor::timer::TimerFire {
        kind,
        period: Duration::from_millis(period_ms),
        scheduled,
        fired: scheduled + Duration::from_micros(late_us),
        coalesced,
    }
}

#[test]
fn the_executors_section_reports_both_pools() -> Result<(), String> {
    let reply = iron_engine_runtime::conductor::spawn_with(
        iron_engine_runtime::conductor::Traits::compute(),
        || 1,
        || {},
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(reply.recv_timeout(Duration::from_secs(10)), Ok(1));
    let t = TelemetryRecorder::new("test", "0");
    for json in [t.to_json(), t.to_json_compact(Some(4))] {
        validator::validate(&json)?;
        assert!(json.contains("\"executors\""));
        assert!(json.contains("\"compute\""));
        assert!(json.contains("\"io\""));
        assert!(json.contains("\"queue_wait_ms\""));
    }
    Ok(())
}

/// The threads of their own and the real-time I/O lane are part of
/// the executors section (they were invisible: a file dialog or a server
/// thread never showed in the telemetry).
#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "wasm32 has no threads")]
fn the_executors_section_reports_dedicated_threads_and_the_realtime_lane() -> Result<(), String> {
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (ready, started) = std::sync::mpsc::channel::<()>();
    let thread =
        iron_engine_runtime::conductor::spawn_dedicated("r47-telemetry-thread", move || {
            let _ = ready.send(());
            let _ = wait.recv();
        })
        .map_err(|e| e.to_string())?;
    started.recv().map_err(|e| e.to_string())?;
    let t = TelemetryRecorder::new("test", "0");
    let json = t.to_json();
    go.send(()).map_err(|e| e.to_string())?;
    let _ = thread.join();
    validator::validate(&json)?;
    assert!(json.contains("\"realtime_io\""), "{json}");
    assert!(json.contains("\"dedicated\""));
    assert!(json.contains("\"max_running\""));
    assert!(
        json.contains("\"r47-telemetry-thread\""),
        "the live thread is named"
    );
    Ok(())
}

#[test]
fn timer_fires_fill_the_timers_section_and_the_plan() {
    use iron_engine_runtime::conductor::timer::TimerKind;
    let t = TelemetryRecorder::new("test", "0");
    let empty = t.to_json();
    assert!(empty.contains("\"timers\": {"));
    assert!(empty.contains("\"fires\": 0"));
    assert!(
        empty.contains("\"page_hidden_ms\": null"),
        "native has no page"
    );
    t.set_timer_wake_source("wait_until");
    // 20 fires of 16 ms with a p95 above 16 ms (critical natively), one
    // early one-shot and an interval with 2 coalesced ticks in 10.
    for i in 0..20 {
        let late = if i < 2 { 300 } else { 20_000 };
        t.record_timer_fire(&fire(TimerKind::Interval, 16, late, 0));
    }
    let mut early = fire(TimerKind::Once, 500, 0, 0);
    early.fired = Duration::from_millis(999);
    t.record_timer_fire(&early);
    for i in 0..8 {
        let coalesced = if i == 0 { 2 } else { 0 };
        t.record_timer_fire(&fire(TimerKind::Interval, 100, 100, coalesced));
    }
    assert_eq!(t.timer_stats().fires(), 29);
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"wake_source\": \"wait_until\""));
    assert!(json.contains("\"environment\": \"native\""));
    assert!(json.contains("\"kind\": \"interval\""));
    assert!(json.contains("\"period_ms\": 16"));
    assert!(json.contains("\"early\": 1"));
    assert!(json.contains("\"rules_version\": 5"));
    let findings = t.findings();
    let find = |id: &str| findings.iter().find(|f| f.id.starts_with(id)).cloned();
    let p95 = find("perf.timer_lateness_p95").map(|f| (f.severity, f.metric));
    assert_eq!(
        p95,
        Some((
            Severity::Critical,
            "timer_lateness_p95_ms:interval_16ms".to_owned()
        ))
    );
    assert_eq!(
        find("stability.timer_early").map(|f| f.severity),
        Some(Severity::Critical)
    );
    let coalesced = find("perf.timer_coalesced");
    assert!(coalesced.is_some_and(|f| f.metric.ends_with("interval_100ms") && f.value > 0.01));
    // The 100 ms pair has fewer than 10 fires: its p95 is not judged.
    assert!(!findings
        .iter()
        .any(|f| f.metric == "timer_lateness_p95_ms:interval_100ms"));
}

#[test]
fn browser_runs_use_the_web_limits_and_report_hidden_time() {
    use iron_engine_runtime::conductor::timer::TimerKind;
    let t = TelemetryRecorder::new("test", "0");
    t.set_runtime("web", "Web");
    t.set_timer_wake_source("set_timeout");
    let chrome = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
    t.set_browser(browser_from_user_agent(chrome).as_deref());
    t.page_visibility(true);
    // 6 ms p95: fine on the web (warn above 8), a warning natively.
    for _ in 0..20 {
        t.record_timer_fire(&fire(TimerKind::Interval, 100, 6_000, 0));
    }
    assert!(!t.findings().iter().any(|f| f.id.starts_with("perf.timer_")));
    t.page_visibility(false);
    t.page_visibility(false);
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok());
    assert!(json.contains("\"browser\": \"Chrome 141\""));
    assert!(json.contains("\"wake_source\": \"set_timeout\""));
    assert!(json.contains("\"page_visible\": false"));
    assert!(!json.contains("\"page_hidden_ms\": null"));
}

#[test]
fn only_the_browser_family_and_major_version_leave_the_user_agent() {
    let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36 Edg/141.0.3537.71";
    assert_eq!(browser_from_user_agent(edge).as_deref(), Some("Edge 141"));
    let firefox =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0";
    assert_eq!(
        browser_from_user_agent(firefox).as_deref(),
        Some("Firefox 133")
    );
    let safari = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15";
    assert_eq!(
        browser_from_user_agent(safari).as_deref(),
        Some("Safari 18")
    );
    assert_eq!(browser_from_user_agent("curl/8.0"), None);
}

// ---- Rules version 3 ----------------------------------------------------

#[test]
fn frame_cpu_excludes_the_swapchain_waits() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let start = Instant::now();
    // A vsync-paced frame: 3 ms of work, 12 ms acquiring the image and
    // 18 ms in present. Wall interval 33 ms; CPU 3 ms; not slow.
    t.frame_begin_at(None, start);
    t.frame_wait(FrameWait::Acquire, Duration::from_millis(12));
    t.frame_wait(FrameWait::Present, Duration::from_millis(18));
    t.frame_end_at(None, start + Duration::from_millis(33));
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    let frames = json.split("\"frames\": {").nth(1).unwrap_or_default();
    let cpu = frames.split("\"cpu_ms\": {").nth(1).unwrap_or_default();
    assert!(cpu.contains("\"p50\": 3,"), "{cpu}");
    let interval = json
        .split("\"frame_interval_ms\": {")
        .nth(1)
        .unwrap_or_default();
    assert!(interval.contains("\"p50\": 33,"), "{interval}");
    assert!(json.contains("\"present_wait_ms\": {"));
    assert!(t.with(|s| s.slow.is_empty()).unwrap_or(false));
    // Ten such frames do not trip the CPU rules; the same frames without
    // the waits reported do.
    for _ in 0..10 {
        let start = Instant::now();
        t.frame_begin_at(None, start);
        t.frame_wait(FrameWait::Present, Duration::from_millis(30));
        t.frame_end_at(None, start + Duration::from_millis(33));
    }
    let findings = t.findings();
    assert!(!findings
        .iter()
        .any(|f| f.id.starts_with("perf.frame_cpu_p95") || f.id.starts_with("perf.slow_frames")));
    let busy = TelemetryRecorder::new("test", "0");
    busy.record_navigation("p");
    for _ in 0..11 {
        let start = Instant::now();
        busy.frame_begin_at(None, start);
        busy.frame_end_at(None, start + Duration::from_millis(33));
    }
    assert!(busy
        .findings()
        .iter()
        .any(|f| f.id == "perf.frame_cpu_p95:p"));
}

#[test]
fn only_whole_clicks_are_judged_dead() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let (root, id) = field_tree(false);
    let field = TelemetryTarget::resolve(&root, id, &LayoutBoxes::default());
    // Press ignored, release (and its Click) handled: a select opening on
    // release. Not dead.
    t.pointer_button(true, 0, [10.0, 10.0], field.clone(), false);
    t.pointer_button(false, 0, [11.0, 10.0], field.clone(), true);
    // Press handled, release ignored: not dead either.
    t.pointer_button(true, 0, [10.0, 10.0], field.clone(), true);
    t.pointer_button(false, 0, [10.0, 10.0], field.clone(), false);
    assert!(t.events().iter().all(|e| !e.dead_click));
    // Pressed on the field, released on the background: no click at all.
    t.pointer_button(true, 0, [10.0, 10.0], field.clone(), false);
    t.pointer_button(false, 0, [10.0, 10.0], None, false);
    // Dragged farther than the slop: no click.
    t.pointer_button(true, 0, [10.0, 10.0], None, false);
    t.pointer_button(false, 0, [40.0, 10.0], None, false);
    assert!(t.events().iter().all(|e| !e.dead_click));
    assert_eq!(t.with(|s| s.pages[0].clicks), Some(2));
    // Down and up on the background, nothing handled: dead.
    t.pointer_button(true, 0, [200.0, 200.0], None, false);
    t.pointer_button(false, 0, [201.0, 200.0], None, false);
    assert_eq!(t.events().iter().filter(|e| e.dead_click).count(), 1);
    // A larger host slop turns the 30 dp drag into a click.
    t.set_click_slop(40.0);
    t.pointer_button(true, 0, [10.0, 10.0], None, false);
    t.pointer_button(false, 0, [40.0, 10.0], None, false);
    assert_eq!(t.events().iter().filter(|e| e.dead_click).count(), 2);
}

#[test]
fn rage_clicks_count_whole_clicks_only() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    // Three presses that each slide away are not clicks: no rage.
    for _ in 0..3 {
        t.pointer_button(true, 0, [100.0, 100.0], None, false);
        t.pointer_button(false, 0, [140.0, 100.0], None, false);
    }
    assert!(t.events().iter().all(|e| !e.rage_click));
    for _ in 0..3 {
        t.pointer_button(true, 0, [100.0, 100.0], None, true);
        t.pointer_button(false, 0, [100.0, 100.0], None, true);
    }
    assert_eq!(t.events().iter().filter(|e| e.rage_click).count(), 1);
}

fn frame_with(t: &TelemetryRecorder, print: u64) {
    t.frame_begin(None);
    t.frame_fingerprint(print);
    t.frame_end(None);
}

/// A frame that starts `after` from now, on the recorder's explicit clock.
fn frame_with_after(t: &TelemetryRecorder, print: u64, after: Duration) {
    let start = Instant::now() + after;
    t.frame_begin_at(None, start);
    t.frame_fingerprint(print);
    t.frame_end_at(None, start + Duration::from_millis(1));
}

/// A frame past the opening of the page that was just navigated to.
fn rest_frame_with(t: &TelemetryRecorder, print: u64) {
    frame_with_after(t, print, Duration::from_millis(1_100));
}

#[test]
fn the_opening_of_a_page_is_not_rest() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let rest = || t.with(|s| (s.pages[0].rest_frames, s.pages[0].rest_frames_idle));
    frame_with(&t, 1);
    t.note_cause(FrameCause::Animation);
    frame_with_after(&t, 1, Duration::from_millis(100));
    assert_eq!(rest(), Some((0, 0)));
    // The same waste later is still reported.
    t.note_cause(FrameCause::Animation);
    frame_with_after(&t, 1, Duration::from_millis(1_500));
    assert_eq!(rest(), Some((1, 1)));
}

#[test]
fn a_slow_job_frame_names_its_page_and_does_not_blame_the_job() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    frame_with(&t, 1);
    for ms in [300, 40] {
        t.note_cause(FrameCause::Job);
        let start = Instant::now();
        t.frame_begin_at(None, start);
        t.frame_end_at(None, start + Duration::from_millis(ms));
    }
    let said = t
        .findings()
        .into_iter()
        .find(|f| f.id == "perf.slow_frames.job")
        .map(|f| f.suggestion)
        .unwrap_or_default();
    assert!(said.contains("worst 300.0 ms on page 'p'"), "{said}");
    assert!(
        said.contains("the job itself is not in this time"),
        "{said}"
    );
}

#[test]
fn unchanged_rest_frames_are_idle_and_name_their_owner() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("snack");
    rest_frame_with(&t, 1);
    // A ticking widget that changes nothing: idle rest frame.
    t.note_tick_owners(&["Md3Snackbar"]);
    t.note_cause(FrameCause::Animation);
    rest_frame_with(&t, 1);
    // A progress bar that moves: visible rest frame, not waste.
    t.note_tick_owners(&["Md3LinearProgress"]);
    t.note_cause(FrameCause::Animation);
    rest_frame_with(&t, 2);
    // A wake-up without any ticking owner.
    rest_frame_with(&t, 2);
    let counts = t.with(|s| {
        let p = &s.pages[0];
        (p.rest_frames, p.rest_frames_idle, p.rest_frames_visible)
    });
    assert_eq!(counts, Some((3, 2, 1)));
    let findings = t.findings();
    let rest = findings
        .iter()
        .find(|f| f.id == "perf.rest_frames_idle:snack")
        .cloned();
    assert_eq!(rest.as_ref().map(|f| f.value), Some(2.0));
    let advice = rest.map(|f| f.suggestion).unwrap_or_default();
    assert!(advice.contains("Md3Snackbar (1)"), "{advice}");
    assert!(advice.contains("cause:other (1)"), "{advice}");
    assert!(!advice.contains("Md3LinearProgress"), "{advice}");
    let json = t.to_json();
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(json.contains("\"owner\": \"Md3LinearProgress\""));
    assert!(json.contains("\"rest_frames_idle\": 2"));
    assert!(json.contains("\"frames_unchanged\": 2"));
}

#[test]
fn hover_frames_without_paint_compare_the_picture() {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    frame_with(&t, 7);
    t.pointer_moved([1.0, 1.0], true);
    frame_with(&t, 8);
    assert!(!t
        .findings()
        .iter()
        .any(|f| f.id.starts_with("perf.hover_frames_without_paint")));
    t.pointer_moved([2.0, 1.0], true);
    frame_with(&t, 8);
    assert!(t
        .findings()
        .iter()
        .any(|f| f.id == "perf.hover_frames_without_paint:p" && f.value == 1.0));
}

#[test]
fn frame_fingerprints_follow_every_visible_field() {
    use crate::core::widget::TextDrawCommand;
    use crate::scene::instance::GpuPrimitiveInstance;
    let print = |instances: &[GpuPrimitiveInstance], text: &[TextDrawCommand]| {
        let mut f = FrameFingerprint::new();
        f.instances(instances);
        f.text(text);
        f.finish()
    };
    let base = GpuPrimitiveInstance::default();
    let mut hovered = base;
    hovered.state_color[3] = 0.08;
    let label = TextDrawCommand::text("Olá", 1.0, 2.0, 14, [1.0; 4], [0.0; 4]);
    let mut moved = label.clone();
    moved.x += 1.0;
    let same = print(&[base], std::slice::from_ref(&label));
    assert_eq!(same, print(&[base], std::slice::from_ref(&label)));
    assert_ne!(same, print(&[hovered], std::slice::from_ref(&label)));
    assert_ne!(same, print(&[base], &[moved]));
    assert_ne!(print(&[base], &[]), print(&[base, base], &[]));
}

#[test]
fn tick_owners_name_the_deepest_animating_widget() {
    use crate::core::dirty;
    use crate::core::widget::tick_child;
    #[derive(Debug)]
    struct Spinner(WidgetId);
    impl Widget for Spinner {
        fn id(&self) -> WidgetId {
            self.0
        }
        fn layout(
            &mut self,
            _: &mut crate::layout::engine::LayoutEngine,
            _: &crate::css::values::CssContext,
        ) -> crate::layout::NodeId {
            crate::layout::NodeId::PLACEHOLDER
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &crate::core::theme::ThemeManager,
            _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
        ) {
        }
        fn tick(&mut self, _dt: f32) -> bool {
            true
        }
    }
    let mut root = FlexContainer::col();
    root.add_child(Spinner(WidgetId::next()));
    dirty::set_tick_owner_tracking(false);
    assert!(tick_child(&mut root, 0.016));
    assert!(dirty::take_tick_owners().is_empty(), "off by default");
    dirty::set_tick_owner_tracking(true);
    assert!(tick_child(&mut root, 0.016));
    assert_eq!(dirty::take_tick_owners(), vec!["Spinner"]);
    dirty::set_tick_owner_tracking(false);
}

/// The reactive part of each frame (graph flush time) is sampled per
/// page, reported in JSON and judged against 5% of a 60 Hz frame.
#[test]
fn reactive_cost_per_frame_is_sampled_and_judged() {
    use crate::core::diagnostics::FrameCounters;
    let counters = |reactive_ns: u64| FrameCounters {
        reactive_ns,
        ..FrameCounters::default()
    };
    let light = TelemetryRecorder::new("test", "0");
    light.record_navigation("p");
    let busy = TelemetryRecorder::new("test", "0");
    busy.record_navigation("p");
    let mut total = 0;
    for _ in 0..12 {
        let start = Instant::now();
        light.frame_begin_at(Some(counters(total)), start);
        busy.frame_begin_at(Some(counters(total)), start);
        light.frame_end_at(
            Some(counters(total + 200_000)),
            start + Duration::from_millis(4),
        );
        busy.frame_end_at(
            Some(counters(total + 2_000_000)),
            start + Duration::from_millis(4),
        );
        total += 10_000_000;
    }
    let reactive = |t: &TelemetryRecorder| t.with(|s| s.reactive.count).unwrap_or(0);
    assert_eq!(reactive(&light), 12);
    assert!(light.to_json().contains("\"reactive_ms\": {"));
    assert!(
        !light
            .findings()
            .iter()
            .any(|f| f.id.starts_with("perf.reactive_p95")),
        "0.2 ms is under 5% of a frame"
    );
    assert!(
        busy.findings()
            .iter()
            .any(|f| f.id == "perf.reactive_p95:p"),
        "2 ms is over 5% of a frame"
    );
    // Frames without counters (no diagnostics) are not sampled.
    let blind = TelemetryRecorder::new("test", "0");
    blind.record_navigation("p");
    let start = Instant::now();
    blind.frame_begin_at(None, start);
    blind.frame_end_at(None, start + Duration::from_millis(4));
    assert_eq!(reactive(&blind), 0);
}

// ---- Culled widgets, caches, measurement phases ------------------

/// The text of `json` right after the first `marker` (empty when absent).
fn after<'a>(json: &'a str, marker: &str) -> &'a str {
    json.split(marker).nth(1).unwrap_or_default()
}

/// The unsigned integer that follows `"key": ` in `text`.
fn int_of(text: &str, key: &str) -> Option<u64> {
    let rest = after(text, &format!("\"{key}\": "));
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// `counters` whose paint stats say `culled` widgets were skipped.
fn culled_counters(culled: u64) -> crate::core::diagnostics::FrameCounters {
    let mut counters = crate::core::diagnostics::FrameCounters::default();
    counters.work.paint.widgets_culled = culled;
    counters
}

#[test]
fn culled_widgets_reach_the_page_and_the_process_paint_totals() -> Result<(), String> {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let start = Instant::now();
    // Cumulative counters: the recorder keeps each frame's own difference.
    t.frame_begin_at(Some(culled_counters(100)), start);
    t.frame_end_at(Some(culled_counters(107)), start + Duration::from_millis(4));
    t.frame_begin_at(Some(culled_counters(107)), start);
    t.frame_end_at(Some(culled_counters(112)), start + Duration::from_millis(8));
    let json = t.to_json();
    validator::validate(&json)?;
    let top = after(&json, "\"paint\": {");
    assert_eq!(int_of(top, "widgets_culled"), Some(12), "{top}");
    assert!(top.contains("\"widgets_repainted\""));
    assert!(top.contains("\"widgets_reused\""));
    let page = after(after(&json, "\"pages\": ["), "\"paint\": {");
    assert_eq!(int_of(page, "widgets_culled"), Some(12), "{page}");
    Ok(())
}

/// `counters` whose paint stats count `textures` frames repainted
/// only because a watched texture was written.
fn texture_repaint_counters(textures: u64) -> crate::core::diagnostics::FrameCounters {
    let mut counters = crate::core::diagnostics::FrameCounters::default();
    counters.work.paint.repaint.textures = textures;
    counters
}

#[test]
fn repaint_reasons_reach_the_page_and_the_process_paint_totals() -> Result<(), String> {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let start = Instant::now();
    t.frame_begin_at(Some(texture_repaint_counters(4)), start);
    t.frame_end_at(
        Some(texture_repaint_counters(5)),
        start + Duration::from_millis(4),
    );
    t.frame_begin_at(Some(texture_repaint_counters(5)), start);
    t.frame_end_at(
        Some(texture_repaint_counters(6)),
        start + Duration::from_millis(8),
    );
    let json = t.to_json();
    validator::validate(&json)?;
    let top = after(after(&json, "\"paint\": {"), "\"repaint_reasons\": {");
    assert_eq!(int_of(top, "textures"), Some(2), "{top}");
    for key in ["layout", "theme", "resize", "widget_marks", "structure"] {
        assert_eq!(int_of(top, key), Some(0), "{key} in {top}");
    }
    let page = after(
        after(after(&json, "\"pages\": ["), "\"paint\": {"),
        "\"repaint_reasons\": {",
    );
    assert_eq!(int_of(page, "textures"), Some(2), "{page}");
    Ok(())
}

/// The `images` section carries the image widget gauges.
#[test]
fn the_images_section_reports_what_the_image_widgets_show() -> Result<(), String> {
    use crate::image::{note_image_shown, ImageShown};
    note_image_shown(ImageShown::Nothing, ImageShown::Failed);
    let json = TelemetryRecorder::new("test", "0").to_json();
    note_image_shown(ImageShown::Failed, ImageShown::Nothing);
    validator::validate(&json)?;
    let images = after(&json, "\"images\": {");
    for key in ["waiting", "failed", "shown"] {
        assert!(int_of(images, key).is_some(), "{key} in {images}");
    }
    assert!(int_of(images, "failed").unwrap_or(0) >= 1, "{images}");
    Ok(())
}

#[test]
fn the_caches_section_reports_text_hits_and_the_budget() -> Result<(), String> {
    use crate::text::layout::TextLayout;
    let before = TextLayout::cache_stats();
    let _ = TextLayout::measure_size("cache section", 14);
    let _ = TextLayout::measure_size("cache section", 14);
    let t = TelemetryRecorder::new("test", "0");
    let json = t.to_json();
    validator::validate(&json)?;
    let caches = after(&json, "\"caches\": {");
    for key in [
        "text",
        "hits",
        "misses",
        "wrap_hits",
        "wrap_misses",
        "entries",
        "wrap_entries",
        "evictions",
        "retained_bytes",
        "peak_retained_bytes",
        "budget_bytes",
    ] {
        assert!(caches.contains(&format!("\"{key}\"")), "{key} in {caches}");
    }
    let text = after(caches, "\"text\": {");
    let hits = int_of(text, "hits").ok_or("no text hits")?;
    assert!(hits > 0, "{text}");
    assert!(hits >= before.hits, "the section reads the live counters");
    #[cfg(feature = "image-png")]
    {
        let image = after(caches, "\"image_decode\": {");
        for key in ["decodes", "hits", "entries", "bytes", "budget_bytes"] {
            assert!(image.contains(&format!("\"{key}\"")), "{key} in {image}");
        }
    }
    #[cfg(not(feature = "image-png"))]
    assert!(!caches.contains("\"image_decode\""));
    Ok(())
}

#[test]
fn reset_measurements_starts_a_new_phase_and_keeps_the_identity() -> Result<(), String> {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let start = Instant::now();
    for i in 0..5u64 {
        t.frame_begin_at(Some(culled_counters(10 * i)), start);
        t.frame_end_at(
            Some(culled_counters(10 * i + 3)),
            start + Duration::from_millis(4),
        );
    }
    let before = t.to_json();
    assert_eq!(int_of(after(&before, "\"totals\": {"), "frames"), Some(5));
    assert!(after(&before, "\"by_cause\": {").contains("\"startup\": 1"));
    let id = t.with(|s| s.session_id.clone()).ok_or("no store")?;
    assert_eq!(int_of(after(&before, "\"session\": {"), "resets"), Some(0));

    t.reset_measurements();
    for i in 5..7u64 {
        t.frame_begin_at(Some(culled_counters(10 * i)), start);
        t.frame_end_at(
            Some(culled_counters(10 * i + 3)),
            start + Duration::from_millis(4),
        );
    }
    let json = t.to_json();
    validator::validate(&json)?;
    let session = after(&json, "\"session\": {");
    assert_eq!(int_of(session, "resets"), Some(1), "{session}");
    assert!(session.contains("\"measured_since_ms\""));
    assert!(
        session.contains(&format!("\"id\": \"{id}\"")),
        "same session"
    );
    assert_eq!(int_of(after(&json, "\"totals\": {"), "frames"), Some(2));
    let by_cause = after(&json, "\"by_cause\": {");
    assert!(
        by_cause.starts_with("\n") || by_cause.contains("\"startup\": 0"),
        "{by_cause}"
    );
    assert!(
        by_cause.contains("\"startup\": 0"),
        "no startup frame after reset"
    );
    let page = after(&json, "\"pages\": [");
    assert_eq!(int_of(page, "frames"), Some(2), "per-page frames restart");
    assert_eq!(int_of(page, "visits"), Some(1));
    // Only the new phase's work: 2 frames of 3 culled widgets.
    let paint = after(&json, "\"paint\": {");
    assert_eq!(int_of(paint, "widgets_culled"), Some(6), "{paint}");
    Ok(())
}

/// A slow frame says how many widgets paint culling left out of it.
#[test]
fn a_slow_frame_carries_the_widgets_culled_in_it() -> Result<(), String> {
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("p");
    let start = Instant::now();
    t.frame_begin_at(Some(culled_counters(40)), start);
    t.frame_end_at(Some(culled_counters(49)), start + Duration::from_millis(60));
    let json = t.to_json();
    validator::validate(&json)?;
    let slow = after(&json, "\"slow\": [");
    assert_eq!(int_of(slow, "widgets_culled"), Some(9), "{slow}");
    Ok(())
}

/// The background decodes of the image widgets are in the caches section.
#[test]
fn the_caches_section_reports_the_background_decode_jobs() -> Result<(), String> {
    let (run, cancelled) = crate::image::decode_job_stats();
    crate::image::note_decode_job();
    crate::image::note_decode_cancelled();
    let json = TelemetryRecorder::new("test", "0").to_json();
    validator::validate(&json)?;
    let jobs = after(&json, "\"image_decode_jobs\": {");
    assert!(int_of(jobs, "run").is_some_and(|n| n > run), "{jobs}");
    assert!(
        int_of(jobs, "cancelled").is_some_and(|n| n > cancelled),
        "{jobs}"
    );
    Ok(())
}

/// A node that exposes a role and a name, with at most one child (a panel).
#[derive(Debug)]
struct Named {
    id: WidgetId,
    role: AccessibilityRole,
    label: &'static str,
    child: Option<Box<Named>>,
}
impl Widget for Named {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        _: &mut crate::layout::engine::LayoutEngine,
        _: &crate::css::values::CssContext,
    ) -> crate::layout::NodeId {
        crate::layout::NodeId::PLACEHOLDER
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &crate::core::theme::ThemeManager,
        _: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
    ) {
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn visit_semantic_children<'a>(
        &'a self,
        visit: &mut dyn FnMut(&'a dyn Widget) -> std::ops::ControlFlow<()>,
    ) {
        if let Some(child) = &self.child {
            let child: &'a dyn Widget = child.as_ref();
            let _ = visit(child);
        }
    }
    fn accessibility_node(&self, rect: LayoutRect) -> Option<AccessibleNode> {
        let mut node = AccessibleNode::new(self.id, self.role, rect);
        node.label = Some(self.label.to_owned());
        node.is_focusable = true;
        Some(node)
    }
}

/// A dialog "Payment" holding a button "Save" tagged `save` in code.
fn dialog_with_tagged_button() -> (Named, WidgetId) {
    let button = WidgetId::next();
    crate::core::test_tag::set_test_tag(button, "save");
    let dialog = Named {
        id: WidgetId::next(),
        role: AccessibilityRole::Dialog,
        label: "Payment",
        child: Some(Box::new(Named {
            id: button,
            role: AccessibilityRole::Button,
            label: "Save",
            child: None,
        })),
    };
    (dialog, button)
}

#[test]
fn an_event_target_carries_its_test_tag_and_a_selector_path() -> Result<(), String> {
    let t = TelemetryRecorder::new("test", "0");
    let (root, button) = dialog_with_tagged_button();
    let target = TelemetryTarget::resolve(&root, button, &LayoutBoxes::default());
    t.pointer_button(true, 0, [10.0, 10.0], target.clone(), true);
    t.pointer_button(false, 0, [10.0, 10.0], target, true);
    let json = t.to_json_compact(Some(10));
    validator::validate(&json)?;
    assert!(json.contains(r#""tag":"save""#), "{json}");
    assert!(
        json.contains(r#""path":"role=dialog name=Payment >> role=button name=Save""#),
        "{json}"
    );
    Ok(())
}

#[test]
fn an_untagged_target_keeps_its_old_fields_and_adds_the_new_ones_after_them() -> Result<(), String>
{
    let t = TelemetryRecorder::new("test", "0");
    let root = Named {
        id: WidgetId::next(),
        role: AccessibilityRole::Button,
        label: "Save",
        child: None,
    };
    let target = TelemetryTarget::resolve(&root, root.id, &LayoutBoxes::default());
    t.pointer_button(true, 0, [10.0, 10.0], target.clone(), true);
    t.pointer_button(false, 0, [10.0, 10.0], target, true);
    let json = t.to_json_compact(Some(10));
    validator::validate(&json)?;
    // The old fields, exactly as before this change, then the new ones.
    assert!(
        json.contains(r#""type":"Named","role":"Button","label":"Save","disabled":false,"focusable":true,"tag":null,"path":"role=button name=Save"}"#),
        "{json}"
    );
    Ok(())
}

/// A frame woken by a posted job (cause `job`) is a rest frame
/// and its owner names the post site; a host redraw request names its own.
#[test]
fn rest_frames_name_the_job_and_the_redraw_that_woke_them() {
    use crate::core::dirty;
    let t = TelemetryRecorder::new("test", "0");
    t.record_navigation("home");
    rest_frame_with(&t, 1);
    dirty::set_tick_owner_tracking(true);
    let posted = std::panic::Location::caller();
    dirty::note_wake_site("job", posted);
    t.note_tick_owners(&dirty::take_tick_owners());
    t.note_cause(FrameCause::Job);
    rest_frame_with(&t, 1);
    dirty::note_wake_site("redraw", std::panic::Location::caller());
    dirty::note_wake_owner("redraw:system");
    t.note_tick_owners(&dirty::take_tick_owners());
    rest_frame_with(&t, 1);
    dirty::set_tick_owner_tracking(false);
    let job = dirty::site_label("job", posted);
    assert!(
        job.starts_with("job:telemetry") && job.ends_with(&format!("tests.rs:{}", posted.line())),
        "{job}"
    );
    let owners = t
        .with(|s| s.pages[0].rest_owners.clone())
        .unwrap_or_default();
    assert!(owners.iter().any(|o| o.0 == job && o.1 == 1), "{owners:?}");
    assert!(
        owners.iter().any(
            |o| o.0.starts_with("redraw:") && o.0.ends_with(&format!(":{}", posted.line() + 5))
        ),
        "{owners:?}"
    );
    assert!(owners.iter().any(|o| o.0 == "redraw:system"), "{owners:?}");
    assert_eq!(t.with(|s| s.pages[0].rest_frames), Some(2));
    let json = t.to_json();
    assert!(json.contains("\"owner\": \"job:telemetry"), "{json}");
}

#[test]
fn feedback_requests_are_recorded_by_kind_and_are_not_input() {
    use crate::core::feedback::FeedbackKind;
    let t = TelemetryRecorder::new("test", "0");
    t.feedback(FeedbackKind::Tap);
    t.feedback(FeedbackKind::Error);
    let kinds: Vec<_> = t.events().iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![
            InputKind::Feedback {
                kind: FeedbackKind::Tap
            },
            InputKind::Feedback {
                kind: FeedbackKind::Error
            },
        ]
    );
    assert!(t.events().iter().all(|e| !e.handled && e.target.is_none()));
    let json = t.to_json_compact(None);
    assert!(validator::validate(&json).is_ok(), "{json}");
    assert!(
        json.contains("\"kind\":\"feedback\",\"feedback\":\"tap\""),
        "{json}"
    );
    assert!(json.contains("\"feedback\":\"error\""), "{json}");
}

/// While a recording of component times is on, a page's telemetry names the
/// components that were slow on it.
#[cfg(feature = "inspector")]
#[test]
fn a_page_names_its_slow_components_while_their_times_are_recorded() {
    use crate::core::widget::timing;
    let t = TelemetryRecorder::new("app", "1");
    t.record_navigation("home");
    let mut seen = 0;
    let recorded = timing::tests_support::one_slow_frame();
    // The frame the helper drew is told apart from the ones before.
    assert!(timing::frame_since(&mut seen).is_some_and(|frame| !frame.is_empty()));
    assert!(timing::frame_since(&mut seen).is_none());
    drop(recorded);

    let recorded = timing::tests_support::one_slow_frame();
    t.frame_begin(None);
    t.frame_end(None);
    drop(recorded);
    let json: String = t.to_json().split_whitespace().collect();
    let found = json
        .split_once("\"slow_components\":[{")
        .is_some_and(|(_, text)| text.contains("\"phase\":\"paint\"") && text.contains("Slow"));
    assert!(found, "{json}");
}
