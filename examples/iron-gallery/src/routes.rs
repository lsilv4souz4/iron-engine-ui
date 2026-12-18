//! The gallery's routes, for the iron-router. The router owns the
//! history, the tabs of the rail and the URL; the gallery only says which
//! routes exist and which screen each shows.
//!
//! * `/` is Home; `/<id>` a catalog page, with the page tab in the query
//!   (`/inputs?tab=code`), so going back restores it.
//! * Each section of the rail (and Home) is a tab of the router with its
//!   own stack: a section opens on the last page it showed.
//! * `/home` keeps the old id of Home working (`--page=home`,
//!   `?page=home`, `iron-gallery://page/home` and the MCP scripts).
//! * `/help/<article>` is a web page route (`#[web]`): an article
//!   of the reference the WebView page already shows. Embedded in the
//!   shell on the desktop, handed to the browser on the web.

use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::template::PageTab;
use iron_router::ui::Router;
use iron_router::{LinkAliases, Navigator};

/// The router's tabs: Home and one per section, the destinations of the
/// rail and of the bottom bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RailTab {
    /// Home.
    Home,
    /// A section of the catalog.
    Section(GallerySection),
}

impl RailTab {
    /// Position on the rail (Home first).
    pub fn index(self) -> usize {
        match self {
            RailTab::Home => 0,
            RailTab::Section(section) => {
                1 + GallerySection::ALL
                    .iter()
                    .position(|s| *s == section)
                    .unwrap_or(0)
            }
        }
    }
    /// The tab at a position of the rail.
    pub fn at(index: usize) -> Option<Self> {
        match index {
            0 => Some(RailTab::Home),
            n => GallerySection::ALL
                .get(n - 1)
                .map(|section| RailTab::Section(*section)),
        }
    }
}

/// A catalog page, checked against the catalog when read from a URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageId {
    id: &'static str,
    section: GallerySection,
}

impl PageId {
    /// The page with this id, if the catalog has it.
    pub fn find(id: &str) -> Option<Self> {
        crate::registry::PAGES
            .iter()
            .find(|page| page.id == id)
            .map(|page| Self {
                id: page.id,
                section: page.section,
            })
    }
    /// The catalog id.
    pub fn id(self) -> &'static str {
        self.id
    }
    /// The section the page belongs to.
    pub fn section(self) -> GallerySection {
        self.section
    }
}

impl std::str::FromStr for PageId {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {
        Self::find(text).ok_or(())
    }
}

impl std::fmt::Display for PageId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.id)
    }
}

impl PageTab {
    /// The word of the tab in the URL (`?tab=code`).
    pub fn slug(self) -> &'static str {
        match self {
            PageTab::Example => "example",
            PageTab::Playground => "playground",
            PageTab::Code => "code",
            PageTab::Accessibility => "a11y",
            PageTab::Related => "related",
        }
    }
}

impl std::str::FromStr for PageTab {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {
        [
            PageTab::Example,
            PageTab::Playground,
            PageTab::Code,
            PageTab::Accessibility,
            PageTab::Related,
        ]
        .into_iter()
        .find(|tab| tab.slug() == text)
        .ok_or(())
    }
}

impl std::fmt::Display for PageTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.slug())
    }
}

iron_router::from_str_param!(PageId, PageTab);

iron_router::routes! {
    #[tabs(RailTab)]
    /// The routes of the gallery.
    pub enum GalleryRoute {
        /// Home.
        #[shell(RailTab::Home)]
        #[route("/")]
        Home,
        /// The old id of Home; a link to it opens Home.
        #[route("/home")]
        HomeLink,
        /// A catalog page and its tab (`None` is Example).
        #[shell(RailTab::Section(id.section()))]
        #[route("/:id?:tab")]
        Page { id: PageId, tab: Option<PageTab> },
        /// A page of the reference, on the web (`#[web]`), in the
        /// stack of Components, after the WebView page.
        #[shell(RailTab::Section(GallerySection::Components))]
        #[web("/help/:article")]
        Help { article: String },
    }
}

/// The article the help route opens from the palette.
pub const HELP_ARTICLE: &str = "Material_Design";

/// Where the help pages live, and the origins they may show (the
/// WebView page's): an article of the English Wikipedia.
pub const HELP_BASE: &str = "https://en.wikipedia.org/wiki";

/// How the gallery opens its web page routes: the platform's
/// policy (embedded on the desktop, the browser on the web), pages under
/// [`HELP_BASE`], Wikipedia's origins, and the gallery's own links
/// (`iron-gallery://inputs`) taken back as routes.
pub fn web_pages() -> iron_router::ui::WebPages<GalleryRoute> {
    use iron_engine_ui::webview::WebViewPolicy;
    iron_router::ui::WebPages::new(|route: &GalleryRoute| {
        // The article as the route wrote it (percent-encoded).
        let url = iron_router::Routable::to_url(route);
        let article = url.strip_prefix("/help").unwrap_or(&url);
        format!("{HELP_BASE}{article}")
    })
    .with_origins(WebViewPolicy::allow_only([
        "https://*.wikipedia.org",
        "https://wikipedia.org",
    ]))
    .with_app_scheme("iron-gallery")
    .with_page_height(iron_engine_ui::css::values::CssValue::Dp(560.0))
}

impl GalleryRoute {
    /// Page `id` on `tab` (Example leaves the query empty).
    pub fn page(id: PageId, tab: PageTab) -> Self {
        GalleryRoute::Page {
            id,
            tab: (tab != PageTab::Example).then_some(tab),
        }
    }
    /// The catalog page shown, if any.
    pub fn page_id(&self) -> Option<PageId> {
        match self {
            GalleryRoute::Page { id, .. } => Some(*id),
            GalleryRoute::Home | GalleryRoute::HomeLink | GalleryRoute::Help { .. } => None,
        }
    }
    /// The page tab (Example outside the pages).
    pub fn tab(&self) -> PageTab {
        match self {
            GalleryRoute::Page { tab: Some(tab), .. } => *tab,
            _ => PageTab::Example,
        }
    }
}

/// Past places kept for "back" (the history limit).
const HISTORY_LIMIT: usize = 64;

/// The old shape of the gallery's links, declared once:
/// `iron-gallery://page/<id>` opens `/<id>` (its query, such as `?tab=code`,
/// goes along). Every route also opens by its own path after the scheme
/// (`iron-gallery://inputs?tab=code`, `iron-gallery://` for Home).
pub fn link_aliases() -> Result<LinkAliases, iron_router::TableError> {
    LinkAliases::new().alias("/page/:id", "/:id")
}

/// The gallery's navigator: it starts on Home; a section opens on its
/// first page; `/home` opens Home; old links open through
/// [`link_aliases`].
pub fn navigator() -> Navigator<GalleryRoute, ()> {
    let builder = Navigator::builder(GalleryRoute::Home, ());
    let builder = match link_aliases() {
        Ok(aliases) => builder.link_aliases(aliases),
        Err(_) => builder,
    };
    builder
        .tab_root(|tab| match tab {
            RailTab::Home => Some(GalleryRoute::Home),
            RailTab::Section(section) => PageId::find(section.first_page())
                .map(|id| GalleryRoute::page(id, PageTab::Example)),
        })
        .stack_for(|route| match route {
            GalleryRoute::HomeLink => vec![GalleryRoute::Home],
            // A link to the help opens it over the WebView page.
            GalleryRoute::Help { .. } => PageId::find("webview")
                .map(|id| vec![GalleryRoute::page(id, PageTab::Example), route.clone()])
                .unwrap_or_default(),
            _ => Vec::new(),
        })
        .timeline_limit(HISTORY_LIMIT)
        .build()
}

/// The router of the main window. It opens pages in windows of
/// their own, each with a navigator built like this one (the gallery has
/// no guard context to share).
pub fn router() -> Router<GalleryRoute> {
    Router::new(navigator())
        .with_windows(|()| navigator())
        .with_web_pages(web_pages())
}

/// Query parameters of the web page itself, not of a route: they
/// stay in every address the router writes (so a reload keeps them).
pub const PAGE_PARAMETERS: &[&str] = &[
    "mcp",
    "mcp-confirm",
    "flat-damage",
    "a11y",
    "router",
    "router-base",
];

/// How the gallery lives in the browser address `location` (path,
/// query and fragment of the page). `?router=hash` puts the route in the
/// fragment (static hosting), `?router-base=/x` serves it under a sub path;
/// both are only for trying those formats, an app sets them in code. The
/// old `?page=<id>` opens its page when the address names no route of its
/// own, and the router then rewrites the address in its format.
pub fn browser_routing(
    location: &str,
    page_base: Option<&str>,
) -> iron_router::web::BrowserRouting<GalleryRoute> {
    let (urls, page) = web_address(location, page_base);
    let routing = iron_router::web::BrowserRouting::new(urls).with_title(page_title);
    match page {
        Some(url) => routing.with_initial_url(url),
        None => routing,
    }
}

/// Whether the address `location` names a place of its own (a
/// route other than Home, even one that does not exist, or an old
/// `?page=`): then it wins over the navigation saved by the last visit.
pub fn address_names_a_place(location: &str, page_base: Option<&str>) -> bool {
    let (urls, page) = web_address(location, page_base);
    page.is_some()
        || urls
            .route_url(location)
            .is_some_and(|url| url.split('?').next() != Some("/"))
}

/// The address format of `location` and the route of an old `?page=`.
/// `page_base` is the base path the page declares (a copy published under a
/// subfolder); `?router-base=` in the address wins over it.
fn web_address(
    location: &str,
    page_base: Option<&str>,
) -> (iron_router::web::WebUrls, Option<String>) {
    use iron_router::web::WebUrls;
    let query = location
        .split('#')
        .next()
        .and_then(|address| address.split_once('?'))
        .map_or("", |(_, query)| query);
    let pairs = iron_engine_ui::platform::uri::form_decode(query);
    let get = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    let urls = if get("router") == Some("hash") {
        WebUrls::hash()
    } else {
        WebUrls::path()
    };
    let urls = match get("router-base").or(page_base) {
        Some(base) => urls.with_base(base),
        None => urls,
    }
    .with_page_parameters(PAGE_PARAMETERS);
    let at_root = urls
        .route_url(location)
        .is_some_and(|url| url.split('?').next() == Some("/"));
    let page = get("page").filter(|_| at_root).map(url_of);
    (urls, page)
}

/// The page title of a route, for the browser tab and its history
/// menu: the catalog title of the page, or the gallery's for Home.
pub fn page_title(route: &GalleryRoute) -> String {
    let page = route
        .page_id()
        .and_then(|id| crate::registry::PAGES.iter().find(|p| p.id == id.id()));
    match (page, route) {
        (Some(page), _) => format!("{} · Iron Gallery", tr(page.title)),
        (None, GalleryRoute::Help { .. }) => format!("{} · Iron Gallery", tr("Help")),
        (None, _) => crate::launch::WINDOW_TITLE.to_owned(),
    }
}

/// The URL of a catalog id or of `home` (relative: the router reads it).
pub fn url_of(id: &str) -> String {
    if id == crate::app::HOME_PAGE {
        "/".to_owned()
    } else {
        format!("/{id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_router::Routable;

    #[test]
    fn every_page_and_tab_round_trips_and_old_ids_still_open() -> Result<(), String> {
        for page in crate::registry::PAGES {
            let id = PageId::find(page.id).ok_or(page.id)?;
            for tab in [PageTab::Example, PageTab::Code, PageTab::Related] {
                let route = GalleryRoute::page(id, tab);
                let url = route.to_url();
                assert_eq!(
                    GalleryRoute::parse_url(&url).map_err(|e| e.to_string())?,
                    route
                );
                assert_eq!(route.shell(), Some(RailTab::Section(page.section)));
            }
        }
        assert_eq!(GalleryRoute::Home.to_url(), "/");
        assert_eq!(
            GalleryRoute::page(PageId::find("inputs").ok_or("inputs")?, PageTab::Code).to_url(),
            "/inputs?tab=code"
        );
        assert!(GalleryRoute::parse_url("/does-not-exist").is_err());
        let mut nav = navigator();
        for (old, expected) in [
            ("home", GalleryRoute::Home),
            (
                "inputs",
                GalleryRoute::page(PageId::find("inputs").ok_or("inputs")?, PageTab::Example),
            ),
        ] {
            nav.open_url(old).map_err(|e| e.to_string())?;
            assert_eq!(nav.current(), Some(&expected), "{old}");
        }
        assert!(nav.open_url("/home?x=1").is_ok());
        Ok(())
    }

    /// What the gallery reads from a browser address.
    #[test]
    fn the_browser_address_says_where_to_open() {
        assert!(!address_names_a_place("/?mcp=1", None));
        assert!(!address_names_a_place("/?router=hash#/", None));
        assert!(address_names_a_place("/inputs?mcp=1", None));
        assert!(
            address_names_a_place("/does-not-exist", None),
            "the user's own address"
        );
        assert!(address_names_a_place("/?page=menus&mcp=1", None));
        assert!(address_names_a_place("/?router=hash#/menus", None));
        assert!(address_names_a_place("/sub/menus?router-base=/sub", None));
        assert!(!address_names_a_place("/sub/?router-base=/sub", None));
        // The base the page declares works like `?router-base=`.
        assert!(address_names_a_place("/sub/menus", Some("/sub")));
        assert!(!address_names_a_place("/sub/", Some("/sub")));
        assert!(address_names_a_place(
            "/sub/menus?router-base=/sub",
            Some("/other")
        ));
    }

    /// The help is a web page route, over the WebView page; it
    /// opens embedded or through the browser, never as a catalog page.
    #[test]
    fn the_help_is_a_web_page_route() -> Result<(), String> {
        use iron_router::WebPolicy;
        let help = GalleryRoute::Help {
            article: HELP_ARTICLE.to_owned(),
        };
        assert!(help.web());
        assert_eq!(help.to_url(), "/help/Material_Design");
        assert_eq!(
            GalleryRoute::parse_url("/help/Material_Design").map_err(|e| e.to_string())?,
            help
        );
        let pages = web_pages();
        let (_, url) = pages.target(&help).ok_or("a web route")?;
        assert_eq!(url, "https://en.wikipedia.org/wiki/Material_Design");
        for policy in [WebPolicy::Embedded, WebPolicy::BrowserNavigate] {
            assert_eq!(
                web_pages().with_policy(policy).target(&help).map(|t| t.0),
                Some(policy)
            );
        }
        let webview = PageId::find("webview").ok_or("webview")?;
        assert_eq!(
            navigator().stack_for(&help),
            [GalleryRoute::page(webview, PageTab::Example), help.clone()]
        );
        assert_eq!(page_title(&help), "Help · Iron Gallery");
        assert_eq!(help.page_id(), None);
        Ok(())
    }

    /// The browser tab says which page is open.
    #[test]
    fn each_route_has_its_page_title() -> Result<(), String> {
        let inputs = PageId::find("inputs").ok_or("inputs")?;
        assert_eq!(page_title(&GalleryRoute::Home), crate::launch::WINDOW_TITLE);
        assert_eq!(
            page_title(&GalleryRoute::page(inputs, PageTab::Code)),
            "Text fields · Iron Gallery"
        );
        Ok(())
    }
}
