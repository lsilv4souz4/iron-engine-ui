//! Native dialogs: NSOpenPanel, NSSavePanel and NSAlert on the main
//! thread, and "show in Finder" through NSWorkspace. The request texts
//! go to the panels' properties, never to code.

use crate::MacPlatform;
use iron_platform::{
    FileDialogRequest, MessageRequest, MessageResponse, NativeDialogs, PickRequest, PickTarget,
    PlatformError, PlatformResult,
};
use std::path::{Path, PathBuf};

/// Filter extensions (`"*.json;*.png"` -> `json`, `png`), by the shared rule
/// of [`iron_platform::allowed_extensions`]: the panel has no file-type list,
/// so an "All files" choice (`*` / `*.*`) means no filter (empty).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn extensions(filters: &[(String, String)]) -> Vec<String> {
    iron_platform::allowed_extensions(filters).unwrap_or_default()
}

/// Absolute path: a relative one becomes relative to the current directory.
fn absolute(path: &Path) -> PlatformResult<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(PlatformError::InvalidInput("empty path".into()));
    }
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|dir| dir.join(path))
            .map_err(|e| PlatformError::Failed(e.to_string()))
    }
}

#[cfg(not(target_os = "macos"))]
fn unsupported<T>(feature: &'static str) -> PlatformResult<T> {
    Err(PlatformError::unsupported(feature, "macos"))
}

impl NativeDialogs for MacPlatform {
    fn dialogs_platform(&self) -> &'static str {
        "macos"
    }

    fn open_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        #[cfg(target_os = "macos")]
        {
            crate::native::panels::open(
                request.clone(),
                extensions(&request.filters),
                crate::native::panels::Choose::Files { multiple: false },
            )
            .map(|paths| paths.into_iter().next())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = request;
            unsupported("open file dialog")
        }
    }

    fn save_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        #[cfg(target_os = "macos")]
        {
            crate::native::panels::save(request.clone(), extensions(&request.filters))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = request;
            unsupported("save file dialog")
        }
    }

    fn message(&self, request: &MessageRequest) -> PlatformResult<MessageResponse> {
        #[cfg(target_os = "macos")]
        {
            crate::native::panels::message(request.clone())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = request;
            unsupported("message dialog")
        }
    }

    fn pick(&self, request: &PickRequest) -> PlatformResult<Vec<PathBuf>> {
        #[cfg(target_os = "macos")]
        {
            use crate::native::panels::Choose;
            let choose = match request.target {
                PickTarget::Files => Choose::Files {
                    multiple: request.multiple,
                },
                PickTarget::Folders => Choose::Folders {
                    multiple: request.multiple,
                },
            };
            crate::native::panels::open(
                request.dialog.clone(),
                extensions(&request.dialog.filters),
                choose,
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (request, PickTarget::Files);
            unsupported("file or folder picker")
        }
    }

    fn reveal_in_file_manager(&self, path: &Path) -> PlatformResult<()> {
        let path = absolute(path)?;
        #[cfg(target_os = "macos")]
        {
            crate::native::panels::reveal(&path);
            Ok(())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = path;
            unsupported("reveal in file manager")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filters(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(label, pattern)| (label.to_string(), pattern.to_string()))
            .collect()
    }

    #[test]
    fn filters_become_unique_extensions_and_wildcards_drop_them() {
        assert_eq!(
            extensions(&filters(&[("Imagens", "*.png; *.jpg"), ("PNG", "*.png")])),
            vec!["png", "jpg"]
        );
        assert!(extensions(&filters(&[("Imagens", "*.png"), ("Todos", "*.*")])).is_empty());
    }

    #[test]
    fn empty_path_is_rejected_before_reaching_finder() {
        assert!(matches!(
            MacPlatform.reveal_in_file_manager(Path::new("")),
            Err(PlatformError::InvalidInput(_))
        ));
    }

    #[test]
    fn relative_paths_become_absolute() {
        let resolved = absolute(Path::new("a/b.txt"));
        assert!(resolved.is_ok_and(|p| p.is_absolute() && p.ends_with("a/b.txt")));
    }
}
