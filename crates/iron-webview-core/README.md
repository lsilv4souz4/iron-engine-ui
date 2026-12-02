# iron-webview-core

**Depends on:** no other workspace crate. (The policy of a security profile is built in `iron-security`, feature `webview`.)

Common contract of the Iron Engine UI web views: policy, URL/origin, events,
errors and the `Backend` trait. It contains no system code and no `unsafe`.

The implementations live in one crate per platform (`iron-webview-windows`,
`iron-webview-web`, `iron-webview-linux`); the `iron-webview` facade picks the
one for the target, and each build compiles only its own.

```rust
use iron_webview_core::{NavigationDecision, WebViewPolicy};

let policy = WebViewPolicy::default();
let _ = matches!(policy.decide_navigation("https://example.com"), NavigationDecision::Allow);
```
