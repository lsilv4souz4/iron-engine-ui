//! `iron test`, the runner of test scripts. Each script is
//! a JSON file with the steps an MCP client sends to a running app:
//!
//! ```json
//! { "name": "text field", "page": "inputs", "platforms": ["desktop", "web"],
//!   "steps": [ { "tool": "click", "arguments": { "tag": "save" } } ] }
//! ```
//!
//! The runner reaches the app on the desktop (it launches the executable
//! with `--mcp-http=0`, or connects to `--url`), on Android (`adb forward`)
//! or in the browser (headless Chrome through its DevTools protocol), runs
//! every step in order, saves a capture of the screen when a step fails and
//! writes a JUnit report (`junit.xml`, read by CI systems) and `summary.md`.

use crate::ws::WebSocket;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const USAGE: &str = "usage: iron test <scripts (.json files or folders)> [options]
  desktop:  --launch <exe> [--arg <arg>]... [--user-data]   or   --url http://127.0.0.1:PORT/mcp --token T
            (a launched app keeps its data in a folder of the run, removed at the end;
             --user-data leaves it the user's own)
  android:  --android [--package com.x.y] [--port 7777] [--token-file files/Logs/mcp.txt] [--adb <adb>]
  web:      --web http://localhost:8080/?mcp=1 [--module /pkg/iron_gallery.js] [--browser <chrome>] [--headed]
  always:   [--platform desktop|android|web] [--report target/iron-test]";

/// One test script.
struct Script {
    name: String,
    file: PathBuf,
    page: Option<String>,
    /// `state` of the opening `navigate` ("fresh" or "session").
    page_state: Option<String>,
    platforms: Vec<String>,
    steps: Vec<Value>,
}

/// Result of one script.
struct Outcome {
    name: String,
    seconds: f64,
    failure: Option<String>,
    steps_run: usize,
    capture: Option<PathBuf>,
    /// Faults (panics, page errors, rebuilt targets...) that each step raised.
    notices: Vec<String>,
}

/// How the runner talks to the app.
enum Link {
    Http {
        url: String,
        token: String,
    },
    Cdp {
        socket: WebSocket,
        token: String,
        module: String,
        next: u64,
    },
}

impl Link {
    fn request(&mut self, body: &Value) -> Result<Value, String> {
        let text = match self {
            Link::Http { url, token } => http_post(url, token, &body.to_string())?,
            Link::Cdp {
                socket,
                token,
                module,
                next,
            } => {
                let expression = format!(
                    "import({module:?}).then(m => m.iron_mcp_request({body:?}, {token:?}))",
                    body = body.to_string()
                );
                let result = cdp_call(
                    socket,
                    next,
                    "Runtime.evaluate",
                    json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }),
                )?;
                if let Some(error) = result.get("exceptionDetails") {
                    return Err(format!("page: {error}"));
                }
                result
                    .pointer("/result/value")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            }
        };
        serde_json::from_str(&text).map_err(|e| format!("answer is not JSON ({e}): {text}"))
    }

    /// One tool call: `Ok(text)` or `Err(text)` from `isError`.
    fn tool(
        &mut self,
        name: &str,
        arguments: &Value,
    ) -> Result<(Result<String, String>, Value), String> {
        let answer = self.request(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }))?;
        if let Some(error) = answer.get("error") {
            return Ok((Err(format!("{error}")), answer));
        }
        let text = answer
            .pointer("/result/content")
            .and_then(Value::as_array)
            .map(|c| {
                c.iter()
                    .filter_map(|x| x.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let failed = answer.pointer("/result/isError").and_then(Value::as_bool) != Some(false);
        Ok((if failed { Err(text) } else { Ok(text) }, answer))
    }
}

fn http_post(url: &str, token: &str, body: &str) -> Result<String, String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("only http:// urls: {url}"))?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let mut stream =
        TcpStream::connect(authority).map_err(|e| format!("connect {authority}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .map_err(|e| e.to_string())?;
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|e| format!("read: {e}"))?;
    let response = String::from_utf8_lossy(&response);
    let (head, body) = response
        .split_once("\r\n\r\n")
        .ok_or("malformed HTTP answer")?;
    if !head.starts_with("HTTP/1.1 200") {
        return Err(format!("HTTP {}", head.lines().next().unwrap_or_default()));
    }
    Ok(body.to_owned())
}

fn http_get(url: &str) -> Result<String, String> {
    let rest = url.strip_prefix("http://").ok_or("http:// only")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let stream = TcpStream::connect(authority).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n");
    let mut reader = BufReader::new(stream);
    reader
        .get_mut()
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    // Chrome keeps the connection open: read the body by its length.
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// One DevTools command; events met on the way are skipped.
fn cdp_call(
    socket: &mut WebSocket,
    next: &mut u64,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    *next += 1;
    let id = *next;
    socket.send(&json!({ "id": id, "method": method, "params": params }).to_string())?;
    loop {
        let message: Value = serde_json::from_str(&socket.receive()?).map_err(|e| e.to_string())?;
        if message.get("id").and_then(Value::as_u64) == Some(id) {
            if let Some(error) = message.get("error") {
                return Err(format!("{method}: {error}"));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

/// A 32-hex token after "token" in `text`.
fn token_in(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let from = lower.find("token")?;
    text.get(from..)?
        .split(|c: char| !c.is_ascii_hexdigit())
        .find(|w| w.len() == 32)
        .map(str::to_owned)
}

/// A throwaway folder of the run: the Chrome profile of a `--web` run
/// (100–240 MB), the data folder of a launched app. Removed on every
/// way out of the run, an early error included; Chrome's helper processes
/// (and a killed app's) outlive it for a moment on Windows and hold files
/// open, so the removal retries for up to two seconds instead of leaving the
/// folder behind as a single attempt did.
struct ScratchDir(PathBuf);

impl std::ops::Deref for ScratchDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Headless Chrome on `page`: waits for the app's MCP token in the console.
fn open_web(
    page: &str,
    browser: &str,
    module: &str,
    headed: bool,
    profile: &Path,
) -> Result<(Link, Child), String> {
    let port = 9333;
    let mut args = vec![
        format!("--remote-debugging-port={port}"),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".to_owned(),
        "--no-default-browser-check".to_owned(),
        "--enable-unsafe-webgpu".to_owned(),
        // A window behind others (or a run nobody watches) keeps
        // drawing frames; otherwise Chrome stops the page's animation frames.
        "--disable-backgrounding-occluded-windows".to_owned(),
        "--disable-renderer-backgrounding".to_owned(),
        "--disable-background-timer-throttling".to_owned(),
        "--window-size=1280,800".to_owned(),
        "about:blank".to_owned(),
    ];
    if !headed {
        args.insert(0, "--headless=new".to_owned());
    }
    let mut child = Command::new(browser)
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{browser}: {e}"))?;
    match connect_page(port, page, module) {
        Ok(link) => Ok((link, child)),
        Err(why) => {
            // The browser this run opened does not outlive it.
            let _ = child.kill();
            let _ = child.wait();
            Err(why)
        }
    }
}

/// The token a page keeps in `localStorage` (`iron:<app>:mcp-token`, as
/// `u:<hex>`); one app per page.
const STORED_TOKEN_JS: &str = "Object.keys(localStorage).filter(k => k.startsWith('iron:') && k.endsWith(':mcp-token')).map(k => localStorage.getItem(k))[0] || ''";

/// The page's DevTools socket, after `page` is open and said MCP is on.
fn connect_page(port: u16, page: &str, module: &str) -> Result<Link, String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let socket_url = loop {
        if let Ok(list) = http_get(&format!("http://127.0.0.1:{port}/json/list")) {
            if let Ok(targets) = serde_json::from_str::<Value>(&list) {
                if let Some(url) = targets.as_array().and_then(|t| {
                    t.iter()
                        .find(|t| t.get("type").and_then(Value::as_str) == Some("page"))
                        .and_then(|t| t.get("webSocketDebuggerUrl"))
                        .and_then(Value::as_str)
                }) {
                    break url.to_owned();
                }
            }
        }
        if Instant::now() > deadline {
            return Err("the browser did not open its DevTools port".to_owned());
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let mut socket = WebSocket::connect(&socket_url, Duration::from_secs(60))?;
    let mut next = 0;
    cdp_call(&mut socket, &mut next, "Runtime.enable", json!({}))?;
    cdp_call(
        &mut socket,
        &mut next,
        "Page.navigate",
        json!({ "url": page }),
    )?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let token = loop {
        let message: Value = serde_json::from_str(&socket.receive()?).map_err(|e| e.to_string())?;
        if message.get("method").and_then(Value::as_str) == Some("Runtime.consoleAPICalled") {
            let text = message
                .pointer("/params/args")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.get("value").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            if text.contains("MCP on") {
                if let Some(token) = token_in(&text) {
                    break token;
                }
                // A release page never logs the token; it is in the
                // page's storage (`iron:<app>:mcp-token`, written before
                // the line).
                let stored = cdp_call(
                    &mut socket,
                    &mut next,
                    "Runtime.evaluate",
                    json!({ "expression": STORED_TOKEN_JS, "returnByValue": true }),
                )?;
                let value = stored
                    .pointer("/result/value")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let token = value.strip_prefix("u:").unwrap_or(value);
                if token.len() == 32 && token.bytes().all(|c| c.is_ascii_hexdigit()) {
                    break token.to_owned();
                }
                return Err("the page said MCP is on but its storage has no token".to_owned());
            }
        }
        if Instant::now() > deadline {
            return Err("the page printed no MCP token (open it with ?mcp=1)".to_owned());
        }
    };
    Ok(Link::Cdp {
        socket,
        token,
        module: module.to_owned(),
        next,
    })
}

/// Launches a desktop app with `--mcp-http=0` and reads its address and
/// token from the line it prints.
/// The command that launches a desktop app with MCP over HTTP. With `data`,
/// the app keeps its data in that folder: the user-data root of every
/// desktop family points there (`LOCALAPPDATA` on Windows, `XDG_DATA_HOME`
/// on Linux), so a run never reads nor writes the user's saved state.
fn desktop_command(exe: &str, extra: &[String], data: Option<&Path>) -> Command {
    let mut command = Command::new(exe);
    command.arg("--mcp-http=0").args(extra);
    if let Some(data) = data {
        command.env("LOCALAPPDATA", data).env("XDG_DATA_HOME", data);
    }
    command
}

fn launch_desktop(
    exe: &str,
    extra: &[String],
    data: Option<&Path>,
) -> Result<(Link, Child), String> {
    if let Some(data) = data {
        std::fs::create_dir_all(data).map_err(|e| format!("{}: {e}", data.display()))?;
    }
    let mut child = desktop_command(exe, extra, data)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{exe}: {e}"))?;
    let stderr = child.stderr.take().ok_or("no stderr")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("MCP at http://") {
                let _ = tx.send(line);
            }
        }
    });
    let line = rx
        .recv_timeout(Duration::from_secs(60))
        .map_err(|_| "the app printed no MCP address (does it take --mcp-http?)".to_owned())?;
    let (url, token) = address_and_token(&line)?;
    Ok((Link::Http { url, token }, child))
}

/// The address of the app's MCP line and the session token, read from
/// the file the line names (`token file: <path>`). A release build never
/// prints the token, so the file is the only source; a line that still
/// carries the token itself (an app of an older release) is read as before.
fn address_and_token(line: &str) -> Result<(String, String), String> {
    let url = line
        .split_whitespace()
        .find(|w| w.starts_with("http://"))
        .ok_or("no http:// address in the MCP line")?
        .trim_end_matches([';', ','])
        .to_owned();
    if let Some((_, path)) = line.split_once("token file: ") {
        let path = path.trim();
        let text = std::fs::read_to_string(path).map_err(|e| format!("token file {path}: {e}"))?;
        let token = text.trim();
        if token.len() == 32 && token.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Ok((url, token.to_owned()));
        }
        return Err(format!("token file {path} holds no token"));
    }
    let token = token_in(&line.replace("Bearer", "token")).ok_or("no token in the MCP line")?;
    Ok((url, token))
}

/// Android: `adb forward` and the token file the app writes.
fn open_android(adb: &str, package: &str, port: u16, token_file: &str) -> Result<Link, String> {
    let run = |args: &[&str]| -> Result<String, String> {
        let out = Command::new(adb)
            .args(args)
            .output()
            .map_err(|e| format!("{adb}: {e}"))?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    run(&["forward", &format!("tcp:{port}"), &format!("tcp:{port}")])?;
    let text = run(&["shell", "run-as", package, "cat", token_file])?;
    let token = text
        .lines()
        .map(str::trim)
        .find(|l| l.len() == 32 && l.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| format!("no token in {token_file} of {package}"))?
        .to_owned();
    Ok(Link::Http {
        url: format!("http://127.0.0.1:{port}/mcp"),
        token,
    })
}

fn load_scripts(paths: &[String]) -> Result<Vec<Script>, String> {
    let mut files = Vec::new();
    for path in paths {
        let path = PathBuf::from(path);
        if path.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
            inside.sort();
            files.extend(inside);
        } else {
            files.push(path);
        }
    }
    files
        .into_iter()
        .map(|file| {
            let text =
                std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let value: Value =
                serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
            let name = value
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    file.file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                });
            let steps = value
                .get("steps")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(|| format!("{}: no steps", file.display()))?;
            Ok(Script {
                name,
                page: value.get("page").and_then(Value::as_str).map(str::to_owned),
                page_state: value
                    .get("page_state")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                platforms: value
                    .get("platforms")
                    .and_then(Value::as_array)
                    .map(|p| {
                        p.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
                file,
                steps,
            })
        })
        .collect()
}

/// Standard base64 decode (for PNG captures).
fn base64_decode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn run_script(link: &mut Link, script: &Script, report: &Path) -> Outcome {
    let started = Instant::now();
    let mut steps_run = 0;
    let mut failure = None;
    let mut notices = Vec::new();
    let mut run = || -> Result<(), String> {
        // Each script answers only for the faults it raised.
        let _ = link.tool("read_faults", &json!({ "clear": true }));
        if let Some(page) = &script.page {
            // `page_state` ("fresh" or "session") recreates the page.
            let mut open = json!({ "page": page });
            if let (Some(state), Some(args)) = (&script.page_state, open.as_object_mut()) {
                args.insert("state".to_owned(), json!(state));
            }
            link.tool("navigate", &open)?.0?;
            link.tool("wait_for_idle", &json!({}))?.0?;
        }
        // Every frame the script leaves at rest is drawn again from
        // scratch by the host; a frame that was not the settled picture
        // fails the script. An app without the check just goes on.
        let _ = link.tool("set_system", &json!({ "settle_check": true }));
        let mut seen = fault_count(link);
        let mut unsettled = None;
        for (i, step) in script.steps.iter().enumerate() {
            let tool = step.get("tool").and_then(Value::as_str).unwrap_or_default();
            let arguments = step.get("arguments").cloned().unwrap_or(json!({}));
            steps_run = i + 1;
            // A step marked expect_effect must change the screen.
            let expect_effect = step.get("expect_effect").and_then(Value::as_bool) == Some(true);
            let before = if expect_effect {
                Some(tree_digest(link)?)
            } else {
                None
            };
            let result = link.tool(tool, &arguments)?.0;
            // The faults this step raised go to the report.
            for fault in new_faults(link, &mut seen) {
                if unsettled.is_none() && fault.contains("frame_not_settled") {
                    unsettled = Some(format!("step {} ({tool}): {fault}", i + 1));
                }
                notices.push(format!("step {} ({tool}): {fault}", i + 1));
            }
            if let Some(line) = step_report(step, i, tool, &result) {
                notices.push(line);
            }
            if let Err(why) = result {
                // An optional step (a wheel over a page that may not
                // scroll) that fails goes to the report and the script goes on.
                if step.get("optional").and_then(Value::as_bool) == Some(true) {
                    notices.push(format!("step {} ({tool}, optional): {why}", i + 1));
                    continue;
                }
                return Err(format!("step {} ({tool}): {why}", i + 1));
            }
            if let Some(before) = before {
                let _ = link.tool("wait_for_idle", &json!({}))?;
                if tree_digest(link)? == before {
                    return Err(format!(
                        "step {} ({tool}): no effect (expect_effect): the screen did not change",
                        i + 1
                    ));
                }
            }
        }
        // The check answers one frame after the last step.
        let _ = link.tool("wait_for_idle", &json!({}));
        for fault in new_faults(link, &mut seen) {
            if unsettled.is_none() && fault.contains("frame_not_settled") {
                unsettled = Some(format!("after the last step: {fault}"));
            }
            notices.push(format!("after the last step: {fault}"));
        }
        let _ = link.tool("set_system", &json!({ "settle_check": false }));
        match unsettled {
            Some(why) => Err(why),
            None => Ok(()),
        }
    };
    if let Err(why) = run() {
        failure = Some(why);
    }
    // A script that stopped halfway leaves no frozen clock to the next.
    let _ = link.tool("clock", &json!({ "action": "resume" }));
    let mut capture = None;
    if failure.is_some() {
        if let Ok((Ok(_), answer)) = link.tool("capture_screenshot", &json!({})) {
            let data = answer
                .pointer("/result/content")
                .and_then(Value::as_array)
                .and_then(|c| c.iter().find_map(|x| x.get("data").and_then(Value::as_str)));
            if let Some(data) = data {
                let file = report.join(format!("{}.png", safe_name(&script.name)));
                if std::fs::write(&file, base64_decode(data)).is_ok() {
                    capture = Some(file);
                }
            }
        }
    }
    Outcome {
        name: script.name.clone(),
        seconds: started.elapsed().as_secs_f64(),
        failure,
        steps_run,
        capture,
        notices,
    }
}

/// The line a step marked `"report": true` adds to the report: its
/// answer on one line (`inspect_idle` says which frames were the app's and
/// which the MCP's own; without this the script could not keep it). Steps
/// without the mark, and failed steps (they already fail or go to the notices),
/// add nothing.
fn step_report(
    step: &Value,
    index: usize,
    tool: &str,
    result: &Result<String, String>,
) -> Option<String> {
    if step.get("report").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let text = result.as_ref().ok()?;
    let one_line: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    Some(format!(
        "step {} ({tool}): {}",
        index + 1,
        one_line.join(" | ")
    ))
}

fn safe_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn write_reports(
    report: &Path,
    platform: &str,
    scripts: &[Script],
    outcomes: &[Outcome],
) -> Result<(), String> {
    let failures = outcomes.iter().filter(|o| o.failure.is_some()).count();
    let total: f64 = outcomes.iter().map(|o| o.seconds).sum();
    let mut junit = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites>\n  <testsuite name=\"iron-test {platform}\" tests=\"{}\" failures=\"{failures}\" time=\"{total:.3}\">\n",
        outcomes.len()
    );
    let mut summary = format!(
        "# iron test — {platform}\n\n{} script(s), {failures} failure(s), {total:.1} s.\n\n| Script | File | Result | Steps | Time |\n|---|---|---|---|---|\n",
        outcomes.len()
    );
    for (o, s) in outcomes.iter().zip(scripts) {
        junit.push_str(&format!(
            "    <testcase classname=\"{platform}\" name=\"{}\" file=\"{}\" time=\"{:.3}\"",
            xml(&o.name),
            xml(&s.file.display().to_string()),
            o.seconds
        ));
        if o.failure.is_none() && o.notices.is_empty() {
            junit.push_str("/>\n");
        } else {
            junit.push_str(">\n");
            if let Some(why) = &o.failure {
                junit.push_str(&format!("      <failure message=\"{}\"/>\n", xml(why)));
            }
            if let Some(capture) = &o.capture {
                junit.push_str(&format!(
                    "      <system-out>[[ATTACHMENT|{}]]</system-out>\n",
                    xml(&capture.display().to_string())
                ));
            }
            if !o.notices.is_empty() {
                // The faults each step raised.
                junit.push_str(&format!(
                    "      <system-err>{}</system-err>\n",
                    xml(&o.notices.join("\n"))
                ));
            }
            junit.push_str("    </testcase>\n");
        }
        let result = match &o.failure {
            Some(why) => format!("failed: {}", why.replace('|', "/")),
            None => "passed".to_owned(),
        };
        summary.push_str(&format!(
            "| {} | `{}` | {result} | {}/{} | {:.1} s |\n",
            o.name,
            s.file.display(),
            o.steps_run,
            s.steps.len(),
            o.seconds
        ));
    }
    junit.push_str("  </testsuite>\n</testsuites>\n");
    // The faults of each step, under the table.
    let noticed: Vec<&Outcome> = outcomes.iter().filter(|o| !o.notices.is_empty()).collect();
    if !noticed.is_empty() {
        summary.push_str("\n## Notices per step\n\n");
        for o in noticed {
            summary.push_str(&format!("**{}**\n\n", o.name));
            for notice in &o.notices {
                summary.push_str(&format!("- {notice}\n"));
            }
            summary.push('\n');
        }
    }
    std::fs::write(report.join("junit.xml"), junit).map_err(|e| e.to_string())?;
    std::fs::write(report.join("summary.md"), summary).map_err(|e| e.to_string())
}

/// `iron test`: returns the number of failed scripts.
pub fn run(args: &[String]) -> Result<usize, String> {
    let mut paths = Vec::new();
    let (mut launch, mut extra, mut url, mut token) = (None, Vec::new(), None, None);
    let (mut android, mut package, mut port, mut token_file) = (
        false,
        "com.ironengine.gallery".to_owned(),
        7777u16,
        "files/Logs/mcp.txt".to_owned(),
    );
    let mut adb = std::env::var("LOCALAPPDATA")
        .map(|d| format!("{d}\\Android\\Sdk\\platform-tools\\adb.exe"))
        .unwrap_or_else(|_| "adb".to_owned());
    let (mut web, mut module, mut headed) = (None, "/pkg/iron_gallery.js".to_owned(), false);
    let mut user_data = false;
    let mut browser = [
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
        "/usr/bin/google-chrome",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ]
    .iter()
    .find(|p| Path::new(p).exists())
    .map(|p| (*p).to_owned())
    .unwrap_or_else(|| "chrome".to_owned());
    let (mut platform, mut report) = (None, PathBuf::from("target/iron-test"));
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--launch" => launch = Some(value()?),
            "--arg" => extra.push(value()?),
            "--url" => url = Some(value()?),
            "--token" => token = Some(value()?),
            "--android" => android = true,
            "--package" => package = value()?,
            "--port" => port = value()?.parse().map_err(|e| format!("--port: {e}"))?,
            "--token-file" => token_file = value()?,
            "--adb" => adb = value()?,
            "--web" => web = Some(value()?),
            "--module" => module = value()?,
            "--browser" => browser = value()?,
            "--headed" => headed = true,
            "--user-data" => user_data = true,
            "--platform" => platform = Some(value()?),
            "--report" => report = PathBuf::from(value()?),
            "-h" | "--help" => return Err(USAGE.to_owned()),
            other if other.starts_with("--") => {
                return Err(format!("unknown option {other}\n{USAGE}"))
            }
            other => paths.push(other.to_owned()),
        }
    }
    if paths.is_empty() {
        return Err(USAGE.to_owned());
    }
    let platform = platform.unwrap_or_else(|| {
        if web.is_some() {
            "web"
        } else if android {
            "android"
        } else {
            "desktop"
        }
        .to_owned()
    });
    let scripts: Vec<Script> = load_scripts(&paths)?
        .into_iter()
        .filter(|s| s.platforms.is_empty() || s.platforms.contains(&platform))
        .collect();
    let report = report.join(&platform);
    std::fs::create_dir_all(&report).map_err(|e| e.to_string())?;
    // Captures of an earlier run would pass for failures of this one.
    if let Ok(entries) = std::fs::read_dir(&report) {
        for entry in entries.filter_map(Result::ok) {
            if entry.path().extension().is_some_and(|e| e == "png") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let profile =
        ScratchDir(std::env::temp_dir().join(format!("iron-test-chrome-{}", std::process::id())));
    // The launched app's data folder, removed with the run.
    let data_folder =
        ScratchDir(std::env::temp_dir().join(format!("iron-test-data-{}", std::process::id())));
    let (mut link, mut child) = if let Some(page) = &web {
        let (link, child) = open_web(page, &browser, &module, headed, &profile)?;
        (link, Some(child))
    } else if android {
        (open_android(&adb, &package, port, &token_file)?, None)
    } else if let Some(exe) = &launch {
        let data = (!user_data).then_some(&*data_folder);
        let (link, child) = launch_desktop(exe, &extra, data)?;
        (link, Some(child))
    } else {
        let url = url.ok_or("give --launch, --url, --android or --web")?;
        let token = token.ok_or("--url needs --token")?;
        (Link::Http { url, token }, None)
    };
    greet(&mut link)?;
    let mut outcomes: Vec<Outcome> = Vec::new();
    for script in &scripts {
        // A script that stopped halfway leaves its menus and dialogs open, and
        // the next ones would fail for that alone: they get a new app.
        if let (Some(exe), true) = (
            &launch,
            outcomes.last().is_some_and(|o| o.failure.is_some()),
        ) {
            if let Some(old) = &mut child {
                let _ = old.kill();
                let _ = old.wait();
            }
            if !user_data {
                let _ = std::fs::remove_dir_all(&*data_folder);
            }
            let (new_link, new_child) =
                launch_desktop(exe, &extra, (!user_data).then_some(&*data_folder))?;
            link = new_link;
            child = Some(new_child);
            greet(&mut link)?;
        }
        let outcome = run_script(&mut link, script, &report);
        println!(
            "{} {} ({:.1} s){}",
            if outcome.failure.is_none() {
                "ok  "
            } else {
                "FAIL"
            },
            outcome.name,
            outcome.seconds,
            outcome
                .failure
                .as_deref()
                .map(|w| format!(": {w}"))
                .unwrap_or_default()
        );
        outcomes.push(outcome);
    }
    if let Some(child) = &mut child {
        let _ = child.kill();
        let _ = child.wait();
    }
    if android {
        let _ = Command::new(&adb)
            .args(["forward", "--remove", &format!("tcp:{port}")])
            .output();
    }
    drop(profile);
    drop(data_folder);
    write_reports(&report, &platform, &scripts, &outcomes)?;
    let failed = outcomes.iter().filter(|o| o.failure.is_some()).count();
    println!(
        "{} script(s), {failed} failure(s); report in {}",
        outcomes.len(),
        report.display()
    );
    Ok(failed)
}

/// Opens the MCP session and waits for the app's first frame.
fn greet(link: &mut Link) -> Result<(), String> {
    link.request(&json!({
        "jsonrpc": "2.0", "id": 0, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "iron test", "version": env!("CARGO_PKG_VERSION") } }
    }))?;
    // A failure here is not fatal: each script reports it again.
    if let Err(why) =
        wait_until_drawing(Duration::from_secs(20), Duration::from_millis(250), || {
            link.tool("inspect_tree", &json!({ "format": "json" }))
                .map(|(result, _)| result)
        })
    {
        println!("warning: {why}");
    }
    Ok(())
}

/// Waits until the app draws a frame before the first script. A browser
/// just opened (or a window still appearing) reports "draws no frames" for a
/// moment, and the first scripts failed for that alone. `probe` asks for one
/// frame; any answer other than "draws no frames" ends the wait.
fn wait_until_drawing(
    patience: Duration,
    pause: Duration,
    mut probe: impl FnMut() -> Result<Result<String, String>, String>,
) -> Result<(), String> {
    let deadline = Instant::now() + patience;
    loop {
        match probe()? {
            Err(why) if why.contains("draws no frames") => {
                if Instant::now() >= deadline {
                    return Err(format!("{why} (waited {} s)", patience.as_secs()));
                }
                std::thread::sleep(pause);
            }
            _ => return Ok(()),
        }
    }
}

/// The tree without positions: a step that only moves things (an animation
/// settling) has no effect by this measure.
fn tree_digest(link: &mut Link) -> Result<String, String> {
    let (result, _) = link.tool("inspect_tree", &json!({ "format": "json" }))?;
    let text = result?;
    let mut tree: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if let Some(nodes) = tree.get_mut("nodes").and_then(Value::as_array_mut) {
        for node in nodes {
            if let Some(map) = node.as_object_mut() {
                map.remove("bounds");
            }
        }
    }
    Ok(tree.to_string())
}

/// Faults of the run so far (`read_faults`).
fn faults(link: &mut Link) -> Vec<String> {
    let Ok((Ok(text), _)) = link.tool("read_faults", &json!({})) else {
        return Vec::new();
    };
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get("faults").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .map(|f| {
            format!(
                "{}: {}",
                f.get("kind").and_then(Value::as_str).unwrap_or_default(),
                f.get("message").and_then(Value::as_str).unwrap_or_default()
            )
        })
        .collect()
}

fn fault_count(link: &mut Link) -> usize {
    faults(link).len()
}

/// Faults raised since `seen`, which moves on.
fn new_faults(link: &mut Link, seen: &mut usize) -> Vec<String> {
    let all = faults(link);
    let fresh = all.get(*seen..).map(<[String]>::to_vec).unwrap_or_default();
    *seen = all.len();
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step marked `report` writes its answer to the report, so a
    /// script can keep what `inspect_idle` says (which frames were the app's
    /// and which the MCP's own) instead of losing it; other steps write
    /// nothing.
    #[test]
    fn a_report_step_keeps_its_answer_in_the_report() {
        let marked = json!({ "tool": "inspect_idle", "report": true });
        let answer: Result<String, String> = Ok("frames: 0\nowners: none".to_owned());
        assert_eq!(
            step_report(&marked, 3, "inspect_idle", &answer),
            Some("step 4 (inspect_idle): frames: 0 | owners: none".to_owned())
        );
        let plain = json!({ "tool": "inspect_idle" });
        assert_eq!(step_report(&plain, 3, "inspect_idle", &answer), None);
        let failed: Result<String, String> = Err("no".to_owned());
        assert_eq!(step_report(&marked, 3, "inspect_idle", &failed), None);
    }

    /// A launched app keeps its data (saved state, security profile) in
    /// a folder of the run, not in the user's: a profile the user saved (say,
    /// with capture protection on) made the gallery refuse the scripts'
    /// captures.
    #[test]
    fn a_launched_app_gets_a_data_folder_of_the_run() {
        let data = Path::new("run-data");
        let command = desktop_command("app.exe", &["--x".to_owned()], Some(data));
        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        for name in ["LOCALAPPDATA", "XDG_DATA_HOME"] {
            assert!(
                envs.contains(&(name.to_owned(), Some("run-data".to_owned()))),
                "{name}: {envs:?}"
            );
        }
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--mcp-http=0", "--x"]);
        // With --user-data the app keeps the environment it inherits.
        assert_eq!(desktop_command("app.exe", &[], None).get_envs().count(), 0);
    }

    #[test]
    fn a_release_line_gives_the_token_through_the_file_it_names() -> std::io::Result<()> {
        let folder = std::env::temp_dir().join(format!("iron-r65-line-{}", std::process::id()));
        std::fs::create_dir_all(&folder)?;
        let file = folder.join("mcp-token");
        std::fs::write(&file, "4c5e570fc58faa1a10bc45f37f539304")?;
        let line = format!(
            "[iron-gallery] MCP at http://127.0.0.1:7311/mcp; token file: {}",
            file.display()
        );
        assert_eq!(
            address_and_token(&line),
            Ok((
                "http://127.0.0.1:7311/mcp".to_owned(),
                "4c5e570fc58faa1a10bc45f37f539304".to_owned()
            ))
        );
        std::fs::write(&file, "not a token")?;
        assert!(address_and_token(&line).is_err());
        std::fs::remove_dir_all(&folder)
    }

    #[test]
    fn tokens_are_found_in_the_lines_apps_print() {
        assert_eq!(
            token_in("[Iron Gallery] MCP on; session token: 4c5e570fc58faa1a10bc45f37f539304")
                .as_deref(),
            Some("4c5e570fc58faa1a10bc45f37f539304")
        );
        assert_eq!(
            token_in("MCP at http://127.0.0.1:7311/mcp (Authorization: token d4d760f2c1b1a03985227147e1316919)").as_deref(),
            Some("d4d760f2c1b1a03985227147e1316919")
        );
        assert_eq!(token_in("no secret here"), None);
    }

    #[test]
    fn scripts_load_from_files_and_folders_and_reports_are_written() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!("iron-test-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(
            dir.join("a.json"),
            r#"{"name":"one","page":"inputs","platforms":["web"],"steps":[{"tool":"wait_for_idle"}]}"#,
        )
        .map_err(|e| e.to_string())?;
        std::fs::write(dir.join("b.json"), r#"{"steps":[]}"#).map_err(|e| e.to_string())?;
        let scripts = load_scripts(&[dir.display().to_string()])?;
        assert_eq!(scripts.len(), 2);
        assert_eq!(scripts[0].name, "one");
        assert_eq!(scripts[0].platforms, ["web"]);
        assert_eq!(scripts[1].name, "b");
        let outcomes = vec![
            Outcome {
                name: "one".into(),
                seconds: 1.0,
                failure: None,
                steps_run: 1,
                capture: None,
                notices: vec!["step 1 (click): target_rebuilt: widget 7 was rebuilt".into()],
            },
            Outcome {
                name: "b".into(),
                seconds: 0.5,
                failure: Some("step 1 (click): no node <x>".into()),
                steps_run: 1,
                capture: None,
                notices: Vec::new(),
            },
        ];
        write_reports(&dir, "web", &scripts, &outcomes)?;
        let junit = std::fs::read_to_string(dir.join("junit.xml")).map_err(|e| e.to_string())?;
        assert!(junit.contains("tests=\"2\" failures=\"1\""));
        assert!(junit.contains("no node &lt;x&gt;"));
        assert!(junit.contains("<system-err>step 1 (click): target_rebuilt"));
        let summary = std::fs::read_to_string(dir.join("summary.md")).map_err(|e| e.to_string())?;
        assert!(summary.contains("| one |"));
        assert!(summary.contains("## Notices per step"));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn the_run_waits_until_the_app_draws_its_first_frame() {
        let mut calls = 0;
        let waited = wait_until_drawing(Duration::from_secs(5), Duration::ZERO, || {
            calls += 1;
            Ok(if calls < 3 {
                Err("the app draws no frames (background, minimized or hidden)".to_owned())
            } else {
                Ok("{}".to_owned())
            })
        });
        assert_eq!(waited, Ok(()));
        assert_eq!(calls, 3);
        // Another error is not a missing frame: it ends the wait at once.
        let mut other = 0;
        let waited = wait_until_drawing(Duration::from_secs(5), Duration::ZERO, || {
            other += 1;
            Ok(Err("unknown tool".to_owned()))
        });
        assert_eq!(waited, Ok(()));
        assert_eq!(other, 1);
        // An app that never draws fails after the deadline, with the reason.
        let waited = wait_until_drawing(Duration::ZERO, Duration::ZERO, || {
            Ok(Err("the app draws no frames".to_owned()))
        });
        assert!(waited.is_err_and(|why| why.contains("draws no frames")));
    }

    #[test]
    fn base64_round_trip_of_a_png_header() {
        assert_eq!(base64_decode("iVBORw0KGgo="), b"\x89PNG\r\n\x1a\n");
    }
}
