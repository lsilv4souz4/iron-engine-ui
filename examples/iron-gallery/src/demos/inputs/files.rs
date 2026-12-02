//! "Files" page: drag and drop, the native picker and pasted paths, without
//! reading the file contents.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::{keys, Page};
use crate::presentation::{Label, Observed};
use crate::template::{column, section, wrap, Playground, GAP_INLINE};
use iron_engine_ui::core::conductor::current_main_handle;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::services::{widget_clipboard, FileDialogOptions, FileDialogService};
use iron_engine_ui::widgets::{ButtonVariant, Md3Button, Md3FileDropZone};
use md3_icons::Md3IconPaths;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

pub const PAGE: Page = Page::new(
    "files",
    build_files_demo,
    GallerySection::Components,
    "Text input",
    "Files",
    "File selection by dragging, the native picker or pasted paths, with names and count.",
    "let zone = Md3FileDropZone::default();",
)
.with_a11y(keys::FIELDS)
.with_playground(build_files_playground);

const SAMPLE_FILES: [&str; 2] = ["photo.png", "report.pdf"];

/// Playground: sample files already received and the drag highlight.
pub fn build_files_playground() -> Box<dyn Widget> {
    let samples = Signal::new(false);
    let highlight = Signal::new(false);
    let key = move || {
        (
            samples.try_get().unwrap_or(false),
            highlight.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(samples, highlight)| {
        let mut zone = Md3FileDropZone::default();
        zone.set_drag_over(highlight);
        if samples {
            zone.set_dropped_files(SAMPLE_FILES.iter().map(|f| (*f).to_string()).collect());
        }
        Box::new(zone)
    })
    .switch(tr("Files already received"), samples)
    .switch(tr("Drag highlight"), highlight)
    .code(move || {
        let (samples, highlight) = key();
        let mut code = String::from("let mut zone = Md3FileDropZone::default();");
        if highlight {
            code.push_str("\nzone.set_drag_over(true);");
        }
        if samples {
            code.push_str(
                "\nzone.set_dropped_files(vec![\"photo.png\".into(), \"report.pdf\".into()]);",
            );
        }
        code
    })
    .build()
}

pub fn build_files_demo() -> Box<dyn Widget> {
    build_files_demo_with(FileDialogService::new())
}

/// Files that arrived and have not entered the zone yet; the asynchronous
/// dialog writes here from another thread.
type Inbox = Arc<Mutex<Vec<String>>>;

/// Paths from pasted text: one per line, without the quotes that the
/// Explorer's "Copy as path" adds.
fn pasted_paths(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().trim_matches('"').trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Page with three ways to bring in files: drag from the system and drop,
/// choose in the native picker and paste from the clipboard.
pub fn build_files_demo_with(dialogs: FileDialogService) -> Box<dyn Widget> {
    let mut root = page();
    let inbox: Inbox = Arc::default();
    let arrivals = Signal::new(0u64);
    let status = Label::new(tr("No file received"));

    let mut actions = wrap(GAP_INLINE);
    let (picked, text) = (inbox.clone(), status.signal());
    let dialogs = Rc::new(dialogs);
    actions.add_child(
        Md3Button::new(tr("Choose files…"), ButtonVariant::Filled)
            .with_icon(Md3IconPaths::FOLDER)
            .with_on_click(move || {
                let remote = current_main_handle().map(|h| arrivals.remote(&h));
                let picked = picked.clone();
                let options = FileDialogOptions::new(tr("Choose files"));
                let started = dialogs.pick_files_async(options, move |result| {
                    if let (Ok(paths), Ok(mut inbox)) = (result, picked.lock()) {
                        inbox.extend(paths.iter().map(|p| p.display().to_string()));
                    }
                    if let Some(remote) = remote {
                        let _ = remote.update(|n| *n += 1);
                    }
                });
                match started {
                    // Mocked dialog (tests): the result has already arrived.
                    Ok(()) => arrivals.update(|n| *n += 1),
                    Err(error) => text.set(format!("{}: {error}", tr("Error"))),
                }
            }),
    );
    let (pasted, text) = (inbox.clone(), status.signal());
    actions.add_child(
        Md3Button::new(tr("Paste paths"), ButtonVariant::Tonal).with_on_click(move || {
            match widget_clipboard().get_text() {
                Ok(clip) => {
                    let paths = pasted_paths(&clip);
                    if paths.is_empty() {
                        text.set(tr("The clipboard has no paths").into());
                    } else if let Ok(mut inbox) = pasted.lock() {
                        inbox.extend(paths);
                        arrivals.update(|n| *n += 1);
                    }
                }
                Err(error) => text.set(format!("{}: {error}", tr("Error"))),
            }
        }),
    );

    let mut zone = column(GAP_INLINE);
    zone.add_child(Label::new(
        tr("Three ways to bring in files: 1) drag from Explorer (or Finder) and drop on the area; 2) Choose files… opens the system native picker; 3) in Explorer, use Copy as path (Ctrl+Shift+C) and then Paste paths. The demo shows names and count without opening the files."),
    ));
    zone.add_child(actions);
    let drained = inbox;
    zone.add_child(
        Observed::for_text(Md3FileDropZone::default(), &status, |z| {
            format!("{}: {}", tr("Files received"), z.dropped_files().len())
        })
        // Every arrival bumps `arrivals`, the declared input; the inbox is
        // drained once per bump (not on every layout).
        .with_layout_input(
            move || arrivals.try_get(),
            move |z: &mut Md3FileDropZone, _| {
                if let Ok(mut inbox) = drained.lock() {
                    z.add_dropped_files(inbox.drain(..));
                }
            },
        ),
    );
    zone.add_child(status);
    root.add_child(section(tr("Files: drag, choose or paste"), "", zone));
    Box::new(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_files_draws_the_drop_zone_with_samples() {
        let mut root = build_files_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        // The "Files already received" switch is off by default: no sample names.
        assert!(!f.text.iter().any(|t| t.text.contains("photo.png")));
    }

    /// The button opens the picker (mocked here) and the chosen files enter
    /// the same zone that receives drag and drop.
    #[test]
    fn picker_button_adds_files_to_the_zone() -> Result<(), String> {
        use crate::demos::common::test_frame::button_id;
        use iron_engine_ui::js::events::{DomEvent, DomEventKind};
        use iron_engine_ui::services::MockDialogResponse;
        let dialogs = FileDialogService::new_mocked(MockDialogResponse::Selected(
            "C:/photos/beach.png".into(),
        ));
        let mut root = build_files_demo_with(dialogs);
        let mut f = Frame::default();
        f.draw(&mut root);
        for label in ["Choose files…", "Paste paths"] {
            assert!(button_id(root.as_ref(), label).is_some(), "{label}");
        }
        let id = button_id(root.as_ref(), "Choose files…").ok_or("button")?;
        let rect = *f.boxes.get(&id).ok_or("box")?;
        let mut click = DomEvent::new(DomEventKind::Click);
        click.client_x = rect.x + rect.width * 0.5;
        click.client_y = rect.y + rect.height * 0.5;
        root.dispatch_event_to_target(id, &click, rect);
        f.draw(&mut root);
        assert!(
            f.text.iter().any(|t| t.text.contains("beach.png")),
            "the zone shows the file"
        );
        Ok(())
    }

    /// The arrivals counter is the zone's declared layout input: the page
    /// rests, a pick reaches the zone on the next frame, and it rests again.
    #[test]
    fn picked_files_reach_the_zone_on_the_next_frame_and_the_page_rests() {
        use crate::demos::common::test_frame::{button_id, find_mut, RestHost};
        use iron_engine_ui::services::MockDialogResponse;
        let dialogs = FileDialogService::new_mocked(MockDialogResponse::Selected(
            "C:/photos/beach.png".into(),
        ));
        let mut page = iron_engine_ui::core::widget::FlexContainer::col();
        page.add_child_box(build_files_demo_with(dialogs));
        let mut host = RestHost::new(page);
        host.assert_rests("files");
        let button = host
            .host
            .root_widget()
            .and_then(|root| button_id(root, "Choose files…"));
        host.click(button);
        host.frames(1);
        let files = host
            .host
            .root_widget_mut()
            .and_then(|root| find_mut::<Observed<Md3FileDropZone>>(root.as_mut()))
            .map(|zone| zone.inner().dropped_files().to_vec());
        assert_eq!(files, Some(vec!["C:/photos/beach.png".to_string()]));
        host.assert_rests("files after the pick");
    }

    #[test]
    fn pasted_paths_strip_quotes_and_blank_lines() {
        let text = "\"C:\\a b\\x.txt\"\r\n\r\n  C:/y.md  ";
        assert_eq!(pasted_paths(text), [r"C:\a b\x.txt", "C:/y.md"]);
    }
}
