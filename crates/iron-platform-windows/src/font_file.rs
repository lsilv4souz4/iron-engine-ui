//! The files of Windows' own fonts, mapped instead of copied: the pages are
//! shared with the other programs that use them, and only the parts read come
//! from the disk.
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Component, Path, PathBuf};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS,
    PAGE_READONLY,
};
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;

/// A font file mapped for reading; unmapped when dropped.
pub struct MappedFont {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

// SAFETY: the view is read-only memory that any thread may read, and it is
// unmapped once, by the last owner.
unsafe impl Send for MappedFont {}
// SAFETY: as above.
unsafe impl Sync for MappedFont {}

impl AsRef<[u8]> for MappedFont {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: the view has `len` readable bytes until the drop. Nobody
        // changes them: only administrators write in the folder, and Windows
        // refuses to truncate a file that is mapped.
        unsafe { std::slice::from_raw_parts(self.view.Value.cast(), self.len) }
    }
}

impl Drop for MappedFont {
    fn drop(&mut self) {
        // SAFETY: the view came from MapViewOfFile and is unmapped once.
        unsafe { UnmapViewOfFile(self.view) };
    }
}

impl std::fmt::Debug for MappedFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MappedFont({} bytes)", self.len)
    }
}

/// `C:\Windows\Fonts`.
fn system_folder() -> Option<PathBuf> {
    let mut path = [0u16; 260];
    // SAFETY: the buffer and its size match.
    let len = unsafe { GetSystemWindowsDirectoryW(path.as_mut_ptr(), path.len() as u32) };
    let path = path.get(..len as usize).filter(|p| !p.is_empty())?;
    Some(PathBuf::from(std::ffi::OsString::from_wide(path)).join("Fonts"))
}

/// Maps `path` when it is a font of Windows itself. Others give `None` and are
/// copied: a font the user installed (in their own folder) could not be
/// removed while an app had it mapped.
pub fn map_system_font(path: &Path) -> Option<MappedFont> {
    if path.components().any(|part| part == Component::ParentDir)
        || !path
            .parent()?
            .as_os_str()
            .eq_ignore_ascii_case(system_folder()?.as_os_str())
    {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if len == 0 {
        return None;
    }
    // SAFETY: the file is open; the size 0 means the whole file, and the null
    // pointers are the documented defaults.
    let mapping = unsafe {
        CreateFileMappingW(
            file.as_raw_handle().cast(),
            std::ptr::null(),
            PAGE_READONLY,
            0,
            0,
            std::ptr::null(),
        )
    };
    if mapping.is_null() {
        return None;
    }
    // SAFETY: a live mapping, whole; the view keeps it alive by itself, so the
    // handle is closed here, once.
    let view = unsafe {
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        CloseHandle(mapping);
        view
    };
    (!view.Value.is_null()).then_some(MappedFont { view, len })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_of_windows_is_mapped_whole_and_others_are_declined() -> std::io::Result<()> {
        let Some(folder) = system_folder() else {
            return Err(std::io::Error::other("no Windows folder"));
        };
        let font = folder.join("segoeui.ttf");
        let mapped = map_system_font(&font).ok_or(std::io::ErrorKind::NotFound)?;
        assert_eq!(mapped.as_ref(), std::fs::read(&font)?);

        let copy = std::env::temp_dir().join(format!("iron-font-{}.ttf", std::process::id()));
        std::fs::copy(&font, &copy)?;
        assert!(map_system_font(&copy).is_none(), "not a font of Windows");
        std::fs::remove_file(&copy)?;
        assert!(map_system_font(&folder.join("../Fonts/segoeui.ttf")).is_none());
        assert!(map_system_font(&folder.join("does-not-exist.ttf")).is_none());
        Ok(())
    }
}
