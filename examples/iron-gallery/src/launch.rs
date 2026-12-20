//! Window and root setup shared by the desktop binary (`src/desktop.rs`)
//! and the browser entry (`platform::web`): the two only differ in how they read
//! options (command line or query string) and in their probes.

pub use crate::demos::platforms::system_effects::{material_named, saved_material};
use crate::GalleryApp;
use iron_engine_ui::core::telemetry::TelemetryRecorder;
use iron_engine_ui::window::{GraphicsApi, WinitApp};

/// Title of the gallery window (title bar, taskbar, browser tab).
pub const WINDOW_TITLE: &str = "Iron Gallery · Material Design 3 Showcase";
/// Initial window size, in logical pixels.
pub const WINDOW_SIZE: (u32, u32) = (1280, 800);

/// The gallery window with its title and size.
pub fn window() -> WinitApp {
    // The 3D, video and canvas pages draw on the window's own wgpu device.
    WinitApp::new(WINDOW_TITLE, WINDOW_SIZE.0, WINDOW_SIZE.1).with_graphics_api(GraphicsApi::Wgpu)
}

/// The gallery root wired to `app` (metrics, theme, direction and locale
/// controls post to its host), opened on `page` when given, and the window
/// observing embedded WebViews after every frame.
pub fn shell(app: WinitApp, page: Option<&str>) -> Result<(WinitApp, GalleryApp), String> {
    let mut root = GalleryApp::new().with_metrics_controls(app.main_handle());
    if let Some(id) = page {
        root = root.with_initial_page(id)?;
    }
    let app = app
        .with_frame_observer(iron_engine_ui::webview::frame_observer())
        // Atlas counters and tile damage of the rendering page.
        .with_render_diagnostics(crate::demos::foundations::render_diagnostics::diagnostics());
    Ok((app, root))
}

/// The gallery's own URL scheme. Its links go to the
/// router (`iron-gallery://<route path>`, and the old
/// `iron-gallery://page/<id>` through `routes::link_aliases`).
pub const URL_SCHEME: &str = "iron-gallery";
/// Name of the channel between runs of the gallery (one per user).
pub const INSTANCE_ID: &str = "iron-gallery";

/// Records the run in `telemetry`, on the window and on the gallery.
pub fn with_telemetry(
    app: WinitApp,
    root: GalleryApp,
    telemetry: &TelemetryRecorder,
) -> (WinitApp, GalleryApp) {
    (
        app.with_telemetry(telemetry.clone()),
        root.with_telemetry(telemetry.clone()),
    )
}

/// Flag of the helper mode that prints the catalog and exits.
pub const LIST_PAGES_FLAG: &str = "--list-pages";

/// The catalog as text, one page per line: id, category and title,
/// separated by tabs. What `iron-gallery --list-pages` prints, without
/// building the UI (scripts use the ids with `--page=`).
pub fn page_list() -> String {
    let mut out = String::new();
    for page in crate::catalog::get_catalog() {
        out.push_str(page.id);
        out.push('\t');
        out.push_str(page.category);
        out.push('\t');
        out.push_str(page.title);
        out.push('\n');
    }
    out
}

/// Whether the command line carries a gallery link (`iron-gallery:`
/// URL): a destination of its own, like `--page=`, so the saved navigation
/// is not restored. Undeclared schemes do not count (the host refuses them).
pub fn has_link_argument(args: impl IntoIterator<Item = String>) -> bool {
    let Ok(schemes) = iron_engine_ui::platform::incoming_url::UrlSchemes::new([URL_SCHEME]) else {
        return false;
    };
    iron_engine_ui::platform::incoming_url::url_arguments(args)
        .iter()
        .any(|text| {
            iron_engine_ui::platform::incoming_url::accept_incoming_url(text, &schemes).is_ok()
        })
}

/// A link the gallery received (on start, or handed over by a
/// later run) goes to the router, with its aliases and guards. `false` when
/// no route reads it or the router refused it.
pub fn open_link(router: &iron_router::ui::Router<crate::routes::GalleryRoute>, url: &str) -> bool {
    matches!(
        router.open_url(url),
        Ok(iron_router::NavOutcome::Changed(_)
            | iron_router::NavOutcome::Unchanged
            | iron_router::NavOutcome::Pending(_))
    )
}

#[cfg(test)]
mod link_tests {
    use super::*;
    use crate::routes::{GalleryRoute, PageId};
    use crate::template::PageTab;

    fn page(id: &str, tab: PageTab) -> Option<GalleryRoute> {
        PageId::find(id).map(|id| GalleryRoute::page(id, tab))
    }

    #[test]
    fn links_open_through_the_router() {
        let router = crate::routes::router();
        assert!(open_link(&router, "iron-gallery://page/menus"));
        assert_eq!(router.current(), page("menus", PageTab::Example));
        assert!(open_link(&router, "iron-gallery://PAGE/tabs/"));
        assert_eq!(router.current(), page("tabs", PageTab::Example));
        assert!(open_link(&router, "iron-gallery://page/home"));
        assert_eq!(router.current(), Some(GalleryRoute::Home));
        // The routes' own paths after the scheme, query included.
        assert!(open_link(&router, "iron-gallery://inputs?tab=code"));
        assert_eq!(router.current(), page("inputs", PageTab::Code));
        assert!(open_link(
            &router,
            "iron-gallery://page/buttons?tab=related"
        ));
        assert_eq!(router.current(), page("buttons", PageTab::Related));
        assert!(open_link(&router, "iron-gallery://"));
        assert_eq!(router.current(), Some(GalleryRoute::Home));
        for bad in [
            "iron-gallery://page/does-not-exist",
            "iron-gallery://page",
            "iron-gallery://page/a/b",
            "iron-gallery://does-not-exist",
        ] {
            assert!(!open_link(&router, bad), "{bad}");
        }
        assert_eq!(router.current(), Some(GalleryRoute::Home));
        assert_eq!(URL_SCHEME, "iron-gallery");
    }

    #[test]
    fn a_link_on_the_command_line_is_an_explicit_destination() {
        let args = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(has_link_argument(args(&["iron-gallery://page/menus"])));
        assert!(has_link_argument(args(&["--mcp-http", "iron-gallery://"])));
        assert!(!has_link_argument(args(&["--page=menus", "--mcp-http"])));
        assert!(!has_link_argument(args(&["https://example.com/menus"])));
        assert!(!has_link_argument(args(&[])));
    }
}
