//! URLs that come **into** the app (deep links). The opposite of
//! [`UrlOpener`](crate::UrlOpener), which sends URLs out.
//!
//! A URL reaches an app in two ways on the desktop:
//!
//! * **Cold start**: the system starts the app with the URL as a command-line
//!   argument (on Windows, the `"%1"` of the scheme's `shell\open\command`).
//!   [`url_arguments`] picks the candidates out of the arguments.
//! * **App already open**: the second run finds the first through a local
//!   channel of the same user ([`InstanceChannel`]), hands the URL over and
//!   exits ([`hand_off_or_listen`]).
//!
//! A URL from outside is **untrusted data**. Only the schemes the app
//! declared ([`UrlSchemes`]) get in, the text is bounded
//! ([`MAX_INCOMING_URL_BYTES`]) and must parse as an absolute [`Uri`];
//! [`accept_incoming_url`] does all of that. The platform side of the channel
//! lives in the platform crates (named pipe on Windows, Unix socket on Linux
//! and macOS); this module only has the contract, the wire format, an
//! in-memory channel for tests and the honest unsupported one.

use crate::uri::{Uri, UriError};
use crate::{PlatformError, PlatformResult};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

/// Longest incoming URL accepted, in bytes. Windows' own URL limit
/// (`INTERNET_MAX_URL_LENGTH`) is 2083 characters; links longer than this
/// are not links a person clicks.
pub const MAX_INCOMING_URL_BYTES: usize = 4096;
/// Most URLs one forwarded message carries; the rest are not sent.
pub const MAX_FORWARDED_URLS: usize = 16;
/// Largest forwarded message, in bytes: the header plus
/// [`MAX_FORWARDED_URLS`] URLs of [`MAX_INCOMING_URL_BYTES`] and their line
/// breaks. A channel reads at most this much and drops a longer message.
pub const MAX_FORWARD_MESSAGE_BYTES: usize =
    FORWARD_HEADER.len() + MAX_FORWARDED_URLS * (MAX_INCOMING_URL_BYTES + 1);
/// Longest [`UrlSchemes`] entry and [`InstanceId`], in bytes.
pub const MAX_NAME_BYTES: usize = 64;

/// First line of a forwarded message (format and version).
const FORWARD_HEADER: &str = "iron-open-url/1\n";

/// Schemes that belong to the browser or the system: an app never claims them.
const RESERVED_SCHEMES: &[&str] = &[
    "about",
    "blob",
    "data",
    "file",
    "ftp",
    "http",
    "https",
    "javascript",
    "mailto",
    "ws",
    "wss",
];

/// A name refused by [`UrlSchemes::new`] or [`InstanceId::new`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidName {
    /// The name as given.
    pub name: String,
    /// Why it was refused (technical English).
    pub reason: &'static str,
}

impl fmt::Display for InvalidName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid name {:?}: {}", self.name, self.reason)
    }
}

impl std::error::Error for InvalidName {}

/// The URL schemes an app declares as its own (`iron-gallery`, `myapp`).
/// Kept in lowercase; schemes are case-insensitive (RFC 3986, 3.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UrlSchemes {
    schemes: Vec<String>,
}

impl UrlSchemes {
    /// Checks every scheme: a letter, then letters, digits, `+`, `-` or `.`,
    /// at most [`MAX_NAME_BYTES`], and none of the browser's or the
    /// system's (`http`, `https`, `file`, `mailto`, `javascript`, `data`...).
    pub fn new<I, S>(schemes: I) -> Result<Self, InvalidName>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut out: Vec<String> = Vec::new();
        for scheme in schemes {
            let scheme = scheme.as_ref();
            let refuse = |reason| InvalidName {
                name: scheme.to_owned(),
                reason,
            };
            if scheme.is_empty() || scheme.len() > MAX_NAME_BYTES {
                return Err(refuse("a scheme has 1 to 64 characters"));
            }
            let mut chars = scheme.chars();
            let well_formed = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
            if !well_formed {
                return Err(refuse(
                    "a scheme is a letter, then letters, digits, '+', '-' or '.'",
                ));
            }
            let lower = scheme.to_ascii_lowercase();
            if RESERVED_SCHEMES.contains(&lower.as_str()) {
                return Err(refuse("the scheme belongs to the browser or the system"));
            }
            if !out.contains(&lower) {
                out.push(lower);
            }
        }
        Ok(Self { schemes: out })
    }

    /// `true` when `scheme` (any case) was declared.
    pub fn contains(&self, scheme: &str) -> bool {
        self.schemes.iter().any(|s| s.eq_ignore_ascii_case(scheme))
    }

    /// `true` when no scheme was declared: nothing gets in.
    pub fn is_empty(&self) -> bool {
        self.schemes.is_empty()
    }

    /// The declared schemes, in lowercase, in declaration order.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.schemes.iter().map(String::as_str)
    }
}

/// Why an incoming URL was ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlRejection {
    /// The text is empty.
    Empty,
    /// Longer than [`MAX_INCOMING_URL_BYTES`].
    TooLong,
    /// Not a URI: a space, a control or invisible line break, a bad port...
    Malformed(UriError),
    /// A relative reference: no scheme.
    NotAbsolute,
    /// A scheme the app did not declare (in lowercase).
    UndeclaredScheme(String),
}

impl fmt::Display for UrlRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty URL"),
            Self::TooLong => f.write_str("URL too long"),
            Self::Malformed(error) => write!(f, "malformed URL: {error}"),
            Self::NotAbsolute => f.write_str("URL without a scheme"),
            Self::UndeclaredScheme(scheme) => write!(f, "scheme not declared by the app: {scheme}"),
        }
    }
}

impl std::error::Error for UrlRejection {}

/// Validates a URL that came from outside: not empty, at most
/// [`MAX_INCOMING_URL_BYTES`], no control or whitespace character of any
/// kind (Unicode ones too), parses as an absolute [`Uri`] and its scheme is
/// one of `schemes`. The text is never trimmed or repaired.
pub fn accept_incoming_url(text: &str, schemes: &UrlSchemes) -> Result<Uri, UrlRejection> {
    if text.is_empty() {
        return Err(UrlRejection::Empty);
    }
    if text.len() > MAX_INCOMING_URL_BYTES {
        return Err(UrlRejection::TooLong);
    }
    if let Some(bad) = text.chars().find(|c| c.is_control() || c.is_whitespace()) {
        return Err(UrlRejection::Malformed(UriError::InvalidCharacter(bad)));
    }
    let uri = Uri::parse(text).map_err(UrlRejection::Malformed)?;
    let Some(scheme) = uri.scheme() else {
        return Err(UrlRejection::NotAbsolute);
    };
    if !schemes.contains(scheme) {
        return Err(UrlRejection::UndeclaredScheme(scheme.to_owned()));
    }
    Ok(uri)
}

/// The command-line arguments that may be URLs: not an option (no leading
/// `-`) and with a `:`. Pass the arguments without the program name
/// (`std::env::args().skip(1)`). The result still goes through
/// [`accept_incoming_url`]; a path like `C:\file` is a candidate and is
/// refused there.
pub fn url_arguments<I>(args: I) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    args.into_iter()
        .filter(|arg| !arg.starts_with('-') && arg.contains(':'))
        .collect()
}

/// The message a second run sends to the first: a header line, then one URL
/// per line. URLs with a line break or longer than
/// [`MAX_INCOMING_URL_BYTES`] are dropped, and at most
/// [`MAX_FORWARDED_URLS`] are kept.
pub fn encode_forwarded_urls(urls: &[String]) -> Vec<u8> {
    let mut out = FORWARD_HEADER.as_bytes().to_vec();
    for url in urls
        .iter()
        .filter(|url| url.len() <= MAX_INCOMING_URL_BYTES && !url.contains(['\n', '\r']))
        .take(MAX_FORWARDED_URLS)
    {
        out.extend_from_slice(url.as_bytes());
        out.push(b'\n');
    }
    out
}

/// Reads a message of [`encode_forwarded_urls`]. `None` for anything else
/// (no header, not UTF-8, too long, too many lines). The URLs still go
/// through [`accept_incoming_url`].
pub fn decode_forwarded_urls(bytes: &[u8]) -> Option<Vec<String>> {
    if bytes.len() > MAX_FORWARD_MESSAGE_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let body = text.strip_prefix(FORWARD_HEADER)?;
    let urls: Vec<String> = body
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    (urls.len() <= MAX_FORWARDED_URLS).then_some(urls)
}

/// The name of an app's channel between its runs (`iron-gallery`,
/// `com.example.app`): 1 to [`MAX_NAME_BYTES`] ASCII letters, digits, `.`,
/// `_` or `-`, not starting with `.`. Platforms build the pipe or socket
/// name from it, so it can never carry a path separator.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InstanceId(String);

impl InstanceId {
    /// Checks `id`.
    pub fn new(id: &str) -> Result<Self, InvalidName> {
        let refuse = |reason| InvalidName {
            name: id.to_owned(),
            reason,
        };
        if id.is_empty() || id.len() > MAX_NAME_BYTES {
            return Err(refuse("an instance id has 1 to 64 characters"));
        }
        if id.starts_with('.') {
            return Err(refuse("an instance id cannot start with '.'"));
        }
        if !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(refuse(
                "an instance id has only ASCII letters, digits, '.', '_' or '-'",
            ));
        }
        Ok(Self(id.to_owned()))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for InstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Receives each message that reached the primary instance, on the
/// channel's own thread. It must only queue the bytes and wake the UI.
pub type InstanceMessageSink = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

/// The primary instance's end of the channel: while it lives, messages go to
/// the sink given to [`InstanceChannel::listen`]; dropping it stops
/// listening and frees the name.
pub struct InstanceListener {
    _guard: Box<dyn Send>,
}

impl InstanceListener {
    /// Wraps whatever keeps the listening alive (a thread's stop switch, a
    /// socket); its `Drop` stops it.
    pub fn new(guard: impl Send + 'static) -> Self {
        Self {
            _guard: Box::new(guard),
        }
    }
}

impl fmt::Debug for InstanceListener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstanceListener").finish_non_exhaustive()
    }
}

/// Result of [`InstanceChannel::listen`].
#[derive(Debug)]
pub enum ListenOutcome {
    /// This run is the primary instance.
    Listening(InstanceListener),
    /// Another run of the same user and app already listens.
    AlreadyRunning,
}

/// A local channel between the runs of one app, **of the same user only**:
/// the first run listens, a later one hands its URLs over and exits.
/// Listening must cost nothing at rest (a thread blocked in the system, no
/// polling), and implementations refuse peers of another user or session.
pub trait InstanceChannel: Send + Sync {
    /// Sends `message` to the primary instance of `id`. `Ok(false)` when
    /// none listens. Implementations let the primary come to the front
    /// where the system asks for it (Windows' `AllowSetForegroundWindow`).
    fn forward(&self, id: &InstanceId, message: &[u8]) -> PlatformResult<bool>;
    /// Becomes the primary instance of `id`; every message read (at most
    /// [`MAX_FORWARD_MESSAGE_BYTES`]) goes to `sink`.
    fn listen(&self, id: &InstanceId, sink: InstanceMessageSink) -> PlatformResult<ListenOutcome>;
}

/// What this run is, after [`hand_off_or_listen`].
#[derive(Debug)]
pub enum InstanceRole {
    /// The primary instance: keep the listener alive while the app runs.
    Primary(InstanceListener),
    /// The URLs went to the primary instance: this run should exit.
    Forwarded,
    /// Runs on its own: another run listens and this one has no URL to hand
    /// over, or the platform has no channel ([`PlatformError::Unsupported`],
    /// the normal answer there).
    Alone,
    /// The channel exists but failed (a refused socket, a permission error):
    /// the run goes on by itself, yet the caller learns why, so it can warn
    /// that a second copy may open. Never an "unsupported" answer.
    Failed(PlatformError),
}

/// The single-instance handshake. With `urls`, first try to hand them to a
/// running primary (`Forwarded`: exit). Otherwise become the primary; if
/// another run won the race, hand the URLs to it. A run without URLs while
/// another listens runs `Alone` (two plain launches both open). A channel
/// error other than "unsupported" is returned as [`InstanceRole::Failed`].
pub fn hand_off_or_listen(
    channel: &dyn InstanceChannel,
    id: &InstanceId,
    urls: &[String],
    sink: InstanceMessageSink,
) -> InstanceRole {
    let message = (!urls.is_empty()).then(|| encode_forwarded_urls(urls));
    // Two attempts cover the race in which the primary appears or goes
    // away between `forward` and `listen`.
    for _ in 0..2 {
        if let Some(message) = &message {
            match channel.forward(id, message) {
                Ok(true) => return InstanceRole::Forwarded,
                Ok(false) => {}
                Err(error) => return role_after_error(error),
            }
        }
        match channel.listen(id, sink.clone()) {
            Ok(ListenOutcome::Listening(listener)) => return InstanceRole::Primary(listener),
            Ok(ListenOutcome::AlreadyRunning) if message.is_some() => continue,
            Ok(ListenOutcome::AlreadyRunning) => return InstanceRole::Alone,
            Err(error) => return role_after_error(error),
        }
    }
    InstanceRole::Alone
}

/// "Unsupported" is the quiet answer of a platform with no channel; any
/// other error is kept for the caller.
fn role_after_error(error: PlatformError) -> InstanceRole {
    if error.is_unsupported() {
        InstanceRole::Alone
    } else {
        InstanceRole::Failed(error)
    }
}

/// The answer of platforms without a channel: `forward` and `listen` are
/// [`PlatformError::Unsupported`], so every run is on its own.
#[derive(Debug, Clone, Copy)]
pub struct UnsupportedInstanceChannel {
    platform: &'static str,
}

impl UnsupportedInstanceChannel {
    /// Unsupported on `platform` (`"web"`, `"android"`).
    pub fn new(platform: &'static str) -> Self {
        Self { platform }
    }
}

impl InstanceChannel for UnsupportedInstanceChannel {
    fn forward(&self, _id: &InstanceId, _message: &[u8]) -> PlatformResult<bool> {
        Err(PlatformError::unsupported("single instance", self.platform))
    }
    fn listen(
        &self,
        _id: &InstanceId,
        _sink: InstanceMessageSink,
    ) -> PlatformResult<ListenOutcome> {
        Err(PlatformError::unsupported("single instance", self.platform))
    }
}

type Listeners = Arc<Mutex<HashMap<String, (u64, InstanceMessageSink)>>>;

/// An in-process channel for tests: clones share the same names, `forward`
/// calls the sink at once on the calling thread.
#[derive(Clone, Default)]
pub struct MemoryInstanceChannel {
    listeners: Listeners,
    next: Arc<Mutex<u64>>,
}

impl fmt::Debug for MemoryInstanceChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryInstanceChannel")
            .finish_non_exhaustive()
    }
}

struct MemoryGuard {
    listeners: Listeners,
    name: String,
    serial: u64,
}

impl Drop for MemoryGuard {
    fn drop(&mut self) {
        let mut map = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if map.get(&self.name).is_some_and(|(s, _)| *s == self.serial) {
            map.remove(&self.name);
        }
    }
}

impl InstanceChannel for MemoryInstanceChannel {
    fn forward(&self, id: &InstanceId, message: &[u8]) -> PlatformResult<bool> {
        if message.len() > MAX_FORWARD_MESSAGE_BYTES {
            return Err(PlatformError::InvalidInput("message too long".into()));
        }
        let sink = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id.as_str())
            .map(|(_, sink)| sink.clone());
        match sink {
            Some(sink) => {
                sink(message.to_vec());
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn listen(&self, id: &InstanceId, sink: InstanceMessageSink) -> PlatformResult<ListenOutcome> {
        let serial = {
            let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            *next += 1;
            *next
        };
        let mut map = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if map.contains_key(id.as_str()) {
            return Ok(ListenOutcome::AlreadyRunning);
        }
        map.insert(id.as_str().to_owned(), (serial, sink));
        Ok(ListenOutcome::Listening(InstanceListener::new(
            MemoryGuard {
                listeners: self.listeners.clone(),
                name: id.as_str().to_owned(),
                serial,
            },
        )))
    }
}
