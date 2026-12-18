//! Security profile of the user, presets, administrator locks and
//! persistence in the platform key-value storage (the same storage family
//! the workspace persistence uses).

use super::attempts::AttemptPolicy;
use iron_platform::{KeyValueStorage, PlatformResult};
use std::sync::Arc;
use std::time::Duration;

/// Type of the value a [`SettingKey`] takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingType {
    /// On/off value ([`SettingValue::Bool`]).
    Bool,
    /// Numeric value ([`SettingValue::Int`]).
    Int,
    /// List of patterns ([`SettingValue::List`]).
    List,
}

/// Why a setting change or an administrator lock was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SettingError {
    /// The value has another type than the key takes.
    WrongType {
        /// Type the key takes.
        expected: SettingType,
    },
    /// The number is outside the range the key accepts.
    OutOfRange {
        /// Smallest accepted value.
        min: u32,
        /// Largest accepted value.
        max: u32,
    },
    /// The administrator locks the key (user changes only).
    Locked,
}

impl std::fmt::Display for SettingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongType { expected } => write!(f, "the setting takes a {expected:?} value"),
            Self::OutOfRange { min, max } => write!(f, "the value must be from {min} to {max}"),
            Self::Locked => f.write_str("the setting is locked by the administrator"),
        }
    }
}

impl std::error::Error for SettingError {}

/// Why a persisted profile text was not accepted. The profile is never
/// guessed: a caller that wants to go on uses
/// [`SecurityProfile::safe_default`] explicitly.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProfileError {
    /// The text is empty.
    Empty,
    /// The stored bytes are not valid UTF-8.
    InvalidUtf8,
    /// No `version` line, or one this build does not read.
    UnsupportedVersion(Option<String>),
    /// The closing line is missing (the file was cut short).
    Truncated,
    /// No `preset` line.
    MissingPreset,
    /// The `preset` id is not one of [`SecurityPreset::ALL`].
    UnknownPreset(String),
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("the saved profile is empty"),
            Self::InvalidUtf8 => f.write_str("the saved profile is not valid UTF-8"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported profile version {v:?}"),
            Self::Truncated => f.write_str("the saved profile is cut short"),
            Self::MissingPreset => f.write_str("the saved profile has no preset"),
            Self::UnknownPreset(id) => write!(f, "unknown preset {id:?}"),
        }
    }
}

impl std::error::Error for ProfileError {}

/// Why [`SecurityStore::load`] failed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProfileLoadError {
    /// The storage could not be read.
    Storage(iron_platform::PlatformError),
    /// The saved text was refused.
    Profile(ProfileError),
}

impl std::fmt::Display for ProfileLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(e) => write!(f, "cannot read the saved profile: {e:?}"),
            Self::Profile(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ProfileLoadError {}

/// Starting point of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecurityPreset {
    /// No optional policy is active (WebView defaults stay safe).
    Off,
    /// Recommended defaults for most users.
    Standard,
    /// Maximum protection (short lockouts, idle lock, ephemeral WebView).
    Strict,
    /// Edited by the user or the app.
    Custom,
}

impl SecurityPreset {
    /// Every preset, in settings page order.
    pub const ALL: [SecurityPreset; 4] = [Self::Off, Self::Standard, Self::Strict, Self::Custom];

    /// Stable id used in the persisted text.
    pub fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Standard => "standard",
            Self::Strict => "strict",
            Self::Custom => "custom",
        }
    }

    /// Preset with the given id, if any.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }

    /// Label in the UI language.
    pub fn label(self, strings: &iron_engine_core::locale::UiStrings) -> &'static str {
        match self {
            Self::Off => strings.security_profile_off,
            Self::Standard => strings.security_profile_standard,
            Self::Strict => strings.security_profile_strict,
            Self::Custom => strings.security_profile_custom,
        }
    }
}

/// WebView part of the profile, as plain data (iron-webview turns it into a
/// `WebViewPolicy` with its `security` feature).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSettings {
    /// Allowed origin patterns.
    pub allow: Vec<String>,
    /// Denied origin patterns.
    pub deny: Vec<String>,
    /// Opens external links in the system browser.
    pub open_external: bool,
    /// Content Security Policy, if any.
    pub csp: Option<String>,
    /// Blocks HTTP content on HTTPS pages.
    pub block_mixed_content: bool,
    /// `(origin pattern, permission)`, permission one of `camera`,
    /// `microphone`, `geolocation`, `notifications`, `clipboard-read`.
    pub permissions: Vec<(String, String)>,
    /// Allows downloads.
    pub downloads: bool,
    /// Allows new windows.
    pub popups: bool,
    /// Allows the developer tools.
    pub devtools: bool,
    /// Origins that may use the native bridge.
    pub bridge_origins: Vec<String>,
    /// Name of the storage profile.
    pub storage_profile: String,
    /// Discards the browsing data when closed.
    pub ephemeral: bool,
}

impl Default for WebSettings {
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
            storage_profile: "default".to_owned(),
            ephemeral: false,
        }
    }
}

/// Every policy of the security module, as the user (or the app) set it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityProfile {
    /// Starting point chosen by the user.
    pub preset: SecurityPreset,
    /// Limits wrong attempts (passwords, codes).
    pub attempts_enabled: bool,
    /// Wrong attempts allowed before the lockout.
    pub max_attempts: u32,
    /// Lockout duration, in seconds.
    pub lockout_secs: u32,
    /// Limits how often actions run.
    pub rate_limit_enabled: bool,
    /// Actions allowed per rate window.
    pub rate_burst: u32,
    /// Rate window, in seconds.
    pub rate_window_secs: u32,
    /// Locks the session after inactivity.
    pub idle_lock_enabled: bool,
    /// Inactivity time before the lock, in minutes.
    pub idle_minutes: u32,
    /// Locks the session when the window is minimized.
    pub lock_on_minimize: bool,
    /// Blocks copying sensitive text.
    pub block_copy: bool,
    /// Seconds until the clipboard is cleared.
    pub clipboard_clear_secs: u32,
    /// Asks the system to hide the window from screen capture.
    pub capture_protection: bool,
    /// Records security events in the audit log.
    pub audit: bool,
    /// The MCP server (crate iron-mcp) may start.
    pub mcp_allowed: bool,
    /// WebView settings.
    pub web: WebSettings,
}

impl Default for SecurityProfile {
    fn default() -> Self {
        Self::preset(SecurityPreset::Off)
    }
}

impl SecurityProfile {
    /// The profile to use when the saved one cannot be read: the recommended
    /// defaults (`Standard`), never `Off`. Callers choose this explicitly.
    pub fn safe_default() -> Self {
        Self::preset(SecurityPreset::Standard)
    }

    /// Values of a preset (`Custom` starts from `Standard`).
    pub fn preset(preset: SecurityPreset) -> Self {
        let off = Self {
            preset,
            attempts_enabled: false,
            max_attempts: 5,
            lockout_secs: 30,
            rate_limit_enabled: false,
            rate_burst: 20,
            rate_window_secs: 60,
            idle_lock_enabled: false,
            idle_minutes: 15,
            lock_on_minimize: false,
            block_copy: false,
            clipboard_clear_secs: 0,
            capture_protection: false,
            audit: false,
            mcp_allowed: false,
            web: WebSettings::default(),
        };
        match preset {
            SecurityPreset::Off => off,
            SecurityPreset::Standard | SecurityPreset::Custom => Self {
                attempts_enabled: true,
                rate_limit_enabled: true,
                idle_lock_enabled: true,
                block_copy: true,
                clipboard_clear_secs: 30,
                audit: true,
                ..off
            },
            SecurityPreset::Strict => Self {
                attempts_enabled: true,
                max_attempts: 3,
                lockout_secs: 300,
                rate_limit_enabled: true,
                rate_burst: 10,
                idle_lock_enabled: true,
                idle_minutes: 5,
                lock_on_minimize: true,
                block_copy: true,
                clipboard_clear_secs: 15,
                capture_protection: true,
                audit: true,
                web: WebSettings {
                    csp: Some(
                        "default-src 'self'; object-src 'none'; base-uri 'self'; frame-ancestors 'none'; upgrade-insecure-requests"
                            .to_owned(),
                    ),
                    ephemeral: true,
                    ..WebSettings::default()
                },
                ..off
            },
        }
    }

    /// Brute-force limits, or `None` when the policy is off.
    pub fn attempt_policy(&self) -> Option<AttemptPolicy> {
        self.attempts_enabled.then(|| {
            // The ceiling comes from the policy constructor of the preset,
            // so the profile and AttemptPolicy never disagree on it.
            let preset = if self.preset == SecurityPreset::Strict {
                AttemptPolicy::strict()
            } else {
                AttemptPolicy::default()
            };
            let lockout = Duration::from_secs(u64::from(self.lockout_secs.max(1)));
            AttemptPolicy {
                max_attempts: self.max_attempts.max(1),
                lockout,
                // Never below the first lockout, even for long user values.
                max_lockout: preset.max_lockout.max(lockout),
                ..preset
            }
        })
    }

    /// `(burst, window)` of the rate limiter, or `None`.
    pub fn rate_limit(&self) -> Option<(u32, Duration)> {
        self.rate_limit_enabled.then(|| {
            (
                self.rate_burst.max(1),
                Duration::from_secs(u64::from(self.rate_window_secs.max(1))),
            )
        })
    }

    /// Inactivity before the lock, or `None`.
    pub fn idle_timeout(&self) -> Option<Duration> {
        self.idle_lock_enabled
            .then(|| Duration::from_secs(u64::from(self.idle_minutes.max(1)) * 60))
    }

    /// Clipboard auto-clear for copies from sensitive fields, or `None`.
    pub fn clipboard_clear(&self) -> Option<Duration> {
        (self.clipboard_clear_secs > 0)
            .then(|| Duration::from_secs(u64::from(self.clipboard_clear_secs)))
    }

    /// Persistent text form: `key=value` lines, `version=2` first and a
    /// closing `end=true` line (a text without it is a cut-short file). Lists
    /// are separated by `,`; `\`, `,`, `|`, control characters and the outer
    /// spaces of an item are escaped, so every item reads back equal.
    pub fn to_text(&self) -> String {
        let mut out = format!("version={TEXT_VERSION}\npreset={}\n", self.preset.id());
        for key in SettingKey::ALL {
            out.push_str(&format!("{}={}\n", key.id(), self.get(key).to_text()));
        }
        let w = &self.web;
        out.push_str(&format!("web.open_external={}\n", w.open_external));
        out.push_str(&format!(
            "web.csp={}\n",
            escape(w.csp.as_deref().unwrap_or(""), false)
        ));
        let perms: Vec<String> = w
            .permissions
            .iter()
            .map(|(o, k)| format!("{}|{}", escape(o, true), escape(k, true)))
            .collect();
        out.push_str(&format!("web.permissions={}\n", perms.join(",")));
        out.push_str(&format!("web.bridge_origins={}\n", list(&w.bridge_origins)));
        out.push_str(&format!(
            "web.storage_profile={}\n",
            escape(&w.storage_profile, false)
        ));
        out.push_str("end=true\n");
        out
    }

    /// Reads [`to_text`](Self::to_text) (and the older `version=1`, which is read by its old rules and saved again as version 2). An empty text, a missing or unknown
    /// version, a missing closing line and a missing or unknown preset are
    /// errors (never an "off" profile). Unknown keys and bad or out-of-range
    /// values are ignored: the preset value stays.
    pub fn from_text(text: &str) -> Result<Self, ProfileError> {
        if text.trim().is_empty() {
            return Err(ProfileError::Empty);
        }
        let pairs: Vec<(&str, &str)> = text
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(k, v)| (k.trim(), v.trim()))
            .collect();
        let find = |name: &str| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v);
        // Version 1 (migration): read by the old line rules, with no escapes
        // and no closing line (that format cannot show a cut-short file).
        let legacy = match find("version") {
            Some(TEXT_VERSION) => false,
            Some("1") => true,
            other => {
                return Err(ProfileError::UnsupportedVersion(other.map(str::to_owned)));
            }
        };
        if !legacy && !text.lines().any(|line| line.trim() == "end=true") {
            return Err(ProfileError::Truncated);
        }
        let id = find("preset").ok_or(ProfileError::MissingPreset)?;
        let preset = SecurityPreset::from_id(id)
            .ok_or_else(|| ProfileError::UnknownPreset(id.to_owned()))?;
        let mut profile = Self::preset(preset);
        for (k, v) in pairs {
            if matches!(k, "preset" | "version" | "end") {
                continue;
            }
            if let Some(key) = SettingKey::from_id(k) {
                if let Some(value) = SettingValue::parse(key, v, legacy) {
                    // A refused value (out of range) leaves the preset value.
                    let _ = profile.set(key, value);
                }
                continue;
            }
            let w = &mut profile.web;
            match k {
                "web.open_external" => w.open_external = v == "true",
                "web.csp" => w.csp = (!v.is_empty()).then(|| decode(v, legacy)),
                "web.permissions" => {
                    w.permissions = split_items(v, ',', legacy)
                        .into_iter()
                        .filter_map(|item| match split_items(item, '|', legacy).as_slice() {
                            [origin, kind] => Some((decode(origin, legacy), decode(kind, legacy))),
                            _ => None,
                        })
                        .collect()
                }
                "web.bridge_origins" => w.bridge_origins = parse_list(v, legacy),
                "web.storage_profile" if !v.is_empty() => w.storage_profile = decode(v, legacy),
                _ => {}
            }
        }
        Ok(profile)
    }

    /// Value of a setting.
    pub fn get(&self, key: SettingKey) -> SettingValue {
        use SettingKey as K;
        use SettingValue::{Bool, Int, List};
        match key {
            K::AttemptsEnabled => Bool(self.attempts_enabled),
            K::MaxAttempts => Int(self.max_attempts),
            K::LockoutSecs => Int(self.lockout_secs),
            K::RateLimitEnabled => Bool(self.rate_limit_enabled),
            K::RateBurst => Int(self.rate_burst),
            K::RateWindowSecs => Int(self.rate_window_secs),
            K::IdleLockEnabled => Bool(self.idle_lock_enabled),
            K::IdleMinutes => Int(self.idle_minutes),
            K::LockOnMinimize => Bool(self.lock_on_minimize),
            K::BlockCopy => Bool(self.block_copy),
            K::ClipboardClearSecs => Int(self.clipboard_clear_secs),
            K::CaptureProtection => Bool(self.capture_protection),
            K::Audit => Bool(self.audit),
            K::McpAllowed => Bool(self.mcp_allowed),
            K::WebBlockMixed => Bool(self.web.block_mixed_content),
            K::WebDownloads => Bool(self.web.downloads),
            K::WebPopups => Bool(self.web.popups),
            K::WebDevtools => Bool(self.web.devtools),
            K::WebEphemeral => Bool(self.web.ephemeral),
            K::WebAllow => List(self.web.allow.clone()),
            K::WebDeny => List(self.web.deny.clone()),
        }
    }

    /// Changes a setting. A value of the wrong type or a number outside the
    /// range of [`SettingKey::int_range`] is an error and changes nothing.
    pub fn set(&mut self, key: SettingKey, value: SettingValue) -> Result<(), SettingError> {
        use SettingKey as K;
        use SettingValue::{Bool, Int, List};
        key.check(&value)?;
        match (key, value) {
            (K::AttemptsEnabled, Bool(v)) => self.attempts_enabled = v,
            (K::MaxAttempts, Int(v)) => self.max_attempts = v,
            (K::LockoutSecs, Int(v)) => self.lockout_secs = v,
            (K::RateLimitEnabled, Bool(v)) => self.rate_limit_enabled = v,
            (K::RateBurst, Int(v)) => self.rate_burst = v,
            (K::RateWindowSecs, Int(v)) => self.rate_window_secs = v,
            (K::IdleLockEnabled, Bool(v)) => self.idle_lock_enabled = v,
            (K::IdleMinutes, Int(v)) => self.idle_minutes = v,
            (K::LockOnMinimize, Bool(v)) => self.lock_on_minimize = v,
            (K::BlockCopy, Bool(v)) => self.block_copy = v,
            (K::ClipboardClearSecs, Int(v)) => self.clipboard_clear_secs = v,
            (K::CaptureProtection, Bool(v)) => self.capture_protection = v,
            (K::Audit, Bool(v)) => self.audit = v,
            (K::McpAllowed, Bool(v)) => self.mcp_allowed = v,
            (K::WebBlockMixed, Bool(v)) => self.web.block_mixed_content = v,
            (K::WebDownloads, Bool(v)) => self.web.downloads = v,
            (K::WebPopups, Bool(v)) => self.web.popups = v,
            (K::WebDevtools, Bool(v)) => self.web.devtools = v,
            (K::WebEphemeral, Bool(v)) => self.web.ephemeral = v,
            (K::WebAllow, List(v)) => self.web.allow = v,
            (K::WebDeny, List(v)) => self.web.deny = v,
            // `check` already refused every other pair.
            _ => {}
        }
        Ok(())
    }
}

/// Version written in (and required from) the persisted text.
const TEXT_VERSION: &str = "2";

/// Escapes `text` for the persisted form: `\`, control characters and the
/// outer spaces always; `,` and `|` too when `list` is set.
fn escape(text: &str, list: bool) -> String {
    let last = text.chars().count().saturating_sub(1);
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            ',' | '|' if list => {
                out.push('\\');
                out.push(c);
            }
            ' ' if i == 0 || i == last => out.push_str("\\u{20}"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}

/// Reverses [`escape`]; a malformed escape is kept as typed.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut ahead = chars.clone();
        match ahead.next() {
            Some('u') => {
                let decoded = (ahead.next() == Some('{'))
                    .then(|| ahead.by_ref().take_while(|c| *c != '}').collect::<String>())
                    .and_then(|hex| u32::from_str_radix(&hex, 16).ok())
                    .and_then(char::from_u32);
                match decoded {
                    Some(d) => {
                        out.push(d);
                        chars = ahead;
                    }
                    None => out.push('\\'),
                }
            }
            Some(next) => {
                out.push(next);
                chars = ahead;
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Splits on `sep` where it is not escaped with a backslash.
fn split_unescaped(text: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut escaped) = (0, false);
    for (i, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == sep {
            parts.push(&text[start..i]);
            start = i + c.len_utf8();
        }
    }
    parts.push(&text[start..]);
    parts
}

fn list(items: &[String]) -> String {
    items
        .iter()
        .map(|i| escape(i, true))
        .collect::<Vec<_>>()
        .join(",")
}

/// Splits on `sep`; version 1 text has no escapes, so every `sep` splits.
fn split_items(text: &str, sep: char, legacy: bool) -> Vec<&str> {
    if legacy {
        text.split(sep).collect()
    } else {
        split_unescaped(text, sep)
    }
}

/// Item text of the persisted form (version 1 text is taken as it is).
fn decode(text: &str, legacy: bool) -> String {
    if legacy {
        text.to_owned()
    } else {
        unescape(text)
    }
}

fn parse_list(text: &str, legacy: bool) -> Vec<String> {
    split_items(text, ',', legacy)
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| decode(s, legacy))
        .collect()
}

/// One adjustable setting (used by the settings page and admin locks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingKey {
    /// Attempt limits on or off.
    AttemptsEnabled,
    /// Wrong attempts allowed.
    MaxAttempts,
    /// Lockout duration, in seconds.
    LockoutSecs,
    /// Rate limit on or off.
    RateLimitEnabled,
    /// Actions per rate window.
    RateBurst,
    /// Rate window, in seconds.
    RateWindowSecs,
    /// Idle lock on or off.
    IdleLockEnabled,
    /// Idle time before the lock, in minutes.
    IdleMinutes,
    /// Lock when the window is minimized.
    LockOnMinimize,
    /// Block copying sensitive text.
    BlockCopy,
    /// Clipboard clear delay, in seconds.
    ClipboardClearSecs,
    /// Screen capture protection.
    CaptureProtection,
    /// Audit log on or off.
    Audit,
    /// MCP server allowed to start.
    McpAllowed,
    /// WebView: block mixed content.
    WebBlockMixed,
    /// WebView: downloads.
    WebDownloads,
    /// WebView: pop-up windows.
    WebPopups,
    /// WebView: developer tools.
    WebDevtools,
    /// WebView: ephemeral storage.
    WebEphemeral,
    /// WebView: allowed origins.
    WebAllow,
    /// WebView: denied origins.
    WebDeny,
}

impl SettingKey {
    /// Every key, in settings page order.
    pub const ALL: [SettingKey; 21] = [
        Self::AttemptsEnabled,
        Self::MaxAttempts,
        Self::LockoutSecs,
        Self::RateLimitEnabled,
        Self::RateBurst,
        Self::RateWindowSecs,
        Self::IdleLockEnabled,
        Self::IdleMinutes,
        Self::LockOnMinimize,
        Self::BlockCopy,
        Self::ClipboardClearSecs,
        Self::CaptureProtection,
        Self::Audit,
        Self::McpAllowed,
        Self::WebBlockMixed,
        Self::WebDownloads,
        Self::WebPopups,
        Self::WebDevtools,
        Self::WebEphemeral,
        Self::WebAllow,
        Self::WebDeny,
    ];

    /// Stable id used in the persisted text.
    pub fn id(self) -> &'static str {
        match self {
            Self::AttemptsEnabled => "attempts.enabled",
            Self::MaxAttempts => "attempts.max",
            Self::LockoutSecs => "attempts.lockout_secs",
            Self::RateLimitEnabled => "rate.enabled",
            Self::RateBurst => "rate.burst",
            Self::RateWindowSecs => "rate.window_secs",
            Self::IdleLockEnabled => "idle.enabled",
            Self::IdleMinutes => "idle.minutes",
            Self::LockOnMinimize => "idle.lock_on_minimize",
            Self::BlockCopy => "sensitive.block_copy",
            Self::ClipboardClearSecs => "sensitive.clipboard_clear_secs",
            Self::CaptureProtection => "capture_protection",
            Self::Audit => "audit",
            Self::McpAllowed => "mcp.allowed",
            Self::WebBlockMixed => "web.block_mixed",
            Self::WebDownloads => "web.downloads",
            Self::WebPopups => "web.popups",
            Self::WebDevtools => "web.devtools",
            Self::WebEphemeral => "web.ephemeral",
            Self::WebAllow => "web.allow",
            Self::WebDeny => "web.deny",
        }
    }

    /// Key with the given id, if any.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Type of the value this key takes.
    pub fn value_type(self) -> SettingType {
        match self {
            Self::WebAllow | Self::WebDeny => SettingType::List,
            _ if self.int_range().is_some() => SettingType::Int,
            _ => SettingType::Bool,
        }
    }

    /// Accepted `(min, max)` of a numeric key, `None` for the other types.
    pub fn int_range(self) -> Option<(u32, u32)> {
        match self {
            Self::MaxAttempts => Some((1, 100)),
            Self::LockoutSecs | Self::RateWindowSecs => Some((1, 86_400)),
            Self::RateBurst => Some((1, 10_000)),
            Self::IdleMinutes => Some((1, 24 * 60)),
            Self::ClipboardClearSecs => Some((0, 3600)),
            _ => None,
        }
    }

    /// `Ok` when `value` has the type and range this key takes.
    pub fn check(self, value: &SettingValue) -> Result<(), SettingError> {
        let expected = self.value_type();
        match (expected, value) {
            (SettingType::Bool, SettingValue::Bool(_))
            | (SettingType::List, SettingValue::List(_)) => Ok(()),
            (SettingType::Int, SettingValue::Int(v)) => match self.int_range() {
                Some((min, max)) if !(min..=max).contains(v) => {
                    Err(SettingError::OutOfRange { min, max })
                }
                _ => Ok(()),
            },
            _ => Err(SettingError::WrongType { expected }),
        }
    }
}

/// Value of a [`SettingKey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    /// On/off value.
    Bool(bool),
    /// Numeric value.
    Int(u32),
    /// List of patterns.
    List(Vec<String>),
}

impl SettingValue {
    fn to_text(&self) -> String {
        match self {
            Self::Bool(v) => v.to_string(),
            Self::Int(v) => v.to_string(),
            Self::List(v) => list(v),
        }
    }

    fn parse(key: SettingKey, text: &str, legacy: bool) -> Option<Self> {
        let probe = SecurityProfile::default().get(key);
        match probe {
            Self::Bool(_) => match text {
                "true" => Some(Self::Bool(true)),
                "false" => Some(Self::Bool(false)),
                _ => None,
            },
            Self::Int(_) => text.parse().ok().map(Self::Int),
            Self::List(_) => Some(Self::List(parse_list(text, legacy))),
        }
    }
}

/// Values the app (administrator) imposes on top of the user's choice.
/// Only a value that fits its key can be locked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdminPolicy {
    values: Vec<(SettingKey, SettingValue)>,
}

impl AdminPolicy {
    /// Empty policy (nothing locked).
    pub fn new() -> Self {
        Self::default()
    }
    /// Locks `key` at `value`; refused when the value has the wrong type or
    /// is out of the key's range (such a lock would never apply, yet show as
    /// "set by the administrator").
    pub fn lock(mut self, key: SettingKey, value: SettingValue) -> Result<Self, SettingError> {
        key.check(&value)?;
        self.values.retain(|(k, _)| *k != key);
        self.values.push((key, value));
        Ok(self)
    }
    /// The locked keys and their values.
    pub fn values(&self) -> &[(SettingKey, SettingValue)] {
        &self.values
    }
    /// `true` when the administrator locks `key`.
    pub fn is_locked(&self, key: SettingKey) -> bool {
        self.values.iter().any(|(k, _)| *k == key)
    }
}

/// The user's profile plus the administrator's locks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SecurityPolicy {
    /// The user's profile.
    pub user: SecurityProfile,
    /// The administrator's locks.
    pub admin: AdminPolicy,
}

impl SecurityPolicy {
    /// Policy with the user's profile and the locks.
    pub fn new(user: SecurityProfile, admin: AdminPolicy) -> Self {
        Self { user, admin }
    }

    /// What the app applies: the user's values with the locked ones replaced.
    pub fn effective(&self) -> SecurityProfile {
        let mut out = self.user.clone();
        for (key, value) in self.admin.values() {
            // `AdminPolicy::lock` validated the pair, so this cannot fail.
            let _ = out.set(*key, value.clone());
        }
        out
    }

    /// `true` when `key` is locked by the administrator.
    pub fn is_locked(&self, key: SettingKey) -> bool {
        self.admin.is_locked(key)
    }

    /// User change: [`SettingError::Locked`] for a locked key, other errors
    /// for a bad value. The preset becomes `Custom` only on success.
    pub fn set(&mut self, key: SettingKey, value: SettingValue) -> Result<(), SettingError> {
        if self.is_locked(key) {
            return Err(SettingError::Locked);
        }
        self.user.set(key, value)?;
        self.user.preset = SecurityPreset::Custom;
        Ok(())
    }

    /// Applies a preset to the user's profile. The lists the user built
    /// (allow, deny, permissions, bridge origins) and the storage profile
    /// are kept; `Custom` keeps the whole WebView part. Locked keys still
    /// win in [`effective`](Self::effective).
    pub fn apply_preset(&mut self, preset: SecurityPreset) {
        let old = std::mem::take(&mut self.user.web);
        self.user = SecurityProfile::preset(preset);
        if preset == SecurityPreset::Custom {
            self.user.web = old;
        } else {
            let web = &mut self.user.web;
            web.allow = old.allow;
            web.deny = old.deny;
            web.permissions = old.permissions;
            web.bridge_origins = old.bridge_origins;
            web.storage_profile = old.storage_profile;
        }
    }
}

/// Loads and saves the user's profile in a key-value storage.
#[derive(Clone)]
pub struct SecurityStore {
    storage: Arc<dyn KeyValueStorage>,
}

impl std::fmt::Debug for SecurityStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecurityStore")
    }
}

impl SecurityStore {
    /// Storage key of the profile.
    pub const KEY: &'static str = "security-profile";

    /// Store over the given storage.
    pub fn new(storage: Arc<dyn KeyValueStorage>) -> Self {
        Self { storage }
    }

    /// The saved profile, or `None` when nothing was saved yet.
    ///
    /// A saved text that cannot be trusted (empty, truncated, invalid UTF-8,
    /// unknown preset or version) is an error, never an "off" profile; a
    /// caller that wants to go on uses [`SecurityProfile::safe_default`].
    pub fn load(&self) -> Result<Option<SecurityProfile>, ProfileLoadError> {
        let Some(bytes) = self
            .storage
            .read(Self::KEY)
            .map_err(ProfileLoadError::Storage)?
        else {
            return Ok(None);
        };
        let text = String::from_utf8(bytes)
            .map_err(|_| ProfileLoadError::Profile(ProfileError::InvalidUtf8))?;
        SecurityProfile::from_text(&text)
            .map(Some)
            .map_err(ProfileLoadError::Profile)
    }

    /// Saves the profile.
    pub fn save(&self, profile: &SecurityProfile) -> PlatformResult<()> {
        self.storage.write(Self::KEY, profile.to_text().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r61_s15_lockout_ceiling_is_the_policy_ceiling() {
        // The profile must not invent its own cap: each preset reads the
        // ceiling of the AttemptPolicy constructor it corresponds to.
        let strict = SecurityProfile::preset(SecurityPreset::Strict);
        let strict_policy = strict.attempt_policy();
        assert_eq!(
            strict_policy.map(|p| (p.lockout, p.max_lockout)),
            Some((
                AttemptPolicy::strict().lockout,
                AttemptPolicy::strict().max_lockout
            ))
        );
        let standard = SecurityProfile::preset(SecurityPreset::Standard);
        let standard_policy = standard.attempt_policy();
        assert_eq!(
            standard_policy.map(|p| p.max_lockout),
            Some(AttemptPolicy::default().max_lockout)
        );
    }

    #[test]
    fn r61_s15_lockout_and_attempts_outside_range_are_refused() {
        let mut p = SecurityProfile::preset(SecurityPreset::Standard);
        let range = Err(SettingError::OutOfRange {
            min: 1,
            max: 86_400,
        });
        assert_eq!(p.set(SettingKey::LockoutSecs, SettingValue::Int(0)), range);
        assert_eq!(
            p.set(SettingKey::LockoutSecs, SettingValue::Int(86_401)),
            range
        );
        assert_eq!(
            p.set(SettingKey::MaxAttempts, SettingValue::Int(0)),
            Err(SettingError::OutOfRange { min: 1, max: 100 })
        );
        assert_eq!(p.get(SettingKey::LockoutSecs), SettingValue::Int(30));
        assert_eq!(p.get(SettingKey::MaxAttempts), SettingValue::Int(5));
    }

    #[test]
    fn presets_differ_and_off_is_inert() {
        let off = SecurityProfile::preset(SecurityPreset::Off);
        assert!(off.attempt_policy().is_none() && off.idle_timeout().is_none());
        assert!(off.rate_limit().is_none() && !off.mcp_allowed && !off.capture_protection);
        let std = SecurityProfile::preset(SecurityPreset::Standard);
        assert_eq!(std.attempt_policy().map(|p| p.max_attempts), Some(5));
        let strict = SecurityProfile::preset(SecurityPreset::Strict);
        assert_eq!(strict.attempt_policy().map(|p| p.max_attempts), Some(3));
        assert!(strict.capture_protection && strict.web.ephemeral && strict.web.csp.is_some());
        assert_eq!(strict.idle_timeout(), Some(Duration::from_secs(300)));
    }

    fn memory_store() -> (Arc<iron_platform::mock::MemoryStorage>, SecurityStore) {
        let storage = Arc::new(iron_platform::mock::MemoryStorage::default());
        (storage.clone(), SecurityStore::new(storage))
    }

    #[test]
    fn text_round_trip_and_hostile_input() -> Result<(), ProfileError> {
        let mut p = SecurityProfile::preset(SecurityPreset::Strict);
        p.preset = SecurityPreset::Custom;
        p.mcp_allowed = true;
        p.web.allow = vec!["https://*.example.com".into(), "https://a.org".into()];
        p.web.permissions = vec![("https://meet.example.com".into(), "camera".into())];
        p.web.bridge_origins = vec!["https://app.example.com".into()];
        p.web.storage_profile = "work".into();
        let text = p.to_text();
        assert_eq!(SecurityProfile::from_text(&text), Ok(p));
        // Bad and out-of-range values are ignored; the preset value stays.
        // (`rate.burst=999999999` is ignored; it is not cut to 10_000.)
        let junk = SecurityProfile::from_text(
            "version=2\npreset=off\nattempts.max=abc\n\u{0}=x\nrate.burst=999999999\nend=true\n",
        )?;
        assert_eq!(junk.preset, SecurityPreset::Off);
        assert_eq!(junk.max_attempts, 5);
        assert_eq!(junk.rate_burst, 20);
        Ok(())
    }

    #[test]
    fn admin_locks_win() -> Result<(), SettingError> {
        let admin = AdminPolicy::new()
            .lock(SettingKey::McpAllowed, SettingValue::Bool(false))?
            .lock(SettingKey::MaxAttempts, SettingValue::Int(3))?;
        let mut policy =
            SecurityPolicy::new(SecurityProfile::preset(SecurityPreset::Standard), admin);
        assert_eq!(
            policy.set(SettingKey::McpAllowed, SettingValue::Bool(true)),
            Err(SettingError::Locked)
        );
        assert_eq!(
            policy.set(SettingKey::IdleMinutes, SettingValue::Int(7)),
            Ok(())
        );
        assert_eq!(policy.user.preset, SecurityPreset::Custom);
        policy.user.mcp_allowed = true; // even a direct write does not pass
        let effective = policy.effective();
        assert!(!effective.mcp_allowed);
        assert_eq!(effective.max_attempts, 3);
        assert_eq!(effective.idle_minutes, 7);
        assert!(policy.is_locked(SettingKey::McpAllowed));
        Ok(())
    }

    // Before the fix `lock(McpAllowed, Int(0))` showed as locked but
    // never applied, and `set(MaxAttempts, Int(500))` stored 100.
    #[test]
    fn r61_s2_wrong_type_lock_is_refused() {
        let wrong = AdminPolicy::new().lock(SettingKey::McpAllowed, SettingValue::Int(0));
        assert_eq!(
            wrong,
            Err(SettingError::WrongType {
                expected: SettingType::Bool
            })
        );
        let range = AdminPolicy::new().lock(SettingKey::MaxAttempts, SettingValue::Int(0));
        assert_eq!(range, Err(SettingError::OutOfRange { min: 1, max: 100 }));
        let list = AdminPolicy::new().lock(SettingKey::WebDeny, SettingValue::Bool(true));
        assert!(list.is_err());
    }

    #[test]
    fn r61_s2_out_of_range_set_is_an_error_and_changes_nothing() {
        let mut p = SecurityProfile::preset(SecurityPreset::Standard);
        assert_eq!(
            p.set(SettingKey::MaxAttempts, SettingValue::Int(500)),
            Err(SettingError::OutOfRange { min: 1, max: 100 })
        );
        assert_eq!(p.get(SettingKey::MaxAttempts), SettingValue::Int(5));
        assert!(p
            .set(SettingKey::AttemptsEnabled, SettingValue::Int(1))
            .is_err());
        let mut policy = SecurityPolicy::default();
        let before = policy.user.preset;
        assert!(policy
            .set(SettingKey::IdleMinutes, SettingValue::Int(99_999))
            .is_err());
        assert_eq!(
            policy.user.preset, before,
            "a refused change keeps the preset"
        );
    }

    #[test]
    fn r61_s2_every_key_accepts_its_own_current_value() {
        let mut p = SecurityProfile::preset(SecurityPreset::Strict);
        for key in SettingKey::ALL {
            let value = p.get(key);
            assert_eq!(key.check(&value), Ok(()), "{key:?}");
            assert_eq!(p.set(key, value), Ok(()), "{key:?}");
        }
    }

    // Before the fix each of these read back as the `Off` profile.
    #[test]
    fn r61_s3_unknown_preset_is_an_error() {
        assert_eq!(
            SecurityProfile::from_text("version=2\npreset=paranoid\nend=true\n"),
            Err(ProfileError::UnknownPreset("paranoid".into()))
        );
        assert_eq!(
            SecurityProfile::from_text("version=2\nend=true\n"),
            Err(ProfileError::MissingPreset)
        );
    }

    #[test]
    fn r61_s3_truncated_text_is_an_error_at_every_cut() {
        let text = SecurityProfile::preset(SecurityPreset::Strict).to_text();
        for cut in 0..text.len() - "end=true\n".len() {
            if text.is_char_boundary(cut) {
                assert!(
                    SecurityProfile::from_text(&text[..cut]).is_err(),
                    "cut at {cut}"
                );
            }
        }
    }

    // Migration: the old format (`version=1`, no closing line) is still read.
    #[test]
    fn version_1_is_read_with_the_same_values_and_saved_as_version_2() -> Result<(), ProfileError> {
        let old = "version=1\npreset=custom\nattempts.max=9\nidle.minutes=42\n\
                   mcp.allowed=true\nweb.deny=https://a.example,https://b.example\n\
                   web.permissions=https://m.example|camera\nweb.csp=default-src 'self'\n\
                   web.storage_profile=work\n";
        let p = SecurityProfile::from_text(old)?;
        assert_eq!(p.preset, SecurityPreset::Custom);
        assert_eq!(p.max_attempts, 9);
        assert_eq!(p.idle_minutes, 42);
        assert!(p.mcp_allowed);
        assert_eq!(p.web.deny.len(), 2);
        assert_eq!(
            p.web.permissions,
            vec![("https://m.example".to_owned(), "camera".to_owned())]
        );
        assert_eq!(p.web.csp.as_deref(), Some("default-src 'self'"));
        assert_eq!(p.web.storage_profile, "work");
        let saved = p.to_text();
        assert!(saved.starts_with("version=2\n") && saved.ends_with("end=true\n"));
        assert_eq!(SecurityProfile::from_text(&saved)?, p);
        Ok(())
    }

    #[test]
    fn version_1_still_fails_closed_for_preset_and_empty() {
        assert_eq!(
            SecurityProfile::from_text("version=1\npreset=paranoid\n"),
            Err(ProfileError::UnknownPreset("paranoid".into()))
        );
        assert_eq!(
            SecurityProfile::from_text("version=1\n"),
            Err(ProfileError::MissingPreset)
        );
        assert_eq!(SecurityProfile::from_text(""), Err(ProfileError::Empty));
    }

    #[test]
    fn version_2_without_end_is_truncated() {
        assert_eq!(
            SecurityProfile::from_text("version=2\npreset=strict\n"),
            Err(ProfileError::Truncated)
        );
    }

    #[test]
    fn r61_s3_invalid_version_is_an_error() {
        for text in [
            "version=9\npreset=strict\nend=true\n",
            "version=3\npreset=strict\nend=true\n",
            "version=abc\npreset=strict\nend=true\n",
            "preset=strict\nend=true\n",
        ] {
            assert!(
                matches!(
                    SecurityProfile::from_text(text),
                    Err(ProfileError::UnsupportedVersion(_))
                ),
                "{text:?}"
            );
        }
    }

    #[test]
    fn r61_s3_store_refuses_empty_and_invalid_utf8() {
        let (storage, store) = memory_store();
        assert!(storage
            .write(SecurityStore::KEY, &[0xff, 0xfe, 0x00])
            .is_ok());
        assert_eq!(
            store.load(),
            Err(ProfileLoadError::Profile(ProfileError::InvalidUtf8))
        );
        assert!(storage.write(SecurityStore::KEY, b"").is_ok());
        assert_eq!(
            store.load(),
            Err(ProfileLoadError::Profile(ProfileError::Empty))
        );
        // The explicit way to go on is the safe default, never `Off`.
        let fallback = store
            .load()
            .ok()
            .flatten()
            .unwrap_or_else(SecurityProfile::safe_default);
        assert!(fallback.attempt_policy().is_some() && fallback.idle_timeout().is_some());
    }

    // Before the fix `,` and `|` were deleted on save.
    #[test]
    fn r61_s9_list_items_round_trip_with_separators() {
        let mut p = SecurityProfile::preset(SecurityPreset::Custom);
        p.web.deny = vec![
            "https://x.com/a,b".into(),
            "p|q".into(),
            r"back\slash,".into(),
            " spaced ".into(),
            "line\nbreak".into(),
        ];
        p.web.allow = vec!["a\\b".into()];
        p.web.permissions = vec![("https://m.example/a,b|c".into(), "camera".into())];
        p.web.bridge_origins = vec!["https://b.example/x,y".into()];
        p.web.csp = Some("default-src 'self'; x=y\\".into());
        p.web.storage_profile = "w,o|r k".into();
        assert_eq!(SecurityProfile::from_text(&p.to_text()), Ok(p));
    }

    #[test]
    fn r61_s9_apply_preset_keeps_user_lists() {
        let mut policy = SecurityPolicy::default();
        policy.user.web.deny = vec!["https://bad.example".into()];
        policy.user.web.allow = vec!["https://ok.example".into()];
        policy.user.web.permissions = vec![("https://m.example".into(), "camera".into())];
        policy.user.web.bridge_origins = vec!["https://b.example".into()];
        for preset in SecurityPreset::ALL {
            policy.apply_preset(preset);
            assert_eq!(policy.user.web.deny, vec!["https://bad.example".to_owned()]);
            assert_eq!(policy.user.web.allow, vec!["https://ok.example".to_owned()]);
            assert_eq!(policy.user.web.permissions.len(), 1);
            assert_eq!(policy.user.web.bridge_origins.len(), 1);
            assert_eq!(policy.user.preset, preset);
        }
        policy.apply_preset(SecurityPreset::Strict);
        assert!(policy.user.web.ephemeral, "preset values still apply");
    }

    #[test]
    fn store_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let (_, store) = memory_store();
        assert!(store.load()?.is_none());
        let p = SecurityProfile::preset(SecurityPreset::Standard);
        store.save(&p)?;
        assert_eq!(store.load()?, Some(p));
        Ok(())
    }
}
