//! Hot reload phase 1: the dev-state protocol between `iron-dev` and the app.
//!
//! `iron-dev` starts the app with two variables:
//!
//! - `IRON_DEV_SNAPSHOT=<file>`: where the state snapshot lives
//!   ([`StateSnapshot::to_text`](iron_engine_core::core::graph::StateSnapshot::to_text)).
//! - `IRON_DEV_PROTOCOL=stdin`: the app's standard input is the control
//!   channel. One command per line: `save` writes the snapshot and answers
//!   `iron-dev:saved` on stdout; `quit` (or end of input, when `iron-dev`
//!   closes the pipe) writes it and ends the event loop.
//!
//! The snapshot holds every named signal and dev slot
//! ([`capture_state`](iron_engine_core::core::hot_state::capture_state): values,
//! named scroll states, selections) plus three host entries: `@window`
//! (`x,y,width,height`, physical pixels), `@focus` (position of the focused
//! widget in the focus order) and `@theme` (`dark,#seed`). At startup
//! `install` (called by `WinitApp::try_run`) reads the file, applies the host entries and restores the rest
//! (entries for signals created later stay pending; entries whose type
//! changed are discarded and reported). After the first presented frame the
//! app prints `iron-dev:ready`, which `iron-dev` uses to measure the
//! edit → state-restored time.
//!
//! Zero idle work: the stdin thread blocks in `read_line` (no polling) and
//! exists only when `iron-dev` asked for it. Release builds and the browser
//! compile all of this out: `install` and [`persist_state`] are empty.

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
mod imp {
    use iron_engine_core::core::conductor::{current_main_handle, MainContext};
    use iron_engine_core::core::graph::StateSnapshot;
    use std::cell::Cell;
    use std::io::{BufRead, Write};
    use std::path::{Path, PathBuf};

    iron_thread_store::thread_store! {
        static READY_PENDING: Cell<bool> = const { Cell::new(false) };
    }

    fn snapshot_path() -> Option<PathBuf> {
        std::env::var_os("IRON_DEV_SNAPSHOT").map(PathBuf::from)
    }

    /// Host entries pulled out of a snapshot before the generic restore.
    #[derive(Debug, Default, PartialEq)]
    pub(crate) struct HostEntries {
        pub window: Option<[i32; 4]>,
        pub focus: Option<usize>,
        pub theme: Option<(bool, Option<u32>)>,
    }

    pub(crate) fn split_host_entries(snapshot: &StateSnapshot) -> (HostEntries, StateSnapshot) {
        let mut host = HostEntries::default();
        let mut rest = StateSnapshot::default();
        for (name, text) in snapshot.entries() {
            match name.as_str() {
                "@window" => {
                    let parts: Vec<i32> = text.split(',').filter_map(|p| p.parse().ok()).collect();
                    if let [x, y, w, h] = parts.as_slice() {
                        host.window = Some([*x, *y, *w, *h]);
                    }
                }
                "@focus" => host.focus = text.parse().ok(),
                "@theme" => {
                    let mut parts = text.split(',');
                    let dark = parts.next().and_then(|d| d.parse().ok());
                    let seed = parts
                        .next()
                        .and_then(|s| s.strip_prefix('#'))
                        .and_then(|s| u32::from_str_radix(s, 16).ok());
                    host.theme = dark.map(|d| (d, seed));
                }
                _ => rest.insert(name.clone(), text.clone()),
            }
        }
        (host, rest)
    }

    pub(crate) fn capture(ctx: &dyn MainContext) -> StateSnapshot {
        let mut snapshot = iron_engine_core::core::hot_state::capture_state();
        if let Some([x, y, w, h]) = ctx.window_geometry() {
            snapshot.insert("@window".into(), format!("{x},{y},{w},{h}"));
        }
        if let Some(index) = ctx.focus_path() {
            snapshot.insert("@focus".into(), index.to_string());
        }
        let theme = ctx.theme();
        snapshot.insert(
            "@theme".into(),
            format!("{},#{:08x}", theme.is_dark(), theme.seed_color().0),
        );
        snapshot
    }

    fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    fn save(ctx: &dyn MainContext) -> bool {
        let Some(path) = snapshot_path() else {
            return false;
        };
        let snapshot = capture(ctx);
        match write_atomically(&path, &snapshot.to_text()) {
            Ok(()) => true,
            Err(error) => {
                eprintln!("[iron dev] cannot write {}: {error}", path.display());
                false
            }
        }
    }

    pub(crate) fn install(app: &mut crate::WinitApp) {
        let Some(path) = snapshot_path() else {
            return;
        };
        if let Some(snapshot) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| StateSnapshot::from_text(&t))
        {
            let (host, rest) = split_host_entries(&snapshot);
            app.apply_dev_host_entries(host.window, host.theme);
            if let Some(index) = host.focus {
                iron_engine_core::core::interaction::request_focus_path(index);
            }
            let report = iron_engine_core::core::hot_state::restore_state(&rest);
            eprintln!(
                "[iron dev] state restored: {} now, {} pending{}",
                report.restored,
                report.pending,
                if report.mismatched.is_empty() {
                    String::new()
                } else {
                    format!(
                        ", discarded (type changed): {}",
                        report.mismatched.join(", ")
                    )
                }
            );
        }
        READY_PENDING.with(|r| r.set(true));
        if std::env::var("IRON_DEV_PROTOCOL").as_deref() == Ok("stdin") {
            spawn_stdin_channel();
        }
    }

    fn spawn_stdin_channel() {
        let Some(handle) = current_main_handle() else {
            return;
        };
        let _ = iron_engine_runtime::conductor::spawn_dedicated("iron-dev-protocol", move || {
            let stdin = std::io::stdin();
            let mut line = String::new();
            loop {
                line.clear();
                let quit = match stdin.lock().read_line(&mut line) {
                    Ok(0) | Err(_) => true,
                    Ok(_) => line.trim() == "quit",
                };
                if !quit && line.trim() != "save" {
                    continue;
                }
                let posted = handle.post(move |ctx| {
                    let saved = save(ctx);
                    if quit {
                        ctx.request_exit();
                    } else if saved {
                        println!("iron-dev:saved");
                        let _ = std::io::stdout().flush();
                    }
                });
                if quit || posted.is_err() {
                    break;
                }
            }
        });
    }

    pub(crate) fn after_present() {
        if READY_PENDING.with(|r| r.replace(false)) {
            println!("iron-dev:ready");
            let _ = std::io::stdout().flush();
        }
    }

    pub(crate) fn persist_state() -> bool {
        if snapshot_path().is_none() {
            return false;
        }
        current_main_handle().is_some_and(|h| {
            h.post(|ctx| {
                save(ctx);
            })
            .is_ok()
        })
    }
}

/// Reads the `iron-dev` snapshot and starts the control channel (see the
/// module docs). Called by [`WinitApp::try_run`](crate::WinitApp::try_run);
/// does nothing unless `IRON_DEV_SNAPSHOT` is set, and nothing at all in
/// release or browser builds.
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
pub(crate) fn install(app: &mut crate::WinitApp) {
    imp::install(app);
}
/// Release/browser build: no dev-state protocol.
#[cfg(not(all(debug_assertions, not(target_arch = "wasm32"))))]
pub(crate) fn install(_app: &mut crate::WinitApp) {}

/// After a presented frame: the first one after [`install`] prints
/// `iron-dev:ready`.
#[inline]
pub(crate) fn after_present() {
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    imp::after_present();
}

/// Writes the dev snapshot now (from any code on the UI thread), when the app
/// runs under `iron-dev`. Returns whether a save was scheduled; always
/// `false` in release and browser builds.
pub fn persist_state() -> bool {
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    {
        imp::persist_state()
    }
    #[cfg(not(all(debug_assertions, not(target_arch = "wasm32"))))]
    {
        false
    }
}

#[cfg(all(test, debug_assertions, not(target_arch = "wasm32")))]
mod tests {
    use super::imp::{split_host_entries, HostEntries};
    use iron_engine_core::core::graph::StateSnapshot;

    #[test]
    fn host_entries_are_split_from_the_generic_state() {
        let mut snap = StateSnapshot::default();
        snap.insert("@window".into(), "10,-20,800,600".into());
        snap.insert("@focus".into(), "3".into());
        snap.insert("@theme".into(), "true,#ff6750a4".into());
        snap.insert("@scroll/a".into(), "0,12".into());
        snap.insert("page".into(), "home".into());
        let (host, rest) = split_host_entries(&snap);
        assert_eq!(
            host,
            HostEntries {
                window: Some([10, -20, 800, 600]),
                focus: Some(3),
                theme: Some((true, Some(0xff6750a4))),
            }
        );
        assert_eq!(rest.len(), 2);
        assert_eq!(rest.get("@scroll/a"), Some("0,12"));
    }
}
