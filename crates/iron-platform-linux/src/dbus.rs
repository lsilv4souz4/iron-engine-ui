//! Talks to the XDG portal over the session bus (`zbus`, blocking
//! API): reading `org.freedesktop.portal.Settings`, subscribing to the
//! `SettingChanged` signal, and the `org.freedesktop.portal.FileChooser` picker.
//!
//! Outside Linux there is no bus: the module answers "portal absent" and
//! the caller falls back to the alternative (`gsettings`, `zenity`, `kdialog`).

pub(crate) use imp::{file_chooser, read_settings, watch_settings, Watch};

#[cfg(target_os = "linux")]
mod imp {
    use crate::portal::{ChooserOutcome, ChooserRequest, Setting, Settings};
    use iron_platform::{PlatformError, PlatformResult, WakeFn};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;
    use std::time::Duration;
    use zbus::blocking::{connection, Connection, MessageIterator, Proxy};
    use zbus::message::Type;
    use zbus::proxy::CacheProperties;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
    use zbus::MatchRule;

    const DEST: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const SETTINGS: &str = "org.freedesktop.portal.Settings";
    const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
    const REQUEST: &str = "org.freedesktop.portal.Request";

    /// Timeout for read calls (`gdbus` used 2 s).
    const READ_TIMEOUT: Duration = Duration::from_secs(3);
    /// Timeout for each D-Bus call, including the one that *opens* the picker
    /// (portal activation included) and `Request.Close`.
    const CALL_TIMEOUT: Duration = Duration::from_secs(10);
    /// How long the picker may stay open waiting for the user. Generous on
    /// purpose: it only exists so a portal that died or hung without closing
    /// the socket cannot hold the dialog thread forever.
    const ANSWER_TIMEOUT: Duration = Duration::from_secs(15 * 60);

    fn connect(timeout: Duration) -> Option<Connection> {
        connection::Builder::session()
            .ok()?
            .method_timeout(timeout)
            .build()
            .ok()
    }

    fn proxy<'a>(conn: &Connection, path: String, interface: &'static str) -> Option<Proxy<'a>> {
        zbus::blocking::proxy::Builder::<Proxy<'a>>::new(conn)
            .destination(DEST)
            .ok()?
            .path(path)
            .ok()?
            .interface(interface)
            .ok()?
            .cache_properties(CacheProperties::No)
            .build()
            .ok()
    }

    /// D-Bus value in [`Setting`], stripping nested variants (the old `Read`
    /// wraps the value twice).
    pub(super) fn setting(value: &Value<'_>) -> Setting {
        match value {
            Value::Value(inner) => setting(inner),
            Value::U32(v) => Setting::Uint(*v),
            Value::I32(v) => u32::try_from(*v).map_or(Setting::Other, Setting::Uint),
            Value::F64(v) => Setting::Double(*v),
            Value::Bool(v) => Setting::Bool(*v),
            Value::Str(v) => Setting::Text(v.to_string()),
            Value::Structure(s) => s
                .fields()
                .iter()
                .map(|f| match f {
                    Value::F64(d) => Some(*d),
                    _ => None,
                })
                .collect::<Option<Vec<f64>>>()
                .map_or(Setting::Other, Setting::Doubles),
            Value::Array(a) => a
                .inner()
                .iter()
                .map(|v| match v {
                    Value::Str(s) => Some(s.to_string()),
                    _ => None,
                })
                .collect::<Option<Vec<String>>>()
                .map_or(Setting::Other, Setting::Texts),
            _ => Setting::Other,
        }
    }

    /// `ReadAll` on the `namespaces`; `None` without a bus or without a portal.
    pub(crate) fn read_settings(namespaces: &[&str]) -> Option<Settings> {
        let conn = connect(READ_TIMEOUT)?;
        let settings = proxy(&conn, PATH.into(), SETTINGS)?;
        let all: HashMap<String, HashMap<String, OwnedValue>> =
            settings.call("ReadAll", &(namespaces,)).ok()?;
        Some(
            all.into_iter()
                .flat_map(|(namespace, keys)| {
                    keys.into_iter()
                        .map(move |(key, value)| (namespace.clone(), key, setting(&value)))
                })
                .collect(),
        )
    }

    /// Live subscription to `SettingChanged`. Dropping it closes the subscription's
    /// own connection: the signal iterator ends and the thread exits.
    pub(crate) struct Watch {
        conn: Connection,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl std::fmt::Debug for Watch {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Watch")
                .field("stopped", &self.stop.load(Ordering::Relaxed))
                .finish_non_exhaustive()
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            // Closing the socket wakes the thread parked in the iterator, which
            // ends; there is no `join`, so the UI thread never blocks.
            let _ = self.conn.clone().close();
            let _ = self.thread.take();
        }
    }

    /// Subscribes to `SettingChanged` and calls `wake` for each key that
    /// `watched(namespace, key)` accepts. One thread per subscription,
    /// parked on the socket while nothing changes (no polling or timer).
    pub(crate) fn watch_settings(
        watched: fn(&str, &str) -> bool,
        wake: WakeFn,
    ) -> PlatformResult<Watch> {
        let unsupported = || {
            PlatformError::unsupported(
                "preferences change notification without the portal org.freedesktop.portal.Settings",
                "linux",
            )
        };
        // Own connection: closing it ends only this subscription.
        let conn = connect(READ_TIMEOUT).ok_or_else(unsupported)?;
        let settings = proxy(&conn, PATH.into(), SETTINGS).ok_or_else(unsupported)?;
        // The match rule is added before the check: nothing is lost between the two.
        let signals = settings
            .receive_signal("SettingChanged")
            .map_err(|_| unsupported())?;
        let probe: Result<HashMap<String, HashMap<String, OwnedValue>>, _> =
            settings.call("ReadAll", &(&["org.freedesktop.appearance"][..],));
        if probe.is_err() {
            return Err(unsupported());
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        // A counted thread of the conductor.
        let thread =
            iron_engine_runtime::conductor::spawn_dedicated("iron-preferences-portal", move || {
                let _keep = settings;
                for message in signals {
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }
                    let body = message.body();
                    let Ok((namespace, key, _)) =
                        body.deserialize::<(String, String, OwnedValue)>()
                    else {
                        continue;
                    };
                    if watched(&namespace, &key) && !stopped.load(Ordering::Acquire) {
                        wake();
                    }
                }
            })
            .map_err(|e| PlatformError::Failed(format!("preferences thread: {e}")))?;
        Ok(Watch {
            conn,
            stop,
            thread: Some(thread),
        })
    }

    fn options(request: &ChooserRequest, token: &str) -> HashMap<&'static str, Value<'static>> {
        let mut options = HashMap::new();
        options.insert("handle_token", Value::from(token.to_owned()));
        options.insert("modal", Value::from(true));
        if !request.folder.is_empty() {
            options.insert("current_folder", Value::from(request.folder.clone()));
        }
        if request.save {
            if let Some(name) = &request.name {
                options.insert("current_name", Value::from(name.clone()));
            }
        } else {
            options.insert("multiple", Value::from(request.multiple));
            if request.directory {
                options.insert("directory", Value::from(true));
            }
        }
        if !request.filters.is_empty() {
            options.insert("filters", Value::from(request.filters.clone()));
        }
        options
    }

    static NEXT_TOKEN: AtomicU64 = AtomicU64::new(0);

    fn response(message: &zbus::Message) -> ChooserOutcome {
        let body = message.body();
        match body.deserialize::<(u32, HashMap<String, OwnedValue>)>() {
            Ok((code, results)) => {
                let uris = match results.get("uris").map(|v| setting(v)) {
                    Some(Setting::Texts(uris)) => uris,
                    _ => Vec::new(),
                };
                ChooserOutcome::Answered(code, uris)
            }
            Err(e) => ChooserOutcome::Broken(format!("unreadable portal response: {e}")),
        }
    }

    /// Opens the portal picker and waits for the `Response` signal. `Unavailable`
    /// when there is no portal, the portal does not have `FileChooser`, or the
    /// version cannot pick folders. Every wait has a deadline: [`CALL_TIMEOUT`]
    /// for each call and [`ANSWER_TIMEOUT`] for the user's answer.
    pub(crate) fn file_chooser(request: &ChooserRequest) -> ChooserOutcome {
        file_chooser_within(request, ANSWER_TIMEOUT)
    }

    /// [`file_chooser`] with the answer deadline as a parameter (tests).
    ///
    /// Invariants:
    /// 1. The `Response` subscription (`Request.Response` sent by the portal
    ///    name, no path filter) exists before the call, so an answer that
    ///    comes at once is queued, never lost. That also covers an old portal
    ///    that ignores `handle_token` and returns another path: the queued
    ///    messages are filtered by the handle the call returned.
    /// 2. The blocking iterator is read by one helper thread that sends the
    ///    outcome through a channel; the caller waits on the channel with the
    ///    deadline (zbus' blocking iterator has no timeout of its own).
    /// 3. At the deadline the caller sends `Request.Close()` for the handle and
    ///    closes the connection, which ends the iterator and so the helper
    ///    thread. Nothing waits for a `Response` after `Close`.
    pub(super) fn file_chooser_within(
        request: &ChooserRequest,
        answer_timeout: Duration,
    ) -> ChooserOutcome {
        let Some(conn) = connect(CALL_TIMEOUT) else {
            return ChooserOutcome::Unavailable;
        };
        let Some(chooser) = proxy(&conn, PATH.into(), CHOOSER) else {
            return ChooserOutcome::Unavailable;
        };
        // Reading `version` also confirms that the interface exists.
        let Ok(version) = chooser.get_property::<u32>("version") else {
            return ChooserOutcome::Unavailable;
        };
        if request.directory && version < 3 {
            return ChooserOutcome::Unavailable;
        }
        let token = format!(
            "iron_{}_{}",
            std::process::id(),
            NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)
        );
        // Subscribes to every `Request.Response` of the portal (sender DEST, any
        // path) before asking: the portal may answer fast, and an old portal
        // returns a path we do not know. The path is checked
        // afterwards, against the returned handle.
        let Ok(rule) = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(DEST)
            .and_then(|builder| builder.interface(REQUEST))
            .and_then(|builder| builder.member("Response"))
            .map(|builder| builder.build())
        else {
            return ChooserOutcome::Unavailable;
        };
        let Ok(mut responses) = MessageIterator::for_match_rule(rule, &conn, None) else {
            return ChooserOutcome::Unavailable;
        };
        let method = if request.save { "SaveFile" } else { "OpenFile" };
        let handle: OwnedObjectPath = match chooser.call(
            method,
            &("", request.title.as_str(), options(request, &token)),
        ) {
            Ok(handle) => handle,
            Err(_) => return ChooserOutcome::Unavailable,
        };
        let (answer, answered) = mpsc::channel();
        let wanted = handle.as_str().to_owned();
        let spawned =
            iron_engine_runtime::conductor::spawn_dedicated("iron-portal-answer", move || {
                let outcome = loop {
                    match responses.next() {
                        Some(Ok(message)) => {
                            let header = message.header();
                            if header.path().is_some_and(|path| path.as_str() == wanted) {
                                break response(&message);
                            }
                        }
                        Some(Err(_)) | None => {
                            break ChooserOutcome::Broken(
                                "the portal closed without answering".into(),
                            )
                        }
                    }
                };
                // The caller may have given up: nobody to tell is fine.
                let _ = answer.send(outcome);
            });
        if let Err(e) = spawned {
            close_request(&conn, &handle);
            return ChooserOutcome::Broken(format!("portal answer thread: {e}"));
        }
        match answered.recv_timeout(answer_timeout) {
            Ok(outcome) => outcome,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                close_request(&conn, &handle);
                // Closing the socket ends the iterator and the helper thread.
                let _ = conn.clone().close();
                ChooserOutcome::Broken("the portal did not answer in time".into())
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                close_request(&conn, &handle);
                ChooserOutcome::Broken("the portal answer thread ended without an answer".into())
            }
        }
    }

    /// `Request.Close()` for `handle`: tells the portal to drop the dialog.
    /// Best effort, bounded by the connection's method timeout.
    fn close_request(conn: &Connection, handle: &OwnedObjectPath) {
        if let Some(request) = proxy(conn, handle.as_str().to_owned(), REQUEST) {
            let _ = request.call_method("Close", &());
        }
    }

    #[cfg(test)]
    mod tests {
        #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
        use super::*;
        use zbus::zvariant::{Str, Structure};

        /// Fake portal for the picker deadline: `mode` 0 never answers (and
        /// records `Request.Close`), `mode` 1 behaves like an old portal that
        /// ignores `handle_token` and answers at once on a path of its own.
        fn serve_picker(
            conn: Connection,
            mode: Arc<std::sync::atomic::AtomicU8>,
            closed: Arc<std::sync::Mutex<Vec<String>>>,
        ) {
            for message in MessageIterator::from(&conn) {
                let Ok(message) = message else { break };
                if message.message_type() != Type::MethodCall {
                    continue;
                }
                let header = message.header();
                let member = header.member().map(|m| m.to_string()).unwrap_or_default();
                let _ = match member.as_str() {
                    "Get" => conn.reply(&header, &Value::from(4u32)),
                    "Close" => {
                        if let (Some(path), Ok(mut list)) = (header.path(), closed.lock()) {
                            list.push(path.to_string());
                        }
                        conn.reply(&header, &())
                    }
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
                        let old = mode.load(Ordering::SeqCst) == 1;
                        let handle = if old {
                            format!("{PATH}/request/legacy/1")
                        } else {
                            format!("{PATH}/request/{sender}/{token}")
                        };
                        let Ok(path) = OwnedObjectPath::try_from(handle) else {
                            continue;
                        };
                        let _ = conn.reply(&header, &path);
                        if old {
                            let results = HashMap::from([(
                                "uris",
                                Value::from(vec!["file:///tmp/old".to_owned()]),
                            )]);
                            conn.emit_signal(
                                None::<&str>,
                                &path,
                                REQUEST,
                                "Response",
                                &(0u32, results),
                            )
                        } else {
                            Ok(())
                        }
                    }
                    _ => Ok(()),
                };
            }
        }

        #[test]
        fn the_picker_has_a_deadline_and_follows_an_old_portal() {
            use std::sync::atomic::AtomicU8;
            use std::sync::Mutex;
            use std::time::Instant;
            let Ok(conn) = Connection::session() else {
                eprintln!("SKIPPED (no session bus): the portal cannot be simulated");
                return;
            };
            if conn.request_name(DEST).is_err() {
                // A real portal owns the name: nothing to simulate.
                eprintln!("SKIPPED (real portal present): the portal cannot be simulated");
                return;
            }
            let mode = Arc::new(AtomicU8::new(0));
            let closed = Arc::new(Mutex::new(Vec::new()));
            let (server, m, c) = (conn.clone(), mode.clone(), closed.clone());
            std::thread::spawn(move || serve_picker(server, m, c));
            let request = ChooserRequest {
                save: false,
                title: "t".into(),
                multiple: false,
                directory: false,
                folder: Vec::new(),
                name: None,
                filters: Vec::new(),
            };
            // Silent portal: error by time, and the request is closed.
            let start = Instant::now();
            let outcome = file_chooser_within(&request, Duration::from_millis(300));
            assert!(matches!(outcome, ChooserOutcome::Broken(_)), "{outcome:?}");
            assert!(start.elapsed() < Duration::from_secs(5));
            let mut closes = 0;
            for _ in 0..100 {
                closes = closed.lock().map(|list| list.len()).unwrap_or(0);
                if closes > 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(closes, 1, "Request.Close was not sent");
            // Old portal: the answer comes before the caller reads anything,
            // on a path different from the expected one.
            mode.store(1, Ordering::SeqCst);
            let outcome = file_chooser_within(&request, Duration::from_secs(5));
            assert_eq!(
                outcome,
                ChooserOutcome::Answered(0, vec!["file:///tmp/old".to_owned()])
            );
            let _ = conn.release_name(DEST);
        }

        #[test]
        fn dbus_values_become_settings() {
            assert_eq!(setting(&Value::U32(1)), Setting::Uint(1));
            assert_eq!(
                setting(&Value::Value(Box::new(Value::U32(2)))),
                Setting::Uint(2)
            );
            assert_eq!(setting(&Value::I32(-1)), Setting::Other);
            assert_eq!(setting(&Value::F64(1.25)), Setting::Double(1.25));
            assert_eq!(
                setting(&Value::Str(Str::from("prefer-dark"))),
                Setting::Text("prefer-dark".into())
            );
            let accent = Value::Structure(Structure::from((0.0f64, 0.5f64, 1.0f64)));
            assert_eq!(setting(&accent), Setting::Doubles(vec![0.0, 0.5, 1.0]));
            let uris = Value::from(vec!["file:///a".to_owned()]);
            assert_eq!(setting(&uris), Setting::Texts(vec!["file:///a".into()]));
            assert_eq!(setting(&Value::U8(1)), Setting::Other);
        }

        #[test]
        fn chooser_options_follow_the_request_kind() {
            let open = ChooserRequest {
                save: false,
                title: "t".into(),
                multiple: true,
                directory: true,
                folder: b"/tmp\0".to_vec(),
                name: Some("ignorado".into()),
                filters: vec![("PNG".into(), vec![(0, "*.png".into())])],
            };
            let built = options(&open, "tok");
            assert_eq!(built.get("multiple"), Some(&Value::from(true)));
            assert_eq!(built.get("directory"), Some(&Value::from(true)));
            assert!(!built.contains_key("current_name"));
            assert_eq!(
                built
                    .get("filters")
                    .map(|v| v.value_signature().to_string()),
                Some("a(sa(us))".to_owned())
            );
            assert_eq!(
                built
                    .get("current_folder")
                    .map(|v| v.value_signature().to_string()),
                Some("ay".to_owned())
            );
            let save = options(
                &ChooserRequest {
                    save: true,
                    filters: Vec::new(),
                    ..open
                },
                "tok",
            );
            assert!(!save.contains_key("multiple") && !save.contains_key("filters"));
            assert_eq!(
                save.get("current_name"),
                Some(&Value::from("ignorado".to_owned()))
            );
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use crate::portal::{ChooserOutcome, ChooserRequest, Settings};
    use iron_platform::{PlatformError, PlatformResult, WakeFn};

    /// Outside Linux no subscription is possible: the type has no values.
    #[derive(Debug)]
    pub(crate) enum Watch {}

    /// Without a session bus: no portal.
    pub(crate) fn read_settings(_namespaces: &[&str]) -> Option<Settings> {
        None
    }

    /// Without a session bus: `Unsupported`.
    pub(crate) fn watch_settings(
        _watched: fn(&str, &str) -> bool,
        _wake: WakeFn,
    ) -> PlatformResult<Watch> {
        Err(PlatformError::unsupported(
            "preferences change notification outside Linux",
            "linux",
        ))
    }

    /// Without a session bus: falls back to `zenity`/`kdialog`.
    pub(crate) fn file_chooser(_request: &ChooserRequest) -> ChooserOutcome {
        ChooserOutcome::Unavailable
    }
}
