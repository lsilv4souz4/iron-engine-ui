//! Contract matrix of the system this binary is compiled for.
//!
//! Each row is a contract of `iron_platform` that the platform matrix
//! marks for this system
//! as implemented (`I`) or as an honest empty (`U`). An honest empty returns
//! "not supported" (`PlatformError::Unsupported`, `false` or `None`) and never
//! a fake success. Only the column of the compiling system runs here; the
//! other columns are checked on their own machines.
//! Native only: the wasm32 column is the browser's, and its dialogs and
//! history are not checked by this file.
#![cfg(not(target_arch = "wasm32"))]

use iron_platform::{MenuActionFn, OsFamily, PlatformServices};
use iron_platform_detect::{detect, platform_browser_history, platform_speech_recognizer};
use std::sync::Arc;

/// `true` for `I` (implemented), `false` for `U` (honest empty), for the
/// rows the matrix defines on this system. `None` when this system's column
/// has no row for the contract and nothing is asserted.
fn menu_bar_is_implemented(family: OsFamily) -> Option<bool> {
    match family {
        // Windows: `windows/services.rs:41` is `U`.
        OsFamily::Windows => Some(false),
        // macOS: the system menu bar is implemented.
        OsFamily::MacOs => Some(true),
        OsFamily::Linux | OsFamily::Android | OsFamily::Ios => Some(false),
        _ => None,
    }
}

fn speech_is_implemented(family: OsFamily) -> Option<bool> {
    match family {
        OsFamily::Windows => Some(true),
        OsFamily::MacOs | OsFamily::Linux | OsFamily::Ios => Some(false),
        // Android depends on the app's Kotlin bridge, not on the build.
        _ => None,
    }
}

fn gpu_budget_is_implemented(family: OsFamily) -> Option<bool> {
    match family {
        OsFamily::Windows | OsFamily::MacOs => Some(true),
        OsFamily::Linux | OsFamily::Android | OsFamily::Ios | OsFamily::Other => Some(false),
        _ => None,
    }
}

fn noop_action() -> MenuActionFn {
    Arc::new(|_: &str| {})
}

#[test]
fn the_menu_bar_of_this_system_is_implemented_or_an_honest_empty() {
    let services: PlatformServices = detect();
    let Some(implemented) = menu_bar_is_implemented(services.family) else {
        return;
    };
    assert_eq!(services.menu.is_supported(), implemented);
    if !implemented {
        // The empty row answers "not supported" and never a success.
        let installed = services.menu.install(&[], noop_action());
        assert!(
            matches!(&installed, Err(e) if e.is_unsupported()),
            "an honest empty menu bar must say unsupported, got {installed:?}"
        );
        let cleared = services.menu.clear();
        assert!(
            matches!(&cleared, Err(e) if e.is_unsupported()),
            "an honest empty menu bar must say unsupported, got {cleared:?}"
        );
    }
}

#[test]
fn the_speech_recognizer_of_this_system_is_implemented_or_an_honest_empty() {
    let Some(implemented) = speech_is_implemented(detect().family) else {
        return;
    };
    assert_eq!(platform_speech_recognizer().is_supported(), implemented);
}

#[test]
fn browser_history_is_an_honest_empty_on_every_native_system() {
    // Only the web has a session history; a native app has no address bar.
    let history = platform_browser_history();
    assert!(!history.is_supported());
    let pushed = history.push("/a", "");
    assert!(
        matches!(&pushed, Err(e) if e.is_unsupported()),
        "native history must say unsupported, got {pushed:?}"
    );
}

#[test]
fn the_gpu_budget_of_this_system_is_implemented_or_an_honest_empty() {
    let services = detect();
    let Some(implemented) = gpu_budget_is_implemented(services.family) else {
        return;
    };
    assert_eq!(services.memory.supports_gpu_budget(), implemented);
}

#[test]
fn the_services_of_this_system_name_their_platform_in_errors() {
    // A default "not supported" error carries this name: on a system with a
    // crate of its own it must be the system's, never the trait's placeholder.
    let services = detect();
    if services.family == OsFamily::Other {
        return;
    }
    for name in [
        services.clipboard.clipboard_platform(),
        services.dialogs.dialogs_platform(),
        services.window.window_platform(),
        services.process.process_platform(),
    ] {
        assert_ne!(name, "this platform", "a service of {:?}", services.family);
    }
}
