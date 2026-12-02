#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! URLs that come from outside (command line, another instance).

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_platform::incoming_url::{
    accept_incoming_url, decode_forwarded_urls, encode_forwarded_urls, hand_off_or_listen,
    url_arguments, InstanceChannel, InstanceId, InstanceRole, ListenOutcome, MemoryInstanceChannel,
    UnsupportedInstanceChannel, UrlRejection, UrlSchemes, MAX_FORWARDED_URLS,
    MAX_INCOMING_URL_BYTES,
};
use std::sync::{Arc, Mutex};

fn gallery() -> UrlSchemes {
    UrlSchemes::new(["iron-gallery"]).unwrap()
}

#[test]
fn schemes_are_checked_and_lowercased() {
    let schemes = UrlSchemes::new(["Iron-Gallery", "my.app+x"]).unwrap();
    assert!(schemes.contains("iron-gallery"));
    assert!(schemes.contains("IRON-GALLERY"));
    assert!(schemes.contains("my.app+x"));
    assert_eq!(
        schemes.iter().collect::<Vec<_>>(),
        ["iron-gallery", "my.app+x"]
    );
    for bad in ["", "1app", "my app", "a/b", "ação"] {
        assert!(UrlSchemes::new([bad]).is_err(), "{bad:?} must be refused");
    }
    // Schemes that belong to the browser or the system are never the app's.
    for reserved in ["http", "HTTPS", "file", "mailto", "javascript", "data"] {
        assert!(
            UrlSchemes::new([reserved]).is_err(),
            "{reserved} is reserved"
        );
    }
    assert!(UrlSchemes::new([&"a".repeat(65)]).is_err());
    assert!(UrlSchemes::default().is_empty());
}

#[test]
fn only_declared_schemes_get_in() {
    let uri = accept_incoming_url("iron-gallery://page/menus?x=1", &gallery()).unwrap();
    assert_eq!(uri.scheme(), Some("iron-gallery"));
    assert_eq!(uri.host(), Some("page"));
    assert_eq!(uri.path_segments().collect::<Vec<_>>(), ["menus"]);
    assert_eq!(uri.query_value("x").as_deref(), Some("1"));
    // The scheme is case-insensitive.
    assert!(accept_incoming_url("IRON-GALLERY://page/tabs", &gallery()).is_ok());

    assert_eq!(
        accept_incoming_url("https://example.com", &gallery()),
        Err(UrlRejection::UndeclaredScheme("https".into()))
    );
    assert_eq!(
        accept_incoming_url("other://x", &gallery()),
        Err(UrlRejection::UndeclaredScheme("other".into()))
    );
    assert_eq!(
        accept_incoming_url("/relative/path", &gallery()),
        Err(UrlRejection::NotAbsolute)
    );
    assert_eq!(
        accept_incoming_url("", &gallery()),
        Err(UrlRejection::Empty)
    );
    // Nothing gets in without a declared scheme.
    assert!(matches!(
        accept_incoming_url("iron-gallery://page/menus", &UrlSchemes::default()),
        Err(UrlRejection::UndeclaredScheme(_))
    ));
}

#[test]
fn untrusted_text_is_bounded_and_clean() {
    let long = format!("iron-gallery://page/{}", "a".repeat(MAX_INCOMING_URL_BYTES));
    assert_eq!(
        accept_incoming_url(&long, &gallery()),
        Err(UrlRejection::TooLong)
    );
    let fits = format!(
        "iron-gallery://p/{}",
        "a".repeat(MAX_INCOMING_URL_BYTES - "iron-gallery://p/".len())
    );
    assert!(accept_incoming_url(&fits, &gallery()).is_ok());
    for bad in [
        "iron-gallery://page/a b",
        "iron-gallery://page/a\nb",
        "iron-gallery://page/a\u{85}b",
        "iron-gallery://page/a\u{2028}b",
        "iron-gallery://page/\"x\"",
        "iron-gallery://host:99999/",
    ] {
        assert!(
            matches!(
                accept_incoming_url(bad, &gallery()),
                Err(UrlRejection::Malformed(_))
            ),
            "{bad:?} must be refused"
        );
    }
}

#[test]
fn launch_arguments_skip_options_and_plain_words() {
    let args = [
        "--mcp-http",
        "-v",
        "iron-gallery://page/menus",
        "readme",
        "C:\\file.txt",
        "other://x",
    ]
    .map(String::from);
    assert_eq!(
        url_arguments(args),
        ["iron-gallery://page/menus", "C:\\file.txt", "other://x"]
    );
}

#[test]
fn the_forward_message_round_trips_and_refuses_garbage() {
    let urls = vec!["iron-gallery://page/a".to_owned(), "x://y".to_owned()];
    let message = encode_forwarded_urls(&urls);
    assert_eq!(decode_forwarded_urls(&message), Some(urls));
    assert_eq!(
        decode_forwarded_urls(&encode_forwarded_urls(&[])),
        Some(vec![])
    );
    assert_eq!(decode_forwarded_urls(b"hello"), None);
    assert_eq!(decode_forwarded_urls(&[0xff, 0xfe]), None);
    // Too many URLs: the extra ones are not sent.
    let many: Vec<String> = (0..MAX_FORWARDED_URLS + 5)
        .map(|i| format!("a://{i}"))
        .collect();
    let decoded = decode_forwarded_urls(&encode_forwarded_urls(&many)).unwrap();
    assert_eq!(decoded.len(), MAX_FORWARDED_URLS);
    // URLs with a line break or too long are dropped when encoding.
    let odd = vec![
        "a://x\nb".to_owned(),
        format!("a://{}", "x".repeat(MAX_INCOMING_URL_BYTES)),
        "a://ok".to_owned(),
    ];
    assert_eq!(
        decode_forwarded_urls(&encode_forwarded_urls(&odd)),
        Some(vec!["a://ok".to_owned()])
    );
}

#[test]
fn instance_ids_are_short_and_safe() {
    assert!(InstanceId::new("iron-gallery").is_ok());
    assert!(InstanceId::new("com.example.App_2").is_ok());
    for bad in ["", "a/b", "a\\b", "a b", "..", "x:y", &"a".repeat(65)] {
        assert!(InstanceId::new(bad).is_err(), "{bad:?} must be refused");
    }
}

#[test]
fn the_second_instance_hands_off_and_the_first_listens() {
    let channel = MemoryInstanceChannel::default();
    let id = InstanceId::new("app").unwrap();
    let received = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let received = received.clone();
        Arc::new(move |bytes: Vec<u8>| received.lock().unwrap().push(bytes))
    };
    // Nobody is listening: the first instance becomes the primary.
    let first = hand_off_or_listen(&channel, &id, &["a://1".to_owned()], sink.clone());
    let InstanceRole::Primary(listener) = first else {
        panic!("the first instance must listen");
    };
    // A second listener is refused while the first one lives.
    assert!(matches!(
        channel.listen(&id, sink.clone()).unwrap(),
        ListenOutcome::AlreadyRunning
    ));
    // The second instance with a URL forwards it.
    let second = hand_off_or_listen(&channel, &id, &["a://2".to_owned()], sink.clone());
    assert!(matches!(second, InstanceRole::Forwarded));
    let got = received.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    assert_eq!(
        decode_forwarded_urls(&got[0]),
        Some(vec!["a://2".to_owned()])
    );
    // Without URLs a later instance runs on its own: nothing is sent.
    let third = hand_off_or_listen(&channel, &id, &[], sink.clone());
    assert!(matches!(third, InstanceRole::Alone));
    assert_eq!(received.lock().unwrap().len(), 1);
    // Another app id is another channel.
    let other = InstanceId::new("other").unwrap();
    assert!(matches!(
        hand_off_or_listen(&channel, &other, &["a://3".to_owned()], sink.clone()),
        InstanceRole::Primary(_)
    ));
    // Dropping the listener frees the name.
    drop(listener);
    assert!(!channel.forward(&id, b"x").unwrap());
}

#[test]
fn an_unsupported_platform_runs_alone() {
    let channel = UnsupportedInstanceChannel::new("test");
    let id = InstanceId::new("app").unwrap();
    let role = hand_off_or_listen(&channel, &id, &["a://1".to_owned()], Arc::new(|_| {}));
    assert!(matches!(role, InstanceRole::Alone));
    assert!(channel.forward(&id, b"x").unwrap_err().is_unsupported());
}

/// A channel whose `forward` and `listen` fail with a real error (not
/// "unsupported"): the handshake must not hide it behind "alone".
struct FailingChannel {
    on_forward: bool,
}

impl InstanceChannel for FailingChannel {
    fn forward(&self, _id: &InstanceId, _message: &[u8]) -> iron_platform::PlatformResult<bool> {
        if self.on_forward {
            Err(iron_platform::PlatformError::Failed(
                "socket refused".into(),
            ))
        } else {
            Ok(false)
        }
    }
    fn listen(
        &self,
        _id: &InstanceId,
        _sink: iron_platform::incoming_url::InstanceMessageSink,
    ) -> iron_platform::PlatformResult<ListenOutcome> {
        Err(iron_platform::PlatformError::Failed("bind refused".into()))
    }
}

#[test]
fn a_failing_channel_reports_its_error_apart_from_unsupported() {
    let id = InstanceId::new("app").unwrap();
    let urls = ["a://1".to_owned()];
    for on_forward in [true, false] {
        let channel = FailingChannel { on_forward };
        let role = hand_off_or_listen(&channel, &id, &urls, Arc::new(|_| {}));
        let InstanceRole::Failed(error) = role else {
            panic!("forward={on_forward}: the error was hidden: {role:?}");
        };
        assert!(!error.is_unsupported());
        assert!(error.to_string().contains("refused"), "{error}");
    }
    // "Unsupported" stays a quiet `Alone`: it is the normal answer of a
    // platform with no channel.
    let unsupported = UnsupportedInstanceChannel::new("test");
    let role = hand_off_or_listen(&unsupported, &id, &urls, Arc::new(|_| {}));
    assert!(matches!(role, InstanceRole::Alone));
}
