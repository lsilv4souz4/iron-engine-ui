#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The URL scheme registration as data (nothing is written to the
//! registry here) and, on Windows, the single-instance named pipe for real.

use iron_platform_windows::url_scheme::{RegistryValue, UrlSchemeRegistration};
use std::path::PathBuf;

fn exe() -> PathBuf {
    PathBuf::from(r"C:\Program Files\Iron Gallery\iron-gallery.exe")
}

#[test]
fn the_scheme_keys_live_under_hkcu_classes() {
    let registration = UrlSchemeRegistration::new("Iron-Gallery", exe())
        .unwrap()
        .with_description("Iron Gallery link");
    assert_eq!(registration.scheme(), "iron-gallery");
    assert_eq!(
        registration.registry_key(),
        r"Software\Classes\iron-gallery"
    );
    let values = registration.registry_values();
    let value = |key: &str, name: Option<&str>| {
        values
            .iter()
            .find(|v| v.key == key && v.name.as_deref() == name)
            .map(|v| v.data.clone())
    };
    let root = r"Software\Classes\iron-gallery";
    assert_eq!(value(root, None).as_deref(), Some("URL:Iron Gallery link"));
    assert_eq!(value(root, Some("URL Protocol")).as_deref(), Some(""));
    assert_eq!(
        value(&format!(r"{root}\DefaultIcon"), None).as_deref(),
        Some(r#""C:\Program Files\Iron Gallery\iron-gallery.exe",0"#)
    );
    assert_eq!(
        value(&format!(r"{root}\shell\open\command"), None).as_deref(),
        Some(r#""C:\Program Files\Iron Gallery\iron-gallery.exe" "%1""#)
    );
    assert_eq!(values.len(), 4);
    assert!(values
        .iter()
        .all(|v: &RegistryValue| v.key.starts_with(root)));
}

#[test]
fn a_custom_icon_and_a_default_description() {
    let registration = UrlSchemeRegistration::new("myapp", exe())
        .unwrap()
        .with_icon(PathBuf::from(r"C:\icons\app.ico"), 2);
    let values = registration.registry_values();
    assert!(values
        .iter()
        .any(|v| v.key.ends_with("DefaultIcon") && v.data == r#""C:\icons\app.ico",2"#));
    assert!(values
        .iter()
        .any(|v| v.name.is_none() && v.key == r"Software\Classes\myapp" && v.data == "URL:myapp"));
}

#[test]
fn bad_schemes_and_paths_are_refused() {
    // An empty or odd scheme would name `Software\Classes` itself or another key.
    for scheme in ["", "a\\b", "..", "http", "my app"] {
        assert!(
            UrlSchemeRegistration::new(scheme, exe()).is_err(),
            "{scheme:?} must be refused"
        );
    }
    assert!(UrlSchemeRegistration::new("myapp", PathBuf::from("relative.exe")).is_err());
    assert!(UrlSchemeRegistration::new("myapp", PathBuf::from(r#"C:\a"b.exe"#)).is_err());
    assert!(UrlSchemeRegistration::new("myapp", PathBuf::from("C:\\a\nb.exe")).is_err());
    let registration = UrlSchemeRegistration::new("myapp", exe()).unwrap();
    assert!(registration
        .clone()
        .with_icon(PathBuf::from(r#"C:\"x".ico"#), 0)
        .registry_values()
        .iter()
        .all(|v| !v.data.contains(r#"\"x""#)));
}

#[cfg(target_os = "windows")]
mod pipe {
    use iron_platform::incoming_url::{
        decode_forwarded_urls, encode_forwarded_urls, hand_off_or_listen, InstanceChannel,
        InstanceId, InstanceRole, ListenOutcome, MAX_FORWARD_MESSAGE_BYTES,
    };
    use iron_platform_windows::PipeInstanceChannel;
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::Duration;

    fn unique_id(tag: &str) -> InstanceId {
        InstanceId::new(&format!(
            "iron-test-{tag}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
                % 1_000_000_000
        ))
        .unwrap()
    }

    #[test]
    fn the_pipe_name_is_per_user_session_and_app() {
        let id = InstanceId::new("iron-gallery").unwrap();
        let name = PipeInstanceChannel::pipe_name(&id).unwrap();
        assert!(name.starts_with(r"\\.\pipe\iron-instance-iron-gallery-S-1-"));
        assert!(name.len() < 256);
        assert_eq!(name, PipeInstanceChannel::pipe_name(&id).unwrap());
    }

    #[test]
    fn a_second_run_hands_its_urls_to_the_first() {
        let channel = PipeInstanceChannel::new();
        let id = unique_id("handoff");
        // Nobody listens yet.
        assert!(!channel.forward(&id, b"x").unwrap());
        let (tx, rx) = mpsc::channel();
        let sink = Arc::new(move |bytes: Vec<u8>| {
            let _ = tx.send(bytes);
        });
        let listener = match channel.listen(&id, sink.clone()).unwrap() {
            ListenOutcome::Listening(listener) => listener,
            ListenOutcome::AlreadyRunning => panic!("the name was free"),
        };
        // The name is taken now.
        assert!(matches!(
            channel.listen(&id, sink.clone()).unwrap(),
            ListenOutcome::AlreadyRunning
        ));
        for n in 0..3 {
            let urls = vec![format!("iron-gallery://page/{n}")];
            let role = hand_off_or_listen(&channel, &id, &urls, sink.clone());
            assert!(matches!(role, InstanceRole::Forwarded), "message {n}");
            let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(decode_forwarded_urls(&got), Some(urls));
        }
        // An oversized message is refused by the sender...
        let huge = vec![b'a'; MAX_FORWARD_MESSAGE_BYTES + 1];
        assert!(channel.forward(&id, &huge).is_err());
        // ...and the listener still works afterwards.
        let urls = vec!["iron-gallery://page/after".to_owned()];
        assert!(channel.forward(&id, &encode_forwarded_urls(&urls)).unwrap());
        let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(decode_forwarded_urls(&got), Some(urls));
        // Dropping the listener frees the name.
        drop(listener);
        let mut freed = false;
        for _ in 0..50 {
            if !channel.forward(&id, b"x").unwrap_or(true) {
                freed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(freed, "the pipe must go away with its listener");
        assert!(
            rx.try_recv().is_err(),
            "nothing was delivered after the drop"
        );
    }
}
