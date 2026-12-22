//! Tools of [`super::TESTER_TOOLS`]: what a manual tester does
//! that the semantic tools cannot, and recording a session as a script. A
//! child module of `server`, like `dev`: every call already passed the lock.

use super::{BackGesture, FileInput, McpHost, McpServer, PointerButton, PointerInput, TouchPhase};
use crate::json::Json;
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::keyboard::KeyCode;
use iron_engine_core::core::user_input::{UserInput, UserTouch};
use iron_engine_core::core::widget::WidgetId;

/// Steps a recording keeps (the rest is dropped and reported).
pub(super) const MAX_RECORDED: usize = 500;
/// Moves of a recorded drag closer than this (dp) to the last one are dropped.
const MOVE_STEP_DP: f32 = 2.0;

/// A session being recorded.
#[derive(Default)]
pub(super) struct Recording {
    /// The push channel of the client that started it.
    channel: u64,
    steps: Vec<Json>,
    /// This client's own calls are recorded too.
    agent: bool,
    /// The host hands over the user's input.
    user: bool,
    notes: Vec<String>,
    truncated: bool,
    /// A button held down: its press is written once the pointer moves.
    down: Option<Down>,
    /// A finger on the screen: a tap unless it moves.
    finger: Option<Down>,
    /// Last point written for a drag.
    last_move: Option<(f32, f32)>,
    /// The app's state when the recording started (secrets left out).
    state: Option<Json>,
}

struct Down {
    button: u8,
    x: f32,
    y: f32,
    /// The press step (by label when one node is there), not written yet.
    target: Json,
    moved: bool,
    /// When the button or finger went down (a long press keeps its length).
    at: iron_engine_core::time::Instant,
}

/// A press held this long without moving is replayed as a long press.
const HOLD: std::time::Duration = std::time::Duration::from_millis(500);

/// The `clock advance` step that replays how long a press was held.
fn hold_step(held: std::time::Duration) -> Json {
    step(
        "clock",
        Json::object([
            ("action", Json::str("advance")),
            ("ms", Json::Number(held.as_millis() as f64)),
        ]),
    )
}

/// `target` (by label or point) with `key: value` added.
fn with_field(target: Json, x: f32, y: f32, key: &str, value: Json) -> Json {
    let mut fields = match target {
        Json::Object(fields) => fields,
        _ => std::collections::BTreeMap::from([
            ("x".to_owned(), Json::Number(f64::from(x))),
            ("y".to_owned(), Json::Number(f64::from(y))),
        ]),
    };
    fields.insert(key.to_owned(), value);
    Json::Object(fields)
}

impl Recording {
    /// The push channel of the client that started it.
    pub(super) fn channel(&self) -> u64 {
        self.channel
    }

    fn push(&mut self, step: Json) {
        if self.steps.len() >= MAX_RECORDED {
            self.truncated = true;
            return;
        }
        self.steps.push(step);
    }

    fn note(&mut self, note: &str) {
        if !self.notes.iter().any(|n| n == note) {
            self.notes.push(note.to_owned());
        }
    }
}

fn step(tool: &str, arguments: Json) -> Json {
    Json::object([("tool", Json::str(tool)), ("arguments", arguments)])
}

fn button_name(button: u8) -> &'static str {
    match button {
        1 => "middle",
        2 => "right",
        _ => "left",
    }
}

fn parse_button(args: &Json) -> Result<PointerButton, String> {
    match args.get("button").and_then(Json::as_str).unwrap_or("left") {
        "left" | "primary" => Ok(PointerButton::Primary),
        "right" | "secondary" => Ok(PointerButton::Secondary),
        "middle" => Ok(PointerButton::Middle),
        other => Err(format!(
            "button must be left, right or middle, not {other:?}"
        )),
    }
}

/// The chord `press_keys` takes for a recorded key, if it has a name. The
/// name is the official one of the key table (`Left`, not `ArrowLeft`);
/// `press_keys` still accepts the old names.
fn chord(key_code: u32, shift: bool, ctrl: bool, alt: bool) -> Option<String> {
    let code = KeyCode::from_vk(key_code).filter(|key| key.is_scriptable())?;
    let key = code.name();
    let mut out = String::new();
    for (held, name) in [(ctrl, "Ctrl+"), (shift, "Shift+"), (alt, "Alt+")] {
        if held {
            out.push_str(name);
        }
    }
    out.push_str(key);
    Some(out)
}

/// Standard base64 (padding optional, whitespace ignored).
fn decode_base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => continue,
            _ => return Err("base64: invalid character".to_owned()),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

impl McpServer {
    /// Also keeps `capture_screenshot` baselines as PNG files in `dir`, and
    /// lets `capture_compare` read them in a later run (`None`: memory only).
    /// Development sessions default to `target/mcp-baselines`.
    pub fn set_baseline_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.baseline_dir = dir;
    }

    /// Where baselines are kept on disk, if anywhere.
    pub fn baseline_dir(&self) -> Option<&std::path::Path> {
        self.baseline_dir.as_deref()
    }

    /// The user's own input while a session is recorded (the host calls this
    /// after [`McpHost::set_input_recording`]); ignored otherwise.
    pub fn record_user_input(&mut self, input: &UserInput) {
        if self.recording.as_ref().is_none_or(|r| !r.user) {
            return;
        }
        // Resolved before the recording is borrowed.
        let password = self
            .tree
            .as_ref()
            .is_some_and(|t| t.nodes.values().any(|n| n.is_focused && n.is_password));
        let target = match input {
            UserInput::PointerButton {
                pressed: true,
                x,
                y,
                ..
            } => Some(self.target_at(*x, *y)),
            UserInput::Touch {
                phase: UserTouch::Down,
                x,
                y,
                ..
            } => Some(self.target_at(*x, *y)),
            _ => None,
        };
        let Some(rec) = self.recording.as_mut() else {
            return;
        };
        match input {
            UserInput::PointerMove { x, y } => {
                let Some(down) = rec.down.as_mut() else {
                    return;
                };
                let button = down.button;
                // A jitter around the press (browsers send one) keeps it a click.
                if !down.moved && (x - down.x).hypot(y - down.y) < MOVE_STEP_DP {
                    return;
                }
                if !down.moved {
                    down.moved = true;
                    let (bx, by) = (down.x, down.y);
                    let press = point_args(bx, by, "press", button);
                    rec.push(step("pointer", press));
                    rec.last_move = Some((bx, by));
                }
                let far = rec
                    .last_move
                    .is_none_or(|(lx, ly)| (x - lx).hypot(y - ly) >= MOVE_STEP_DP);
                if far {
                    rec.last_move = Some((*x, *y));
                    rec.push(step("pointer", point_args(*x, *y, "move", button)));
                }
            }
            UserInput::PointerButton {
                pressed: true,
                button,
                x,
                y,
            } => {
                rec.down = Some(Down {
                    button: *button,
                    x: *x,
                    y: *y,
                    target: target.unwrap_or(Json::Null),
                    moved: false,
                    at: iron_engine_core::time::Instant::now(),
                });
            }
            UserInput::PointerButton {
                pressed: false,
                button,
                x,
                y,
            } => match rec.down.take() {
                Some(down)
                    if !down.moved && down.button == *button && down.at.elapsed() >= HOLD =>
                {
                    let held = down.at.elapsed();
                    let mut press =
                        with_field(down.target, down.x, down.y, "action", Json::str("press"));
                    let mut release =
                        with_field(Json::Null, *x, *y, "action", Json::str("release"));
                    if *button != 0 {
                        for args in [&mut press, &mut release] {
                            if let Json::Object(fields) = args {
                                fields.insert("button".to_owned(), Json::str(button_name(*button)));
                            }
                        }
                    }
                    rec.push(step("pointer", press));
                    rec.push(hold_step(held));
                    rec.push(step("pointer", release));
                }
                Some(down) if !down.moved && down.button == *button => {
                    let mut args = match down.target {
                        Json::Object(fields) => fields,
                        _ => Default::default(),
                    };
                    if *button != 0 {
                        args.insert("button".to_owned(), Json::str(button_name(*button)));
                    }
                    rec.push(step("pointer", Json::Object(args)));
                }
                _ => {
                    rec.last_move = None;
                    rec.push(step("pointer", point_args(*x, *y, "release", *button)));
                }
            },
            UserInput::Wheel { x, y, dx, dy } => {
                let merged = rec.steps.last_mut().is_some_and(|last| {
                    let same = last.get("tool").and_then(Json::as_str) == Some("wheel")
                        && last
                            .get("arguments")
                            .and_then(|a| a.get("x"))
                            .and_then(Json::as_f64)
                            == Some(f64::from(*x))
                        && last
                            .get("arguments")
                            .and_then(|a| a.get("y"))
                            .and_then(Json::as_f64)
                            == Some(f64::from(*y));
                    if same {
                        if let Some(Json::Object(fields)) = last_args_mut(last) {
                            for (key, add) in [("dx", *dx), ("dy", *dy)] {
                                if let Some(Json::Number(v)) = fields.get_mut(key) {
                                    *v += f64::from(add);
                                }
                            }
                        }
                    }
                    same
                });
                if !merged {
                    rec.push(step(
                        "wheel",
                        Json::object([
                            ("x", Json::Number(f64::from(*x))),
                            ("y", Json::Number(f64::from(*y))),
                            ("dx", Json::Number(f64::from(*dx))),
                            ("dy", Json::Number(f64::from(*dy))),
                        ]),
                    ));
                }
            }
            UserInput::Key {
                key_code,
                shift,
                ctrl,
                alt,
            } => match chord(*key_code, *shift, *ctrl, *alt) {
                Some(keys) => rec.push(step(
                    "press_keys",
                    Json::object([("keys", Json::String(keys))]),
                )),
                None => rec.note("a key without a name was not recorded"),
            },
            UserInput::Touch { phase, x, y, .. } => {
                record_touch(rec, *phase, *x, *y, target);
            }
            UserInput::Text(text) => {
                if password {
                    rec.note("text typed into a password field was not recorded");
                    return;
                }
                let appended = rec.steps.last_mut().is_some_and(|last| {
                    if last.get("tool").and_then(Json::as_str) != Some("type") {
                        return false;
                    }
                    let Some(Json::Object(fields)) = last_args_mut(last) else {
                        return false;
                    };
                    match fields.get_mut("text") {
                        Some(Json::String(s)) => {
                            s.push_str(text);
                            true
                        }
                        _ => false,
                    }
                });
                if !appended {
                    rec.push(step(
                        "type",
                        Json::object([("text", Json::String(text.clone()))]),
                    ));
                }
            }
        }
    }

    /// A call of this client, recorded when it acts on the app or checks it.
    pub(super) fn note_agent_call(&mut self, name: &str, args: &Json) {
        // What the agent types into a password is the user's secret
        // as much as what the user types: it is not written to the script.
        let masked = self.masked_args(name, args);
        let Some(rec) = self.recording.as_mut().filter(|r| r.agent) else {
            return;
        };
        let replayable = matches!(
            crate::auth::tool_scope(name),
            Some(crate::auth::Scope::Interact | crate::auth::Scope::Environment)
        ) || matches!(name, "wait_for" | "assert" | "wait_for_idle");
        if replayable && name != "run_script" && name != "record" {
            if masked != *args {
                rec.note("text typed into a password field was masked; put the value in before replaying");
            }
            rec.push(step(name, masked));
        }
    }

    /// The press target at a point: `{label}` when one labeled node is
    /// there and its label finds it, else `{x, y}`.
    fn target_at(&self, x: f32, y: f32) -> Json {
        let at = Json::object([
            ("x", Json::Number(f64::from(x))),
            ("y", Json::Number(f64::from(y))),
        ]);
        let Some(tree) = &self.tree else {
            return at;
        };
        let snapshot = iron_engine_core::inspector::Snapshot::capture(tree);
        let Some(node) = snapshot.pick(x, y) else {
            return at;
        };
        let Some(label) = tree
            .nodes
            .get(&WidgetId(node.id))
            .and_then(|n| n.label.clone())
        else {
            return at;
        };
        match self.find_by_label(&label, false, false) {
            Ok(found) if found.id.0 == node.id => Json::object([("label", Json::String(label))]),
            _ => at,
        }
    }

    /// Runs a tool of [`super::TESTER_TOOLS`]; `None` for any other tool.
    pub(super) fn run_tester(
        &mut self,
        host: &mut dyn McpHost,
        name: &str,
        args: &Json,
    ) -> Option<Result<String, String>> {
        Some(match name {
            "pointer" => self.pointer(host, args),
            "wheel" => self.wheel(host, args),
            "touch" => self.touch(host, args),
            "ime" => self.ime(host, args),
            "paste" => self.paste(host, args),
            "drop_files" => self.drop_files(host, args),
            "system_back" => self.system_back(host, args),
            "read_pixel" => self.read_pixel(host, args),
            "read_faults" => read_faults(args),
            "record" => self.record(host, args),
            "type_keys" => self.type_keys(host, args),
            "read_notices" => self.read_notices(),
            "read_text_input" => read_text_input(host),
            "read_feedback" => read_feedback(host, args),
            _ => return None,
        })
    }

    /// Gives the keyboard focus to the node `args` names, if it names one. A
    /// node that refuses it (disabled, hidden) is an error: what the tool
    /// would send goes to the node the user pointed at or to nobody, never
    /// to whatever else had the focus.
    pub(super) fn focus_target(
        &self,
        host: &mut dyn McpHost,
        tool: &str,
        args: &Json,
    ) -> Result<(), String> {
        if super::has_target(args) {
            let node = self.resolve(args)?;
            let (id, disabled) = (node.id, node.is_disabled);
            if !host.dispatch_action(&SemanticAction::Focus(id)) {
                return Err(if disabled {
                    format!("{tool}: node {} is disabled; nothing was sent", id.0)
                } else {
                    format!(
                        "{tool}: node {} could not take the focus (hidden or not focusable); nothing was sent",
                        id.0
                    )
                });
            }
        }
        Ok(())
    }

    fn pointer(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        let (x, y) = self.screen_point(args)?;
        let button = parse_button(args)?;
        let count = args
            .get("count")
            .and_then(Json::as_u64)
            .unwrap_or(1)
            .clamp(1, 3);
        let action = args.get("action").and_then(Json::as_str).unwrap_or("click");
        let mut send = |input| host.inject_pointer_button(input, button, x, y);
        let took = match action {
            "click" => {
                let mut took = send(PointerInput::Move);
                for _ in 0..count {
                    took |= send(PointerInput::Press);
                    took |= send(PointerInput::Release);
                }
                took
            }
            "press" => send(PointerInput::Move) | send(PointerInput::Press),
            "release" => send(PointerInput::Move) | send(PointerInput::Release),
            "move" => send(PointerInput::Move),
            other => {
                return Err(format!(
                    "action must be click, press, release or move, not {other:?}"
                ))
            }
        };
        if took {
            Ok(format!("pointer {action} {button:?} at {x},{y}"))
        } else {
            Err(format!(
                "pointer: nothing took the {button:?} button at {x},{y}"
            ))
        }
    }

    fn wheel(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        let (x, y) = self.screen_point(args)?;
        let delta = |key: &str| args.get(key).and_then(Json::as_f64).unwrap_or(0.0) as f32;
        let (dx, dy) = (delta("dx"), delta("dy"));
        if dx == 0.0 && dy == 0.0 {
            return Err("give dx or dy".to_owned());
        }
        if host.inject_wheel_xy(x, y, dx, dy) {
            Ok(format!("wheel {dx},{dy} at {x},{y}"))
        } else {
            Err(format!("wheel: nothing under {x},{y} scrolled"))
        }
    }

    fn touch(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        let (x, y) = self.screen_point(args)?;
        let finger = args.get("finger").and_then(Json::as_u64).unwrap_or(1);
        let gesture = args.get("gesture").and_then(Json::as_str).unwrap_or("tap");
        let took = match gesture {
            "tap" => {
                host.inject_touch(finger, TouchPhase::Down, x, y)
                    | host.inject_touch(finger, TouchPhase::Up, x, y)
            }
            "swipe" => {
                let to = self.screen_point(args.get("to").ok_or("to is required for a swipe")?)?;
                let steps = args
                    .get("steps")
                    .and_then(Json::as_u64)
                    .unwrap_or(8)
                    .clamp(1, 100) as u32;
                let mut took = host.inject_touch(finger, TouchPhase::Down, x, y);
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    took |= host.inject_touch(
                        finger,
                        TouchPhase::Move,
                        x + (to.0 - x) * t,
                        y + (to.1 - y) * t,
                    );
                }
                took | host.inject_touch(finger, TouchPhase::Up, to.0, to.1)
            }
            "down" => host.inject_touch(finger, TouchPhase::Down, x, y),
            "move" => host.inject_touch(finger, TouchPhase::Move, x, y),
            "up" => host.inject_touch(finger, TouchPhase::Up, x, y),
            "cancel" => host.inject_touch(finger, TouchPhase::Cancel, x, y),
            other => {
                return Err(format!(
                    "gesture must be tap, swipe, down, move, up or cancel, not {other:?}"
                ))
            }
        };
        if took {
            Ok(format!("touch {gesture} at {x},{y}"))
        } else {
            Err(format!("touch: nothing took the {gesture} at {x},{y}"))
        }
    }

    fn ime(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        let composition = args.get("composition").and_then(Json::as_str);
        let commit = args.get("commit").and_then(Json::as_str);
        if composition.is_none() && commit.is_none() {
            return Err("give composition, commit or both".to_owned());
        }
        self.focus_target(host, "ime", args)?;
        let mut took = false;
        if let Some(text) = composition {
            took |= host.inject_preedit(text.to_owned(), Some((text.len(), text.len())));
        }
        if let Some(text) = commit {
            // An input method clears its composition before committing.
            took |= host.inject_preedit(String::new(), None);
            took |= host.inject_text(text.to_owned());
        }
        if took {
            Ok("ime ok".to_owned())
        } else {
            Err("ime: nothing took the composition (focus a text field)".to_owned())
        }
    }

    fn paste(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        let text = args
            .get("text")
            .and_then(Json::as_str)
            .ok_or("text is required")?;
        if text.len() > 100_000 {
            return Err("text too long".to_owned());
        }
        self.focus_target(host, "paste", args)?;
        let previous = host.clipboard_text()?;
        host.set_clipboard_text(text)?;
        let took = host.inject_key(86, true);
        // The user's clipboard comes back whatever happened.
        let restored = host.set_clipboard_text(&previous);
        restored.map_err(|e| format!("paste: the clipboard was not restored: {e}"))?;
        if took {
            Ok(format!("pasted {} character(s)", text.chars().count()))
        } else {
            Err("paste: nothing took Ctrl+V (focus a text field)".to_owned())
        }
    }

    fn drop_files(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        let (x, y) = self.screen_point(args)?;
        let files = args
            .get("files")
            .and_then(Json::as_array)
            .filter(|f| !f.is_empty() && f.len() <= 64)
            .ok_or("files: give 1 to 64 files")?;
        let mut paths = Vec::with_capacity(files.len());
        // The ones this call stashed (the agent's own paths are not ours).
        let mut stashed = Vec::new();
        for file in files {
            if let Some(path) = file.get("path").and_then(Json::as_str) {
                paths.push(path.to_owned());
                continue;
            }
            let name = file
                .get("name")
                .and_then(Json::as_str)
                .ok_or("each file needs a path, or a plain name and base64")?;
            super::dev::plain_file_name("file name", name, 255)?;
            let data = file
                .get("base64")
                .and_then(Json::as_str)
                .ok_or("base64 is required with name")?;
            let bytes = decode_base64(data)?;
            let path = host.stash_file(name, bytes)?;
            self.state
                .stashed
                .push((self.request_channel(), path.clone()));
            stashed.push(path.clone());
            paths.push(path);
        }
        let mut took = false;
        for path in &paths {
            took |= host.inject_file(FileInput::Hover(path.clone()), x, y);
        }
        if args.get("cancel").and_then(Json::as_bool) == Some(true) {
            host.inject_file(FileInput::Cancel, x, y);
            // Nobody will take what was only dragged over the window.
            for path in &stashed {
                crate::runtime::release_stash(path);
            }
            self.state.stashed.retain(|(_, p)| !stashed.contains(p));
            return Ok(format!(
                "dragged {} file(s) over {x},{y} and left",
                paths.len()
            ));
        }
        for path in &paths {
            took |= host.inject_file(FileInput::Drop(path.clone()), x, y);
        }
        if took {
            Ok(format!("dropped {} file(s) at {x},{y}", paths.len()))
        } else {
            Err("drop_files: this host cannot take dropped files".to_owned())
        }
    }

    fn read_pixel(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        let points: Vec<Json> = match args.get("points").and_then(Json::as_array) {
            Some(points) => points.iter().take(256).cloned().collect(),
            None => vec![args.clone()],
        };
        let (width, height, rgba) = self.grab(host)?;
        let scale = host.scale_factor();
        let mut out = Vec::with_capacity(points.len());
        for p in &points {
            let coord = |key: &str| {
                p.get(key)
                    .and_then(Json::as_f64)
                    .ok_or(format!("{key} is required"))
            };
            let (x, y) = (coord("x")?, coord("y")?);
            let (px, py) = (
                (x * f64::from(scale)).floor(),
                (y * f64::from(scale)).floor(),
            );
            if px < 0.0 || py < 0.0 || px >= f64::from(width) || py >= f64::from(height) {
                return Err(format!(
                    "{x},{y} is outside the {width}x{height} px capture"
                ));
            }
            let i = ((py as usize) * width as usize + px as usize) * 4;
            let c: [u8; 4] = rgba
                .get(i..i + 4)
                .and_then(|c| c.try_into().ok())
                .ok_or("capture too short")?;
            let [r, g, b, a] = c;
            out.push(Json::object([
                ("x", Json::Number(x)),
                ("y", Json::Number(y)),
                (
                    "color",
                    Json::String(format!("#{r:02x}{g:02x}{b:02x}{a:02x}")),
                ),
            ]));
        }
        Ok(Json::Array(out).to_text())
    }

    fn record(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        match args
            .get("action")
            .and_then(Json::as_str)
            .unwrap_or("status")
        {
            "start" => {
                if self.recording.is_some() {
                    return Err("already recording; stop first".to_owned());
                }
                let user = host.set_input_recording(true);
                let (state, kept_out) = iron_engine_core::core::hot_state::capture_public_state();
                let mut rec = Recording {
                    channel: self.request_channel(),
                    agent: args.get("agent").and_then(Json::as_bool).unwrap_or(true),
                    user,
                    state: (!state.is_empty()).then(|| {
                        Json::object(
                            state
                                .entries()
                                .map(|(name, text)| (name.clone(), Json::str(text.as_str()))),
                        )
                    }),
                    ..Recording::default()
                };
                if !kept_out.is_empty() {
                    rec.note(&format!(
                        "secret state left out of the starting state: {}",
                        kept_out.join(", ")
                    ));
                }
                if !user {
                    rec.note(
                        "this host cannot hand over the user's input; only calls are recorded",
                    );
                }
                self.recording = Some(rec);
                Ok(if user {
                    "recording the user's input and this client's calls; use the app, then call record with action \"stop\"".to_owned()
                } else {
                    "recording this client's calls only (this host cannot hand over the user's input)".to_owned()
                })
            }
            "stop" => {
                let rec = self.recording.take().ok_or("not recording")?;
                host.set_input_recording(false);
                let mut notes = rec.notes;
                if rec.truncated {
                    notes.push(format!("only the first {MAX_RECORDED} steps were kept"));
                }
                let mut out = vec![
                    ("steps", Json::Array(rec.steps)),
                    (
                        "notes",
                        Json::Array(notes.into_iter().map(Json::String).collect()),
                    ),
                ];
                // The state the recording started from: run_script and
                // iron test write it back before the first step, so the
                // steps run where they were recorded.
                if let Some(state) = rec.state {
                    out.push(("state", state));
                }
                Ok(Json::object(out).to_text())
            }
            "status" => Ok(match &self.recording {
                Some(rec) => format!(
                    "recording: {} step(s), user input {}",
                    rec.steps.len(),
                    if rec.user { "on" } else { "off" }
                ),
                None => "not recording".to_owned(),
            }),
            other => Err(format!(
                "action must be start, stop or status, not {other:?}"
            )),
        }
    }
}

fn point_args(x: f32, y: f32, action: &str, button: u8) -> Json {
    let mut fields = std::collections::BTreeMap::from([
        ("action".to_owned(), Json::str(action)),
        ("x".to_owned(), Json::Number(f64::from(x))),
        ("y".to_owned(), Json::Number(f64::from(y))),
    ]);
    if button != 0 {
        fields.insert("button".to_owned(), Json::str(button_name(button)));
    }
    Json::Object(fields)
}

fn last_args_mut(step: &mut Json) -> Option<&mut Json> {
    match step {
        Json::Object(fields) => fields.get_mut("arguments"),
        _ => None,
    }
}

fn system_back(host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
    if args.get("cancel").and_then(Json::as_bool) == Some(true) {
        let took = host.system_back(BackGesture::Cancel)?;
        return Ok(format!(
            "back gesture cancelled ({})",
            if took {
                "restored"
            } else {
                "nothing previewed it"
            }
        ));
    }
    if let Some(progress) = args.get("progress").and_then(Json::as_f64) {
        let took = host.system_back(BackGesture::Progress(progress.clamp(0.0, 1.0) as f32))?;
        return Ok(if took {
            format!("back gesture at {progress}: the top modal previews its exit")
        } else {
            "back gesture: nothing previews it (the platform shows its own)".to_owned()
        });
    }
    Ok(if host.system_back(BackGesture::Commit)? {
        "back closed the open dialog, sheet or menu".to_owned()
    } else {
        "back: nothing was open to close (the platform would leave the screen)".to_owned()
    })
}

/// `read_text_input`: the focused text field as the platform's keyboard
/// receives it. Only where the caret is and what the field expects; never
/// its text.
fn read_text_input(host: &mut dyn McpHost) -> Result<String, String> {
    let state = host
        .text_input_state()
        .ok_or("this host does not report text input")?;
    let Some(state) = state else {
        return Ok(Json::object([("focused", Json::Bool(false))]).to_text());
    };
    let traits = state.traits;
    let number = |value: f32| Json::Number(f64::from(value));
    Ok(Json::object([
        ("focused", Json::Bool(true)),
        ("id", Json::Number(state.widget.0 as f64)),
        (
            "caret",
            Json::object([
                ("x", number(state.caret.x)),
                ("y", number(state.caret.y)),
                ("width", number(state.caret.width)),
                ("height", number(state.caret.height)),
            ]),
        ),
        ("keyboard", Json::str(traits.keyboard.name())),
        (
            "autofill",
            traits
                .autofill
                .map_or(Json::Null, |hint| Json::str(hint.name())),
        ),
        ("enter", Json::str(traits.resolved_enter().name())),
        ("capitalization", Json::str(traits.capitalization.name())),
        ("autocorrect", Json::Bool(traits.allows_autocorrect())),
        ("multiline", Json::Bool(traits.multiline)),
        ("secret", Json::Bool(traits.is_secret())),
    ])
    .to_text())
}

/// `read_feedback`: the feedback the app asked for and what became of it.
fn read_feedback(host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
    let since = match args.get("since") {
        None | Some(Json::Null) => 0,
        Some(value) => value
            .as_u64()
            .ok_or("read_feedback: since must be a whole number (a seq)")?,
    };
    let report = host
        .feedback_report(since)
        .ok_or("this host has no feedback service")?;
    let records = report
        .records
        .iter()
        .map(|record| {
            Json::object([
                ("seq", Json::Number(record.seq as f64)),
                ("kind", Json::str(record.kind.name())),
                ("haptic", Json::str(record.haptic.name())),
                ("sound", Json::str(record.sound.name())),
            ])
        })
        .collect();
    Ok(Json::object([
        (
            "settings",
            Json::object([
                ("enabled", Json::Bool(report.settings.enabled)),
                ("haptics", Json::Bool(report.settings.haptics)),
                ("sounds", Json::Bool(report.settings.sounds)),
            ]),
        ),
        ("total", Json::Number(report.total as f64)),
        ("records", Json::Array(records)),
    ])
    .to_text())
}

fn read_faults(args: &Json) -> Result<String, String> {
    let ignore: Vec<&str> = args
        .get("ignore")
        .and_then(Json::as_array)
        .map(|kinds| kinds.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    let faults = match faults_json() {
        Json::Array(all) => Json::Array(
            all.into_iter()
                .filter(|f| {
                    !f.get("kind")
                        .and_then(Json::as_str)
                        .is_some_and(|k| ignore.contains(&k))
                })
                .collect(),
        ),
        other => other,
    };
    let none = faults.as_array().is_none_or(<[Json]>::is_empty);
    let expect_none = args.get("expect_none").and_then(Json::as_bool) == Some(true);
    let hangs = iron_engine_runtime::observe::hangs();
    let longest = hangs
        .iter()
        .filter_map(|hang| hang.duration_ms)
        .fold(0.0, f64::max);
    let max_hang = match args.get("max_hang_ms") {
        Some(limit) => Some(limit.as_f64().ok_or("max_hang_ms is a number")?),
        None => None,
    };
    if args.get("clear").and_then(Json::as_bool) == Some(true) {
        iron_engine_runtime::observe::clear_faults();
        iron_engine_runtime::observe::clear_hangs();
    }
    let watch = Json::object([
        (
            "watching",
            Json::Bool(iron_engine_runtime::observe::watching_hangs()),
        ),
        (
            "limit_ms",
            Json::Number(iron_engine_runtime::observe::hang_limit().as_secs_f64() * 1000.0),
        ),
    ]);
    let text = Json::object([
        ("faults", faults),
        ("hangs", Json::Array(hangs.iter().map(hang_json).collect())),
        ("hang_watch", watch),
    ])
    .to_text();
    if expect_none && !none {
        Err(format!("faults happened: {text}"))
    } else if max_hang.is_some_and(|limit| longest > limit) {
        Err(format!(
            "the UI thread hung for {longest:.0} ms, over max_hang_ms: {text}"
        ))
    } else {
        Ok(text)
    }
}

/// One hang of the UI thread, for `read_faults`.
fn hang_json(hang: &iron_engine_runtime::observe::HangIncident) -> Json {
    use iron_engine_runtime::observe::HangStack;
    let list = |items: &[String]| Json::Array(items.iter().map(Json::str).collect());
    let (stack, no_stack) = match &hang.stack {
        HangStack::Frames(frames) => (list(frames), Json::Null),
        HangStack::Unavailable(why) => (Json::Array(Vec::new()), Json::str(*why)),
    };
    Json::object([
        ("at_ms", Json::Number(hang.at_ms)),
        (
            "duration_ms",
            hang.duration_ms
                .map_or(Json::Null, |ms| Json::Number((ms * 10.0).round() / 10.0)),
        ),
        ("limit_ms", Json::Number(hang.limit_ms)),
        ("cause", Json::str(hang.cause.as_str())),
        ("doing", Json::str(hang.doing)),
        ("detail", hang.detail.map_or(Json::Null, Json::str)),
        ("page", hang.page.as_deref().map_or(Json::Null, Json::str)),
        ("operations", list(&hang.operations)),
        ("components", list(&hang.components)),
        ("stack", stack),
        ("no_stack", no_stack),
        ("message", Json::String(hang.message())),
    ])
}

/// The faults as JSON, for `read_logs`.
pub(super) fn faults_json() -> Json {
    Json::Array(
        iron_engine_runtime::observe::faults()
            .into_iter()
            .map(|f| {
                Json::object([
                    ("at_ms", Json::Number(f.at_ms)),
                    ("kind", Json::str(f.kind)),
                    ("message", Json::String(f.message)),
                ])
            })
            .collect(),
    )
}

impl McpServer {
    /// [`point`](Self::point), refused when it falls outside the window: a
    /// real pointer cannot reach a node scrolled out of view, and input sent
    /// there would be lost without a word.
    pub(super) fn screen_point(&self, args: &Json) -> Result<(f32, f32), String> {
        let (x, y) = self.point(args)?;
        let window = self
            .tree
            .as_ref()
            .and_then(|t| t.root.as_ref())
            .map(|r| r.bounds);
        if let Some(w) = window.filter(|w| w.width > 0.0 && w.height > 0.0) {
            let inside = x >= w.x && y >= w.y && x < w.x + w.width && y < w.y + w.height;
            if !inside {
                return Err(format!(
                    "{x},{y} is outside the window ({}x{} dp): scroll the node into view first",
                    w.width, w.height
                ));
            }
        }
        Ok((x, y))
    }
}

/// The command an app registers for its own Back (screen navigation), run
/// by `system_back` when no dialog, sheet or menu takes Back: on Android the
/// platform hands Back to the app, which goes back a screen.
pub const SYSTEM_BACK_COMMAND: &str = "system.back";

impl McpServer {
    fn system_back(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<String, String> {
        let gesture = args.get("cancel").is_some() || args.get("progress").is_some();
        let answer = system_back(host, args)?;
        if gesture || answer.starts_with("back closed") {
            return Ok(answer);
        }
        let ran = self
            .hooks
            .commands
            .as_ref()
            .is_some_and(|registry| registry.run(SYSTEM_BACK_COMMAND));
        if ran {
            host.request_frame();
            Ok(format!(
                "back: no dialog was open; the app's {SYSTEM_BACK_COMMAND} command handled it"
            ))
        } else {
            Ok(answer)
        }
    }
}

fn touch_args(gesture: &str, x: f32, y: f32) -> Json {
    Json::object([
        ("gesture", Json::str(gesture)),
        ("x", Json::Number(f64::from(x))),
        ("y", Json::Number(f64::from(y))),
    ])
}

/// A finger of the user: a tap (by label when it can) unless it moves past
/// the jitter, then down, moves and up.
fn record_touch(rec: &mut Recording, phase: UserTouch, x: f32, y: f32, target: Option<Json>) {
    match phase {
        UserTouch::Down => {
            rec.finger = Some(Down {
                button: 0,
                x,
                y,
                target: target.unwrap_or(Json::Null),
                moved: false,
                at: iron_engine_core::time::Instant::now(),
            });
        }
        UserTouch::Move => {
            let Some(down) = rec.finger.as_mut() else {
                return;
            };
            if !down.moved && (x - down.x).hypot(y - down.y) < MOVE_STEP_DP {
                return;
            }
            if !down.moved {
                down.moved = true;
                let (dx, dy) = (down.x, down.y);
                rec.push(step("touch", touch_args("down", dx, dy)));
                rec.last_move = Some((dx, dy));
            }
            let far = rec
                .last_move
                .is_none_or(|(lx, ly)| (x - lx).hypot(y - ly) >= MOVE_STEP_DP);
            if far {
                rec.last_move = Some((x, y));
                rec.push(step("touch", touch_args("move", x, y)));
            }
        }
        UserTouch::Up | UserTouch::Cancel => {
            let Some(down) = rec.finger.take() else {
                return;
            };
            if down.moved {
                rec.last_move = None;
                let gesture = if phase == UserTouch::Up {
                    "up"
                } else {
                    "cancel"
                };
                rec.push(step("touch", touch_args(gesture, x, y)));
            } else if phase == UserTouch::Up && down.at.elapsed() >= HOLD {
                let held = down.at.elapsed();
                rec.push(step(
                    "touch",
                    with_field(down.target, down.x, down.y, "gesture", Json::str("down")),
                ));
                rec.push(hold_step(held));
                rec.push(step("touch", touch_args("up", x, y)));
            } else if phase == UserTouch::Up {
                let args = match down.target {
                    Json::Null => Json::object([
                        ("x", Json::Number(f64::from(down.x))),
                        ("y", Json::Number(f64::from(down.y))),
                    ]),
                    target => target,
                };
                rec.push(step("touch", args));
            }
        }
    }
}

/// Input tools that act on a point of the screen.
pub(super) fn is_screen_input(name: &str) -> bool {
    matches!(name, "pointer" | "touch" | "wheel" | "drop_files")
}

/// Frames a node may take to scroll into view before the input runs anyway.
pub(super) const REVEAL_FRAMES: u32 = 60;

impl McpServer {
    /// The node `args` names when it lies outside the window.
    fn out_of_view(&self, args: &Json) -> Option<WidgetId> {
        if !super::has_target(args) {
            return None;
        }
        let node = self.resolve(args).ok()?;
        let b = node.bounds;
        let (x, y) = (b.x + b.width * 0.5, b.y + b.height * 0.5);
        let w = self.tree.as_ref()?.root.as_ref()?.bounds;
        let inside = x >= w.x && y >= w.y && x < w.x + w.width && y < w.y + w.height;
        (!inside).then_some(node.id)
    }

    /// One frame of an input on a node: scrolls the node into view first,
    /// as a person would, then answers; `None` to wait for another frame.
    pub(super) fn screen_input_step(
        &mut self,
        host: &mut dyn McpHost,
        name: &str,
        args: &Json,
        pending: &mut super::Pending,
    ) -> Option<Result<String, String>> {
        match self.out_of_view(args) {
            Some(id) if pending.waited < REVEAL_FRAMES => {
                if !pending.started {
                    pending.started = true;
                    if !host.reveal(id) {
                        // Nothing can scroll it: the input says why.
                        return self.run_tester(host, name, args);
                    }
                }
                None
            }
            _ if name == "pointer" && hold_frames(args) > 0 => self.held_click(host, args, pending),
            _ => self.run_tester(host, name, args),
        }
    }

    /// A click as a hand makes it: press, hold the button down for some
    /// frames (the app may draw, animate or rebuild meanwhile), release.
    ///
    /// It always releases, the way the real host does: a widget that reacts
    /// only to the full `Click` (an image with a tap handler) takes nothing
    /// on the press, yet the interaction manager records it as the press
    /// target and sends it the `Click` on release. The answer is an error
    /// only when neither the press nor the release was taken, and even then
    /// the button is up again.
    fn held_click(
        &mut self,
        host: &mut dyn McpHost,
        args: &Json,
        pending: &mut super::Pending,
    ) -> Option<Result<String, String>> {
        let (x, y) = match self.screen_point(args) {
            Ok(point) => point,
            Err(why) => return Some(Err(why)),
        };
        let button = match parse_button(args) {
            Ok(button) => button,
            Err(why) => return Some(Err(why)),
        };
        match pending.held {
            None => {
                host.inject_pointer_button(PointerInput::Move, button, x, y);
                pending.press_took = host.inject_pointer_button(PointerInput::Press, button, x, y);
                pending.held = Some(0);
                None
            }
            Some(frames) if frames + 1 < hold_frames(args) => {
                pending.held = Some(frames + 1);
                None
            }
            Some(frames) => {
                let released = host.inject_pointer_button(PointerInput::Release, button, x, y);
                pending.held = None;
                Some(if pending.press_took || released {
                    Ok(format!(
                        "pointer click {button:?} at {x},{y}, held {} frame(s)",
                        frames + 1
                    ))
                } else {
                    Err(format!(
                        "pointer: nothing took the {button:?} button at {x},{y}"
                    ))
                })
            }
        }
    }

    /// A click cancelled while its button is down lets go of it.
    pub(super) fn release_held(&mut self, host: &mut dyn McpHost, args: &Json) {
        if hold_frames(args) == 0 {
            return;
        }
        if let (Ok(button), Ok((x, y))) = (parse_button(args), self.screen_point(args)) {
            host.inject_pointer_button(PointerInput::Release, button, x, y);
        }
    }
}

/// Frames a `pointer` click holds the button (`hold_ms`, default 120 ms, at
/// least 3 frames); 0 for presses, releases, moves and double clicks.
fn hold_frames(args: &Json) -> u32 {
    let action = args.get("action").and_then(Json::as_str).unwrap_or("click");
    let count = args.get("count").and_then(Json::as_u64).unwrap_or(1);
    let ms = args
        .get("hold_ms")
        .and_then(Json::as_f64)
        .unwrap_or(120.0)
        .clamp(0.0, 5000.0);
    if action != "click" || count != 1 || ms <= 0.0 {
        return 0;
    }
    ((ms / (1000.0 / 60.0)).ceil() as u32).max(3)
}

impl McpServer {
    /// `type_keys`: each character as a keyboard types it (key down,
    /// text, key up), into the focused node or the node given.
    pub(super) fn type_keys(
        &mut self,
        host: &mut dyn McpHost,
        args: &Json,
    ) -> Result<String, String> {
        let text = args
            .get("text")
            .and_then(Json::as_str)
            .ok_or("text is required")?;
        if text.chars().count() > 2000 {
            return Err("text too long".to_owned());
        }
        self.focus_target(host, "type_keys", args)?;
        let mut took = false;
        for c in text.chars() {
            let code = match c {
                'a'..='z' => u32::from(c.to_ascii_uppercase()),
                'A'..='Z' | '0'..='9' | ' ' => u32::from(c),
                _ => 0,
            };
            let shift = c.is_ascii_uppercase();
            if code != 0 {
                if shift {
                    let mods = super::KeyModifiers {
                        shift: true,
                        ..Default::default()
                    };
                    took |= host.inject_key_with(code, mods);
                } else {
                    took |= host.inject_key(code, false);
                }
            }
            took |= host.inject_text(c.to_string());
        }
        if took {
            Ok(format!("typed {} key(s)", text.chars().count()))
        } else {
            Err("type_keys: nothing took the keys (focus a text field)".to_owned())
        }
    }
}

impl McpServer {
    /// `read_notices`: what the app tells the user right now.
    pub(super) fn read_notices(&self) -> Result<String, String> {
        use iron_engine_core::core::accessibility::AccessibleLive;
        let tree = self.tree.as_ref().ok_or("no frame yet")?;
        let notices: Vec<Json> =
            super::tree_order(tree)
                .iter()
                .filter_map(|id| tree.nodes.get(id))
                .filter(|n| {
                    n.role.default_live().is_some()
                        || matches!(
                            n.live,
                            Some(AccessibleLive::Polite | AccessibleLive::Assertive)
                        )
                })
                .filter(|n| n.label.as_deref().is_some_and(|l| !l.is_empty()) || n.value.is_some())
                .map(|n| {
                    let text = [n.label.clone(), n.value.clone()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(" ");
                    Json::object([
                        ("id", Json::Number(n.id.0 as f64)),
                        ("role", Json::str(n.role.short())),
                        ("text", Json::String(text)),
                        (
                            "live",
                            Json::String(n.live.map_or_else(
                                || "off".to_owned(),
                                |l| format!("{l:?}").to_lowercase(),
                            )),
                        ),
                    ])
                })
                .collect();
        Ok(Json::object([("notices", Json::Array(notices))]).to_text())
    }
}

#[cfg(test)]
mod chord_tests {
    use super::chord;

    #[test]
    fn the_recorder_writes_the_official_key_names() {
        assert_eq!(chord(37, false, false, false).as_deref(), Some("Left"));
        assert_eq!(chord(38, false, false, false).as_deref(), Some("Up"));
        assert_eq!(chord(39, false, false, false).as_deref(), Some("Right"));
        assert_eq!(
            chord(40, true, true, false).as_deref(),
            Some("Ctrl+Shift+Down")
        );
        assert_eq!(chord(13, false, false, false).as_deref(), Some("Enter"));
        assert_eq!(chord(115, false, false, true).as_deref(), Some("Alt+F4"));
        assert_eq!(chord(65, false, true, false).as_deref(), Some("Ctrl+A"));
        assert_eq!(chord(48, false, false, false).as_deref(), Some("0"));
        assert_eq!(
            chord(188, false, true, false).as_deref(),
            Some("Ctrl+Comma")
        );
    }

    #[test]
    fn the_recorder_still_skips_what_it_never_wrote() {
        // Shift, Ctrl, Alt, Caps Lock, the keypad, the browser keys, Process
        // and codes the table does not know.
        for vk in [0, 16, 17, 18, 20, 91, 96, 106, 144, 166, 167, 229, 300] {
            assert_eq!(chord(vk, false, false, false), None, "vk {vk}");
        }
    }
}
