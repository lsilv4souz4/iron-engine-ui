# iron-webview-windows

**Depends on:** `iron-thread-store` (per-thread values), `iron-webview-core` (web view contracts), `iron-engine-runtime` (reentrancy guard).

WebView2 backend of `iron-webview`. It has content only on Windows; on other
targets it compiles empty and answers `Unsupported`. It requires the Microsoft
Edge WebView2 Runtime on the user's machine (included in Windows 11).

Use it through the `iron-webview` facade, not directly.
