//! The single-instance channel over a named pipe.
//!
//! The first run creates `\\.\pipe\iron-instance-<id>-<user SID>-<session>`
//! with `FILE_FLAG_FIRST_PIPE_INSTANCE` (nobody else can open another
//! instance of the name), `PIPE_REJECT_REMOTE_CLIENTS` (no SMB clients) and a
//! protected DACL that grants access only to the current user's SID. Both
//! ends also check the other one: the client process of every connection
//! and the server process the client reached must belong to the same user
//! (token SID) and the same Windows session; anything else is dropped. The
//! client opens the pipe with `SECURITY_IDENTIFICATION`, so the server can
//! never impersonate it.
//!
//! Every wait has a deadline, except the idle listener (see below). All
//! pipe I/O is overlapped and goes through `run_io`, which never returns
//! while the kernel may still write into its `OVERLAPPED` or buffer. The
//! protocol is: the client connects; the primary checks the client process,
//! answers one byte (go-ahead); the client sends the message and closes; the
//! primary reads until the close, with a deadline per step, and drops a
//! client that stalls or sends too much.
//!
//! The listening thread sleeps in the kernel (`ConnectNamedPipe` overlapped,
//! waited together with a stop event) while nobody connects: no polling, no
//! wake-up at rest, and dropping the listener only sets the event.

use iron_platform::incoming_url::{
    InstanceChannel, InstanceId, InstanceListener, InstanceMessageSink, ListenOutcome,
    MAX_FORWARD_MESSAGE_BYTES,
};
use iron_platform::{PlatformError, PlatformResult};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE,
    ERROR_FILE_NOT_FOUND, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    GetNamedPipeServerProcessId, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

/// Bytes of the pipe's input buffer (a hint to the system).
const IN_BUFFER: u32 = 64 * 1024;
/// Bytes of the pipe's output buffer: the one-byte go-ahead never blocks.
const OUT_BUFFER: u32 = 512;
/// Longest single wait of a client for a busy pipe (it rechecks the deadline).
const BUSY_WAIT_MS: u32 = 1000;
/// Everything `forward` does (open, go-ahead, write) ends within this time.
const FORWARD_DEADLINE: Duration = Duration::from_secs(5);
/// The primary gives a client this long for each step (the go-ahead, then
/// the whole message); a client that stalls is dropped and the next served.
const SERVER_STEP_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a cancelled operation may take to end before its memory is
/// leaked instead of freed.
const CANCEL_GRACE_MS: u32 = 5000;
/// Failed connections in a row after which the listener gives up and warns.
const MAX_CONNECT_FAILURES: u32 = 64;
/// The byte the primary sends to say "I checked you, send the message".
const GO_BYTE: u8 = 0x06;

/// [`InstanceChannel`] over a per-user, per-session, per-app named pipe.
#[derive(Debug, Clone, Copy, Default)]
pub struct PipeInstanceChannel;

impl PipeInstanceChannel {
    /// The channel (it has no state; every call opens what it needs).
    pub fn new() -> Self {
        Self
    }

    /// `\\.\pipe\iron-instance-<id>-<user SID>-<session id>`: one name per
    /// app, user and Windows session.
    pub fn pipe_name(id: &InstanceId) -> PlatformResult<String> {
        let sid = current_user_sid()
            .ok_or_else(|| PlatformError::Failed("cannot read the user's SID".into()))?;
        let session = session_of(current_process_id())
            .ok_or_else(|| PlatformError::Failed("cannot read the session id".into()))?;
        Ok(format!(r"\\.\pipe\iron-instance-{id}-{sid}-{session}"))
    }
}

/// An owned kernel handle, closed on drop.
struct Owned(HANDLE);

// SAFETY: a kernel handle may be used and closed from any thread.
unsafe impl Send for Owned {}
// SAFETY: sharing a handle value is safe; the only calls made through a
// shared `&Owned` are thread-safe kernel calls (waiting on or setting an event).
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: the handle is owned by this value and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> u32 {
    // SAFETY: reads the calling thread's last-error value.
    unsafe { GetLastError() }
}

fn current_process_id() -> u32 {
    // SAFETY: no arguments, no failure.
    unsafe { GetCurrentProcessId() }
}

/// The Windows session of process `pid`.
fn session_of(pid: u32) -> Option<u32> {
    let mut session = 0u32;
    // SAFETY: `session` is a writable u32 for the synchronous call.
    (unsafe { ProcessIdToSessionId(pid, &mut session) } != 0).then_some(session)
}

/// The user SID (`S-1-5-21-...`) of an open access token.
fn token_sid(token: &Owned) -> Option<String> {
    let mut needed = 0u32;
    // SAFETY: size query with a null buffer; only `needed` is written.
    unsafe { GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return None;
    }
    // u64 storage keeps TOKEN_USER (pointer-aligned) aligned.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `buffer` has at least `needed` writable, aligned bytes.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    };
    if ok == 0 {
        return None;
    }
    // SAFETY: the call above filled `buffer` with a TOKEN_USER whose SID
    // points inside the same buffer, which outlives this borrow.
    let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
    let mut text: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: the SID is valid while `buffer` lives; `text` receives a
    // LocalAlloc'ed, NUL-terminated string freed below.
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) } == 0 || text.is_null() {
        return None;
    }
    let mut len = 0usize;
    // SAFETY: `text` is NUL-terminated; reading stops at the terminator.
    while unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` UTF-16 units were just read from `text`.
    let sid = String::from_utf16(unsafe { std::slice::from_raw_parts(text, len) }).ok();
    // SAFETY: frees the string ConvertSidToStringSidW allocated, once.
    unsafe { LocalFree(text.cast()) };
    sid
}

pub(crate) fn current_user_sid() -> Option<String> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo-handle of this process needs no closing; `token`
    // is written by the call and owned below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    token_sid(&Owned(token))
}

fn process_user_sid(pid: u32) -> Option<String> {
    // SAFETY: opens a query-only handle, owned below.
    let process = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if process.0.is_null() {
        return None;
    }
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: `process` is open; `token` is written by the call and owned below.
    if unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    token_sid(&Owned(token))
}

/// `true` when process `pid` runs as the current user in the current session.
fn is_same_user_and_session(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let same_session =
        session_of(pid).is_some() && session_of(pid) == session_of(current_process_id());
    same_session && process_user_sid(pid).is_some() && process_user_sid(pid) == current_user_sid()
}

/// What one overlapped operation does.
enum IoOp<'a> {
    /// `ConnectNamedPipe` on the server end.
    Connect,
    /// Read at most this many bytes.
    Read(usize),
    /// Write these bytes (copied; the caller's slice is never given to the
    /// system).
    Write(&'a [u8]),
}

/// How an overlapped operation ended. Whatever the variant, **no I/O is
/// pending any more** when [`run_io`] returns it, except the one case
/// documented on [`End::Stuck`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// Finished normally; the number of bytes moved.
    Done(usize),
    /// The deadline passed (the operation was cancelled and has ended).
    TimedOut,
    /// The stop event was set (the operation was cancelled and has ended).
    Stopped,
    /// The system reported this error.
    Failed(u32),
    /// A cancelled operation did not end within [`CANCEL_GRACE_MS`]. Its
    /// buffer and `OVERLAPPED` were leaked on purpose, so the kernel can
    /// never write into freed memory; the handle must not be used again.
    Stuck,
}

/// The memory the kernel writes into while an operation is pending. It is
/// boxed (a stable address) and owned by [`run_io`] alone.
struct Pending {
    overlapped: OVERLAPPED,
    data: Vec<u8>,
}

fn create_event() -> Option<Owned> {
    // SAFETY: no security attributes, no name; a manual-reset, initially
    // non-signalled event owned by `Owned`.
    let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    (!event.is_null()).then_some(Owned(event))
}

/// `true` when the manual-reset `event` is signalled.
fn is_set(event: &Owned) -> bool {
    // SAFETY: `event` is an open event handle; a zero timeout never blocks.
    unsafe { WaitForSingleObject(event.0, 0) == WAIT_OBJECT_0 }
}

/// Milliseconds left until `deadline`, capped below `INFINITE`; `INFINITE`
/// only for no deadline.
fn remaining_ms(deadline: Option<Instant>) -> u32 {
    match deadline {
        Some(deadline) => {
            let ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis();
            u32::try_from(ms).unwrap_or(u32::MAX - 1).min(u32::MAX - 1)
        }
        None => INFINITE,
    }
}

/// Runs one overlapped operation on `handle` (opened with
/// `FILE_FLAG_OVERLAPPED`) and returns when it completed, `deadline`
/// passed, `stop` was set or the system failed. `event` is this thread's
/// manual-reset event, reused by every call.
///
/// Invariant (the one that keeps memory safe): the `OVERLAPPED` and the
/// buffer live in a `Box` owned by this function, and the function does not
/// return, nor drop the box, while the kernel may still write into it. When
/// it stops waiting (deadline or stop) it calls `CancelIoEx` and then waits
/// for the operation to *end*: a cancelled operation may still complete
/// normally or with `ERROR_OPERATION_ABORTED`, and until the event fires the
/// memory is not ours. If that wait itself fails (it should not), the box is
/// leaked instead of freed.
///
/// `deadline: None` is only for `Connect` with a `stop` event: the idle
/// listener sleeps in the kernel (no polling) and `stop` wakes it.
fn run_io(
    handle: HANDLE,
    event: &Owned,
    stop: Option<&Owned>,
    deadline: Option<Instant>,
    op: IoOp<'_>,
) -> (End, Vec<u8>) {
    let data = match &op {
        IoOp::Connect => Vec::new(),
        IoOp::Read(len) => vec![0u8; *len],
        IoOp::Write(bytes) => bytes.to_vec(),
    };
    // SAFETY: OVERLAPPED is plain data for which all-zero is a valid value.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    overlapped.hEvent = event.0;
    let mut pending = Box::new(Pending { overlapped, data });
    let overlapped_ptr: *mut OVERLAPPED = std::ptr::addr_of_mut!(pending.overlapped);
    let len = u32::try_from(pending.data.len()).unwrap_or(u32::MAX);
    // SAFETY: `event` is an open event handle.
    unsafe { ResetEvent(event.0) };
    // SAFETY: `handle` is a pipe opened for overlapped I/O (or invalid, which
    // the call reports as an error); `overlapped_ptr` and the data pointer
    // point into `pending`, which this function keeps alive until the
    // operation has ended (see the function's invariant).
    let started = unsafe {
        match &op {
            IoOp::Connect => ConnectNamedPipe(handle, overlapped_ptr),
            IoOp::Read(_) => ReadFile(
                handle,
                pending.data.as_mut_ptr(),
                len,
                std::ptr::null_mut(),
                overlapped_ptr,
            ),
            IoOp::Write(_) => WriteFile(
                handle,
                pending.data.as_ptr(),
                len,
                std::ptr::null_mut(),
                overlapped_ptr,
            ),
        }
    };
    if started == 0 {
        match last_error() {
            ERROR_IO_PENDING => {}
            // The client connected before the call: a good connection.
            ERROR_PIPE_CONNECTED if matches!(op, IoOp::Connect) => {
                return (End::Done(0), Vec::new())
            }
            // Nothing is pending: the box can go.
            code => return (End::Failed(code), Vec::new()),
        }
        let handles = [event.0, stop.map_or(std::ptr::null_mut(), |s| s.0)];
        let count = if stop.is_some() { 2 } else { 1 };
        // SAFETY: `handles` holds `count` valid handles; an operation that
        // is still pending is only abandoned below, after cancelling it.
        let waited =
            unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, remaining_ms(deadline)) };
        let cause = match waited {
            WAIT_OBJECT_0 => None,
            w if w == WAIT_OBJECT_0 + 1 => Some(End::Stopped),
            WAIT_TIMEOUT => Some(End::TimedOut),
            _ => Some(End::Failed(last_error())),
        };
        if let Some(cause) = cause {
            // SAFETY: cancels this handle's request that uses `overlapped_ptr`;
            // it is fine if it already ended (the call then reports not-found).
            unsafe { CancelIoEx(handle, overlapped_ptr) };
            // SAFETY: `event` is an open event handle.
            let ended = unsafe { WaitForSingleObject(event.0, CANCEL_GRACE_MS) } == WAIT_OBJECT_0;
            if !ended {
                // The kernel may still own the memory: never free it.
                std::mem::forget(pending);
                return (End::Stuck, Vec::new());
            }
            let mut moved = 0u32;
            // SAFETY: the operation has ended; `moved` is writable.
            let finished = unsafe { GetOverlappedResult(handle, overlapped_ptr, &mut moved, 0) };
            if finished == 0 {
                return still_pending(pending).unwrap_or((cause, Vec::new()));
            }
            // It completed before the cancel took effect: keep the result.
            return finish(*pending, moved);
        }
    }
    let mut moved = 0u32;
    // SAFETY: the operation has ended; `moved` is writable.
    if unsafe { GetOverlappedResult(handle, overlapped_ptr, &mut moved, 0) } == 0 {
        let code = last_error();
        return still_pending(pending).unwrap_or((End::Failed(code), Vec::new()));
    }
    finish(*pending, moved)
}

/// Called right after `GetOverlappedResult` failed. When the failure is
/// `ERROR_IO_INCOMPLETE` the operation has **not** ended: the event fired
/// for another reason (an earlier [`End::Stuck`] operation that shares it
/// completing late). The kernel still owns the memory, so the box is leaked
/// and the answer is [`End::Stuck`]. Any other failure means the operation
/// ended: `None`, and the box is freed.
fn still_pending(pending: Box<Pending>) -> Option<(End, Vec<u8>)> {
    if last_error() == ERROR_IO_INCOMPLETE {
        std::mem::forget(pending);
        return Some((End::Stuck, Vec::new()));
    }
    None
}

/// The finished operation's result; `pending` is dropped here, after the
/// operation has ended.
fn finish(mut pending: Pending, moved: u32) -> (End, Vec<u8>) {
    let moved = moved as usize;
    pending.data.truncate(moved);
    (End::Done(moved), std::mem::take(&mut pending.data))
}

/// Opens the client end of `name` for reading and writing, waiting for a
/// busy pipe until `deadline`; `Ok(None)` when no pipe has that name.
fn open_client(name: &[u16], deadline: Instant) -> PlatformResult<Option<Owned>> {
    loop {
        // SAFETY: `name` is NUL-terminated UTF-16; no security attributes or
        // template; the returned handle is owned by `Owned`.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                std::ptr::null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            return Ok(Some(Owned(handle)));
        }
        match last_error() {
            ERROR_FILE_NOT_FOUND => return Ok(None),
            // The primary is serving another run: wait for its turn.
            ERROR_PIPE_BUSY => {
                let left = remaining_ms(Some(deadline));
                if left == 0 {
                    return Err(PlatformError::Failed(
                        "the instance pipe stayed busy until the deadline".into(),
                    ));
                }
                // SAFETY: `name` is NUL-terminated UTF-16.
                let waited = unsafe { WaitNamedPipeW(name.as_ptr(), left.min(BUSY_WAIT_MS)) };
                if waited == 0 {
                    // It returned at once (no wait happened): do not spin.
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            code => {
                return Err(PlatformError::Failed(format!(
                    "opening the instance pipe failed: {code}"
                )))
            }
        }
    }
}

/// Writes all of `bytes` before `deadline`.
fn write_all(
    handle: &Owned,
    event: &Owned,
    mut bytes: &[u8],
    deadline: Instant,
) -> PlatformResult<()> {
    while !bytes.is_empty() {
        match run_io(handle.0, event, None, Some(deadline), IoOp::Write(bytes)).0 {
            End::Done(written) if written > 0 => {
                bytes = bytes.get(written..).unwrap_or_default();
            }
            End::TimedOut => {
                return Err(PlatformError::Failed(
                    "writing to the instance pipe timed out".into(),
                ))
            }
            _ => {
                return Err(PlatformError::Failed(
                    "writing to the instance pipe failed".into(),
                ))
            }
        }
    }
    Ok(())
}

/// What the server read from one client.
enum Message {
    /// Everything the client sent, up to its close.
    Complete(Vec<u8>),
    /// More than [`MAX_FORWARD_MESSAGE_BYTES`]: dropped.
    TooLong,
    /// Deadline, stop or error before the client closed: dropped.
    Incomplete,
}

/// Reads until the client closes, within `deadline`.
fn read_message(pipe: &Owned, event: &Owned, stop: &Owned, deadline: Instant) -> Message {
    let mut out = Vec::new();
    loop {
        let (end, chunk) = run_io(
            pipe.0,
            event,
            Some(stop),
            Some(deadline),
            IoOp::Read(16 * 1024),
        );
        match end {
            End::Done(0) => return Message::Complete(out),
            End::Done(_) => {
                out.extend_from_slice(&chunk);
                if out.len() > MAX_FORWARD_MESSAGE_BYTES {
                    return Message::TooLong;
                }
            }
            End::Failed(code) if code == ERROR_BROKEN_PIPE => return Message::Complete(out),
            _ => return Message::Incomplete,
        }
    }
}

/// Keeps the listening thread; dropping it stops the thread and frees the name.
struct PipeGuard {
    stop: Arc<Owned>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for PipeGuard {
    fn drop(&mut self) {
        // The thread sleeps in `run_io` on this event too: setting it wakes
        // the thread at once, however busy the pipe is. No client is opened,
        // nothing waits for a deadline. The thread cancels what is pending,
        // waits for it to end, closes the pipe and returns.
        // SAFETY: `stop` is an open event handle.
        unsafe { SetEvent(self.stop.0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Why [`serve`] returned.
#[derive(Debug, PartialEq, Eq)]
enum ServeEnd {
    /// The guard asked it to stop.
    Stopped,
    /// More than [`MAX_CONNECT_FAILURES`] connections failed in a row; a
    /// warning was already issued.
    GaveUp,
}

/// How many times a serving thread gave up (test observation point).
#[cfg(test)]
static SERVE_WARNINGS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The listener cannot recover: tell the app's log, once. Dropping the pipe
/// right after frees the name, so the next run becomes the primary instead
/// of handing URLs to a pipe nobody serves.
fn warn_gave_up(code: u32) {
    #[cfg(test)]
    SERVE_WARNINGS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    eprintln!(
        "iron-platform-windows: the single-instance pipe stopped listening after \
         {MAX_CONNECT_FAILURES} failed connections (last error {code}); URLs opened by later \
         runs will not reach this run"
    );
}

/// Serves one connected client: checks who it is, tells it to go ahead and
/// reads its message, every step with a deadline.
fn serve_client(pipe: &Owned, event: &Owned, stop: &Owned, sink: &InstanceMessageSink) {
    let mut pid = 0u32;
    // SAFETY: `pid` is a writable u32; `pipe` is connected.
    let known = unsafe { GetNamedPipeClientProcessId(pipe.0, &mut pid) } != 0;
    if !(known && is_same_user_and_session(pid)) {
        return;
    }
    // The client is alive and waiting for this byte, so the check above ran
    // on a live process; only now does it send the message.
    let go = Instant::now() + SERVER_STEP_TIMEOUT;
    if !matches!(
        run_io(pipe.0, event, Some(stop), Some(go), IoOp::Write(&[GO_BYTE])).0,
        End::Done(1)
    ) {
        return;
    }
    let deadline = Instant::now() + SERVER_STEP_TIMEOUT;
    if let Message::Complete(message) = read_message(pipe, event, stop, deadline) {
        sink(message);
    }
}

fn serve(pipe: Owned, stop: Arc<Owned>, sink: InstanceMessageSink) -> ServeEnd {
    let Some(event) = create_event() else {
        warn_gave_up(last_error());
        return ServeEnd::GaveUp;
    };
    let mut failures = 0u32;
    while !is_set(&stop) {
        // The one wait without a deadline: an idle listener sleeps in the
        // kernel until a client connects or `stop` is set.
        let (end, _) = run_io(pipe.0, &event, Some(&stop), None, IoOp::Connect);
        match end {
            End::Done(_) => {
                failures = 0;
                serve_client(&pipe, &event, &stop, &sink);
            }
            End::Stopped => break,
            End::Stuck => {
                warn_gave_up(0);
                return ServeEnd::GaveUp;
            }
            End::Failed(code) => {
                failures += 1;
                if failures > MAX_CONNECT_FAILURES {
                    warn_gave_up(code);
                    return ServeEnd::GaveUp;
                }
            }
            End::TimedOut => {}
        }
        // SAFETY: `pipe` is an open pipe handle. A connect that got stuck
        // returned above; an operation stuck inside `serve_client` keeps its
        // own leaked memory, so disconnecting cannot free anything in use.
        // Ends this client's connection; the instance waits for the next.
        unsafe { DisconnectNamedPipe(pipe.0) };
    }
    ServeEnd::Stopped
}

impl InstanceChannel for PipeInstanceChannel {
    fn forward(&self, id: &InstanceId, message: &[u8]) -> PlatformResult<bool> {
        if message.len() > MAX_FORWARD_MESSAGE_BYTES {
            return Err(PlatformError::InvalidInput("message too long".into()));
        }
        let name = wide(&Self::pipe_name(id)?);
        let deadline = Instant::now() + FORWARD_DEADLINE;
        let Some(client) = open_client(&name, deadline)? else {
            return Ok(false);
        };
        let mut server = 0u32;
        // SAFETY: `server` is a writable u32; `client` is an open pipe handle.
        let known = unsafe { GetNamedPipeServerProcessId(client.0, &mut server) } != 0;
        if !known || !is_same_user_and_session(server) {
            return Err(PlatformError::Failed(
                "the instance pipe belongs to another user or session".into(),
            ));
        }
        // The user just started this run, so it may hand the foreground to
        // the primary, which comes to the front with the URL.
        // SAFETY: plain call with a process id.
        unsafe { AllowSetForegroundWindow(server) };
        let event =
            create_event().ok_or_else(|| PlatformError::Failed("cannot create an event".into()))?;
        // The primary answers one byte once it has checked this process;
        // sending before that would race with this run's exit.
        let (end, answer) = run_io(client.0, &event, None, Some(deadline), IoOp::Read(1));
        match end {
            End::Done(1) if answer.first() == Some(&GO_BYTE) => {}
            End::TimedOut => {
                return Err(PlatformError::Failed(
                    "the instance pipe did not answer in time".into(),
                ))
            }
            _ => {
                return Err(PlatformError::Failed(
                    "the instance pipe closed before answering".into(),
                ))
            }
        }
        write_all(&client, &event, message, deadline)?;
        // Closing the handle ends the message; the primary has already
        // checked this process, so this run may exit at once.
        Ok(true)
    }

    fn listen(&self, id: &InstanceId, sink: InstanceMessageSink) -> PlatformResult<ListenOutcome> {
        let sid = current_user_sid()
            .ok_or_else(|| PlatformError::Failed("cannot read the user's SID".into()))?;
        let name = wide(&Self::pipe_name(id)?);
        // Protected DACL: only this user, generic all.
        let sddl = wide(&format!("D:P(A;;GA;;;{sid})"));
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated UTF-16; `descriptor` receives a
        // LocalAlloc'ed descriptor freed below.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(PlatformError::Failed(format!(
                "building the pipe's security descriptor failed: {}",
                last_error()
            )));
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        // SAFETY: `name` is NUL-terminated UTF-16 and `attributes` points to
        // a valid descriptor for the duration of the call.
        let pipe = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                OUT_BUFFER,
                IN_BUFFER,
                0,
                &attributes,
            )
        };
        let error = last_error();
        // SAFETY: frees the descriptor allocated above, once; the pipe keeps
        // its own copy.
        unsafe { LocalFree(descriptor) };
        if pipe == INVALID_HANDLE_VALUE {
            return match error {
                ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY => Ok(ListenOutcome::AlreadyRunning),
                code => Err(PlatformError::Failed(format!(
                    "creating the instance pipe failed: {code}"
                ))),
            };
        }
        let pipe = Owned(pipe);
        let stop = Arc::new(
            create_event().ok_or_else(|| PlatformError::Failed("cannot create an event".into()))?,
        );
        let thread = {
            let stop = stop.clone();
            iron_engine_runtime::conductor::spawn_dedicated("iron-instance-pipe", move || {
                serve(pipe, stop, sink);
            })
            .map_err(|error| PlatformError::Failed(error.to_string()))?
        };
        Ok(ListenOutcome::Listening(InstanceListener::new(PipeGuard {
            stop,
            thread: Some(thread),
        })))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    /// After 64 failed connections `serve` must warn instead of stopping
    /// silently. An invalid handle makes every connect fail.
    #[test]
    fn serve_warns_after_64_failures() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let stop = Arc::new(create_event().unwrap());
            let sink: InstanceMessageSink = Arc::new(|_| {});
            let before = SERVE_WARNINGS.load(Ordering::SeqCst);
            let end = serve(Owned(INVALID_HANDLE_VALUE), stop, sink);
            let _ = tx.send((end, SERVE_WARNINGS.load(Ordering::SeqCst) - before));
        });
        let (end, warned) = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("serve must return after repeated failures");
        assert_eq!(end, ServeEnd::GaveUp);
        assert_eq!(warned, 1, "serve stopped without a warning");
    }
}
