//! WebView policy without a window and without a browser. Everything here is a pure
//! function of the policy and the URL (`decide_navigation`, `permission`,
//! `validate_message`, `csp_script`) or the `WebView` event path
//! that needs no backend.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use std::cell::RefCell;
use std::rc::Rc;

use iron_webview::policy::{BlockReason, NavigationDecision, PermissionKind, STRICT_CSP};
use iron_webview::url::{scheme_of, Origin};
use iron_webview::{WebView, WebViewEvent, WebViewPolicy};

fn origin(url: &str) -> Option<Origin> {
    Origin::parse(url)
}

// ------------------------------------------------------------ Origin::parse

#[test]
fn origin_parse_normalises_case_and_default_ports() {
    let plain = origin("HTTPS://Example.COM:443/path?q=1#frag");
    assert_eq!(
        plain,
        Some(Origin {
            scheme: "https".to_owned(),
            host: "example.com".to_owned(),
            port: None,
        })
    );
    assert_eq!(origin("http://example.com:80").and_then(|o| o.port), None);
    assert_eq!(
        origin("https://example.com:8443").and_then(|o| o.port),
        Some(8443)
    );
    assert_eq!(
        origin("   https://example.com  ").map(|o| o.to_string()),
        Some("https://example.com".to_owned())
    );
}

#[test]
fn origin_parse_ignores_credentials_and_keeps_ipv6_brackets() {
    assert_eq!(
        origin("https://usuario:senha@host.example/x").map(|o| o.host),
        Some("host.example".to_owned())
    );
    let v6 = origin("https://[::1]:8080/");
    assert_eq!(v6.as_ref().map(|o| o.host.as_str()), Some("[::1]"));
    assert_eq!(v6.and_then(|o| o.port), Some(8080));
}

#[test]
fn origin_parse_rejects_opaque_and_malformed_urls() {
    for url in [
        "javascript:alert(1)",
        "about:blank",
        "data:text/html,<h1>x</h1>",
        "file:///C:/dados.txt",
        "https://",
        "https://exa mple.com",
        "https://example.com:99999",
        "https://:443",
        "",
    ] {
        assert_eq!(origin(url), None, "{url:?} must be an opaque origin");
    }
}

#[test]
fn origin_display_and_loopback_and_secure() {
    let local = origin("http://localhost:3000");
    assert!(local.as_ref().is_some_and(Origin::is_loopback));
    assert!(origin("http://127.0.0.1").is_some_and(|o| o.is_loopback()));
    assert!(origin("http://[::1]").is_some_and(|o| o.is_loopback()));
    assert!(origin("http://app.localhost").is_some_and(|o| o.is_loopback()));
    assert!(origin("https://example.com").is_some_and(|o| !o.is_loopback()));
    assert!(origin("https://example.com").is_some_and(|o| o.is_secure()));
    assert!(origin("http://example.com").is_some_and(|o| !o.is_secure()));
    assert_eq!(
        origin("https://example.com:8443").map(|o| o.to_string()),
        Some("https://example.com:8443".to_owned())
    );
}

// --------------------------------------------------------------- matches

type TestResult = Result<(), String>;

/// Origin of a URL that must be valid in the test.
fn must(url: &str) -> Result<Origin, String> {
    Origin::parse(url).ok_or_else(|| format!("invalid origin: {url}"))
}

#[test]
fn origin_matches_star_scheme_and_exact_host() -> TestResult {
    let https = must("https://example.com")?;
    assert!(https.matches("*"));
    assert!(https.matches("https://example.com"));
    assert!(https.matches("https://example.com/"));
    assert!(
        https.matches("example.com"),
        "no scheme matches both http and https"
    );
    assert!(!https.matches("http://example.com"));
    assert!(!https.matches("https://sub.example.com"));
    assert!(!https.matches("https://example.com.evil.example"));
    Ok(())
}

#[test]
fn origin_matches_wildcard_subdomains_only() -> TestResult {
    let sub = must("https://a.b.example.com")?;
    assert!(sub.matches("https://*.example.com"));
    let apex = must("https://example.com")?;
    assert!(
        !apex.matches("https://*.example.com"),
        "the bare domain is not a subdomain"
    );
    let lookalike = must("https://evilexample.com")?;
    assert!(!lookalike.matches("https://*.example.com"));
    Ok(())
}

#[test]
fn origin_matches_port_when_the_pattern_names_one() -> TestResult {
    let custom = must("https://example.com:8443")?;
    assert!(custom.matches("https://example.com:8443"));
    assert!(!custom.matches("https://example.com:9443"));
    let default_port = must("https://example.com")?;
    assert!(!default_port.matches("https://example.com:8443"));
    let v6 = must("http://[::1]:8080")?;
    assert!(v6.matches("http://[::1]:8080"));
    assert!(!v6.matches("http://[::1]:9090"));
    Ok(())
}

#[test]
fn scheme_of_is_lowercase_and_empty_without_colon() {
    assert_eq!(scheme_of("HTTPS://x"), "https");
    assert_eq!(scheme_of("  javascript:void(0)"), "javascript");
    assert_eq!(scheme_of("sem-esquema"), "");
}

// ------------------------------------------------------ decide_navigation

#[test]
fn default_policy_allows_https_and_about_blank_only_for_web_schemes() {
    let policy = WebViewPolicy::default();
    assert_eq!(
        policy.decide_navigation("https://example.com/page"),
        NavigationDecision::Allow
    );
    assert_eq!(
        policy.decide_navigation("about:blank"),
        NavigationDecision::Allow
    );
    assert_eq!(
        policy.decide_navigation("javascript:alert(1)"),
        NavigationDecision::Block(BlockReason::Scheme("javascript".to_owned()))
    );
    assert_eq!(
        policy.decide_navigation("file:///C:/x.html"),
        NavigationDecision::Block(BlockReason::Scheme("file".to_owned()))
    );
    assert_eq!(
        policy.decide_navigation("data:text/html,oi"),
        NavigationDecision::Block(BlockReason::Scheme("data".to_owned()))
    );
    assert_eq!(
        policy.decide_navigation("https://"),
        NavigationDecision::Block(BlockReason::Host)
    );
}

#[test]
fn mixed_content_is_blocked_except_on_loopback() {
    let mut policy = WebViewPolicy::default();
    assert_eq!(
        policy.decide_navigation("http://example.com"),
        NavigationDecision::Block(BlockReason::Insecure)
    );
    assert_eq!(
        policy.decide_navigation("http://localhost:8080"),
        NavigationDecision::Allow
    );
    assert_eq!(
        policy.decide_navigation("http://127.0.0.1"),
        NavigationDecision::Allow
    );
    policy.block_mixed_content = false;
    assert_eq!(
        policy.decide_navigation("http://example.com"),
        NavigationDecision::Allow
    );
}

#[test]
fn deny_list_wins_over_allow_list() {
    let policy = WebViewPolicy {
        allow: vec!["https://*.example.com".to_owned()],
        deny: vec!["https://bad.example.com".to_owned()],
        ..WebViewPolicy::default()
    };
    assert_eq!(
        policy.decide_navigation("https://bad.example.com/x"),
        NavigationDecision::Block(BlockReason::Denied)
    );
    assert_eq!(
        policy.decide_navigation("https://good.example.com/x"),
        NavigationDecision::Allow
    );
    assert_eq!(
        policy.decide_navigation("https://other.test"),
        NavigationDecision::Block(BlockReason::NotAllowed)
    );
}

#[test]
fn allow_only_refuses_other_origins_or_sends_them_outside() {
    let mut policy = WebViewPolicy::allow_only(["https://intranet.example"]);
    assert_eq!(
        policy.decide_navigation("https://intranet.example/home"),
        NavigationDecision::Allow
    );
    assert_eq!(
        policy.decide_navigation("https://other.example"),
        NavigationDecision::Block(BlockReason::NotAllowed)
    );
    policy.open_external = true;
    assert_eq!(
        policy.decide_navigation("https://other.example"),
        NavigationDecision::OpenExternal
    );
    // Deny and mixed content still refuse before the external browser.
    assert_eq!(
        policy.decide_navigation("http://other.example"),
        NavigationDecision::Block(BlockReason::Insecure)
    );
    policy.deny.push("https://other.example".to_owned());
    assert_eq!(
        policy.decide_navigation("https://other.example"),
        NavigationDecision::Block(BlockReason::Denied)
    );
}

// ------------------------------------------------------------ permissions

#[test]
fn permissions_are_granted_per_origin_and_denied_otherwise() {
    let policy = WebViewPolicy {
        permissions: vec![
            (
                "https://maps.example".to_owned(),
                PermissionKind::Geolocation,
            ),
            ("https://*.cam.example".to_owned(), PermissionKind::Camera),
            ("https://maps.example".to_owned(), PermissionKind::Other),
        ],
        ..WebViewPolicy::default()
    };
    assert!(policy.permission("https://maps.example/x", PermissionKind::Geolocation));
    assert!(!policy.permission("https://maps.example", PermissionKind::Camera));
    assert!(!policy.permission("https://evil.example", PermissionKind::Geolocation));
    assert!(!policy.permission("https://maps.example", PermissionKind::Microphone));
    assert!(
        !policy.permission("https://maps.example", PermissionKind::Other),
        "unknown permissions are always denied"
    );
    assert!(!policy.permission("javascript:alert(1)", PermissionKind::Geolocation));
    assert_eq!(
        policy.granted_for("https://a.cam.example"),
        vec![PermissionKind::Camera]
    );
    assert_eq!(
        policy.granted_for("https://maps.example"),
        vec![PermissionKind::Geolocation]
    );
}

#[test]
fn denied_origin_loses_its_permissions() {
    let policy = WebViewPolicy {
        permissions: vec![(
            "https://maps.example".to_owned(),
            PermissionKind::Geolocation,
        )],
        deny: vec!["https://maps.example".to_owned()],
        ..WebViewPolicy::default()
    };
    assert!(!policy.permission("https://maps.example", PermissionKind::Geolocation));
    assert!(policy.granted_for("https://maps.example").is_empty());
}

// ----------------------------------------------------------------- bridge

#[test]
fn bridge_accepts_only_listed_origins_and_sane_messages() {
    let policy = WebViewPolicy {
        bridge_origins: vec!["https://app.example".to_owned()],
        ..WebViewPolicy::default()
    };
    assert!(policy.bridge_allowed("https://app.example/"));
    assert!(!policy.bridge_allowed("https://other.example"));
    assert!(!policy.bridge_allowed("http://app.example"));
    assert_eq!(
        policy.validate_message("https://app.example", "{\"ok\":true}\n"),
        Ok(())
    );
    assert_eq!(
        policy.validate_message("https://other.example", "x"),
        Err(BlockReason::BridgeOrigin)
    );
    assert_eq!(
        policy.validate_message("https://app.example", "a\u{0}b"),
        Err(BlockReason::BridgeMessage)
    );
    assert_eq!(
        policy.validate_message("https://app.example", "linha\ncol\tok"),
        Ok(())
    );
}

#[test]
fn bridge_message_size_limit_is_inclusive() {
    let policy = WebViewPolicy {
        bridge_origins: vec!["https://app.example".to_owned()],
        ..WebViewPolicy::default()
    };
    let limit = policy.bridge_max_bytes;
    let at_limit = "a".repeat(limit);
    let over = "a".repeat(limit + 1);
    assert_eq!(
        policy.validate_message("https://app.example", &at_limit),
        Ok(())
    );
    assert_eq!(
        policy.validate_message("https://app.example", &over),
        Err(BlockReason::BridgeMessage)
    );
}

#[test]
fn denied_origin_cannot_use_the_bridge() {
    let policy = WebViewPolicy {
        bridge_origins: vec!["https://app.example".to_owned()],
        deny: vec!["https://app.example".to_owned()],
        ..WebViewPolicy::default()
    };
    assert!(!policy.bridge_allowed("https://app.example"));
    assert_eq!(
        policy.validate_message("https://app.example", "oi"),
        Err(BlockReason::BridgeOrigin)
    );
}

// --------------------------------------------------------------- csp_script

#[test]
fn csp_script_is_absent_without_a_csp() {
    assert_eq!(WebViewPolicy::default().csp_script(), None);
    let blank = WebViewPolicy {
        csp: Some("   ".to_owned()),
        ..WebViewPolicy::default()
    };
    assert_eq!(blank.csp_script(), None);
}

#[test]
fn csp_script_installs_the_meta_tag() {
    let policy = WebViewPolicy {
        csp: Some(STRICT_CSP.to_owned()),
        ..WebViewPolicy::default()
    };
    let script = policy.csp_script().unwrap_or_default();
    assert!(script.contains("Content-Security-Policy"));
    assert!(script.contains("default-src 'self'; object-src 'none'"));
    assert!(script.contains("frame-ancestors 'none'"));
}

#[test]
fn csp_script_escapes_quotes_backslashes_angles_and_controls() {
    let policy = WebViewPolicy {
        csp: Some("a\"b\\c<d\u{7}e".to_owned()),
        ..WebViewPolicy::default()
    };
    let script = policy.csp_script().unwrap_or_default();
    assert!(script.contains(r#"a\"b\\c\u003cd e"#), "{script}");
    assert!(!script.contains('\u{7}'));
    assert!(
        !script.contains("<d"),
        "a raw '<' must not appear in the script"
    );
}

// ------------------------------------------------------------ WebView events

#[test]
fn blocked_navigation_is_delivered_to_the_listener_on_pump() {
    let view = WebView::default();
    let seen: Rc<RefCell<Vec<WebViewEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&seen);
    view.on_event(move |_, event| sink.borrow_mut().push(event.clone()));

    view.navigate("javascript:alert(1)");
    assert!(
        view.pump() >= 1,
        "the event must stay queued until the pump"
    );

    let events = seen.borrow();
    let blocked = events.iter().any(|event| {
        matches!(
            event,
            WebViewEvent::NavigationBlocked { url, reason: BlockReason::Scheme(scheme) }
                if url == "javascript:alert(1)" && scheme == "javascript"
        )
    });
    assert!(blocked, "events received: {events:?}");
}

#[test]
fn webview_is_supported_only_where_a_backend_exists() {
    // Windows (WebView2), web (iframe), Linux (WebKitGTK) and macOS (WKWebView).
    assert_eq!(
        iron_webview::is_supported(),
        cfg!(any(
            target_os = "windows",
            target_os = "linux",
            target_os = "macos",
            target_arch = "wasm32"
        ))
    );
}
