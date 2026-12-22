//! Transport-free MCP server: JSON-RPC 2.0 framing, the MCP methods, the
//! tools/resources/prompts and the security checks. Runs on the UI thread;
//! talks to the app through [`McpHost`] and [`AppHooks`].

use crate::auth::{tool_scope, LockRefusal, Scope, ScopeSet, SessionLock};
use crate::json::Json;
use iron_components::security::{AuditKind, AuditLog, SecurityProfile};
use iron_components::widgets::command_palette::CommandRegistry;
use iron_engine_core::core::accessibility::{
    AccessibilityTree, AccessibleNode, AccessibleToggled, SemanticAction,
};
use iron_engine_core::core::widget::WidgetId;
use std::collections::HashMap;
use std::rc::Rc;

#[path = "app_state.rs"]
mod app_state;
#[path = "automation.rs"]
mod automation;
#[path = "dev.rs"]
mod dev;
#[path = "diagnose.rs"]
mod diagnose;
#[path = "metrics.rs"]
mod metrics;
#[path = "metrics_stats.rs"]
mod metrics_stats;
#[path = "operations.rs"]
mod operations;
#[path = "structure.rs"]
mod structure;
#[path = "tester.rs"]
mod tester;
pub use tester::SYSTEM_BACK_COMMAND;
#[path = "server/host.rs"]
mod host;
pub use host::*;
#[path = "server/tools.rs"]
mod tools;
pub use tools::*;
#[path = "server/config.rs"]
mod config;
pub use config::*;
#[path = "server/schema.rs"]
mod schema;
use schema::tool_schema;
#[path = "server/args.rs"]
mod args;
use args::check_tool_arguments;
#[path = "server/protocol.rs"]
mod protocol;
pub(crate) use protocol::negotiate;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use protocol::unknown_method;
use protocol::{decorate_modern, method_known, unknown_method_text, LEGACY_LATEST, MODERN_VERSION};
pub use protocol::{Era, RequestHeaders};
#[path = "server/chord.rs"]
mod chord;
use chord::key_chord;
pub(crate) use chord::typed_text;
#[cfg(test)]
#[path = "server/label_tests.rs"]
mod label_tests;
#[path = "server/listen.rs"]
mod listen;
#[path = "server/revision.rs"]
mod revision;
#[path = "server/target.rs"]
mod target;
#[path = "server/tree_diff.rs"]
mod tree_diff;
#[path = "server/tree_json.rs"]
mod tree_json;
pub use tree_json::tree_json;
use tree_json::{node_json, node_path, single_node_text, tree_order};

/// MCP protocol versions this server speaks (newest first). `2026-07-28` has
/// no session and no `initialize`; the other two open with `initialize`.
/// `2025-03-26` and `2024-11-05` are no longer spoken (the second one is the
/// HTTP+SSE transport, which this server never had).
pub const PROTOCOL_VERSIONS: [&str; 3] = ["2026-07-28", "2025-11-25", "2025-06-18"];

/// Mask shown instead of any password value (fixed length: reveals nothing).
pub const MASK: &str = "••••••";

/// Receives the response text ("" for notifications).
pub type Reply = Box<dyn FnOnce(String)>;

struct Pending {
    request: Json,
    reply: Reply,
    /// Process at or after this frame number.
    frame: u64,
    /// Frames this request already waited (`wait_for`).
    waited: u32,
    /// Steps still to run (`run_script`).
    script: Option<dev::Script>,
    /// Frames in a row with nothing animating (`wait_for_idle`).
    quiet: u32,
    /// The call already ran and now waits (`clock advance`).
    started: bool,
    /// `if_revision` was checked when the call began: the frames it waits
    /// after that are its own.
    revision_checked: bool,
    /// Frames a realistic click has held the button down (`None`: not pressed yet).
    held: Option<u32>,
    /// Whether a widget took the press of that click. A press nobody takes
    /// still goes on to its release, which emits the `Click`.
    press_took: bool,
    /// When this wait started (real time: see `dev::time_floor`).
    since: Option<iron_engine_core::time::Instant>,
    /// The rounds of `compare_metrics measure`, one operation per frame.
    measurement: Option<Box<operations::Measurement>>,
    /// The transport's handle on this request (0: none); a transport that
    /// gives up cancels it by this number.
    ticket: u64,
    /// The protocol family of the request: its errors follow it.
    era: Era,
    /// The push channel of the client that sent it.
    channel: u64,
}

struct Confirmation {
    id: u64,
    /// Shown to the user in the confirmation dialog (may carry arguments).
    description: String,
    /// What the audit log gets: the tool name only.
    audit_subject: String,
    request: Json,
    reply: Reply,
    /// See [`Pending::ticket`].
    ticket: u64,
    /// See [`Pending::era`].
    era: Era,
    /// See [`Pending::channel`].
    channel: u64,
}

/// Counters shown by the app's status page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpStats {
    /// Tool calls received.
    pub calls: u64,
    /// Calls refused by policy.
    pub denied: u64,
    /// Frames processed by the server.
    pub frames_seen: u64,
    /// Requests waiting for a frame.
    pub pending: usize,
    /// Calls awaiting confirmation, as (id, description).
    pub confirmations: Vec<(u64, String)>,
    /// Whether the client has completed initialization.
    pub initialized: bool,
    /// Open notification streams (`subscriptions/listen`, and the
    /// push channels of `resources/subscribe`).
    pub listeners: usize,
    /// Notifications queued in those streams, not sent yet (at most
    /// one per watched resource and stream).
    pub queued_notifications: usize,
}

/// The MCP server state (UI thread).
pub struct McpServer {
    config: McpConfig,
    hooks: AppHooks,
    tree: Option<AccessibilityTree>,
    frame: u64,
    pending: Vec<Pending>,
    confirmations: Vec<Confirmation>,
    next_confirmation: u64,
    stats: McpStats,
    /// Turned on while a request waits for a frame (zero idle work otherwise).
    wants_frames: bool,
    /// The last pass of pending requests only read (see
    /// `last_pass_was_inert`).
    inert_pass: bool,
    /// `inspect_idle` start: counters, the frames the server had seen and
    /// the rest owners so far.
    idle_baseline: Option<IdleBaseline>,
    /// Trees kept by `inspect_tree` when a client gives `baseline`, for `since`
    /// (at most `tree_diff::MAX_BASELINES`). Empty unless a client asks.
    tree_baselines: Vec<(String, iron_engine_core::inspector::Snapshot)>,
    /// The revision of the UI's structure (`if_revision`). Nothing is
    /// computed until a client asks for a revision or gives one.
    revisions: revision::Revisions,
    lock: SessionLock,
    /// Captures kept by `capture_screenshot` for `capture_compare`.
    baselines: Vec<(String, dev::Image)>,
    /// Areas (px) a baseline was taken without: `ignore` of capture_screenshot.
    baseline_ignored: Vec<(String, Vec<dev::PxBox>)>,
    /// Where baselines are also kept as PNG files (`None`: memory only).
    baseline_dir: Option<std::path::PathBuf>,
    /// The session being recorded (`record`).
    recording: Option<tester::Recording>,
    /// A frame copied through the GPU for the capture call that waits for it.
    frame_image: Option<crate::server::FrameImage>,
    /// What the tools of `dev`, `tester` and `automation` keep between calls.
    state: dev::ToolState,
    /// Resource subscriptions and their streams.
    subs: listen::Subscriptions,
}

impl std::fmt::Debug for McpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServer")
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

/// Said by the audit and by `dialog_answer` when the dialogs cannot be
/// automated in this run. Written for an end user and for an AI model.
const DIALOG_AUTOMATION_RESTART: &str = "native dialogs cannot be answered in this run: automation was turned on after the app had started. Turn automation on in the app's settings and restart the app, then call dialog_answer again. Every other tool keeps working without a restart";

/// Answer of a call that needs a frame while the window draws none.
const NO_FRAMES: &str =
    "the app draws no frames (background, minimized or hidden, or the GPU could not be recovered): bring it to the front and retry";

fn rpc_result(id: &Json, result: Json) -> String {
    Json::object([
        ("jsonrpc", Json::str("2.0")),
        ("id", id.clone()),
        ("result", result),
    ])
    .to_text()
}

fn rpc_error(id: &Json, code: i64, message: &str) -> String {
    Json::object([
        ("jsonrpc", Json::str("2.0")),
        ("id", id.clone()),
        (
            "error",
            Json::object([
                ("code", Json::Number(code as f64)),
                ("message", Json::str(message)),
            ]),
        ),
    ])
    .to_text()
}

/// Why a resource could not be read.
enum ResourceError {
    /// No such resource (or not offered to this session).
    NotFound(String),
    /// The resource exists and could not be produced.
    Failed(String),
}

/// The answer to `resources/read`, now or after a frame: one mapping, so a
/// deferred read reports the same codes as an immediate one.
fn resource_reply(id: &Json, era: Era, out: Result<Json, ResourceError>) -> String {
    match out {
        Ok(result) => rpc_result(id, result),
        // 2026-07-28 reports a missing resource as invalid params and
        // retires -32002; the earlier versions keep it, for that case only.
        Err(ResourceError::NotFound(e)) if era == Era::Legacy => rpc_error(id, -32002, &e),
        Err(ResourceError::NotFound(e)) => rpc_error(id, -32602, &e),
        Err(ResourceError::Failed(e)) => rpc_error(id, -32603, &e),
    }
}

impl From<String> for ResourceError {
    fn from(text: String) -> Self {
        Self::Failed(text)
    }
}

/// The shape of a JSON-RPC request: `method` a string, `jsonrpc` "2.0", `id`
/// (when there is one) a string or an integer, `params` (when there are any)
/// an object. -32600 for the first three, -32602 for the last.
fn check_structure(request: &Json) -> Result<(), (i64, String)> {
    match request.get("method") {
        Some(Json::String(_)) => {}
        Some(_) => return Err((-32600, "method must be a string".to_owned())),
        None => return Err((-32600, "missing method".to_owned())),
    }
    if request.get("jsonrpc").and_then(Json::as_str) != Some("2.0") {
        return Err((-32600, "jsonrpc must be \"2.0\"".to_owned()));
    }
    match request.get("id") {
        None | Some(Json::String(_)) => {}
        Some(Json::Number(n)) if n.fract() == 0.0 && n.is_finite() => {}
        Some(_) => return Err((-32600, "id must be a string or an integer".to_owned())),
    }
    match request.get("params") {
        None | Some(Json::Null) | Some(Json::Object(_)) => Ok(()),
        Some(_) => Err((-32602, "params must be an object".to_owned())),
    }
}

fn text_content(text: impl Into<String>, is_error: bool) -> Json {
    Json::object([
        (
            "content",
            Json::Array(vec![Json::object([
                ("type", Json::str("text")),
                ("text", Json::String(text.into())),
            ])]),
        ),
        ("isError", Json::Bool(is_error)),
    ])
}

impl McpServer {
    /// Creates a server from its configuration and the app hooks.
    pub fn new(config: McpConfig, hooks: AppHooks) -> Self {
        let (config_ttl, config_rate) = (config.session_ttl, config.rate_limit);
        // Development sessions (the only ones granted the environment scope)
        // keep baselines on disk; desktop only (phones and the web have no
        // working folder).
        let desktop = matches!(
            iron_platform_detect::detect_family(),
            iron_platform::OsFamily::Windows
                | iron_platform::OsFamily::MacOs
                | iron_platform::OsFamily::Linux
        );
        // Only a session with the environment scope can queue dialog answers
        // (`dialog_answer`). The automation mode of the dialogs is a startup
        // mode: it holds only if it is asked before the first use of the
        // shared platform bundle. Too late, the audit says so (the app can
        // ask `needs_restart_for_dialog_automation`).
        if config.scopes.contains(Scope::Environment)
            && iron_platform_detect::enable_dialog_automation()
                == iron_platform_detect::DialogAutomation::NeedsRestart
        {
            config
                .audit
                .record(AuditKind::McpCallDenied, DIALOG_AUTOMATION_RESTART);
        }
        // `IRON_MCP_BASELINES` names a folder that outlives `target/`, for
        // baselines a project keeps from run to run.
        let baseline_dir = (desktop && config.scopes.contains(Scope::Environment)).then(|| {
            std::env::var_os(BASELINE_DIR_VAR)
                .filter(|dir| !dir.is_empty())
                .map_or_else(
                    || std::path::PathBuf::from(DEFAULT_BASELINE_DIR),
                    std::path::PathBuf::from,
                )
        });
        Self {
            config,
            hooks,
            tree: None,
            frame: 0,
            pending: Vec::new(),
            confirmations: Vec::new(),
            next_confirmation: 1,
            stats: McpStats::default(),
            wants_frames: false,
            inert_pass: false,
            idle_baseline: None,
            tree_baselines: Vec::new(),
            revisions: revision::Revisions::default(),
            lock: SessionLock::new(config_ttl, config_rate),
            baselines: Vec::new(),
            baseline_ignored: Vec::new(),
            baseline_dir,
            recording: None,
            frame_image: None,
            state: dev::ToolState::default(),
            subs: listen::Subscriptions::default(),
        }
    }

    /// Returns the server configuration.
    pub fn config(&self) -> &McpConfig {
        &self.config
    }

    /// `true` when this server may answer dialogs (environment scope) but the
    /// app's platform services were created before the automation mode of the
    /// dialogs was asked: the mode only holds from startup, so the app has to
    /// restart with it on. The app decides whether to restart (a settings
    /// screen, for instance); the server does not restart anything.
    pub fn needs_restart_for_dialog_automation(&self) -> bool {
        self.config.scopes.contains(Scope::Environment)
            && iron_platform_detect::enable_dialog_automation()
                == iron_platform_detect::DialogAutomation::NeedsRestart
    }

    /// Writes to the audit log every dialog answer that a native dialog took
    /// since the last call. Runs by itself on each request and frame; a host
    /// may call it at other moments.
    pub fn audit_dialog_answers(&self) {
        for used in iron_platform::scripted_dialogs::take_consumed_answers() {
            self.config
                .audit
                .record(AuditKind::McpCall, &used.describe());
        }
    }

    /// Returns a snapshot of the counters.
    pub fn stats(&self) -> McpStats {
        let mut stats = self.stats.clone();
        stats.pending = self.pending.len();
        stats.confirmations = self
            .confirmations
            .iter()
            .map(|c| (c.id, c.description.clone()))
            .collect();
        (stats.listeners, stats.queued_notifications) = self.listener_stats();
        stats
    }

    /// `true` while a request waits for a frame: the host must build the
    /// semantic tree. Off when idle.
    pub fn wants_frames(&self) -> bool {
        self.wants_frames
    }

    /// `true` while the host must build the semantic tree of the frames it
    /// draws: a request waits, or a session is recorded (the tree names what
    /// the user clicks), or a stream watches the tree. Recording
    /// and streams ask for no frame of their own.
    pub fn wants_semantics(&self) -> bool {
        self.wants_frames || self.recording.is_some() || self.watches_tree()
    }

    /// Handles one JSON-RPC message. The reply may come later (after a
    /// frame or a user confirmation).
    pub fn handle_text(&mut self, host: &mut dyn McpHost, text: &str, reply: Reply) {
        self.handle_text_with(host, text, &RequestHeaders::default(), 0, reply);
    }

    /// [`handle_text`](Self::handle_text) with what the transport saw around
    /// the message (`headers`) and the transport's `ticket` for it (0: none),
    /// by which [`cancel_ticket`](Self::cancel_ticket) later cancels it.
    pub fn handle_text_with(
        &mut self,
        host: &mut dyn McpHost,
        text: &str,
        headers: &RequestHeaders,
        ticket: u64,
        reply: Reply,
    ) {
        self.audit_dialog_answers();
        // Requests already waiting when the app stopped drawing fail now.
        if !self.pending.is_empty() && !host.draws_frames() {
            for pending in std::mem::take(&mut self.pending) {
                let id = pending.request.get("id").cloned().unwrap_or(Json::Null);
                (pending.reply)(rpc_result(&id, text_content(NO_FRAMES, true)));
            }
            self.wants_frames = false;
        }
        let request = match Json::parse(text) {
            Ok(request) => request,
            Err(e) => {
                reply(rpc_error(&Json::Null, -32700, &format!("parse error: {e}")));
                return;
            }
        };
        if !matches!(request, Json::Object(_)) {
            reply(rpc_error(
                &Json::Null,
                -32600,
                "batches and non-objects are not supported",
            ));
            return;
        }
        if request.get("method").is_none()
            && (request.get("result").is_some() || request.get("error").is_some())
        {
            // A response from the client (JSON-RPC 2.0 §5): never answered.
            reply(String::new());
            return;
        }
        if let Err((code, message)) = check_structure(&request) {
            reply(rpc_error(&Json::Null, code, &message));
            return;
        }
        let era = match negotiate(headers, &request) {
            Ok(era) => era,
            Err(rejection) => {
                let id = request.get("id").cloned().unwrap_or(Json::Null);
                reply(rejection.reply(&id));
                return;
            }
        };
        let reply: Reply = if era == Era::Modern {
            let method = request
                .get("method")
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned();
            let info = Json::object([
                ("name", Json::str(self.config.name.clone())),
                ("version", Json::str(self.config.version.clone())),
            ]);
            Box::new(move |text| {
                reply(if text.is_empty() {
                    text
                } else {
                    decorate_modern(&text, &method, &info)
                })
            })
        } else {
            reply
        };
        self.set_request_channel(headers.channel);
        self.handle(host, request, era, ticket, reply);
        self.set_request_channel(0);
    }

    /// Stops the request the client numbered `request_id` (a
    /// `notifications/cancelled`): waits and scripts end, and a confirmation
    /// still on the user's screen is taken off it. Nothing is answered for it.
    /// Returns how many requests were cancelled.
    fn cancel_request(&mut self, host: &mut dyn McpHost, request_id: &Json) -> usize {
        self.cancel_listeners(0, Some(request_id))
            + self.cancel_where(host, |request, _, _| request.get("id") == Some(request_id))
    }

    /// Stops every request the transport numbered `ticket`: the transport
    /// gave up (timeout, or the client left), so nothing may go on running
    /// for an answer nobody reads. Returns how many were cancelled.
    pub fn cancel_ticket(&mut self, host: &mut dyn McpHost, ticket: u64) -> usize {
        if ticket == 0 {
            return 0;
        }
        self.cancel_listeners(ticket, None) + self.cancel_where(host, |_, t, _| t == ticket)
    }

    fn cancel_where(
        &mut self,
        host: &mut dyn McpHost,
        matches: impl Fn(&Json, u64, u64) -> bool,
    ) -> usize {
        let before = self.pending.len() + self.confirmations.len();
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| matches(&p.request, p.ticket, p.channel));
        self.pending = kept;
        for mut pending in gone {
            // An atomic script that did not reach its end is undone.
            if let Some(script) = pending.script.as_mut() {
                if self.undo_script(host, script).is_some() {
                    self.config.audit.record(
                        AuditKind::McpCall,
                        "atomic script cancelled: state restored",
                    );
                }
            }
            // A realistic click cancelled with its button down lets go.
            if pending.held.is_some() {
                // A script holds the button in one of its steps: those are
                // the arguments that pressed it.
                let args = match &pending.script {
                    Some(script) => script.held_pointer_arguments(),
                    None => pending
                        .request
                        .get("params")
                        .and_then(|p| p.get("arguments"))
                        .cloned(),
                };
                if let Some(args) = args {
                    self.release_held(host, &args);
                }
            }
        }
        let mut expired = Vec::new();
        self.confirmations.retain(|c| {
            let gone = matches(&c.request, c.ticket, c.channel);
            if gone {
                expired.push(c.id);
            }
            !gone
        });
        for id in expired {
            self.config
                .audit
                .record(AuditKind::McpCallDenied, "confirmation cancelled");
            if let Some(hook) = &self.hooks.on_confirmation_expired {
                hook(id);
            }
        }
        self.wants_frames = !self.pending.is_empty();
        before - (self.pending.len() + self.confirmations.len())
    }

    fn handle(
        &mut self,
        host: &mut dyn McpHost,
        request: Json,
        era: Era,
        ticket: u64,
        reply: Reply,
    ) {
        let id = request.get("id").cloned();
        let method = request
            .get("method")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        let Some(id) = id else {
            // Notification (`notifications/initialized`, cancellations...).
            match method.as_str() {
                "notifications/initialized" => self.stats.initialized = true,
                "notifications/cancelled" => {
                    let target = request
                        .get("params")
                        .and_then(|p| p.get("requestId"))
                        .cloned();
                    if let Some(target) = target {
                        self.cancel_request(host, &target);
                    }
                }
                _ => {}
            }
            reply(String::new());
            return;
        };
        if !method_known(era, &method) {
            reply(rpc_error(&id, -32601, &unknown_method_text(&method)));
            return;
        }
        let params = request.get("params").cloned().unwrap_or(Json::Null);
        match method.as_str() {
            "server/discover" => reply(rpc_result(&id, self.discover())),
            "initialize" => {
                let asked = params
                    .get("protocolVersion")
                    .and_then(Json::as_str)
                    .unwrap_or_default();
                // A legacy handshake: the versions that have one.
                let version = PROTOCOL_VERSIONS
                    .iter()
                    .filter(|v| **v != MODERN_VERSION)
                    .find(|v| **v == asked)
                    .unwrap_or(&LEGACY_LATEST);
                self.config
                    .audit
                    .record(AuditKind::McpSessionOpened, &format!("protocol {version}"));
                reply(rpc_result(
                    &id,
                    Json::object([
                        ("protocolVersion", Json::str(*version)),
                        ("capabilities", self.capabilities()),
                        (
                            "serverInfo",
                            Json::object([
                                ("name", Json::str(self.config.name.clone())),
                                ("version", Json::str(self.config.version.clone())),
                            ]),
                        ),
                        ("instructions", Json::String(self.instructions())),
                    ]),
                ));
            }
            "ping" => reply(rpc_result(&id, Json::object::<&str>([]))),
            "subscriptions/listen" => self.listen(host, &id, &params, ticket, reply),
            "resources/subscribe" => self.subscribe(host, &id, &params, true, reply),
            "resources/unsubscribe" => self.subscribe(host, &id, &params, false, reply),
            "tools/list" => reply(rpc_result(&id, self.tools_list())),
            "resources/list" => reply(rpc_result(&id, self.resources_list())),
            "prompts/list" => reply(rpc_result(&id, self.prompts_list())),
            "prompts/get" => {
                let out = self.prompt_get(&params);
                reply(match out {
                    Ok(result) => rpc_result(&id, result),
                    Err(e) => rpc_error(&id, -32602, &e),
                });
            }
            "resources/read" => {
                let uri = params.get("uri").and_then(Json::as_str).unwrap_or_default();
                if let Err(refusal) = self.admit(&format!("resource {uri}")) {
                    // Not "resource not found": -32002 is only that.
                    reply(rpc_error(&id, -32000, refusal.message()));
                    return;
                }
                self.stats.calls += 1;
                self.config
                    .audit
                    .record(AuditKind::McpCall, &format!("resource {uri}"));
                // The capture waits for a frame too: it reads the frame the
                // GPU drew, as the capture tool does.
                let captures = uri == URI_CAPTURE
                    && self.config.allow_capture
                    && self.config.scopes.contains(Scope::Capture);
                if uri == URI_TREE || captures {
                    self.defer(host, request, era, ticket, reply);
                } else {
                    let out = self.read_resource(host, uri);
                    reply(resource_reply(&id, era, out));
                }
            }
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let Some((_, mutating, _)) = all_tools().find(|(n, _, _)| *n == name) else {
                    let message = match iron_engine_core::text::suggest::did_you_mean(
                        &name,
                        all_tools().map(|(n, _, _)| *n),
                    ) {
                        Some(near) => format!("unknown tool {name}; did you mean \"{near}\"?"),
                        None => format!("unknown tool {name}"),
                    };
                    reply(rpc_error(&id, -32602, &message));
                    return;
                };
                if let Err(refusal) = self.admit(&format!("tool {name}")) {
                    reply(rpc_result(&id, text_content(refusal.message(), true)));
                    return;
                }
                if !self.config.is_allowed(&name) {
                    self.stats.denied += 1;
                    self.config
                        .audit
                        .record(AuditKind::McpCallDenied, &format!("tool {name}"));
                    reply(rpc_result(
                        &id,
                        text_content(format!("tool {name} is not allowed by the app"), true),
                    ));
                    return;
                }
                // The tool's own schema decides what it accepts. A call that
                // does not fit it never runs (and the user is not asked to
                // confirm it): a wrong type used to be ignored in silence and
                // the action went to another target.
                if let Err(why) = check_tool_arguments(&name, params.get("arguments")) {
                    self.stats.denied += 1;
                    self.config.audit.record(
                        AuditKind::McpCallDenied,
                        &format!("tool {name}: invalid arguments"),
                    );
                    reply(rpc_result(&id, text_content(why, true)));
                    return;
                }
                self.stats.calls += 1;
                self.config
                    .audit
                    .record(AuditKind::McpCall, &format!("tool {name}"));
                let arguments = params.get("arguments").cloned().unwrap_or(Json::Null);
                if call_changes_app(&name, *mutating, &arguments) && self.config.confirm_mutating {
                    let cid = self.next_confirmation;
                    self.next_confirmation += 1;
                    let description = self.describe_call(&name, &params);
                    if let Some(hook) = &self.hooks.on_confirmation {
                        hook(cid, &description);
                    }
                    self.confirmations.push(Confirmation {
                        id: cid,
                        audit_subject: audit_subject(&name, &params),
                        description,
                        request,
                        reply,
                        ticket,
                        era,
                        channel: self.request_channel(),
                    });
                    return;
                }
                // `inspect_idle` reads counters only. Answered now,
                // without the frame a deferred call asks for, it measures
                // the app and not its own request.
                // The structure tools read what the engine keeps: a frame
                // asked for them would show up in what they report.
                if name == "inspect_idle" || structure::is_structure_tool(&name) {
                    let args = params.get("arguments").cloned().unwrap_or(Json::Null);
                    host.note_inert_request();
                    let out = if name == "inspect_idle" {
                        self.inspect(host, &name, &args)
                    } else if structure::reads_tree(&name, &args) {
                        // The tree as the host has it now: no frame asked.
                        let tree = self.tree.clone().or_else(|| host.main_tree());
                        structure::call(&name, &args, tree.as_ref())
                    } else {
                        structure::call(&name, &args, None)
                    };
                    let content = match out {
                        Ok(text) => text_content(text, false),
                        Err(text) => text_content(text, true),
                    };
                    reply(rpc_result(&id, content));
                    return;
                }
                self.defer(host, request, era, ticket, reply);
            }
            _ => reply(rpc_error(&id, -32601, &unknown_method_text(&method))),
        }
    }

    /// The user's answer to a confirmation (`allow == false` refuses it).
    pub fn resolve_confirmation(&mut self, host: &mut dyn McpHost, id: u64, allow: bool) -> bool {
        let Some(index) = self.confirmations.iter().position(|c| c.id == id) else {
            return false;
        };
        let confirmation = self.confirmations.remove(index);
        if allow {
            // Still the asking client's call.
            let before = self.request_channel();
            self.set_request_channel(confirmation.channel);
            self.defer(
                host,
                confirmation.request,
                confirmation.era,
                confirmation.ticket,
                confirmation.reply,
            );
            self.set_request_channel(before);
        } else {
            self.stats.denied += 1;
            self.config
                .audit
                .record(AuditKind::McpCallDenied, &confirmation.audit_subject);
            let rid = confirmation
                .request
                .get("id")
                .cloned()
                .unwrap_or(Json::Null);
            (confirmation.reply)(rpc_result(&rid, text_content("refused by the user", true)));
        }
        true
    }

    /// The session lock: expiry and call rate. A refusal is audited.
    fn admit(&mut self, what: &str) -> Result<(), LockRefusal> {
        self.lock.admit().inspect_err(|refusal| {
            self.stats.denied += 1;
            self.config.audit.record(
                AuditKind::McpCallDenied,
                &format!("{what}: {}", refusal.message()),
            );
        })
    }

    /// Waits for the next frame (fresh semantic tree), then runs.
    fn defer(
        &mut self,
        host: &mut dyn McpHost,
        request: Json,
        era: Era,
        ticket: u64,
        reply: Reply,
    ) {
        if !host.draws_frames() {
            let id = request.get("id").cloned().unwrap_or(Json::Null);
            reply(rpc_result(&id, text_content(NO_FRAMES, true)));
            return;
        }
        let script = dev::Script::from_request(&request);
        self.pending.push(Pending {
            request,
            reply,
            frame: self.frame + 1,
            waited: 0,
            script,
            quiet: 0,
            started: false,
            revision_checked: false,
            held: None,
            press_took: false,
            since: None,
            measurement: None,
            ticket,
            era,
            channel: self.request_channel(),
        });
        self.wants_frames = true;
        host.request_next_frame();
    }

    /// The host built a frame while [`wants_frames`](Self::wants_frames):
    /// keeps its tree and counts the frame ([`on_tree`](Self::on_tree) then
    /// [`on_frame_end`](Self::on_frame_end)). Call
    /// [`process_pending`](Self::process_pending) next.
    pub fn on_frame(&mut self, tree: &AccessibilityTree) {
        self.on_tree(tree);
        self.on_frame_end();
    }

    /// The semantic tree changed (or is given once to a new listener):
    /// the server keeps it. Not a frame: a host publishes the tree only
    /// when it changed, and a wait on a still screen still needs its frames
    /// ([`on_frame_end`](Self::on_frame_end)).
    pub fn on_tree(&mut self, tree: &AccessibilityTree) {
        self.tree = Some(tree.clone());
        self.state.secrets.learn(tree);
    }

    /// The host finished a frame (after any [`on_tree`](Self::on_tree)
    /// of the same frame): the waits count it. Call
    /// [`process_pending`](Self::process_pending) next.
    pub fn on_frame_end(&mut self) {
        self.frame += 1;
        self.stats.frames_seen += 1;
        self.state.metrics.note_core();
    }

    /// The last [`process_pending`](Self::process_pending) only ran
    /// tools that read (waits, assertions) and resources: it changed nothing,
    /// and the host asks for no redraw because of it. A poll that runs after
    /// every frame and forced a redraw each time spun the loop while a
    /// script waited.
    pub fn last_pass_was_inert(&self) -> bool {
        self.inert_pass
    }

    /// Requests that waited for a frame run now.
    pub fn process_pending(&mut self, host: &mut dyn McpHost) {
        self.audit_dialog_answers();
        let frame = self.frame;
        let (ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|p| p.frame <= frame);
        self.pending = waiting;
        // A pass that only checks reads (a wait, a resource) changes
        // nothing on screen; the host then owes no redraw for it.
        self.inert_pass = ready.iter().all(|p| {
            let method = p.request.get("method").and_then(Json::as_str);
            let tool = p
                .request
                .get("params")
                .and_then(|params| params.get("name"))
                .and_then(Json::as_str)
                .unwrap_or_default();
            method == Some("resources/read")
                || crate::auth::tool_scope(tool) == Some(crate::auth::Scope::Read)
        });
        let before = self.request_channel();
        for pending in ready {
            // What it turns on belongs to the client that sent it.
            self.set_request_channel(pending.channel);
            let id = pending.request.get("id").cloned().unwrap_or(Json::Null);
            let params = pending.request.get("params").cloned().unwrap_or(Json::Null);
            let is_resource =
                pending.request.get("method").and_then(Json::as_str) == Some("resources/read");
            if is_resource {
                let uri = params.get("uri").and_then(Json::as_str).unwrap_or_default();
                let era = pending.era;
                if let Some((result, reply)) = self.run_pending_resource(host, uri, pending) {
                    reply(resource_reply(&id, era, result));
                }
                continue;
            }
            let name = params
                .get("name")
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned();
            let args = params.get("arguments").cloned().unwrap_or(Json::Null);
            if let Some((result, reply)) = self.run_pending_tool(host, &name, &args, pending) {
                reply(rpc_result(&id, result));
            }
        }
        self.set_request_channel(before);
        self.wants_frames = !self.pending.is_empty();
        if self.wants_frames {
            host.request_next_frame();
        }
        // The streams see this frame's resources (no frame asked).
        self.notify_listeners(host);
        if !self.wants_frames && self.recording.is_none() && !self.watches_tree() {
            // Nothing waits: drop the tree so nothing stale is kept.
            self.tree = None;
        }
    }

    /// The `server/discover` result (2026-07-28).
    fn discover(&self) -> Json {
        Json::object([
            (
                "supportedVersions",
                Json::Array(PROTOCOL_VERSIONS.iter().map(|v| Json::str(*v)).collect()),
            ),
            ("capabilities", self.capabilities()),
            ("instructions", Json::String(self.instructions())),
        ])
    }

    fn capabilities(&self) -> Json {
        Json::object([
            ("tools", Json::object::<&str>([])),
            // Per-resource updates (`resources/subscribe`, or
            // `subscriptions/listen` with `resourceSubscriptions`). The lists
            // never change during a run: no `listChanged`.
            ("resources", Json::object([("subscribe", Json::Bool(true))])),
            ("prompts", Json::object::<&str>([])),
        ])
    }

    fn instructions(&self) -> String {
        format!("Iron Engine UI app. Read iron://ui/accessibility-tree to find nodes (stable ids for this run, and a label path), then use the tools by id or label. When another client or the user may act on the same app, give the revision inspect_tree answered as if_revision to the tools that act: a call decided on a UI that changed is refused with what changed. Prefer wait_for over fixed delays, assert to check, run_script for a whole flow (atomic to undo it if a step fails), capture_screenshot/capture_compare for visuals, diagnose for what is wrong and compare_metrics to prove a change made it better. Passwords are always masked. Granted scopes: {}.", self.config.scopes.names().join(", "))
    }

    fn tools_list(&self) -> Json {
        let tools = all_tools()
            .filter(|(name, _, _)| self.config.is_allowed(name))
            .map(|(name, mutating, description)| {
                // One table (`TOOL_HINTS`); a tool missing from it is
                // described by its flag, as destructive when it changes the app.
                let hints = tool_hints(name).unwrap_or(ToolHints {
                    read_only: !mutating,
                    destructive: *mutating,
                    idempotent: !mutating,
                });
                let mut annotations = vec![
                    ("readOnlyHint", Json::Bool(hints.read_only)),
                    ("openWorldHint", Json::Bool(false)),
                ];
                if !hints.read_only {
                    annotations.push(("destructiveHint", Json::Bool(hints.destructive)));
                    annotations.push(("idempotentHint", Json::Bool(hints.idempotent)));
                }
                Json::object([
                    ("name", Json::str(*name)),
                    ("description", Json::str(*description)),
                    ("inputSchema", tool_schema(name)),
                    ("annotations", Json::object(annotations)),
                ])
            })
            .collect();
        Json::object([("tools", Json::Array(tools))])
    }

    fn resources_list(&self) -> Json {
        let mut items = vec![
            (URI_TREE, "Accessibility tree", "application/json"),
            (URI_THEME, "Theme and color tokens", "application/json"),
            (URI_PAGE, "Current page and pages", "application/json"),
            (URI_TELEMETRY, "Run telemetry", "application/json"),
            (
                URI_OBSERVE,
                "Observability (iron-observe)",
                "application/json",
            ),
            (
                URI_METRICS,
                "Metrics (OpenTelemetry, OTLP/JSON)",
                "application/json",
            ),
            (URI_COMMANDS, "Commands of the app", "application/json"),
            (
                crate::catalog::URI_CATALOG,
                "Component catalog (index; iron://ui/catalog/<name> for one)",
                "application/json",
            ),
        ];
        if self.config.allow_capture && self.config.scopes.contains(Scope::Capture) {
            items.push((URI_CAPTURE, "Window capture", "image/png"));
        }
        let resources = items
            .into_iter()
            .map(|(uri, name, mime)| {
                Json::object([
                    ("uri", Json::str(uri)),
                    ("name", Json::str(name)),
                    ("mimeType", Json::str(mime)),
                ])
            })
            .collect();
        Json::object([("resources", Json::Array(resources))])
    }

    fn read_resource(&mut self, host: &mut dyn McpHost, uri: &str) -> Result<Json, ResourceError> {
        let text = |mime: &str, body: String| {
            Json::object([(
                "contents",
                Json::Array(vec![Json::object([
                    ("uri", Json::str(uri)),
                    ("mimeType", Json::str(mime)),
                    ("text", Json::String(body)),
                ])]),
            )])
        };
        match uri {
            URI_THEME => Ok(text("application/json", host.theme_json().to_text())),
            URI_PAGE => {
                let current = self
                    .hooks
                    .current_page
                    .as_ref()
                    .map(|f| f())
                    .unwrap_or_default();
                let pages = self
                    .hooks
                    .pages
                    .iter()
                    .map(|(id, title)| {
                        Json::object([
                            ("id", Json::str(id.clone())),
                            ("title", Json::str(title.clone())),
                        ])
                    })
                    .collect();
                Ok(text(
                    "application/json",
                    Json::object([
                        ("current", Json::String(current)),
                        ("pages", Json::Array(pages)),
                    ])
                    .to_text(),
                ))
            }
            URI_TELEMETRY => Ok(text(
                "application/json",
                host.telemetry_json().unwrap_or_else(|| "null".to_owned()),
            )),
            URI_OBSERVE => Ok(text(
                "application/json",
                iron_engine_runtime::observe::global().to_json(),
            )),
            URI_METRICS => Ok(text(
                "application/json",
                self.collect_metrics(host).to_otlp_json(),
            )),
            URI_COMMANDS => {
                let mut items = Vec::new();
                if let Some(registry) = &self.hooks.commands {
                    registry.query_with(
                        "",
                        iron_engine_core::core::keyboard::KeyPlatform::Other,
                        &mut items,
                    );
                }
                let ids = items
                    .into_iter()
                    .map(|item| {
                        Json::object([
                            ("id", Json::String(item.id)),
                            ("title", Json::String(item.title)),
                            ("enabled", Json::Bool(item.enabled)),
                        ])
                    })
                    .collect();
                Ok(text("application/json", Json::Array(ids).to_text()))
            }
            URI_CAPTURE
                if self.config.allow_capture && self.config.scopes.contains(Scope::Capture) =>
            {
                // The GPU copy when this call waited for one.
                let (w, h, rgba) = self.grab(host)?;
                dev::check_capture_size(w, h)?;
                let png = crate::png::encode_rgba(w, h, &rgba)?;
                Ok(Json::object([(
                    "contents",
                    Json::Array(vec![Json::object([
                        ("uri", Json::str(uri)),
                        ("mimeType", Json::str("image/png")),
                        ("blob", Json::String(crate::png::base64(&png))),
                    ])]),
                )]))
            }
            crate::catalog::URI_CATALOG => Ok(text("application/json", crate::catalog::index())),
            _ => match uri
                .strip_prefix(crate::catalog::URI_CATALOG)
                .and_then(|rest| rest.strip_prefix('/'))
            {
                Some(name) => crate::catalog::entry(name)
                    .map(|body| text("application/json", body))
                    .ok_or_else(|| {
                        ResourceError::NotFound(format!(
                            "no component named {name} in the catalog (see {})",
                            crate::catalog::URI_CATALOG
                        ))
                    }),
                None => Err(ResourceError::NotFound(format!(
                    "unknown or unavailable resource {uri}"
                ))),
            },
        }
    }

    fn tree_resource(&self) -> Json {
        let body = self
            .tree
            .as_ref()
            .map(|tree| tree_json(tree).to_text())
            .unwrap_or_else(|| "null".to_owned());
        Json::object([(
            "contents",
            Json::Array(vec![Json::object([
                ("uri", Json::str(URI_TREE)),
                ("mimeType", Json::str("application/json")),
                ("text", Json::String(body)),
            ])]),
        )])
    }

    fn prompts_list(&self) -> Json {
        let arg = Json::Array(vec![Json::object([
            ("name", Json::str("page")),
            ("description", Json::str("Page id (see iron://ui/page)")),
            ("required", Json::Bool(true)),
        ])]);
        Json::object([(
            "prompts",
            Json::Array(vec![
                Json::object([
                    ("name", Json::str("test_page")),
                    ("description", Json::str("Functional test script for one page: keyboard path, activation and states.")),
                    ("arguments", arg.clone()),
                ]),
                Json::object([
                    ("name", Json::str("visual_acceptance")),
                    ("description", Json::str("Visual acceptance script for one page: capture, theme tokens and checklist.")),
                    ("arguments", arg),
                ]),
            ]),
        )])
    }

    fn prompt_get(&self, params: &Json) -> Result<Json, String> {
        let name = params
            .get("name")
            .and_then(Json::as_str)
            .unwrap_or_default();
        let page = params
            .get("arguments")
            .and_then(|a| a.get("page"))
            .and_then(Json::as_str)
            .unwrap_or_default();
        let title = self
            .hooks
            .pages
            .iter()
            .find(|(id, _)| id == page)
            .map(|(_, t)| t.clone())
            .ok_or_else(|| format!("unknown page {page:?}"))?;
        let text = match name {
            "test_page" => format!(
                "Test the page \"{title}\" (id {page}) of this app.\n1. Call navigate with page \"{page}\".\n2. Read iron://ui/accessibility-tree and list the focusable nodes.\n3. Press Tab through every focusable node and check that focus moves in reading order (read_value on each).\n4. Activate each button, switch and item with click; after each, call wait_for_frame and read the tree again; report state changes (toggled, selected, expanded, value).\n5. Report anything disabled, unlabeled or unreachable by keyboard."
            ),
            "visual_acceptance" => format!(
                "Visual acceptance of the page \"{title}\" (id {page}).\n1. Call navigate with page \"{page}\" and wait_for_frame.\n2. Read iron://ui/theme and iron://ui/capture.png.\n3. Check: text contrast against the surface roles, 8 dp spacing grid, 48 dp touch targets, focus ring visible after Tab, nothing clipped or overlapping.\n4. Report each issue with the node id from the accessibility tree."
            ),
            _ => return Err(format!("unknown prompt {name}")),
        };
        Ok(Json::object([
            ("description", Json::String(format!("{name} for {title}"))),
            (
                "messages",
                Json::Array(vec![Json::object([
                    ("role", Json::str("user")),
                    (
                        "content",
                        Json::object([("type", Json::str("text")), ("text", Json::String(text))]),
                    ),
                ])]),
            ),
        ]))
    }

    fn call_tool(
        &mut self,
        host: &mut dyn McpHost,
        name: &str,
        args: &Json,
    ) -> Result<String, String> {
        match name {
            "inspect_tree" | "inspect_audit" | "inspect_pick" | "inspect_idle" => {
                let out = self.inspect(host, name, args)?;
                // The tree and the node under a point say which structure
                // they are of: a tool that acts takes it as `if_revision`.
                let of_tree = name == "inspect_pick"
                    || (name == "inspect_tree"
                        && !matches!(
                            args.get("view").and_then(Json::as_str),
                            Some("timing" | "paint_check" | "functions")
                        ));
                Ok(match self.revision().filter(|_| of_tree) {
                    Some(revision) => revision::with_revision(out, revision),
                    None => out,
                })
            }
            "inspect_reactive" | "inspect_conductors" | "observe_causality" | "inspect_cleanup" => {
                let tree = if structure::reads_tree(name, args) {
                    self.tree.clone().or_else(|| host.main_tree())
                } else {
                    None
                };
                structure::call(name, args, tree.as_ref())
            }
            "wait_for_frame" => Ok(format!("frame {}", self.frame)),
            "read_value" => {
                let node = self.resolve(args)?;
                Ok(node_json(node, &self.path_of(node.id)).to_text())
            }
            "focus" => {
                let id = self.resolve_action(args)?.id;
                act(
                    host.dispatch_action(&SemanticAction::Focus(id)),
                    "focus",
                    id,
                )
            }
            "click" => {
                let id = self.resolve_action(args)?.id;
                act(
                    host.dispatch_action(&SemanticAction::Click(id)),
                    "click",
                    id,
                )
            }
            "select" => {
                let label = args
                    .get("label")
                    .and_then(Json::as_str)
                    .ok_or("label is required")?;
                let id = self.find_by_label(label, true, true)?.id;
                act(
                    host.dispatch_action(&SemanticAction::Click(id)),
                    "select",
                    id,
                )
            }
            "type" => {
                let text = args
                    .get("text")
                    .and_then(Json::as_str)
                    .ok_or("text is required")?;
                if text.len() > 10_000 {
                    return Err("text too long".to_owned());
                }
                self.focus_target(host, "type", args)?;
                // Replace: select all first (Ctrl+A), in the same call, so
                // no focus change in between collapses the selection.
                if args.get("replace").and_then(Json::as_bool) == Some(true)
                    && !host.inject_key(65, true)
                {
                    return Err("type: nothing took Ctrl+A to replace the text".to_owned());
                }
                act(host.inject_text(text.to_owned()), "type", WidgetId(0))
            }
            "press_keys" => {
                let keys = args
                    .get("keys")
                    .and_then(Json::as_str)
                    .ok_or("keys is required")?;
                let (code, mods) = key_chord(keys).map_err(|e| e.to_string())?;
                self.focus_target(host, "press_keys", args)?;
                let mut taken = if mods.shift || mods.alt {
                    host.inject_key_with(code, mods)
                } else {
                    host.inject_key(code, mods.ctrl)
                };
                // A printable key also types its text, as a keyboard does.
                if let Some(text) = typed_text(code, mods) {
                    taken |= host.inject_text(text);
                }
                if taken {
                    Ok(format!("pressed {keys}"))
                } else {
                    // Not an error (Escape with nothing open is normal), but
                    // the client learns that the focus had no taker.
                    Ok(format!(
                        "pressed {keys}; nothing took it (focus a node first)"
                    ))
                }
            }
            "scroll" => {
                let node = self.resolve(args)?;
                let (id, bounds) = (node.id, node.bounds);
                let up = args.get("direction").and_then(Json::as_str) == Some("up");
                let pages = args
                    .get("pages")
                    .and_then(Json::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 20);
                // A wheel over the node reaches the scroll view that holds it,
                // focusable or not; keys need a focused target that handles
                // PageUp/PageDown and are the fallback.
                let (x, y) = (
                    bounds.x + bounds.width * 0.5,
                    bounds.y + bounds.height * 0.5,
                );
                let step = if up { WHEEL_PAGE } else { -WHEEL_PAGE };
                // The pages that moved, up to the end of the content. A
                // short sheet reached its end on the second page, and that
                // page made the whole call "nothing scrolled".
                let mut moved = (0..pages)
                    .take_while(|_| host.inject_wheel(x, y, step))
                    .count() as u64;
                if moved == 0 && host.dispatch_action(&SemanticAction::Focus(id)) {
                    moved = (0..pages)
                        .take_while(|_| host.inject_key(if up { 33 } else { 34 }, false))
                        .count() as u64;
                }
                let way = if up { "up" } else { "down" };
                if moved == pages {
                    Ok(format!("scrolled {pages} page(s) {way}"))
                } else if moved > 0 {
                    Ok(format!(
                        "scrolled {moved} of {pages} page(s) {way}: the content ended"
                    ))
                } else {
                    Err(format!(
                        "scroll: nothing under node {} scrolled {way}",
                        id.0
                    ))
                }
            }
            "navigate" => {
                let page = args
                    .get("page")
                    .and_then(Json::as_str)
                    .ok_or("page is required")?;
                let navigate = self
                    .hooks
                    .navigate
                    .clone()
                    .ok_or("the app has no navigation")?;
                // `state` recreates the page after opening it.
                let state = match args.get("state").and_then(Json::as_str) {
                    None | Some("keep") => None,
                    Some("fresh") => Some(PageState::Fresh),
                    Some("session") => Some(PageState::Session),
                    Some(other) => {
                        return Err(format!("unknown state {other}: use keep, fresh or session"))
                    }
                };
                if !navigate(page) {
                    return Err(format!("unknown page {page}"));
                }
                let Some(state) = state else {
                    host.request_frame();
                    return Ok(format!("opened {page}"));
                };
                let recreate = self
                    .hooks
                    .recreate
                    .clone()
                    .ok_or("the app cannot recreate a page")?;
                // `caches` overrides what the state does by default
                // (fresh empties them, session keeps them).
                let clear_caches = match args.get("caches").and_then(Json::as_str) {
                    None => state == PageState::Fresh,
                    Some("clear") => true,
                    Some("keep") => false,
                    Some(other) => {
                        return Err(format!("unknown caches {other}: use keep or clear"))
                    }
                };
                // `values` gives named state its starting value.
                let mut given = iron_engine_core::core::graph::StateSnapshot::default();
                if let Some(values) = args.get("values") {
                    let Json::Object(entries) = values else {
                        return Err("values must be an object of name to value".to_owned());
                    };
                    for (name, value) in entries {
                        let text = match value {
                            Json::String(text) => text.clone(),
                            Json::Bool(on) => on.to_string(),
                            Json::Number(n) => n.to_string(),
                            _ => {
                                return Err(format!(
                                    "values.{name} must be a string, a number or a boolean"
                                ))
                            }
                        };
                        given.insert(name.clone(), text);
                    }
                }
                // The rebuilt widgets are new: the focus is given up first,
                // so the rebuild is not reported as a focus lost by accident.
                host.clear_focus();
                if state == PageState::Session && !given.is_empty() {
                    // The app keeps the live state: the values go into it.
                    let _ = iron_engine_core::core::graph::restore_named(&given);
                }
                if !recreate(state) {
                    return Err(format!("{page} has nothing to recreate"));
                }
                if state == PageState::Fresh && !given.is_empty() {
                    // The new page takes them as it creates its state.
                    iron_engine_core::core::graph::restore_named_on_rebuild(&given);
                }
                if clear_caches {
                    // A first visit shapes its text and decodes its images.
                    iron_engine_core::text::layout::TextLayout::clear_cache();
                    iron_engine_core::image::clear_decode_cache();
                }
                host.request_frame();
                Ok(format!(
                    "opened {page} ({}, caches {}, {} value(s) given)",
                    state.as_str(),
                    if clear_caches { "cleared" } else { "kept" },
                    given.len()
                ))
            }
            "run_command" => {
                let id = args
                    .get("id")
                    .and_then(Json::as_str)
                    .ok_or("id is required")?;
                let registry = self
                    .hooks
                    .commands
                    .clone()
                    .ok_or("the app has no commands")?;
                if registry.run(id) {
                    host.request_frame();
                    Ok(format!("ran {id}"))
                } else {
                    Err(format!("command {id} is unknown or disabled"))
                }
            }
            "observe_snapshot" => {
                let out = observe_snapshot_json();
                Ok(match self.revision() {
                    Some(revision) => revision::with_revision(out, revision),
                    None => out,
                })
            }
            "observe_trace" => Ok(iron_engine_runtime::observe::global().to_chrome_trace()),
            "observe_control" => {
                let observer = iron_engine_runtime::observe::global();
                if let Some(on) = args.get("enabled").and_then(Json::as_bool) {
                    observer.set_enabled(on);
                    // While recording, a watch thread tells when the UI
                    // thread stops answering (read_faults lists the hangs).
                    iron_engine_runtime::observe::watch_hangs(on);
                }
                if let Some(limit) = args.get("hang_ms") {
                    let ms = limit
                        .as_u64()
                        .filter(|ms| (10..=60_000).contains(ms))
                        .ok_or("hang_ms is a whole number of milliseconds, from 10 to 60000")?;
                    iron_engine_runtime::observe::set_hang_limit(std::time::Duration::from_millis(
                        ms,
                    ));
                }
                if let Some(on) = args.get("tracing").and_then(Json::as_bool) {
                    observer.set_tracing(on);
                }
                if args.get("reset").and_then(Json::as_bool) == Some(true) {
                    observer.reset();
                    iron_engine_runtime::observe::clear_hangs();
                }
                // A new phase of the telemetry resource too.
                if args.get("reset_telemetry").and_then(Json::as_bool) == Some(true)
                    && !host.telemetry_reset()
                {
                    return Err("this host records no telemetry".to_owned());
                }
                Ok(format!("observe enabled={}", observer.is_enabled()))
            }
            _ => Err(format!("unknown tool {name}")),
        }
    }

    /// `inspect_tree` with `since` and/or `baseline`. A tree is kept
    /// only when a client gives `baseline`; a change is computed only when it
    /// gives `since`. Both may be given in one call: the change is computed
    /// against the old tree first, then the name keeps the current one.
    fn tree_since(
        &mut self,
        snapshot: iron_engine_core::inspector::Snapshot,
        json: bool,
        since: Option<&str>,
        keep: Option<&str>,
    ) -> Result<String, String> {
        if since.is_some() && json {
            return Err(
                "since gives text lines: leave format out, or use format \"text\"".to_owned(),
            );
        }
        if let Some(name) = keep {
            let known = self.tree_baselines.iter().any(|(n, _)| n == name);
            if !known && self.tree_baselines.len() >= tree_diff::MAX_BASELINES {
                let names: Vec<&str> = self
                    .tree_baselines
                    .iter()
                    .map(|(n, _)| n.as_str())
                    .collect();
                return Err(format!(
                    "{} tree baselines are kept already ({}): give baseline one of these names, or none",
                    tree_diff::MAX_BASELINES,
                    names.join(", ")
                ));
            }
        }
        let whole = if json {
            snapshot.to_json()
        } else {
            snapshot.to_text()
        };
        let reply = match since {
            None => whole,
            Some(name) => match self.tree_baselines.iter().find(|(n, _)| n == name) {
                Some((_, old)) => {
                    let changes = tree_diff::changes(old, &snapshot);
                    if changes.is_empty() {
                        format!(
                            "nothing changed since baseline {name:?} ({} nodes)\n",
                            snapshot.nodes.len()
                        )
                    } else {
                        changes
                    }
                }
                None => format!(
                    "no baseline named {name:?}: the whole tree follows. Send baseline {name:?} with a call to keep one, then since {name:?} for the changes.\n{whole}"
                ),
            },
        };
        if let Some(name) = keep {
            match self.tree_baselines.iter_mut().find(|(n, _)| n == name) {
                Some(slot) => slot.1 = snapshot,
                None => self.tree_baselines.push((name.to_owned(), snapshot)),
            }
        }
        Ok(reply)
    }

    /// Node by `id` (number) or `label` (string).
    /// The `inspect_*` tools (all read-only), over the tree of this frame.
    fn inspect(
        &mut self,
        host: &mut dyn McpHost,
        name: &str,
        args: &Json,
    ) -> Result<String, String> {
        use iron_engine_core::inspector::{audit, audit_scene, AuditConfig, IdleReport, Snapshot};
        let json = args.get("format").and_then(Json::as_str) == Some("json");
        if name == "inspect_idle" {
            let action = args
                .get("action")
                .and_then(Json::as_str)
                .unwrap_or_default();
            let counters = host
                .frame_counters()
                .ok_or("the app has no diagnostics attached (WinitApp::with_diagnostics)")?;
            return match action {
                "start" => {
                    self.idle_baseline =
                        Some((counters, self.stats.frames_seen, host.rest_owners()));
                    Ok("idle check started: leave the app alone, then call inspect_idle with action \"stop\"".to_owned())
                }
                "stop" => {
                    let (base, frames_at_start, owners_at_start) = self
                        .idle_baseline
                        .take()
                        .ok_or("call inspect_idle with action \"start\" first")?;
                    let report = IdleReport::between(base, counters);
                    let mcp_frames = self.stats.frames_seen.saturating_sub(frames_at_start);
                    // An image on its placeholder does no work, so the
                    // counters above cannot show it; at rest it is stuck.
                    let waiting = iron_engine_core::image::image_widgets().waiting;
                    let images = if waiting > 0 {
                        format!("\nimages still on their placeholder: {waiting} (at rest, with no decode running, they are stuck)")
                    } else {
                        String::new()
                    };
                    let owners = rest_owners_since(owners_at_start, host.rest_owners());
                    let text = format!(
                        "{}\nframes requested by this MCP server in the interval: {mcp_frames} (their work is included above){owners}{images}",
                        report.summary()
                    );
                    // A script can require rest: every frame of the
                    // interval was one this server asked for.
                    let frames = report
                        .moved
                        .iter()
                        .find(|(name, _)| *name == "frames")
                        .map_or(0, |(_, n)| *n);
                    let app_frames = frames.saturating_sub(mcp_frames);
                    if args.get("expect_rest").and_then(Json::as_bool) == Some(true)
                        && app_frames > 0
                    {
                        return Err(format!(
                            "the app drew {app_frames} frame(s) of its own in the interval, not at rest:\n{text}"
                        ));
                    }
                    Ok(text)
                }
                _ => Err("action must be \"start\" or \"stop\"".to_owned()),
            };
        }
        // The time of each component is not about the tree of one frame.
        if name == "inspect_tree" {
            match args.get("view").map(Json::as_str) {
                None | Some(Some("tree")) => {}
                Some(Some("timing")) => return structure::component_timing(args),
                Some(Some("paint_check")) => return structure::paint_check(args),
                Some(Some("functions")) => return crate::functions::function_map(args),
                Some(_) => return Err(
                    "view must be \"tree\" (default), \"timing\", \"paint_check\" or \"functions\""
                        .to_owned(),
                ),
            }
        }
        let tree = self.tree.as_ref().ok_or("no frame yet")?;
        let mut snapshot = Snapshot::capture(tree);
        match name {
            "inspect_tree" => {
                if let Some(file) = args.get("created_in") {
                    let file = file
                        .as_str()
                        .filter(|f| !f.is_empty())
                        .ok_or("created_in is part of a file path (a string)")?;
                    snapshot = snapshot.created_in(file);
                    if snapshot.nodes.is_empty() {
                        return Err(format!(
                            "no widget on screen was created in a file whose path has \"{file}\" \
                             (the app needs the inspector feature for widget origins)"
                        ));
                    }
                }
                let since = args.get("since").and_then(Json::as_str);
                let keep = args.get("baseline").and_then(Json::as_str);
                if args.get("since").is_some() && since.is_none() {
                    return Err(
                        "since is the name of a tree kept with baseline (a string)".to_owned()
                    );
                }
                if args.get("baseline").is_some() && keep.is_none() {
                    return Err("baseline is a name (a string) to keep this tree under".to_owned());
                }
                if since.is_none() && keep.is_none() {
                    // The default: nothing is kept or compared (zero cost).
                    return Ok(if json {
                        snapshot.to_json()
                    } else {
                        snapshot.to_text()
                    });
                }
                self.tree_since(snapshot, json, since, keep)
            }
            "inspect_audit" => {
                // With the frame's colours, the contrast rules too.
                let config = iron_engine_core::inspector::project_audit_config();
                let report = match host.scene_samples() {
                    Some(samples) => audit_scene(&snapshot, &samples, config),
                    None => audit(&snapshot, config),
                };
                // A gate for scripts: a finding this severe fails the call.
                let gate = match args.get("fail_on").and_then(Json::as_str) {
                    None => None,
                    Some("error") => Some(iron_engine_core::inspector::Severity::Error),
                    Some("warning") => Some(iron_engine_core::inspector::Severity::Warning),
                    Some(other) => {
                        return Err(format!("unknown fail_on {other}: use error or warning"))
                    }
                };
                if let Some(gate) = gate {
                    let failing = report
                        .findings
                        .iter()
                        .filter(|f| f.severity >= gate)
                        .count();
                    if failing > 0 {
                        return Err(format!(
                            "{failing} finding(s) at {} or worse:\n{}",
                            gate.as_str(),
                            report.to_text()
                        ));
                    }
                }
                Ok(if json {
                    report.to_json()
                } else if report.findings.is_empty() {
                    "no findings".to_owned()
                } else {
                    report.to_text()
                })
            }
            "inspect_pick" => {
                let x = args
                    .get("x")
                    .and_then(Json::as_f64)
                    .ok_or("x is required")? as f32;
                let y = args
                    .get("y")
                    .and_then(Json::as_f64)
                    .ok_or("y is required")? as f32;
                let node = snapshot
                    .pick(x, y)
                    .ok_or_else(|| format!("no visible node at ({x}, {y})"))?;
                let path: Vec<String> = snapshot
                    .path(node.id)
                    .iter()
                    .map(|n| format!("{}#{}", n.role, n.id))
                    .collect();
                let report = audit(&snapshot, AuditConfig::default());
                let mut out = format!(
                    "{}path: {}\n",
                    single_node_text(&snapshot, node.id),
                    path.join(" > ")
                );
                for f in report.findings.iter().filter(|f| f.node == node.id) {
                    out.push_str(&format!(
                        "[{}] {}: {}\n",
                        f.severity.as_str(),
                        f.rule.code(),
                        f.message
                    ));
                }
                Ok(out)
            }
            _ => Err(format!("unknown tool {name}")),
        }
    }

    fn resolve(&self, args: &Json) -> Result<&AccessibleNode, String> {
        self.resolve_as(args, false)
    }

    /// The revision of the structure on screen (`None`: no frame yet).
    fn revision(&mut self) -> Option<u64> {
        self.tree.as_ref().map(|tree| self.revisions.of(tree))
    }

    /// `if_revision` of a call: `Err` is the refusal when the UI's
    /// structure is no longer the one the client decided on. A call that
    /// does not give it is never refused.
    pub(super) fn check_revision(&mut self, args: &Json) -> Result<(), String> {
        let Some(given) = args.get("if_revision").filter(|v| !matches!(v, Json::Null)) else {
            return Ok(());
        };
        let given = given
            .as_u64()
            .ok_or("if_revision is the revision number inspect_tree gave")?;
        let current = self.revision().ok_or("no frame yet")?;
        if given == current {
            Ok(())
        } else {
            Err(self.revisions.stale(given))
        }
    }

    /// [`resolve`](Self::resolve) for a tool that acts on the node (click,
    /// focus, keys): among several usable nodes of one label, the only one
    /// on screen is the one meant (IMM-V2). Queries (`read_value`, `assert`)
    /// keep answering that the label is ambiguous.
    pub(super) fn resolve_action(&self, args: &Json) -> Result<&AccessibleNode, String> {
        self.resolve_as(args, true)
    }

    fn resolve_as(&self, args: &Json, on_screen: bool) -> Result<&AccessibleNode, String> {
        let tree = self.tree.as_ref().ok_or("no frame yet")?;
        if let Some(text) = self.selector_arg(args)? {
            return self.one_by_selector(text);
        }
        if let Some(id) = args.get("id").and_then(Json::as_u64) {
            return tree
                .nodes
                .get(&WidgetId(id))
                .ok_or_else(|| format!("no node with id {id}"));
        }
        if let Some(tag) = args.get("tag").and_then(Json::as_str) {
            // The newest tagged widget that is on screen now.
            return iron_engine_core::core::test_tag::widgets_tagged(tag)
                .iter()
                .find_map(|id| tree.nodes.get(id))
                .ok_or_else(|| format!("no node tagged {tag:?} on screen"));
        }
        let label = args
            .get("label")
            .and_then(Json::as_str)
            .ok_or("give id, tag or label")?;
        // A role narrows the match, and label_exact refuses substrings.
        let role = args.get("role").and_then(Json::as_str);
        if role.is_some() || dev::label_exact(args) {
            let found = self.matching(role, Some(label), dev::label_exact(args))?;
            return match found.as_slice() {
                [one] => Ok(*one),
                [] => Err(format!(
                    "no node labeled {label:?}{}",
                    role.map(|r| format!(" with role {r}")).unwrap_or_default()
                )),
                many => {
                    if let Some(one) = self.prefer_usable(many, on_screen) {
                        return Ok(one);
                    }
                    Err(format!(
                        "{} nodes labeled {label:?}; use id or tag (one of {}){}",
                        many.len(),
                        many.iter()
                            .take(6)
                            .map(|n| n.id.0.to_string())
                            .collect::<Vec<_>>()
                            .join(", "),
                        target::candidates(many)
                    ))
                }
            };
        }
        self.find_by_label(label, false, on_screen)
    }

    /// The node `label` names; `on_screen` as in [`resolve_action`](Self::resolve_action).
    fn find_by_label(
        &self,
        label: &str,
        activatable: bool,
        on_screen: bool,
    ) -> Result<&AccessibleNode, String> {
        let found = self.label_matches(None, Some(label), false, activatable)?;
        match found.as_slice() {
            [one] => Ok(one),
            [] => Err(format!("no node labeled {label:?}")),
            many => {
                // The only usable one, or the only usable one on screen.
                if let Some(one) = self.prefer_usable(many, on_screen) {
                    return Ok(one);
                }
                let ids: Vec<String> = many.iter().take(6).map(|n| n.id.0.to_string()).collect();
                Err(format!(
                    "{} nodes labeled {label:?}; use id (one of {}){}",
                    many.len(),
                    ids.join(", "),
                    target::candidates(many)
                ))
            }
        }
    }

    fn path_of(&self, id: WidgetId) -> String {
        let Some(tree) = &self.tree else {
            return String::new();
        };
        let mut parents = HashMap::new();
        for (parent, children) in &tree.children {
            for child in children {
                parents.insert(*child, *parent);
            }
        }
        node_path(tree, &parents, id)
    }
}

fn act(done: bool, what: &str, id: WidgetId) -> Result<String, String> {
    if done {
        Ok(format!("{what} ok"))
    } else if id.0 == 0 {
        Err(format!("{what}: nothing took the input"))
    } else {
        Err(format!(
            "{what}: node {} refused (disabled, hidden or not applicable)",
            id.0
        ))
    }
}

/// What the audit log and telemetry get for a tool call: the tool name only,
/// never its arguments (they may hold typed text).
fn audit_subject(name: &str, _params: &Json) -> String {
    format!("tool {name}")
}

/// Resource URI of the accessibility tree.
pub const URI_TREE: &str = "iron://ui/accessibility-tree";
/// Resource URI of the active theme.
pub const URI_THEME: &str = "iron://ui/theme";
/// Resource URI of the current page.
pub const URI_PAGE: &str = "iron://ui/page";
/// Resource URI of the telemetry snapshot.
pub const URI_TELEMETRY: &str = "iron://ui/telemetry";
/// Resource URI of the command list.
pub const URI_COMMANDS: &str = "iron://ui/commands";
/// Wheel delta of one `scroll` page, in dp.
const WHEEL_PAGE: f32 = 400.0;

/// Resource URI of the window capture (PNG).
pub const URI_CAPTURE: &str = "iron://ui/capture.png";

/// Resource URI of the iron-observe JSON.
pub const URI_OBSERVE: &str = "iron://ui/observe";

/// Observer JSON plus the guardian report, as one JSON object.
/// Every metric as the payload of OTLP/JSON.
pub const URI_METRICS: &str = "iron://ui/metrics";

/// The inventory of caches: what each holds, its limit and its hits.
fn caches_json(caches: &[iron_engine_runtime::guardian::CacheReport]) -> Json {
    let opt = |v: Option<u64>| v.map_or(Json::Null, |v| Json::Number(v as f64));
    Json::Array(
        caches
            .iter()
            .map(|c| {
                Json::object([
                    ("name", Json::str(c.name)),
                    ("bytes", Json::Number(c.usage.bytes as f64)),
                    ("budget_bytes", opt(c.usage.budget_bytes)),
                    ("entries", Json::Number(c.usage.entries as f64)),
                    ("hits", opt(c.usage.hits)),
                    ("misses", opt(c.usage.misses)),
                    ("evictions", opt(c.usage.evictions)),
                    ("reclaimed_bytes", Json::Number(c.reclaimed_bytes as f64)),
                ])
            })
            .collect(),
    )
}

fn observe_snapshot_json() -> String {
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
    let guardian = Json::object([
        ("held_by_label", Json::Array(held)),
        (
            "oldest_frame_age",
            report
                .oldest_frame_age
                .map_or(Json::Null, |a| Json::Number(a as f64)),
        ),
        ("deferred", Json::Number(report.deferred as f64)),
        (
            "orphans_swept_total",
            Json::Number(report.orphans_swept_total as f64),
        ),
        ("failures_total", Json::Number(report.failures_total as f64)),
        (
            "purged_bytes_total",
            Json::Number(report.purged_bytes_total as f64),
        ),
        ("caches", caches_json(&report.caches)),
    ]);
    let observer = iron_engine_runtime::observe::global().to_json();
    let observer = Json::parse(&observer).unwrap_or_else(|_| Json::str(observer));
    Json::object([("observe", observer), ("guardian", guardian)]).to_text()
}

/// Whether `args` names a node (`id`, `tag` or `label`).
fn has_target(args: &Json) -> bool {
    ["id", "tag", "label", "selector"]
        .iter()
        .any(|k| args.get(k).is_some())
}

/// `inspect_idle` start point: counters, frames seen, rest owners.
type IdleBaseline = (
    iron_engine_core::core::diagnostics::FrameCounters,
    u64,
    Option<Vec<(&'static str, u64, u64)>>,
);

/// The rest owners of an `inspect_idle` interval (the same names as
/// the telemetry's `pages[].rest_owners`), as a line; empty without telemetry.
fn rest_owners_since(
    before: Option<Vec<(&'static str, u64, u64)>>,
    now: Option<Vec<(&'static str, u64, u64)>>,
) -> String {
    let (Some(before), Some(now)) = (before, now) else {
        return String::new();
    };
    let moved: Vec<String> = now
        .iter()
        .filter_map(|(name, idle, visible)| {
            let (idle0, visible0) = before
                .iter()
                .find(|o| o.0 == *name)
                .map_or((0, 0), |o| (o.1, o.2));
            let idle = idle.saturating_sub(idle0);
            let visible = visible.saturating_sub(visible0);
            (idle + visible > 0).then(|| format!("{name} (idle {idle}, visible {visible})"))
        })
        .collect();
    if moved.is_empty() {
        "\nrest frames since start: none".to_owned()
    } else {
        format!("\nrest frames since start, by owner: {}", moved.join(", "))
    }
}

#[cfg(test)]
mod audit_subject_tests {
    use super::*;

    #[test]
    fn s4_tool_arguments_never_reach_the_audit_subject() {
        let params = Json::object([
            ("name", Json::str("type")),
            ("arguments", Json::object([("text", Json::str("s3cr3t"))])),
        ]);
        let subject = audit_subject("type", &params);
        assert!(!subject.contains("s3cr3t"), "{subject}");
        assert_eq!(subject, "tool type");
    }
}
