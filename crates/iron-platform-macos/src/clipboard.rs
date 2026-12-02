//! Clipboard: `NSPasteboard` with plain text and HTML.

use crate::MacPlatform;
use iron_platform::{Clipboard, PlatformError, PlatformResult};

#[cfg(not(target_os = "macos"))]
fn unsupported<T>() -> PlatformResult<T> {
    Err(PlatformError::unsupported("clipboard", "macos"))
}

/// HTML for `public.html`: AppKit reads HTML without a charset as Latin-1, and
/// accents came out swapped ("CafÃ©") in TextEdit.
/// Without a declared charset, puts `<meta charset="utf-8">` in front.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn with_utf8_charset(html: &str) -> std::borrow::Cow<'_, str> {
    let lower = html.to_ascii_lowercase();
    if lower.contains("<meta") && lower.contains("charset") {
        std::borrow::Cow::Borrowed(html)
    } else {
        std::borrow::Cow::Owned(format!("<meta charset=\"utf-8\">{html}"))
    }
}

impl Clipboard for MacPlatform {
    fn clipboard_platform(&self) -> &'static str {
        "macos"
    }

    fn get_text(&self) -> PlatformResult<String> {
        #[cfg(target_os = "macos")]
        {
            use crate::native::pasteboard::{general, text};
            Ok(text(&general()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            unsupported()
        }
    }

    fn set_text(&self, text: &str) -> PlatformResult<()> {
        #[cfg(target_os = "macos")]
        {
            use crate::native::pasteboard::{general, write};
            write(&general(), text, None)
                .then_some(())
                .ok_or_else(|| PlatformError::Failed("NSPasteboard rejected the text".into()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = text;
            unsupported()
        }
    }

    fn set_text_and_html(&self, text: &str, html: &str) -> PlatformResult<()> {
        #[cfg(target_os = "macos")]
        {
            use crate::native::pasteboard::{general, write};
            write(&general(), text, Some(&with_utf8_charset(html)))
                .then_some(())
                .ok_or_else(|| PlatformError::Failed("NSPasteboard rejected the content".into()))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (text, html);
            unsupported()
        }
    }

    fn supports_html(&self) -> bool {
        cfg!(target_os = "macos")
    }
}

#[cfg(test)]
mod tests {
    use super::with_utf8_charset;

    #[test]
    fn html_without_charset_gets_utf8_and_declared_charsets_stay() {
        assert_eq!(
            with_utf8_charset("<h2>Café</h2>"),
            "<meta charset=\"utf-8\"><h2>Café</h2>"
        );
        let declared = "<meta charset=\"UTF-8\"><p>já</p>";
        assert_eq!(with_utf8_charset(declared), declared);
        // The word in the text is not a declaration.
        assert!(with_utf8_charset("<p>charset</p>").starts_with("<meta charset"));
    }
}
