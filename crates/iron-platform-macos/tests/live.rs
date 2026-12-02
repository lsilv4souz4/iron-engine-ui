//! Live test of the native services on the main thread: a preference
//! change notice wakes the host, window queries answer
//! on the main thread, and a worker can run work on the main
//! thread (the dialog path); the menu bar installs, triggers and
//! removes items.
//! `cargo test -p iron-platform-macos -- --ignored`.

#[cfg(target_os = "macos")]
mod live {
    use iron_platform::{NativeCheck, NativeMenu, NativeMenuItem, NativeShortcut};
    use iron_platform_macos::live_test::{
        menu_item_state, menu_titles, on_main_plus_one, perform_menu_item,
        post_accessibility_change, pump, subscribe,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn until(done: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            pump(20);
            if done() {
                return true;
            }
        }
        false
    }

    fn action(id: &str, label: &str, enabled: bool, check: NativeCheck) -> NativeMenuItem {
        NativeMenuItem::Action {
            id: id.into(),
            label: label.into(),
            shortcut: Some(NativeShortcut {
                key: "s".into(),
                primary: true,
                shift: false,
                alt: false,
            }),
            enabled,
            check,
        }
    }

    /// Two installed menus, items triggered by AppKit, states and
    /// removal.
    fn menu_bar() -> Option<String> {
        let bar = iron_platform_macos::services().menu;
        if !bar.is_supported() {
            return Some("the menu bar is not supported on macOS".into());
        }
        let menus = vec![
            NativeMenu {
                label: "File".into(),
                enabled: true,
                items: vec![
                    action("save", "Save", true, NativeCheck::None),
                    NativeMenuItem::Separator,
                    action("print", "Print", false, NativeCheck::None),
                ],
            },
            NativeMenu {
                label: "View".into(),
                enabled: true,
                items: vec![
                    action("grid", "Grid", true, NativeCheck::Check(true)),
                    NativeMenuItem::Submenu {
                        label: "Export".into(),
                        enabled: true,
                        items: vec![action("pdf", "PDF", true, NativeCheck::None)],
                    },
                ],
            },
        ];
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = seen.clone();
        let on_action = Arc::new(move |id: &str| {
            if let Ok(mut seen) = sink.lock() {
                seen.push(id.to_owned());
            }
        });
        if let Err(error) = bar.install(&menus, on_action.clone()) {
            return Some(format!("install: {error}"));
        }
        let titles = menu_titles();
        // Without winit there is no application menu: File, View and Window.
        if titles.len() != 3 || !titles.starts_with(&["File".into(), "View".into()]) {
            return Some(format!("top-level menus: {titles:?}"));
        }
        if !perform_menu_item(&["File", "Save"]) || !perform_menu_item(&["View", "Export", "PDF"]) {
            return Some("item not found in the menu".into());
        }
        pump(50);
        let ids = seen.lock().map(|s| s.clone()).unwrap_or_default();
        if ids != ["save", "pdf"] {
            return Some(format!("on_action received {ids:?}"));
        }
        if menu_item_state(&["File", "Print"]) != Some((false, false)) {
            return Some("Print should be disabled".into());
        }
        if menu_item_state(&["View", "Grid"]) != Some((true, true)) {
            return Some("Grid should appear checked".into());
        }
        if let Err(error) = bar.install(menus.get(..1).unwrap_or_default(), on_action) {
            return Some(format!("reinstall: {error}"));
        }
        let titles = menu_titles();
        if titles.len() != 2 || titles.first().map(String::as_str) != Some("File") {
            return Some(format!(
                "reinstalling did not replace the menus: {titles:?}"
            ));
        }
        if let Err(error) = bar.clear() {
            return Some(format!("clear: {error}"));
        }
        let titles = menu_titles();
        if titles.len() != 1 || titles.iter().any(|t| t == "File") {
            return Some(format!("clear left {titles:?}"));
        }
        None
    }

    pub(super) fn run() -> Option<String> {
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        let subscription = subscribe(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        post_accessibility_change();
        if !until(|| wakes.load(Ordering::SeqCst) > 0) {
            return Some("the accessibility notification did not wake the host".into());
        }
        drop(subscription);
        let before = wakes.load(Ordering::SeqCst);
        post_accessibility_change();
        pump(200);
        if wakes.load(Ordering::SeqCst) != before {
            return Some("the dropped subscription still receives notices".into());
        }

        let window = iron_platform_macos::services().window;
        let Some(pointer) = window.pointer_screen() else {
            return Some("pointer_screen got no answer on the main thread".into());
        };
        // Some app (or the desktop) has a window under the pointer in most
        // cases; what matters is that the conversion does not fail.
        let _ = window.top_window_at(pointer);
        let _ = window.captured_window();

        let Some(handle) = iron_platform_macos::live_test::make_window() else {
            return Some("the test window was not created".into());
        };
        if window.set_capture_protection(handle, true).is_err()
            || iron_platform_macos::live_test::sharing_is_none(handle) != Some(true)
        {
            return Some("the capture protection was not applied".into());
        }
        if window.set_capture_protection(handle, false).is_err()
            || iron_platform_macos::live_test::sharing_is_none(handle) != Some(false)
        {
            return Some("the capture protection was not removed".into());
        }
        if window.request_attention(handle).is_err() {
            return Some("the attention request failed".into());
        }

        if let Some(failure) = menu_bar() {
            return Some(failure);
        }

        let worker = std::thread::spawn(|| on_main_plus_one(41));
        if !until(|| worker.is_finished()) {
            return Some("the worker did not return from the main thread".into());
        }
        match worker.join() {
            Ok(Some(42)) => None,
            other => Some(format!("main-thread dispatch: {other:?}")),
        }
    }
}

fn main() -> std::process::ExitCode {
    let ignored = std::env::args().any(|a| a == "--ignored" || a == "--include-ignored");
    println!("\nrunning 1 test");
    if !ignored || cfg!(not(target_os = "macos")) {
        println!("test live_native_services ... ignored, needs the main thread");
        println!("\ntest result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n");
        return std::process::ExitCode::SUCCESS;
    }
    #[cfg(target_os = "macos")]
    if let Some(failure) = live::run() {
        println!("test live_native_services ... FAILED\n\n{failure}");
        println!(
            "\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n"
        );
        return std::process::ExitCode::FAILURE;
    }
    println!("test live_native_services ... ok");
    println!("\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n");
    std::process::ExitCode::SUCCESS
}
