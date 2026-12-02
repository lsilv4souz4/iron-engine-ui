//! Navigation and content policy of a WebView.
//!
//! Every decision is a pure function of the policy and the URL, so it is the
//! same on every backend and is tested without a browser. The defaults are
//! the safe ones: permissions denied, downloads, pop-ups and DevTools off,
//! no JS↔Rust bridge, mixed content blocked, certificate errors never ignored.

use crate::url::{scheme_of, Origin};

/// Capability a page may ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermissionKind {
    /// Camera access.
    Camera,
    /// Microphone access.
    Microphone,
    /// Geolocation access.
    Geolocation,
    /// Displaying notifications.
    Notifications,
    /// Reading the clipboard.
    ClipboardRead,
    /// Anything else the engine asks (MIDI, sensors...). Always denied.
    Other,
}

impl PermissionKind {
    /// Stable name used in the audit log and in `allow` attributes.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Geolocation => "geolocation",
            Self::Notifications => "notifications",
            Self::ClipboardRead => "clipboard-read",
            Self::Other => "other",
        }
    }
    /// All the named kinds (without `Other`).
    pub const ALL: [PermissionKind; 5] = [
        Self::Camera,
        Self::Microphone,
        Self::Geolocation,
        Self::Notifications,
        Self::ClipboardRead,
    ];
}

/// Why a navigation or message was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockReason {
    /// The origin is on the deny list.
    Denied,
    /// An allow list exists and the origin is not on it.
    NotAllowed,
    /// `http:` to a non-loopback host while mixed content is blocked.
    Insecure,
    /// Scheme that pages may not navigate to (`javascript:`, `file:`, `data:`...).
    Scheme(String),
    /// The host of an `http(s)` URL is malformed, or it is an
    /// internationalized host in Unicode form while a deny or allow list
    /// exists (the list cannot be trusted to cover its other spelling).
    Host,
    /// Bridge message from an origin outside the bridge list.
    BridgeOrigin,
    /// Bridge message larger than the limit or not valid UTF-8 JSON-ish text.
    BridgeMessage,
    /// The app took the link (it opens one of the app's own
    /// screens), so the page does not load it.
    AppLink,
}

impl BlockReason {
    /// Short code for the audit log.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Denied => "denied",
            Self::NotAllowed => "not-allowed",
            Self::Insecure => "insecure",
            Self::Scheme(_) => "scheme",
            Self::Host => "host",
            Self::BridgeOrigin => "bridge-origin",
            Self::BridgeMessage => "bridge-message",
            Self::AppLink => "app-link",
        }
    }
}

/// Answer of [`WebViewPolicy::decide_navigation`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationDecision {
    /// The navigation is allowed.
    Allow,
    /// The navigation is refused, with the reason.
    Block(BlockReason),
    /// Not allowed inside the WebView, but the policy sends it to the system
    /// browser (`open_external`).
    OpenExternal,
}

/// What an `<iframe>` is about to show (see
/// [`WebViewPolicy::iframe_sandbox`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameContent<'a> {
    /// HTML handed in as text (`srcdoc`): it runs in the host page's origin.
    Inline,
    /// A document loaded from this URL.
    Url(&'a str),
}

/// Policy of one WebView. Build with [`WebViewPolicy::default`] (safe) and
/// adjust fields, or from a security profile (`security` feature).
#[derive(Debug, Clone, PartialEq)]
pub struct WebViewPolicy {
    /// Origin patterns allowed (see [`Origin::matches`]). Empty = every
    /// http/https origin not denied.
    pub allow: Vec<String>,
    /// Origin patterns always refused (wins over `allow`).
    pub deny: Vec<String>,
    /// Links outside `allow` open in the system browser instead of failing.
    pub open_external: bool,
    /// Content-Security-Policy injected in every document (see the backend
    /// notes for where it applies). Read only when the WebView is created:
    /// changing it later through `set_policy` has no effect.
    pub csp: Option<String>,
    /// Refuse `http:` to non-loopback hosts (and active mixed content, which
    /// the engines already block).
    pub block_mixed_content: bool,
    /// Permissions granted per origin pattern. Everything else is denied.
    pub permissions: Vec<(String, PermissionKind)>,
    /// Whether downloads are allowed.
    pub downloads: bool,
    /// Whether popup windows are allowed. No backend opens a child window
    /// with the same policy yet: on Windows a popup is always blocked and
    /// reported (`PopupBlocked`), also when this is `true`.
    pub popups: bool,
    /// Whether developer tools are enabled. Off by default. The policy does
    /// not lock it in release builds: the app decides, in any build, by
    /// setting this field (see the `iron-webview` README).
    pub devtools: bool,
    /// Origins whose pages may exchange messages with Rust. Empty = bridge off.
    pub bridge_origins: Vec<String>,
    /// Largest bridge message accepted, in bytes.
    pub bridge_max_bytes: usize,
    /// Name of the storage profile (cookies, localStorage, cache). WebViews
    /// with different names never share storage. Read only when the WebView
    /// is created.
    pub storage_profile: String,
    /// Nothing persists after the WebView closes (private mode). Read only
    /// when the WebView is created.
    pub ephemeral: bool,
}

impl Default for WebViewPolicy {
    fn default() -> Self {
        Self {
            allow: Vec::new(),
            deny: Vec::new(),
            open_external: false,
            csp: None,
            block_mixed_content: true,
            permissions: Vec::new(),
            downloads: false,
            popups: false,
            devtools: false,
            bridge_origins: Vec::new(),
            bridge_max_bytes: 64 * 1024,
            storage_profile: "default".to_owned(),
            ephemeral: false,
        }
    }
}

impl WebViewPolicy {
    /// Policy that only allows `origins` (patterns) and nothing else.
    pub fn allow_only<I, S>(origins: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            allow: origins.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// Decides a navigation the page or the app started. `about:blank` is
    /// always allowed; other non-http(s) schemes never are (the app's own
    /// HTML goes through `navigate_to_string`, decided by the backend).
    pub fn decide_navigation(&self, url: &str) -> NavigationDecision {
        let scheme = scheme_of(url);
        if url.trim().eq_ignore_ascii_case("about:blank") {
            return NavigationDecision::Allow;
        }
        if scheme != "http" && scheme != "https" {
            return NavigationDecision::Block(BlockReason::Scheme(scheme));
        }
        let Some(origin) = Origin::parse(url) else {
            return NavigationDecision::Block(BlockReason::Host);
        };
        // An IDN host in Unicode form cannot be compared with a list (two
        // spellings name it). With any list present it is refused; with no
        // list there is nothing to get around, so it is decided as usual.
        if !origin.host_is_ascii() && !(self.deny.is_empty() && self.allow.is_empty()) {
            return NavigationDecision::Block(BlockReason::Host);
        }
        if self.deny.iter().any(|p| origin.matches(p)) {
            return NavigationDecision::Block(BlockReason::Denied);
        }
        if self.block_mixed_content && !origin.is_secure() && !origin.is_loopback() {
            return NavigationDecision::Block(BlockReason::Insecure);
        }
        if !self.allow.is_empty() && !self.allow.iter().any(|p| origin.matches(p)) {
            return if self.open_external {
                NavigationDecision::OpenExternal
            } else {
                NavigationDecision::Block(BlockReason::NotAllowed)
            };
        }
        NavigationDecision::Allow
    }

    /// Whether the page at `url` gets `kind`. Denied unless granted for its origin.
    pub fn permission(&self, url: &str, kind: PermissionKind) -> bool {
        if kind == PermissionKind::Other {
            return false;
        }
        let Some(origin) = Origin::parse(url) else {
            return false;
        };
        if self.decide_navigation(url) != NavigationDecision::Allow {
            return false;
        }
        self.permissions
            .iter()
            .any(|(pattern, granted)| *granted == kind && origin.matches(pattern))
    }

    /// Permissions granted to `url`, for the `allow` attribute of an iframe.
    pub fn granted_for(&self, url: &str) -> Vec<PermissionKind> {
        PermissionKind::ALL
            .into_iter()
            .filter(|kind| self.permission(url, *kind))
            .collect()
    }

    /// The JS↔Rust bridge is open for a page at `url`.
    pub fn bridge_allowed(&self, url: &str) -> bool {
        let Some(origin) = Origin::parse(url) else {
            return false;
        };
        self.decide_navigation(url) == NavigationDecision::Allow
            && self.bridge_origins.iter().any(|p| origin.matches(p))
    }

    /// Validates a message from the page at `source` (size, control characters).
    pub fn validate_message(&self, source: &str, body: &str) -> Result<(), BlockReason> {
        if !self.bridge_allowed(source) {
            return Err(BlockReason::BridgeOrigin);
        }
        if body.len() > self.bridge_max_bytes
            || body
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(BlockReason::BridgeMessage);
        }
        Ok(())
    }

    /// The `sandbox` attribute of an `<iframe>` about to show `content`, in a
    /// page whose origin is `host_origin` (the web host's `location.origin`).
    ///
    /// Scripts and forms are always allowed; pop-ups and downloads follow
    /// the policy. `allow-same-origin` is given only to a document of
    /// **another** origin, which then keeps its own cookies and storage.
    /// With `allow-scripts`, a document of the host's own origin would not
    /// be sandboxed at all: its script reaches the host's DOM, cookies and
    /// storage, and can remove the attribute. So inline HTML (`srcdoc`,
    /// which runs in the host's origin), a URL of the host's origin and a
    /// URL that cannot be told apart from it (relative, malformed) run in
    /// an opaque origin instead.
    pub fn iframe_sandbox(&self, content: FrameContent<'_>, host_origin: &str) -> String {
        let foreign = match content {
            FrameContent::Inline => false,
            FrameContent::Url(url) => match (Origin::parse(url), Origin::parse(host_origin)) {
                (Some(target), Some(host)) => target != host,
                // An opaque or relative target, or a host we cannot read:
                // not provably foreign.
                _ => false,
            },
        };
        let mut tokens = vec!["allow-scripts", "allow-forms"];
        if foreign {
            tokens.push("allow-same-origin");
        }
        if self.popups {
            tokens.push("allow-popups");
        }
        if self.downloads {
            tokens.push("allow-downloads");
        }
        tokens.join(" ")
    }

    /// Script that installs [`csp`](Self::csp) as a `<meta>` at document
    /// creation, or `None` without CSP. The value is escaped for a JS string.
    pub fn csp_script(&self) -> Option<String> {
        let csp = self.csp.as_deref()?.trim();
        if csp.is_empty() {
            return None;
        }
        let escaped: String = csp
            .chars()
            .flat_map(|c| match c {
                '\\' => vec!['\\', '\\'],
                '"' => vec!['\\', '"'],
                '<' => "\\u003c".chars().collect(),
                c if c.is_control() => vec![' '],
                c => vec![c],
            })
            .collect();
        Some(format!(
            "(function(){{var m=document.createElement('meta');m.httpEquiv='Content-Security-Policy';m.content=\"{escaped}\";(document.head||document.documentElement).prepend(m);}})();"
        ))
    }
}

/// Default CSP of the strict profile: same-origin resources, no plugins,
/// no inline scripts from other origins, no framing.
pub const STRICT_CSP: &str = "default-src 'self'; object-src 'none'; base-uri 'self'; frame-ancestors 'none'; upgrade-insecure-requests";

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "https://app.example.com";

    fn has(sandbox: &str, token: &str) -> bool {
        sandbox.split(' ').any(|t| t == token)
    }

    /// `allow-scripts` with `allow-same-origin` is no sandbox for a
    /// document of the host's own origin: its script reaches the host's DOM,
    /// cookies and storage, and can remove the attribute. Inline HTML
    /// (`srcdoc`) runs in the host's origin, so it never gets both.
    #[test]
    fn inline_html_is_never_same_origin_with_the_host() {
        let sandbox = WebViewPolicy::default().iframe_sandbox(FrameContent::Inline, HOST);
        assert!(has(&sandbox, "allow-scripts"), "{sandbox}");
        assert!(!has(&sandbox, "allow-same-origin"), "{sandbox}");
    }

    #[test]
    fn a_page_of_the_hosts_own_origin_is_not_same_origin_either() {
        let policy = WebViewPolicy::default();
        for url in [
            "https://app.example.com/help.html",
            "https://APP.example.com:443/",
            // Relative and unparsable targets resolve against the host.
            "/help.html",
            "help.html",
            "",
        ] {
            let sandbox = policy.iframe_sandbox(FrameContent::Url(url), HOST);
            assert!(!has(&sandbox, "allow-same-origin"), "{url}: {sandbox}");
        }
    }

    #[test]
    fn a_page_of_another_origin_keeps_its_own_origin() {
        let policy = WebViewPolicy::default();
        for url in [
            "https://docs.example.com/",
            "http://app.example.com/",
            "https://app.example.com:8443/",
        ] {
            let sandbox = policy.iframe_sandbox(FrameContent::Url(url), HOST);
            assert!(has(&sandbox, "allow-same-origin"), "{url}: {sandbox}");
            assert!(has(&sandbox, "allow-scripts") && has(&sandbox, "allow-forms"));
        }
    }

    #[test]
    fn popups_and_downloads_follow_the_policy() {
        let policy = WebViewPolicy {
            popups: false,
            downloads: false,
            ..WebViewPolicy::default()
        };
        let closed = policy.iframe_sandbox(FrameContent::Inline, HOST);
        assert!(!has(&closed, "allow-popups") && !has(&closed, "allow-downloads"));
        let policy = WebViewPolicy {
            popups: true,
            downloads: true,
            ..WebViewPolicy::default()
        };
        let open = policy.iframe_sandbox(FrameContent::Inline, HOST);
        assert!(has(&open, "allow-popups") && has(&open, "allow-downloads"));
        for never in [
            "allow-top-navigation",
            "allow-modals",
            "allow-popups-to-escape-sandbox",
        ] {
            assert!(!has(&open, never), "{never}");
        }
    }

    #[test]
    fn defaults_are_safe() {
        let p = WebViewPolicy::default();
        assert_eq!(
            p.decide_navigation("https://example.com"),
            NavigationDecision::Allow
        );
        assert_eq!(
            p.decide_navigation("about:blank"),
            NavigationDecision::Allow
        );
        assert_eq!(
            p.decide_navigation("http://example.com"),
            NavigationDecision::Block(BlockReason::Insecure)
        );
        assert_eq!(
            p.decide_navigation("http://localhost:8080"),
            NavigationDecision::Allow
        );
        for url in [
            "javascript:alert(1)",
            "file:///c:/",
            "data:text/html,x",
            "ftp://x",
        ] {
            assert!(matches!(
                p.decide_navigation(url),
                NavigationDecision::Block(BlockReason::Scheme(_))
            ));
        }
        for kind in PermissionKind::ALL {
            assert!(!p.permission("https://example.com", kind));
        }
        assert!(!p.downloads && !p.popups && !p.devtools && !p.ephemeral);
        assert!(!p.bridge_allowed("https://example.com"));
    }

    #[test]
    fn allow_deny_and_external() {
        let mut p = WebViewPolicy::allow_only(["https://*.example.com", "https://example.com"]);
        p.deny.push("https://bad.example.com".into());
        assert_eq!(
            p.decide_navigation("https://a.example.com/x"),
            NavigationDecision::Allow
        );
        assert_eq!(
            p.decide_navigation("https://bad.example.com"),
            NavigationDecision::Block(BlockReason::Denied)
        );
        assert_eq!(
            p.decide_navigation("https://other.org"),
            NavigationDecision::Block(BlockReason::NotAllowed)
        );
        p.open_external = true;
        assert_eq!(
            p.decide_navigation("https://other.org"),
            NavigationDecision::OpenExternal
        );
    }

    #[test]
    fn permissions_and_bridge_per_origin() {
        let mut p = WebViewPolicy::default();
        p.permissions
            .push(("https://meet.example.com".into(), PermissionKind::Camera));
        p.bridge_origins.push("https://app.example.com".into());
        assert!(p.permission("https://meet.example.com/r", PermissionKind::Camera));
        assert!(!p.permission("https://meet.example.com/r", PermissionKind::Microphone));
        assert!(!p.permission("https://evil.com", PermissionKind::Camera));
        assert!(!p.permission("https://meet.example.com", PermissionKind::Other));
        assert_eq!(
            p.granted_for("https://meet.example.com"),
            vec![PermissionKind::Camera]
        );
        assert!(p
            .validate_message("https://app.example.com/", "{\"a\":1}")
            .is_ok());
        assert_eq!(
            p.validate_message("https://evil.com/", "{}"),
            Err(BlockReason::BridgeOrigin)
        );
        assert_eq!(
            p.validate_message("https://app.example.com/", "a\u{0}b"),
            Err(BlockReason::BridgeMessage)
        );
        let big = "x".repeat(p.bridge_max_bytes + 1);
        assert_eq!(
            p.validate_message("https://app.example.com/", &big),
            Err(BlockReason::BridgeMessage)
        );
    }

    #[test]
    fn csp_script_escapes() {
        let mut p = WebViewPolicy::default();
        assert!(p.csp_script().is_none());
        p.csp = Some("default-src 'self'\"</script>".into());
        let script = p.csp_script().unwrap_or_default();
        assert!(script.contains("\\\""));
        assert!(!script.contains("</script>"));
    }

    #[test]
    fn deny_list_catches_a_trailing_dot_on_the_host() {
        let mut p = WebViewPolicy::default();
        p.deny.push("https://bad.com".into());
        assert_eq!(
            p.decide_navigation("https://bad.com."),
            NavigationDecision::Block(BlockReason::Denied)
        );
        assert_eq!(
            p.decide_navigation("https://BAD.com./x"),
            NavigationDecision::Block(BlockReason::Denied)
        );
    }

    #[test]
    fn hosts_with_percent_escapes_are_decoded_before_the_lists() {
        let mut p = WebViewPolicy::default();
        p.deny.push("https://bad.com".into());
        for url in [
            "https://%62ad.com",
            "https://bad%2Ecom",
            "https://b%61d.com/",
        ] {
            assert_eq!(
                p.decide_navigation(url),
                NavigationDecision::Block(BlockReason::Denied),
                "{url}"
            );
        }
        // A broken escape is a malformed host, with a reason of its own.
        assert_eq!(
            p.decide_navigation("https://bad%2"),
            NavigationDecision::Block(BlockReason::Host)
        );
    }

    #[test]
    fn a_policy_without_lists_keeps_allowing_idn_and_escaped_hosts() {
        // No list to get around: these navigations were allowed before the
        // host normalization and stay allowed.
        let p = WebViewPolicy::default();
        for url in ["https://bücher.example/", "https://%62ad.com/"] {
            assert_eq!(p.decide_navigation(url), NavigationDecision::Allow, "{url}");
        }
    }

    #[test]
    fn non_ascii_hosts_are_refused_and_punycode_is_compared_as_ascii() {
        let mut p = WebViewPolicy::default();
        p.deny.push("https://xn--bcher-kva.example".into());
        assert_eq!(
            p.decide_navigation("https://XN--BCHER-KVA.example"),
            NavigationDecision::Block(BlockReason::Denied)
        );
        for url in ["https://bücher.example", "https://BÜCHER.example"] {
            assert_eq!(
                p.decide_navigation(url),
                NavigationDecision::Block(BlockReason::Host),
                "{url}"
            );
        }
        // Allow lists fail closed for non-ASCII hosts too.
        let q = WebViewPolicy::allow_only(["https://example.com"]);
        assert_eq!(
            q.decide_navigation("https://exämple.com"),
            NavigationDecision::Block(BlockReason::Host)
        );
    }
}
