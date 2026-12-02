//! Selecting files and folders and "Show in Explorer" through the
//! `FileDialogService`, over the `MockPlatform` (no real dialog opens).
use iron_engine_ui::platform::{
    mock::MockPlatform, FileDialogRequest, MessageRequest, MessageResponse, NativeDialogs,
    PickRequest, PickTarget, PlatformError, PlatformResult,
};
use iron_engine_ui::services::{FileDialogOptions, FileDialogService, FileFilter, ServiceError};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn service(mock: &Arc<MockPlatform>) -> FileDialogService {
    FileDialogService::with_dialogs(mock.clone())
}

fn video_options() -> FileDialogOptions {
    FileDialogOptions::new("Choose videos")
        .with_directory("C:/Videos")
        .with_filter(FileFilter::new("Video", ["*.mp4", "*.mov"]))
}

#[test]
fn pick_files_returns_queued_paths_and_records_the_request() -> TestResult {
    let mock = Arc::new(MockPlatform::new());
    mock.push_pick_response(Ok(vec![
        PathBuf::from("a.mp4"),
        PathBuf::from("b.mov"),
        PathBuf::from("c.mp4"),
    ]));

    let paths = service(&mock).pick_files(&video_options())?;
    assert_eq!(
        paths,
        vec![
            PathBuf::from("a.mp4"),
            PathBuf::from("b.mov"),
            PathBuf::from("c.mp4"),
        ]
    );

    let requests = mock.pick_requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.target, PickTarget::Files);
    assert!(request.multiple);
    assert_eq!(request.dialog.title, "Choose videos");
    assert_eq!(request.dialog.directory, Some(PathBuf::from("C:/Videos")));
    assert_eq!(
        request.dialog.filters,
        vec![("Video".to_owned(), "*.mp4;*.mov".to_owned())]
    );
    Ok(())
}

#[test]
fn pick_folder_returns_the_first_path_and_pick_folders_is_multiple() -> TestResult {
    let mock = Arc::new(MockPlatform::new());
    let svc = service(&mock);
    mock.push_pick_response(Ok(vec![PathBuf::from("D:/one"), PathBuf::from("D:/two")]));
    let folder = svc.pick_folder(&FileDialogOptions::new("Folder"))?;
    assert_eq!(folder, Some(PathBuf::from("D:/one")));

    mock.push_pick_response(Ok(vec![PathBuf::from("D:/one"), PathBuf::from("D:/two")]));
    let folders = svc.pick_folders(&FileDialogOptions::new("Folders"))?;
    assert_eq!(folders.len(), 2);

    let requests = mock.pick_requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].target, PickTarget::Folders);
    assert!(!requests[0].multiple);
    assert_eq!(requests[1].target, PickTarget::Folders);
    assert!(requests[1].multiple);
    Ok(())
}

#[test]
fn empty_response_is_a_cancel() -> TestResult {
    let mock = Arc::new(MockPlatform::new());
    let svc = service(&mock);
    // Empty queue: the mock answers "cancelled" (empty vector).
    assert!(svc.pick_files(&FileDialogOptions::new("x"))?.is_empty());
    mock.push_pick_response(Ok(Vec::new()));
    assert_eq!(svc.pick_folder(&FileDialogOptions::new("x"))?, None);
    mock.push_pick_response(Ok(Vec::new()));
    assert!(svc.pick_folders(&FileDialogOptions::new("x"))?.is_empty());
    Ok(())
}

#[test]
fn errors_map_to_service_errors() {
    let mock = Arc::new(MockPlatform::new());
    let svc = service(&mock);

    mock.push_pick_response(Err(PlatformError::Failed("shell failure".into())));
    let failed = svc.pick_files(&FileDialogOptions::new("x"));
    assert!(matches!(failed, Err(ServiceError::FileDialog(_))));

    mock.push_pick_response(Err(PlatformError::unsupported("folder picker", "mock")));
    let unsupported = svc.pick_folder(&FileDialogOptions::new("x"));
    assert!(matches!(unsupported, Err(ServiceError::Unsupported(_))));
}

#[test]
fn fifty_files_come_back_whole() -> TestResult {
    let mock = Arc::new(MockPlatform::new());
    let many: Vec<PathBuf> = (0..50)
        .map(|i| PathBuf::from(format!("C:/batch/file-{i:02}.png")))
        .collect();
    mock.push_pick_response(Ok(many.clone()));
    let paths = service(&mock).pick_files(&FileDialogOptions::new("Many"))?;
    assert_eq!(paths.len(), 50);
    assert_eq!(paths, many);
    Ok(())
}

#[test]
fn reveal_records_the_path_and_an_empty_path_is_an_error() -> TestResult {
    let mock = Arc::new(MockPlatform::new());
    let svc = service(&mock);
    svc.reveal_in_file_manager(Path::new("C:/Videos/a.mp4"))?;
    assert_eq!(
        mock.revealed_paths(),
        vec![PathBuf::from("C:/Videos/a.mp4")]
    );

    let empty = svc.reveal_in_file_manager(Path::new(""));
    assert!(matches!(empty, Err(ServiceError::FileDialog(_))));
    assert_eq!(mock.revealed_paths().len(), 1);
    Ok(())
}

/// Implements only the core of the contract: folders and multiple selection fall back to the
/// default `Unsupported`, and selecting a file uses `open_file`.
#[derive(Debug)]
struct OpenOnly;

impl NativeDialogs for OpenOnly {
    fn open_file(&self, _request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        Ok(Some(PathBuf::from("single.json")))
    }
    fn save_file(&self, _request: &FileDialogRequest) -> PlatformResult<Option<PathBuf>> {
        Ok(None)
    }
    fn message(&self, _request: &MessageRequest) -> PlatformResult<MessageResponse> {
        Ok(MessageResponse::Ok)
    }
}

#[test]
fn default_trait_impl_supports_one_file_only() -> TestResult {
    let dialogs = OpenOnly;
    let single = PickRequest {
        dialog: FileDialogRequest::default(),
        target: PickTarget::Files,
        multiple: false,
    };
    assert_eq!(dialogs.pick(&single)?, vec![PathBuf::from("single.json")]);

    let folders = PickRequest {
        target: PickTarget::Folders,
        ..single.clone()
    };
    assert!(matches!(
        dialogs.pick(&folders),
        Err(PlatformError::Unsupported { .. })
    ));

    let many = PickRequest {
        multiple: true,
        ..single
    };
    assert!(matches!(
        dialogs.pick(&many),
        Err(PlatformError::Unsupported { .. })
    ));
    assert!(!dialogs.pick_is_nonblocking());
    assert!(matches!(
        dialogs.reveal_in_file_manager(Path::new("C:/a.txt")),
        Err(PlatformError::Unsupported { .. })
    ));

    // Through the service, folders become ServiceError::Unsupported.
    let svc = FileDialogService::with_dialogs(Arc::new(OpenOnly));
    let folder = svc.pick_folder(&FileDialogOptions::new("Folder"));
    assert!(matches!(folder, Err(ServiceError::Unsupported(_))));
    Ok(())
}

/// A single test for the async forms: only one native async dialog
/// is open at a time in the process, so parallel tests would collide.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn async_picks_deliver_on_another_thread_and_reply_resolves() -> TestResult {
    let mock = Arc::new(MockPlatform::new());
    let svc = service(&mock);
    let caller = std::thread::current().id();
    let timeout = Duration::from_secs(5);

    // The dialog thread frees the slot right after delivering; retry until accepted.
    mock.push_pick_response(Ok(vec![PathBuf::from("async.mp4")]));
    let (tx, rx) = mpsc::channel();
    let started = Instant::now();
    loop {
        let tx = tx.clone();
        let attempt = svc.pick_files_async(video_options(), move |result| {
            let _ = tx.send((std::thread::current().id(), result));
        });
        if attempt.is_ok() {
            break;
        }
        assert!(
            started.elapsed() < timeout,
            "the dialog never freed the slot"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let (thread, result) = rx.recv_timeout(timeout)?;
    assert_ne!(
        thread, caller,
        "the delivery must come from the dialog thread"
    );
    assert_eq!(result?, vec![PathBuf::from("async.mp4")]);

    // Same shape through `Reply`. "Busy" arrives through the Reply itself, before
    // the mock queue is consumed, so retrying is safe.
    mock.push_pick_response(Ok(vec![
        PathBuf::from("reply-a.mov"),
        PathBuf::from("reply-b.mov"),
    ]));
    let started = Instant::now();
    let answer = loop {
        match svc
            .pick_files_reply(video_options())
            .recv_timeout(timeout)?
        {
            Err(ServiceError::FileDialog(_)) => {
                assert!(
                    started.elapsed() < timeout,
                    "the dialog never freed the slot"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            other => break other?,
        }
    };
    assert_eq!(answer.len(), 2);

    // Async folder: `None` when the user cancels.
    mock.push_pick_response(Ok(Vec::new()));
    let (tx, rx) = mpsc::channel();
    let started = Instant::now();
    loop {
        let tx = tx.clone();
        let attempt = svc.pick_folder_async(FileDialogOptions::new("Folder"), move |result| {
            let _ = tx.send(result);
        });
        if attempt.is_ok() {
            break;
        }
        assert!(
            started.elapsed() < timeout,
            "the dialog never freed the slot"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(rx.recv_timeout(timeout)??, None);
    Ok(())
}
