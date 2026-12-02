#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A client waits for a change instead of polling. The MCP server
//! had no push path: no SSE stream, no `subscriptions/listen` (2026-07-28),
//! no `resources/subscribe` (2025-11-25). These tests run the real window
//! host (`WinitApp`, driven frame by frame with no window) behind the real
//! HTTP transport on loopback, with a raw TCP client in the same process.
//!
//! What they hold: updates arrive for a change; a still app with a client
//! attached draws no frame and sends nothing; the token rules are the
//! ones of every request; a client that stops reading cannot grow the
//! queue; the stream ends cleanly when the session ends or the client
//! leaves.

// The HTTP transport listens on a socket: it does not exist on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use iron_components::security::{AuditLog, SecurityProfile};
use iron_components::widgets::{ButtonVariant, Md3Button};
use iron_host_winit::WinitApp;
use iron_mcp::json::Json;
use iron_mcp::{AppHooks, HttpLimits, McpConfig};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const W: u32 = 400;
const H: u32 = 300;
const THEME: &str = "iron://ui/theme";
const TREE: &str = "iron://ui/accessibility-tree";
const PAGE: &str = "iron://ui/page";

struct Session {
    app: WinitApp,
    now: Instant,
    port: u16,
    token: String,
}

impl Session {
    fn new(limits: HttpLimits) -> Self {
        let profile = SecurityProfile {
            mcp_allowed: true,
            ..SecurityProfile::default()
        };
        let config = McpConfig::from_profile(&profile)
            .unwrap()
            .with_all_tools()
            .with_confirmation(false);
        let app = WinitApp::new("MCP test", W, H)
            .with_root(Md3Button::new("Save", ButtonVariant::Filled));
        let app = iron_mcp::install(app, config, AppHooks::default());
        let token = iron_mcp::server::new_token();
        let (addr, _thread) = iron_mcp::start_http_with(
            app.main_handle(),
            0,
            token.clone(),
            AuditLog::new(64),
            limits,
        )
        .unwrap();
        let mut session = Self {
            app,
            now: Instant::now(),
            port: addr.port(),
            token,
        };
        // The button's entrance settles; then nothing moves.
        session.requested_frames(60);
        session
    }

    /// Drives `steps` loop turns, drawing a frame only when something asked
    /// for one (a redraw or a paced frame), as the real loop does. A short
    /// sleep per turn lets the client threads run. Returns the frames drawn.
    fn requested_frames(&mut self, steps: u32) -> u32 {
        let mut drawn = 0;
        for _ in 0..steps {
            self.now += Duration::from_millis(16);
            self.app.drain_pending_tasks();
            if self.app.paced_frame_pending() || self.app.redraw_invalidated {
                self.app.redraw_invalidated = false;
                self.app.step_frame_with_now(self.now);
                assert!(self.app.build_main_scene(W, H));
                drawn += 1;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        drawn
    }

    /// Turns the loop until `rx` has a message (at most `steps` turns).
    fn until(&mut self, rx: &Receiver<Event>, steps: u32) -> Option<Event> {
        for _ in 0..steps {
            if let Ok(event) = rx.try_recv() {
                return Some(event);
            }
            self.requested_frames(1);
        }
        rx.try_recv().ok()
    }

    /// An app job that changes the theme (what a settings switch does).
    fn set_dark(&mut self, dark: bool) {
        let posted = self.app.main_handle().post(move |cx| {
            cx.set_dark_mode(dark);
        });
        assert!(posted.is_ok());
    }

    fn stats(&self) -> iron_mcp::McpStats {
        iron_mcp::status().unwrap()
    }

    fn head(&self, method: &str, extra: &str) -> String {
        format!(
            "{method} /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n{extra}",
            self.port, self.token
        )
    }
}

/// What a client thread saw.
#[derive(Debug)]
enum Event {
    /// The status line and the headers.
    Head(String),
    /// One JSON-RPC message (an SSE `data:` or a plain JSON body).
    Message(Json),
    /// The server closed the connection.
    Closed,
}

/// Sends `request` and reports, from a thread, the head, each SSE event (or
/// the JSON body) and the close.
fn client(port: u16, request: String) -> (Receiver<Event>, Arc<Mutex<Option<TcpStream>>>) {
    let (rx, keep, _) = client_with_ids(port, request);
    (rx, keep)
}

/// The SSE event ids a client saw, in order (the priming event's first).
type Ids = Arc<Mutex<Vec<String>>>;

/// [`client`], also keeping the SSE `id:` of every event.
fn client_with_ids(
    port: u16,
    request: String,
) -> (Receiver<Event>, Arc<Mutex<Option<TcpStream>>>, Ids) {
    let ids: Ids = Arc::new(Mutex::new(Vec::new()));
    let seen = ids.clone();
    let (tx, rx) = mpsc::channel();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let keep = Arc::new(Mutex::new(Some(stream.try_clone().unwrap())));
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut head = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                let _ = tx.send(Event::Closed);
                return;
            }
            if line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        let sse = head.contains("text/event-stream");
        let _ = tx.send(Event::Head(head));
        if !sse {
            let mut body = String::new();
            let _ = reader.read_to_string(&mut body);
            if let Ok(json) = Json::parse(&body) {
                let _ = tx.send(Event::Message(json));
            }
            let _ = tx.send(Event::Closed);
            return;
        }
        let mut data = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                let _ = tx.send(Event::Closed);
                return;
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(id) = line.strip_prefix("id: ") {
                seen.lock().unwrap().push(id.to_owned());
            } else if let Some(payload) = line.strip_prefix("data: ") {
                data.push_str(payload);
            } else if line.is_empty() && !data.is_empty() {
                let _ = tx.send(Event::Message(Json::parse(&data).unwrap_or(Json::Null)));
                data.clear();
            }
        }
    });
    (rx, keep, ids)
}

fn message(event: Option<Event>) -> Json {
    match event {
        Some(Event::Message(json)) => json,
        other => panic!("expected a message, got {other:?}"),
    }
}

fn method(json: &Json) -> &str {
    json.get("method")
        .and_then(Json::as_str)
        .unwrap_or_default()
}

fn uri(json: &Json) -> &str {
    json.get("params")
        .and_then(|p| p.get("uri"))
        .and_then(Json::as_str)
        .unwrap_or_default()
}

const MODERN_META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"t","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}"#;

fn listen_request(session: &Session, uris: &[&str], token: &str) -> String {
    let list: Vec<String> = uris.iter().map(|u| format!("\"{u}\"")).collect();
    let body = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"subscriptions/listen","params":{{{MODERN_META},"notifications":{{"resourceSubscriptions":[{}]}}}}}}"#,
        list.join(",")
    );
    format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: subscriptions/listen\r\nContent-Length: {}\r\n\r\n{body}",
        session.port,
        body.len()
    )
}

/// The open stream of `subscriptions/listen` (head and acknowledgement read).
fn open_listen(session: &mut Session, uris: &[&str]) -> (Receiver<Event>, Json) {
    let token = session.token.clone();
    let (rx, _keep) = client(session.port, listen_request(session, uris, &token));
    let head = session.until(&rx, 300);
    match head {
        Some(Event::Head(head)) => {
            assert!(head.starts_with("HTTP/1.1 200"), "{head}");
            assert!(head.contains("Content-Type: text/event-stream"), "{head}");
        }
        other => panic!("no stream head: {other:?}"),
    }
    let ack = message(session.until(&rx, 300));
    (rx, ack)
}

/// Failed before it was added: `subscriptions/listen` was an unknown method (404,
/// -32601) and nothing was ever pushed.
#[test]
fn a_listen_stream_gets_updates_and_a_still_app_draws_nothing() {
    let mut session = Session::new(HttpLimits::default());
    let (rx, ack) = open_listen(&mut session, &[THEME, TREE, "iron://ui/nope"]);
    assert_eq!(
        method(&ack),
        "notifications/subscriptions/acknowledged",
        "{}",
        ack.to_text()
    );
    let params = ack.get("params").unwrap();
    let id = params
        .get("_meta")
        .and_then(|m| m.get("io.modelcontextprotocol/subscriptionId"))
        .and_then(Json::as_u64);
    assert_eq!(id, Some(1));
    // The unknown resource is not agreed to.
    let agreed: Vec<&str> = params
        .get("notifications")
        .and_then(|n| n.get("resourceSubscriptions"))
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    assert_eq!(agreed, [THEME, TREE]);
    assert_eq!(session.stats().listeners, 1);
    // The tree switched on: the host publishes it once (no notification:
    // the first value is the baseline).
    session.requested_frames(30);
    // At rest, with the client attached: no frame, nothing sent.
    let drawn = session.requested_frames(200);
    assert_eq!(
        drawn, 0,
        "an idle app with a subscriber drew {drawn} frames"
    );
    assert!(rx.try_recv().is_err(), "a still app sent something");
    // A change: the theme goes dark. One update for the theme.
    session.set_dark(true);
    let update = message(session.until(&rx, 200));
    assert_eq!(method(&update), "notifications/resources/updated");
    assert_eq!(uri(&update), THEME, "{}", update.to_text());
    let sub = update
        .get("params")
        .and_then(|p| p.get("_meta"))
        .and_then(|m| m.get("io.modelcontextprotocol/subscriptionId"))
        .and_then(Json::as_u64);
    assert_eq!(sub, Some(1));
    // Settled again: nothing more is drawn or sent (a tree update may come
    // with the theme's frames; nothing after them).
    session.requested_frames(60);
    while rx.try_recv().is_ok() {}
    let drawn = session.requested_frames(120);
    assert_eq!(drawn, 0);
    assert!(rx.try_recv().is_err());
    // The session ends: the stream gets its result, then closes.
    assert!(iron_mcp::end_session(&session.app.main_handle()));
    let last = message(session.until(&rx, 100));
    assert_eq!(last.get("id").and_then(Json::as_u64), Some(1));
    assert_eq!(
        last.get("result")
            .and_then(|r| r.get("resultType"))
            .and_then(Json::as_str),
        Some("complete"),
        "{}",
        last.to_text()
    );
    assert!(matches!(session.until(&rx, 100), Some(Event::Closed)));
    assert_eq!(session.stats().listeners, 0);
}

/// The 2025 versions: `resources/subscribe` on the server, the updates on
/// the `GET /mcp` SSE stream; `resources/unsubscribe` stops them; the client
/// closing the stream ends it on the server.
#[test]
fn resources_subscribe_pushes_on_the_get_stream() {
    let mut session = Session::new(HttpLimits {
        keep_alive: Duration::from_millis(100),
        ..HttpLimits::default()
    });
    let get = session.head(
        "GET",
        "Accept: text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\n\r\n",
    );
    let (stream, keep) = client(session.port, get);
    match session.until(&stream, 300) {
        Some(Event::Head(head)) => assert!(head.starts_with("HTTP/1.1 200"), "{head}"),
        other => panic!("no stream: {other:?}"),
    }
    let post = |session: &Session, body: &str| {
        session.head(
            "POST",
            &format!(
                "MCP-Protocol-Version: 2025-11-25\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        )
    };
    let subscribe = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"resources/subscribe","params":{{"uri":"{THEME}"}}}}"#
    );
    let (rx, _) = client(session.port, post(&session, &subscribe));
    assert!(matches!(session.until(&rx, 300), Some(Event::Head(_))));
    let answer = message(session.until(&rx, 300));
    assert!(answer.get("result").is_some(), "{}", answer.to_text());
    // An unknown resource is refused with the 2025 code.
    let unknown = r#"{"jsonrpc":"2.0","id":6,"method":"resources/subscribe","params":{"uri":"iron://ui/nope"}}"#;
    let (rx, _) = client(session.port, post(&session, unknown));
    let _ = session.until(&rx, 300);
    let refused = message(session.until(&rx, 300));
    assert_eq!(
        refused
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Json::as_f64),
        Some(-32002.0)
    );
    session.requested_frames(20);
    assert_eq!(session.requested_frames(100), 0, "drew frames at rest");
    session.set_dark(true);
    let update = message(session.until(&stream, 200));
    assert_eq!(method(&update), "notifications/resources/updated");
    assert_eq!(uri(&update), THEME);
    assert!(update.get("params").and_then(|p| p.get("_meta")).is_none());
    // Unsubscribed: a change sends nothing.
    let unsubscribe = format!(
        r#"{{"jsonrpc":"2.0","id":7,"method":"resources/unsubscribe","params":{{"uri":"{THEME}"}}}}"#
    );
    let (rx, _) = client(session.port, post(&session, &unsubscribe));
    let _ = session.until(&rx, 300);
    assert!(message(session.until(&rx, 300)).get("result").is_some());
    session.set_dark(false);
    session.requested_frames(60);
    assert!(stream.try_recv().is_err(), "an update after unsubscribe");
    // The client leaves: the server drops the stream (found by the next
    // keep-alive) and stops looking at frames.
    assert_eq!(session.stats().listeners, 1);
    if let Some(s) = keep.lock().unwrap().take() {
        let _ = s.shutdown(std::net::Shutdown::Both);
    }
    let started = Instant::now();
    while session.stats().listeners != 0 {
        session.requested_frames(5);
        assert!(started.elapsed() < Duration::from_secs(10), "never dropped");
    }
}

/// Token and protocol rules are those of every request: no token, no
/// stream (401 for both forms); a GET without `Accept: text/event-stream`
/// or of 2026-07-28 is 405; `resources/subscribe` belongs to the 2025
/// versions and `subscriptions/listen` to 2026-07-28.
#[test]
fn streams_follow_the_rules_of_every_request() {
    let mut session = Session::new(HttpLimits::default());
    let port = session.port;
    let ask = |session: &mut Session, request: String| -> String {
        let (rx, _) = client(port, request);
        match session.until(&rx, 300) {
            Some(Event::Head(head)) => {
                let body = match session.until(&rx, 300) {
                    Some(Event::Message(json)) => json.to_text(),
                    _ => String::new(),
                };
                format!("{head}\n{body}")
            }
            other => format!("{other:?}"),
        }
    };
    let token = session.token.clone();
    let listen_bad = listen_request(&session, &[THEME], "wrong");
    assert!(ask(&mut session, listen_bad).starts_with("HTTP/1.1 401"));
    let get_bad = format!(
        "GET /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer wrong\r\nAccept: text/event-stream\r\n\r\n"
    );
    assert!(ask(&mut session, get_bad).starts_with("HTTP/1.1 401"));
    let get_plain = session.head("GET", "\r\n");
    assert!(ask(&mut session, get_plain).starts_with("HTTP/1.1 405"));
    let get_modern = session.head(
        "GET",
        "Accept: text/event-stream\r\nMCP-Protocol-Version: 2026-07-28\r\n\r\n",
    );
    assert!(ask(&mut session, get_modern).starts_with("HTTP/1.1 405"));
    let get_unknown = session.head(
        "GET",
        "Accept: text/event-stream\r\nMCP-Protocol-Version: 1900-01-01\r\n\r\n",
    );
    assert!(ask(&mut session, get_unknown).starts_with("HTTP/1.1 400"));
    // `resources/subscribe` is not a 2026-07-28 method.
    let body = format!(
        r#"{{"jsonrpc":"2.0","id":2,"method":"resources/subscribe","params":{{{MODERN_META},"uri":"{THEME}"}}}}"#
    );
    let modern_subscribe = session.head(
        "POST",
        &format!(
            "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: resources/subscribe\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    );
    let reply = ask(&mut session, modern_subscribe);
    assert!(reply.starts_with("HTTP/1.1 404"), "{reply}");
    // A bad filter is an error answer, not a stream.
    let bad = format!(
        r#"{{"jsonrpc":"2.0","id":3,"method":"subscriptions/listen","params":{{{MODERN_META},"notifications":{{"resourceSubscriptions":"{THEME}"}}}}}}"#
    );
    let bad_filter = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: subscriptions/listen\r\nContent-Length: {}\r\n\r\n{bad}",
        bad.len()
    );
    let reply = ask(&mut session, bad_filter);
    assert!(
        reply.contains("application/json") && reply.contains("-32602"),
        "{reply}"
    );
    assert_eq!(session.stats().listeners, 0);
}

/// A client that subscribes and never reads again: however many changes
/// come, the server holds at most one notification per watched resource
/// (the bounded, coalescing queue), and the UI thread never waits for it.
#[test]
fn a_client_that_stops_reading_cannot_grow_the_queue() {
    let mut session = Session::new(HttpLimits::default());
    let request = listen_request(&session, &[THEME, TREE, PAGE], &session.token.clone());
    // Raw socket: the client reads nothing at all, not even the head.
    let mut silent = TcpStream::connect(("127.0.0.1", session.port)).unwrap();
    silent.write_all(request.as_bytes()).unwrap();
    let started = Instant::now();
    while session.stats().listeners == 0 {
        session.requested_frames(1);
        assert!(started.elapsed() < Duration::from_secs(10), "no listener");
    }
    let mut peak = 0;
    for i in 0..300 {
        session.set_dark(i % 2 == 0);
        session.requested_frames(2);
        peak = peak.max(session.stats().queued_notifications);
    }
    assert!(peak <= 3, "queued {peak} notifications for 3 resources");
    drop(silent);
}

/// The web host (and any transport without a push channel) cannot carry a
/// stream: both forms say so instead of accepting a subscription that would
/// never send anything.
#[test]
fn a_transport_that_cannot_push_refuses_subscriptions() {
    let mut session = Session::new(HttpLimits::default());
    let answers = Arc::new(Mutex::new(Vec::new()));
    for text in [
        format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"resources/subscribe","params":{{"uri":"{THEME}"}}}}"#
        ),
        format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"subscriptions/listen","params":{{{MODERN_META},"notifications":{{"resourceSubscriptions":["{THEME}"]}}}}}}"#
        ),
    ] {
        let slot = answers.clone();
        assert!(iron_mcp::submit(
            &session.app.main_handle(),
            text,
            move |reply| slot.lock().unwrap().push(reply)
        ));
    }
    session.requested_frames(5);
    let answers = answers.lock().unwrap();
    assert_eq!(answers.len(), 2);
    for answer in answers.iter() {
        assert!(answer.contains("-32601"), "{answer}");
    }
    assert_eq!(session.stats().listeners, 0);
}

/// What a plain request answered: the head and the JSON body.
fn exchange(session: &mut Session, request: String) -> (String, Json) {
    let (rx, _) = client(session.port, request);
    let head = match session.until(&rx, 300) {
        Some(Event::Head(head)) => head,
        other => panic!("no answer: {other:?}"),
    };
    let body = match session.until(&rx, 300) {
        Some(Event::Message(json)) => json,
        _ => Json::Null,
    };
    (head, body)
}

fn post_2025(session: &Session, extra: &str, body: &str) -> String {
    session.head(
        "POST",
        &format!(
            "MCP-Protocol-Version: 2025-11-25\r\n{extra}Content-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// Failed before (no `Mcp-Session-Id`, `DELETE` was 405). A 2025
/// `initialize` opens a session; requests naming it are served; `DELETE`
/// ends it, and then it is 404, so the client initializes again. A request
/// without the header is still served, and 2026-07-28 ignores the header.
#[test]
fn a_2025_session_opens_with_initialize_and_ends_with_delete() {
    let mut session = Session::new(HttpLimits::default());
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
    let (head, body) = {
        let request = post_2025(&session, "", init);
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.get("result").is_some(), "{}", body.to_text());
    let id = header_value(&head, "mcp-session-id")
        .unwrap_or_else(|| panic!("no session id: {head}"))
        .to_owned();
    assert!(id.len() >= 32 && id.bytes().all(|b| (0x21..=0x7e).contains(&b)));
    let ping = r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#;
    let with_id = format!("Mcp-Session-Id: {id}\r\n");
    let (head, body) = {
        let request = post_2025(&session, &with_id, ping);
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.get("result").is_some(), "{}", body.to_text());
    // Without the header: still served (the token authorizes).
    let (head, _) = {
        let request = post_2025(&session, "", ping);
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    // An id the server never issued.
    let (head, _) = {
        let request = post_2025(&session, "Mcp-Session-Id: not-ours\r\n", ping);
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    // DELETE ends it; after that it is 404, the DELETE included.
    let delete = session.head(
        "DELETE",
        &format!("MCP-Protocol-Version: 2025-11-25\r\n{with_id}\r\n"),
    );
    let (head, _) = {
        let request = delete.clone();
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 204"), "{head}");
    let (head, _) = {
        let request = post_2025(&session, &with_id, ping);
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    let (head, _) = {
        let request = delete;
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    // A DELETE without a session id, and a DELETE of 2026-07-28 (no sessions).
    let (head, _) = {
        let request = session.head("DELETE", "MCP-Protocol-Version: 2025-11-25\r\n\r\n");
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 400"), "{head}");
    let (head, _) = {
        let request = session.head("DELETE", "MCP-Protocol-Version: 2026-07-28\r\n\r\n");
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 405"), "{head}");
    // 2026-07-28 never gets a session id and ignores one sent.
    let modern =
        format!(r#"{{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{{{MODERN_META}}}}}"#);
    let request = session.head(
        "POST",
        &format!(
            "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/list\r\n{with_id}Content-Length: {}\r\n\r\n{modern}",
            modern.len()
        ),
    );
    let (head, body) = exchange(&mut session, request);
    assert!(
        head.starts_with("HTTP/1.1 200"),
        "{head} {}",
        body.to_text()
    );
    assert!(header_value(&head, "mcp-session-id").is_none(), "{head}");
}

/// Failed before (events had no id; a reconnect lost what was
/// sent meanwhile). The `GET` stream opens with a priming event; each
/// update has an id; a `GET` with `Last-Event-ID` gets the updates after
/// it again, then new ones, numbered on.
#[test]
fn a_get_stream_resumes_from_the_last_event_id() {
    let mut session = Session::new(HttpLimits {
        keep_alive: Duration::from_millis(100),
        ..HttpLimits::default()
    });
    let get = |session: &Session, last: Option<&str>| {
        let resume = last
            .map(|id| format!("Last-Event-ID: {id}\r\n"))
            .unwrap_or_default();
        session.head(
            "GET",
            &format!(
                "Accept: text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\n{resume}\r\n"
            ),
        )
    };
    let (stream, keep, ids) = client_with_ids(session.port, get(&session, None));
    assert!(matches!(session.until(&stream, 300), Some(Event::Head(_))));
    let subscribe = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"resources/subscribe","params":{{"uri":"{THEME}"}}}}"#
    );
    let (_, answer) = {
        let request = post_2025(&session, "", &subscribe);
        exchange(&mut session, request)
    };
    assert!(answer.get("result").is_some(), "{}", answer.to_text());
    session.requested_frames(20);
    session.set_dark(true);
    assert_eq!(uri(&message(session.until(&stream, 200))), THEME);
    session.requested_frames(20);
    session.set_dark(false);
    assert_eq!(uri(&message(session.until(&stream, 200))), THEME);
    let seen = ids.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "priming + two updates: {seen:?}");
    let (stream_id, _) = seen[0].split_once('-').unwrap();
    assert!(
        seen.iter()
            .all(|id| id.starts_with(&format!("{stream_id}-"))),
        "{seen:?}"
    );
    // The client drops the connection having read only the first update.
    if let Some(s) = keep.lock().unwrap().take() {
        let _ = s.shutdown(std::net::Shutdown::Both);
    }
    let started = Instant::now();
    while session.stats().listeners != 0 {
        session.requested_frames(5);
        assert!(started.elapsed() < Duration::from_secs(10), "never dropped");
    }
    let (again, _keep, again_ids) = client_with_ids(session.port, get(&session, Some(&seen[1])));
    assert!(matches!(session.until(&again, 300), Some(Event::Head(_))));
    let replayed = message(session.until(&again, 200));
    assert_eq!(uri(&replayed), THEME, "the update after the last id, again");
    session.requested_frames(20);
    session.set_dark(true);
    assert_eq!(
        uri(&message(session.until(&again, 200))),
        THEME,
        "the first change after the reconnect is announced"
    );
    let resumed = again_ids.lock().unwrap().clone();
    assert_eq!(
        resumed,
        [seen[2].clone(), seen[2].clone(), format!("{stream_id}-3")],
        "priming at the stream's last id, the replay, then numbered on"
    );
}

/// A 2025 `initialize`; the session id the answer carries.
fn open_2025_session(session: &mut Session) -> String {
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#;
    let request = post_2025(session, "", init);
    let (head, _) = exchange(session, request);
    header_value(&head, "mcp-session-id")
        .unwrap_or_else(|| panic!("no session id: {head}"))
        .to_owned()
}

/// The text of a tool call's answer.
fn tool_text(answer: &Json) -> String {
    answer
        .get("result")
        .and_then(|r| r.get("content"))
        .and_then(Json::as_array)
        .and_then(|c| c.first().cloned())
        .and_then(|c| c.get("text").and_then(Json::as_str).map(str::to_owned))
        .unwrap_or_default()
}

/// Failed before (ending one session ended every stream, forgot
/// every subscription and stopped every recording: what the other clients
/// had on). Two sessions each open a stream, subscribe to the theme and
/// one records; `DELETE` of the first ends only its stream: the second
/// still gets the theme update and is still recording.
#[test]
fn ending_one_session_leaves_the_other_sessions_on() {
    let mut session = Session::new(HttpLimits::default());
    let first = open_2025_session(&mut session);
    let second = open_2025_session(&mut session);
    assert_ne!(first, second);
    let get = |session: &Session, id: &str| {
        session.head(
            "GET",
            &format!(
                "Accept: text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\nMcp-Session-Id: {id}\r\n\r\n"
            ),
        )
    };
    let (first_stream, _keep_first) = client(session.port, get(&session, &first));
    assert!(matches!(
        session.until(&first_stream, 300),
        Some(Event::Head(_))
    ));
    let (second_stream, _keep_second) = client(session.port, get(&session, &second));
    assert!(matches!(
        session.until(&second_stream, 300),
        Some(Event::Head(_))
    ));
    let subscribe = format!(
        r#"{{"jsonrpc":"2.0","id":5,"method":"resources/subscribe","params":{{"uri":"{THEME}"}}}}"#
    );
    for id in [&first, &second] {
        let request = post_2025(&session, &format!("Mcp-Session-Id: {id}\r\n"), &subscribe);
        let (_, answer) = exchange(&mut session, request);
        assert!(answer.get("result").is_some(), "{}", answer.to_text());
    }
    let record = |action: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{{"name":"record","arguments":{{"action":"{action}"}}}}}}"#
        )
    };
    let with_second = format!("Mcp-Session-Id: {second}\r\n");
    let request = post_2025(&session, &with_second, &record("start"));
    let (_, started) = exchange(&mut session, request);
    assert!(
        tool_text(&started).contains("recording"),
        "{}",
        started.to_text()
    );
    // The first session ends.
    let delete = session.head(
        "DELETE",
        &format!("MCP-Protocol-Version: 2025-11-25\r\nMcp-Session-Id: {first}\r\n\r\n"),
    );
    let (head, _) = exchange(&mut session, delete);
    assert!(head.starts_with("HTTP/1.1 204"), "{head}");
    session.requested_frames(10);
    assert_eq!(session.stats().listeners, 1, "the second stream stays open");
    session.requested_frames(20);
    session.set_dark(true);
    assert_eq!(uri(&message(session.until(&second_stream, 200))), THEME);
    let leftover = std::iter::from_fn(|| first_stream.try_recv().ok())
        .filter(|e| matches!(e, Event::Message(_)))
        .count();
    assert_eq!(leftover, 0, "the ended session's stream got nothing");
    let request = post_2025(&session, &with_second, &record("status"));
    let (_, status) = exchange(&mut session, request);
    assert!(
        tool_text(&status).starts_with("recording"),
        "the second session still records: {}",
        status.to_text()
    );
}

/// Failed before (a change made while no stream was open was lost:
/// the new `subscriptions/listen` took the current content as its start).
/// 2026-07-28 has no resume; a client whose stream dropped listens again,
/// and the resource that changed meanwhile is announced right after the
/// acknowledgement. A resource that did not change is not.
#[test]
fn listening_again_announces_what_changed_while_no_stream_was_open() {
    // A short keep-alive: the server finds the dropped stream soon.
    let mut session = Session::new(HttpLimits {
        keep_alive: Duration::from_millis(100),
        ..HttpLimits::default()
    });
    let token = session.token.clone();
    let (rx, keep) = client(
        session.port,
        listen_request(&session, &[THEME, PAGE], &token),
    );
    assert!(matches!(session.until(&rx, 300), Some(Event::Head(_))));
    assert_eq!(
        method(&message(session.until(&rx, 300))),
        "notifications/subscriptions/acknowledged"
    );
    // The stream drops.
    if let Some(s) = keep.lock().unwrap().take() {
        let _ = s.shutdown(std::net::Shutdown::Both);
    }
    let started = Instant::now();
    while session.stats().listeners != 0 {
        session.requested_frames(5);
        assert!(started.elapsed() < Duration::from_secs(10), "never dropped");
    }
    // The theme changes with nobody listening.
    session.set_dark(true);
    session.requested_frames(30);
    let (again, ack) = open_listen(&mut session, &[THEME, PAGE]);
    assert_eq!(method(&ack), "notifications/subscriptions/acknowledged");
    let update = message(session.until(&again, 100));
    assert_eq!(method(&update), "notifications/resources/updated");
    assert_eq!(uri(&update), THEME);
    session.requested_frames(30);
    let more: Vec<Event> = std::iter::from_fn(|| again.try_recv().ok()).collect();
    assert!(
        more.iter().all(|e| !matches!(e, Event::Message(_))),
        "the page did not change, and the theme is announced once: {more:?}"
    );
}

/// Failed before (what a client without a session turned on stayed
/// on until an `end_session`, which ends every client's). A client without
/// a session is there while a request or stream of it is open; once the
/// last one closes and it stays silent for `idle_release`, its work ends.
#[test]
fn a_client_without_a_session_ends_after_it_goes_silent() {
    let idle = Duration::from_millis(300);
    let mut session = Session::new(HttpLimits {
        keep_alive: Duration::from_millis(100),
        idle_release: idle,
        ..HttpLimits::default()
    });
    let record = |action: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{{"name":"record","arguments":{{"action":"{action}"}}}}}}"#
        )
    };
    let status = |session: &mut Session| {
        let request = post_2025(session, "", &record("status"));
        let (_, answer) = exchange(session, request);
        tool_text(&answer)
    };
    let token = session.token.clone();
    let (rx, keep) = client(session.port, listen_request(&session, &[THEME], &token));
    assert!(matches!(session.until(&rx, 300), Some(Event::Head(_))));
    let request = post_2025(&session, "", &record("start"));
    let (_, started) = exchange(&mut session, request);
    assert!(
        tool_text(&started).contains("recording"),
        "{}",
        started.to_text()
    );
    // Silent, but its stream is open: it is still there.
    let quiet = Instant::now();
    while quiet.elapsed() < idle * 2 {
        session.requested_frames(5);
    }
    assert!(
        status(&mut session).starts_with("recording"),
        "an open stream keeps the client"
    );
    // The stream closes, and the client stays silent.
    if let Some(s) = keep.lock().unwrap().take() {
        let _ = s.shutdown(std::net::Shutdown::Both);
    }
    let started = Instant::now();
    while session.stats().listeners != 0 {
        session.requested_frames(5);
        assert!(started.elapsed() < Duration::from_secs(10), "never dropped");
    }
    let quiet = Instant::now();
    while quiet.elapsed() < idle * 3 {
        session.requested_frames(5);
    }
    let after = status(&mut session);
    assert!(
        !after.starts_with("recording"),
        "the silent client's recording ended: {after}"
    );
}

/// Failed before (the `Iron-Client` header was ignored: both
/// clients shared the server's channel, and the busy one kept the silent
/// one's recording on). A client that names itself has a channel and an
/// idle deadline of its own: it goes silent and what it turned on ends,
/// while another client keeps talking.
#[test]
fn a_named_client_ends_on_its_own_while_another_talks() {
    let idle = Duration::from_millis(300);
    let mut session = Session::new(HttpLimits {
        keep_alive: Duration::from_millis(100),
        idle_release: idle,
        ..HttpLimits::default()
    });
    let record = |action: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{{"name":"record","arguments":{{"action":"{action}"}}}}}}"#
        )
    };
    let call = |session: &mut Session, name: &str, body: &str| {
        let request = post_2025(session, &format!("Iron-Client: {name}\r\n"), body);
        exchange(session, request)
    };
    let (head, started) = call(&mut session, "agent-a", &record("start"));
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        tool_text(&started).contains("recording"),
        "{}",
        started.to_text()
    );
    // Agent B keeps talking for three times the deadline; agent A is
    // silent.
    let quiet = Instant::now();
    let mut status = String::new();
    while quiet.elapsed() < idle * 3 {
        let (_, answer) = call(&mut session, "agent-b", &record("status"));
        status = tool_text(&answer);
        session.requested_frames(2);
    }
    assert!(
        !status.starts_with("recording"),
        "the silent client's recording ended while the other talked: {status}"
    );
    // A name the server does not take.
    let (head, _) = {
        let request = post_2025(&session, "Iron-Client: a b\r\n", &record("status"));
        exchange(&mut session, request)
    };
    assert!(head.starts_with("HTTP/1.1 400"), "{head}");
}
