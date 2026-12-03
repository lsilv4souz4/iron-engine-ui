//! The HTTP transport's time and connection limits (short times, so
//! the tests are quick).

// The HTTP transport listens on a socket: it does not exist on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use iron_components::security::AuditLog;
use iron_engine_core::core::conductor::HeadlessHost;
use iron_mcp::HttpLimits;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

fn serve(limits: HttpLimits) -> std::io::Result<(HeadlessHost, u16, String)> {
    let host = HeadlessHost::new();
    let token = iron_mcp::server::new_token();
    let (addr, _thread) =
        iron_mcp::start_http_with(host.handle(), 0, token.clone(), AuditLog::new(32), limits)?;
    Ok((host, addr.port(), token))
}

fn short() -> HttpLimits {
    HttpLimits {
        read_deadline: Duration::from_millis(700),
        write_timeout: Duration::from_millis(700),
        ..HttpLimits::default()
    }
}

/// Sends `bytes` one at a time, `gap` apart, until the server answers or
/// closes; returns what it said and how long it took.
fn trickle(port: u16, bytes: &[u8], gap: Duration) -> std::io::Result<(String, Duration)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_millis(1)))?;
    let started = Instant::now();
    let mut said = Vec::new();
    for byte in bytes.iter().cycle().take(60) {
        if stream.write_all(&[*byte]).is_err() {
            break;
        }
        std::thread::sleep(gap);
        let mut chunk = [0u8; 512];
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                said.extend_from_slice(chunk.get(..n).unwrap_or_default());
                break;
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    Ok((
        String::from_utf8_lossy(&said).into_owned(),
        started.elapsed(),
    ))
}

/// The timeout of each read restarted with every byte, so a connection
/// sending one now and then was never cut.
#[test]
fn a_request_that_trickles_in_is_cut_at_the_total_deadline() -> std::io::Result<()> {
    let (_host, port, _token) = serve(short())?;
    let (said, took) = trickle(port, b"POST /mcp HTTP/1.1\r\n", Duration::from_millis(150))?;
    assert!(
        took < Duration::from_millis(2500),
        "still open after {took:?}"
    );
    assert!(said.starts_with("HTTP/1.1 408"), "{said:?}");
    Ok(())
}

#[test]
fn a_body_that_stops_coming_is_cut_too() -> std::io::Result<()> {
    let (_host, port, token) = serve(short())?;
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let started = Instant::now();
    stream.write_all(
        format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Length: 100\r\n\r\n0123456789"
        )
        .as_bytes(),
    )?;
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert!(out.starts_with("HTTP/1.1 408"), "{out:?}");
    Ok(())
}

#[test]
fn connections_over_the_limit_get_503_and_the_slot_comes_back() -> std::io::Result<()> {
    let limits = HttpLimits {
        max_connections: 2,
        ..short()
    };
    let (_host, port, _token) = serve(limits)?;
    // Two silent connections take both slots.
    let first = TcpStream::connect(("127.0.0.1", port))?;
    let second = TcpStream::connect(("127.0.0.1", port))?;
    std::thread::sleep(Duration::from_millis(150));
    let mut third = TcpStream::connect(("127.0.0.1", port))?;
    third.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut out = String::new();
    let _ = third.read_to_string(&mut out);
    assert!(out.starts_with("HTTP/1.1 503"), "{out:?}");
    // The silent ones are cut at the deadline; the slots are free again.
    std::thread::sleep(Duration::from_millis(1200));
    drop((first, second));
    let mut fourth = TcpStream::connect(("127.0.0.1", port))?;
    fourth.set_read_timeout(Some(Duration::from_secs(3)))?;
    fourth.write_all(b"GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")?;
    let mut out = String::new();
    let _ = fourth.read_to_string(&mut out);
    assert!(!out.starts_with("HTTP/1.1 503"), "{out:?}");
    Ok(())
}
