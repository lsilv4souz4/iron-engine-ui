//! # iron-mcp
//!
//! **Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-engine-runtime` (conductors, telemetry, guardian, shared helpers), `iron-engine-core` (widget and accessibility trees),
//! `iron-components` (component catalog), `iron-host-winit` (live app host, with its `inspector` module for tree
//! snapshots and audits), `iron-platform` (platform contracts),
//! `iron-platform-detect` (current platform services).
//!
//! Exposes an Iron Engine UI app to AI agents through the Model Context
//! Protocol, with an in-house JSON-RPC 2.0 and JSON implementation (no
//! third-party crates) and two transports: stdio and HTTP on loopback only.
//! On the web host a JS function is the transport.
//!
//! * **Resources:** accessibility tree (roles, labels, values, states, ids
//!   stable for the run plus a label path), theme tokens, current page,
//!   telemetry, commands, window capture (PNG).
//! * **Tools:** focus, click, type, press_keys, scroll, select, read_value,
//!   wait_for_frame (no polling: answered after the next frame), navigate,
//!   run_command.
//! * **Prompts:** test and visual-acceptance scripts per app page.
//! * **Development tools** ([`DEV_TOOLS`]): screenshots of the window or of
//!   one node and comparison with a kept baseline, `wait_for` (frame by
//!   frame, no fixed delays), `assert`, `run_script` (one step per frame),
//!   `set_environment` (theme, locale, direction, motion), `resize_window`,
//!   `read_logs`, `hover` and `drag`.
//! * **Several clients on one app:** `inspect_tree` answers the revision of
//!   the UI's structure; a tool that acts takes it as `if_revision` and is
//!   refused, with what was mounted or unmounted, when the UI is no longer
//!   the one the client read. `run_script` with `atomic` writes the app's
//!   named state back when a step fails.
//! * **Measuring and improving:** `read_metrics` (everything the app knows
//!   about itself, with OpenTelemetry names; the resource
//!   `iron://ui/metrics` is the OTLP/JSON payload), `diagnose` (each problem
//!   with its evidence, where to look in the source and how to prove the fix)
//!   and `compare_metrics` (runs before and after a change, and whether it
//!   got better beyond the noise).
//! * **Security:** off unless the [`SecurityProfile`] has `mcp_allowed`;
//!   per-session token (HTTP/web); an internal lock in the server, so every
//!   transport passes it: each tool belongs to a [`Scope`] (read, interact,
//!   environment, debug, capture) and runs only inside the granted
//!   [`ScopeSet`] and the tool allowlist (read and debug by default,
//!   [`McpConfig::development`] grants all), session expiry
//!   ([`McpConfig::with_session_ttl`]) and a call rate
//!   ([`DEFAULT_RATE_LIMIT`]); script steps pass the same checks; capture
//!   needs the capture scope and no capture protection; passwords always
//!   masked and never compared; every call and refusal in the [`AuditLog`];
//!   optional user confirmation of mutating calls; loopback `Host`/`Origin`
//!   checks.
//!
//! Usage on the desktop:
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use iron_mcp::{AppHooks, McpConfig};
//! let profile = iron_components::security::SecurityProfile {
//!     mcp_allowed: true,
//!     ..Default::default()
//! };
//! let config = McpConfig::development(&profile)?;
//! let app = iron_host_winit::WinitApp::new("app", 800, 600);
//! let handle = app.main_handle();
//! let app = iron_mcp::install(app, config, AppHooks::default());
//! let _stdio = iron_mcp::start_stdio(handle);
//! app.run()?;
//! # Ok(()) }
//! ```
//!
//! [`SecurityProfile`]: iron_components::security::SecurityProfile
//! [`AuditLog`]: iron_components::security::AuditLog

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

pub mod auth;
pub mod catalog;
pub use auth::{LockRefusal, Scope, ScopeSet};
#[cfg(not(target_arch = "wasm32"))]
mod client_channels;
mod functions;
#[cfg(not(target_arch = "wasm32"))]
mod http_session;
#[cfg(not(target_arch = "wasm32"))]
mod idle_lease;
pub mod json;
mod outbox;
mod png;
pub mod runtime;
pub mod server;
#[cfg(not(target_arch = "wasm32"))]
mod transport;
#[cfg(target_arch = "wasm32")]
pub mod web;

pub use runtime::{
    attach, cleanup_temp_files, end_session, resolve_confirmation, status, submit, McpAttachment,
};
#[cfg(feature = "winit")]
mod winit_host;
pub use server::ToolHints;
pub use server::{
    all_tools, read_only_tools, tool_hints, AppHooks, BackGesture, EnvironmentChange,
    FeedbackReport, FileInput, KeyModifiers, LifecycleEvent, McpCaptureError, McpConfig, McpError,
    McpHost, McpServer, McpStats, NavigationState, PageState, PointerButton, PointerInput,
    RecreateHook, SystemChange, TouchPhase, ANIMATION_TOOLS, AUTOMATION_TOOLS, BASELINE_DIR_VAR,
    DEFAULT_BASELINE_DIR, DEFAULT_RATE_LIMIT, DEV_TOOLS, NAVIGATION_STATE, STRUCTURE_TOOLS,
    SYSTEM_BACK_COMMAND, TESTER_TOOLS, TOOLS, TOOL_HINTS,
};
pub use server::{
    deliver_token, link_asks_for_mcp, remove_token_file, token_file_path, McpTokenFileError,
    TokenDelivery, TOKEN_FILE,
};
pub use server::{Era, RequestHeaders, PROTOCOL_VERSIONS};
#[cfg(not(target_arch = "wasm32"))]
pub use transport::{start_http, start_http_with, start_stdio, HttpLimits};
#[cfg(feature = "winit")]
pub use winit_host::install;
