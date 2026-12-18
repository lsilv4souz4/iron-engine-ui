//! Dialog automation asked too late: the platform services of the process
//! already exist without it, so `dialog_answer` says the app must restart
//! with the mode on, and the server tells the app. Its own binary because
//! the shared services are one per process.
#![cfg(not(target_arch = "wasm32"))]

use iron_components::security::SecurityProfile;
use iron_mcp::json::Json;
use iron_mcp::server::McpCaptureError;
use iron_mcp::{AppHooks, McpConfig, McpError, McpHost, McpServer};
use std::cell::RefCell;
use std::rc::Rc;

struct Host;

impl McpHost for Host {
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
    fn request_frame(&mut self) {}
    fn theme_json(&self) -> Json {
        Json::Null
    }
    fn capture_rgba(&mut self) -> Result<(u32, u32, Vec<u8>), McpCaptureError> {
        Err(McpCaptureError::failed("no capture"))
    }
    fn telemetry_json(&self) -> Option<String> {
        None
    }
}

#[test]
fn a_late_request_tells_the_app_to_restart() -> Result<(), McpError> {
    // The app's services come to exist first, without the automation mode.
    let _ = iron_platform_detect::shared();
    let profile = SecurityProfile {
        mcp_allowed: true,
        ..SecurityProfile::default()
    };
    let config = McpConfig::development(&profile)?.with_rate_limit(None);
    let audit = config.audit.clone();
    let mut server = McpServer::new(config, AppHooks::default());
    assert!(server.needs_restart_for_dialog_automation());
    assert!(audit
        .entries()
        .iter()
        .any(|e| e.subject.contains("restart the app")));
    let replies = Rc::new(RefCell::new(Vec::new()));
    let sink = replies.clone();
    let text = Json::object([
        ("jsonrpc", Json::str("2.0")),
        ("id", Json::Number(1.0)),
        ("method", Json::str("tools/call")),
        (
            "params",
            Json::object([
                ("name", Json::str("dialog_answer")),
                (
                    "arguments",
                    Json::object([("kind", Json::str("message")), ("button", Json::str("yes"))]),
                ),
            ]),
        ),
    ])
    .to_text();
    server.handle_text(
        &mut Host,
        &text,
        Box::new(move |r| sink.borrow_mut().push(r)),
    );
    let tree = iron_engine_core::core::accessibility::AccessibilityTree::new();
    for _ in 0..10 {
        if !replies.borrow().is_empty() {
            break;
        }
        server.on_frame(&tree);
        server.process_pending(&mut Host);
    }
    let reply = replies.borrow().first().cloned().unwrap_or_default();
    assert!(reply.contains("isError\":true"), "{reply}");
    assert!(reply.contains("cannot be answered in this run"), "{reply}");
    assert!(reply.contains("restart the app"), "{reply}");
    assert_eq!(iron_platform::scripted_dialogs::queued_dialog_answers(), 0);
    Ok(())
}
