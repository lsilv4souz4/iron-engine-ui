//! The HTTP transport refuses everything that is not a loopback,
//! authenticated `POST /mcp`, before the UI thread is involved.

// The HTTP transport listens on a socket: it does not exist on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use iron_components::security::{AuditKind, AuditLog};
use iron_engine_core::core::conductor::HeadlessHost;
use std::io::{Read, Write};
use std::net::TcpStream;

fn ask(port: u16, request: &str) -> String {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return String::new();
    };
    let _ = stream.write_all(request.as_bytes());
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out
}

#[test]
fn rejects_bad_requests() -> std::io::Result<()> {
    let host = HeadlessHost::new();
    let audit = AuditLog::new(32);
    let token = iron_mcp::server::new_token();
    let (addr, _thread) = iron_mcp::start_http(host.handle(), 0, token.clone(), audit.clone())?;
    assert!(addr.ip().is_loopback());
    let port = addr.port();
    let body = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}";
    let post = |host_header: &str, auth: &str, path: &str| {
        format!(
            "POST {path} HTTP/1.1\r\nHost: {host_header}\r\nAuthorization: Bearer {auth}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
    };
    let local = format!("127.0.0.1:{port}");
    assert!(ask(port, &post(&local, "wrong", "/mcp")).starts_with("HTTP/1.1 401"));
    assert!(audit
        .entries()
        .iter()
        .any(|e| e.kind == AuditKind::McpAuthFailed));
    assert!(ask(port, &post("evil.example:80", &token, "/mcp")).starts_with("HTTP/1.1 403"));
    assert!(ask(port, &post(&local, &token, "/other")).starts_with("HTTP/1.1 404"));
    let get = format!("GET /mcp HTTP/1.1\r\nHost: {local}\r\n\r\n");
    assert!(ask(port, &get).starts_with("HTTP/1.1 405"));
    let origin = format!(
        "POST /mcp HTTP/1.1\r\nHost: {local}\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {token}\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    assert!(ask(port, &origin).starts_with("HTTP/1.1 403"));
    let huge = format!(
        "POST /mcp HTTP/1.1\r\nHost: {local}\r\nAuthorization: Bearer {token}\r\nContent-Length: 99999999\r\n\r\n"
    );
    assert!(ask(port, &huge).starts_with("HTTP/1.1 413"));
    Ok(())
}

#[test]
fn tokens_are_random_and_compared_in_full() {
    let a = iron_mcp::server::new_token();
    let b = iron_mcp::server::new_token();
    assert_ne!(a, b);
    assert!(iron_mcp::server::token_matches(&a, &a));
    assert!(!iron_mcp::server::token_matches(&a, &a[..31]));
    assert!(!iron_mcp::server::token_matches("", ""));
}
