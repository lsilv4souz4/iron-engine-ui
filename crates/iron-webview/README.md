# iron-webview

Optional web view for Iron Engine UI apps: a page in its own OS window, or `Md3WebView` embedded in the widget tree. It picks the backend crate of the target (WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux, an `<iframe>` on the web). The facade enables it with the `iron-engine-ui` feature `webview`.

**Depends on:** `iron-thread-store` (per-thread values), `md3-design` (color science, tokens, motion and the design configuration), `iron-webview-core` (shared web view contracts), `iron-security` (the policy of a security profile, optional: feature `security`), `iron-engine-core` (widget tree and layout), `iron-components` (fallback text widget), `iron-webview-windows` (WebView2 backend, on Windows), `iron-webview-web` (iframe backend, on wasm32), `iron-webview-linux` (WebKitGTK backend, on Linux), `iron-webview-macos` (WKWebView backend, on macOS).

## Platforms

| Target | Backend | State |
|---|---|---|
| Windows | `iron-webview-windows` (WebView2) | Supported |
| macOS | `iron-webview-macos` (WKWebView) | Supported; not tested on this PC |
| Linux | `iron-webview-linux` (WebKitGTK) | Supported; not tested on this PC |
| Web (wasm32) | `iron-webview-web` (iframe) | Supported |
| Android | none | **Not supported** (see below) |

### Android: limitation

There is no WebView backend for Android. On an Android target:

- `is_supported()` returns `false`.
- `open_window` returns `Err(WebViewError::Unsupported)`, whose message is "WebView is not supported on this platform".
- An embedded `Md3WebView` emits `WebViewEvent::Error(WebViewError::Unsupported)` and no page is shown.

Apps must check `is_supported()` before offering a web view on Android. A native Android backend is planned as its own revision; this crate does not provide one yet.

## Policy

`WebViewPolicy` (from `iron-webview-core`) is safe by default: every navigation is refused except `about:blank` and `http`/`https` pages that are not mixed content, developer tools are off, downloads, popups, permissions and the bridge are off.

### When a setting takes effect

- `WebView::set_policy` replaces the policy. Navigation rules, permissions, downloads, popups, the bridge and developer tools follow the new policy at once.
- The CSP (`csp`), the storage profile (`storage_profile`) and `ephemeral` are read only when the WebView is created. Changing them with `set_policy` has no effect until a new WebView is created.
- `WebView::post_message` checks the origin of the page's URL as it was in the last navigation signal. That signal can lag the engine by a short moment. The Windows backend does not check the origin again before it posts the message.

### Allow and deny lists

- Patterns: `*`, `https://example.com`, `https://*.example.com` (subdomains only), `example.com` (any scheme, exact host). A port in the pattern must match.
- The host of a URL is compared in lowercase. One trailing dot is ignored, so `https://bad.com.` is the host `bad.com`, and a pattern `bad.com.` means the same.
- A `%` escape in the host is decoded before the lists are compared, as the browser does (`%62ad.com` is `bad.com`). A malformed host is blocked with the reason `host`.
- A host with a non-ASCII letter is blocked (reason `host`) whenever the policy has a deny or an allow list, because a list cannot cover both spellings of the name. A policy with no list decides it like any other host.
- Internationalized names are not converted. A list entry with a non-ASCII host never matches; write such hosts in punycode (`xn--...`), which is compared as plain ASCII.
- `deny` wins over `allow`. With a non-empty `allow`, anything outside it is blocked, or opened in the system browser when `open_external` is set.

### Developer tools

Developer tools (`WebViewPolicy::devtools`) are **off by default**. The policy does not lock them in release builds. The app decides: it can turn them on in any build by setting the field. This is the chosen behavior, so an app that needs to debug a release build can do so, and an app that must not expose them keeps the default or sets the field to `false`.
