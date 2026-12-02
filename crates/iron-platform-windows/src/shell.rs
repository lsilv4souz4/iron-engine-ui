//! Hands an already validated URL to the default handler (SRV-01).
//!
//! The caller is responsible for the scheme allow-list; this function only
//! wraps `ShellExecuteW` so no `rundll32` process is spawned.
use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opens `url` with the "open" verb. Returns the ShellExecute code on failure.
pub fn shell_open_url(url: &str) -> Result<(), i32> {
    let verb = wide("open");
    let file = wide(url);
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the
    // synchronous call; null owner, parameters and directory are permitted.
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    // ShellExecuteW reports success with a value greater than 32.
    if code > 32 {
        Ok(())
    } else {
        Err(code as i32)
    }
}
