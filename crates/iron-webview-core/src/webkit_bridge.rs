//! JS↔Rust bridge for the WebKit backends (WebKitGTK on Linux, WKWebView on
//! macOS), with the same page contract as WebView2:
//! `window.chrome.webview.postMessage(value)` sends `JSON.stringify(value)`
//! to Rust, and `window.chrome.webview.addEventListener("message", e => e.data)`
//! receives what Rust posts (already parsed).
//!
//! Platform-neutral text only: each backend registers these scripts with its
//! own WebKit API.
//!
//! The WebKit message handler is registered only in an isolated script world
//! (Linux) or content world (`WKContentWorld`, macOS)
//! ([`WORLD`]) injected in the top frame, so page scripts and iframes cannot
//! reach it directly. The page-world shim hands the text to the isolated
//! world through a DOM event on the top document; the origin of a message is
//! then always the top document's, checked by the policy on arrival.

/// Isolated script world that owns the message handler.
pub const WORLD: &str = "iron-bridge";
/// Name of the WebKit script message handler (same name as on other engines).
pub const HANDLER: &str = "ironBridge";

/// Page-world shim (top frame, document start).
pub const PAGE_SHIM: &str = r#"(function () {
  if (window.chrome && window.chrome.webview) { return; }
  var target = new EventTarget();
  var api = {
    postMessage: function (value) {
      var text = JSON.stringify(value);
      if (typeof text !== "string") { return; }
      document.dispatchEvent(new CustomEvent("iron-bridge-out", { detail: text }));
    },
    addEventListener: function (type, listener, options) {
      target.addEventListener(type, listener, options);
    },
    removeEventListener: function (type, listener, options) {
      target.removeEventListener(type, listener, options);
    }
  };
  Object.defineProperty(api, "__ironReceive", {
    value: function (text) {
      var data;
      try { data = JSON.parse(text); } catch (e) { return; }
      target.dispatchEvent(new MessageEvent("message", { data: data }));
    }
  });
  if (!window.chrome) { window.chrome = {}; }
  Object.defineProperty(window.chrome, "webview", { value: api, enumerable: true });
})();"#;

/// Isolated-world forwarder (top frame, document start).
pub const FORWARDER: &str = r#"document.addEventListener("iron-bridge-out", function (event) {
  if (typeof event.detail === "string") {
    window.webkit.messageHandlers.ironBridge.postMessage(event.detail);
  }
}, true);"#;

/// Script that delivers `json` to the page's `message` listeners.
pub fn deliver_script(json: &str) -> String {
    format!(
        "(function (t) {{ var w = window.chrome && window.chrome.webview; \
         if (w && w.__ironReceive) {{ w.__ironReceive(t); }} }})({});",
        js_string(json)
    )
}

/// `text` as a double-quoted JS string literal (safe to splice in a script).
pub fn js_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_string_escapes_everything_that_could_break_out() {
        assert_eq!(js_string(r#"{"a":"b"}"#), r#""{\"a\":\"b\"}""#);
        assert_eq!(js_string("\"); alert(1); (\""), r#""\"); alert(1); (\"""#);
        // The JS escape prefix is built at run time so no tool or editor can
        // turn the expected escapes into the characters themselves.
        let u = format!("{}u", char::from(92u8));
        let line_separator = char::from_u32(0x2028).unwrap_or(' ');
        let input = format!("a{}b{}c{line_separator}", char::from(92u8), '\n');
        assert_eq!(
            js_string(&input),
            format!("\"a{0}{0}b{0}nc{u}2028\"", char::from(92u8))
        );
        let input = format!("</script>{}", char::from(1u8));
        assert_eq!(js_string(&input), format!("\"{u}003c/script>{u}0001\""));
    }

    #[test]
    fn deliver_script_wraps_the_text_as_a_string() {
        let script = deliver_script("[1,2]");
        assert!(script.ends_with(r#"})("[1,2]");"#));
    }

    #[test]
    fn handler_name_matches_the_forwarder() {
        assert!(FORWARDER.contains(&format!("messageHandlers.{HANDLER}.")));
    }
}
