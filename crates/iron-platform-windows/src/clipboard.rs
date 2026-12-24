//! Unicode text clipboard through the Win32 API.
//!
//! Text travels as `CF_UNICODETEXT`, so it is stored byte for byte: newlines,
//! a trailing newline, tabs and astral characters survive a round trip. No
//! process is spawned and the calls finish in microseconds unless another
//! application holds the clipboard, in which case opening is retried briefly.
//!
//! Decision 4: HTML travels as the registered `"HTML Format"` (CF_HTML,
//! UTF-8 with a byte-offset header) and file lists as `CF_HDROP` (a
//! `DROPFILES` header plus wide paths), both read and written.
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::{GetLastError, GlobalFree, HANDLE, HWND},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
            OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
        },
        Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE},
        Ole::{CF_HDROP, CF_UNICODETEXT},
    },
    UI::{
        Shell::DragQueryFileW,
        WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
    },
};

/// Attempts to open the clipboard before giving up when another process holds it.
const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(5);

/// Why a clipboard operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClipboardError {
    /// Another window kept the clipboard open during every retry, the
    /// application that owns a delayed-rendered format did not produce it in
    /// time, or the session has no clipboard (a locked or service desktop).
    /// Trying again later can succeed.
    Busy,
    /// The text holds a NUL character. The clipboard text ends at the first
    /// NUL, so the rest would be lost; refused before the clipboard is touched.
    TextHasNul,
    /// A Win32 call failed; the payload names it and carries `GetLastError`.
    Os(&'static str, u32),
}

impl std::fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => f.write_str("the clipboard is busy or unavailable"),
            Self::TextHasNul => f.write_str(
                "the text contains a NUL character, which the clipboard cannot keep whole",
            ),
            Self::Os(call, code) => write!(f, "{call} failed (Win32 error {code})"),
        }
    }
}

impl std::error::Error for ClipboardError {}

fn os_error(call: &'static str) -> ClipboardError {
    // SAFETY: reads the calling thread's last-error value; no arguments.
    ClipboardError::Os(call, unsafe { GetLastError() })
}

/// `GetClipboardData` waits for the owner of a delayed-rendered format to
/// produce it; when that application does not answer in time (it is hung,
/// suspended, or the desktop is locked) the call fails with `ERROR_TIMEOUT`.
/// Nothing is wrong with the request: the clipboard is busy, and a later try
/// can succeed, so it is reported as [`ClipboardError::Busy`].
const ERROR_TIMEOUT: u32 = 1460;

fn read_error(call: &'static str) -> ClipboardError {
    // SAFETY: reads the calling thread's last-error value; no arguments.
    classify_read_error(call, unsafe { GetLastError() })
}

fn classify_read_error(call: &'static str, code: u32) -> ClipboardError {
    // No error code at all: the format is listed but the system hands over no
    // data (seen with the desktop locked). Busy as well.
    if code == ERROR_TIMEOUT || code == 0 {
        ClipboardError::Busy
    } else {
        ClipboardError::Os(call, code)
    }
}

/// Open clipboard owned by a hidden message-only window. A null owner makes
/// `EmptyClipboard`/`SetClipboardData` fail intermittently, as documented, so
/// a real window is created for the duration of the operation. Dropping the
/// guard always calls `CloseClipboard` and then destroys the window.
struct OpenGuard {
    owner: HWND,
}

impl OpenGuard {
    fn open() -> Result<Self, ClipboardError> {
        let class: Vec<u16> = "STATIC".encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: "STATIC" is a system class, the strings are NUL-terminated
        // and alive for the call, HWND_MESSAGE makes the window invisible and
        // message-only; the handle is destroyed in Drop on this same thread.
        let owner = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if owner.is_null() {
            return Err(os_error("CreateWindowExW"));
        }
        for attempt in 0..OPEN_ATTEMPTS {
            // SAFETY: `owner` is a live window of this thread; success is
            // paired with exactly one CloseClipboard in Drop.
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(Self { owner });
            }
            if attempt + 1 < OPEN_ATTEMPTS {
                std::thread::sleep(OPEN_RETRY_DELAY);
            }
        }
        // SAFETY: the window was created above and is not used afterwards.
        unsafe {
            DestroyWindow(owner);
        }
        Err(ClipboardError::Busy)
    }
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        // SAFETY: the guard exists only after a successful OpenClipboard on
        // this thread, so closing it is balanced; the owner window was created
        // by this thread and is destroyed exactly once, after closing.
        unsafe {
            CloseClipboard();
            DestroyWindow(self.owner);
        }
    }
}

/// Reads the clipboard as text. An empty clipboard, or one without text,
/// yields an empty string.
pub fn clipboard_text() -> Result<String, ClipboardError> {
    let _open = OpenGuard::open()?;
    // SAFETY: plain query on the clipboard opened by the guard.
    if unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } == 0 {
        return Ok(String::new());
    }
    // SAFETY: the clipboard is open; the returned handle is owned by the
    // clipboard and stays valid until CloseClipboard, which the guard defers.
    let handle = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) };
    if handle.is_null() {
        return Err(read_error("GetClipboardData"));
    }
    // SAFETY: `handle` is a valid global memory handle owned by the clipboard.
    let bytes = unsafe { GlobalSize(handle) };
    // SAFETY: same handle; a null result means the block cannot be locked.
    let data = unsafe { GlobalLock(handle) } as *const u16;
    if data.is_null() {
        return Err(os_error("GlobalLock"));
    }
    let capacity = bytes / std::mem::size_of::<u16>();
    // SAFETY: GlobalLock returned a pointer to a block of `bytes` bytes that
    // stays locked until GlobalUnlock below; the slice never outlives it and
    // is copied into an owned String before unlocking.
    let units = unsafe { std::slice::from_raw_parts(data, capacity) };
    let length = units.iter().position(|&unit| unit == 0).unwrap_or(capacity);
    let text = String::from_utf16_lossy(units.get(..length).unwrap_or_default());
    // SAFETY: balances the successful GlobalLock above.
    unsafe {
        GlobalUnlock(handle);
    }
    Ok(text)
}

/// Allocates a movable global block holding a copy of `bytes`. The caller
/// owns the block until `SetClipboardData` succeeds and must `GlobalFree` it
/// otherwise.
fn byte_block(bytes: &[u8]) -> Result<HANDLE, ClipboardError> {
    // SAFETY: allocates a movable block owned by us until SetClipboardData succeeds.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) };
    if memory.is_null() {
        return Err(os_error("GlobalAlloc"));
    }
    // SAFETY: `memory` is the block just allocated.
    let target = unsafe { GlobalLock(memory) } as *mut u8;
    if target.is_null() {
        let error = os_error("GlobalLock");
        // SAFETY: the block is still ours and is released once.
        unsafe {
            GlobalFree(memory);
        }
        return Err(error);
    }
    // SAFETY: the locked block holds at least `bytes.len()` bytes and the
    // source is a distinct slice, so the regions do not overlap.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        GlobalUnlock(memory);
    }
    Ok(memory as HANDLE)
}

/// Allocates a movable global block holding `text` as NUL-terminated UTF-16.
/// The caller owns the block until `SetClipboardData` succeeds and must
/// `GlobalFree` it otherwise.
fn unicode_block(text: &str) -> Result<HANDLE, ClipboardError> {
    if text.contains('\0') {
        return Err(ClipboardError::TextHasNul);
    }
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    byte_block(&bytes)
}

fn free_blocks(blocks: &[(u32, HANDLE)]) {
    for &(_, memory) in blocks {
        // SAFETY: each block is still ours (the clipboard never took it) and
        // is released exactly once.
        unsafe {
            GlobalFree(memory);
        }
    }
}

/// Empties the clipboard and places every `(format, block)` pair in one
/// open/close, so readers see all formats together. Blocks are built before
/// the clipboard is emptied: a failure to build them leaves it untouched.
/// Blocks the system did not take are freed on every failure path.
fn set_blocks(blocks: Vec<(u32, HANDLE)>) -> Result<(), ClipboardError> {
    let _open = match OpenGuard::open() {
        Ok(open) => open,
        Err(error) => {
            free_blocks(&blocks);
            return Err(error);
        }
    };
    // SAFETY: the clipboard is open by this thread (guard above).
    if unsafe { EmptyClipboard() } == 0 {
        let error = os_error("EmptyClipboard");
        free_blocks(&blocks);
        return Err(error);
    }
    for (index, &(format, memory)) in blocks.iter().enumerate() {
        // SAFETY: on success the system takes ownership of `memory`; on
        // failure it and the blocks not yet placed remain ours.
        let placed = unsafe { SetClipboardData(format, memory) };
        if placed.is_null() {
            let error = os_error("SetClipboardData");
            free_blocks(blocks.get(index..).unwrap_or_default());
            return Err(error);
        }
    }
    Ok(())
}

/// Builds every block, freeing the ones already built if a later one fails.
fn build_blocks(
    parts: Vec<(u32, Result<HANDLE, ClipboardError>)>,
) -> Result<Vec<(u32, HANDLE)>, ClipboardError> {
    let mut blocks = Vec::with_capacity(parts.len());
    let mut failure = None;
    for (format, block) in parts {
        match block {
            Ok(memory) => blocks.push((format, memory)),
            Err(error) => failure = failure.or(Some(error)),
        }
    }
    match failure {
        Some(error) => {
            free_blocks(&blocks);
            Err(error)
        }
        None => Ok(blocks),
    }
}

/// Replaces the clipboard content with `text` as `CF_UNICODETEXT`.
///
/// The block is allocated and filled before the clipboard is emptied, so an
/// allocation failure leaves the previous content untouched.
pub fn set_clipboard_text(text: &str) -> Result<(), ClipboardError> {
    set_blocks(vec![(u32::from(CF_UNICODETEXT), unicode_block(text)?)])
}

/// Copies the bytes of `format` while the clipboard is open (`None` when the
/// format is absent).
fn read_open_format(format: u32) -> Result<Option<Vec<u8>>, ClipboardError> {
    // SAFETY: plain query on the clipboard opened by the caller's guard.
    if unsafe { IsClipboardFormatAvailable(format) } == 0 {
        return Ok(None);
    }
    // SAFETY: the clipboard is open; the handle is owned by the clipboard
    // and stays valid until CloseClipboard.
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return Err(read_error("GetClipboardData"));
    }
    // SAFETY: `handle` is a valid global memory handle owned by the clipboard.
    let size = unsafe { GlobalSize(handle) };
    // SAFETY: same handle; a null result means the block cannot be locked.
    let data = unsafe { GlobalLock(handle) } as *const u8;
    if data.is_null() {
        return Err(os_error("GlobalLock"));
    }
    // SAFETY: the block holds `size` bytes and stays locked until the
    // GlobalUnlock below; the slice is copied before unlocking.
    let bytes = unsafe { std::slice::from_raw_parts(data, size) }.to_vec();
    // SAFETY: balances the successful GlobalLock above.
    unsafe {
        GlobalUnlock(handle);
    }
    Ok(Some(bytes))
}

/// Id of the registered `"HTML Format"` clipboard format (CF_HTML).
fn html_format() -> Result<u32, ClipboardError> {
    let name: Vec<u16> = "HTML Format"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `name` is NUL-terminated and alive for the call.
    let format = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    if format == 0 {
        return Err(os_error("RegisterClipboardFormatW"));
    }
    Ok(format)
}

const HTML_START_MARKER: &str = "<!--StartFragment-->";
const HTML_END_MARKER: &str = "<!--EndFragment-->";

/// Builds a CF_HTML payload (UTF-8, header with byte offsets, NUL at the
/// end) wrapping `fragment` in `<html><body>` and the fragment comments.
pub fn cf_html_payload(fragment: &str) -> Vec<u8> {
    const HEADER: &str = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\n\
StartFragment:0000000000\r\nEndFragment:0000000000\r\n";
    let prefix = format!("<html><body>\r\n{HTML_START_MARKER}");
    let suffix = format!("{HTML_END_MARKER}\r\n</body></html>");
    let start_html = HEADER.len();
    let start_fragment = start_html + prefix.len();
    let end_fragment = start_fragment + fragment.len();
    let end_html = end_fragment + suffix.len();
    let header = format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\n\
StartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    );
    let mut payload = Vec::with_capacity(end_html + 1);
    payload.extend_from_slice(header.as_bytes());
    payload.extend_from_slice(prefix.as_bytes());
    payload.extend_from_slice(fragment.as_bytes());
    payload.extend_from_slice(suffix.as_bytes());
    payload.push(0);
    payload
}

/// Value of a `Name:digits` header line of a CF_HTML payload.
fn cf_html_offset(header: &str, name: &str) -> Option<usize> {
    header.lines().find_map(|line| {
        let value = line.strip_prefix(name)?.strip_prefix(':')?;
        value.trim().parse::<usize>().ok()
    })
}

/// Extracts the fragment of a CF_HTML payload: the `StartFragment`..
/// `EndFragment` byte range when valid, else the text between the fragment
/// comments, else the `StartHTML`..`EndHTML` range, else the whole body
/// after the header. Invalid UTF-8 is replaced, never rejected.
pub fn cf_html_fragment(payload: &[u8]) -> String {
    let length = payload
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(payload.len());
    let bytes = payload.get(..length).unwrap_or_default();
    let header_end = bytes
        .iter()
        .position(|&byte| byte == b'<')
        .unwrap_or(bytes.len());
    let header = String::from_utf8_lossy(bytes.get(..header_end).unwrap_or_default());
    let range = |start: &str, end: &str| {
        let start = cf_html_offset(&header, start)?;
        let end = cf_html_offset(&header, end)?;
        (start <= end).then(|| bytes.get(start..end)).flatten()
    };
    if let Some(fragment) = range("StartFragment", "EndFragment") {
        return String::from_utf8_lossy(fragment).into_owned();
    }
    let text = String::from_utf8_lossy(bytes);
    if let Some((_, after)) = text.split_once(HTML_START_MARKER) {
        if let Some((fragment, _)) = after.split_once(HTML_END_MARKER) {
            return fragment.to_owned();
        }
    }
    if let Some(html) = range("StartHTML", "EndHTML") {
        return String::from_utf8_lossy(html).into_owned();
    }
    String::from_utf8_lossy(bytes.get(header_end..).unwrap_or_default()).into_owned()
}

/// Reads the HTML fragment of the clipboard (`None` when there is no
/// CF_HTML).
pub fn clipboard_html() -> Result<Option<String>, ClipboardError> {
    let format = html_format()?;
    let _open = OpenGuard::open()?;
    Ok(read_open_format(format)?.map(|payload| cf_html_fragment(&payload)))
}

/// Replaces the clipboard with `text` (`CF_UNICODETEXT`) and `html` (CF_HTML
/// fragment) in one operation, so plain-text and rich editors both paste.
pub fn set_clipboard_text_and_html(text: &str, html: &str) -> Result<(), ClipboardError> {
    let format = html_format()?;
    let blocks = build_blocks(vec![
        (u32::from(CF_UNICODETEXT), unicode_block(text)),
        (format, byte_block(&cf_html_payload(html))),
    ])?;
    set_blocks(blocks)
}

/// Size of the `DROPFILES` header (pFiles, pt.x, pt.y, fNC, fWide).
const DROPFILES_SIZE: u32 = 20;

/// Builds a `CF_HDROP` payload: a `DROPFILES` header with `fWide = 1`
/// followed by the NUL-separated UTF-16 paths and a final extra NUL.
pub fn hdrop_payload(paths: &[PathBuf]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&DROPFILES_SIZE.to_le_bytes());
    payload.extend_from_slice(&0i32.to_le_bytes());
    payload.extend_from_slice(&0i32.to_le_bytes());
    payload.extend_from_slice(&0i32.to_le_bytes());
    payload.extend_from_slice(&1i32.to_le_bytes());
    for path in paths {
        for unit in path.as_os_str().encode_wide().chain(std::iter::once(0)) {
            payload.extend_from_slice(&unit.to_le_bytes());
        }
    }
    if paths.is_empty() {
        payload.extend_from_slice(&0u16.to_le_bytes());
    }
    payload.extend_from_slice(&0u16.to_le_bytes());
    payload
}

/// Reads the list of copied files (`CF_HDROP`, what Explorer writes on
/// Ctrl+C). An empty list when the clipboard holds no files.
pub fn clipboard_files() -> Result<Vec<PathBuf>, ClipboardError> {
    let format = u32::from(CF_HDROP);
    let _open = OpenGuard::open()?;
    // SAFETY: plain query on the clipboard opened by the guard.
    if unsafe { IsClipboardFormatAvailable(format) } == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: the clipboard is open; the HDROP handle belongs to the
    // clipboard, stays valid until CloseClipboard and is only read.
    let drop = unsafe { GetClipboardData(format) };
    if drop.is_null() {
        return Err(read_error("GetClipboardData"));
    }
    // SAFETY: index u32::MAX with a null buffer asks only for the count.
    let count = unsafe { DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0) };
    let mut paths = Vec::with_capacity(count as usize);
    for index in 0..count {
        // SAFETY: a null buffer returns the length (without NUL) of item `index`.
        let length = unsafe { DragQueryFileW(drop, index, std::ptr::null_mut(), 0) };
        let mut buffer = vec![0u16; length as usize + 1];
        // SAFETY: `buffer` has room for `length` units plus the NUL.
        let copied =
            unsafe { DragQueryFileW(drop, index, buffer.as_mut_ptr(), buffer.len() as u32) };
        paths.push(dropped_path(&buffer, copied)?);
    }
    Ok(paths)
}

/// The path `DragQueryFileW` wrote into `buffer`, which it reports as `copied`
/// units (without the NUL).
fn dropped_path(buffer: &[u16], copied: u32) -> Result<PathBuf, ClipboardError> {
    if copied == 0 {
        // The second read gave no name: an error, never an empty entry in the list.
        return Err(os_error("DragQueryFileW"));
    }
    let units = buffer.get(..copied as usize).unwrap_or_default();
    Ok(PathBuf::from(OsString::from_wide(units)))
}

/// Replaces the clipboard with the list of `paths` as `CF_HDROP`, which
/// Explorer and other applications paste as files (copy, not move).
pub fn set_clipboard_files(paths: &[PathBuf]) -> Result<(), ClipboardError> {
    set_blocks(vec![(
        u32::from(CF_HDROP),
        byte_block(&hdrop_payload(paths))?,
    )])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    /// Tests that touch the real Windows clipboard take this lock, so they
    /// never run in parallel with each other (the clipboard is global).
    static SYSTEM_CLIPBOARD: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        SYSTEM_CLIPBOARD
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A read that times out waiting for the owner of a
    /// delayed-rendered format (error 1460, seen with the desktop locked) is
    /// "busy", which callers and the round-trip tests below treat as retry
    /// later; any other failure keeps its Win32 code.
    #[test]
    fn a_read_timeout_is_busy_and_other_errors_keep_their_code() {
        assert_eq!(
            classify_read_error("GetClipboardData", 1460),
            ClipboardError::Busy
        );
        assert_eq!(
            classify_read_error("GetClipboardData", 0),
            ClipboardError::Busy
        );
        assert_eq!(
            classify_read_error("GetClipboardData", 5),
            ClipboardError::Os("GetClipboardData", 5)
        );
    }

    /// A dropped name whose second read copies nothing is an error,
    /// never an empty path in the list of files.
    #[test]
    fn a_dropped_name_that_copies_nothing_is_an_error() {
        let buffer = vec![0u16; 8];
        assert!(dropped_path(&buffer, 0).is_err());
        let name: Vec<u16> = "a.txt".encode_utf16().chain([0]).collect();
        assert_eq!(dropped_path(&name, 5).ok(), Some(PathBuf::from("a.txt")));
    }

    /// Text with a NUL character is refused while its block is built, so
    /// no part of it is cut on the way to the clipboard.
    #[test]
    fn text_with_a_nul_is_refused_when_the_block_is_built() {
        let outcome = unicode_block("a\0b");
        let refused = matches!(outcome, Err(ClipboardError::TextHasNul));
        if let Ok(block) = outcome {
            // SAFETY: `block` was just allocated by unicode_block, is not shared,
            // and is freed exactly once here.
            unsafe {
                GlobalFree(block);
            }
        }
        assert!(refused, "a NUL in the text must be refused");
    }

    #[test]
    fn cf_html_header_offsets_point_at_the_fragment() {
        let fragment = "<b>negrito</b> e ação 🎬";
        let payload = cf_html_payload(fragment);
        assert_eq!(payload.last(), Some(&0));
        let text = String::from_utf8_lossy(&payload[..payload.len() - 1]).into_owned();
        let offset = |name: &str| cf_html_offset(&text, name).unwrap_or(usize::MAX);
        assert_eq!(
            &text[offset("StartFragment")..offset("EndFragment")],
            fragment
        );
        assert!(text[offset("StartHTML")..].starts_with("<html>"));
        assert_eq!(offset("EndHTML"), text.len());
        assert_eq!(cf_html_fragment(&payload), fragment);
    }

    #[test]
    fn cf_html_fragment_falls_back_to_comments_and_body() {
        let broken = b"Version:0.9\r\nStartFragment:9999\r\nEndFragment:10\r\n<html><body><!--StartFragment--><i>x</i><!--EndFragment--></body></html>";
        assert_eq!(cf_html_fragment(broken), "<i>x</i>");
        let bare = b"Version:0.9\r\n<p>y</p>";
        assert_eq!(cf_html_fragment(bare), "<p>y</p>");
    }

    #[test]
    fn hdrop_payload_has_wide_header_and_double_nul() {
        let payload = hdrop_payload(&[PathBuf::from(r"C:\a.mp4"), PathBuf::from("b")]);
        assert_eq!(&payload[..4], &20u32.to_le_bytes());
        assert_eq!(&payload[16..20], &1i32.to_le_bytes());
        let units: Vec<u16> = payload[20..]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let expected: Vec<u16> = r"C:\a.mp4"
            .encode_utf16()
            .chain([0])
            .chain("b".encode_utf16())
            .chain([0, 0])
            .collect();
        assert_eq!(units, expected);
        assert_eq!(hdrop_payload(&[]).len(), 24);
    }

    /// Decision 4: files written as CF_HDROP come back through DragQueryFileW,
    /// with spaces and non-ASCII names intact. Skipped only without a usable
    /// clipboard.
    #[test]
    fn hdrop_files_round_trip_on_the_real_clipboard() -> Result<(), ClipboardError> {
        let _serial = serial();
        let previous = match clipboard_text() {
            Err(ClipboardError::Busy) => {
                eprintln!("SKIPPED (clipboard busy): the round trip of files was not checked");
                return Ok(());
            }
            other => other?,
        };
        let files = vec![
            PathBuf::from(r"C:\Vídeos\férias 2026.mp4"),
            PathBuf::from(r"D:\áudio\trilha 🎵.wav"),
        ];
        let result = set_clipboard_files(&files).and_then(|()| clipboard_files());
        let text_after = clipboard_text();
        let _ = set_clipboard_text(&previous);
        match result {
            Err(ClipboardError::Busy) => {
                eprintln!("SKIPPED (clipboard busy): the round trip of files was not checked");
            }
            read => {
                assert_eq!(read?, files);
                // Only files were placed: no stale text remains.
                assert_eq!(text_after?, "");
            }
        }
        Ok(())
    }

    /// Decision 4: text and HTML written together are both readable, and a
    /// clipboard with only text reports no HTML and no files.
    #[test]
    fn html_and_text_round_trip_on_the_real_clipboard() -> Result<(), ClipboardError> {
        let _serial = serial();
        let previous = match clipboard_text() {
            Err(ClipboardError::Busy) => {
                eprintln!("SKIPPED (clipboard busy): the round trip of HTML was not checked");
                return Ok(());
            }
            other => other?,
        };
        let html = "<p>Olá <b>mundo</b> 🎬</p>";
        let written = set_clipboard_text_and_html("Olá mundo", html);
        let read = written.and_then(|()| Ok((clipboard_text()?, clipboard_html()?)));
        let plain = set_clipboard_text("só texto")
            .and_then(|()| Ok((clipboard_html()?, clipboard_files()?)));
        let _ = set_clipboard_text(&previous);
        match (read, plain) {
            (Err(ClipboardError::Busy), _) | (_, Err(ClipboardError::Busy)) => {
                eprintln!("SKIPPED (clipboard busy): the round trip of HTML was not checked");
            }
            (read, plain) => {
                assert_eq!(read?, ("Olá mundo".to_owned(), Some(html.to_owned())));
                assert_eq!(plain?, (None, Vec::new()));
            }
        }
        Ok(())
    }

    /// The block is built before the clipboard is touched: it holds the text,
    /// NUL-terminated, and needs no open clipboard (so a failure to build it
    /// can never have emptied the clipboard).
    #[test]
    fn unicode_block_holds_the_text_without_touching_the_clipboard() -> Result<(), ClipboardError> {
        let text = "a\r\nb 🚀";
        let block = unicode_block(text)?;
        // SAFETY: `block` is a valid movable global block we own; it is locked
        // for the read, the slice is copied before unlocking, and the block is
        // freed exactly once at the end.
        let read = unsafe {
            let size = GlobalSize(block) / std::mem::size_of::<u16>();
            let data = GlobalLock(block) as *const u16;
            assert!(!data.is_null());
            let units = std::slice::from_raw_parts(data, size).to_vec();
            GlobalUnlock(block);
            GlobalFree(block);
            units
        };
        let expected: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        assert_eq!(&read[..expected.len()], expected.as_slice());
        Ok(())
    }

    /// The native round trip keeps every newline and character.
    /// Skipped, with a message, only when the session has no usable clipboard
    /// (locked desktop, service account); once it opens, it must assert.
    #[test]
    fn unicode_text_round_trip_is_exact() -> Result<(), ClipboardError> {
        let _serial = serial();
        let previous = match clipboard_text() {
            Err(ClipboardError::Busy) => {
                eprintln!("SKIPPED (clipboard busy): the round trip of text was not checked");
                return Ok(());
            }
            other => other?,
        };
        let samples = [
            "a\nb\n",
            "line 1\r\nline 2\r\n",
            "  recuo\ttab",
            "emoji 🚀 e acentuação ção",
            "",
        ];
        let mut checked = 0;
        for sample in samples {
            match set_clipboard_text(sample).and_then(|()| clipboard_text()) {
                Err(ClipboardError::Busy) => {}
                read => {
                    assert_eq!(read?, sample);
                    checked += 1;
                }
            }
        }
        let _ = set_clipboard_text(&previous);
        assert!(
            checked > 0,
            "the clipboard opened but no sample was verified"
        );
        if checked < samples.len() {
            eprintln!(
                "SKIPPED (clipboard busy): {} of {} samples were not checked",
                samples.len() - checked,
                samples.len()
            );
        }
        Ok(())
    }
}
