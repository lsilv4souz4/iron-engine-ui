//! Clipboard through `NSPasteboard`: plain text and, alongside, HTML
//! (`public.html`). The functions receive the pasteboard so tests can use a
//! temporary one, without touching the user's.

use objc2::rc::Retained;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeHTML, NSPasteboardTypeString};
use objc2_foundation::NSString;

pub(crate) fn general() -> Retained<NSPasteboard> {
    NSPasteboard::generalPasteboard()
}

/// Plain text; a pasteboard without text returns `""`.
pub(crate) fn text(board: &NSPasteboard) -> String {
    // SAFETY: AppKit constant, valid for the whole process.
    let kind = unsafe { NSPasteboardTypeString };
    board
        .stringForType(kind)
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// HTML written, if any (the contract does not read HTML; it serves the tests).
#[cfg(test)]
pub(crate) fn html(board: &NSPasteboard) -> Option<String> {
    // SAFETY: AppKit constant, valid for the whole process.
    let kind = unsafe { NSPasteboardTypeHTML };
    board.stringForType(kind).map(|s| s.to_string())
}

/// Replaces the content with `text` and, when given, also with `html`.
pub(crate) fn write(board: &NSPasteboard, text: &str, html: Option<&str>) -> bool {
    board.clearContents();
    // SAFETY: AppKit constants, valid for the whole process.
    let (string, html_kind) = unsafe { (NSPasteboardTypeString, NSPasteboardTypeHTML) };
    let mut ok = board.setString_forType(&NSString::from_str(text), string);
    if let Some(html) = html {
        ok &= board.setString_forType(&NSString::from_str(html), html_kind);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_html_round_trip_on_a_private_pasteboard() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        assert_eq!(text(&board), "");
        assert!(write(&board, "line 1\nline 2\n", None));
        assert_eq!(text(&board), "line 1\nline 2\n");
        assert_eq!(html(&board), None);
        assert!(write(&board, "negrito", Some("<b>negrito</b>")));
        assert_eq!(text(&board), "negrito");
        assert_eq!(html(&board).as_deref(), Some("<b>negrito</b>"));
    }
}
