//! Files only their owner may open: a secret (the MCP session token) written
//! where other accounts of the machine cannot read it.
//!
//! The user's data folder lets the user, the administrators and the system
//! in, and a file created there inherits that list. A private file instead
//! gets a protected DACL with one entry, the current user with full access
//! (`D:P(A;;FA;;;<user SID>)`): nothing is inherited, as with mode 0600 on
//! Unix. The file is created with that DACL under a temporary name and moved
//! over the old one, so there is no moment when the secret sits in a file
//! with the inherited permissions, and a file somebody made wide open is
//! replaced, not reused.
use std::io::Write as _;
use std::os::windows::io::FromRawHandle as _;
use std::path::Path;

use windows_sys::Win32::Foundation::{LocalFree, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL};

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt as _;
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// The DACL every private file gets: only `sid`, full file access.
pub(crate) fn owner_only_sddl(sid: &str) -> String {
    format!("D:P(A;;FA;;;{sid})")
}

/// A security descriptor built from SDDL, freed on drop.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn from_sddl(sddl: &str) -> std::io::Result<Self> {
        let text = wide(std::ffi::OsStr::new(sddl));
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `text` is NUL-terminated UTF-16; `descriptor` receives a
        // LocalAlloc'ed descriptor owned by the returned value.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || descriptor.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the descriptor was LocalAlloc'ed by the system and is
        // freed once, here.
        unsafe { LocalFree(self.0) };
    }
}

/// Writes `bytes` to `path` (its folders are created), replacing what was
/// there, in a file only the current user may open (see the module notes).
pub fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder)?;
    }
    let sid = crate::instance::current_user_sid()
        .ok_or_else(|| std::io::Error::other("cannot read the user's SID"))?;
    let descriptor = Descriptor::from_sddl(&owner_only_sddl(&sid))?;
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = std::path::PathBuf::from(temporary);
    // A leftover of a run that died here would make CREATE_NEW fail.
    match std::fs::remove_file(&temporary) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    let name = wide(temporary.as_os_str());
    // SAFETY: `name` is NUL-terminated UTF-16 and `attributes` points to a
    // valid descriptor for the duration of the call. CREATE_NEW applies the
    // descriptor (it is ignored when a file is opened, not created).
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_WRITE,
            0,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the handle was just opened for writing and is owned by the
    // `File`, which closes it once.
    let mut file = unsafe { std::fs::File::from_raw_handle(handle) };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    // A move inside one volume keeps the file's own security descriptor.
    let moved = written.and_then(|()| std::fs::rename(&temporary, path));
    if moved.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    moved
}

/// Who may open `path`, as the SDDL text of its DACL (`D:P(A;;FA;;;S-1-5-…)`).
/// For checks and diagnostics: a private file reads exactly
/// `D:P(A;;FA;;;<user SID>)`.
pub fn file_access_sddl(path: &Path) -> std::io::Result<String> {
    let name = wide(path.as_os_str());
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `name` is NUL-terminated UTF-16; only the descriptor is asked
    // for (the other out-pointers may be null) and it is freed below.
    let status = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 || descriptor.is_null() {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    let descriptor = Descriptor(descriptor);
    let mut text: windows_sys::core::PWSTR = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: the descriptor is valid while `descriptor` lives; `text`
    // receives a LocalAlloc'ed string of `len` units, freed below.
    let ok = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor.0,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            &mut len,
        )
    };
    if ok == 0 || text.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the call wrote `len` UTF-16 units (the terminator included).
    let units = unsafe { std::slice::from_raw_parts(text, len as usize) };
    let sddl = String::from_utf16_lossy(units)
        .trim_end_matches('\0')
        .to_owned();
    // SAFETY: frees the string the call allocated, once.
    unsafe { LocalFree(text.cast()) };
    Ok(sddl)
}

/// The SDDL a private file of the current user reads, for checks.
pub fn private_file_sddl() -> Option<String> {
    crate::instance::current_user_sid().map(|sid| owner_only_sddl(&sid))
}
