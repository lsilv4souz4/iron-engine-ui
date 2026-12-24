//! "Clipboard" page: copy and paste text, text + HTML (shows the HTML read)
//! and files (list copied in Explorer). Where the platform does not support a
//! format, the page says "not supported".

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, section, GAP_INLINE};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::services::{widget_clipboard, ClipboardService, ServiceError};
use iron_engine_ui::widgets::{ButtonVariant, Md3Button};
use std::path::PathBuf;
use std::rc::Rc;

pub const PAGE: Page = Page::new(
    "clipboard",
    build_clipboard_demo,
    GallerySection::Components,
    "Integration",
    "Clipboard",
    "Clipboard with text, HTML and files, showing what was read and format warnings.",
    "let clip = widget_clipboard();\nclip.set_text_and_html(\"Hello\", \"<b>Hello</b>\")?;\nlet html = clip.get_html()?; // Option<String>\nif clip.supports_files() {\n    let files = clip.get_files()?; // Vec<PathBuf>\n}",
);

const SAMPLE_TEXT: &str = "Hello from Iron Gallery!";
const SAMPLE_PLAIN: &str = "Hello, Iron (bold and italic in the HTML)";
const SAMPLE_HTML: &str =
    "<p><b>Hello</b>, <i>Iron</i> — <a href=\"https://example.com\">link</a></p>";

pub fn build_clipboard_demo() -> Box<dyn Widget> {
    build_clipboard_demo_with(Rc::new(widget_clipboard))
}

type Source = Rc<dyn Fn() -> ClipboardService>;

/// Text of a service error; `Unsupported` becomes a clear "not supported".
fn error_text(what: &str, error: &ServiceError) -> String {
    match error {
        ServiceError::Unsupported(_) => {
            format!("{what}: {}", tr("not supported on this platform."))
        }
        other => format!("{what}: {} — {other}", tr("error")),
    }
}

/// Page with the clipboard given by `clip` (tests inject an isolated one,
/// which supports neither HTML nor files).
pub fn build_clipboard_demo_with(clip: Source) -> Box<dyn Widget> {
    let mut root = page();
    root.add_child(section(tr("Text"), "", text_section(clip.clone())));
    root.add_child(section(
        tr("Text + HTML"),
        tr("Pastes formatted into Word or Outlook; Read HTML shows the HTML fragment on the clipboard."),
        html_section(clip.clone()),
    ));
    root.add_child(section(
        tr("Files"),
        tr("Copy files in Explorer (Ctrl+C) and use Paste files; or copy the samples and paste into Explorer (Ctrl+V)."),
        files_section(clip),
    ));
    Box::new(root)
}

fn text_section(clip: Source) -> iron_engine_ui::core::widget::FlexContainer {
    let mut col = column(GAP_INLINE);
    let status = Label::new(format!("{}: “{SAMPLE_TEXT}”", tr("Sample text")));
    let mut actions = wrap_row(GAP_INLINE);
    let (source, text) = (clip.clone(), status.signal());
    actions.add_child(
        Md3Button::new(tr("Copy text"), ButtonVariant::Filled).with_on_click(move || {
            text.set(match source().set_text(SAMPLE_TEXT) {
                Ok(()) => format!("{}: “{SAMPLE_TEXT}”", tr("Copied")),
                Err(e) => error_text(tr("Copy text"), &e),
            });
        }),
    );
    let text = status.signal();
    actions.add_child(
        Md3Button::new(tr("Paste text"), ButtonVariant::Tonal).with_on_click(move || {
            text.set(match clip().get_text() {
                Ok(t) if t.is_empty() => tr("The clipboard has no text.").into(),
                Ok(t) => format!("{}: “{t}”", tr("Text read")),
                Err(e) => error_text(tr("Paste text"), &e),
            });
        }),
    );
    col.add_child(actions);
    col.add_child(status);
    col
}

fn html_section(clip: Source) -> iron_engine_ui::core::widget::FlexContainer {
    let mut col = column(GAP_INLINE);
    let status = Label::new(format!("{}: {SAMPLE_HTML}", tr("Sample HTML")));
    let mut actions = wrap_row(GAP_INLINE);
    let (source, text) = (clip.clone(), status.signal());
    actions.add_child(
        Md3Button::new(tr("Copy text + HTML"), ButtonVariant::Filled).with_on_click(move || {
            text.set(
                match source().set_text_and_html(SAMPLE_PLAIN, SAMPLE_HTML) {
                    Ok(()) => {
                        if is_pt() {
                            format!("Copiado. Texto: “{SAMPLE_PLAIN}”. HTML: {SAMPLE_HTML}")
                        } else {
                            format!("Copied. Text: “{SAMPLE_PLAIN}”. HTML: {SAMPLE_HTML}")
                        }
                    }
                    Err(e) => error_text(tr("Copy text + HTML"), &e),
                },
            );
        }),
    );
    let text = status.signal();
    actions.add_child(
        Md3Button::new(tr("Read HTML"), ButtonVariant::Tonal).with_on_click(move || {
            text.set(match clip().get_html() {
                Ok(Some(html)) => format!("{}: {html}", tr("HTML read")),
                Ok(None) => tr("The clipboard has no HTML (only text or nothing).").into(),
                Err(e) => error_text(tr("Read HTML"), &e),
            });
        }),
    );
    col.add_child(actions);
    col.add_child(status);
    col
}

/// Sample files created in the temporary folder, to be copied.
fn sample_files() -> std::io::Result<Vec<PathBuf>> {
    let dir = std::env::temp_dir().join("iron-gallery-clipboard");
    std::fs::create_dir_all(&dir)?;
    let files = [
        ("example.txt", "Sample file from Iron Gallery.\n"),
        ("meeting notes.md", "# Notes\n\nCopied by Iron Gallery.\n"),
    ];
    let mut paths = Vec::new();
    for (name, content) in files {
        let path = dir.join(name);
        std::fs::write(&path, content)?;
        paths.push(path);
    }
    Ok(paths)
}

fn list(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| format!("• {}", p.display()))
        .collect::<Vec<_>>()
        .join("\n")
}

fn files_section(clip: Source) -> iron_engine_ui::core::widget::FlexContainer {
    let mut col = column(GAP_INLINE);
    let supported = clip().supports_files();
    let status = Label::new(if supported {
        tr("No file read yet.").to_string()
    } else {
        tr("Files on the clipboard: not supported on this platform (Windows only for now).")
            .to_string()
    });
    let mut actions = wrap_row(GAP_INLINE);
    let (source, text) = (clip.clone(), status.signal());
    actions.add_child(
        Md3Button::new(tr("Copy sample files"), ButtonVariant::Filled)
            .with_disabled(!supported)
            .with_on_click(move || {
                let result = sample_files()
                    .map_err(|e| {
                        if is_pt() {
                            format!("Copiar arquivos: erro ao criar exemplos — {e}")
                        } else {
                            format!("Copy files: error creating the samples — {e}")
                        }
                    })
                    .and_then(|paths| {
                        source()
                            .set_files(&paths)
                            .map(|()| paths)
                            .map_err(|e| error_text(tr("Copy files"), &e))
                    });
                text.set(match result {
                    Ok(paths) => {
                        if is_pt() {
                            format!(
                                "Copiados {} arquivos; cole no Explorer com Ctrl+V:\n{}",
                                paths.len(),
                                list(&paths)
                            )
                        } else {
                            format!(
                                "Copied {} files; paste into Explorer with Ctrl+V:\n{}",
                                paths.len(),
                                list(&paths)
                            )
                        }
                    }
                    Err(message) => message,
                });
            }),
    );
    let text = status.signal();
    actions.add_child(
        Md3Button::new(tr("Paste files"), ButtonVariant::Tonal)
            .with_disabled(!supported)
            .with_on_click(move || {
                text.set(match clip().get_files() {
                    Ok(paths) if paths.is_empty() => {
                        tr("The clipboard has no files (copy some in Explorer).").into()
                    }
                    Ok(paths) => {
                        if is_pt() {
                            format!("{} arquivos lidos:\n{}", paths.len(), list(&paths))
                        } else {
                            format!("{} files read:\n{}", paths.len(), list(&paths))
                        }
                    }
                    Err(e) => error_text(tr("Paste files"), &e),
                });
            }),
    );
    col.add_child(actions);
    col.add_child(status);
    col
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};

    fn click(root: &mut Box<dyn Widget>, f: &mut Frame, label: &str) -> Result<(), String> {
        let id = button_id(root.as_ref(), label).ok_or(format!("button {label}"))?;
        let rect = *f.boxes.get(&id).ok_or("box")?;
        let mut event = DomEvent::new(DomEventKind::Click);
        event.client_x = rect.x + rect.width * 0.5;
        event.client_y = rect.y + rect.height * 0.5;
        root.dispatch_event_to_target(id, &event, rect);
        f.draw(root);
        Ok(())
    }

    /// The drawn text (wrapped lines joined by a space) contains `needle`.
    fn shows(f: &Frame, needle: &str) -> bool {
        let all: Vec<&str> = f.text.iter().map(|t| t.text.trim()).collect();
        all.join(" ").contains(needle)
    }

    /// Text round-trips; HTML and files say "not supported" on the isolated
    /// clipboard (no OS), and the file buttons are disabled.
    #[test]
    fn text_round_trips_and_unsupported_formats_say_so() -> Result<(), String> {
        let isolated = ClipboardService::new_isolated();
        let mut root = build_clipboard_demo_with(Rc::new(move || isolated.clone()));
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(shows(
            &f,
            "not supported on this platform (Windows only for now)"
        ));
        click(&mut root, &mut f, "Copy text")?;
        click(&mut root, &mut f, "Paste text")?;
        assert!(shows(&f, &format!("Text read: “{SAMPLE_TEXT}”")));
        click(&mut root, &mut f, "Read HTML")?;
        assert!(shows(&f, "Read HTML: not supported on this platform."));
        Ok(())
    }

    /// Windows: a real round trip of files and HTML through the OS clipboard.
    /// On another system the test has nothing to prove and ends (no
    /// `cfg(windows)` outside the platform crates).
    #[test]
    #[ignore = "uses the real Windows clipboard; run with --ignored"]
    fn windows_copies_and_pastes_files_and_html() -> Result<(), String> {
        if iron_engine_ui::platform::detect_family() != iron_engine_ui::platform::OsFamily::Windows
        {
            eprintln!("SKIPPED (not Windows): the test uses the Windows clipboard");
            return Ok(());
        }
        let mut root = build_clipboard_demo_with(Rc::new(ClipboardService::new));
        let mut f = Frame::default();
        f.draw(&mut root);
        let previous = ClipboardService::new().get_text().ok();
        click(&mut root, &mut f, "Copy sample files")?;
        click(&mut root, &mut f, "Paste files")?;
        assert!(shows(&f, "2 files read"), "files not read");
        assert!(shows(&f, "meeting notes.md"));
        click(&mut root, &mut f, "Copy text + HTML")?;
        click(&mut root, &mut f, "Read HTML")?;
        assert!(shows(&f, "HTML read: <p><b>Hello</b>"), "HTML not read");
        if let Some(text) = previous {
            let _ = ClipboardService::new().set_text(&text);
        }
        Ok(())
    }
}
