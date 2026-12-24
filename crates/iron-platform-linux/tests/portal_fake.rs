//! Fake XDG portal on the real session bus: this connection takes the name
//! `org.freedesktop.portal.Desktop` and answers `Settings.ReadAll`,
//! `FileChooser.OpenFile` and `version`, emitting `SettingChanged` and
//! `Request.Response` like the real portal. That way reading, subscription and
//! the chooser go through the crate's real D-Bus path.
//!
//! Runs only on Linux, with a session bus and with the name free (on a
//! desktop with a real portal the test has nothing to verify and exits).
#![cfg(target_os = "linux")]

use iron_platform::{PickRequest, PickTarget};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedObjectPath, Value};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";

fn read_all_reply() -> HashMap<&'static str, HashMap<&'static str, Value<'static>>> {
    let appearance = HashMap::from([
        ("color-scheme", Value::from(1u32)),
        ("accent-color", Value::from((1.0f64, 0.0f64, 0.0f64))),
        ("contrast", Value::from(1u32)),
    ]);
    let gnome = HashMap::from([
        ("text-scaling-factor", Value::from(1.5f64)),
        ("enable-animations", Value::from(false)),
    ]);
    HashMap::from([
        ("org.freedesktop.appearance", appearance),
        ("org.gnome.desktop.interface", gnome),
    ])
}

/// Serves the fake portal calls until the test process ends.
fn serve(conn: Connection) {
    for message in MessageIterator::from(&conn) {
        let Ok(message) = message else { break };
        if message.message_type() != Type::MethodCall {
            continue;
        }
        let header = message.header();
        let member = header.member().map(|m| m.to_string()).unwrap_or_default();
        let _ = match member.as_str() {
            "ReadAll" => conn.reply(&header, &read_all_reply()),
            "Get" => conn.reply(&header, &Value::from(4u32)),
            "OpenFile" => {
                let body = message.body();
                let Ok((_, _, options)) =
                    body.deserialize::<(String, String, HashMap<String, Value>)>()
                else {
                    continue;
                };
                let token = match options.get("handle_token") {
                    Some(Value::Str(token)) => token.to_string(),
                    _ => continue,
                };
                let sender = header
                    .sender()
                    .map(|s| s.trim_start_matches(':').replace('.', "_"))
                    .unwrap_or_default();
                let handle = format!("{PATH}/request/{sender}/{token}");
                let Ok(path) = OwnedObjectPath::try_from(handle.clone()) else {
                    continue;
                };
                let _ = conn.reply(&header, &path);
                let directory = matches!(options.get("directory"), Some(Value::Bool(true)));
                let uris = if directory {
                    vec!["file:///tmp/a%20b".to_owned(), "file:///tmp/c".to_owned()]
                } else {
                    vec!["file:///tmp/x.json".to_owned()]
                };
                let results = HashMap::from([("uris", Value::from(uris))]);
                conn.emit_signal(
                    None::<&str>,
                    &path,
                    "org.freedesktop.portal.Request",
                    "Response",
                    &(0u32, results),
                )
            }
            _ => Ok(()),
        };
    }
}

fn emit_change(conn: &Connection, namespace: &str, key: &str) {
    let _ = conn.emit_signal(
        None::<&str>,
        PATH,
        SETTINGS,
        "SettingChanged",
        &(namespace, key, Value::from(0u32)),
    );
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

/// Process threads with the given name (`/proc/self/task/*/comm`).
fn threads_named(prefix: &str) -> usize {
    std::fs::read_dir("/proc/self/task")
        .map(|tasks| {
            tasks
                .flatten()
                .filter(|task| {
                    std::fs::read_to_string(task.path().join("comm"))
                        .is_ok_and(|name| name.starts_with(prefix))
                })
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn reads_subscribes_and_picks_through_a_fake_portal() {
    let Ok(conn) = Connection::session() else {
        eprintln!("SKIPPED (no session bus): the portal cannot be simulated");
        return;
    };
    if conn.request_name(DEST).is_err() {
        // A real portal is present: nothing to simulate.
        eprintln!("SKIPPED (real portal present): the portal cannot be simulated");
        return;
    }
    let server = conn.clone();
    std::thread::spawn(move || serve(server));
    let services = iron_platform_linux::services();

    // Read: everything comes from the fake portal.
    let prefs = services.preferences.read().unwrap_or_default();
    assert_eq!(prefs.color_scheme, Some(iron_platform::ColorScheme::Dark));
    assert_eq!(prefs.accent, Some([255, 0, 0]));
    assert_eq!(prefs.high_contrast, Some(true));
    assert_eq!(prefs.reduced_motion, Some(true));
    assert_eq!(prefs.text_scale, Some(1.5));

    // Subscription: only preference keys wake it; dropping stops everything.
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let subscription = services.preferences.subscribe(
        0,
        Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }),
    );
    assert!(
        subscription.is_ok(),
        "subscribing through the portal failed"
    );
    assert_eq!(threads_named("iron-preferenc"), 1);
    emit_change(&conn, "org.gnome.desktop.interface", "clock-format");
    emit_change(&conn, "org.freedesktop.appearance", "color-scheme");
    assert!(wait_until(Duration::from_secs(5), || wakes
        .load(Ordering::SeqCst)
        >= 1));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    drop(subscription);
    assert!(
        wait_until(Duration::from_secs(5), || threads_named("iron-preferenc")
            == 0),
        "the subscription thread stayed alive after the drop"
    );
    emit_change(&conn, "org.freedesktop.appearance", "color-scheme");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);

    // Picker: several folders and one file, with decoded URIs.
    let folders = services.dialogs.pick(&PickRequest {
        target: PickTarget::Folders,
        multiple: true,
        ..PickRequest::default()
    });
    assert_eq!(
        folders.ok(),
        Some(vec![PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/c")])
    );
    let file = services
        .dialogs
        .open_file(&iron_platform::FileDialogRequest {
            title: "Open".into(),
            filters: vec![("JSON".into(), "*.json".into())],
            ..Default::default()
        });
    assert_eq!(file.ok().flatten(), Some(PathBuf::from("/tmp/x.json")));
    let _ = conn.release_name(DEST);
}
