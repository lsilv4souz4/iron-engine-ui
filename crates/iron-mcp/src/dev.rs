//! Development tools of [`super::DEV_TOOLS`]: screenshots and visual
//! comparison, waiting and asserting on the tree, scripts, environment,
//! logs, the guardian report and the pointer. A child module of `server`, so
//! every step goes through the same authorization as a direct call.

use super::{
    act, all_tools, text_content, EnvironmentChange, McpHost, McpServer, Pending, PointerInput,
    Reply,
};
use crate::json::Json;
use iron_components::security::AuditKind;
use iron_engine_core::core::accessibility::{
    AccessibilityTree, AccessibleNode, AccessibleToggled, SemanticAction,
};
use iron_engine_core::core::widget::WidgetId;

/// Steps a script may hold (a recorded session fits).
const MAX_STEPS: usize = super::tester::MAX_RECORDED;
/// Baselines kept for `capture_compare` (the oldest goes first).
const MAX_BASELINES: usize = 16;
/// Frames `wait_for` waits by default and at most.
const WAIT_FRAMES: (u64, u64) = (120, 600);
/// Frames `wait_for_idle` waits by default and at most.
const IDLE_FRAMES: (u64, u64) = (240, 1200);

/// What the tools keep between calls (one field of the server, so a new
/// measure or clean-up has one place to live).
#[derive(Default)]
pub(super) struct ToolState {
    /// The password fields seen: what is typed into them stays out of
    /// confirmations and recordings.
    pub(super) secrets: Secrets,
    /// A tool froze the clock (`clock freeze`): the end of that client's
    /// session thaws it. A clock the app froze itself is not touched.
    /// Each of these holds the push channel of the client that
    /// turned it on, and only the end of that client's session undoes it.
    pub(super) froze_clock: Option<u64>,
    /// A tool turned the per-frame rebuild on (`set_system stress_rebuild`).
    pub(super) stress_on: Option<u64>,
    /// The first point of `assert_perf`'s measures between two points, and
    /// the client that set it.
    pub(super) perf_mark: Option<super::automation::PerfMark>,
    pub(super) perf_owner: u64,
    /// Readings and runs of `read_metrics` and `compare_metrics`.
    pub(super) metrics: super::metrics::MetricsState,
    /// The temporary files of `drop_files` not let go of yet, by client.
    pub(super) stashed: Vec<(u64, String)>,
    /// The captures of `lifecycle save_state`, by name.
    pub(super) states: super::app_state::SavedStates,
}

/// The password fields the server has seen in the frames it built.
/// What an agent types into one is never shown (the confirmation) and never
/// recorded (`record`). Kept apart from the tree, which is dropped when
/// nothing waits for a frame.
#[derive(Default)]
pub(super) struct Secrets {
    ids: Vec<WidgetId>,
    labels: Vec<String>,
    /// The node with the keyboard focus is a password field.
    focused: bool,
}

impl Secrets {
    /// Learns the password fields of a frame.
    pub(super) fn learn(&mut self, tree: &AccessibilityTree) {
        self.ids.clear();
        self.labels.clear();
        self.focused = false;
        for node in tree.nodes.values().filter(|n| n.is_password) {
            self.ids.push(node.id);
            self.focused |= node.is_focused;
            if let Some(label) = node.label.as_deref().filter(|l| !l.is_empty()) {
                self.labels.push(label.to_lowercase());
            }
        }
    }

    /// Whether a call aimed at `args` (a node, or the focused one) reaches a
    /// password field, as far as the frames seen tell.
    fn reached_by(&self, args: &Json) -> bool {
        if let Some(id) = args.get("id").and_then(Json::as_u64) {
            return self.ids.iter().any(|known| known.0 == id);
        }
        if let Some(label) = args.get("label").and_then(Json::as_str) {
            let label = label.to_lowercase();
            return !label.is_empty() && self.labels.iter().any(|known| known.contains(&label));
        }
        if super::has_target(args) {
            return false;
        }
        self.focused
    }
}

/// Arguments that carry what the user would type.
const TYPED_FIELDS: [&str; 3] = ["text", "composition", "commit"];

/// Tools that type their arguments into a field.
fn types_text(tool: &str) -> bool {
    matches!(tool, "type" | "type_keys" | "paste" | "ime")
}

/// The one rule for a file name an agent gives (a baseline, a dropped
/// file): plain, with nothing a file system reads as more than a name. A
/// device name of Windows (`CON`, `NUL`, `COM1`... with or without an
/// extension) and a data stream (`a.txt:s`) are refused on every system, so
/// a script written on one runs on all.
pub(super) fn plain_file_name(what: &str, name: &str, max_chars: usize) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("{what} {name:?}: {why}"));
    if name.is_empty() || name.chars().count() > max_chars {
        return refuse(&format!("give 1 to {max_chars} characters"));
    }
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    }) {
        return refuse("no control characters and none of < > : \" / \\ | ? *");
    }
    if name.starts_with('.') || name.ends_with('.') || name.ends_with(' ') {
        return refuse("it cannot start with a dot or end with a dot or a space");
    }
    // Windows reads the part before the first dot as the device name.
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let upper = stem.to_uppercase();
    let numbered = |prefix: &str| {
        upper.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(
                (chars.next(), chars.next()),
                (Some('0'..='9' | '¹' | '²' | '³'), None)
            )
        })
    };
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT")
    {
        return refuse("a reserved device name on Windows");
    }
    Ok(())
}

impl McpServer {
    /// The client is gone (its stdio closed, its connection dropped, a host
    /// that knows says so): undoes what it left on. The clock it froze runs
    /// again, the recording stops (and the host stops handing over input,
    /// which builds the semantic tree every frame), the stress rebuild it
    /// turned on goes off, the calls waiting for it or for the user are
    /// dropped, the notification streams end and the temporary files of
    /// `drop_files` are deleted.
    /// What the app set for itself is left alone: only what a tool did is
    /// undone. Calling it again changes nothing.
    pub fn end_session(&mut self, host: &mut dyn McpHost) {
        self.end_owned(host, None);
    }

    /// [`end_session`](Self::end_session) of one client, the one on
    /// push channel `channel` (an HTTP session, a stdio pipe): only what
    /// that client turned on is undone; the other clients keep theirs.
    pub fn end_session_of(&mut self, host: &mut dyn McpHost, channel: u64) {
        self.end_owned(host, Some(channel));
    }

    /// Undoes what the client on `only` turned on (every client: `None`).
    fn end_owned(&mut self, host: &mut dyn McpHost, only: Option<u64>) {
        let mine = move |owner: u64| only.is_none_or(|channel| channel == owner);
        let mut undone: Vec<&str> = Vec::new();
        if self.state.froze_clock.is_some_and(mine) {
            self.state.froze_clock = None;
            iron_engine_runtime::conductor::resume_time();
            undone.push("clock");
        }
        if self.recording.as_ref().is_some_and(|r| mine(r.channel())) {
            self.recording = None;
            host.set_input_recording(false);
            undone.push("recording");
        }
        if self.state.stress_on.is_some_and(mine) {
            self.state.stress_on = None;
            // The host may refuse; the session is over either way.
            let _ = host.set_stress_rebuild(false);
            undone.push("stress rebuild");
        }
        // Its calls still waiting (a held button is let go).
        if self.cancel_where(host, |_, _, channel| mine(channel)) > 0 {
            undone.push("waiting calls");
        }
        // The notification streams end (a listen stream with its
        // result) and the subscriptions are forgotten.
        if self.end_listeners(only) {
            undone.push("subscriptions");
        }
        if self.state.perf_mark.is_some() && mine(self.state.perf_owner) {
            self.state.perf_mark = None;
        }
        if mine(self.state.metrics.owner) {
            self.state.metrics.forget_start();
        }
        match only {
            None => {
                // Caches of the frames, shared by every client.
                self.tree = None;
                self.revisions.forget_structures();
                self.frame_image = None;
                self.state.stashed.clear();
                crate::runtime::release_stashed_files();
            }
            Some(channel) => {
                for (_, path) in self.state.stashed.iter().filter(|(c, _)| *c == channel) {
                    crate::runtime::release_stash(path);
                }
                self.state.stashed.retain(|(c, _)| *c != channel);
            }
        }
        self.wants_frames = !self.pending.is_empty();
        if !undone.is_empty() {
            self.config.audit.record(
                AuditKind::McpCall,
                &format!("session ended; undid: {}", undone.join(", ")),
            );
        }
    }

    /// What the user reads before approving `name`: the tool and its
    /// arguments in full (passwords masked), and for `run_script` every
    /// step in order. Never cut: the confirmation scrolls.
    pub(super) fn describe_call(&self, name: &str, params: &Json) -> String {
        let args = params.get("arguments").cloned().unwrap_or(Json::Null);
        if name != "run_script" {
            return format!("{name} {}", self.masked_args(name, &args).to_text());
        }
        let steps = args
            .get("steps")
            .and_then(Json::as_array)
            .unwrap_or_default();
        let mut text = format!(
            "run_script: {} step(s); approving runs every one of them, in order:",
            steps.len()
        );
        for (index, step) in steps.iter().take(MAX_STEPS).enumerate() {
            let tool = step.get("tool").and_then(Json::as_str).unwrap_or("?");
            let step_args = step.get("arguments").cloned().unwrap_or(Json::Null);
            text.push_str(&format!(
                "\n{:>3}. {tool} {}",
                index + 1,
                self.masked_args(tool, &step_args).to_text()
            ));
        }
        if steps.len() > MAX_STEPS {
            text.push_str(&format!(
                "\n... and {} more (a script holds at most {MAX_STEPS} steps and will be refused)",
                steps.len() - MAX_STEPS
            ));
        }
        text
    }

    /// `args` with what a typing tool would type replaced by [`super::MASK`]
    /// when it reaches a password field.
    pub(super) fn masked_args(&self, tool: &str, args: &Json) -> Json {
        if !types_text(tool) || !self.state.secrets.reached_by(args) {
            return args.clone();
        }
        let Json::Object(fields) = args else {
            return args.clone();
        };
        let mut fields = fields.clone();
        for key in TYPED_FIELDS {
            if let Some(value) = fields.get_mut(key) {
                if value.as_str().is_some() {
                    *value = Json::str(super::MASK);
                }
            }
        }
        Json::Object(fields)
    }
}

/// A capture in RGBA8.
pub(super) struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// What a development tool answers.
enum Out {
    Text(String),
    Image { png: Vec<u8>, note: String },
}

/// A `run_script` call in progress.
pub(super) struct Script {
    steps: Vec<Json>,
    next: usize,
    log: Vec<Json>,
    stop_on_error: bool,
    failed: bool,
    /// The step in hand passed the lock (it is not counted again for each
    /// frame it waits).
    authorized: bool,
    /// `atomic`: all the steps, or the app's state as it was.
    atomic: bool,
    /// The state taken before the first step of an atomic script.
    undo: Option<iron_engine_core::core::graph::StateSnapshot>,
}

impl Script {
    /// The arguments of the step in hand when it is a `pointer` call, so a
    /// cancel can let go of a button that step holds down.
    pub(super) fn held_pointer_arguments(&self) -> Option<Json> {
        let step = self.steps.get(self.next)?;
        if step.get("tool").and_then(Json::as_str) != Some("pointer") {
            return None;
        }
        Some(step.get("arguments").cloned().unwrap_or(Json::Null))
    }

    /// The script of a `run_script` request, if it is one.
    pub(super) fn from_request(request: &Json) -> Option<Self> {
        let params = request.get("params")?;
        if params.get("name").and_then(Json::as_str) != Some("run_script") {
            return None;
        }
        let args = params.get("arguments");
        let mut steps = args
            .and_then(|a| a.get("steps"))
            .and_then(Json::as_array)
            .map(<[Json]>::to_vec)
            .unwrap_or_default();
        // A script that starts from a state (as `record` gives it) writes it
        // back first, as a step of its own: it passes the same
        // authorization as a direct `lifecycle restore_state`.
        if let Some(state) = args
            .and_then(|a| a.get("state"))
            .filter(|s| !matches!(s, Json::Null))
        {
            steps.insert(0, start_from(state.clone()));
        }
        let atomic = args.and_then(|a| a.get("atomic")).and_then(Json::as_bool) == Some(true);
        Some(Self {
            steps,
            next: 0,
            log: Vec::new(),
            // An atomic script ends at its first failure: what follows
            // would run on a state about to be written back.
            stop_on_error: atomic
                || args
                    .and_then(|a| a.get("stop_on_error"))
                    .and_then(Json::as_bool)
                    .unwrap_or(true),
            failed: false,
            authorized: false,
            atomic,
            undo: None,
        })
    }
}

/// The step that writes a script's starting state back.
pub(super) fn start_from(state: Json) -> Json {
    Json::object([
        ("tool", Json::str("lifecycle")),
        (
            "arguments",
            Json::object([("action", Json::str("restore_state")), ("state", state)]),
        ),
    ])
}

fn answer(result: Result<Out, String>) -> Json {
    match result {
        Ok(Out::Text(text)) => text_content(text, false),
        Ok(Out::Image { png, note }) => Json::object([
            (
                "content",
                Json::Array(vec![
                    Json::object([
                        ("type", Json::str("image")),
                        ("data", Json::String(crate::png::base64(&png))),
                        ("mimeType", Json::str("image/png")),
                    ]),
                    Json::object([("type", Json::str("text")), ("text", Json::String(note))]),
                ]),
            ),
            ("isError", Json::Bool(false)),
        ]),
        Err(text) => text_content(text, true),
    }
}

fn wait_limit(args: &Json) -> u64 {
    frames_or_ms(args)
        .unwrap_or(WAIT_FRAMES.0)
        .clamp(1, WAIT_FRAMES.1)
}

/// The least real time a wait lasts before it gives up, unless the
/// caller counted frames itself (`max_frames`): `timeout_ms`, or the default
/// frames at 60 Hz. The host calls back on every turn of its loop, and while
/// it paces an animation most turns tick nothing; where nothing blocks the
/// loop on the display (an occluded window, a locked session) hundreds of
/// turns pass in a fraction of a second, and an animation of 0.7 s was
/// reported "still animating after 240 frame(s)" after 0.2 s.
fn time_floor(args: &Json, default_frames: u64) -> Option<std::time::Duration> {
    if args.get("max_frames").and_then(Json::as_u64).is_some() {
        return None;
    }
    let frames = frames_or_ms(args).unwrap_or(default_frames);
    Some(std::time::Duration::from_secs_f64(frames as f64 / 60.0))
}

/// Whether a wait that counted `frames` against `limit` is over: the frames
/// ran out and, unless the caller counted frames, so did [`time_floor`].
fn wait_over(pending: &mut Pending, args: &Json, frames: u64, limit: u64, default: u64) -> bool {
    let since = *pending
        .since
        .get_or_insert_with(iron_engine_core::time::Instant::now);
    frames >= limit && time_floor(args, default).is_none_or(|floor| since.elapsed() >= floor)
}

/// The longest wait in real time, below the 120 s a transport waits
/// for a reply, so a wait ends with its own answer and not with a timeout
/// that leaves it running (and asking for a frame, over and over, for as
/// long as the caller wrote: `timeout_ms: 3600000` was an hour).
const MAX_WAIT_MS: f64 = 100_000.0;

/// Whether `timeout_ms` asks for more than [`MAX_WAIT_MS`].
fn timeout_capped(args: &Json) -> bool {
    args.get("max_frames").and_then(Json::as_u64).is_none()
        && args
            .get("timeout_ms")
            .and_then(Json::as_f64)
            .is_some_and(|ms| ms > MAX_WAIT_MS)
}

/// What a give-up answer says when the wait was shortened.
fn cap_note(args: &Json) -> String {
    if timeout_capped(args) {
        format!(
            " (timeout_ms was capped at {} ms, below the {} s a client waits for a reply)",
            MAX_WAIT_MS as u64, 120
        )
    } else {
        String::new()
    }
}

/// `max_frames`, or `timeout_ms` as frames at 60 Hz (frames still count
/// with the clock frozen, so a wait never hangs). `timeout_ms` stops at
/// [`MAX_WAIT_MS`].
fn frames_or_ms(args: &Json) -> Option<u64> {
    args.get("max_frames").and_then(Json::as_u64).or_else(|| {
        args.get("timeout_ms")
            .and_then(Json::as_f64)
            .filter(|ms| ms.is_finite() && *ms > 0.0)
            .map(|ms| (ms.min(MAX_WAIT_MS) / (1000.0 / 60.0)).ceil() as u64)
    })
}

impl McpServer {
    /// Runs a tool whose frame came. `None` when the request waits for
    /// another frame (it is queued again).
    pub(super) fn run_pending_tool(
        &mut self,
        host: &mut dyn McpHost,
        name: &str,
        args: &Json,
        mut pending: Pending,
    ) -> Option<(Json, Reply)> {
        // `if_revision` is about the UI the call found: checked once, before
        // anything is done, and not again for each frame the call waits.
        if !std::mem::replace(&mut pending.revision_checked, true) {
            if let Err(why) = self.check_revision(args) {
                return Some((answer(Err(why)), pending.reply));
            }
        }
        if name == "run_script" {
            return self.step_script(host, pending);
        }
        match self.step_tool(host, name, args, &mut pending) {
            Some(result) => Some((answer(result), pending.reply)),
            None => {
                self.requeue(host, &mut pending, true);
                self.pending.push(pending);
                None
            }
        }
    }

    /// THE function of each tool. A direct call and a step of
    /// `run_script` both come here, so what one does the other does: bring
    /// the node into view, refuse a field that cannot take the focus before
    /// anything is typed, read the frame through the GPU, wait for settling.
    /// A fix made here holds for both; a new tool gets its single path by
    /// being added here (or to `run_tool`, the end of this chain), never
    /// next to one caller.
    ///
    /// One frame of work: `Some` is the answer, `None` means the tool waits
    /// for another frame (its state lives in `pending`, which the caller
    /// requeues).
    fn step_tool(
        &mut self,
        host: &mut dyn McpHost,
        name: &str,
        args: &Json,
        pending: &mut Pending,
    ) -> Option<Result<Out, String>> {
        match name {
            _ if super::tester::is_screen_input(name)
                || (name == "click"
                    && args.get("realistic").and_then(Json::as_bool) == Some(true)) =>
            {
                // A realistic click goes the way of the pointer.
                let name = if name == "click" { "pointer" } else { name };
                let result = self.screen_input_step(host, name, args, pending)?;
                self.note_agent_call(name, args);
                Some(result.map(Out::Text))
            }
            // A node clipped by its scroll area (below the fold of a
            // sheet) refuses a click; it is scrolled into view first, as the
            // system's accessibility does, and the click retried.
            "click" => {
                let node = match self.resolve_action(args) {
                    Ok(node) => node,
                    Err(why) => return Some(Err(why)),
                };
                let (id, disabled) = (node.id, node.is_disabled);
                if host.dispatch_action(&SemanticAction::Click(id)) {
                    self.note_agent_call(name, args);
                    return Some(Ok(Out::Text("click ok".to_owned())));
                }
                if reveal_step(host, id, disabled, pending) {
                    return None;
                }
                self.note_agent_call(name, args);
                let others = self.other_label_matches(args, id);
                Some(Err(if disabled {
                    format!("click: node {} is disabled", id.0)
                } else if pending.started {
                    format!(
                        "click: node {} was scrolled toward the view but still refused (hidden or not applicable)",
                        id.0
                    )
                } else {
                    format!(
                        "click: node {} refused: not visible (outside its scroll area, nothing could scroll it into view) or not applicable",
                        id.0
                    )
                } + &others))
            }
            // Keys and focus aimed at a node outside its scroll area (a
            // slider below the fold of a sheet): the node is scrolled into
            // view and focused first. A refused focus used to send the key to
            // whatever had it (the app's own shortcut).
            _ if focuses_target(name, args) => {
                let node = match self.resolve_action(args) {
                    Ok(node) => node,
                    Err(why) => return Some(Err(why)),
                };
                let (id, disabled) = (node.id, node.is_disabled);
                if host.dispatch_action(&SemanticAction::Focus(id)) {
                    return Some(self.run_tool(host, name, args));
                }
                if reveal_step(host, id, disabled, pending) {
                    return None;
                }
                self.note_agent_call(name, args);
                let others = self.other_label_matches(args, id);
                Some(Err(if disabled {
                    format!("{name}: node {} is disabled", id.0)
                } else {
                    format!(
                        "{name}: node {} could not take the focus: not visible (outside its scroll area, nothing could scroll it into view) or not focusable; nothing was sent",
                        id.0
                    )
                } + &others))
            }
            _ if is_secondary_capture(name, args) => {
                self.secondary_capture_step(host, args, pending)
            }
            _ if is_capture(name) => self.capture_step(host, name, args, pending),
            _ if super::automation::is_clock_advance(name, args) => {
                if !pending.started {
                    pending.started = true;
                    if let Err(why) = self.run_tool(host, name, args) {
                        return Some(Err(why));
                    }
                }
                self.clock_check(host, pending)
                    .map(|result| result.map(Out::Text))
            }
            "compare_metrics" if args.get("action").and_then(Json::as_str) == Some("measure") => {
                let result = self.measure_step(args, &mut pending.measurement)?;
                self.note_agent_call(name, args);
                Some(result.map(Out::Text))
            }
            "wait_for_idle" => self
                .idle_check(host, args, pending)
                .map(|result| result.map(Out::Text)),
            "wait_for" => match self.check(args) {
                Ok(text) => Some(Ok(Out::Text(text))),
                Err(why) => {
                    let frames = u64::from(pending.waited) + 1;
                    wait_over(pending, args, frames, wait_limit(args), WAIT_FRAMES.0).then(|| {
                        Err(format!(
                            "wait_for: gave up after {frames} frame(s): {why}{}",
                            cap_note(args)
                        ))
                    })
                }
            },
            _ => Some(self.run_tool(host, name, args)),
        }
    }

    fn requeue(&mut self, host: &mut dyn McpHost, pending: &mut Pending, waiting: bool) {
        pending.frame = self.frame + 1;
        pending.waited = if waiting { pending.waited + 1 } else { 0 };
        if !waiting {
            // The next step of a script starts from nothing.
            pending.quiet = 0;
            pending.since = None;
            pending.measurement = None;
            pending.started = false;
            pending.held = None;
            pending.press_took = false;
        }
        // The next frame on the display's clock. An immediate redraw
        // here, asked after every frame a request waited, spun the loop
        // (27 presented frames per animation tick in a `wait_for_idle`); a
        // step that changed something asked for its own redraw already.
        host.request_next_frame();
    }

    fn run_tool(&mut self, host: &mut dyn McpHost, name: &str, args: &Json) -> Result<Out, String> {
        self.note_agent_call(name, args);
        if let Some(result) = self.run_tester(host, name, args) {
            return result.map(Out::Text);
        }
        if name == "windows" && args.get("action").and_then(Json::as_str) == Some("capture") {
            return self.capture_secondary(host, args);
        }
        if let Some(result) = self.run_automation(host, name, args) {
            return result.map(Out::Text);
        }
        match name {
            "capture_screenshot" => {
                let started = iron_engine_core::time::Instant::now();
                let image = self.capture(host, args)?;
                let captured = started.elapsed();
                let ignored = self.ignored_boxes(host, args, &image)?;
                let started = iron_engine_core::time::Instant::now();
                let png = crate::png::encode_rgba(image.width, image.height, &image.rgba)?;
                let encoded = started.elapsed();
                // What a capture costs, so a slow or heavy one is seen.
                let mut note = format!(
                    "{}x{} px, captured in {} ms, encoded in {} ms, {} bytes",
                    image.width,
                    image.height,
                    captured.as_millis(),
                    encoded.as_millis(),
                    png.len()
                );
                if let Some(name) = args.get("baseline").and_then(Json::as_str) {
                    let file = self.baseline_file(name)?;
                    if let Some(file) = file {
                        // A folder that cannot be written (a phone has no
                        // working folder) keeps the baseline in memory.
                        match save_png(&file, &png) {
                            Ok(()) => note.push_str(&format!(", saved to {}", file.display())),
                            Err(why) => note.push_str(&format!(", not saved to disk ({why})")),
                        }
                    }
                    self.baselines.retain(|(n, _)| n != name);
                    if self.baselines.len() >= MAX_BASELINES {
                        self.baselines.remove(0);
                    }
                    self.baselines.push((name.to_owned(), image));
                    self.baseline_ignored.retain(|(n, _)| n != name);
                    if !ignored.is_empty() {
                        self.baseline_ignored.push((name.to_owned(), ignored));
                    }
                    note.push_str(&format!(", kept as baseline {name:?}"));
                }
                Ok(Out::Image { png, note })
            }
            "capture_compare" => {
                let name = args
                    .get("baseline")
                    .and_then(Json::as_str)
                    .ok_or("baseline is required")?;
                let current = self.capture(host, args)?;
                // The ignored areas now and when the baseline was taken (a
                // node that changes size, such as a counter, moves its box).
                let mut ignored = self.ignored_boxes(host, args, &current)?;
                if args.get("ignore").is_some() {
                    if let Some((_, then)) = self.baseline_ignored.iter().find(|(n, _)| n == name) {
                        ignored.extend_from_slice(then);
                    }
                }
                if !self.baselines.iter().any(|(n, _)| n == name) {
                    // A baseline of an earlier run, kept on disk.
                    if let Some(file) = self.baseline_file(name)?.filter(|f| f.is_file()) {
                        let image = load_png(&file)?;
                        self.baselines.push((name.to_owned(), image));
                    } else if args.get("record_missing").and_then(Json::as_bool) == Some(true) {
                        // The first run of a fixed baseline: this capture
                        // becomes it, and the next runs compare with it.
                        let png =
                            crate::png::encode_rgba(current.width, current.height, &current.rgba)?;
                        let mut note = format!("no baseline {name:?} yet: recorded this capture");
                        if let Some(file) = self.baseline_file(name)? {
                            match save_png(&file, &png) {
                                Ok(()) => note.push_str(&format!(" to {}", file.display())),
                                Err(why) => note.push_str(&format!(" in memory only ({why})")),
                            }
                        }
                        if self.baselines.len() >= MAX_BASELINES {
                            self.baselines.remove(0);
                        }
                        self.baselines.push((name.to_owned(), current));
                        if args.get("ignore").is_some() {
                            self.baseline_ignored.retain(|(n, _)| n != name);
                            self.baseline_ignored.push((name.to_owned(), ignored));
                        }
                        return Ok(Out::Text(note));
                    }
                }
                let (_, base) =
                    self.baselines
                        .iter()
                        .find(|(n, _)| n == name)
                        .ok_or_else(|| {
                            format!("no baseline {name:?}; take one with capture_screenshot")
                        })?;
                let tolerance = args
                    .get("tolerance")
                    .and_then(Json::as_u64)
                    .unwrap_or(2)
                    .min(255) as u8;
                let max_ratio = args.get("max_ratio").and_then(Json::as_f64).unwrap_or(0.0);
                let report = compare(base, &current, tolerance, &ignored)?;
                let ratio = report.get("ratio").and_then(Json::as_f64).unwrap_or(1.0);
                if ratio > max_ratio {
                    Err(format!("capture differs: {}", report.to_text()))
                } else {
                    Ok(Out::Text(report.to_text()))
                }
            }
            "assert" => self.check(args).map(Out::Text),
            "wait_for" => self.check(args).map(Out::Text),
            "set_environment" => {
                let flag = |key: &str| args.get(key).and_then(Json::as_bool);
                let locale = match args.get("locale").and_then(Json::as_str) {
                    None => None,
                    Some(tag) => Some(
                        iron_engine_core::locale::Locale::ALL
                            .iter()
                            .map(|l| l.tag())
                            .find(|t| t.eq_ignore_ascii_case(tag))
                            .ok_or_else(|| format!("unknown locale {tag}"))?,
                    ),
                };
                let factory = |name: &str| {
                    md3_design::ProfileKind::from_name(name)
                        .filter(|kind| kind.profile().is_some())
                        .ok_or_else(|| {
                            format!(
                                "unknown profile {name}: MD3Default, MD3Glass, MD3Crisp or MD3Minimal"
                            )
                        })
                };
                let profile = match args.get("profile").and_then(Json::as_str) {
                    None => None,
                    Some(name) => Some(factory(name)?),
                };
                let mut facets = Vec::new();
                if let Some(Json::Object(entries)) = args.get("facets") {
                    for (name, value) in entries {
                        let facet = md3_design::Facet::from_name(name)
                            .ok_or_else(|| format!("unknown facet {name}"))?;
                        let from = value
                            .as_str()
                            .ok_or_else(|| format!("facet {name} takes a profile name"))?;
                        facets.push((facet, factory(from)?));
                    }
                }
                let change = EnvironmentChange {
                    dark: flag("dark"),
                    locale,
                    rtl: flag("rtl"),
                    reduced_motion: flag("reduced_motion"),
                    profile,
                    facets,
                };
                if change == EnvironmentChange::default() {
                    return Err(
                        "give dark, locale, rtl, reduced_motion, profile or facets".to_owned()
                    );
                }
                let done = host.set_environment(&change)?;
                host.request_frame();
                Ok(Out::Text(done))
            }
            "resize_window" => {
                let size = |key: &str| {
                    args.get(key)
                        .and_then(Json::as_f64)
                        .map(|v| v.clamp(200.0, 8192.0) as f32)
                        .ok_or_else(|| format!("{key} is required"))
                };
                let (w, h) = (size("width")?, size("height")?);
                if host.resize_window(w, h) {
                    Ok(Out::Text(format!("asked for {w}x{h} dp")))
                } else {
                    Err("this host cannot resize its window".to_owned())
                }
            }
            "read_logs" => Ok(Out::Text(read_logs(args))),
            "hover" => {
                let (x, y) = self.screen_point(args)?;
                act(
                    host.inject_pointer(PointerInput::Move, x, y),
                    "hover",
                    iron_engine_core::core::widget::WidgetId(1),
                )
                .map(|t| Out::Text(format!("{t} at {x},{y}")))
            }
            "drag" => {
                let from = self.point(args.get("from").ok_or("from is required")?)?;
                let to = self.point(args.get("to").ok_or("to is required")?)?;
                let steps = args
                    .get("steps")
                    .and_then(Json::as_u64)
                    .unwrap_or(8)
                    .clamp(1, 100) as u32;
                let mut ok = host.inject_pointer(PointerInput::Move, from.0, from.1)
                    | host.inject_pointer(PointerInput::Press, from.0, from.1);
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
                    ok |= host.inject_pointer(PointerInput::Move, x, y);
                }
                // What the drag session held right before the release: the
                // payload and the target that would take it.
                let session = iron_engine_core::core::drag_drop::drag_snapshot().map(|drag| {
                    let target = match (drag.target, drag.effect) {
                        (Some(target), Some(effect)) => {
                            format!("target #{} takes it as {effect:?}", target.0)
                        }
                        _ => "no target takes it".to_owned(),
                    };
                    let source = drag.source.map_or_else(
                        || "none (host)".to_owned(),
                        |source| format!("#{}", source.0),
                    );
                    format!(
                        "; drag session: source {source}, payload {} \"{}\", {target}",
                        drag.type_name, drag.label
                    )
                });
                ok |= host.inject_pointer(PointerInput::Release, to.0, to.1);
                if ok {
                    Ok(Out::Text(format!(
                        "dragged from {},{} to {},{}{}",
                        from.0,
                        from.1,
                        to.0,
                        to.1,
                        session.unwrap_or_default()
                    )))
                } else {
                    Err("drag: nothing took the pointer".to_owned())
                }
            }
            _ => self.call_tool(host, name, args).map(Out::Text),
        }
    }

    /// One step of a script per frame; the answer comes after the last.
    fn step_script(
        &mut self,
        host: &mut dyn McpHost,
        mut pending: Pending,
    ) -> Option<(Json, Reply)> {
        let Some(mut script) = pending.script.take() else {
            return Some((text_content("steps is required", true), pending.reply));
        };
        if script.steps.is_empty() || script.steps.len() > MAX_STEPS {
            return Some((
                text_content(format!("steps: give 1 to {MAX_STEPS} steps"), true),
                pending.reply,
            ));
        }
        // An atomic script takes the app's state before its first step.
        // Writing it back is what `lifecycle restore_state` does, so the
        // client must be allowed that tool.
        if script.atomic && script.undo.is_none() && script.next == 0 && !script.authorized {
            if !self.config.is_allowed("lifecycle") {
                return Some((
                    text_content(
                        "atomic needs the lifecycle tool, which this client is not allowed: a failed step is undone with what lifecycle restore_state does. Nothing was done",
                        true,
                    ),
                    pending.reply,
                ));
            }
            script.undo = Some(super::app_state::capture(
                self.hooks.navigation_state.as_ref(),
            ));
        }
        let index = script.next;
        let step = script.steps.get(index).cloned().unwrap_or(Json::Null);
        let tool = step
            .get("tool")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        let args = step.get("arguments").cloned().unwrap_or(Json::Null);
        // The step passes the lock once, however many frames it waits.
        let allowed = if script.authorized {
            Ok(())
        } else {
            match self.authorize_step(&tool) {
                // A step can give `if_revision` of its own.
                Ok(()) => self.check_revision(&args),
                refused => refused,
            }
        };
        let result = match allowed {
            Err(why) => Err(why),
            Ok(()) => {
                script.authorized = true;
                // The very function a direct call runs.
                match self.step_tool(host, &tool, &args, &mut pending) {
                    None => {
                        pending.script = Some(script);
                        self.requeue(host, &mut pending, true);
                        self.pending.push(pending);
                        return None;
                    }
                    Some(result) => result.map(|out| match out {
                        Out::Text(text) => text,
                        Out::Image { note, .. } => format!("image {note}"),
                    }),
                }
            }
        };
        script.authorized = false;
        let ok = result.is_ok();
        script.failed |= !ok;
        script.log.push(Json::object([
            ("step", Json::Number(index as f64)),
            ("tool", Json::String(tool)),
            ("ok", Json::Bool(ok)),
            ("result", Json::String(result.unwrap_or_else(|e| e))),
        ]));
        script.next += 1;
        if script.next >= script.steps.len() || (script.failed && script.stop_on_error) {
            let mut fields = vec![("passed", Json::Bool(!script.failed))];
            if script.failed {
                if let Some(report) = self.undo_script(host, &mut script) {
                    fields.push(("rolled_back", report));
                }
            }
            fields.push(("steps", Json::Array(script.log)));
            let text = Json::object(fields).to_text();
            return Some((text_content(text, script.failed), pending.reply));
        }
        pending.script = Some(script);
        self.requeue(host, &mut pending, false);
        self.pending.push(pending);
        None
    }

    /// Writes back the state an atomic script took before its first step
    /// (`None`: not atomic, or nothing taken yet). What the steps did
    /// outside the app's named state is not undone.
    pub(super) fn undo_script(
        &mut self,
        host: &mut dyn McpHost,
        script: &mut Script,
    ) -> Option<Json> {
        let undo = script.undo.take()?;
        let report = super::app_state::write_back(&undo, self.hooks.navigation_state.as_ref());
        host.request_frame();
        Some(Json::object([
            ("state", report),
            (
                "note",
                Json::str(
                    "the app's named state (signals with a name and the navigation) is as it was before the first step. Not undone: unnamed state, secrets, and what a step did outside the app (a file written, a request sent)",
                ),
            ),
        ]))
    }

    /// A script step passes the same checks as a direct call.
    fn authorize_step(&mut self, tool: &str) -> Result<(), String> {
        if tool == "run_script" {
            return Err("run_script cannot run inside a script".to_owned());
        }
        if !all_tools().any(|(n, _, _)| *n == tool) {
            return Err(format!("unknown tool {tool:?}"));
        }
        self.admit(&format!("script step {tool}"))
            .map_err(|r| r.message().to_owned())?;
        if !self.config.is_allowed(tool) {
            self.stats.denied += 1;
            self.config
                .audit
                .record(AuditKind::McpCallDenied, &format!("script step {tool}"));
            return Err(format!("tool {tool} is not allowed by the app"));
        }
        self.stats.calls += 1;
        self.config
            .audit
            .record(AuditKind::McpCall, &format!("script step {tool}"));
        Ok(())
    }

    /// The `wait_for` / `assert` condition on the current tree.
    pub(super) fn check(&self, args: &Json) -> Result<String, String> {
        let state = args
            .get("state")
            .and_then(Json::as_str)
            .unwrap_or("present");
        let role = args.get("role").and_then(Json::as_str);
        let label = args.get("label").and_then(Json::as_str);
        // `selector` names the nodes; the older fields stay as they were.
        let selector = self.selector_arg(args)?;
        let selected = match selector {
            Some(text) => Some(self.select_text(text)?),
            None => None,
        };
        if let Some(count) = args.get("count").and_then(Json::as_u64) {
            if let (Some(text), Some(nodes)) = (selector, &selected) {
                let found = nodes.len() as u64;
                return if found == count {
                    Ok(format!("{found} node(s) matching selector {text:?}"))
                } else {
                    Err(format!(
                        "{found} node(s) matching selector {text:?}, not {count}"
                    ))
                };
            }
            if role.is_none() && label.is_none() {
                return Err("count needs role or label".to_owned());
            }
            let found = self.matching(role, label, label_exact(args))?.len() as u64;
            let what = role.map_or_else(|| "labeled".to_owned(), |r| format!("with role {r}"));
            return if found == count {
                Ok(format!("{found} node(s) {what}"))
            } else {
                Err(format!("{found} node(s) {what}, not {count}"))
            };
        }
        let node = match (&selected, selector) {
            (Some(nodes), Some(text)) => self.single(text, nodes),
            _ => match role.filter(|_| args.get("id").is_none()) {
                Some(role) => match self
                    .matching(Some(role), label, label_exact(args))?
                    .as_slice()
                {
                    [one] => Ok(*one),
                    [] => Err(format!("no node with role {role}")),
                    many => Err(format!(
                        "{} nodes with role {role}; add label or use id (one of {})",
                        many.len(),
                        many.iter()
                            .take(6)
                            .map(|n| n.id.0.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                },
                None => self.resolve(args),
            },
        };
        let node = match (state, node) {
            ("absent", Err(_)) => return Ok("absent".to_owned()),
            ("absent", Ok(n)) => return Err(format!("node {} is present", n.id.0)),
            (_, Err(why)) => return Err(why),
            (_, Ok(n)) => n,
        };
        let holds = match state {
            "present" => true,
            "enabled" => !node.is_disabled,
            "disabled" => node.is_disabled,
            "focused" => node.is_focused,
            "checked" => node.toggled == Some(AccessibleToggled::True),
            "unchecked" => node.toggled == Some(AccessibleToggled::False),
            "selected" => node.selected == Some(true),
            "unselected" => node.selected == Some(false),
            "expanded" => node.expanded == Some(true),
            "collapsed" => node.expanded == Some(false),
            "invalid" => node.is_invalid,
            "valid" => !node.is_invalid,
            other => return Err(format!("unknown state {other:?}")),
        };
        if !holds {
            return Err(format!("node {} is not {state}", node.id.0));
        }
        let wanted = |key: &str| args.get(key).and_then(Json::as_str);
        if let Some((key, wanted)) = wanted("value")
            .map(|w| ("value", w))
            .or_else(|| wanted("value_equals").map(|w| ("value_equals", w)))
        {
            if node.is_password {
                return Err("password values cannot be checked".to_owned());
            }
            let value = node.value.clone().unwrap_or_default();
            let ok = if key == "value" {
                value.contains(wanted)
            } else {
                value == wanted
            };
            if !ok {
                let how = if key == "value" {
                    "containing"
                } else {
                    "equal to"
                };
                return Err(format!(
                    "node {} value is {value:?}, not {how} {wanted:?}",
                    node.id.0
                ));
            }
        }
        // The text read after the name (an app's warning on a clip).
        if let Some(wanted) = wanted("description") {
            let description = node.description.clone().unwrap_or_default();
            if !description.contains(wanted) {
                return Err(format!(
                    "node {} description is {description:?}, not containing {wanted:?}",
                    node.id.0
                ));
            }
        }
        Ok(format!("node {} is {state}", node.id.0))
    }

    /// One frame of `wait_for_idle`: the answer once settled or given up,
    /// `None` to wait for another frame.
    pub(super) fn idle_check(
        &self,
        host: &mut dyn McpHost,
        args: &Json,
        pending: &mut Pending,
    ) -> Option<Result<String, String>> {
        let Some(animating) = host.is_animating() else {
            return Some(Err("this host cannot tell whether it animates".to_owned()));
        };
        let need = args
            .get("quiet_frames")
            .and_then(Json::as_u64)
            .unwrap_or(2)
            .clamp(1, 60) as u32;
        let max = frames_or_ms(args)
            .unwrap_or(IDLE_FRAMES.0)
            .clamp(1, IDLE_FRAMES.1);
        pending.quiet = if animating { 0 } else { pending.quiet + 1 };
        let frames = pending.waited + 1;
        // Late enough that an ordinary wait costs nothing.
        let by = if animating && u64::from(frames) * 2 >= max {
            host.animating_by()
        } else {
            Vec::new()
        };
        if pending.quiet >= need {
            Some(Ok(format!("settled after {frames} frame(s)")))
        } else if wait_over(pending, args, u64::from(frames), max, IDLE_FRAMES.0) {
            Some(Err(format!(
                "still animating after {frames} frame(s); held by: {}{}",
                idle_holds(by).join("; "),
                cap_note(args)
            )))
        } else {
            None
        }
    }

    /// The window capture, or the part under the node given by id/label.
    pub(super) fn capture(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<Image, String> {
        let scale = scale_arg(args)?;
        let (width, height, rgba) = self.grab(host)?;
        let mut image = Image {
            width,
            height,
            rgba,
        };
        if super::has_target(args) {
            let node = self.resolve(args)?;
            let (id, bounds) = (node.id, node.bounds);
            image = crop(&image, node, host.scale_factor());
            if image.width == 0 || image.height == 0 {
                return Err(format!(
                    "node {} lies outside the window ({}x{} px capture; the node is at {},{} dp, {}x{} dp): scroll it into view first",
                    id.0, width, height, bounds.x, bounds.y, bounds.width, bounds.height
                ));
            }
        }
        if let Some(scale) = scale {
            image = downscale(&image, scale);
        }
        check_capture_size(image.width, image.height)?;
        Ok(image)
    }

    /// The center of the node given by id/label, or the point x, y.
    pub(super) fn point(&self, args: &Json) -> Result<(f32, f32), String> {
        if let (Some(x), Some(y)) = (
            args.get("x").and_then(Json::as_f64),
            args.get("y").and_then(Json::as_f64),
        ) {
            return Ok((x as f32, y as f32));
        }
        let b = self.resolve(args)?.bounds;
        Ok((b.x + b.width * 0.5, b.y + b.height * 0.5))
    }
}

/// The part of `image` under `node`, in pixels (`scale` pixels per dp). The
/// arithmetic is in `usize`: a wide capture times its height times four
/// overflows `u32` long before memory runs out.
fn crop(image: &Image, node: &AccessibleNode, scale: f32) -> Image {
    let b = node.bounds;
    let px = |v: f32, max: u32| ((v * scale).round().max(0.0) as usize).min(max as usize);
    let (x0, y0) = (px(b.x, image.width), px(b.y, image.height));
    let (x1, y1) = (
        px(b.x + b.width, image.width),
        px(b.y + b.height, image.height),
    );
    let (width, height) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let stride = image.width as usize;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in y0..y1 {
        let start = (y * stride + x0) * 4;
        let end = start + width * 4;
        if let Some(row) = image.rgba.get(start..end) {
            rgba.extend_from_slice(row);
        }
    }
    Image {
        width: width as u32,
        height: height as u32,
        rgba,
    }
}

/// The most pixels a capture answers with (a 2048 x 2048 window). The
/// PNG is written without compression, 4 bytes a pixel, and base64 makes it a
/// third bigger again; above this the call asks for a `scale`. Real
/// compression is a revision of its own (D-G).
const MAX_CAPTURE_PIXELS: u64 = 4 * 1024 * 1024;

/// The `scale` argument of the capture tools: the share of the size kept,
/// above 0 and at most 1; `None` keeps the full size.
fn scale_arg(args: &Json) -> Result<Option<f64>, String> {
    match args.get("scale") {
        None | Some(Json::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|s| s.is_finite() && *s > 0.0 && *s <= 1.0)
            .map(Some)
            .ok_or_else(|| {
                "scale must be above 0 and at most 1 (0.5 is half the width and height)".to_owned()
            }),
    }
}

/// Refuses a capture above [`MAX_CAPTURE_PIXELS`], and says the scale that
/// fits.
pub(super) fn check_capture_size(width: u32, height: u32) -> Result<(), String> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= MAX_CAPTURE_PIXELS {
        return Ok(());
    }
    // Rounded down, so the suggestion is never one pixel over.
    let fits = (MAX_CAPTURE_PIXELS as f64 / pixels as f64).sqrt();
    let fits = (fits * 100.0).floor() / 100.0;
    Err(format!(
        "the capture is {width}x{height} px ({:.1} Mpx), above the limit of {:.1} Mpx; capture_screenshot and capture_compare take scale (try {fits}), or resize the window",
        pixels as f64 / 1e6,
        MAX_CAPTURE_PIXELS as f64 / 1e6
    ))
}

/// `image` at `scale` of its size, each new pixel the average of the pixels
/// it covers.
fn downscale(image: &Image, scale: f64) -> Image {
    let (w, h) = (image.width as usize, image.height as usize);
    let out_w = ((w as f64 * scale).round() as usize).clamp(1, w.max(1));
    let out_h = ((h as f64 * scale).round() as usize).clamp(1, h.max(1));
    if (out_w, out_h) == (w, h) || w == 0 || h == 0 {
        return Image {
            width: image.width,
            height: image.height,
            rgba: image.rgba.clone(),
        };
    }
    let mut rgba = Vec::with_capacity(out_w * out_h * 4);
    for oy in 0..out_h {
        let (y0, y1) = (
            oy * h / out_h,
            ((oy + 1) * h / out_h).max(oy * h / out_h + 1),
        );
        for ox in 0..out_w {
            let (x0, x1) = (
                ox * w / out_w,
                ((ox + 1) * w / out_w).max(ox * w / out_w + 1),
            );
            let mut sum = [0u32; 4];
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let at = (y * w + x) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(image.rgba.get(at + channel).copied().unwrap_or(0));
                    }
                }
            }
            let count = ((y1.min(h) - y0) * (x1.min(w) - x0)).max(1) as u32;
            rgba.extend(sum.iter().map(|total| (total / count) as u8));
        }
    }
    Image {
        width: out_w as u32,
        height: out_h as u32,
        rgba,
    }
}

/// A box of pixels in a capture: x0..x1, y0..y1 (end excluded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PxBox {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl PxBox {
    fn of(node: &AccessibleNode, scale: f32, width: u32, height: u32) -> PxBox {
        let b = node.bounds;
        let px = |v: f32, max: u32| ((v * scale).round().max(0.0) as u32).min(max);
        PxBox {
            x0: px(b.x, width),
            y0: px(b.y, height),
            x1: px(b.x + b.width, width),
            y1: px(b.y + b.height, height),
        }
    }

    fn contains(&self, x: u32, y: u32) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }
}

impl McpServer {
    /// The areas of the nodes named in `ignore` (labels), in pixels of a
    /// whole-window capture. A label that names no node is an error: a
    /// silent pass would hide a renamed node.
    fn ignored_boxes(
        &self,
        host: &dyn McpHost,
        args: &Json,
        image: &Image,
    ) -> Result<Vec<PxBox>, String> {
        let Some(labels) = args.get("ignore") else {
            return Ok(Vec::new());
        };
        if super::has_target(args) {
            return Err("ignore works on whole-window captures only".to_owned());
        }
        let labels = labels.as_array().ok_or("ignore: give a list of labels")?;
        let mut boxes = Vec::with_capacity(labels.len());
        for label in labels {
            let label = label.as_str().ok_or("ignore: labels are text")?;
            let node = self
                .resolve(&Json::object([("label", Json::str(label))]))
                .map_err(|why| format!("ignore {label:?}: {why}"))?;
            // Pixels of the capture, which `scale` may have shrunk.
            let pixels_per_dp = host.scale_factor() * scale_arg(args)?.unwrap_or(1.0) as f32;
            boxes.push(PxBox::of(node, pixels_per_dp, image.width, image.height));
        }
        Ok(boxes)
    }
}

/// Pixels farther than `tolerance` in any channel, their ratio and box.
/// Pixels inside `ignored` do not count.
fn compare(
    base: &Image,
    current: &Image,
    tolerance: u8,
    ignored: &[PxBox],
) -> Result<Json, String> {
    if (base.width, base.height) != (current.width, current.height) {
        return Err(format!(
            "size changed: baseline {}x{}, now {}x{}",
            base.width, base.height, current.width, current.height
        ));
    }
    let (mut count, mut min, mut max) = (0u64, (u32::MAX, u32::MAX), (0u32, 0u32));
    for (i, (a, b)) in base
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(current.rgba.as_chunks::<4>().0)
        .enumerate()
    {
        if a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > tolerance) {
            let wide = base.width.max(1) as usize;
            let (x, y) = ((i % wide) as u32, (i / wide) as u32);
            if ignored.iter().any(|b| b.contains(x, y)) {
                continue;
            }
            count += 1;
            min = (min.0.min(x), min.1.min(y));
            max = (max.0.max(x), max.1.max(y));
        }
    }
    let total = (u64::from(base.width) * u64::from(base.height)).max(1);
    let bbox = if count == 0 {
        Json::Null
    } else {
        Json::object([
            ("x", Json::Number(f64::from(min.0))),
            ("y", Json::Number(f64::from(min.1))),
            ("width", Json::Number(f64::from(max.0 - min.0 + 1))),
            ("height", Json::Number(f64::from(max.1 - min.1 + 1))),
        ])
    };
    Ok(Json::object([
        ("differing_pixels", Json::Number(count as f64)),
        ("ratio", Json::Number(count as f64 / total as f64)),
        ("box_px", bbox),
    ]))
}

fn read_logs(args: &Json) -> String {
    use iron_engine_runtime::observe::Severity;
    let min = match args.get("min_level").and_then(Json::as_str) {
        Some("warn") => Severity::Warn,
        Some("error") => Severity::Error,
        Some("debug") => Severity::Debug,
        _ => Severity::Info,
    };
    let limit = args
        .get("limit")
        .and_then(Json::as_u64)
        .unwrap_or(100)
        .clamp(1, 1000) as usize;
    let observer = iron_engine_runtime::observe::global();
    let snapshot = observer.snapshot();
    let severity = |s: Severity| Json::String(format!("{s:?}").to_lowercase());
    let logs: Vec<Json> = snapshot
        .logs
        .iter()
        .filter(|l| l.severity >= min)
        .rev()
        .take(limit)
        .map(|l| {
            Json::object([
                ("at_ms", Json::Number(l.at_ms)),
                ("level", severity(l.severity)),
                ("target", Json::str(l.target)),
                ("message", Json::String(l.message.clone())),
            ])
        })
        .collect();
    let issues: Vec<Json> = snapshot
        .issues
        .iter()
        .filter(|i| i.severity >= min)
        .rev()
        .take(limit)
        .map(|i| {
            Json::object([
                ("at_ms", Json::Number(i.at_ms)),
                ("level", severity(i.severity)),
                ("code", Json::str(i.code)),
                ("message", Json::String(i.message.clone())),
            ])
        })
        .collect();
    Json::object([
        ("recording", Json::Bool(observer.is_enabled())),
        ("logs", Json::Array(logs)),
        ("issues", Json::Array(issues)),
        ("faults", super::tester::faults_json()),
    ])
    .to_text()
}

/// The guardian's report, the base of `inspect_cleanup`.
pub(super) fn guardian_report_json() -> Json {
    let report = iron_engine_runtime::guardian::report();
    let held = report
        .held_by_label
        .iter()
        .map(|(label, n)| {
            Json::object([
                ("label", Json::str(*label)),
                ("held", Json::Number(*n as f64)),
            ])
        })
        .collect();
    let failures = iron_engine_runtime::guardian::failures()
        .into_iter()
        .map(|f| {
            Json::object([
                ("owner", Json::Number(f.owner.0 as f64)),
                ("label", Json::String(f.label)),
                ("message", Json::String(f.message)),
            ])
        })
        .collect();
    Json::object([
        ("held_by_label", Json::Array(held)),
        ("deferred", Json::Number(report.deferred as f64)),
        (
            "orphans_swept_total",
            Json::Number(report.orphans_swept_total as f64),
        ),
        ("failures_total", Json::Number(report.failures_total as f64)),
        ("failures", Json::Array(failures)),
        (
            "purged_bytes_total",
            Json::Number(report.purged_bytes_total as f64),
        ),
        ("purges_total", Json::Number(report.purges_total as f64)),
        ("caches", super::caches_json(&report.caches)),
    ])
}

impl McpServer {
    /// The file of baseline `name` in the baseline folder (`None` without
    /// one). Names are plain (letters, digits, `-`, `_`, `.`), so none
    /// leaves the folder.
    pub(super) fn baseline_file(&self, name: &str) -> Result<Option<std::path::PathBuf>, String> {
        let plain = name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !plain || name.starts_with('.') || name.is_empty() || name.len() > 64 {
            return Err(format!(
                "baseline name {name:?}: use letters, digits, - _ . (up to 64)"
            ));
        }
        plain_file_name("baseline name", name, 64)?;
        Ok(self
            .baseline_dir
            .as_ref()
            .map(|dir| dir.join(format!("{name}.png"))))
    }
}

fn save_png(file: &std::path::Path, png: &[u8]) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("baseline folder: {e}"))?;
    }
    std::fs::write(file, png).map_err(|e| format!("baseline {}: {e}", file.display()))
}

fn load_png(file: &std::path::Path) -> Result<Image, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("baseline {}: {e}", file.display()))?;
    let image = iron_engine_core::image::decode_png(
        &bytes,
        &iron_engine_core::image::DecodeLimits::default(),
    )
    .map_err(|e| format!("baseline {}: {e:?}", file.display()))?;
    Ok(Image {
        width: image.width,
        height: image.height,
        rgba: image.pixels,
    })
}

/// Capture tools: they read the frame through the GPU when the host can.
fn is_capture(name: &str) -> bool {
    matches!(
        name,
        "capture_screenshot" | "capture_compare" | "read_pixel"
    )
}

/// Frames a GPU frame capture may take before the call gives up.
const CAPTURE_FRAMES: u32 = 120;

/// `windows` with action `capture`.
fn is_secondary_capture(name: &str, args: &Json) -> bool {
    name == "windows" && args.get("action").and_then(Json::as_str) == Some("capture")
}

/// What a `windows` capture answers. With `expect_drawn`, a window
/// of one color only (a frame that came out empty) is an error.
fn secondary_image(
    window: u64,
    (width, height, rgba): (u32, u32, Vec<u8>),
    args: &Json,
    how: &str,
) -> Result<Out, String> {
    check_capture_size(width, height)?;
    let colors = super::automation::distinct_colors(&rgba, 4096);
    if args.get("expect_drawn").and_then(Json::as_bool) == Some(true) && colors < 2 {
        return Err(format!(
            "window {window} shows one color only ({width}x{height} px): nothing was drawn"
        ));
    }
    let png = crate::png::encode_rgba(width, height, &rgba)?;
    let note = format!(
        "window {window} ({how}): {width}x{height} px, {colors}{} distinct colors, {} bytes",
        if colors >= 4096 { "+" } else { "" },
        png.len()
    );
    Ok(Out::Image { png, note })
}

impl McpServer {
    /// One frame of `windows` capture. The window's next frame is
    /// copied through the GPU, as the main window's is, so the pixels are
    /// what was drawn even where the desktop is not composited (a minimized
    /// remote session, where the system's window capture comes out black).
    /// `from`: `gpu` (that copy only), `window` (the system's window capture
    /// only) or, by default, the copy where the window offers it and the
    /// window capture otherwise.
    fn secondary_capture_step(
        &mut self,
        host: &mut dyn McpHost,
        args: &Json,
        pending: &mut Pending,
    ) -> Option<Result<Out, String>> {
        let from = args.get("from").and_then(Json::as_str).unwrap_or("auto");
        if !matches!(from, "auto" | "gpu" | "window") {
            return Some(Err(format!(
                "windows capture: from is gpu, window or left out, not {from:?}"
            )));
        }
        let window = match super::automation::pick_window(host, args) {
            Ok(window) => window,
            Err(why) => return Some(Err(why)),
        };
        if !pending.started {
            pending.started = true;
            if from != "window" && host.request_secondary_capture(window) {
                self.note_agent_call("windows", args);
                return None;
            }
            if from == "gpu" {
                return Some(Err(format!(
                    "window {window}: its frames cannot be copied through the GPU (frame capture is off, or its surface cannot be copied)"
                )));
            }
            return Some(self.run_tool(host, "windows", args));
        }
        match host.take_secondary_capture(window) {
            Some(Ok(image)) => Some(secondary_image(
                window,
                image,
                args,
                "copied through the GPU",
            )),
            Some(Err(why)) => Some(Err(why.to_string())),
            None if pending.waited >= CAPTURE_FRAMES => Some(Err(format!(
                "window {window}: the frame capture did not arrive"
            ))),
            None => None,
        }
    }

    /// `windows` capture by the system's window capture (a call
    /// that cannot wait for frames, or `from: window`).
    fn capture_secondary(&mut self, host: &mut dyn McpHost, args: &Json) -> Result<Out, String> {
        let window = super::automation::pick_window(host, args)?;
        if args.get("from").and_then(Json::as_str) == Some("gpu") {
            return Err(format!(
                "window {window}: a copy through the GPU waits for a frame, and this call cannot"
            ));
        }
        let image = host
            .capture_secondary_rgba(window)
            .map_err(|e| e.to_string())?;
        secondary_image(window, image, args, "by the window capture")
    }

    /// The frame copied through the GPU for this call, or the window capture.
    pub(super) fn grab(&mut self, host: &mut dyn McpHost) -> Result<(u32, u32, Vec<u8>), String> {
        match self.frame_image.take() {
            Some(image) => Ok(image),
            None => host.capture_rgba().map_err(|e| e.to_string()),
        }
    }

    /// One frame of a capture call: the frame copied through the GPU, then
    /// `run` with it. `None` to wait for another frame. Every capture, a
    /// tool call, a script step or the capture resource, reads its pixels
    /// this way, so they all see what the GPU drew.
    pub(super) fn with_gpu_frame<R>(
        &mut self,
        host: &mut dyn McpHost,
        pending: &mut Pending,
        run: impl FnOnce(&mut Self, &mut dyn McpHost) -> Result<R, String>,
    ) -> Option<Result<R, String>> {
        if !pending.started {
            pending.started = true;
            if !host.request_frame_capture() {
                return Some(run(self, host));
            }
            return None;
        }
        match host.take_frame_capture() {
            Some(Ok(image)) => {
                self.frame_image = Some(image);
                let result = run(self, host);
                self.frame_image = None;
                Some(result)
            }
            Some(Err(why)) => Some(Err(why.to_string())),
            None if pending.waited >= CAPTURE_FRAMES => {
                Some(Err("the frame capture did not arrive".to_owned()))
            }
            None => None,
        }
    }

    fn capture_step(
        &mut self,
        host: &mut dyn McpHost,
        name: &str,
        args: &Json,
        pending: &mut Pending,
    ) -> Option<Result<Out, String>> {
        self.with_gpu_frame(host, pending, |server, host| {
            server.run_tool(host, name, args)
        })
    }

    /// A resource read that waited for a frame: the accessibility tree of
    /// that frame, or the capture of it. `None` when it waits for another.
    pub(super) fn run_pending_resource(
        &mut self,
        host: &mut dyn McpHost,
        uri: &str,
        mut pending: Pending,
    ) -> Option<(Result<Json, super::ResourceError>, Reply)> {
        if uri != super::URI_CAPTURE {
            return Some((Ok(self.tree_resource()), pending.reply));
        }
        match self.with_gpu_frame(host, &mut pending, |server, host| {
            Ok(server.read_resource(host, uri))
        }) {
            // The read's own error, or the GPU capture's (a failure).
            Some(result) => Some((
                result.unwrap_or_else(|e| Err(super::ResourceError::Failed(e))),
                pending.reply,
            )),
            None => {
                self.requeue(host, &mut pending, true);
                self.pending.push(pending);
                None
            }
        }
    }
}

/// One frame of bringing a node into view before an input on it: asks the
/// host to scroll once, then lets frames pass (up to `REVEAL_FRAMES`) while
/// the scroll runs. `true` while it waits; `false` when there is nothing more
/// to wait for (the node is disabled, nothing could scroll it, or the time ran out).
fn reveal_step(
    host: &mut dyn McpHost,
    id: WidgetId,
    disabled: bool,
    pending: &mut Pending,
) -> bool {
    let revealing = if pending.started {
        pending.waited < super::tester::REVEAL_FRAMES
    } else {
        !disabled && host.reveal(id)
    };
    if revealing {
        pending.started = true;
    }
    revealing
}

/// What keeps the window from settling, for the answer of a
/// `wait_for_idle` that gave up: the animations playing, and the queues of the
/// compute and I/O executors with work (the host counts both as "animating").
/// What is left, the host's own, is said as such.
fn idle_holds(by: Vec<String>) -> Vec<String> {
    let mut holds: Vec<String> = md3_design::motion::list_animations(false)
        .into_iter()
        .filter(|a| a.state.name() == "playing")
        .take(4)
        .map(|a| {
            format!(
                "animation {:?} ({}, {:.2} of {:.2} s)",
                a.name, a.kind, a.time, a.duration
            )
        })
        .collect();
    let executors = iron_engine_runtime::conductor::executor_stats();
    for (name, stats) in [
        ("compute", executors.compute),
        ("io", executors.io),
        ("real-time io", executors.realtime_io),
    ] {
        if stats.queued > 0 || stats.running > 0 {
            holds.push(format!(
                "{name} queue: {} queued, {} running",
                stats.queued, stats.running
            ));
        }
    }
    holds.extend(by);
    if holds.is_empty() {
        holds.push(
            "the host owes a frame (a settle frame, a timer or an animation outside the registry)"
                .to_owned(),
        );
    }
    holds
}

/// `label_exact: true` matches whole labels only ("9" is not "Exporting 9%").
pub(super) fn label_exact(args: &Json) -> bool {
    args.get("label_exact").and_then(Json::as_bool) == Some(true)
}

/// Tools that focus their target before acting: they first bring it
/// into view (see `run_pending_tool`).
fn focuses_target(name: &str, args: &Json) -> bool {
    matches!(name, "focus" | "press_keys" | "type" | "type_keys") && super::has_target(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn timeout(ms: f64) -> Json {
        Json::object([("timeout_ms", Json::Number(ms))])
    }

    /// A1: `timeout_ms: 3600000` made `wait_for` ask for a frame, in a loop,
    /// for an hour, long after the transport gave up at 120 s.
    #[test]
    fn a_wait_ends_before_the_transport_gives_up() {
        for default in [WAIT_FRAMES.0, IDLE_FRAMES.0] {
            let floor = time_floor(&timeout(3_600_000.0), default).unwrap_or_default();
            assert!(floor < Duration::from_secs(120), "{floor:?}");
            assert!(floor >= Duration::from_secs(60), "{floor:?}");
        }
        // A short wait is exactly as asked, and counted frames count no time.
        assert_eq!(
            time_floor(&timeout(1000.0), WAIT_FRAMES.0),
            Some(Duration::from_secs(1))
        );
        let counted = Json::object([("max_frames", Json::Number(500.0))]);
        assert_eq!(time_floor(&counted, WAIT_FRAMES.0), None);
        assert!(timeout_capped(&timeout(3_600_000.0)));
        assert!(!timeout_capped(&timeout(1000.0)));
    }
}
