//! The stdio transport survives a line that is not UTF-8, a
//! line that is not JSON and a line far over the size limit: each gets an
//! error and the next line is read. It used to stop for good at the first
//! line that was not UTF-8, without a word.

// The stdio transport is a process on a pipe: not on wasm32.
#![cfg(not(target_arch = "wasm32"))]

use iron_mcp::json::Json;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// The example `name`, built with the tests in `target/<profile>/examples`.
/// Only that folder is Cargo's contract; how deep below `<profile>` the test
/// binary sits is not, and changed in 1.100.
fn probe_path(name: &str) -> std::path::PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .skip(1)
        .map(|folder| folder.join("examples").join(&file))
        .find(|probe| probe.is_file())
        .unwrap_or_else(|| file.into())
}

fn code(reply: &str) -> Option<i64> {
    Json::parse(reply)
        .ok()?
        .get("error")?
        .get("code")?
        .as_f64()
        .map(|c| c as i64)
}

#[test]
fn a_bad_line_gets_an_error_and_the_loop_goes_on() -> std::io::Result<()> {
    let probe = probe_path("mcp_stdio_probe");
    assert!(
        probe.exists(),
        "the example is built with the tests: {probe:?}"
    );
    let mut child = Command::new(probe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let stdout = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let next = |why: &str| -> String {
        rx.recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| format!("(no answer: {why})"))
    };
    // Not UTF-8.
    stdin.write_all(b"{\"a\":\"\xff\"}\n")?;
    let reply = next("invalid UTF-8");
    assert_eq!(code(&reply), Some(-32700), "{reply}");
    // Not JSON.
    stdin.write_all(b"this is not json\n")?;
    let reply = next("not JSON");
    assert_eq!(code(&reply), Some(-32700), "{reply}");
    // Two MiB on one line: skipped as it arrives.
    let mut long = vec![b'x'; 2 << 20];
    long.push(b'\n');
    stdin.write_all(&long)?;
    let reply = next("too long");
    assert_eq!(code(&reply), Some(-32600), "{reply}");
    // And the loop still takes a request: the headless host takes nothing,
    // so the transport answers that the app is not processing.
    stdin.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"ping\"}\n")?;
    let reply = next("a request after the bad lines");
    assert_eq!(code(&reply), Some(-32003), "{reply}");
    assert_eq!(
        Json::parse(&reply)
            .ok()
            .and_then(|r| r.get("id").and_then(Json::as_u64)),
        Some(4)
    );
    drop(stdin);
    let _ = child.wait();
    Ok(())
}

/// Notifications over stdio, end to end. A child process runs the
/// real window host behind the stdio transport; the client initializes
/// (2025-11-25), subscribes to the theme, changes it with a tool and reads
/// the `notifications/resources/updated` line, then a second change gives a
/// second line, and closing stdin ends the process. Before, nothing tested
/// that a stdio client ever saw an update.
#[test]
fn a_stdio_client_gets_resource_updates_from_the_real_host() -> std::io::Result<()> {
    let probe = probe_path("mcp_stdio_app_probe");
    assert!(
        probe.exists(),
        "the example is built with the tests: {probe:?}"
    );
    let mut child = Command::new(probe)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let stdout = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let mut send = |line: &str| -> std::io::Result<()> {
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()
    };
    // The answer with `id`, or the update for `uri`. Answers and updates are
    // written by different threads, so an update may come before the answer
    // of the request that caused it: what nobody asked for yet is kept.
    let early = std::cell::RefCell::new(Vec::<Json>::new());
    let wait_for = |want: &dyn Fn(&Json) -> bool, why: &str| -> Json {
        let kept = early.borrow().iter().position(want);
        if let Some(at) = kept {
            return early.borrow_mut().remove(at);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(line) => {
                    let json = Json::parse(&line).unwrap_or(Json::Null);
                    if want(&json) {
                        return json;
                    }
                    early.borrow_mut().push(json);
                }
                Err(_) => break,
            }
        }
        Json::str(format!("(no line for: {why})"))
    };
    let answer = |id: f64| move |j: &Json| j.get("id").and_then(Json::as_f64) == Some(id);
    let theme_update = |j: &Json| {
        j.get("method").and_then(Json::as_str) == Some("notifications/resources/updated")
            && j.get("params")
                .and_then(|p| p.get("uri"))
                .and_then(Json::as_str)
                == Some("iron://ui/theme")
    };
    send(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
    )?;
    let init = wait_for(&answer(1.0), "initialize");
    assert!(init.get("result").is_some(), "{}", init.to_text());
    send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)?;
    send(
        r#"{"jsonrpc":"2.0","id":2,"method":"resources/subscribe","params":{"uri":"iron://ui/theme"}}"#,
    )?;
    let subscribed = wait_for(&answer(2.0), "subscribe");
    assert!(
        subscribed.get("result").is_some(),
        "{}",
        subscribed.to_text()
    );
    for (id, dark) in [(3.0, true), (4.0, false)] {
        send(&format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"set_environment","arguments":{{"dark":{dark}}}}}}}"#
        ))?;
        let done = wait_for(&answer(id), "set_environment");
        assert!(done.get("result").is_some(), "{}", done.to_text());
        let update = wait_for(&theme_update, "the theme update");
        assert!(theme_update(&update), "{}", update.to_text());
        assert!(
            update.get("id").is_none(),
            "a notification: {}",
            update.to_text()
        );
    }
    drop(send);
    drop(stdin);
    // stdin closed: the session ends and the process exits.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait()? {
            assert!(status.success(), "{status:?}");
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the probe did not exit"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
