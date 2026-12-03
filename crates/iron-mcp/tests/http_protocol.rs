//! The HTTP transport: a slow connection does
//! not make another wait, the body length and the protocol headers are
//! checked before the UI thread is involved, with the status codes the
//! specifications ask for.

// The HTTP transport listens on a socket: it does not exist on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use iron_components::security::AuditLog;
use iron_engine_core::core::conductor::HeadlessHost;
use iron_mcp::json::Json;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

struct Server {
    // Keeps the headless host (and the transport's handle) alive.
    _host: HeadlessHost,
    port: u16,
    token: String,
}

fn serve() -> std::io::Result<Server> {
    let host = HeadlessHost::new();
    let token = iron_mcp::server::new_token();
    let (addr, _thread) = iron_mcp::start_http(host.handle(), 0, token.clone(), AuditLog::new(32))?;
    Ok(Server {
        _host: host,
        port: addr.port(),
        token,
    })
}

fn ask(port: u16, request: &str) -> String {
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return String::new();
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.write_all(request.as_bytes());
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out
}

impl Server {
    /// A POST with the token and the given extra headers and body.
    fn post(&self, extra: &str, body: &str) -> String {
        ask(
            self.port,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n{extra}Content-Length: {}\r\n\r\n{body}",
                self.port,
                self.token,
                body.len()
            ),
        )
    }
    /// A POST with the token and raw framing headers (no Content-Length added).
    fn post_framed(&self, framing: &str, body: &str) -> String {
        ask(
            self.port,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n{framing}\r\n{body}",
                self.port, self.token
            ),
        )
    }
}

fn status(response: &str) -> &str {
    response.lines().next().unwrap_or_default()
}

fn error_code(response: &str) -> Option<i64> {
    let body = response.split("\r\n\r\n").nth(1)?;
    Json::parse(body)
        .ok()?
        .get("error")?
        .get("code")?
        .as_f64()
        .map(|c| c as i64)
}

const PING: &str = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;

/// One connection sent a byte every few seconds and the HTTP transport,
/// which served one connection at a time, made every other client wait.
#[test]
fn a_slow_connection_does_not_make_another_wait() -> std::io::Result<()> {
    let server = serve()?;
    let port = server.port;
    let slow = std::thread::spawn(move || {
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
            return;
        };
        // 14 bytes of a request line, one every 350 ms: five seconds.
        for byte in b"POST /mcp HTTP" {
            if stream.write_all(&[*byte]).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(350));
        }
    });
    std::thread::sleep(Duration::from_millis(500));
    let started = Instant::now();
    // Needs no UI: a version the server does not speak is refused by the
    // transport.
    let response = server.post("MCP-Protocol-Version: 1900-01-01\r\n", PING);
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(2),
        "the second connection waited {took:?} for the slow one"
    );
    assert!(status(&response).starts_with("HTTP/1.1 400"), "{response}");
    let _ = slow.join();
    Ok(())
}

/// `MCP-Protocol-Version: 1900-01-01` used to be ignored.
#[test]
fn an_unsupported_protocol_version_header_is_a_400_with_the_supported_list() -> std::io::Result<()>
{
    let server = serve()?;
    let response = server.post("MCP-Protocol-Version: 1900-01-01\r\n", PING);
    assert!(status(&response).starts_with("HTTP/1.1 400"), "{response}");
    assert_eq!(error_code(&response), Some(-32022), "{response}");
    assert!(response.contains("\"supported\""), "{response}");
    assert!(response.contains("2026-07-28"), "{response}");
    // The versions dropped from the list are refused as well.
    for old in ["2024-11-05", "2025-03-26"] {
        let response = server.post(&format!("MCP-Protocol-Version: {old}\r\n"), PING);
        assert!(
            status(&response).starts_with("HTTP/1.1 400"),
            "{old}: {response}"
        );
    }
    Ok(())
}

const MODERN_META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}"#;

#[test]
fn the_modern_era_needs_its_headers_and_answers_404_to_an_unknown_method() -> std::io::Result<()> {
    let server = serve()?;
    let list =
        format!(r#"{{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{{{MODERN_META}}}}}"#);
    // No MCP-Protocol-Version header: -32020, 400.
    let response = server.post("Mcp-Method: tools/list\r\n", &list);
    assert!(status(&response).starts_with("HTTP/1.1 400"), "{response}");
    assert_eq!(error_code(&response), Some(-32020), "{response}");
    // No Mcp-Method header.
    let response = server.post("MCP-Protocol-Version: 2026-07-28\r\n", &list);
    assert_eq!(error_code(&response), Some(-32020), "{response}");
    // A header that disagrees with the body.
    let response = server.post(
        "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/call\r\n",
        &list,
    );
    assert_eq!(error_code(&response), Some(-32020), "{response}");
    // A header version that is not the one in `_meta`.
    let list_old_header = list.replace("\"2026-07-28\"", "\"2025-11-25\"");
    let response = server.post(
        "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/list\r\n",
        &list_old_header,
    );
    assert_eq!(error_code(&response), Some(-32020), "{response}");
    // A method this era does not have: 404 with -32601.
    let initialize =
        format!(r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{{MODERN_META}}}}}"#);
    let response = server.post(
        "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: initialize\r\n",
        &initialize,
    );
    assert!(status(&response).starts_with("HTTP/1.1 404"), "{response}");
    assert_eq!(error_code(&response), Some(-32601), "{response}");
    // tools/call also needs Mcp-Name, equal to params.name.
    let call = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"click",{MODERN_META}}}}}"#
    );
    let response = server.post(
        "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/call\r\nMcp-Name: focus\r\n",
        &call,
    );
    assert_eq!(error_code(&response), Some(-32020), "{response}");
    Ok(())
}

/// A chunked body gave 413, and a signed length was accepted.
#[test]
fn the_body_framing_gets_the_right_status() -> std::io::Result<()> {
    let server = serve()?;
    let chunked = server.post_framed("Transfer-Encoding: chunked\r\n", "5\r\nhello\r\n0\r\n\r\n");
    assert!(status(&chunked).starts_with("HTTP/1.1 411"), "{chunked}");
    let both = server.post_framed(
        "Transfer-Encoding: chunked\r\nContent-Length: 5\r\n",
        "hello",
    );
    assert!(status(&both).starts_with("HTTP/1.1 411"), "{both}");
    for bad in ["+5", "-5", "5 5", "abc", "", "0x5"] {
        let response = server.post_framed(&format!("Content-Length: {bad}\r\n"), "hello");
        assert!(
            status(&response).starts_with("HTTP/1.1 400"),
            "Content-Length {bad:?}: {response}"
        );
    }
    let missing = server.post_framed("", "hello");
    assert!(status(&missing).starts_with("HTTP/1.1 411"), "{missing}");
    let empty = server.post_framed("Content-Length: 0\r\n", "");
    assert!(status(&empty).starts_with("HTTP/1.1 400"), "{empty}");
    Ok(())
}

#[test]
fn a_body_that_is_not_json_is_a_400_with_a_parse_error() -> std::io::Result<()> {
    let server = serve()?;
    let response = server.post("", "{not json");
    assert!(status(&response).starts_with("HTTP/1.1 400"), "{response}");
    assert_eq!(error_code(&response), Some(-32700), "{response}");
    Ok(())
}
