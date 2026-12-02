//! The WebView policy of a security profile (feature `webview`).

use crate::WebSettings;
use iron_webview_core::{PermissionKind, WebViewPolicy};

/// WebView policy from the security profile (feature `webview`).
/// It lives here, not in `iron-webview-core`, so the platform contract does
/// not depend on this crate.
impl From<&WebSettings> for WebViewPolicy {
    fn from(web: &WebSettings) -> Self {
        let kind = |name: &str| {
            PermissionKind::ALL
                .into_iter()
                .find(|k| k.as_str() == name)
                .unwrap_or(PermissionKind::Other)
        };
        Self {
            allow: web.allow.clone(),
            deny: web.deny.clone(),
            open_external: web.open_external,
            csp: web.csp.clone(),
            block_mixed_content: web.block_mixed_content,
            permissions: web
                .permissions
                .iter()
                .map(|(origin, name)| (origin.clone(), kind(name)))
                .filter(|(_, k)| *k != PermissionKind::Other)
                .collect(),
            downloads: web.downloads,
            popups: web.popups,
            devtools: web.devtools,
            bridge_origins: web.bridge_origins.clone(),
            bridge_max_bytes: 64 * 1024,
            storage_profile: web.storage_profile.clone(),
            ephemeral: web.ephemeral,
        }
    }
}

#[cfg(test)]
mod tests {
    use iron_webview_core::{PermissionKind, WebViewPolicy};

    #[test]
    fn strict_profile_maps_to_a_strict_policy() {
        use crate::{SecurityPreset, SecurityProfile};
        let mut profile = SecurityProfile::preset(SecurityPreset::Strict);
        profile.web.permissions = vec![
            ("https://meet.example.com".into(), "camera".into()),
            ("https://x.com".into(), "nonsense".into()),
        ];
        let policy = WebViewPolicy::from(&profile.web);
        assert!(policy.ephemeral && policy.csp.is_some() && !policy.devtools);
        assert_eq!(policy.permissions.len(), 1);
        assert!(policy.permission("https://meet.example.com", PermissionKind::Camera));
    }
}
