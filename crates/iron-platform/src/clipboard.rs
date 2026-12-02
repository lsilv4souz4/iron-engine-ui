//! Clipboard contract (text, HTML and file lists).

use crate::{PlatformError, PlatformResult};
use std::path::PathBuf;

/// Text of the system clipboard, exactly as it is (line breaks
/// and trailing newline preserved). An empty clipboard returns `""`.
///
/// HTML ([`get_html`](Self::get_html)) and file lists
/// ([`get_files`](Self::get_files)/[`set_files`](Self::set_files)) have a
/// default implementation that returns [`PlatformError::Unsupported`], so
/// no platform is required to support them.
pub trait Clipboard: Send + Sync {
    /// Platform name written in the `Unsupported` errors of the default
    /// methods of this trait. A platform that answers with those defaults
    /// overrides only this method.
    fn clipboard_platform(&self) -> &'static str {
        "this platform"
    }
    /// Reads the current clipboard text.
    fn get_text(&self) -> PlatformResult<String>;
    /// Replaces the clipboard contents with `text`.
    fn set_text(&self, text: &str) -> PlatformResult<()>;
    /// Writes plain text and, where the platform has an HTML clipboard
    /// format, the `html` fragment too. The default writes only the
    /// plain text (no platform is required to support HTML).
    fn set_text_and_html(&self, text: &str, html: &str) -> PlatformResult<()> {
        let _ = html;
        self.set_text(text)
    }
    /// `true` when [`set_text_and_html`](Self::set_text_and_html) writes HTML
    /// and [`get_html`](Self::get_html) reads it.
    fn supports_html(&self) -> bool {
        false
    }
    /// Reads the HTML fragment from the clipboard (on Windows, the
    /// part between `StartFragment` and `EndFragment` of `CF_HTML`).
    /// `Ok(None)` when there is no HTML. The default returns
    /// [`PlatformError::Unsupported`].
    fn get_html(&self) -> PlatformResult<Option<String>> {
        Err(PlatformError::unsupported(
            "clipboard_html",
            self.clipboard_platform(),
        ))
    }
    /// `true` when [`get_files`](Self::get_files) and
    /// [`set_files`](Self::set_files) work on this platform.
    fn supports_files(&self) -> bool {
        false
    }
    /// Paths of copied files (on Windows, `CF_HDROP`, what
    /// Explorer writes on Ctrl+C). Empty list when there are no files.
    /// The default returns [`PlatformError::Unsupported`].
    fn get_files(&self) -> PlatformResult<Vec<PathBuf>> {
        Err(PlatformError::unsupported(
            "clipboard_files",
            self.clipboard_platform(),
        ))
    }
    /// Replaces the contents with a list of files that the system
    /// file manager can paste. The default returns
    /// [`PlatformError::Unsupported`].
    fn set_files(&self, paths: &[PathBuf]) -> PlatformResult<()> {
        let _ = paths;
        Err(PlatformError::unsupported(
            "clipboard_files",
            self.clipboard_platform(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TextOnly;

    impl Clipboard for TextOnly {
        fn get_text(&self) -> PlatformResult<String> {
            Ok(String::new())
        }
        fn set_text(&self, _: &str) -> PlatformResult<()> {
            Ok(())
        }
    }

    #[test]
    fn files_and_html_default_to_unsupported() {
        let clipboard = TextOnly;
        assert!(!clipboard.supports_files());
        assert!(matches!(clipboard.get_files(), Err(e) if e.is_unsupported()));
        assert!(matches!(clipboard.set_files(&[]), Err(e) if e.is_unsupported()));
        assert!(matches!(clipboard.get_html(), Err(e) if e.is_unsupported()));
    }
}
