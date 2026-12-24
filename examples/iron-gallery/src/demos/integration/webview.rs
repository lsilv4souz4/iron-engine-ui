//! "WebView" page: navigation with a policy, controls and a window of its own.
//!
//! Uses only the public API (`iron_engine_ui::prelude`).

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::{Page, PagePlatform};
use crate::template::section;
use iron_engine_ui::prelude::*;
use iron_engine_ui::webview::{Md3WebView, WebView, WebViewEvent, WebViewPolicy};
use std::cell::RefCell;

pub const PAGE: Page = Page::new("webview",webview_demo,GallerySection::Components,"Integration","WebView","Native feature with a navigation policy, controls, observable title and URL, and its own window.","let view = WebView::new(WebViewPolicy::allow_only([\"https://*.wikipedia.org\"]))\n    .with_url(\"https://en.wikipedia.org/wiki/Material_Design\");\nlet page = Md3WebView::new(view.clone()).with_height(CssValue::Dp(360.0));").with_platform(PagePlatform::Desktop);

thread_local! {
    /// Own windows opened by the page: kept alive here.
    static WINDOWS: RefCell<Vec<WebView>> = const { RefCell::new(Vec::new()) };
}
/// "WebView" page: an embedded page with a navigation policy, a control bar,
/// observable title and URL, and a window of its own.
pub fn webview_demo() -> Box<dyn Widget> {
    let mut col = page();
    let view = WebView::new(WebViewPolicy::allow_only([
        "https://*.wikipedia.org",
        "https://wikipedia.org",
    ]))
    .with_url("https://en.wikipedia.org/wiki/Material_Design");

    let status = Signal::new(String::from(tr("No event yet.")));
    let listener_status = status;
    view.on_event(move |_, event| match event {
        WebViewEvent::NavigationBlocked { url, reason } => listener_status.set(if is_pt() {
            format!("Navegação bloqueada: {url} ({})", reason.code())
        } else {
            format!("Navigation blocked: {url} ({})", reason.code())
        }),
        WebViewEvent::Error(error) => listener_status.set(if is_pt() {
            format!("Erro: {error}")
        } else {
            format!("Error: {error}")
        }),
        _ => {}
    });

    col.add_child(Md3Text::new(tr(
        "Embedded content: only *.wikipedia.org is allowed. Links to other sites are blocked.",
    )));
    col.add_child(section(
        tr("Embedded content"),
        "",
        Md3WebView::new(view.clone()).with_height(CssValue::Dp(360.0)),
    ));

    let mut row = crate::demos::common::wrap_row(8.0);
    let back = view.clone();
    row.add_child(
        Md3Button::new(tr("Back"), ButtonVariant::Outlined).with_on_click(move || back.go_back()),
    );
    let forward = view.clone();
    row.add_child(
        Md3Button::new(tr("Forward"), ButtonVariant::Outlined)
            .with_on_click(move || forward.go_forward()),
    );
    let reload = view.clone();
    row.add_child(
        Md3Button::new(tr("Reload"), ButtonVariant::Filled).with_on_click(move || reload.reload()),
    );
    let window_status = status;
    row.add_child(
        Md3Button::new(tr("Open in its own window"), ButtonVariant::Text).with_on_click(
            move || {
                let window = WebView::new(WebViewPolicy::default())
                    .with_url("https://example.com")
                    .with_window_title("Iron WebView");
                WINDOWS.with(|w| w.borrow_mut().push(window.clone()));
                if let Err(error) = window.open_window(900, 640) {
                    window_status.set(if is_pt() {
                        format!("Janela não abriu: {error}")
                    } else {
                        format!("The window did not open: {error}")
                    });
                }
            },
        ),
    );
    col.add_child(section(tr("Controls"), "", row));

    let mut state = FlexContainer::col();
    state.add_child(Md3Text::from_signal(view.title()));
    state.add_child(Md3Text::from_signal(view.url()));
    state.add_child(Md3Text::from_signal(status));
    col.add_child(section(tr("Title, URL and status"), "", state));
    col.add_child(Md3Text::new(tr(
        "Limits: the page is a native child window, drawn above the canvas. \
         It hides while a menu or dialog is open. \
         On Linux it uses WebKitGTK: embedded on X11, its own window on Wayland. \
         On macOS it uses WKWebView, embedded in the window.",
    )));
    Box::new(col)
}
