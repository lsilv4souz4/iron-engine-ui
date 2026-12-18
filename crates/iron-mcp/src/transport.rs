//! Transports: stdio (newline-delimited JSON-RPC) and HTTP on loopback only
//! (one `POST /mcp` per message, `Authorization: Bearer <token>`).
//!
//! Nothing here runs while no client talks: the stdio reader and the HTTP
//! acceptor block on I/O, and a connection thread lives only as long as its
//! request (a request that waits for the UI polls its socket every
//! [`POLL`], for as long as it waits).
//!
//! HTTP serves one short thread per connection, up to
//! [`HttpLimits::max_connections`]: a client that is slow (one byte every
//! few seconds) or silent holds its own thread until the read deadline and
//! never makes another client wait. Every connection has a total deadline
//! for reading the request and one for writing the answer. When a request
//! times out or the client closes the connection, the request is
//! cancelled in the app (a confirmation leaves the screen, a script stops):
//! nothing goes on acting for an answer nobody reads.
//!
//! Notification streams. On HTTP, `subscriptions/listen`
//! (2026-07-28) is answered with an SSE stream, and `GET /mcp` with
//! `Accept: text/event-stream` opens the push channel of
//! `resources/subscribe` (2025-11-25 and 2025-06-18). On stdio the same
//! messages are lines. A stream's thread sleeps on its bounded queue
//! ([`Outbox`]); on HTTP it also writes an SSE comment every
//! [`HttpLimits::keep_alive`], which finds a client that left. With no
//! stream open no thread wakes.

use crate::client_channels::ClientChannels;
use crate::http_session::{event_id, ResumeLog, SessionState, Sessions, RETRY_MS};
use crate::idle_lease::IdleLease;
use crate::json::Json;
use crate::outbox::{Next, Outbox};
use crate::runtime::{cancel_ticket, next_ticket, open_push_channel, submit_with, Pickup};
use crate::server::{
    negotiate, token_matches, unknown_method, Era, RequestHeaders, PROTOCOL_VERSIONS,
};
use iron_components::security::{AuditKind, AuditLog};
use iron_engine_core::core::conductor::MainHandle;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Largest HTTP body accepted.
const MAX_BODY: usize = 1 << 20;
/// Longest request line or header line.
const MAX_LINE: usize = 8192;
/// Most bytes of headers.
const MAX_HEADERS: usize = 16 * 1024;
/// How often a request waiting for the UI looks at its connection.
const POLL: Duration = Duration::from_millis(100);
/// Stack of a connection thread (it reads, parses and writes: no deep work).
const CONNECTION_STACK: usize = 512 * 1024;
/// Most stdio requests in flight at once.
const MAX_STDIO_INFLIGHT: usize = 32;

/// Longest wait for the UI (a confirmation may take a while).
const REPLY_TIMEOUT: Duration = Duration::from_secs(120);
/// Longest wait for the UI thread to take a message. On Android winit runs
/// no posted work while the activity is paused (background), so a message
/// not taken by then gets an error instead of hanging.
const PICKUP_TIMEOUT: Duration = Duration::from_secs(3);

/// How long a client without a session may be silent before what
/// it turned on ends.
const IDLE_RELEASE: Duration = Duration::from_secs(30);

/// Time and size limits of the HTTP transport.
#[derive(Clone, Copy, Debug)]
pub struct HttpLimits {
    /// Total time to read the request line, the headers and the body.
    pub read_deadline: Duration,
    /// Total time to write an answer.
    pub write_timeout: Duration,
    /// Longest wait for the app's answer (a confirmation may take a while).
    pub reply_timeout: Duration,
    /// Longest wait for the UI thread to take a message.
    pub pickup_timeout: Duration,
    /// Connections served at once; the next one is answered 503.
    pub max_connections: usize,
    /// Notification streams (SSE) open at once, within
    /// `max_connections`; the next one is answered 503.
    pub max_streams: usize,
    /// A stream with nothing to send writes an SSE comment line this
    /// often, which also finds a client that left. Only a stream's own
    /// thread wakes for it; with no stream open nothing runs.
    pub keep_alive: Duration,
    /// What a client without a session turned on (a 2025 request
    /// without `Mcp-Session-Id`, every 2026-07-28 request) ends this long
    /// after its last request or stream closed. `Duration::ZERO`: only
    /// `end_session` ends it. The clients that send `Iron-Client`
    /// each have their own deadline; the others share one.
    pub idle_release: Duration,
}

impl Default for HttpLimits {
    fn default() -> Self {
        Self {
            read_deadline: Duration::from_secs(10),
            write_timeout: Duration::from_secs(10),
            reply_timeout: REPLY_TIMEOUT,
            pickup_timeout: PICKUP_TIMEOUT,
            max_connections: 32,
            max_streams: 8,
            keep_alive: Duration::from_secs(15),
            idle_release: IDLE_RELEASE,
        }
    }
}

fn error_reply(id: &Json, code: i64, message: &str) -> String {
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

/// Answer of a message the UI thread did not take in time.
fn not_taken(text: &str) -> String {
    let id = Json::parse(text)
        .ok()
        .and_then(|r| r.get("id").cloned())
        .unwrap_or(Json::Null);
    error_reply(
        &id,
        -32003,
        "the app is not processing (in the background?): bring it to the front and retry",
    )
}

/// How a wait for the app's answer ended.
enum Outcome {
    /// The answer ("" for a notification).
    Reply(String),
    /// The UI thread did not take the message in time: the error to send.
    NotTaken(String),
    /// The app is gone.
    UiGone,
    /// No answer within the limit; the request was cancelled.
    TimedOut,
    /// The client closed its side; the request was cancelled.
    ClientLeft,
}

/// Submits `text` and waits for the answer, looking at `client_gone` every
/// [`POLL`]. A message the UI thread does not take within `pickup_limit` is
/// cancelled before it runs; one that times out or whose client left is
/// cancelled wherever it is (waiting for a frame, in a script, or for the
/// user's confirmation).
///
/// With a `stream`, the request may stay open after its first message
/// (`subscriptions/listen`): the outcome is that first message, and
/// the caller pumps the rest out of the stream under the same `ticket`.
#[allow(clippy::too_many_arguments)]
fn exchange_full(
    handle: &MainHandle,
    text: String,
    headers: RequestHeaders,
    ticket: u64,
    stream: Option<Arc<Outbox>>,
    limit: Option<Duration>,
    pickup_limit: Duration,
    client_gone: &dyn Fn() -> bool,
) -> Outcome {
    let (tx, rx) = mpsc::channel();
    let pickup = Pickup::default();
    let error = not_taken(&text);
    if !submit_with(
        handle,
        text,
        headers,
        ticket,
        move |reply| {
            let _ = tx.send(reply);
        },
        pickup.clone(),
        stream,
    ) {
        return Outcome::UiGone;
    }
    let start = Instant::now();
    let mut taken = false;
    let outcome = loop {
        let waited = start.elapsed();
        let next_deadline = if taken {
            limit
        } else {
            Some(pickup_limit.min(limit.unwrap_or(pickup_limit)))
        };
        let chunk = next_deadline
            .map_or(POLL, |d| d.saturating_sub(waited))
            .min(POLL);
        match rx.recv_timeout(chunk) {
            Ok(reply) => break Outcome::Reply(reply),
            Err(mpsc::RecvTimeoutError::Disconnected) => break Outcome::UiGone,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let waited = start.elapsed();
        if !taken && waited >= pickup_limit {
            if pickup.cancel() {
                break Outcome::NotTaken(error);
            }
            taken = true;
        }
        if limit.is_some_and(|l| waited >= l) {
            break Outcome::TimedOut;
        }
        if waited >= POLL && client_gone() {
            break Outcome::ClientLeft;
        }
    };
    if matches!(outcome, Outcome::TimedOut | Outcome::ClientLeft) {
        pickup.cancel();
        cancel_ticket(handle, ticket);
    }
    outcome
}

/// [`exchange_full`] for a transport with no connection to watch: `None`
/// when the UI is gone or the reply did not come within `limit`.
#[cfg(all(test, feature = "winit"))]
fn exchange_within(
    handle: &MainHandle,
    text: String,
    limit: Option<Duration>,
    pickup_limit: Duration,
) -> Option<String> {
    match exchange_full(
        handle,
        text,
        RequestHeaders::default(),
        next_ticket(),
        None,
        limit,
        pickup_limit,
        &|| false,
    ) {
        Outcome::Reply(reply) | Outcome::NotTaken(reply) => Some(reply),
        _ => None,
    }
}

/// `true` when `reply` is the first message of a stream that stays open
/// (the acknowledgement of `subscriptions/listen`), not a final answer.
fn opens_stream(reply: &str) -> bool {
    Json::parse(reply)
        .ok()
        .and_then(|r| r.get("method").and_then(Json::as_str).map(str::to_owned))
        .is_some_and(|m| m == "notifications/subscriptions/acknowledged")
}

/// `true` when `message` asks for `method`.
fn is_method(message: &Json, method: &str) -> bool {
    message.get("method").and_then(Json::as_str) == Some(method)
}

// ---------------------------------------------------------------- stdio ----

/// One line read with a size limit.
#[derive(Debug, PartialEq, Eq)]
enum Line {
    /// End of input.
    Eof,
    /// A line is in the buffer (without its newline).
    Complete,
    /// The line was longer than the limit; it was skipped without being kept.
    TooLong,
}

/// Reads one line into `buf` (cleared first) keeping at most `limit` bytes:
/// a longer line is skipped as it arrives, never held in memory.
fn read_line_limited(
    reader: &mut impl BufRead,
    buf: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<Line> {
    buf.clear();
    let mut too_long = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return Ok(if too_long {
                Line::TooLong
            } else if buf.is_empty() {
                Line::Eof
            } else {
                Line::Complete
            });
        }
        let end = available.iter().position(|b| *b == b'\n');
        let take = end.unwrap_or(available.len());
        if !too_long {
            if buf.len() + take > limit {
                too_long = true;
                buf.clear();
            } else {
                buf.extend_from_slice(available.get(..take).unwrap_or_default());
            }
        }
        let used = end.map_or(take, |i| i + 1);
        reader.consume(used);
        if end.is_some() {
            return Ok(if too_long {
                Line::TooLong
            } else {
                Line::Complete
            });
        }
    }
}

fn write_line(text: &str) {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
}

/// Serves MCP over this process's stdin/stdout. The pipe itself is the
/// session (only the parent process holds it). Returns when stdin closes.
///
/// A request waits for its answer on its own short thread, so the next line
/// (another request, or a `notifications/cancelled`) is read meanwhile. A
/// line that is not valid UTF-8 or not JSON gets an error and the loop goes
/// on; a line over 1 MiB is skipped as it is read.
///
/// `Err` when the thread could not be started (it is a counted
/// thread of the conductor).
pub fn start_stdio(handle: MainHandle) -> std::io::Result<std::thread::JoinHandle<()>> {
    iron_engine_runtime::conductor::spawn_dedicated("iron-mcp-stdio", move || {
        let stdin = std::io::stdin();
        let mut input = stdin.lock();
        let gone = Arc::new(AtomicBool::new(false));
        let inflight = Arc::new(AtomicUsize::new(0));
        // Stdout is this transport's push channel: the updates of
        // `resources/subscribe` are written there by a thread opened at the
        // first subscription.
        let channel = next_ticket();
        let push_open = Arc::new(AtomicBool::new(false));
        let headers = RequestHeaders {
            channel,
            ..RequestHeaders::default()
        };
        let mut buf = Vec::new();
        while !gone.load(Ordering::Relaxed) {
            match read_line_limited(&mut input, &mut buf, crate::json::Json::MAX_INPUT) {
                Ok(Line::Eof) | Err(_) => break,
                Ok(Line::TooLong) => {
                    write_line(&error_reply(
                        &Json::Null,
                        -32600,
                        "line too long: a message is at most 1 MiB",
                    ));
                    continue;
                }
                Ok(Line::Complete) => {}
            }
            let Ok(line) = std::str::from_utf8(&buf) else {
                write_line(&error_reply(
                    &Json::Null,
                    -32700,
                    "parse error: the line is not valid UTF-8",
                ));
                continue;
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let parsed = match Json::parse(line) {
                Ok(parsed) => parsed,
                Err(e) => {
                    write_line(&error_reply(
                        &Json::Null,
                        -32700,
                        &format!("parse error: {e}"),
                    ));
                    continue;
                }
            };
            let text = line.to_owned();
            if parsed.get("id").is_none() {
                // A notification (or a stray response): never answered, so
                // nothing waits for it. `notifications/cancelled` runs now,
                // while the request it names is still waiting.
                if !submit_with(
                    &handle,
                    text,
                    headers.clone(),
                    0,
                    |_| {},
                    Pickup::default(),
                    None,
                ) {
                    break;
                }
                continue;
            }
            if is_method(&parsed, "resources/subscribe") && !push_open.swap(true, Ordering::AcqRel)
            {
                // Posted before the request, so the channel is open when the
                // subscription is taken.
                open_stdio_push(&handle, channel, push_open.clone());
            }
            if inflight.fetch_add(1, Ordering::AcqRel) >= MAX_STDIO_INFLIGHT {
                inflight.fetch_sub(1, Ordering::AcqRel);
                let id = parsed.get("id").cloned().unwrap_or(Json::Null);
                write_line(&error_reply(
                    &id,
                    -32000,
                    "too many requests in flight: wait for an answer and retry",
                ));
                continue;
            }
            let (handle, gone, inflight) = (handle.clone(), gone.clone(), inflight.clone());
            let release = inflight.clone();
            // `subscriptions/listen` stays open on its thread and
            // writes its notifications as lines until it is cancelled
            // (`notifications/cancelled`) or the session ends.
            let stream =
                is_method(&parsed, "subscriptions/listen").then(|| Arc::new(Outbox::default()));
            let headers = headers.clone();
            let spawned = iron_engine_runtime::conductor::spawn_dedicated_with_stack(
                "iron-mcp-stdio-request",
                Some(CONNECTION_STACK),
                move || {
                    match exchange_full(
                        &handle,
                        text,
                        headers,
                        next_ticket(),
                        stream.clone(),
                        None,
                        PICKUP_TIMEOUT,
                        &|| false,
                    ) {
                        Outcome::Reply(reply) | Outcome::NotTaken(reply) => {
                            if !reply.is_empty() {
                                write_line(&reply);
                            }
                            if let Some(outbox) = stream.filter(|_| opens_stream(&reply)) {
                                pump_lines(&outbox);
                            }
                        }
                        _ => gone.store(true, Ordering::Relaxed),
                    }
                    inflight.fetch_sub(1, Ordering::AcqRel);
                },
            );
            if spawned.is_err() {
                release.fetch_sub(1, Ordering::AcqRel);
                write_line(&error_reply(
                    &Json::Null,
                    -32000,
                    "the server could not start a thread for this request",
                ));
            }
        }
        // The pipe is the session: once it closes, undo what the client
        // left on (frozen clock, recording, stress), drop its waits and end
        // its streams (this pipe's only).
        crate::runtime::end_session_of(&handle, channel);
    })
}

/// Writes the messages of `outbox` to stdout, one per line, until it closes.
/// The thread sleeps on the queue between messages.
fn pump_lines(outbox: &Outbox) {
    loop {
        match outbox.next(Duration::from_secs(3600)) {
            Next::Message(text) => write_line(&text),
            Next::Idle => {}
            Next::Closed => break,
        }
    }
}

/// Opens stdout as the push channel `channel` of the stdio transport, with
/// a thread that writes its updates. `open` goes back to `false` when the
/// channel ends (session end), so a later subscription opens it again.
fn open_stdio_push(handle: &MainHandle, channel: u64, open: Arc<AtomicBool>) {
    let outbox = Arc::new(Outbox::default());
    let refused = outbox.clone();
    let posted = open_push_channel(
        handle,
        channel,
        next_ticket(),
        outbox.clone(),
        move |opened| {
            if opened.is_err() {
                refused.abandon();
            }
        },
        Pickup::default(),
    );
    let reset = open.clone();
    let spawned = posted
        && iron_engine_runtime::conductor::spawn_dedicated_with_stack(
            "iron-mcp-stdio-push",
            Some(CONNECTION_STACK),
            move || {
                pump_lines(&outbox);
                open.store(false, Ordering::Release);
            },
        )
        .is_ok();
    if !spawned {
        reset.store(false, Ordering::Release);
    }
}

// ----------------------------------------------------------------- HTTP ----

/// Serves MCP over HTTP on `127.0.0.1:port` (0 = any free port). Returns the
/// bound address. Requests need the session token; `Host` and `Origin` must
/// be loopback (DNS rebinding protection). Default [`HttpLimits`].
pub fn start_http(
    handle: MainHandle,
    port: u16,
    token: String,
    audit: AuditLog,
) -> std::io::Result<(SocketAddr, std::thread::JoinHandle<()>)> {
    start_http_with(handle, port, token, audit, HttpLimits::default())
}

/// [`start_http`] with the time and size limits given.
pub fn start_http_with(
    handle: MainHandle,
    port: u16,
    token: String,
    audit: AuditLog,
    limits: HttpLimits,
) -> std::io::Result<(SocketAddr, std::thread::JoinHandle<()>)> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let addr = listener.local_addr()?;
    let active = Arc::new(AtomicUsize::new(0));
    let channel = next_ticket();
    let lease = IdleLease::new(limits.idle_release);
    if !limits.idle_release.is_zero() {
        let (handle, lease) = (handle.clone(), lease.clone());
        iron_engine_runtime::conductor::spawn_dedicated("iron-mcp-idle", move || {
            lease.run(|| crate::runtime::end_session_of(&handle, channel));
        })?;
    }
    let site = Arc::new(Site {
        token,
        audit,
        port: addr.port(),
        limits,
        // The push channel of this server's `resources/subscribe`
        // (the token is the session).
        channel,
        lease,
        clients: ClientChannels::new(handle.clone(), limits.idle_release),
        streams: Arc::new(AtomicUsize::new(0)),
        sessions: Sessions::default(),
        resume: ResumeLog::default(),
    });
    let thread = iron_engine_runtime::conductor::spawn_dedicated("iron-mcp-http", move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // A persistent accept error (no handles left) must not spin.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            if active.fetch_add(1, Ordering::AcqRel) >= limits.max_connections {
                active.fetch_sub(1, Ordering::AcqRel);
                let mut stream = stream;
                let _ = respond(
                    &mut stream,
                    Duration::from_secs(1),
                    "503 Service Unavailable",
                    "{\"error\":\"too many connections\"}",
                );
                continue;
            }
            let guard = Connection(active.clone());
            let (handle, site) = (handle.clone(), site.clone());
            // A thread that cannot start drops the closure, and its guard
            // gives the slot back.
            let _ = iron_engine_runtime::conductor::spawn_dedicated_with_stack(
                "iron-mcp-http-connection",
                Some(CONNECTION_STACK),
                move || {
                    let _guard = guard;
                    let _ = serve(stream, &handle, &site);
                },
            );
        }
    })?;
    Ok((addr, thread))
}

/// What every connection of one HTTP server shares.
struct Site {
    token: String,
    audit: AuditLog,
    port: u16,
    limits: HttpLimits,
    /// The push channel of this server (see [`RequestHeaders::channel`]).
    channel: u64,
    /// Notification streams open now.
    streams: Arc<AtomicUsize>,
    /// The sessions of the 2025 versions.
    sessions: Sessions,
    /// Recent events of the `GET` streams, for `Last-Event-ID`.
    resume: ResumeLog,
    /// Ends the shared channel's work once its clients are silent.
    lease: Arc<IdleLease>,
    /// The clients that name themselves (`Iron-Client`).
    clients: Arc<ClientChannels>,
}

/// A connection slot: given back when the connection thread ends.
struct Connection(Arc<AtomicUsize>);

impl Drop for Connection {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Writes `status` and `body` within `timeout` in all (a client that reads
/// a byte at a time does not hold the thread).
fn respond(
    stream: &mut TcpStream,
    timeout: Duration,
    status: &str,
    body: &str,
) -> std::io::Result<()> {
    respond_with(stream, timeout, status, "", body)
}

/// [`respond`] with `extra` header lines (each ending in `\r\n`).
fn respond_with(
    stream: &mut TcpStream,
    timeout: Duration,
    status: &str,
    extra: &str,
    body: &str,
) -> std::io::Result<()> {
    let message = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    );
    write_within(stream, timeout, message.as_bytes())
}

/// Writes `bytes` within `timeout` in all.
fn write_within(stream: &mut TcpStream, timeout: Duration, bytes: &[u8]) -> std::io::Result<()> {
    let deadline = Instant::now() + timeout;
    let mut bytes = bytes;
    while !bytes.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        stream.set_write_timeout(Some(left))?;
        match stream.write(bytes) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(n) => bytes = bytes.get(n..).unwrap_or_default(),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    stream.flush()
}

/// Reads from a stream until a fixed instant: each read waits at most what is
/// left, so a client that sends a byte now and then cannot stretch the whole
/// request past the deadline.
struct DeadlineReader {
    stream: TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        match self.stream.read(buf) {
            // Unix says WouldBlock, Windows TimedOut.
            Err(e) if e.kind() == ErrorKind::WouldBlock => Err(ErrorKind::TimedOut.into()),
            other => other,
        }
    }
}

fn loopback_host(value: &str, port: u16) -> bool {
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|h| value == *h || value == format!("{h}:{port}"))
}

/// `true` when the client closed (or reset) its side of the connection.
fn peer_closed(stream: &TcpStream) -> bool {
    if stream
        .set_read_timeout(Some(Duration::from_millis(1)))
        .is_err()
    {
        return false;
    }
    let mut byte = [0u8; 1];
    match stream.peek(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => !matches!(
            e.kind(),
            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
        ),
    }
}

fn is_timeout(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
}

/// A request line or header line within [`MAX_LINE`]; `Ok(None)` at the end
/// of the input, `Err(InvalidData)` for a longer line.
fn head_line(
    reader: &mut BufReader<DeadlineReader>,
    buf: &mut Vec<u8>,
) -> std::io::Result<Option<String>> {
    match read_line_limited(reader, buf, MAX_LINE)? {
        Line::Eof => Ok(None),
        Line::TooLong => Err(ErrorKind::InvalidData.into()),
        Line::Complete => Ok(Some(
            String::from_utf8_lossy(buf)
                .trim_end_matches('\r')
                .to_owned(),
        )),
    }
}

/// What a request's `Content-Length` and `Transfer-Encoding` say.
#[derive(Debug, PartialEq, Eq)]
enum BodyLength {
    /// A usable length.
    Known(usize),
    /// No `Content-Length` (411).
    Missing,
    /// `Transfer-Encoding` present (411: this server reads a body only by
    /// its length; RFC 9112 6.1 allows 501 for a coding it does not
    /// implement, and 411 lets the client repeat the request with a length).
    Chunked,
    /// Not `1*DIGIT` (a sign, a space inside, a letter), or two different
    /// values (400).
    Invalid,
}

fn body_length(headers: &[(String, String)]) -> BodyLength {
    if headers.iter().any(|(k, _)| k == "transfer-encoding") {
        return BodyLength::Chunked;
    }
    let mut length = None;
    for (_, value) in headers.iter().filter(|(k, _)| k == "content-length") {
        let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
        let Some(n) = digits.then(|| value.parse::<usize>().ok()).flatten() else {
            return BodyLength::Invalid;
        };
        if length.is_some_and(|previous| previous != n) {
            return BodyLength::Invalid;
        }
        length = Some(n);
    }
    length.map_or(BodyLength::Missing, BodyLength::Known)
}

fn serve(mut stream: TcpStream, handle: &MainHandle, site: &Site) -> std::io::Result<()> {
    let (token, audit, port, limits) = (&site.token, &site.audit, site.port, &site.limits);
    let write_timeout = limits.write_timeout;
    let peer_ok = stream.peer_addr().is_ok_and(|p| p.ip().is_loopback());
    let mut reader = BufReader::new(DeadlineReader {
        stream: stream.try_clone()?,
        deadline: Instant::now() + limits.read_deadline,
    });
    let mut line = Vec::new();
    let head = (|| -> std::io::Result<(String, Vec<(String, String)>)> {
        let request_line = head_line(&mut reader, &mut line)?.unwrap_or_default();
        let mut headers = Vec::new();
        let mut header_bytes = 0;
        while let Some(text) = head_line(&mut reader, &mut line)? {
            header_bytes += text.len() + 2;
            if text.is_empty() || header_bytes > MAX_HEADERS {
                break;
            }
            if let Some((k, v)) = text.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
            }
        }
        Ok((request_line, headers))
    })();
    let (request_line, headers) = match head {
        Ok(head) => head,
        Err(e) if is_timeout(&e) => {
            return respond(&mut stream, write_timeout, "408 Request Timeout", "{}");
        }
        Err(e) if e.kind() == ErrorKind::InvalidData => {
            return respond(
                &mut stream,
                write_timeout,
                "431 Request Header Fields Too Large",
                "{}",
            );
        }
        Err(e) => return Err(e),
    };
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    let mut parts = request_line.split_whitespace();
    let (method, path) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    if !peer_ok || !header("host").is_some_and(|h| loopback_host(h, port)) {
        return respond(
            &mut stream,
            write_timeout,
            "403 Forbidden",
            "{\"error\":\"loopback only\"}",
        );
    }
    if let Some(origin) = header("origin") {
        // A browser page may call only from a loopback origin (any port);
        // the token is still required.
        let host = origin
            .trim_start_matches("http://")
            .trim_start_matches("https://");
        let name = if host.starts_with('[') {
            host.split(']')
                .next()
                .map(|h| format!("{h}]"))
                .unwrap_or_default()
        } else {
            host.split(':').next().unwrap_or_default().to_owned()
        };
        if !["127.0.0.1", "localhost", "[::1]"].contains(&name.as_str()) {
            return respond(
                &mut stream,
                write_timeout,
                "403 Forbidden",
                "{\"error\":\"origin not allowed\"}",
            );
        }
    }
    if path != "/mcp" {
        return respond(&mut stream, write_timeout, "404 Not Found", "{}");
    }
    // `GET /mcp` with `Accept: text/event-stream` opens the push
    // stream of the 2025 versions. Any other GET, and a GET of 2026-07-28
    // (which has no GET stream), is 405, as the specifications ask.
    let modern =
        header("mcp-protocol-version").map(str::trim) == PROTOCOL_VERSIONS.first().copied();
    let opens_push = method == "GET"
        && header("accept").is_some_and(|a| a.contains("text/event-stream"))
        && !modern;
    // `DELETE /mcp` ends a session of the 2025 versions.
    let deletes = method == "DELETE" && !modern;
    if method != "POST" && !opens_push && !deletes {
        return respond(&mut stream, write_timeout, "405 Method Not Allowed", "{}");
    }
    let given = header("authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !token_matches(token, given.trim()) {
        audit.record(AuditKind::McpAuthFailed, "http");
        return respond(
            &mut stream,
            write_timeout,
            "401 Unauthorized",
            "{\"error\":\"bad token\"}",
        );
    }
    // The session a 2025 request names must be live (404: start
    // again with `initialize`). 2026-07-28 has no sessions: ignored.
    let session = if modern {
        None
    } else {
        header("mcp-session-id").map(str::trim)
    };
    if deletes {
        return match session {
            None => respond(
                &mut stream,
                write_timeout,
                "400 Bad Request",
                "{\"error\":\"Mcp-Session-Id required\"}",
            ),
            Some(id) => match site.sessions.end(id) {
                Some(channel) => {
                    // Only what this session turned on.
                    crate::runtime::end_session_of(handle, channel);
                    respond(&mut stream, write_timeout, "204 No Content", "")
                }
                None => respond(&mut stream, write_timeout, "404 Not Found", SESSION_GONE),
            },
        };
    }
    // A session's requests and stream go on its own channel.
    // A client without a session is there while this request (or
    // the stream it opens) is. One that names itself
    // (`Iron-Client`) has a channel of its own; the others share the
    // server's.
    let (channel, _present) = match session.map(|id| site.sessions.state(id)) {
        Some(SessionState::Gone) => {
            return respond(&mut stream, write_timeout, "404 Not Found", SESSION_GONE);
        }
        Some(SessionState::Live(channel)) => (channel, None),
        None => match header("iron-client").map(str::trim) {
            Some(name) => match site.clients.enter(name) {
                Ok((channel, hold)) => (channel, Some(hold)),
                Err(refused) => {
                    let (status, body) = refused.answer();
                    return respond(&mut stream, write_timeout, status, body);
                }
            },
            None => (site.channel, Some(site.lease.hold())),
        },
    };
    if opens_push {
        if let Some(version) = header("mcp-protocol-version").map(str::trim) {
            if !PROTOCOL_VERSIONS.contains(&version) {
                return respond(
                    &mut stream,
                    write_timeout,
                    "400 Bad Request",
                    "{\"error\":\"unsupported MCP-Protocol-Version\"}",
                );
            }
        }
        return serve_push_channel(stream, handle, site, channel, header("last-event-id"));
    }
    let length = match body_length(&headers) {
        BodyLength::Known(0) => {
            return respond(&mut stream, write_timeout, "400 Bad Request", "{}");
        }
        BodyLength::Known(n) if n > MAX_BODY => {
            return respond(&mut stream, write_timeout, "413 Payload Too Large", "{}");
        }
        BodyLength::Known(n) => n,
        BodyLength::Missing | BodyLength::Chunked => {
            return respond(
                &mut stream,
                write_timeout,
                "411 Length Required",
                "{\"error\":\"send a Content-Length and no Transfer-Encoding\"}",
            );
        }
        BodyLength::Invalid => {
            return respond(
                &mut stream,
                write_timeout,
                "400 Bad Request",
                "{\"error\":\"invalid Content-Length\"}",
            );
        }
    };
    let mut body = vec![0u8; length];
    match reader.read_exact(&mut body) {
        Ok(()) => {}
        Err(e) if is_timeout(&e) => {
            return respond(&mut stream, write_timeout, "408 Request Timeout", "{}");
        }
        Err(e) => return Err(e),
    }
    let Ok(text) = String::from_utf8(body) else {
        return respond(
            &mut stream,
            write_timeout,
            "400 Bad Request",
            &error_reply(
                &Json::Null,
                -32700,
                "parse error: the body is not valid UTF-8",
            ),
        );
    };
    let message = match Json::parse(&text) {
        Ok(message) => message,
        Err(e) => {
            return respond(
                &mut stream,
                write_timeout,
                "400 Bad Request",
                &error_reply(&Json::Null, -32700, &format!("parse error: {e}")),
            );
        }
    };
    // The protocol checks that pick an HTTP status run here, before the UI
    // thread is involved (the server repeats them, so a transport cannot
    // forget one).
    let headers_seen = RequestHeaders {
        protocol_version: header("mcp-protocol-version").map(str::to_owned),
        method: header("mcp-method").map(str::to_owned),
        name: header("mcp-name").map(str::to_owned),
        http: true,
        channel,
    };
    let id = message.get("id").cloned().unwrap_or(Json::Null);
    let era = match negotiate(&headers_seen, &message) {
        Err(rejection) => {
            return respond(
                &mut stream,
                write_timeout,
                &status_line(rejection.http_status),
                &rejection.reply(&id),
            );
        }
        Ok(era) => {
            if let Some(rejection) = unknown_method(era, &message) {
                return respond(
                    &mut stream,
                    write_timeout,
                    &status_line(rejection.http_status),
                    &rejection.reply(&id),
                );
            }
            era
        }
    };
    // A successful `initialize` (2025) opens a session.
    let initializes = era == Era::Legacy && is_method(&message, "initialize");
    let watched = stream.try_clone()?;
    let ticket = next_ticket();
    // The answer of `subscriptions/listen` is an SSE stream.
    let listen = is_method(&message, "subscriptions/listen");
    let slot = if listen {
        match StreamSlot::take(&site.streams, limits.max_streams) {
            Some(slot) => Some(slot),
            None => {
                return respond(
                    &mut stream,
                    write_timeout,
                    "503 Service Unavailable",
                    "{\"error\":\"too many streams\"}",
                )
            }
        }
    } else {
        None
    };
    let outbox = listen.then(|| Arc::new(Outbox::default()));
    match exchange_full(
        handle,
        text,
        headers_seen,
        ticket,
        outbox.clone(),
        Some(limits.reply_timeout),
        limits.pickup_timeout,
        &|| peer_closed(&watched),
    ) {
        Outcome::Reply(reply) if reply.is_empty() => {
            respond(&mut stream, write_timeout, "202 Accepted", "")
        }
        Outcome::Reply(first) if opens_stream(&first) => {
            let Some(outbox) = outbox else {
                return respond(&mut stream, write_timeout, "200 OK", &first);
            };
            let _slot = slot;
            let opened = write_within(&mut stream, write_timeout, SSE_HEAD.as_bytes())
                .and_then(|()| write_within(&mut stream, write_timeout, &sse_event(&first)));
            if opened.is_ok() {
                pump_sse(&mut stream, &outbox, limits, None);
            }
            outbox.abandon();
            cancel_ticket(handle, ticket);
            Ok(())
        }
        Outcome::Reply(reply) if initializes && reply.contains("\"result\"") => {
            match site.sessions.open(next_ticket()) {
                Some(session) => {
                    if let Some(evicted) = session.evicted {
                        crate::runtime::end_session_of(handle, evicted);
                    }
                    respond_with(
                        &mut stream,
                        write_timeout,
                        "200 OK",
                        &format!("Mcp-Session-Id: {}\r\n", session.id),
                        &reply,
                    )
                }
                None => respond(&mut stream, write_timeout, "200 OK", &reply),
            }
        }
        Outcome::Reply(reply) | Outcome::NotTaken(reply) => {
            respond(&mut stream, write_timeout, "200 OK", &reply)
        }
        Outcome::UiGone => respond(&mut stream, write_timeout, "503 Service Unavailable", "{}"),
        Outcome::TimedOut => respond(&mut stream, write_timeout, "504 Gateway Timeout", "{}"),
        // Nobody to answer.
        Outcome::ClientLeft => Ok(()),
    }
}

/// The head of a notification stream. No length: the stream ends when the
/// connection closes.
const SSE_HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\nConnection: close\r\n\r\n";

/// The answer to a request naming a session that is not live.
const SESSION_GONE: &str = "{\"error\":\"session not found; initialize again\"}";

/// One SSE event carrying a JSON-RPC message.
fn sse_event(text: &str) -> Vec<u8> {
    sse_event_with(None, text)
}

/// [`sse_event`] with an event id (resumable streams).
fn sse_event_with(id: Option<&str>, text: &str) -> Vec<u8> {
    let mut event = String::with_capacity(text.len() + 48);
    if let Some(id) = id {
        event.push_str("id: ");
        event.push_str(id);
        event.push('\n');
    }
    event.push_str("event: message\n");
    for line in text.lines() {
        event.push_str("data: ");
        event.push_str(line);
        event.push('\n');
    }
    event.push('\n');
    event.into_bytes()
}

/// A notification stream slot of one HTTP server, given back on drop.
struct StreamSlot(Arc<AtomicUsize>);

impl StreamSlot {
    fn take(streams: &Arc<AtomicUsize>, max: usize) -> Option<Self> {
        if streams.fetch_add(1, Ordering::AcqRel) >= max {
            streams.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Self(streams.clone()))
    }
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Sends what `outbox` gets as SSE events until it closes, the client
/// leaves, or a write does not finish within the write timeout (a client
/// that stopped reading). The thread sleeps on the queue; with nothing to
/// send it writes a comment line every `keep_alive`, which is also how a
/// client that left is found.
///
/// With `ids` (the `GET` stream of the 2025 versions), each event
/// is numbered and kept in the resume log before it is written.
fn pump_sse(
    stream: &mut TcpStream,
    outbox: &Outbox,
    limits: &HttpLimits,
    ids: Option<(&ResumeLog, u64)>,
) {
    loop {
        let sent = match outbox.next(limits.keep_alive) {
            Next::Message(text) => {
                let event = match ids {
                    Some((log, s)) => {
                        sse_event_with(Some(&event_id(s, log.record(s, &text))), &text)
                    }
                    None => sse_event(&text),
                };
                write_within(stream, limits.write_timeout, &event)
            }
            Next::Idle => {
                if peer_closed(stream) {
                    break;
                }
                write_within(stream, limits.write_timeout, b": keep-alive\n\n")
            }
            Next::Closed => {
                if outbox.overflowed() {
                    let _ = write_within(
                        stream,
                        limits.write_timeout,
                        b": closed: the client did not keep up; listen again\n\n",
                    );
                }
                break;
            }
        };
        if sent.is_err() {
            break;
        }
    }
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}

/// `GET /mcp` (2025-11-25 and 2025-06-18): the push channel of this server.
/// The updates of the resources subscribed with `resources/subscribe` come
/// on it as SSE events until the client leaves or the session ends.
///
/// The stream is resumable. It opens with a priming event (an id
/// and a `retry`, no data); a `GET` with `Last-Event-ID` continues the
/// stream it names, sending first the events after that id that the
/// server still holds. What was queued when the client left is kept too.
fn serve_push_channel(
    mut stream: TcpStream,
    handle: &MainHandle,
    site: &Site,
    channel: u64,
    last_event_id: Option<&str>,
) -> std::io::Result<()> {
    let limits = &site.limits;
    let Some(_slot) = StreamSlot::take(&site.streams, limits.max_streams) else {
        return respond(
            &mut stream,
            limits.write_timeout,
            "503 Service Unavailable",
            "{\"error\":\"too many streams\"}",
        );
    };
    let outbox = Arc::new(Outbox::default());
    let ticket = next_ticket();
    let (tx, rx) = mpsc::channel();
    let pickup = Pickup::default();
    if !open_push_channel(
        handle,
        channel,
        ticket,
        outbox.clone(),
        move |opened| {
            let _ = tx.send(opened);
        },
        pickup.clone(),
    ) {
        return respond(
            &mut stream,
            limits.write_timeout,
            "503 Service Unavailable",
            "{}",
        );
    }
    let opened = match rx.recv_timeout(limits.pickup_timeout) {
        Ok(opened) => opened,
        Err(_) => {
            if pickup.cancel() {
                Err("the app is not processing (in the background?)".to_owned())
            } else {
                rx.recv_timeout(limits.reply_timeout)
                    .unwrap_or_else(|_| Err("the app did not answer".to_owned()))
            }
        }
    };
    if let Err(why) = opened {
        cancel_ticket(handle, ticket);
        let body = Json::object([("error", Json::str(why))]).to_text();
        return respond(
            &mut stream,
            limits.write_timeout,
            "503 Service Unavailable",
            &body,
        );
    }
    let resumed = site.resume.open(last_event_id);
    let s = resumed.stream;
    let mut opening = SSE_HEAD.as_bytes().to_vec();
    opening.extend_from_slice(
        format!(
            "id: {}\nretry: {RETRY_MS}\ndata:\n\n",
            event_id(s, resumed.last)
        )
        .as_bytes(),
    );
    for (n, text) in &resumed.replay {
        opening.extend_from_slice(&sse_event_with(Some(&event_id(s, *n)), text));
    }
    if write_within(&mut stream, limits.write_timeout, &opening).is_ok() {
        pump_sse(&mut stream, &outbox, limits, Some((&site.resume, s)));
    }
    // What was queued and not sent is kept for the resume.
    while let Next::Message(text) = outbox.next(Duration::ZERO) {
        site.resume.record(s, &text);
    }
    outbox.abandon();
    cancel_ticket(handle, ticket);
    Ok(())
}

fn status_line(status: u16) -> String {
    match status {
        400 => "400 Bad Request",
        404 => "404 Not Found",
        _ => "500 Internal Server Error",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A UI thread that runs no posted work (Android in the background): the
    /// message gets an error with its id, and is dropped instead of running
    /// when the UI comes back.
    #[cfg(feature = "winit")]
    #[test]
    fn a_message_the_ui_never_takes_is_answered_and_cancelled() {
        let profile = iron_components::security::SecurityProfile {
            mcp_allowed: true,
            ..Default::default()
        };
        let config = crate::McpConfig::development(&profile);
        assert!(config.is_ok());
        let Ok(config) = config else { return };
        let mut app = crate::install(
            iron_host_winit::WinitApp::new("mcp", 200, 200),
            config,
            crate::AppHooks::default(),
        );
        let handle = app.main_handle();
        let call =
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"wait_for_frame"}}"#;
        let reply =
            exchange_within(&handle, call.to_owned(), None, Duration::ZERO).unwrap_or_default();
        let reply = Json::parse(&reply).unwrap_or(Json::Null);
        assert_eq!(reply.get("id").and_then(Json::as_u64), Some(7));
        assert!(reply.get("error").is_some(), "{}", reply.to_text());
        // The UI comes back: the cancelled message runs nothing.
        app.drain_pending_tasks();
        assert_eq!(crate::status().map(|s| s.calls), Some(0));
    }

    /// The request timed out, so the confirmation it was waiting on is
    /// taken off the screen, and the app's dialog is told.
    #[cfg(feature = "winit")]
    #[test]
    fn a_timed_out_request_withdraws_its_confirmation() {
        use std::cell::Cell;
        use std::rc::Rc;
        let profile = iron_components::security::SecurityProfile {
            mcp_allowed: true,
            ..Default::default()
        };
        let Ok(config) = crate::McpConfig::development(&profile) else {
            return;
        };
        let withdrawn = Rc::new(Cell::new(0));
        let seen = withdrawn.clone();
        let hooks = crate::AppHooks {
            on_confirmation_expired: Some(Rc::new(move |_| seen.set(seen.get() + 1))),
            ..Default::default()
        };
        let mut app = crate::install(
            iron_host_winit::WinitApp::new("mcp", 200, 200),
            config.with_confirmation(true),
            hooks,
        );
        let handle = app.main_handle();
        let call = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"click","arguments":{"id":2}}}"#;
        let waiter = {
            let handle = handle.clone();
            std::thread::spawn(move || {
                exchange_within(
                    &handle,
                    call.to_owned(),
                    Some(Duration::from_millis(400)),
                    Duration::from_secs(3),
                )
            })
        };
        let started = Instant::now();
        while crate::status().is_none_or(|s| s.confirmations.is_empty()) {
            app.drain_pending_tasks();
            assert!(started.elapsed() < Duration::from_secs(3), "never asked");
            std::thread::sleep(Duration::from_millis(5));
        }
        // The wait times out; the transport posts the cancel.
        assert_eq!(waiter.join().ok(), Some(None));
        let started = Instant::now();
        while crate::status().is_some_and(|s| !s.confirmations.is_empty()) {
            app.drain_pending_tasks();
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "still on screen"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(withdrawn.get(), 1);
    }

    #[test]
    fn loopback_hosts() {
        assert!(loopback_host("127.0.0.1:8080", 8080));
        assert!(loopback_host("localhost", 8080));
        assert!(!loopback_host("evil.com:8080", 8080));
        assert!(!loopback_host("127.0.0.1:9", 8080));
    }

    fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn content_length_is_digits_only_and_chunked_needs_a_length() {
        let length = |p: &[(&str, &str)]| body_length(&headers(p));
        assert_eq!(length(&[("content-length", "42")]), BodyLength::Known(42));
        assert_eq!(length(&[("content-length", "+5")]), BodyLength::Invalid);
        assert_eq!(length(&[("content-length", "-5")]), BodyLength::Invalid);
        assert_eq!(length(&[("content-length", "5 5")]), BodyLength::Invalid);
        assert_eq!(length(&[("content-length", "")]), BodyLength::Invalid);
        assert_eq!(length(&[("content-length", "0x10")]), BodyLength::Invalid);
        assert_eq!(
            length(&[("content-length", "5"), ("content-length", "6")]),
            BodyLength::Invalid
        );
        assert_eq!(
            length(&[("content-length", "5"), ("content-length", "5")]),
            BodyLength::Known(5)
        );
        assert_eq!(length(&[]), BodyLength::Missing);
        assert_eq!(
            length(&[("transfer-encoding", "chunked"), ("content-length", "5")]),
            BodyLength::Chunked
        );
    }

    #[test]
    fn a_long_line_is_skipped_as_it_arrives() {
        let mut data = Vec::new();
        data.extend_from_slice(b"ok\n");
        data.extend(std::iter::repeat_n(b'x', 5000));
        data.extend_from_slice(b"\nlast");
        let mut reader = std::io::BufReader::with_capacity(16, &data[..]);
        let mut buf = Vec::new();
        assert_eq!(
            read_line_limited(&mut reader, &mut buf, 100).ok(),
            Some(Line::Complete)
        );
        assert_eq!(buf, b"ok");
        assert_eq!(
            read_line_limited(&mut reader, &mut buf, 100).ok(),
            Some(Line::TooLong)
        );
        assert!(buf.is_empty());
        assert_eq!(
            read_line_limited(&mut reader, &mut buf, 100).ok(),
            Some(Line::Complete)
        );
        assert_eq!(buf, b"last");
        assert_eq!(
            read_line_limited(&mut reader, &mut buf, 100).ok(),
            Some(Line::Eof)
        );
    }
}
