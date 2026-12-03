//! E16 (global evaluation): the project's configuration, in code and in a
//! file.
//!
//! Each choice is a typed field of [`IronConfig`], and the same key in the
//! project's `iron.toml` (feature `declarative`, which has the TOML reader).
//! Nothing is read from environment variables in the product; the test
//! battery's own keys (`[battery]`) are read by `tools/battery.sh`.
//!
//! ```toml
//! [gpu]
//! pipeline_cache = "private"            # or "shared"
//!
//! [accessibility]
//! small_target_error_below_dp = 24      # absent: small targets only warn
//!
//! [network]
//! bind = "loopback"                     # or "exposed"
//! ```
//!
//! Every default is the safe choice where there is a risk (a private
//! pipeline cache, loopback only) and the current behaviour elsewhere.

use crate::window::GpuCacheStorage;
use iron_engine_runtime::common::bind_policy::BindPolicy;

/// The project's choices. `Default` is what an app gets without a file.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct IronConfig {
    /// `[gpu] pipeline_cache`: where compiled pipelines are kept (U8).
    pub gpu_cache: GpuCacheStorage,
    /// `[accessibility] small_target_error_below_dp`: a target smaller than
    /// this is an audit error, not a warning (U9). `None`: warnings only.
    pub small_target_error_below_dp: Option<f32>,
    /// `[network] bind`: which addresses the engine's listeners may take
    /// (U10). Pass it to `TcpListenerTransport::bind`.
    pub bind: BindPolicy,
}

/// A value of `iron.toml` that is not one of its choices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "iron.toml: {}", self.0)
    }
}

impl std::error::Error for ConfigError {}

impl IronConfig {
    /// Where compiled pipelines are kept.
    pub fn with_gpu_cache(mut self, storage: GpuCacheStorage) -> Self {
        self.gpu_cache = storage;
        self
    }

    /// Small targets below `dp` are audit errors (`None`: warnings only).
    pub fn with_small_target_error_below(mut self, dp: Option<f32>) -> Self {
        self.small_target_error_below_dp = dp;
        self
    }

    /// Which addresses the engine's listeners may take.
    pub fn with_bind(mut self, bind: BindPolicy) -> Self {
        self.bind = bind;
        self
    }

    /// The choices of an `iron.toml` text; a missing key keeps its default,
    /// an unknown value is an error naming the key.
    #[cfg(feature = "declarative")]
    pub fn from_toml_str(text: &str) -> Result<Self, ConfigError> {
        use crate::declarative::json::Json;
        let doc = crate::declarative::toml::parse(text).map_err(|e| ConfigError(e.to_string()))?;
        let get = |section: &str, key: &str| doc.get(section).and_then(|s| s.get(key));
        let mut config = Self::default();
        if let Some(v) = get("gpu", "pipeline_cache") {
            config.gpu_cache = match v.as_str() {
                Some("private") => GpuCacheStorage::Private,
                Some("shared") => GpuCacheStorage::Shared,
                _ => {
                    return Err(ConfigError(
                        "[gpu] pipeline_cache is \"private\" or \"shared\"".into(),
                    ))
                }
            };
        }
        if let Some(v) = get("accessibility", "small_target_error_below_dp") {
            match v {
                Json::Number(n) if n.is_finite() && *n > 0.0 => {
                    config.small_target_error_below_dp = Some(*n as f32);
                }
                _ => {
                    return Err(ConfigError(
                        "[accessibility] small_target_error_below_dp is a positive number of dp"
                            .into(),
                    ))
                }
            }
        }
        if let Some(v) = get("network", "bind") {
            config.bind = match v.as_str() {
                Some("loopback") => BindPolicy::LoopbackOnly,
                Some("exposed") => BindPolicy::Exposed,
                _ => {
                    return Err(ConfigError(
                        "[network] bind is \"loopback\" or \"exposed\"".into(),
                    ))
                }
            };
        }
        Ok(config)
    }

    /// The project's `iron.toml` at `path`; no file is the defaults.
    #[cfg(all(feature = "declarative", not(target_arch = "wasm32")))]
    pub fn load(path: &std::path::Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml_str(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(ConfigError(e.to_string())),
        }
    }

    /// Applies the choices to `app` and to the process (the audit settings
    /// the inspector and the MCP read). Call it after `with_saved_state`, so
    /// the private pipeline cache takes the app's name.
    pub fn apply(self, app: crate::window::WinitApp) -> crate::window::WinitApp {
        // The audit settings matter only where an audit runs (the in-app
        // inspector, the MCP server).
        #[cfg(any(feature = "inspector", feature = "mcp"))]
        {
            let audit = iron_engine_core::inspector::AuditConfig {
                small_target_error_below_dp: self.small_target_error_below_dp,
                ..iron_engine_core::inspector::AuditConfig::default()
            };
            iron_engine_core::inspector::set_project_audit_config(audit);
        }
        app.with_gpu_cache_storage(self.gpu_cache)
    }
}

#[cfg(all(test, feature = "declarative"))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_safe_choices() {
        let config = IronConfig::default();
        assert_eq!(config.gpu_cache, GpuCacheStorage::Private);
        assert_eq!(config.small_target_error_below_dp, None);
        assert_eq!(config.bind, BindPolicy::LoopbackOnly);
        assert_eq!(IronConfig::from_toml_str("").ok(), Some(config));
    }

    #[test]
    fn the_file_sets_every_choice_and_names_a_bad_value() {
        let text = "[gpu]\npipeline_cache = \"shared\"\n\n[accessibility]\nsmall_target_error_below_dp = 24\n\n[network]\nbind = \"exposed\"\n";
        let config = IronConfig::from_toml_str(text).expect("valid");
        assert_eq!(
            config,
            IronConfig::default()
                .with_gpu_cache(GpuCacheStorage::Shared)
                .with_small_target_error_below(Some(24.0))
                .with_bind(BindPolicy::Exposed)
        );
        let bad = IronConfig::from_toml_str("[network]\nbind = \"open\"\n");
        assert!(bad.is_err_and(|e| e.0.contains("[network] bind")));
    }
}
