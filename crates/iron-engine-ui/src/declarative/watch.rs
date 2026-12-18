//! Hot reload of a screen file (and of a theme file) in development builds.
//!
//! [`watch`] starts a background thread that checks the file's modification
//! time every 300 ms; when it changes, the new text goes to the UI thread
//! (through the host's [`MainHandle`](crate::core::conductor::MainHandle)),
//! which parses it and calls [`Session::replace_screen`]: state values,
//! scroll positions and the focus of nodes that survive are kept (hot reload
//! phase 2), and removed or retyped bindings are reported to stderr. A parse
//! or schema error keeps the previous screen and is reported to stderr and
//! through [`HotReload::last_error`]. [`watch_theme`] does the same for a
//! theme file (seed, preset, variant, dark, contrast), applied live.
//!
//! Release builds (`debug_assertions` off) never start the thread, so the
//! "zero work at rest" rule holds there; in debug builds the check is a
//! single `metadata` call per period on a thread that touches nothing else.
//! The UI thread only works when the file really changed.

use super::{load_str, load_theme_str, Format, ReloadReport, Session};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const PERIOD: Duration = Duration::from_millis(300);

/// What a watcher reloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Screen,
    Theme,
}

type ErrorCell = Rc<RefCell<Option<String>>>;
type ReportCell = Rc<RefCell<Option<ReloadReport>>>;
type Watched = RefCell<BTreeMap<u64, (Session, ErrorCell, ReportCell, Target)>>;

iron_thread_store::thread_store! {
    static WATCHED: Watched =
        const { RefCell::new(BTreeMap::new()) };
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Running watcher; stops when dropped (on the UI thread: it is `!Send`).
#[derive(Debug)]
pub struct HotReload {
    id: u64,
    stop: Arc<AtomicBool>,
    reloads: Arc<AtomicU64>,
    error: ErrorCell,
    report: ReportCell,
}

impl HotReload {
    /// Times the file was reloaded (successfully or not).
    pub fn reload_count(&self) -> u64 {
        self.reloads.load(Ordering::Relaxed)
    }

    /// Message of the last failed reload; cleared by a successful one.
    pub fn last_error(&self) -> Option<String> {
        self.error.borrow().clone()
    }

    /// Report of the last successful screen reload.
    pub fn last_report(&self) -> Option<ReloadReport> {
        self.report.borrow().clone()
    }
}

impl Drop for HotReload {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // try_with: a handle kept in another thread-local is dropped during
        // thread teardown, when WATCHED may already be gone.
        let _ = WATCHED.try_with(|w| w.borrow_mut().remove(&self.id));
    }
}

/// Reloads `session` whenever `path` changes. `None` in release builds,
/// for an unknown extension, or when no host runs on this thread yet (call it
/// after creating the `WinitApp`, or from a page builder).
pub fn watch(session: &Session, path: impl AsRef<Path>) -> Option<HotReload> {
    start(session, path.as_ref(), Target::Screen)
}

/// Hot reload of theme tokens: applies the theme file at `path` (see
/// [`load_theme_str`]) to `session` on every save, live, without rebuilding
/// the page. Same rules as [`watch`].
pub fn watch_theme(session: &Session, path: impl AsRef<Path>) -> Option<HotReload> {
    start(session, path.as_ref(), Target::Theme)
}

fn start(session: &Session, path: &Path, target: Target) -> Option<HotReload> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let path = path.to_path_buf();
    let Some(format) = Format::from_path(&path) else {
        eprintln!(
            "[iron declarative] hot reload not started: {} is not a .json or .toml file",
            path.display()
        );
        return None;
    };
    let Some(handle) = crate::core::conductor::current_main_handle() else {
        eprintln!(
            "[iron declarative] hot reload not started: no host runs on this thread yet \
             (create the app before calling watch)"
        );
        return None;
    };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let error: ErrorCell = Rc::new(RefCell::new(None));
    let report: ReportCell = Rc::new(RefCell::new(None));
    WATCHED.with(|w| {
        w.borrow_mut().insert(
            id,
            (
                session.clone(),
                Rc::clone(&error),
                Rc::clone(&report),
                target,
            ),
        )
    });
    let stop = Arc::new(AtomicBool::new(false));
    let reloads = Arc::new(AtomicU64::new(0));
    let thread_stop = Arc::clone(&stop);
    let thread_reloads = Arc::clone(&reloads);
    let spawned =
        iron_engine_runtime::conductor::spawn_dedicated("iron-declarative-watch", move || {
            watch_loop(path, format, id, handle, thread_stop, thread_reloads)
        });
    if spawned.is_err() {
        WATCHED.with(|w| w.borrow_mut().remove(&id));
        return None;
    }
    Some(HotReload {
        id,
        stop,
        reloads,
        error,
        report,
    })
}

fn modified(path: &PathBuf) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn watch_loop(
    path: PathBuf,
    format: Format,
    id: u64,
    handle: crate::core::conductor::MainHandle,
    stop: Arc<AtomicBool>,
    reloads: Arc<AtomicU64>,
) {
    let mut last = modified(&path);
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(PERIOD);
        let now = modified(&path);
        if now == last {
            continue;
        }
        last = now;
        // A removed or unreadable file, or one over the size limit, is
        // reported like a bad screen: the old screen stays.
        let read = if now.is_none() {
            Err(format!("file removed: {}", path.display()))
        } else {
            super::read_limited(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
        };
        let reloads = Arc::clone(&reloads);
        let posted = handle.post(move |ctx| {
            reloads.fetch_add(1, Ordering::Relaxed);
            match read {
                Ok(text) => apply(id, &text, format),
                Err(message) => apply_failure(id, &message),
            }
            ctx.request_redraw();
        });
        if posted.is_err() {
            break; // host gone
        }
    }
}

/// UI thread: the file could not be read; keep the screen and say so.
fn apply_failure(id: u64, message: &str) {
    let Some((_, error, _, _)) = WATCHED.with(|w| w.borrow().get(&id).cloned()) else {
        return;
    };
    eprintln!("[iron declarative] reload failed: {message}");
    *error.borrow_mut() = Some(message.to_owned());
}

/// UI thread: parse and swap.
fn apply(id: u64, text: &str, format: Format) {
    let Some((session, error, report, target)) = WATCHED.with(|w| w.borrow().get(&id).cloned())
    else {
        return;
    };
    let result = match target {
        Target::Screen => load_str(text, format).map(|screen| {
            let started = crate::time::Instant::now();
            let r = session.replace_screen(screen);
            print_report(&r, started.elapsed());
            *report.borrow_mut() = Some(r);
        }),
        Target::Theme => load_theme_str(text, format).map(|spec| {
            let _ = session.set_theme(spec);
        }),
    };
    match result {
        Ok(()) => *error.borrow_mut() = None,
        Err(e) => {
            eprintln!("[iron declarative] reload failed: {e}");
            *error.borrow_mut() = Some(e.to_string());
        }
    }
}

fn print_report(report: &ReloadReport, took: Duration) {
    let mut line = format!(
        "[iron declarative] reloaded in {:.2} ms: {} bindings kept",
        took.as_secs_f64() * 1000.0,
        report.kept_bindings.len()
    );
    if report.unchanged {
        line.push_str(", nothing to rebuild");
    }
    if !report.removed_bindings.is_empty() {
        line.push_str(&format!(
            ", removed: {}",
            report.removed_bindings.join(", ")
        ));
    }
    if !report.retyped_bindings.is_empty() {
        line.push_str(&format!(
            ", type changed (reset): {}",
            report.retyped_bindings.join(", ")
        ));
    }
    if !report.removed_nodes.is_empty() {
        line.push_str(&format!(
            ", nodes removed: {}",
            report.removed_nodes.join(", ")
        ));
    }
    if report.page_reset {
        line.push_str(", page gone: back to start");
    }
    eprintln!("{line}");
}
