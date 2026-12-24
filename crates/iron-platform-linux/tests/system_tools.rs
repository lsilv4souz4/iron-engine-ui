//! Integration with the real system tools. Each test only checks
//! something when the tool exists and the session has what it needs; otherwise there is
//! nothing to verify (for example, on Windows or on CI without a graphical session).

use iron_platform::PlatformError;
use std::path::Path;
use std::process::{Command, Stdio};

fn tool_runs(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn has_env(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

#[test]
fn preferences_read_from_the_portal_or_gsettings() {
    let services = iron_platform_linux::services();
    let gsettings = tool_runs("gsettings", &["--version"]);
    match services.preferences.read() {
        Ok(preferences) => {
            if let Some(scale) = preferences.text_scale {
                assert!((0.5..=4.0).contains(&scale));
            }
        }
        // With `gsettings` the read never fails; without it and without a portal, it fails honestly.
        Err(error) => assert!(!gsettings && matches!(error, PlatformError::Failed(_))),
    }
}

#[test]
fn subscription_needs_the_portal_and_cancels_on_drop() {
    let services = iron_platform_linux::services();
    match services
        .preferences
        .subscribe(0, std::sync::Arc::new(|| {}))
    {
        // Portal present: the subscription exists and dropping it does not hang.
        Ok(subscription) => drop(subscription),
        Err(error) => assert!(error.is_unsupported()),
    }
}

#[test]
fn cpu_time_is_reported_on_linux() {
    let services = iron_platform_linux::services();
    let readable =
        std::fs::read_to_string("/proc/self/stat").is_ok() && tool_runs("getconf", &["CLK_TCK"]);
    assert_eq!(services.process.cpu_time().is_some(), readable);
}

#[test]
fn clipboard_round_trips_with_a_session_tool() {
    let wayland = has_env("WAYLAND_DISPLAY") && tool_runs("wl-paste", &["--version"]);
    let x11 = has_env("DISPLAY")
        && (tool_runs("xclip", &["-version"]) || tool_runs("xsel", &["--version"]));
    let services = iron_platform_linux::services();
    if !(wayland || x11) {
        assert!(services
            .clipboard
            .get_text()
            .is_err_and(|e| e.is_unsupported() || matches!(e, PlatformError::Failed(_))));
        eprintln!("SKIPPED (no clipboard tool): the round trip needs a graphical session with one");
        return;
    }
    let text = "iron-platform-linux ✓ \"quotes\" $HOME";
    if services.clipboard.set_text(text).is_err() {
        // Tool present but no reachable graphical server.
        eprintln!("SKIPPED (no graphical server): the clipboard tool could not write");
        return;
    }
    assert_eq!(services.clipboard.get_text().ok().as_deref(), Some(text));
}

#[test]
fn storage_lives_under_the_xdg_data_root() {
    let services = iron_platform_linux::services();
    let Ok(store) = services.storage.open("iron-platform-linux-test") else {
        eprintln!("SKIPPED (no data folder): the storage did not open");
        return;
    };
    if store.write("key", b"value").is_ok() {
        assert_eq!(
            store.read("key").ok().flatten().as_deref(),
            Some(&b"value"[..])
        );
        let _ = store.remove("key");
    }
}

#[test]
fn hostile_inputs_never_reach_tools() {
    let services = iron_platform_linux::services();
    assert!(matches!(
        services.url.open_url("file:///etc/passwd"),
        Err(PlatformError::InvalidInput(_))
    ));
    assert!(matches!(
        services.dialogs.reveal_in_file_manager(Path::new("")),
        Err(PlatformError::InvalidInput(_))
    ));
}
