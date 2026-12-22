//! URLs that come into the app (deep links): as a command-line
//! argument when the app starts, and from a later run of the same app while
//! this one is open (single instance). Only the schemes the app declared get
//! in; every URL is validated by `iron_platform::accept_incoming_url` and
//! reaches the app's [`WinitApp::with_on_open_url`] handler on the UI thread.
use super::*;
use crate::platform::incoming_url::{
    accept_incoming_url, decode_forwarded_urls, hand_off_or_listen, url_arguments, InstanceChannel,
    InstanceId, InstanceListener, InstanceRole, InvalidName, UrlSchemes,
};
use crate::platform::uri::Uri;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Handler of [`WinitApp::with_on_open_url`].
type OpenUrlHandler = Box<dyn FnMut(&mut WinitApp, Uri)>;

/// Counters of [`WinitApp::incoming_url_stats`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IncomingUrlStats {
    /// URLs validated and handed to the handler.
    pub accepted: u64,
    /// URLs (or forwarded messages) ignored: undeclared scheme, too long,
    /// malformed, unreadable message.
    pub rejected: u64,
    /// Valid URLs that arrived while no handler was set.
    pub unhandled: u64,
}

/// Where an incoming URL came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The command line of this run.
    Launch,
    /// A later run handed it over.
    OtherInstance,
}

/// One entry of the inbox.
#[derive(Debug)]
enum Incoming {
    Url(String, Source),
    /// A forwarded message that could not be read.
    BadMessage,
}

/// The app's incoming URL setup and state.
#[derive(Default)]
pub(crate) struct UrlIntake {
    schemes: UrlSchemes,
    instance: Option<InstanceId>,
    channel: Option<Arc<dyn InstanceChannel>>,
    launch_args: Option<Vec<String>>,
    handler: Option<OpenUrlHandler>,
    inbox: Arc<Mutex<VecDeque<Incoming>>>,
    listener: Option<InstanceListener>,
    started: bool,
    forwarded: bool,
    stats: IncomingUrlStats,
}

fn push(inbox: &Mutex<VecDeque<Incoming>>, entry: Incoming) {
    if let Ok(mut queue) = inbox.lock() {
        queue.push_back(entry);
    }
}

impl WinitApp {
    /// The URL schemes this app owns (`["myapp"]` for `myapp://...`).
    /// URLs of these schemes passed on the command line, or handed over by a
    /// later run (see [`with_single_instance`](Self::with_single_instance)),
    /// reach [`on_open_url`](Self::with_on_open_url); any other URL is ignored
    /// and counted in [`incoming_url_stats`](Self::incoming_url_stats).
    /// The browser's and the system's schemes (`http`, `file`...) are refused.
    /// Registering the scheme with the system is a separate, explicit step
    /// (on Windows, `iron_platform_windows::url_scheme`).
    pub fn with_url_schemes<I, S>(mut self, schemes: I) -> Result<Self, InvalidName>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.url_intake.schemes = UrlSchemes::new(schemes)?;
        Ok(self)
    }

    /// One open run per user: a later run of the app **with a URL**
    /// of its schemes hands the URL to this one, which comes to the front,
    /// and exits ([`hand_off_to_running_instance`](Self::hand_off_to_running_instance)
    /// says so; `run` then returns at once). A later run without a URL opens
    /// normally. `id` names the channel (`"com.example.app"`); the channel
    /// only accepts runs of the same user and session (a named pipe on
    /// Windows, a socket in the user's runtime folder on Linux and macOS;
    /// elsewhere every run is on its own).
    pub fn with_single_instance(mut self, id: &str) -> Result<Self, InvalidName> {
        self.url_intake.instance = Some(InstanceId::new(id)?);
        Ok(self)
    }

    /// The channel of [`with_single_instance`](Self::with_single_instance)
    /// (tests, or an app's own transport); the platform's by default.
    pub fn with_instance_channel(mut self, channel: Arc<dyn InstanceChannel>) -> Self {
        self.url_intake.channel = Some(channel);
        self
    }

    /// The command-line arguments read for URLs, without the program name;
    /// `std::env::args().skip(1)` by default.
    pub fn with_launch_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.url_intake.launch_args = Some(args.into_iter().map(Into::into).collect());
        self
    }

    /// Called on the UI thread with every incoming URL of the
    /// declared schemes, already validated (bounded length, absolute,
    /// RFC 3986). A URL on the command line arrives once the window exists,
    /// before the first frame; one handed over by a later run arrives as it
    /// comes, and the window is brought to the front. The URL is still data
    /// from outside: read its parts, never run them.
    pub fn with_on_open_url(mut self, handler: impl FnMut(&mut WinitApp, Uri) + 'static) -> Self {
        self.url_intake.handler = Some(Box::new(handler));
        self
    }

    /// Counters of incoming URLs.
    pub fn incoming_url_stats(&self) -> IncomingUrlStats {
        self.url_intake.stats
    }

    /// Reads the command line and, with
    /// [`with_single_instance`](Self::with_single_instance), either becomes
    /// the running instance or hands the URLs to it. `true` when they were
    /// handed over: this run should exit without opening a window. Call it
    /// early to skip building the UI; `run` calls it otherwise. Runs once.
    pub fn hand_off_to_running_instance(&mut self) -> bool {
        if self.url_intake.started {
            return self.url_intake.forwarded;
        }
        self.url_intake.started = true;
        if self.url_intake.schemes.is_empty() {
            return false;
        }
        let args = match self.url_intake.launch_args.take() {
            Some(args) => args,
            None => std::env::args().skip(1).collect(),
        };
        let mut urls = Vec::new();
        for text in url_arguments(args) {
            match accept_incoming_url(&text, &self.url_intake.schemes) {
                Ok(uri) => urls.push(uri.to_string()),
                Err(why) => {
                    self.url_intake.stats.rejected += 1;
                    log_warn!("[iron-engine-ui] launch URL ignored: {why}");
                }
            }
        }
        if let Some(id) = self.url_intake.instance.clone() {
            let channel = self
                .url_intake
                .channel
                .clone()
                .unwrap_or_else(iron_platform_detect::platform_instance_channel);
            let inbox = self.url_intake.inbox.clone();
            let wake = self.main_handle.clone();
            let sink = Arc::new(move |bytes: Vec<u8>| {
                match decode_forwarded_urls(&bytes) {
                    Some(urls) => {
                        for url in urls {
                            push(&inbox, Incoming::Url(url, Source::OtherInstance));
                        }
                    }
                    None => push(&inbox, Incoming::BadMessage),
                }
                wake.wake();
            });
            match hand_off_or_listen(channel.as_ref(), &id, &urls, sink) {
                InstanceRole::Forwarded => {
                    log_info!("[iron-engine-ui] URL handed to the running instance");
                    self.url_intake.forwarded = true;
                    return true;
                }
                InstanceRole::Primary(listener) => self.url_intake.listener = Some(listener),
                InstanceRole::Alone => {}
                InstanceRole::Failed(error) => {
                    log_warn!(
                        "[iron-engine-ui] single-instance channel failed ({error}); \
                         running on its own, a second copy may open"
                    );
                }
            }
        }
        for url in urls {
            push(&self.url_intake.inbox, Incoming::Url(url, Source::Launch));
        }
        false
    }

    /// Delivers `text` as an incoming URL now, through the same checks
    /// (page hosts, tests). `true` when it was valid and a handler took it.
    pub fn receive_url(&mut self, text: &str) -> bool {
        self.deliver_url(text, Source::Launch)
    }

    fn deliver_url(&mut self, text: &str, source: Source) -> bool {
        let uri = match accept_incoming_url(text, &self.url_intake.schemes) {
            Ok(uri) => uri,
            Err(why) => {
                self.url_intake.stats.rejected += 1;
                log_warn!("[iron-engine-ui] incoming URL ignored ({source:?}): {why}");
                return false;
            }
        };
        let Some(mut handler) = self.url_intake.handler.take() else {
            self.url_intake.stats.unhandled += 1;
            return false;
        };
        self.url_intake.stats.accepted += 1;
        handler(self, uri);
        if self.url_intake.handler.is_none() {
            self.url_intake.handler = Some(handler);
        }
        // The handler usually changes the screen: one frame to show it.
        if let Some(window) = &self.window {
            request_redraw(window.as_ref(), &self.diagnostics);
        }
        true
    }

    /// Hands the queued URLs to the handler (UI thread: `resumed`, and the
    /// wake-up the channel's thread asks for).
    pub(super) fn drain_incoming_urls(&mut self) {
        let entries = match self.url_intake.inbox.lock() {
            Ok(mut queue) if !queue.is_empty() => std::mem::take(&mut *queue),
            _ => return,
        };
        let mut to_front = false;
        for entry in entries {
            match entry {
                Incoming::Url(text, source) => {
                    let taken = self.deliver_url(&text, source);
                    to_front |= taken && source == Source::OtherInstance;
                }
                Incoming::BadMessage => {
                    self.url_intake.stats.rejected += 1;
                    log_warn!("[iron-engine-ui] unreadable message from another run ignored");
                }
            }
        }
        if to_front {
            self.bring_to_front();
        }
    }

    /// Restores and focuses the main window; where the system refuses the
    /// foreground, its taskbar button flashes instead.
    fn bring_to_front(&mut self) {
        if let Some(window) = &self.window {
            if window.is_minimized() == Some(true) {
                window.set_minimized(false);
            }
            if !super::headless::is_headless() {
                window.set_visible(true);
                window.focus_window();
            }
        }
        if let Some(handle) = self.native_window_handle() {
            let _ = crate::platform::shared().window.request_attention(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]
    use super::*;
    use crate::platform::incoming_url::MemoryInstanceChannel;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Seen = Rc<RefCell<Vec<String>>>;

    fn app(channel: &MemoryInstanceChannel, args: &[&str], seen: &Seen) -> WinitApp {
        let seen = seen.clone();
        WinitApp::new("t", 10, 10)
            .with_url_schemes(["app"])
            .unwrap()
            .with_single_instance("iron-host-test")
            .unwrap()
            .with_instance_channel(Arc::new(channel.clone()))
            .with_launch_args(args.iter().copied())
            .with_on_open_url(move |_, uri| seen.borrow_mut().push(uri.to_string()))
    }

    #[test]
    fn launch_urls_reach_the_handler_and_others_are_counted() {
        let channel = MemoryInstanceChannel::default();
        let seen = Seen::default();
        let mut first = app(
            &channel,
            &["--mcp-http", "app://page/a", "other://b", "app://x y"],
            &seen,
        );
        assert!(!first.hand_off_to_running_instance());
        assert!(
            seen.borrow().is_empty(),
            "delivered on the UI loop, not before"
        );
        first.drain_incoming_urls();
        assert_eq!(*seen.borrow(), ["app://page/a"]);
        assert_eq!(
            first.incoming_url_stats(),
            IncomingUrlStats {
                accepted: 1,
                rejected: 2,
                unhandled: 0
            }
        );
        // Runs once.
        assert!(!first.hand_off_to_running_instance());
        first.drain_incoming_urls();
        assert_eq!(seen.borrow().len(), 1);
    }

    #[test]
    fn a_later_run_hands_its_url_to_the_first_and_exits() {
        let channel = MemoryInstanceChannel::default();
        let seen = Seen::default();
        let mut first = app(&channel, &[], &seen);
        assert!(!first.hand_off_to_running_instance());
        // A later run with a URL: handed over.
        let other = Seen::default();
        let mut second = app(&channel, &["app://page/menus"], &other);
        assert!(second.hand_off_to_running_instance());
        second.drain_incoming_urls();
        assert!(
            other.borrow().is_empty(),
            "the second run does nothing itself"
        );
        first.drain_incoming_urls();
        assert_eq!(*seen.borrow(), ["app://page/menus"]);
        // A later run without a URL (or with only foreign ones) opens on its own.
        let mut third = app(&channel, &["https://example.com"], &other);
        assert!(!third.hand_off_to_running_instance());
        // A message that is not ours is counted, not delivered.
        let id = InstanceId::new("iron-host-test").unwrap();
        assert!(channel.forward(&id, b"garbage").unwrap());
        first.drain_incoming_urls();
        assert_eq!(seen.borrow().len(), 1);
        assert_eq!(first.incoming_url_stats().rejected, 1);
        // Forwarded text is validated again by the first run.
        let message =
            crate::platform::incoming_url::encode_forwarded_urls(&["other://x".to_owned()]);
        assert!(channel.forward(&id, &message).unwrap());
        first.drain_incoming_urls();
        assert_eq!(seen.borrow().len(), 1);
        assert_eq!(first.incoming_url_stats().rejected, 2);
    }

    #[test]
    fn without_schemes_nothing_is_read_or_listened() {
        let channel = MemoryInstanceChannel::default();
        let mut plain = WinitApp::new("t", 10, 10)
            .with_single_instance("iron-host-test-plain")
            .unwrap()
            .with_instance_channel(Arc::new(channel.clone()))
            .with_launch_args(["app://page/a"]);
        assert!(!plain.hand_off_to_running_instance());
        let id = InstanceId::new("iron-host-test-plain").unwrap();
        assert!(!channel.forward(&id, b"x").unwrap(), "nobody listens");
        assert!(!plain.receive_url("app://page/a"));
        assert_eq!(plain.incoming_url_stats().rejected, 1);
    }

    #[test]
    fn receive_url_checks_and_counts_unhandled() {
        let mut bare = WinitApp::new("t", 10, 10)
            .with_url_schemes(["app"])
            .unwrap();
        assert!(!bare.receive_url("app://a"));
        assert_eq!(bare.incoming_url_stats().unhandled, 1);
        assert!(WinitApp::new("t", 10, 10)
            .with_url_schemes(["http"])
            .is_err());
        assert!(WinitApp::new("t", 10, 10)
            .with_single_instance("a/b")
            .is_err());
    }
}
