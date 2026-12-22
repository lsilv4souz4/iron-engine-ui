//! Server configuration, errors, access tokens and app hooks.
//! Split out of `server.rs`; every public item keeps its
//! `iron_mcp::server` path.

use super::*;

/// Why the server refuses to start.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpError {
    /// The security profile does not allow MCP (`mcp_allowed`).
    DisabledByProfile,
    /// Transport failure (bind, I/O).
    Transport(String),
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DisabledByProfile => write!(f, "MCP is disabled by the security profile"),
            Self::Transport(e) => write!(f, "MCP transport: {e}"),
        }
    }
}

impl std::error::Error for McpError {}

/// Server configuration.
#[derive(Debug, Clone)]
pub struct McpConfig {
    /// Server name reported to clients.
    pub name: String,
    /// Server version reported to clients.
    pub version: String,
    /// Per-session secret required by the HTTP transport (`Authorization: Bearer`).
    pub token: String,
    /// Tools that may be called; others are hidden and refused.
    pub allowed_tools: Vec<String>,
    /// Mutating calls wait for [`McpServer::resolve_confirmation`].
    pub confirm_mutating: bool,
    /// The window capture resource is offered.
    pub allow_capture: bool,
    /// Audit log of tool calls.
    pub audit: AuditLog,
    /// Scopes the session may reach; a tool outside them is refused even
    /// when it is in `allowed_tools`.
    pub scopes: ScopeSet,
    /// The session refuses every call after this long (`None`: no limit).
    pub session_ttl: Option<std::time::Duration>,
    /// Calls per second (bucket of one second); `None`: no limit.
    pub rate_limit: Option<u32>,
    /// The web build may be switched on by the page's address (`?mcp=1`). Off
    /// by default: an address anybody can send must not open the app to an
    /// automation client. An app that wants it says so, see
    /// [`with_web_link`](Self::with_web_link) and [`link_enables`](Self::link_enables).
    pub allow_web_link: bool,
}

impl McpConfig {
    /// Configuration allowed by `profile`, or an error when the profile
    /// forbids MCP. Read-only tools only; capture only without capture protection.
    pub fn from_profile(profile: &SecurityProfile) -> Result<Self, McpError> {
        if !profile.mcp_allowed {
            return Err(McpError::DisabledByProfile);
        }
        let audit = AuditLog::default();
        audit.set_enabled(true);
        Ok(Self {
            name: "iron-engine-ui".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            token: new_token(),
            allowed_tools: read_only_tools(),
            confirm_mutating: false,
            allow_capture: !profile.capture_protection,
            audit,
            scopes: if profile.capture_protection {
                ScopeSet::of([Scope::Read, Scope::Debug])
            } else {
                ScopeSet::of([Scope::Read, Scope::Debug, Scope::Capture])
            },
            session_ttl: None,
            rate_limit: Some(DEFAULT_RATE_LIMIT),
            allow_web_link: false,
        })
    }

    /// Lets the page's address switch the MCP server on in the web build
    /// (`?mcp=1`); see [`link_enables`](Self::link_enables).
    pub fn with_web_link(mut self, allow: bool) -> Self {
        self.allow_web_link = allow;
        self
    }

    /// Whether the address query `search` (`"?mcp=1&x=2"`, with or without
    /// the `?`) turns the server on: it asks for it **and** this app allowed
    /// links to ask. Without the app's explicit option every link is ignored.
    pub fn link_enables(&self, search: &str) -> bool {
        self.allow_web_link && link_asks_for_mcp(search)
    }

    /// Development configuration: every tool and every scope (capture only
    /// without capture protection). For debug builds and dev tools; a
    /// shipped app keeps [`from_profile`](Self::from_profile).
    pub fn development(profile: &SecurityProfile) -> Result<Self, McpError> {
        Ok(Self::from_profile(profile)?.with_all_tools())
    }

    /// Restricts the session to `scopes`.
    pub fn with_scopes(mut self, scopes: ScopeSet) -> Self {
        self.scopes = scopes;
        self
    }

    /// The session refuses every call once `ttl` has passed since the server started.
    pub fn with_session_ttl(mut self, ttl: std::time::Duration) -> Self {
        self.session_ttl = Some(ttl);
        self
    }

    /// At most `calls_per_second` calls (`None` lifts the limit).
    pub fn with_rate_limit(mut self, calls_per_second: Option<u32>) -> Self {
        self.rate_limit = calls_per_second;
        self
    }

    /// Restricts the allowed tools to the known names in `tools`; unknown names are dropped.
    pub fn with_tools<I, S>(mut self, tools: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_tools = tools
            .into_iter()
            .map(Into::into)
            .filter(|t: &String| all_tools().any(|(name, _, _)| name == t))
            .collect();
        self
    }

    /// Every tool and every scope (for development tools such as the
    /// gallery); capture still needs `allow_capture`.
    pub fn with_all_tools(mut self) -> Self {
        self.scopes = if self.allow_capture {
            ScopeSet::all()
        } else {
            ScopeSet::all().without(Scope::Capture)
        };
        self.with_tools(all_tools().map(|(name, _, _)| *name))
    }

    /// Sets whether mutating calls wait for user confirmation.
    pub fn with_confirmation(mut self, confirm: bool) -> Self {
        self.confirm_mutating = confirm;
        self
    }

    /// Replaces the audit log.
    pub fn with_audit(mut self, audit: AuditLog) -> Self {
        self.audit = audit;
        self
    }

    /// Whether `tool` is in the allowed set and inside the granted scopes.
    pub fn is_allowed(&self, tool: &str) -> bool {
        self.allowed_tools.iter().any(|t| t == tool)
            && tool_scope(tool).is_some_and(|scope| self.scopes.contains(scope))
            && (tool_scope(tool) != Some(Scope::Capture) || self.allow_capture)
    }
}

/// Where development sessions keep `capture_screenshot` baselines as PNG
/// files (relative to the working directory); see [`McpServer::set_baseline_dir`].
pub const DEFAULT_BASELINE_DIR: &str = "target/mcp-baselines";
/// Environment variable with the baseline folder, in place of
/// [`DEFAULT_BASELINE_DIR`]: one kept from run to run (outside `target/`).
pub const BASELINE_DIR_VAR: &str = "IRON_MCP_BASELINES";

/// Default call rate of [`McpConfig::from_profile`] (calls per second).
pub const DEFAULT_RATE_LIMIT: u32 = 200;

/// 128-bit random token (hex) from the system's secure generator, through
/// `iron-platform-detect` (`BCryptGenRandom` on Windows, `/dev/urandom` on
/// Linux, macOS, iOS and Android, `crypto.getRandomValues` in the browser).
/// Without a secure source the token is empty, and [`token_matches`] refuses
/// every request: the session stays locked, never open with a weak token.
pub fn new_token() -> String {
    let mut bytes = [0u8; 16];
    match iron_platform_detect::secure_random(&mut bytes) {
        Ok(()) => iron_platform::random::to_hex(&bytes),
        Err(_) => String::new(),
    }
}

/// File of the session token inside the app's data folder (see
/// [`deliver_token`]).
pub const TOKEN_FILE: &str = "mcp-token";

/// Where [`deliver_token`] put the token. Safe to log: it is the place, not
/// the token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenDelivery {
    /// The file, on the desktop systems.
    pub path: Option<std::path::PathBuf>,
    /// Where, in words, for a log line or a settings screen.
    pub place: String,
}

/// Why [`deliver_token`] or [`remove_token_file`] failed. The text names the
/// place, never the token.
#[derive(Debug)]
#[non_exhaustive]
pub enum McpTokenFileError {
    /// The token file in the app's data folder could not be written or
    /// removed.
    File {
        /// The token file.
        path: std::path::PathBuf,
        /// What the system answered.
        source: std::io::Error,
    },
    /// The app's storage (web, Android) refused the token.
    Storage(iron_platform::PlatformError),
}

impl std::fmt::Display for McpTokenFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File { path, source } => write!(f, "token file {}: {source}", path.display()),
            Self::Storage(e) => write!(f, "token in the app's storage: {e}"),
        }
    }
}

impl std::error::Error for McpTokenFileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::File { source, .. } => Some(source),
            Self::Storage(e) => Some(e),
        }
    }
}

/// The token file of `application` in the user's data folder
/// (`%LOCALAPPDATA%\<application>\mcp-token`,
/// `~/Library/Application Support/<application>/mcp-token`,
/// `$XDG_DATA_HOME` or `~/.local/share/<application>/mcp-token`). `None`
/// where the system has no such folder to give (Android and the web keep the
/// token in the app's own storage).
pub fn token_file_path(application: &str) -> Option<std::path::PathBuf> {
    iron_platform::DataDirStorage::new(iron_platform_detect::detect_family())
        .app_root(application)
        .ok()
        .map(|folder| folder.join(TOKEN_FILE))
}

/// Gives the session `token` to whoever is allowed to read it: a file in the
/// app's data folder, created readable only by its owner where the system
/// has the permission (Linux and macOS mode 0600; on Windows a protected
/// DACL with the user alone; Android and iOS data is private to the app). An
/// automation client of the same user, a local AI model among them, reads
/// the file and sends the token as `Authorization: Bearer <token>`, or as
/// the second argument of the web page's `iron_mcp_request`.
///
/// The token never goes to a log, a console or the screen: an app writes
/// [`TokenDelivery::place`] to its log if it wants a trace. The web and
/// Android, which have no folder to give, keep it in the app's storage under
/// [`TOKEN_FILE`]. Overwrites the token of an earlier run.
///
/// # Errors
/// [`McpTokenFileError`] says what failed; the server works without a
/// delivery, and no client can read the token then.
pub fn deliver_token(application: &str, token: &str) -> Result<TokenDelivery, McpTokenFileError> {
    if let Some(path) = token_file_path(application) {
        if let Err(source) = iron_platform_detect::write_private_file(&path, token.as_bytes()) {
            return Err(McpTokenFileError::File { path, source });
        }
        return Ok(TokenDelivery {
            place: path.display().to_string(),
            path: Some(path),
        });
    }
    iron_platform_detect::detect()
        .storage
        .open(application)
        .and_then(|storage| storage.write(TOKEN_FILE, token.as_bytes()))
        .map_err(McpTokenFileError::Storage)?;
    Ok(TokenDelivery {
        path: None,
        place: format!("the app's storage, key {TOKEN_FILE}"),
    })
}

/// Deletes the token [`deliver_token`] wrote: an app calls it when it stops
/// serving MCP or exits, so a file never outlives the token it holds.
/// Nothing to delete is not an error.
pub fn remove_token_file(application: &str) -> Result<(), McpTokenFileError> {
    if let Some(path) = token_file_path(application) {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(McpTokenFileError::File { path, source }),
        };
    }
    iron_platform_detect::detect()
        .storage
        .open(application)
        .and_then(|storage| storage.remove(TOKEN_FILE))
        .map_err(McpTokenFileError::Storage)
}

/// Whether the address query `search` (`"?mcp=1&x=2"`, with or without the
/// `?`) has `mcp=1`: a link asking for the MCP server. Only
/// [`McpConfig::link_enables`] says whether the app lets it.
pub fn link_asks_for_mcp(search: &str) -> bool {
    search
        .trim_start_matches('?')
        .split('&')
        .any(|pair| pair == "mcp=1")
}

/// Constant-time comparison of tokens.
pub fn token_matches(expected: &str, given: &str) -> bool {
    let (a, b) = (expected.as_bytes(), given.as_bytes());
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Opens a page by id; `false` for an unknown id.
pub type NavigateHook = Rc<dyn Fn(&str) -> bool>;
/// Told about a call waiting for the user: `(confirmation id, description)`.
pub type ConfirmationHook = Rc<dyn Fn(u64, &str)>;

/// How `navigate` leaves the page it opens when asked to recreate it
/// (`state` argument). Without the argument the page is shown as it is, with
/// whatever the session did to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageState {
    /// From zero: new widget instances with the defaults of the page, none of
    /// the state the session gave it, and the engine's text cache emptied, so
    /// the first frames pay what a first visit pays.
    Fresh,
    /// New widget instances that take back the state the app keeps for the
    /// page (what a view rebuilt from its model shows).
    Session,
}

impl PageState {
    /// The value of the `state` argument.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Session => "session",
        }
    }
}

/// The app's navigation as text and its way back: with it, `lifecycle`
/// `save_state` keeps where the user was (the screens open and their
/// history) under [`NAVIGATION_STATE`], `restore_state` goes back there and
/// `diff_state` shows a navigation as a change. A router gives both
/// halves; an app without one leaves the hook empty.
#[derive(Clone)]
pub struct NavigationState {
    /// The navigation now; `None` while it cannot be read.
    pub capture: Rc<dyn Fn() -> Option<String>>,
    /// Goes back to a captured navigation; `false` when the text is not
    /// one (another version of the app's routes).
    pub restore: Rc<dyn Fn(&str) -> bool>,
}

impl std::fmt::Debug for NavigationState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavigationState").finish_non_exhaustive()
    }
}

/// The name of the navigation in a captured state.
pub const NAVIGATION_STATE: &str = "@navigation";

/// Rebuilds the page shown as [`PageState`] says; `false` when there
/// is no page to rebuild.
pub type RecreateHook = Rc<dyn Fn(PageState) -> bool>;

/// What the app adds: its pages, navigation and commands.
#[derive(Default, Clone)]
pub struct AppHooks {
    /// `(id, title)` of the app's pages.
    pub pages: Vec<(String, String)>,
    /// Returns the id of the page currently shown.
    pub current_page: Option<Rc<dyn Fn() -> String>>,
    /// Opens a page by id; returns false for an unknown id.
    pub navigate: Option<NavigateHook>,
    /// Rebuilds the page shown (`navigate` with `state`).
    pub recreate: Option<RecreateHook>,
    /// The navigation, kept and restored with the app's state.
    pub navigation_state: Option<NavigationState>,
    /// Command registry exposed to clients.
    pub commands: Option<CommandRegistry>,
    /// Called when a mutating call waits for the user (id, description).
    pub on_confirmation: Option<ConfirmationHook>,
    /// Called when a confirmation the app was shown is withdrawn without
    /// the user's answer (the client gave up or the request timed out): the
    /// app takes its dialog off the screen. The argument is the id given to
    /// `on_confirmation`.
    pub on_confirmation_expired: Option<Rc<dyn Fn(u64)>>,
}

impl std::fmt::Debug for AppHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppHooks")
            .field("pages", &self.pages.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Result<McpConfig, McpError> {
        let profile = SecurityProfile {
            mcp_allowed: true,
            ..SecurityProfile::default()
        };
        McpConfig::from_profile(&profile)
    }

    /// M15: 128 bits from the system's generator, as 32 hex digits, never the
    /// same twice.
    #[test]
    fn the_token_is_128_random_bits_in_hex() -> Result<(), McpError> {
        let (a, b) = (new_token(), new_token());
        for token in [&a, &b] {
            assert_eq!(token.len(), 32, "{token}");
            assert!(token.bytes().all(|c| c.is_ascii_hexdigit()), "{token}");
            assert!(token_matches(token, token));
        }
        assert_ne!(a, b);
        assert_ne!(config()?.token, config()?.token);
        Ok(())
    }

    /// H3: a link cannot switch the MCP server on unless the app said so.
    #[test]
    fn a_link_switches_mcp_on_only_where_the_app_allows_it() -> Result<(), McpError> {
        for asks in ["?mcp=1", "mcp=1", "?x=2&mcp=1", "?mcp=1&mcp-confirm=1"] {
            assert!(link_asks_for_mcp(asks), "{asks}");
            assert!(!config()?.link_enables(asks), "default: {asks}");
            assert!(config()?.with_web_link(true).link_enables(asks), "{asks}");
        }
        for not in [
            "",
            "?",
            "?mcp=0",
            "?mcp=10",
            "?xmcp=1",
            "?mcp",
            "?mcp-confirm=1",
        ] {
            assert!(!link_asks_for_mcp(not), "{not}");
            assert!(!config()?.with_web_link(true).link_enables(not), "{not}");
        }
        assert!(!config()?.allow_web_link);
        Ok(())
    }

    /// D-E: the token reaches a local client through a file in the app's data
    /// folder, and the delivery names the place, never the token.
    #[test]
    fn the_token_is_delivered_to_a_file_in_the_app_data_folder() {
        let app = "iron-mcp-token-test";
        let token = new_token();
        match (token_file_path(app), deliver_token(app, &token)) {
            (Some(path), Ok(delivery)) => {
                assert_eq!(delivery.path.as_deref(), Some(path.as_path()));
                assert!(path.ends_with(
                    format!("{app}/{TOKEN_FILE}").replace('/', std::path::MAIN_SEPARATOR_STR)
                ));
                assert_eq!(
                    std::fs::read_to_string(&path).ok().as_deref(),
                    Some(token.as_str())
                );
                assert!(!delivery.place.contains(&token), "{}", delivery.place);
                // A second run replaces it.
                let next = new_token();
                assert!(deliver_token(app, &next).is_ok());
                assert_eq!(
                    std::fs::read_to_string(&path).ok().as_deref(),
                    Some(next.as_str())
                );
                assert!(remove_token_file(app).is_ok());
                assert!(!path.exists());
                assert!(remove_token_file(app).is_ok(), "nothing to delete is fine");
                if let Some(folder) = path.parent() {
                    let _ = std::fs::remove_dir(folder);
                }
            }
            // Android and the web: no folder to give; the app's own storage
            // answers or says why it cannot (a page without storage).
            (None, delivered) => {
                if let Ok(delivery) = delivered {
                    assert!(delivery.path.is_none());
                    assert!(delivery.place.contains(TOKEN_FILE), "{}", delivery.place);
                    assert!(remove_token_file(app).is_ok());
                }
            }
            (Some(_), Err(why)) => {
                assert_eq!(why.to_string(), "", "the data folder refused the token")
            }
        }
    }

    #[test]
    fn mcp_token_file_error_names_the_place_and_keeps_the_cause() {
        use std::error::Error as _;
        let path = std::path::PathBuf::from("data").join(TOKEN_FILE);
        let file = McpTokenFileError::File {
            path: path.clone(),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
        };
        assert!(matches!(&file, McpTokenFileError::File { path: p, .. } if *p == path));
        assert_eq!(
            file.to_string(),
            format!("token file {}: denied", path.display())
        );
        assert_eq!(
            file.source().map(|e| e.to_string()).as_deref(),
            Some("denied")
        );
        let storage =
            McpTokenFileError::Storage(iron_platform::PlatformError::Failed("full".into()));
        assert!(matches!(storage, McpTokenFileError::Storage(_)));
        assert!(
            storage
                .to_string()
                .starts_with("token in the app's storage: "),
            "{storage}"
        );
        assert!(storage.source().is_some());
    }
}
