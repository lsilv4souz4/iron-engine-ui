//! File dialogs through the portal (`org.freedesktop.portal.FileChooser`,
//! via `zbus`, waiting for the `Request.Response` signal); without a portal, `zenity`
//! (GTK) or `kdialog` (KDE). Messages always go through `zenity`/`kdialog`: the
//! portal has no message box. "Show in folder" via
//! `org.freedesktop.FileManager1` (`gdbus`) with `xdg-open` on the folder as
//! the fallback.
//!
//! The request texts always go in a single process argument, in the form
//! `--option=value` (or after `--`), never concatenated into a shell
//! command nor read as another option. `zenity` receives `--no-markup`, so
//! Pango markup in the text appears literally.

use crate::dbus;
use crate::portal::{path_bytes, paths_from_response, ChooserOutcome, ChooserRequest};
use crate::system::{env, on_path, run, run_within, DIALOG_TIMEOUT};
use crate::LinuxPlatform;
use iron_platform::{
    FileDialogRequest, MessageButtons, MessageLevel, MessageRequest, MessageResponse,
    NativeDialogs, PickRequest, PickTarget, PlatformError, PlatformResult,
};
use std::path::{Path, PathBuf};

/// Dialog tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogTool {
    Zenity,
    Kdialog,
}

/// Kind of file dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Open { multiple: bool },
    Folder { multiple: bool },
    Save,
}

/// `kdialog` on KDE when installed; otherwise `zenity`; otherwise `kdialog` outside KDE.
pub(crate) fn choose(desktop: &str, has: &dyn Fn(&str) -> bool) -> Option<DialogTool> {
    let kde = desktop
        .split(':')
        .any(|name| name.eq_ignore_ascii_case("KDE"));
    if kde && has("kdialog") {
        Some(DialogTool::Kdialog)
    } else if has("zenity") {
        Some(DialogTool::Zenity)
    } else if has("kdialog") {
        Some(DialogTool::Kdialog)
    } else {
        None
    }
}

fn current_tool() -> PlatformResult<DialogTool> {
    let desktop = env("XDG_CURRENT_DESKTOP")
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    choose(&desktop, &on_path)
        .ok_or_else(|| PlatformError::unsupported("dialogs without zenity or kdialog", "linux"))
}

/// Filter patterns by label, by the shared rule of
/// [`iron_platform::normalize_file_filters`]: `*` / `*.*` is one more
/// "All files" choice. The labels lose `|`, parentheses and line breaks,
/// which separate fields in the tools.
pub(crate) fn filter_patterns(filters: &[(String, String)]) -> Vec<(String, Vec<String>)> {
    iron_platform::normalize_file_filters(filters)
        .into_iter()
        .map(|filter| {
            let label: String = filter
                .label
                .chars()
                .map(|c| if "|()\n\r".contains(c) { ' ' } else { c })
                .collect();
            (label.trim().to_owned(), filter.patterns)
        })
        .collect()
}

/// Absolute initial path (folder and suggested name). An absolute path starts with
/// `/`, so it is never read as an option.
fn start_path(request: &FileDialogRequest, cwd: &Path) -> String {
    let mut text = start_dir(request, cwd).to_string_lossy().into_owned();
    if !text.ends_with('/') {
        text.push('/');
    }
    if let Some(name) = suggested_name(request) {
        text.push_str(&name);
    }
    text
}

/// Absolute initial folder.
fn start_dir(request: &FileDialogRequest, cwd: &Path) -> PathBuf {
    match request.directory.as_deref() {
        Some(dir) if dir.is_absolute() => dir.to_path_buf(),
        Some(dir) => cwd.join(dir),
        None => cwd.to_path_buf(),
    }
}

/// Suggested name, last component only: it does not choose another folder.
fn suggested_name(request: &FileDialogRequest) -> Option<String> {
    let name = request.file_name.as_deref()?;
    Path::new(name)
        .file_name()
        .map(|base| base.to_string_lossy().into_owned())
}

/// Request to the portal picker (`OpenFile`/`SaveFile`). The filters become
/// glob patterns (`0`); folders take no filter.
pub(crate) fn chooser_request(
    kind: FileKind,
    request: &FileDialogRequest,
    cwd: &Path,
) -> ChooserRequest {
    let mut folder = path_bytes(&start_dir(request, cwd));
    folder.push(0);
    let (multiple, directory) = match kind {
        FileKind::Open { multiple } => (multiple, false),
        FileKind::Folder { multiple } => (multiple, true),
        FileKind::Save => (false, false),
    };
    let filters = if directory {
        Vec::new()
    } else {
        filter_patterns(&request.filters)
            .into_iter()
            .map(|(label, patterns)| (label, patterns.into_iter().map(|p| (0, p)).collect()))
            .collect()
    };
    ChooserRequest {
        save: kind == FileKind::Save,
        title: request.title.clone(),
        multiple,
        directory,
        folder,
        name: suggested_name(request),
        filters,
    }
}

/// `zenity` arguments for a file dialog.
pub(crate) fn zenity_file_args(
    kind: FileKind,
    request: &FileDialogRequest,
    cwd: &Path,
) -> Vec<String> {
    let mut args = vec![
        "--file-selection".to_owned(),
        format!("--title={}", request.title),
        format!("--filename={}", start_path(request, cwd)),
        "--separator=\n".to_owned(),
    ];
    match kind {
        FileKind::Open { multiple } | FileKind::Folder { multiple } => {
            if matches!(kind, FileKind::Folder { .. }) {
                args.push("--directory".into());
            }
            if multiple {
                args.push("--multiple".into());
            }
        }
        FileKind::Save => args.push("--save".into()),
    }
    if !matches!(kind, FileKind::Folder { .. }) {
        for (label, patterns) in filter_patterns(&request.filters) {
            args.push(format!("--file-filter={label} | {}", patterns.join(" ")));
        }
    }
    args
}

/// `kdialog` arguments for a file dialog.
pub(crate) fn kdialog_file_args(
    kind: FileKind,
    request: &FileDialogRequest,
    cwd: &Path,
) -> Vec<String> {
    let start = start_path(request, cwd);
    let mut args = vec![format!("--title={}", request.title)];
    match kind {
        FileKind::Open { multiple } => {
            if multiple {
                args.extend(["--multiple".to_owned(), "--separate-output".to_owned()]);
            }
            args.push(format!("--getopenfilename={start}"));
        }
        FileKind::Save => args.push(format!("--getsavefilename={start}")),
        // `kdialog` picks one folder at a time.
        FileKind::Folder { .. } => args.push(format!("--getexistingdirectory={start}")),
    }
    let filters = filter_patterns(&request.filters);
    if !matches!(kind, FileKind::Folder { .. }) && !filters.is_empty() {
        let text: Vec<String> = filters
            .iter()
            .map(|(label, patterns)| format!("{label} ({})", patterns.join(" ")))
            .collect();
        args.push("--".into());
        args.push(text.join("\n"));
    }
    args
}

/// Printed paths, one per line. Code 1 is cancellation (empty list);
/// other non-zero codes are a failure.
pub(crate) fn parse_paths(code: Option<i32>, stdout: &str) -> PlatformResult<Vec<PathBuf>> {
    match code {
        Some(0) => Ok(stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect()),
        Some(1) => Ok(Vec::new()),
        _ => Err(PlatformError::Failed(
            "the file dialog ended with an error".into(),
        )),
    }
}

/// `zenity` arguments for a message.
pub(crate) fn zenity_message_args(request: &MessageRequest) -> Vec<String> {
    let mut args = match request.buttons {
        MessageButtons::Ok => vec![match request.level {
            MessageLevel::Info => "--info",
            MessageLevel::Warning => "--warning",
            MessageLevel::Error => "--error",
        }
        .to_owned()],
        MessageButtons::OkCancel => vec![
            "--question".to_owned(),
            "--ok-label=OK".to_owned(),
            "--cancel-label=Cancel".to_owned(),
        ],
        MessageButtons::YesNo => vec![
            "--question".to_owned(),
            "--ok-label=Yes".to_owned(),
            "--cancel-label=No".to_owned(),
        ],
    };
    args.extend([
        "--no-markup".to_owned(),
        format!("--title={}", request.title),
        format!("--text={}", request.text),
    ]);
    args
}

/// `kdialog` arguments for a message.
pub(crate) fn kdialog_message_args(request: &MessageRequest) -> Vec<String> {
    let warning = !matches!(request.level, MessageLevel::Info);
    let text = &request.text;
    let mut args = vec![format!("--title={}", request.title)];
    match request.buttons {
        MessageButtons::Ok => args.push(match request.level {
            MessageLevel::Info => format!("--msgbox={text}"),
            MessageLevel::Warning => format!("--sorry={text}"),
            MessageLevel::Error => format!("--error={text}"),
        }),
        MessageButtons::OkCancel => args.extend([
            if warning {
                format!("--warningyesno={text}")
            } else {
                format!("--yesno={text}")
            },
            "--yes-label=OK".to_owned(),
            "--no-label=Cancel".to_owned(),
        ]),
        MessageButtons::YesNo => args.push(if warning {
            format!("--warningyesno={text}")
        } else {
            format!("--yesno={text}")
        }),
    }
    args
}

/// Chosen button, from the exit code (0 confirms, 1 declines).
pub(crate) fn parse_response(
    buttons: MessageButtons,
    code: Option<i32>,
) -> PlatformResult<MessageResponse> {
    match (buttons, code) {
        (MessageButtons::Ok, Some(0 | 1)) => Ok(MessageResponse::Ok),
        (MessageButtons::OkCancel, Some(0)) => Ok(MessageResponse::Ok),
        (MessageButtons::OkCancel, Some(1)) => Ok(MessageResponse::Cancel),
        (MessageButtons::YesNo, Some(0)) => Ok(MessageResponse::Yes),
        (MessageButtons::YesNo, Some(1)) => Ok(MessageResponse::No),
        _ => Err(PlatformError::Failed(
            "the dialog ended with an error".into(),
        )),
    }
}

/// `file://` URI with everything outside `[A-Za-z0-9-._~/]` as `%XX`: the result
/// fits inside GVariant single quotes without escaping.
pub(crate) fn file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// `gdbus` arguments for `FileManager1.ShowItems`.
pub(crate) fn show_items_args(uri: &str) -> Vec<String> {
    [
        "call",
        "--session",
        "--timeout",
        "5",
        "--dest",
        "org.freedesktop.FileManager1",
        "--object-path",
        "/org/freedesktop/FileManager1",
        "--method",
        "org.freedesktop.FileManager1.ShowItems",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain([format!("['{uri}']"), String::new()])
    .collect()
}

fn current_dir() -> PlatformResult<PathBuf> {
    std::env::current_dir().map_err(|e| PlatformError::Failed(e.to_string()))
}

fn run_owned(program: &str, args: &[String]) -> PlatformResult<crate::system::Finished> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run(program, &args)
}

/// A dialog tool (`zenity`, `kdialog`) waits for the user: long deadline.
fn run_dialog(program: &str, args: &[String]) -> PlatformResult<crate::system::Finished> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    run_within(program, &args, DIALOG_TIMEOUT)
}

fn file_dialog(kind: FileKind, request: &FileDialogRequest) -> PlatformResult<Vec<PathBuf>> {
    let cwd = current_dir()?;
    match dbus::file_chooser(&chooser_request(kind, request, &cwd)) {
        ChooserOutcome::Answered(code, uris) => return paths_from_response(code, &uris),
        ChooserOutcome::Broken(why) => return Err(PlatformError::Failed(why)),
        ChooserOutcome::Unavailable => {}
    }
    let tool = current_tool()?;
    let done = match tool {
        DialogTool::Zenity => run_dialog("zenity", &zenity_file_args(kind, request, &cwd))?,
        DialogTool::Kdialog => run_dialog("kdialog", &kdialog_file_args(kind, request, &cwd))?,
    };
    parse_paths(done.code, &done.stdout)
}

impl NativeDialogs for LinuxPlatform {
    fn dialogs_platform(&self) -> &'static str {
        "linux"
    }

    fn open_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        file_dialog(FileKind::Open { multiple: false }, request)
            .map(|paths| paths.into_iter().next())
    }

    fn save_file(&self, request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        file_dialog(FileKind::Save, request).map(|paths| paths.into_iter().next())
    }

    fn message(&self, request: &MessageRequest) -> PlatformResult<MessageResponse> {
        let done = match current_tool()? {
            DialogTool::Zenity => run_dialog("zenity", &zenity_message_args(request))?,
            DialogTool::Kdialog => run_dialog("kdialog", &kdialog_message_args(request))?,
        };
        parse_response(request.buttons, done.code)
    }

    fn pick(&self, request: &PickRequest) -> PlatformResult<Vec<PathBuf>> {
        let kind = match request.target {
            PickTarget::Files => FileKind::Open {
                multiple: request.multiple,
            },
            PickTarget::Folders => FileKind::Folder {
                multiple: request.multiple,
            },
        };
        file_dialog(kind, &request.dialog)
    }

    fn reveal_in_file_manager(&self, path: &Path) -> PlatformResult<()> {
        if path.as_os_str().is_empty() {
            return Err(PlatformError::InvalidInput("empty path".into()));
        }
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            current_dir()?.join(path)
        };
        let text = absolute
            .to_str()
            .ok_or_else(|| PlatformError::InvalidInput("path is not UTF-8".into()))?;
        if let Ok(done) = run_owned("gdbus", &show_items_args(&file_uri(text))) {
            if done.success {
                return Ok(());
            }
        }
        // No manager with FileManager1: opens the folder that contains the item.
        let folder = absolute.parent().unwrap_or(&absolute);
        let folder = folder.to_string_lossy();
        if run("xdg-open", &[&folder])?.success {
            Ok(())
        } else {
            Err(PlatformError::Failed(
                "xdg-open exited with an error".into(),
            ))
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

    fn request(title: &str) -> FileDialogRequest {
        FileDialogRequest {
            title: title.into(),
            directory: Some(PathBuf::from("/tmp")),
            file_name: Some("../../etc/a.json".into()),
            filters: filters(&[("JSON | dados", "*.json; *.ndjson")]),
            owner: None,
        }
    }

    #[test]
    fn tool_choice_follows_desktop_and_installed_tools() {
        let both = |name: &str| name == "zenity" || name == "kdialog";
        assert_eq!(choose("KDE", &both), Some(DialogTool::Kdialog));
        assert_eq!(choose("ubuntu:GNOME", &both), Some(DialogTool::Zenity));
        assert_eq!(
            choose("GNOME", &|name: &str| name == "kdialog"),
            Some(DialogTool::Kdialog)
        );
        assert_eq!(choose("GNOME", &|_: &str| false), None);
    }

    #[test]
    fn filters_keep_all_files_as_one_more_choice_and_sanitize_labels() {
        let found = filter_patterns(&filters(&[("A|B (x)", "*.png;*.jpg")]));
        assert_eq!(found.len(), 1);
        assert!(!found[0].0.contains('|') && !found[0].0.contains('('));
        assert_eq!(found[0].1, ["*.png", "*.jpg"]);
        assert_eq!(
            filter_patterns(&filters(&[("PNG", "*.png"), ("Todos", "*.*")])),
            vec![
                ("PNG".to_owned(), vec!["*.png".to_owned()]),
                ("Todos".to_owned(), vec!["*".to_owned()]),
            ]
        );
    }

    #[test]
    fn zenity_arguments_keep_user_text_inside_single_options() {
        let hostile = "--save\"; rm -rf ~; echo \"";
        let args = zenity_file_args(
            FileKind::Open { multiple: true },
            &request(hostile),
            Path::new("/home/u"),
        );
        assert!(args.contains(&format!("--title={hostile}")));
        assert!(!args.iter().any(|a| a == "--save"));
        assert!(args.contains(&"--filename=/tmp/a.json".to_owned()));
        assert!(args.contains(&"--multiple".to_owned()));
        assert!(args.contains(&"--file-filter=JSON   dados | *.json *.ndjson".to_owned()));
        let save = zenity_file_args(FileKind::Save, &request("t"), Path::new("/h"));
        assert!(save.contains(&"--save".to_owned()));
        let folder = zenity_file_args(
            FileKind::Folder { multiple: false },
            &FileDialogRequest {
                directory: Some(PathBuf::from("rel")),
                file_name: None,
                ..request("t")
            },
            Path::new("/home/u"),
        );
        assert!(folder.contains(&"--directory".to_owned()));
        // Separator of the `Path` of the system that compiles the test; on Linux, `/home/u/rel/`.
        let expected = Path::new("/home/u").join("rel");
        assert!(folder.contains(&format!("--filename={}/", expected.display())));
        assert!(!folder.iter().any(|a| a.starts_with("--file-filter")));
    }

    #[test]
    fn portal_request_carries_folder_name_and_glob_filters() {
        let open = chooser_request(
            FileKind::Open { multiple: true },
            &request("Open"),
            Path::new("/h"),
        );
        assert!(!open.save && open.multiple && !open.directory);
        assert_eq!(open.title, "Open");
        assert_eq!(open.folder, b"/tmp\0");
        assert_eq!(open.name.as_deref(), Some("a.json"));
        assert_eq!(
            open.filters,
            [(
                "JSON   dados".to_owned(),
                vec![(0, "*.json".to_owned()), (0, "*.ndjson".to_owned())]
            )]
        );
        let folder = chooser_request(
            FileKind::Folder { multiple: false },
            &request("t"),
            Path::new("/h"),
        );
        assert!(folder.directory && !folder.multiple && folder.filters.is_empty());
        let save = chooser_request(FileKind::Save, &request("t"), Path::new("/h"));
        assert!(save.save && !save.multiple);
        let everything = FileDialogRequest {
            filters: filters(&[("Todos", "*")]),
            ..request("t")
        };
        // "All files" is one more choice, as on Windows and in GTK.
        assert_eq!(
            chooser_request(FileKind::Save, &everything, Path::new("/h")).filters,
            [("Todos".to_owned(), vec![(0, "*".to_owned())])]
        );
    }

    #[test]
    fn kdialog_arguments_end_options_before_the_filter() {
        let args = kdialog_file_args(
            FileKind::Open { multiple: false },
            &request("-x"),
            Path::new("/h"),
        );
        assert_eq!(args[0], "--title=-x");
        assert_eq!(args[1], "--getopenfilename=/tmp/a.json");
        assert_eq!(args[2], "--");
        assert_eq!(args[3], "JSON   dados (*.json *.ndjson)");
    }

    #[test]
    fn messages_disable_markup_and_map_exit_codes() {
        let message = MessageRequest {
            title: "<b>t</b>".into(),
            text: "--error".into(),
            buttons: MessageButtons::YesNo,
            level: MessageLevel::Warning,
            ..MessageRequest::default()
        };
        let args = zenity_message_args(&message);
        assert!(args.contains(&"--no-markup".to_owned()));
        assert!(args.contains(&"--text=--error".to_owned()));
        assert!(!args.iter().any(|a| a == "--error"));
        assert_eq!(kdialog_message_args(&message)[1], "--warningyesno=--error");
        assert_eq!(
            parse_response(MessageButtons::YesNo, Some(1)).ok(),
            Some(MessageResponse::No)
        );
        assert_eq!(
            parse_response(MessageButtons::OkCancel, Some(0)).ok(),
            Some(MessageResponse::Ok)
        );
        assert!(parse_response(MessageButtons::Ok, Some(255)).is_err());
        assert!(parse_response(MessageButtons::Ok, None).is_err());
    }

    #[test]
    fn output_parses_paths_cancellation_and_failure() {
        assert_eq!(
            parse_paths(Some(0), "/a/x.png\n/a/y z.png\n").ok(),
            Some(vec![PathBuf::from("/a/x.png"), PathBuf::from("/a/y z.png")])
        );
        assert_eq!(parse_paths(Some(1), "").ok(), Some(Vec::new()));
        assert!(parse_paths(Some(5), "").is_err());
    }

    #[test]
    fn file_uris_are_percent_encoded_for_gvariant() {
        assert_eq!(
            file_uri("/home/u/a b/'x'.txt"),
            "file:///home/u/a%20b/%27x%27.txt"
        );
        assert_eq!(file_uri("/ç"), "file:///%C3%A7");
        let args = show_items_args("file:///a");
        assert_eq!(args[args.len() - 2..], ["['file:///a']", ""]);
    }

    #[test]
    fn empty_path_is_rejected_before_reaching_the_file_manager() {
        assert!(matches!(
            LinuxPlatform.reveal_in_file_manager(Path::new("")),
            Err(PlatformError::InvalidInput(_))
        ));
    }
}
