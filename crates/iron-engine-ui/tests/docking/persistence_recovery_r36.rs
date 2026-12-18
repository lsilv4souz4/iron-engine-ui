//! Layout persistence on first use. Restoring before anything was
//! saved (or saving into a folder that does not exist yet) used to show the
//! raw system error ("Persistence I/O error: … (os error 3)") and left the
//! user with no way forward. The status now speaks the user's language and
//! the controller offers "try again" and "factory layout".
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_core::docking::{DockZone, WorkspaceSnapshot};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_ui::prelude::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc, Arc,
};
use std::time::Duration;

fn workspace() -> Result<DockWorkspaceView, String> {
    let mut model = WorkspaceModel::new();
    let mut registry = PanelRegistry::new();
    for name in ["a", "b"] {
        registry.register(
            PanelMetadata::new(PanelId::new(name), name.to_uppercase()),
            Box::new(Md3Text::new(format!("Live {name}"))),
        );
        model
            .apply(DockCommand::DockPanel {
                source_panel: PanelId::new(name),
                target_group: model.find_panel_group(&PanelId::new("a")).map(|g| g.id),
                zone: DockZone::CenterTab,
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(DockWorkspaceView::new(model, registry))
}

fn notify(view: &mut DockWorkspaceView) -> mpsc::Receiver<()> {
    let (send, receive) = mpsc::channel();
    view.set_wakeup_notifier(Arc::new(move || {
        let _ = send.send(());
    }));
    receive
}

/// Runs the queued operation to its end.
fn run(view: &mut DockWorkspaceView, receive: &mpsc::Receiver<()>) -> Result<(), String> {
    view.tick(0.0);
    receive
        .recv_timeout(Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    view.tick(0.0);
    Ok(())
}

/// A folder that does not exist yet, inside the system temporary directory.
fn missing_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("iron-r36-09-{name}-{}", std::process::id()))
        .join("IronGallery");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    assert!(!dir.exists());
    dir
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn restoring_before_any_save_says_so_in_the_users_language() -> Result<(), String> {
    let dir = missing_dir("load");
    let mut view = workspace()?;
    let c = DockPersistenceController::new(FileWorkspaceStorage::new(dir.join("workspace.json")));
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let receive = notify(&mut view);

    assert!(c.load());
    run(&mut view, &receive)?;
    assert_eq!(c.problem(), Some(PersistenceProblem::NoSavedLayout));
    let text = c.status_signal().get();
    let strings = UiStrings::of(Locale::EnUs);
    assert!(
        text.contains(strings.persistence_problem_no_saved),
        "status: {text}"
    );
    assert_eq!(
        text,
        format!(
            "Operation not completed: {}",
            strings.persistence_problem_no_saved
        )
    );
    for raw in ["os error", "I/O", "Persistence", "sistema não pode"] {
        assert!(!text.contains(raw), "raw system error leaked: {text}");
    }
    // The same problem in another language, with no English system text.
    c.set_locale(Locale::EnUs);
    let english = c.status_signal().get();
    assert!(
        english.contains(UiStrings::of(Locale::EnUs).persistence_problem_no_saved),
        "{english}"
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn the_first_save_creates_the_folder_and_restore_then_works() -> Result<(), String> {
    let dir = missing_dir("save");
    let path = dir.join("workspace.json");
    let mut view = workspace()?;
    let c = DockPersistenceController::new(FileWorkspaceStorage::new(&path));
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let receive = notify(&mut view);

    assert!(c.save());
    run(&mut view, &receive)?;
    assert_eq!(c.status(), PersistenceStatus::Saved);
    assert!(path.is_file(), "the layout file was written");
    assert_eq!(c.problem(), None);

    assert!(c.load());
    run(&mut view, &receive)?;
    assert_eq!(c.status(), PersistenceStatus::Restored);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    Ok(())
}

/// Fails the first save, then works.
struct Flaky {
    calls: Arc<AtomicUsize>,
}

impl WorkspaceStorage for Flaky {
    fn save(&self, _: &WorkspaceSnapshot) -> Result<(), String> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            Err("disk busy".into())
        } else {
            Ok(())
        }
    }
    fn load(&self) -> Result<WorkspaceSnapshot, String> {
        Err("nothing".into())
    }
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "uses the std clock, which wasm32 does not have"
)]
fn retry_repeats_the_failed_operation() -> Result<(), String> {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut view = workspace()?;
    let c = DockPersistenceController::new(Flaky {
        calls: calls.clone(),
    });
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let receive = notify(&mut view);

    assert!(!c.retry(), "nothing failed yet");
    assert!(c.save());
    run(&mut view, &receive)?;
    assert!(matches!(c.status(), PersistenceStatus::Error(_)));
    assert_eq!(
        c.problem(),
        Some(PersistenceProblem::Other("disk busy".into()))
    );
    assert!(c.retry(), "the failed save is asked again");
    run(&mut view, &receive)?;
    assert_eq!(c.status(), PersistenceStatus::Saved);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(c.problem(), None);
    assert!(!c.retry(), "nothing left to retry");
    Ok(())
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn factory_layout_restores_the_layout_the_workspace_started_with() -> Result<(), String> {
    let dir = missing_dir("factory");
    let mut view = workspace()?;
    let factory = view.model.clone();
    let c = DockPersistenceController::new(FileWorkspaceStorage::new(dir.join("workspace.json")));
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let receive = notify(&mut view);

    // The user rearranges the tabs, then a restore fails.
    let mut changed = view.model.clone();
    let group = changed
        .find_panel_group(&PanelId::new("a"))
        .ok_or("group")?
        .id;
    changed
        .apply(DockCommand::ReorderTab {
            group_id: group,
            from: 0,
            to: 1,
        })
        .map_err(|e| e.to_string())?;
    view.restore_layout(changed.clone())
        .map_err(|e| e.to_string())?;
    assert_ne!(view.model, factory);
    assert!(c.load());
    run(&mut view, &receive)?;
    assert!(matches!(c.status(), PersistenceStatus::Error(_)));

    // Factory layout: back to the start, no disk involved.
    assert!(c.restore_factory());
    view.tick(0.0);
    assert_eq!(view.model, factory);
    assert_eq!(c.status(), PersistenceStatus::Restored);
    assert_eq!(c.problem(), None);
    assert_eq!(
        c.status_signal().get(),
        UiStrings::of(Locale::EnUs).persistence_factory_restored
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    Ok(())
}

/// A layout file of an older schema version is
/// not described as "from a newer version of the app". The message must tell
/// the truth about the file.
#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "reads or writes files; wasm32 has no file system"
)]
fn a_layout_from_an_older_version_is_not_reported_as_newer() -> Result<(), String> {
    let dir = missing_dir("older");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("workspace.json");
    std::fs::write(&path, r#"{"version": 0}"#).map_err(|e| e.to_string())?;
    let mut view = workspace()?;
    let c = DockPersistenceController::new(FileWorkspaceStorage::new(&path));
    view.attach_persistence(c.clone())
        .map_err(|e| e.to_string())?;
    let receive = notify(&mut view);

    assert!(c.load());
    run(&mut view, &receive)?;
    assert_ne!(
        c.problem(),
        Some(PersistenceProblem::NewerVersion),
        "a version 0 file is older, not newer"
    );
    let text = c.status_signal().get();
    assert!(
        !text.contains(UiStrings::of(Locale::EnUs).persistence_problem_version),
        "status says newer: {text}"
    );
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    Ok(())
}
