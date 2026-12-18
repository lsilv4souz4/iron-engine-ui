use crate::policy::{BlockReason, PermissionKind, WebViewPolicy};

/// Why a WebView could not start or failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WebViewError {
    /// This build target has no WebView backend.
    Unsupported,
    /// The Microsoft Edge WebView2 Runtime is not installed (Windows).
    RuntimeMissing(String),
    /// The host window handle is not available yet (embedded mode).
    NoParentWindow,
    /// An OS or engine call failed.
    Os(String),
}

impl WebViewError {
    /// Stable, machine-readable code of the variant: `"unsupported"`,
    /// `"runtime_missing"`, `"no_parent_window"` or `"os"`.
    ///
    /// `Display` is technical English for logs and bug reports; an app that
    /// shows the failure to its users translates by this code. Codes never
    /// change meaning.
    ///
    /// ```
    /// use iron_webview_core::WebViewError;
    /// assert_eq!(WebViewError::Os("E_FAIL".into()).code(), "os");
    /// ```
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::RuntimeMissing(_) => "runtime_missing",
            Self::NoParentWindow => "no_parent_window",
            Self::Os(_) => "os",
        }
    }
}

impl std::fmt::Display for WebViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => write!(f, "WebView is not supported on this platform"),
            Self::RuntimeMissing(detail) => write!(
                f,
                "Microsoft Edge WebView2 Runtime not found ({detail}); install it from https://developer.microsoft.com/microsoft-edge/webview2/"
            ),
            Self::NoParentWindow => write!(f, "the host window is not available"),
            Self::Os(detail) => write!(f, "WebView error: {detail}"),
        }
    }
}

impl std::error::Error for WebViewError {}

/// Something that happened in a WebView. Delivered on the UI thread, after
/// the state (`WebView::title`, `WebView::url`...) was updated.
#[derive(Debug, Clone, PartialEq)]
pub enum WebViewEvent {
    /// The engine is ready (after the asynchronous start).
    Ready,
    /// A navigation started.
    NavigationStarted {
        /// Target URL.
        url: String,
    },
    /// Refused by the policy; the page did not change.
    NavigationBlocked {
        /// Blocked URL.
        url: String,
        /// Why the policy blocked it.
        reason: BlockReason,
    },
    /// The policy sends this link to the system browser.
    ExternalLinkRequested {
        /// Link URL.
        url: String,
    },
    /// A navigation ended (`success == false` for network/TLS errors).
    Loaded {
        /// URL of the finished navigation.
        url: String,
        /// False for network or TLS errors.
        /// The browser backend (an `iframe`) cannot see a failed load from
        /// outside and always reports `true`.
        success: bool,
    },
    /// The page title changed.
    TitleChanged(String),
    /// The current URL changed.
    UrlChanged(String),
    /// Back or forward availability changed.
    HistoryChanged {
        /// Whether going back is possible.
        can_go_back: bool,
        /// Whether going forward is possible.
        can_go_forward: bool,
    },
    /// Bridge message accepted by the policy.
    Message {
        /// Origin that sent the message.
        origin: String,
        /// Message body.
        body: String,
    },
    /// Bridge message refused by the policy.
    MessageBlocked {
        /// Origin that sent the refused message.
        origin: String,
        /// Why the policy refused it.
        reason: BlockReason,
    },
    /// A permission request was answered.
    PermissionDecided {
        /// Origin that asked for the permission.
        origin: String,
        /// Permission that was requested.
        kind: PermissionKind,
        /// Whether the permission was granted.
        granted: bool,
    },
    /// A download was blocked by the policy.
    DownloadBlocked {
        /// URL of the blocked download.
        url: String,
    },
    /// A popup was blocked by the policy.
    PopupBlocked {
        /// URL the popup tried to open.
        url: String,
    },
    /// An error reported by the engine.
    Error(WebViewError),
    /// The own window was closed by the user.
    Closed,
}

/// Physical-pixel rectangle relative to the parent window's client area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhysicalRect {
    /// Left edge in physical pixels.
    pub x: i32,
    /// Top edge in physical pixels.
    pub y: i32,
    /// Width in physical pixels.
    pub width: i32,
    /// Height in physical pixels.
    pub height: i32,
}

/// Where the page is placed: the visible (clipped) part of the widget, plus
/// the offset of the whole page inside it (negative when scrolled out).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Placement {
    /// Visible area in the parent client area.
    pub clip: PhysicalRect,
    /// Full page rectangle relative to `clip`'s origin.
    pub page: PhysicalRect,
}

/// What a backend can do. Implementations must never call back into the
/// `WebView` synchronously; they report through [`Sink`](crate::Sink).
pub trait Backend {
    /// Loads `url` (already checked by the policy).
    fn navigate(&mut self, url: &str);
    /// Shows `html` as the page.
    fn navigate_to_string(&mut self, html: &str);
    /// Goes back in history.
    fn go_back(&mut self);
    /// Goes forward in history.
    fn go_forward(&mut self);
    /// Reloads the page.
    fn reload(&mut self);
    /// Stops the current load.
    fn stop(&mut self);
    /// Moves and clips the page (embedded mode).
    fn place(&mut self, placement: Placement);
    /// Shows or hides the page.
    fn set_visible(&mut self, visible: bool);
    /// Sends a JSON message to the page bridge.
    fn post_message(&mut self, json: &str);
    /// Applies a new policy to the running engine.
    fn apply_policy(&mut self, policy: &WebViewPolicy);
    /// Closes the engine; no event follows.
    fn close(&mut self);
}
