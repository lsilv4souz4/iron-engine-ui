//! "Interoperability" page.
//!
//! The screen is described in JSON (`integration/interop_screen.json`) and
//! loaded at run time by the declarative API. The same file can be read by the
//! C API (`iron-ffi`) and the Python bindings, and validated in JavaScript in
//! the browser or in Node (`iron-js`).

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::declarative::{load_str, EventKind, Format, Session};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::prelude::{Md3CodeEditor, Md3Text};
use std::cell::RefCell;

pub const PAGE: Page = Page::new("interop",interop_demo,GallerySection::Components,"Integration","Interoperability","A declarative screen loaded from JSON at run time, with events, navigation and component state.","let screen = load_str(include_str!(\"interop_screen.json\"), Format::Json)?;\nlet session = Session::new(screen);\nsession.set_handler(|event| println!(\"{:?}\", event.kind));\nlet root = session.root_widget();");

/// Sample screen, embedded in the binary.
const SCREEN_JSON: &str = include_str!("interop_screen.json");
/// Source files watched for hot reload (desktop debug builds only).
const SCREEN_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/demos/integration/interop_screen.json"
);
const THEME_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/demos/integration/interop_theme.json"
);

thread_local! {
    /// Sessions of the built pages: the tree only keeps weak references, so
    /// each session stays alive here (one per page build, like the windows of
    /// `integration/webview`).
    static SESSIONS: RefCell<Vec<Session>> = const { RefCell::new(Vec::new()) };
}

fn describe(event: &iron_engine_ui::declarative::Event) -> String {
    match event.kind {
        EventKind::Click => format!("click {}", event.source),
        EventKind::Change => format!("change {} = {}", event.source, event.value),
        EventKind::Submit => format!("submit {} = {}", event.source, event.value),
        EventKind::Navigate => format!("navigate {}", event.source),
    }
}

/// "Interoperability" page: a declarative screen loaded from JSON.
pub fn interop_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Md3Text::new(tr(
        "This screen comes from a JSON file read at run time, not from Rust code. \
         The same file can be loaded by the C API (iron-ffi) and the Python bindings, \
         and validated in JavaScript, in the browser or in Node (iron-js).",
    )));

    let status = Signal::new(String::from(tr("No event yet.")));
    match load_str(SCREEN_JSON, Format::Json) {
        Ok(screen) => {
            let session = Session::new(screen);
            let listener = status;
            session.set_handler(move |event| listener.set(describe(event)));
            let mut screen_body = column(0.0);
            screen_body.add_child_box(session.root_widget());
            col.add_child(section(tr("Declarative screen"), "", screen_body));
            // Hot reload of the screen and the theme (desktop debug builds).
            crate::platform::watch_declarative(&session, SCREEN_PATH, THEME_PATH);
            SESSIONS.with(|s| s.borrow_mut().push(session));
            col.add_child(Md3Text::from_signal(status));
        }
        Err(error) => {
            col.add_child(Md3Text::new(if is_pt() {
                format!("Erro ao carregar a tela: {error}")
            } else {
                format!("Error loading the screen: {error}")
            }));
        }
    }

    col.add_child(section(
        tr("JSON source"),
        "",
        Md3CodeEditor::from_text(SCREEN_JSON)
            .with_readonly(true)
            .with_height(CssValue::Dp(360.0)),
    ));
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_screen_is_valid() {
        let screen = load_str(SCREEN_JSON, Format::Json).ok();
        assert!(screen.is_some_and(|s| s.pages.len() == 2 && s.start == "home"));
    }
}
