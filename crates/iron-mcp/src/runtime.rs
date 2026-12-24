//! The server living on the UI thread of a host (a `WinitApp` with the
//! `winit` feature, or any [`McpHost`] through [`attach`]), and the glue that
//! lets transports (threads on the desktop, JS on the web) reach it.
//!
//! Zero idle work: the semantic tree is built only while a request waits
//! for a frame ([`McpServer::wants_frames`]); with no client nothing runs
//! (the transport threads block on I/O).

use crate::outbox::Outbox;
use crate::server::{AppHooks, McpConfig, McpHost, McpServer, McpStats, Reply, RequestHeaders};
use iron_engine_core::core::conductor::{MainContext, MainHandle};
use iron_engine_core::core::host_bridge::SemanticsSwitch;
use std::cell::RefCell;
use std::sync::Arc;

iron_thread_store::thread_store! {
    static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

struct Runtime {
    server: McpServer,
    switch: SemanticsSwitch,
    handle: MainHandle,
    /// A processing job is already posted for the last frame.
    posted: bool,
    /// Finds the attached host in the UI thread's context.
    cast: HostCast,
}

/// Finds the attached host in the UI thread's context.
type HostCast = for<'a> fn(&'a mut (dyn MainContext + 'static)) -> Option<&'a mut dyn McpHost>;

/// A dropped file's contents where there are no paths (the web): kept for
/// the page's file reader under a `web-drop://` path.
#[cfg(target_arch = "wasm32")]
// Only the window host stashes files and records input today.
#[cfg_attr(not(feature = "winit"), allow(dead_code))]
pub(crate) fn stash_file(name: &str, bytes: Vec<u8>) -> Result<String, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let index = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = iron_engine_core::core::file_drop::web_drop_path(index, name);
    iron_engine_core::core::file_drop::stash_web_file(&path, bytes.into());
    STASHED.with(|paths| paths.borrow_mut().push(path.clone()));
    Ok(path)
}

// The web paths stashed by `drop_files` that nobody has let go of.
#[cfg(target_arch = "wasm32")]
iron_thread_store::thread_store! {
    static STASHED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// How many threads of this process had a folder for dropped files.
#[cfg(not(target_arch = "wasm32"))]
static DROP_FOLDERS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The folder of one server's dropped files on the desktop. Straight in the
/// temporary folder: a parent shared with others would outlive them all.
#[cfg(not(target_arch = "wasm32"))]
fn drops_dir_of(server: u64) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("iron-mcp-drops-{}-{server}", std::process::id()))
}

/// The files of the server on this thread (a server lives on its UI thread):
/// the end of one server leaves the files of the others alone.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn drops_dir() -> std::path::PathBuf {
    iron_thread_store::thread_store! {
        static THREAD: u64 = DROP_FOLDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    drops_dir_of(THREAD.with(|t| *t))
}

/// The folders of every server this process had.
#[cfg(not(target_arch = "wasm32"))]
fn process_drops_dirs() -> impl Iterator<Item = std::path::PathBuf> {
    (0..DROP_FOLDERS.load(std::sync::atomic::Ordering::Relaxed)).map(drops_dir_of)
}

/// A dropped file's contents on the desktop: written to a temporary folder,
/// so the app reads a real file, as with a drop from the file manager.
#[cfg(not(target_arch = "wasm32"))]
// Only the window host stashes files and records input today.
#[cfg_attr(not(feature = "winit"), allow(dead_code))]
pub(crate) fn stash_file(name: &str, bytes: Vec<u8>) -> Result<String, String> {
    let dir = drops_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("drop folder: {e}"))?;
    let path = dir.join(name);
    std::fs::write(&path, bytes).map_err(|e| format!("drop file: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Lets go of one file `drop_files` stashed (a drag that was taken away
/// without dropping): the web bytes, or the temporary file. A path the
/// agent gave, which is not one of ours, is never touched.
pub(crate) fn release_stash(path: &str) {
    iron_engine_core::core::file_drop::release_web_file(path);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let file = std::path::Path::new(path);
        if process_drops_dirs().any(|dir| file.starts_with(dir)) {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Lets go of everything `drop_files` stashed on this thread's server: the
/// end of a session, or of the server. Safe to call when there is nothing.
pub(crate) fn release_stashed_files() {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = std::fs::remove_dir_all(drops_dir());
    }
    #[cfg(target_arch = "wasm32")]
    for path in STASHED.with(|paths| std::mem::take(&mut *paths.borrow_mut())) {
        iron_engine_core::core::file_drop::release_web_file(&path);
    }
}

/// Deletes the temporary files `drop_files` made. The app calls it as it
/// exits (a session that ends earlier does it by itself, see
/// [`end_session`]); the files are deleted whether or not an MCP server was
/// ever installed.
pub fn cleanup_temp_files() {
    // Every server's files, from any thread.
    #[cfg(not(target_arch = "wasm32"))]
    {
        for dir in process_drops_dirs() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    #[cfg(target_arch = "wasm32")]
    release_stashed_files();
}

/// The client of the server is gone (stdio closed, connection dropped): on
/// the UI thread, undoes what it left on, see [`McpServer::end_session`].
/// A transport calls it when its session ends. `false` when the app is gone.
pub fn end_session(handle: &MainHandle) -> bool {
    handle
        .post(mcp_job(|app| {
            with_runtime(
                |rt, app| {
                    rt.server.end_session(app);
                    rt.switch.set(rt.server.wants_semantics());
                },
                app,
            );
        }))
        .is_ok()
}

/// [`end_session`] of one client, the one on push channel
/// `channel`: only what it turned on is undone.
// The transports with sessions are native only.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn end_session_of(handle: &MainHandle, channel: u64) -> bool {
    handle
        .post(mcp_job(move |app| {
            with_runtime(
                |rt, app| {
                    rt.server.end_session_of(app, channel);
                    rt.switch.set(rt.server.wants_semantics());
                },
                app,
            );
        }))
        .is_ok()
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // The thread that held the server ends: nothing keeps the files.
        release_stashed_files();
    }
}

impl std::fmt::Debug for McpAttachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpAttachment")
            .field("switch", &self.switch)
            .finish_non_exhaustive()
    }
}

/// What a host wires after [`attach`]: the switch and observer of its semantic
/// tree, and a call after each frame it draws. The window host does it in
/// `install` (feature `winit`); any other host that implements [`McpHost`]
/// does the same with its own hooks.
pub struct McpAttachment {
    /// On while the server needs the tree; the host builds it only then.
    pub switch: SemanticsSwitch,
    /// Gets each new tree (and once when the switch turns on).
    pub on_tree: iron_engine_core::core::host_bridge::SemanticsObserver,
    /// Called after each frame the host draws (never while idle).
    pub on_frame: Box<dyn FnMut()>,
}

fn cast_host<'a, H: McpHost + 'static>(
    ctx: &'a mut (dyn MainContext + 'static),
) -> Option<&'a mut dyn McpHost> {
    let any: &mut dyn std::any::Any = ctx;
    any.downcast_mut::<H>().map(|h| h as &mut dyn McpHost)
}

/// Installs the server on this thread (the UI thread of host `H`, reached
/// through `handle`). Transports then use [`submit`]; the host wires the
/// returned [`McpAttachment`].
pub fn attach<H: McpHost + 'static>(
    handle: MainHandle,
    config: McpConfig,
    hooks: AppHooks,
) -> McpAttachment {
    // Panics are kept as faults (`read_faults`, `read_logs`).
    iron_engine_runtime::observe::capture_panics();
    let switch = SemanticsSwitch::new();
    RUNTIME.with(|slot| {
        *slot.borrow_mut() = Some(Runtime {
            server: McpServer::new(config, hooks),
            switch: switch.clone(),
            handle,
            posted: false,
            cast: cast_host::<H>,
        })
    });
    // The tree comes from the semantic observer, which the host calls
    // only when the tree changed (and once when the switch turns on); the
    // frames a wait counts come from the frame observer, called after every
    // frame. A wait on a still screen counted tree publications before and
    // never ended.
    McpAttachment {
        switch,
        on_tree: Box::new(|tree, _scale| {
            RUNTIME.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut() {
                    if let Some(rt) = slot.as_mut() {
                        rt.server.on_tree(tree);
                    }
                }
            })
        }),
        on_frame: Box::new(|| {
            // The causality recording cuts its events at each frame.
            iron_engine_core::core::graph::note_frame();
            RUNTIME.with(|slot| {
                let Ok(mut slot) = slot.try_borrow_mut() else {
                    return;
                };
                let Some(rt) = slot.as_mut() else {
                    return;
                };
                // Nothing waits and no stream is open: no work (the frame
                // observer runs on every frame of the app). An open
                // stream looks at the frames the app draws, and asks for none.
                if !rt.server.wants_frames() && !rt.server.has_listeners() {
                    return;
                }
                rt.server.on_frame_end();
                if !rt.posted {
                    rt.posted = true;
                    let _ = rt.handle.post(mcp_job(|app| {
                        app.note_instrumentation_job();
                        with_runtime(
                            |rt, app| {
                                rt.posted = false;
                                rt.server.process_pending(app);
                                // A poll that only checked waits changed
                                // nothing; its drain asks for no redraw (the
                                // wait's next frame comes paced, see
                                // `request_next_frame`).
                                if rt.server.last_pass_was_inert() {
                                    app.note_inert_job();
                                }
                                rt.switch.set(rt.server.wants_semantics());
                            },
                            app,
                        );
                    }));
                }
            })
        }),
    }
}

/// A job for the UI thread that runs `f` on the installed host, found
/// through the [`McpHost`] it was attached with.
fn mcp_job(
    f: impl FnOnce(&mut dyn McpHost) + Send + 'static,
) -> impl FnOnce(&mut (dyn MainContext + 'static)) + Send + 'static {
    move |ctx| {
        let cast = RUNTIME.with(|slot| {
            slot.try_borrow()
                .ok()
                .and_then(|slot| slot.as_ref().map(|rt| rt.cast))
        });
        if let Some(host) = cast.and_then(|cast| cast(ctx)) {
            // The server's own work is not the app's: the hang watch stops
            // counting here. An action it sends counts again (`injected`).
            iron_engine_runtime::observe::hang_rest();
            f(host);
        }
    }
}

/// The user's own input, for a recording session of the installed server.
// Only the window host stashes files and records input today.
#[cfg_attr(not(feature = "winit"), allow(dead_code))]
pub(crate) fn record_user_input(input: &iron_engine_core::core::user_input::UserInput) {
    RUNTIME.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            if let Some(rt) = slot.as_mut() {
                rt.server.record_user_input(input);
            }
        }
    })
}

fn with_runtime(f: impl FnOnce(&mut Runtime, &mut dyn McpHost), app: &mut dyn McpHost) {
    RUNTIME.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            if let Some(rt) = slot.as_mut() {
                f(rt, app);
            }
        }
    });
}

/// Sends one JSON-RPC message from any thread; `reply` gets the answer
/// ("" for notifications) on the UI thread.
pub fn submit(
    handle: &MainHandle,
    text: String,
    reply: impl FnOnce(String) + Send + 'static,
) -> bool {
    submit_tracked(handle, text, reply, Pickup::default())
}

/// Whether the UI thread took a submitted message. A transport that gives up
/// waiting [`cancel`](Self::cancel)s it, and the UI thread then drops it
/// instead of running it late (a click when the app comes back).
#[derive(Clone, Default)]
pub(crate) struct Pickup(std::sync::Arc<std::sync::atomic::AtomicU8>);

const WAITING: u8 = 0;
const TAKEN: u8 = 1;
// The web has no transport thread to give up waiting.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const CANCELLED: u8 = 2;

impl Pickup {
    fn take(&self) -> bool {
        self.swap_from_waiting(TAKEN)
    }
    /// `true` when the message was still waiting and is now cancelled.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn cancel(&self) -> bool {
        self.swap_from_waiting(CANCELLED)
    }
    fn swap_from_waiting(&self, to: u8) -> bool {
        use std::sync::atomic::Ordering;
        self.0
            .compare_exchange(WAITING, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
}

/// [`submit`] with a [`Pickup`] the transport can watch and cancel.
pub(crate) fn submit_tracked(
    handle: &MainHandle,
    text: String,
    reply: impl FnOnce(String) + Send + 'static,
    pickup: Pickup,
) -> bool {
    submit_with(
        handle,
        text,
        RequestHeaders::default(),
        0,
        reply,
        pickup,
        None,
    )
}

/// A number for a message, by which [`cancel_ticket`] reaches the requests it
/// started (never 0).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn next_ticket() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// [`submit_tracked`] with what the transport saw around the message (the
/// protocol headers) and its `ticket`. With a `stream`, a
/// `subscriptions/listen` request keeps pushing into it.
pub(crate) fn submit_with(
    handle: &MainHandle,
    text: String,
    headers: RequestHeaders,
    ticket: u64,
    reply: impl FnOnce(String) + Send + 'static,
    pickup: Pickup,
    stream: Option<Arc<Outbox>>,
) -> bool {
    handle
        .post(mcp_job(move |app| {
            app.note_instrumentation_job();
            if !pickup.take() {
                return;
            }
            let reply: Reply = Box::new(reply);
            with_runtime(
                |rt, app| {
                    match stream {
                        Some(outbox) => rt
                            .server
                            .handle_stream(app, &text, &headers, ticket, outbox, reply),
                        None => rt
                            .server
                            .handle_text_with(app, &text, &headers, ticket, reply),
                    }
                    rt.switch.set(rt.server.wants_semantics());
                },
                app,
            );
        }))
        .is_ok()
}

/// Opens the push channel `channel` of a legacy transport (the
/// `GET /mcp` stream, stdout of stdio) on the UI thread: the updates of the
/// resources subscribed on that channel go to `outbox`. `opened` gets the
/// outcome; a message the UI thread did not take before `pickup` was
/// cancelled is dropped.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_push_channel(
    handle: &MainHandle,
    channel: u64,
    ticket: u64,
    outbox: Arc<Outbox>,
    opened: impl FnOnce(Result<(), String>) + Send + 'static,
    pickup: Pickup,
) -> bool {
    handle
        .post(mcp_job(move |app| {
            app.note_instrumentation_job();
            app.note_inert_job();
            if !pickup.take() {
                return;
            }
            let mut outcome = Err("the MCP server is not installed".to_owned());
            with_runtime(
                |rt, app| outcome = rt.server.open_push_channel(app, channel, ticket, outbox),
                app,
            );
            opened(outcome);
        }))
        .is_ok()
}

/// The transport gave up on the message it numbered `ticket` (timeout, or the
/// client closed the connection): whatever it started stops, even a wait or a
/// script the UI thread already took, and a confirmation still on screen is
/// withdrawn.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn cancel_ticket(handle: &MainHandle, ticket: u64) -> bool {
    handle
        .post(mcp_job(move |app| {
            with_runtime(
                |rt, app| {
                    rt.server.cancel_ticket(app, ticket);
                    rt.switch.set(rt.server.wants_semantics());
                },
                app,
            );
        }))
        .is_ok()
}

/// Answers a pending confirmation (from the app's UI) on the UI thread.
pub fn resolve_confirmation(handle: &MainHandle, id: u64, allow: bool) -> bool {
    handle
        .post(mcp_job(move |app| {
            with_runtime(
                |rt, app| {
                    rt.server.resolve_confirmation(app, id, allow);
                    rt.switch.set(rt.server.wants_semantics());
                },
                app,
            );
        }))
        .is_ok()
}

/// Status for the app's MCP page (`None` when not installed on this thread).
pub fn status() -> Option<McpStats> {
    RUNTIME.with(|slot| {
        slot.try_borrow()
            .ok()
            .and_then(|slot| slot.as_ref().map(|rt| rt.server.stats()))
    })
}

/// Allowed tools and whether confirmation is on.
pub fn policy() -> Option<(Vec<String>, bool, bool)> {
    RUNTIME.with(|slot| {
        slot.try_borrow().ok().and_then(|slot| {
            slot.as_ref().map(|rt| {
                let c = rt.server.config();
                (c.allowed_tools.clone(), c.confirm_mutating, c.allow_capture)
            })
        })
    })
}

/// The audit log of the installed server.
pub fn audit() -> Option<iron_components::security::AuditLog> {
    RUNTIME.with(|slot| {
        slot.try_borrow()
            .ok()
            .and_then(|slot| slot.as_ref().map(|rt| rt.server.config().audit.clone()))
    })
}

/// Session token (for the HTTP transport) of the installed server.
pub fn token() -> Option<String> {
    RUNTIME.with(|slot| {
        slot.try_borrow()
            .ok()
            .and_then(|slot| slot.as_ref().map(|rt| rt.server.config().token.clone()))
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// A10: `drop_files` wrote its files in the temp folder and nothing ever
    /// deleted them.
    #[test]
    fn dropped_files_are_deleted_at_the_end_of_a_session_and_on_exit() -> Result<(), String> {
        let first = stash_file("one.txt", b"1".to_vec())?;
        let second = stash_file("two.txt", b"2".to_vec())?;
        assert!(std::path::Path::new(&first).is_file());
        // A drag taken away lets go of its own file only.
        release_stash(&first);
        assert!(!std::path::Path::new(&first).exists());
        assert!(std::path::Path::new(&second).is_file());
        // An agent's own path is not ours to delete.
        let theirs =
            std::env::temp_dir().join(format!("iron-mcp-theirs-{}.txt", std::process::id()));
        std::fs::write(&theirs, b"x").map_err(|e| e.to_string())?;
        release_stash(&theirs.to_string_lossy());
        assert!(theirs.is_file());
        let _ = std::fs::remove_file(&theirs);
        // Failed before (the folder was the process's: the end of a
        // server on another thread, as a test next to this one, deleted
        // this thread's files; the battery saw it once). One test only:
        // the app's exit below deletes every thread's files.
        std::thread::spawn(|| {
            let _ = stash_file("theirs.txt", b"3".to_vec());
            release_stashed_files();
        })
        .join()
        .map_err(|_| "the other thread panicked".to_owned())?;
        assert!(std::path::Path::new(&second).is_file());
        // The end of the session, or of the app, deletes the rest.
        cleanup_temp_files();
        assert!(!std::path::Path::new(&second).exists());
        assert!(!drops_dir().exists());
        // Nothing to delete is not an error.
        cleanup_temp_files();
        Ok(())
    }
}
