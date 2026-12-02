//! Native panels (NSOpenPanel, NSSavePanel) and alerts (NSAlert), always
//! on the main thread. They block until the user answers, as the contract
//! requires; the caller runs on a worker.

use super::main_thread::run_on_main;
use crate::labels::{button_titles, labels_for, response_for};
use iron_platform::{
    FileDialogRequest, MessageLevel, MessageRequest, MessageResponse, PlatformError, PlatformResult,
};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSModalResponse, NSOpenPanel, NSSavePanel,
};
use objc2_foundation::{NSArray, NSLocale, NSString, NSURL};
use std::path::PathBuf;

/// `NSModalResponseOK`.
const MODAL_OK: NSModalResponse = 1;

/// What the open panel picks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choose {
    Files { multiple: bool },
    Folders { multiple: bool },
}

fn unavailable() -> PlatformError {
    PlatformError::Failed("the main thread did not run the dialog".into())
}

fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

fn path_of(url: &NSURL) -> Option<PathBuf> {
    url.path().map(|p| PathBuf::from(p.to_string()))
}

/// Title, initial folder and allowed types, common to both panels.
fn configure(panel: &NSSavePanel, request: &FileDialogRequest, extensions: &[String]) {
    if !request.title.is_empty() {
        panel.setMessage(Some(&ns(&request.title)));
    }
    if let Some(dir) = &request.directory {
        let dir = if dir.is_file() {
            dir.parent()
                .map(PathBuf::from)
                .unwrap_or_else(|| dir.clone())
        } else {
            dir.clone()
        };
        let url = NSURL::fileURLWithPath_isDirectory(&ns(&dir.to_string_lossy()), true);
        panel.setDirectoryURL(Some(&url));
    }
    if !extensions.is_empty() {
        let types: Vec<Retained<NSString>> = extensions.iter().map(|e| ns(e)).collect();
        let array = NSArray::from_retained_slice(&types);
        // `allowedContentTypes` needs UniformTypeIdentifiers (another crate);
        // the extension-based API still works and is enough here.
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&array));
    }
}

/// Open panel: files or folders, one or several. Empty = cancelled.
pub(crate) fn open(
    request: FileDialogRequest,
    extensions: Vec<String>,
    choose: Choose,
) -> PlatformResult<Vec<PathBuf>> {
    run_on_main(move |mtm: MainThreadMarker| {
        let panel = NSOpenPanel::openPanel(mtm);
        configure(&panel, &request, &extensions);
        let (files, multiple) = match choose {
            Choose::Files { multiple } => (true, multiple),
            Choose::Folders { multiple } => (false, multiple),
        };
        panel.setCanChooseFiles(files);
        panel.setCanChooseDirectories(!files);
        panel.setAllowsMultipleSelection(multiple);
        if panel.runModal() != MODAL_OK {
            return Vec::new();
        }
        panel.URLs().iter().filter_map(|u| path_of(&u)).collect()
    })
    .ok_or_else(unavailable)
}

/// Save panel; `None` = cancelled.
pub(crate) fn save(
    request: FileDialogRequest,
    extensions: Vec<String>,
) -> PlatformResult<Option<PathBuf>> {
    run_on_main(move |mtm: MainThreadMarker| {
        let panel = NSSavePanel::savePanel(mtm);
        configure(&panel, &request, &extensions);
        panel.setCanCreateDirectories(true);
        if let Some(name) = &request.file_name {
            panel.setNameFieldStringValue(&ns(name));
        }
        if panel.runModal() != MODAL_OK {
            return None;
        }
        panel.URL().and_then(|u| path_of(&u))
    })
    .ok_or_else(unavailable)
}

/// The user's preferred language (`pt-BR`...), empty when there is none.
pub(crate) fn preferred_language() -> String {
    NSLocale::preferredLanguages()
        .firstObject()
        .map(|l| l.to_string())
        .unwrap_or_default()
}

/// Alert with the request's buttons, labeled in the user's language.
pub(crate) fn message(request: MessageRequest) -> PlatformResult<MessageResponse> {
    let labels = labels_for(&preferred_language());
    run_on_main(move |mtm: MainThreadMarker| {
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&ns(if request.title.is_empty() {
            &request.text
        } else {
            &request.title
        }));
        if !request.title.is_empty() {
            alert.setInformativeText(&ns(&request.text));
        }
        alert.setAlertStyle(match request.level {
            MessageLevel::Info => NSAlertStyle::Informational,
            MessageLevel::Warning => NSAlertStyle::Warning,
            MessageLevel::Error => NSAlertStyle::Critical,
        });
        for title in button_titles(request.buttons, labels) {
            alert.addButtonWithTitle(&ns(title));
        }
        let index = alert.runModal() - NSAlertFirstButtonReturn;
        response_for(
            request.buttons,
            usize::try_from(index).unwrap_or(usize::MAX),
        )
    })
    .ok_or_else(unavailable)
}

/// Opens Finder at the folder of `path` with the item selected.
pub(crate) fn reveal(path: &std::path::Path) {
    let url = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
    let urls = NSArray::from_retained_slice(&[url]);
    objc2_app_kit::NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
}
