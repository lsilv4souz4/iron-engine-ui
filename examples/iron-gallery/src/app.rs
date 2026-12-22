//! Gallery shell: top app bar with search, theme and settings; navigation
//! rail plus a collapsible drawer of category accordions; a home page and one
//! page per catalog entry with Example / Code / Accessibility tabs.
//! Everything is built from the public widgets of the library; the shell is
//! rebuilt when the route or a screen signal changes and keeps the identity
//! of its chrome through stable ids.
//!
//! The routes, the history, the tabs of the rail and the URL belong to the
//! iron-router (`crate::routes`). The router's view shows one screen per entry
//! ([`PageSlot`]), keeps the hidden ones alive with their demos, and animates
//! them in by cause; the gallery only fills the screen shown.
use crate::demos::platforms::system_effects::content_under_bars;
use crate::i18n::{is_pt, tr};
use crate::{
    catalog::{
        category_blurb, category_icon, get_catalog, ordered_categories, search_synonyms,
        CatalogItem, GallerySection, MOST_USED, RECENT_PAGES,
    },
    presentation::Label,
    routes::{self, GalleryRoute, PageId, RailTab},
    template::{self, muted, text, PageTab},
};
use iron_engine_ui::design::presets::ThemePreset;
use iron_engine_ui::design::MotionPolicy;
use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::motion::{MotionController, SpringPreset};
use iron_engine_ui::prelude::{
    batch, keyed, restore_named_on_rebuild, snapshot_named, untrack, Affine2, Md3FailureBoundary,
    Md3InlineAlert, Md3Transform, Owner, Severity, Signal, TransformPose, TypeRole, UiDensity,
    Watch,
};
use iron_engine_ui::{
    core::accessibility::{announce, AccessibleLive},
    core::anchored::{AnchorAlign, AnchorSide},
    core::dirty::Dirty,
    core::keyboard::{KeyChord, KeyCode},
    core::widget::{EventResponse, FlexContainer, WidgetId},
    core::{ThemeManager, Widget},
    css::flexbox::{FlexDivStyle, LayoutPosition},
    css::values::{CssContext, CssValue},
    js::events::DomEvent,
    layout::{LayoutEngine, LayoutRect},
    render::instance::GpuPrimitiveInstance,
    widgets::{
        AccordionItem, BreadcrumbItem, ButtonVariant, CardVariant, Command, CommandRegistry,
        IconButtonVariant, ListItem, ListLeading, ListSelection, Md3Accordion, Md3Breadcrumb,
        Md3Button, Md3Card, Md3CommandPalette, Md3Icon, Md3IconButton, Md3List, Md3NavigationBar,
        Md3NavigationRail, Md3Popover, Md3ScrollView, Md3SegmentedButton, Md3Select,
        Md3SelectableTile, Md3Snackbar, Md3Tabs, Md3TextField, ModalController, NavDestination,
        PopoverController, ScrollState, SegmentedButtonMode, SegmentedButtonSegment, TabItem,
        TabsVariant, TrailingAction,
    },
};
use iron_router::ui::{Router, RouterView};
use iron_router::Routable;
use md3_icons::Md3IconPaths;
use std::collections::HashMap;

/// Viewports narrower than this show one pane at a time (MD3 list-detail
/// layout): the page list replaces the page while it is open. It is where
/// the Material 3 "expanded" window class starts.
pub const NARROW_VIEWPORT_DP: f32 = 840.0;
/// Viewports narrower than this are phones (MD3 "compact"): the sections move
/// from the rail to a navigation bar at the bottom.
pub const COMPACT_VIEWPORT_DP: f32 = 600.0;
/// Width of the navigation drawer.
const DRAWER_WIDTH_DP: f32 = 300.0;
/// Widest column a page uses; wider windows center it.
const CONTENT_MAX_WIDTH_DP: f32 = 1120.0;
/// Telemetry id of the home page.
pub const HOME_PAGE: &str = "home";

/// The route `section` shows when opened (its stack's top, or its
/// first page).
fn section_top(router: &Router<GalleryRoute>, section: GallerySection) -> Option<GalleryRoute> {
    let tab = RailTab::Section(section);
    router
        .read(|nav| {
            nav.state()
                .stacks()
                .iter()
                .find(|stack| stack.tab() == Some(tab))
                .and_then(|stack| stack.top())
                .map(|entry| entry.route().clone())
                .or_else(|| nav.tab_root_of(tab))
        })
        .flatten()
}
/// Distance of the confirmations from the bottom of the window, clear of
/// the navigation bar of a phone.
const SNACKBAR_BOTTOM_DP: f32 = 96.0;
/// Scale a page or tab panel starts from when it enters.
const ENTRY_SCALE: f32 = 0.98;
/// How far the drawer travels when it appears.
const DRAWER_SLIDE_DP: f32 = 32.0;
/// Screens of the router kept alive while hidden (the last page of
/// each other section and of Home, and the page under the one shown);
/// older ones are built again when they show.
const KEEP_HIDDEN: usize = 4;
/// Key and version of the navigation in the saved state.
pub const SAVED_NAVIGATION_KEY: &str = "iron-gallery/navigation";
/// Bumped when the routes change shape (an old text is then ignored).
pub const SAVED_NAVIGATION_VERSION: u32 = 1;
/// Text scales of the settings popover, in order.
const TEXT_SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];
/// "Motion" choices of the settings popover, in order: label and the theme
/// policy it posts. "Normal" wins over the system's request. The label goes
/// through `tr` where it reaches the UI.
const MOTION_POLICIES: [(&str, MotionPolicy); 3] = [
    ("Follow system", MotionPolicy::FollowSystem),
    ("Normal", MotionPolicy::Full),
    ("Reduced", MotionPolicy::Reduced),
];
/// Theme policy of a "Motion" index (the first one for an index out of range).
fn motion_policy_at(index: usize) -> MotionPolicy {
    MOTION_POLICIES
        .get(index)
        .map_or(MotionPolicy::FollowSystem, |(_, policy)| *policy)
}

/// Gives a rebuilt button the identity of its previous incarnation, so
/// keyboard focus and accessibility survive navigation.
fn with_stable_id(mut button: Md3Button, id: WidgetId) -> Md3Button {
    button.id = id;
    button
}

/// The router's view of the gallery.
type GalleryView = RouterView<GalleryRoute>;

/// Screen state as graph signals: `Copy` handles that click
/// callbacks write directly, and the router, which owns the
/// route. The app rebuilds when a `Watch` over the route and these signals
/// reports a change; the preference signals are read untracked (they
/// change the host theme, not the tree).
#[derive(Debug, Clone, Copy)]
struct Nav {
    /// Routes, history and the tabs of the rail.
    router: Signal<Router<GalleryRoute>>,
    /// Bumped by "Restore demo": an event, not a dirty flag.
    restore: Signal<u32>,
    /// Text of the drawer filter.
    filter: Signal<String>,
    /// Platform filter of the Plataformas page (index into `platforms::FILTERS`).
    platform: Signal<usize>,
    /// Drawer shown? `None` follows the viewport (open when wide).
    drawer: Signal<Option<bool>>,
    /// Open accordion groups of each section's drawer (untracked: the
    /// accordion writes them back itself).
    expanded: [Signal<Vec<bool>>; 3],
    /// A catalog page is shown (the page commands of the palette need one).
    on_page: Signal<bool>,
    /// "Mais ajustes" of the settings popover is open.
    more_settings: Signal<Vec<bool>>,
    /// The host reduced motion in the tree (its last
    /// `set_reduced_motion`): with the system asking and "Seguir o sistema"
    /// chosen, the Animations pages say so and offer to turn motion on.
    host_reduced: Signal<bool>,
    prefs: Prefs,
}
/// Settings popover state (indices into the segmented buttons). Untracked.
#[derive(Debug, Clone, Copy)]
struct Prefs {
    text_scale: Signal<usize>,
    density: Signal<usize>,
    contrast: Signal<usize>,
    font: Signal<usize>,
    /// Motion policy: 0 follows the system, 1 normal (wins over the
    /// system's request), 2 reduced. See `MOTION_POLICIES`.
    motion: Signal<usize>,
    dark: Signal<bool>,
    /// Theme preset picked in the popover: 0 keeps the current theme, `n`
    /// is `ThemePreset::all()[n - 1]`.
    preset: Signal<usize>,
    /// 0 left-to-right, 1 right-to-left.
    direction: Signal<usize>,
    /// 0 opaque navigation layer, 1 glass.
    glass: Signal<usize>,
    /// Index into [`LOCALES`].
    locale: Signal<usize>,
}
/// Locale overrides of the settings popover: label and BCP 47 tag.
const LOCALES: [(&str, &str); 2] = [("English", "en-US"), ("Português", "pt-BR")];
/// The route and the screen signals at one instant.
#[derive(Debug, Clone)]
struct NavSnapshot {
    route: GalleryRoute,
    restore: u32,
    filter: String,
    drawer: Option<bool>,
    platform: usize,
}
impl NavSnapshot {
    /// Where the rail is: Home or a section.
    fn location(&self) -> RailTab {
        self.route.shell().unwrap_or(RailTab::Home)
    }
    /// The section shown, if any.
    fn section(&self) -> Option<GallerySection> {
        self.route.page_id().map(PageId::section)
    }
    /// Catalog page shown, or `None` on the home page.
    fn page(&self) -> Option<&'static str> {
        self.route.page_id().map(PageId::id)
    }
    /// Tab of the page shown.
    fn tab(&self) -> PageTab {
        self.route.tab()
    }
    fn telemetry_page(&self) -> &'static str {
        self.page().unwrap_or(HOME_PAGE)
    }
}
impl Nav {
    fn new(router: Router<GalleryRoute>) -> Self {
        Self {
            router: Signal::new(router),
            restore: Signal::new(0),
            filter: Signal::new(String::new()),
            platform: Signal::new(0),
            drawer: Signal::new(None),
            expanded: [
                Signal::new(vec![true; 16]),
                Signal::new(vec![true; 16]),
                Signal::new(vec![true; 16]),
            ],
            on_page: Signal::new(false),
            more_settings: Signal::new(vec![false]),
            host_reduced: Signal::new(false),
            prefs: Prefs {
                text_scale: Signal::new(0),
                density: Signal::new(1),
                contrast: Signal::new(0),
                font: Signal::new(0),
                // Starts following the system, like the host's theme does.
                motion: Signal::new(0),
                dark: Signal::new(false),
                preset: Signal::new(0),
                direction: Signal::new(0),
                glass: Signal::new(0),
                locale: Signal::new(0),
            },
        }
    }
    /// The router (a clone of the shared handle).
    fn router(&self) -> Option<Router<GalleryRoute>> {
        self.router.try_get_untracked()
    }
    /// The route shown (tracked through the router).
    fn route(&self) -> GalleryRoute {
        self.router()
            .and_then(|router| router.current())
            .unwrap_or(GalleryRoute::Home)
    }
    /// Reads every tracked signal, so a `Watch` over this closure follows them.
    fn read_all(&self) {
        let _ = (
            self.router().map(|router| router.version()),
            self.restore.try_get(),
            self.filter.try_get(),
            self.drawer.get(),
            self.platform.try_get(),
            self.host_reduced.try_get(),
        );
    }
    fn snapshot(&self) -> NavSnapshot {
        untrack(|| NavSnapshot {
            route: self.route(),
            restore: self.restore.try_get().unwrap_or(0),
            filter: self.filter.try_get().unwrap_or_default(),
            drawer: self.drawer.get(),
            platform: self.platform.try_get().unwrap_or(0),
        })
    }
    fn can_go_back(&self) -> bool {
        untrack(|| {
            self.router()
                .is_some_and(|router| router.can_history_back())
        })
    }
    fn go_back(&self) -> bool {
        self.router()
            .is_some_and(|router| changed(&router.history_back()))
    }
    fn go_forward(&self) -> bool {
        self.router()
            .is_some_and(|router| changed(&router.history_forward()))
    }
    /// Opens catalog page `id` on its section, keeping the page tab (a tab
    /// the page lacks falls back to Exemplo when the page is built).
    fn select(&self, id: &str) {
        let (Some(router), Some(page)) = (self.router(), PageId::find(id)) else {
            return;
        };
        let tab = untrack(|| self.route().tab());
        router.navigate(GalleryRoute::page(page, tab));
    }
    /// The help, a web page route: embedded on the desktop, through
    /// the browser on the web.
    fn open_help(&self) {
        if let Some(router) = self.router() {
            router.navigate(GalleryRoute::Help {
                article: routes::HELP_ARTICLE.to_owned(),
            });
        }
    }
    /// Opens `section` on the page it showed last.
    fn open_section(&self, section: GallerySection) {
        if let Some(router) = self.router() {
            router.switch_tab(RailTab::Section(section));
        }
    }
    fn go_home(&self) {
        if let Some(router) = self.router() {
            router.switch_tab(RailTab::Home);
        }
    }
    /// Shows tab `tab` of the page shown: the same entry, a new query.
    fn set_tab(&self, tab: PageTab) {
        let route = untrack(|| self.route());
        if let (Some(router), Some(page)) = (self.router(), route.page_id()) {
            router.update(GalleryRoute::page(page, tab));
        }
    }
    /// Shows the drawer with only `category` open: the breadcrumb's category.
    fn reveal_category(&self, section: GallerySection, category: &str) {
        let categories = ordered_categories(&get_catalog(), section);
        let open = categories.iter().map(|c| *c == category).collect();
        let index = GallerySection::ALL
            .iter()
            .position(|x| *x == section)
            .unwrap_or(0);
        if let Some(expanded) = self.expanded.get(index) {
            expanded.set(open);
        }
        batch(|| {
            self.filter.set(String::new());
            self.drawer.set(Some(true));
        });
    }
    /// "Restore demo": a new instance of the demo, confirmed.
    fn restore_demo(&self) {
        if untrack(|| self.route()).page_id().is_some() {
            self.restore.update(|n| *n += 1);
            template::notify(tr("Demo restored"));
        }
    }
}
/// Whether a navigation request changed the screen.
fn changed(outcome: &iron_router::NavOutcome<GalleryRoute>) -> bool {
    matches!(outcome, iron_router::NavOutcome::Changed(_))
}
/// Host wakeup notifier, wrapped for `Debug`.
#[derive(Clone)]
struct HostWake(std::sync::Arc<dyn Fn() + Send + Sync>);
impl std::fmt::Debug for HostWake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostWake(..)")
    }
}

/// The screen of one router entry. The gallery fills it with the
/// page of its route when it shows; it holds the page's demo, which lives
/// as long as the entry (in the tree, parked behind another tab, or hidden
/// by the router while another page shows).
#[derive(Debug)]
pub(crate) struct PageSlot {
    inner: FlexContainer,
    /// Page id and widget id of the demo in use (mounted or parked).
    demo: Option<(&'static str, WidgetId)>,
    /// The demo while another tab than Exemplo is shown: it keeps its state.
    parked: Option<Box<dyn Widget>>,
    /// Owner of the page's demo: its signals and effects live in it and are
    /// freed with the entry or by "Restore demo".
    page_owner: Option<Owner>,
    /// Owner of the Playground tab's signals, dropped when the tab changes.
    playground_owner: Option<Owner>,
    /// Page whose template tabs the last fill built (kept across tab changes).
    tabs_page: Option<&'static str>,
    /// Tab of the last fill, to tell when the tab changed.
    shown_tab: Option<PageTab>,
}
impl PageSlot {
    fn new() -> Self {
        let mut inner = FlexContainer::col();
        inner.style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        inner.style.flex_shrink = 0.0;
        Self {
            inner,
            demo: None,
            parked: None,
            page_owner: None,
            playground_owner: None,
            tabs_page: None,
            shown_tab: None,
        }
    }
    fn set_content(&mut self, page: FlexContainer) {
        self.inner.children = vec![Box::new(page)];
        self.inner.mark_dirty(Dirty::ALL);
    }
    /// Releases what the demo left behind once another one replaces it:
    /// leases it (and the failure boundary around it) took with the guardian
    /// under its widget id.
    fn release_demo(&self, next: Option<WidgetId>) {
        if let Some((_, widget)) = self.demo {
            if Some(widget) != next {
                iron_engine_ui::guardian::release_owner(iron_engine_ui::guardian::OwnerId(
                    widget.0,
                ));
            }
        }
    }
}
impl Drop for PageSlot {
    fn drop(&mut self) {
        self.release_demo(None);
    }
}
impl Widget for PageSlot {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    // The slot is its column (same id, layout and paint): it answers
    // for the retained contract with the column's marks. The slot changes the
    // column only through `set_content` (which marks it) and by taking
    // widgets out of it with `take_widget` before that.
    fn dirty_flags(&self) -> Option<&iron_engine_ui::core::dirty::DirtyFlags> {
        self.inner.dirty_flags()
    }
    fn retained_layout(&self) -> bool {
        self.inner.retained_layout()
    }
    fn layout_clean(&self) -> bool {
        self.inner.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        self.inner.tick_idle()
    }
    fn paints_self(&self) -> bool {
        self.inner.paints_self()
    }
    fn retains_paint(&self) -> bool {
        self.inner.retains_paint()
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        self.inner.laid_out(e, c)
    }
    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        self.inner.render(r, clip, t, out);
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.inner.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.inner.children_mut()
    }
    fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
        EventResponse::Ignored
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Some(parked) = &mut self.parked {
            parked.set_wakeup_notifier(wake.clone());
        }
        self.inner.set_wakeup_notifier(wake);
    }
    fn set_reduced_motion(&mut self, reduced: bool) {
        if let Some(parked) = &mut self.parked {
            parked.set_reduced_motion(reduced);
        }
        self.inner.set_reduced_motion(reduced);
    }
}

#[derive(Debug)]
/// The gallery application: shell, router view and widget tree.
pub struct GalleryApp {
    id: WidgetId,
    metrics_sender: Option<iron_engine_ui::core::conductor::MainHandle>,
    nav: Nav,
    /// The router (the same one `nav` reaches from callbacks).
    router: Router<GalleryRoute>,
    /// Owns the navigation signals; dropped with the app.
    _owner: Owner,
    /// Reports a change of the route or of a tracked screen signal.
    watch: Watch,
    restore_seen: u32,
    /// One child: the command palette, whose base is the shell.
    root: FlexContainer,
    registry: CommandRegistry,
    palette: ModalController,
    settings: PopoverController,
    /// Id of the router's view in the tree.
    view_id: Option<WidgetId>,
    /// The page viewport (with the router's view) while the page list
    /// covers it on a narrow window: its screens keep their state.
    parked_viewport: Option<Box<dyn Widget>>,
    /// The router tab of the last rebuild (a new section clears the
    /// drawer filter).
    last_rail_tab: Option<RailTab>,
    /// New content enters with motion. Off in unit tests, whose frames
    /// do not advance time and would stay on the first pose.
    entry_motion: bool,
    /// The shell was built once (the window opens without motion).
    built: bool,
    /// The last rebuild showed the drawer.
    drawer_shown: bool,
    /// Owner of the chrome (app bar, rail, drawer) built by the last rebuild;
    /// replaced on every rebuild so the old chrome frees its reactive nodes.
    chrome_owner: Option<Owner>,
    /// Stable identities of rebuilt chrome, by role.
    ids: HashMap<String, WidgetId>,
    /// Scroll positions of the drawer per section and of each page.
    scroll: HashMap<String, ScrollState>,
    /// The viewport is narrower than [`NARROW_VIEWPORT_DP`]: one pane.
    narrow: bool,
    /// The viewport is narrower than [`COMPACT_VIEWPORT_DP`]: a phone.
    compact: bool,
    /// The gallery fills the screen, under the system bars.
    under_bars: bool,
    /// Dark mode of the theme last painted (the host decides it: system
    /// preference, F2), so the app bar toggle starts and stays in sync.
    host_dark: std::cell::Cell<Option<bool>>,
    /// Host wakeup, used once when the painted theme disagrees with the toggle.
    wake: Option<HostWake>,
    /// The navigation kept across runs (`with_saved_navigation`).
    saved_navigation: Option<iron_engine_ui::core::saved_state::SavedStateEntry>,
    /// `--dev-state` file, rewritten when the page or the theme changes.
    #[cfg(not(target_arch = "wasm32"))]
    dev_state: Option<crate::dev_state::DevStateFile>,
}
impl Default for GalleryApp {
    fn default() -> Self {
        Self::new()
    }
}
impl GalleryApp {
    /// Creates the gallery on Home.
    pub fn new() -> Self {
        Self::with_router(routes::router())
    }

    /// The gallery of a window that `router` navigates (a page
    /// opened in a window of its own has its own router and history).
    pub fn with_router(router: Router<GalleryRoute>) -> Self {
        let owner = Owner::new();
        let nav = owner.run(|| Nav::new(router.clone()));
        let router = nav.router().unwrap_or(router);
        let registry = build_registry(nav);
        let palette = Md3CommandPalette::new(FlexContainer::col(), registry.clone())
            .with_list_height(400.0)
            .with_field_text(tr("Search pages and commands"), tr("Type a component name"));
        let controller = palette.controller().clone();
        let mut root = FlexContainer::col();
        root.style.width = CssValue::Percent(100.0);
        root.style.height = CssValue::Percent(100.0);
        root.add_child(palette);
        // Above sheets and dialogs; its queue outlives every rebuild.
        let mut notices = FlexContainer::col();
        notices.style = notices
            .style
            .with_position(LayoutPosition::Absolute)
            .with_inset(
                CssValue::Auto,
                CssValue::Dp(0.0),
                CssValue::Dp(SNACKBAR_BOTTOM_DP),
                CssValue::Dp(0.0),
            )
            .with_align_items(iron_engine_ui::layout::AlignItems::Center);
        notices.add_child(Md3Snackbar::new(template::notices()).with_overlay(true));
        root.add_child(notices);
        let mut app = Self {
            id: WidgetId::next(),
            metrics_sender: None,
            nav,
            router,
            _owner: owner,
            watch: Watch::new(move || nav.read_all()),
            restore_seen: 0,
            root,
            registry,
            palette: controller,
            settings: PopoverController::new(),
            view_id: None,
            parked_viewport: None,
            last_rail_tab: None,
            entry_motion: !cfg!(test),
            built: false,
            drawer_shown: false,
            chrome_owner: None,
            ids: HashMap::new(),
            scroll: HashMap::new(),
            narrow: false,
            compact: false,
            under_bars: false,
            host_dark: std::cell::Cell::new(None),
            wake: None,
            saved_navigation: None,
            #[cfg(not(target_arch = "wasm32"))]
            dev_state: None,
        };
        app.rebuild();
        app
    }

    /// `--dev-state`: the saved dark mode and preset (an id of
    /// `ThemePreset`) become the settings. The host applies the same values.
    pub fn with_saved_theme(mut self, dark: Option<bool>, preset: Option<&str>) -> Self {
        if let Some(dark) = dark {
            self.nav.prefs.dark.set(dark);
        }
        if let Some(index) =
            preset.and_then(|id| ThemePreset::all().iter().position(|p| p.id == id))
        {
            // Index 0 is the default theme; presets start at 1.
            self.nav.prefs.preset.set(index + 1);
        }
        self.rebuild();
        self
    }

    /// Starts with glass on the navigation layer (`--glass-chrome`): the
    /// settings popover shows it and the host applies it once.
    pub fn with_glass_chrome(self, glass: bool) -> Self {
        if glass {
            self.nav.prefs.glass.set(1);
            Self::post(&self.metrics_sender, |ctx| {
                set_glass_material(ctx, true);
            });
        }
        self
    }

    /// Starts right-to-left and/or with a locale override (`--rtl`,
    /// `--locale=`): the settings popover shows them and the host applies
    /// them once (needs [`Self::with_metrics_controls`] first).
    pub fn with_direction_and_locale(self, rtl: bool, locale: Option<&'static str>) -> Self {
        let prefs = self.nav.prefs;
        let index = locale.and_then(|tag| LOCALES.iter().position(|(_, t)| *t == tag));
        if rtl {
            prefs.direction.set(1);
        }
        if let Some(index) = index {
            prefs.locale.set(index);
        }
        if let Some(tag) = locale {
            crate::i18n::set_portuguese(tag == "pt-BR");
        }
        if rtl || index.is_some() {
            Self::post(&self.metrics_sender, move |ctx| {
                if rtl {
                    ctx.set_text_direction(iron_engine_ui::core::theme::TextDirection::Rtl);
                }
                if let Some(tag) = locale {
                    ctx.set_locale_tag(tag);
                }
            });
        }
        self
    }

    /// Keeps `file` up to date with the page and the theme of this run.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_dev_state(mut self, file: crate::dev_state::DevStateFile) -> Self {
        self.dev_state = Some(file);
        self.persist_dev_state();
        self
    }

    /// Writes the page, dark mode and preset to the state file, if it changed.
    #[cfg(not(target_arch = "wasm32"))]
    fn persist_dev_state(&self) {
        let Some(file) = &self.dev_state else {
            return;
        };
        let prefs = self.nav.prefs;
        let (dark, preset) = untrack(|| {
            (
                prefs.dark.try_get().unwrap_or(false),
                prefs.preset.try_get().unwrap_or(0),
            )
        });
        let preset = preset
            .checked_sub(1)
            .and_then(|i| ThemePreset::all().get(i))
            .map_or("default", |p| p.id);
        file.save(&crate::dev_state::DevState {
            page: Some(self.nav.snapshot().telemetry_page().to_owned()),
            dark: Some(dark),
            preset: Some(preset.to_owned()),
        });
    }
    /// What the MCP server needs: the router reports the
    /// current URL and opens links (old ids such as `inputs` or `home`
    /// included); the gallery adds its pages and the command registry.
    pub fn mcp_hooks(&self) -> iron_engine_ui::mcp::AppHooks {
        let mut pages = vec![(routes::url_of(HOME_PAGE), tr("Home").to_owned())];
        pages.extend(
            get_catalog()
                .into_iter()
                .map(|item| (routes::url_of(item.id), tr(item.title).to_owned())),
        );
        let mut hooks = self.router.mcp_hooks(pages);
        hooks.commands = Some(self.registry.clone());
        // `navigate` with `state` rebuilds the demo of the page shown.
        let driver = self.probe_driver();
        hooks.recreate = Some(std::rc::Rc::new(move |state| match state {
            iron_engine_ui::mcp::PageState::Fresh => driver.recreate_demo(),
            iron_engine_ui::mcp::PageState::Session => {
                let on_page = driver.on_page();
                if on_page {
                    driver.rebuild_demo();
                }
                on_page
            }
        }));
        hooks
    }

    /// `shown` hears the URL of every screen the router
    /// shows from now on.
    pub fn with_page_observer(self, shown: impl Fn(&str) + 'static) -> Self {
        self.router.subscribe(move |event| {
            if let (iron_router::NavEventKind::Committed, Some(route)) = (event.kind, &event.to) {
                shown(&route.to_url());
            }
        });
        self
    }

    /// Handle that drives navigation like a user would (`--transition-probe`):
    /// pages, page tabs and the drawer. Main thread only.
    pub fn probe_driver(&self) -> ProbeDriver {
        ProbeDriver { nav: self.nav }
    }

    /// Opens the gallery on a catalog page, e.g. `inputs` or `springs`, or
    /// on `home`: a link the router opens, where the history starts.
    pub fn with_initial_page(mut self, id: &str) -> Result<Self, String> {
        self.router.open_url(id).map_err(|_| {
            if is_pt() {
                format!("página desconhecida: {id}")
            } else {
                format!("unknown page: {id}")
            }
        })?;
        self.router.clear_history();
        self.rebuild();
        Ok(self)
    }

    /// The router joins the page's session history (on the web,
    /// with `iron_engine_ui::platform::platform_browser_history`): the
    /// address is the route's, Back and Forward walk the router, the tab
    /// shows the page title. The route in the address opens first.
    pub fn with_browser_history(
        mut self,
        history: std::rc::Rc<dyn iron_engine_ui::platform::BrowserHistory>,
        routing: iron_router::web::BrowserRouting<GalleryRoute>,
    ) -> Self {
        self.router.attach_browser_history(history, routing);
        self.rebuild();
        self
    }

    /// The router of this window (links, automation).
    pub fn router(&self) -> Router<GalleryRoute> {
        self.router.clone()
    }

    /// Keeps the navigation (stacks, tabs and the timeline) across
    /// runs with the engine's saved state; the host stores it
    /// (`WinitApp::with_saved_state`). `explicit` says the launch named its
    /// destination (`--page=`, `?page=`, a link, the `--dev-state` page):
    /// then it wins and nothing is restored, and this run's navigation is
    /// what the next launch without a destination finds. One window only:
    /// the key is the app's.
    pub fn with_saved_navigation(mut self, explicit: bool) -> Self {
        let entry = if explicit {
            self.router
                .save_state_only(SAVED_NAVIGATION_KEY, SAVED_NAVIGATION_VERSION)
        } else {
            self.router
                .save_state(SAVED_NAVIGATION_KEY, SAVED_NAVIGATION_VERSION)
        };
        match entry {
            Ok(entry) => self.saved_navigation = Some(entry),
            Err(error) => template::notify(&if is_pt() {
                format!("Navegação não será guardada: {error}")
            } else {
                format!("Navigation will not be saved: {error}")
            }),
        }
        self
    }
    /// Enables the metrics controls, which send updates through the given main-thread handle.
    pub fn with_metrics_controls(
        mut self,
        sender: iron_engine_ui::core::conductor::MainHandle,
    ) -> Self {
        let theme_sender = sender.clone();
        let nav = self.nav;
        let dark = self.nav.prefs.dark;
        let _ = self.registry.register(
            Command::new("theme.toggle", tr("Toggle light/dark theme"))
                .with_section(tr("Gallery"))
                .with_keywords(if is_pt() {
                    ["tema", "escuro", "claro", "dark"]
                } else {
                    ["theme", "dark", "light", "mode"]
                })
                .with_icon(Md3IconPaths::DARK_MODE)
                .with_on_run(move || {
                    let _ = theme_sender.post(move |ctx| {
                        let next = !ctx.theme().is_dark();
                        ctx.set_dark_mode(next);
                    });
                    dark.update(|d| *d = !*d);
                }),
        );
        // The route shown, in a window of its own with its
        // own router and history: the gallery opens there on the page and
        // its tab (desktop only; the web page and phones refuse it and
        // nothing happens).
        let window_sender = sender.clone();
        let _ = self.registry.register(
            Command::new("page.window", tr("Open this page in a new window"))
                .with_section(tr("Gallery"))
                .with_keywords(if is_pt() {
                    ["janela", "window", "destacar"]
                } else {
                    ["window", "detach", "new"]
                })
                .with_icon(Md3IconPaths::CROP_SQUARE)
                .with_enabled(nav.on_page)
                .with_on_run(move || {
                    let route = nav.snapshot().route;
                    let (Some(router), Some(id)) = (nav.router(), route.page_id()) else {
                        return;
                    };
                    let title = get_catalog()
                        .into_iter()
                        .find(|item| item.id == id.id())
                        .map_or(id.id(), |item| tr(item.title));
                    let handle = window_sender.clone();
                    let window = iron_router::ui::RouteWindow::new(title, 1100, 760)
                        .with_handle(window_sender.clone());
                    let opened = router.open_window(route, window, move |router| {
                        Box::new(GalleryApp::with_router(router).with_metrics_controls(handle))
                    });
                    if let Err(error) = opened {
                        template::notify(&if is_pt() {
                            format!("A janela não abriu: {error}")
                        } else {
                            format!("The window did not open: {error}")
                        });
                    }
                }),
        );
        self.metrics_sender = Some(sender);
        self.rebuild();
        self
    }
    /// Reports every page shown to `telemetry`: the router records the path
    /// of each URL; Home and the catalog are the
    /// known pages.
    pub fn with_telemetry(
        self,
        telemetry: iron_engine_ui::core::telemetry::TelemetryRecorder,
    ) -> Self {
        let mut pages = vec![routes::url_of(HOME_PAGE)];
        pages.extend(get_catalog().iter().map(|item| routes::url_of(item.id)));
        let pages: Vec<&str> = pages.iter().map(String::as_str).collect();
        telemetry.set_known_pages(&pages);
        self.router.set_telemetry(telemetry);
        self
    }
    fn stable_id(&mut self, key: &str) -> WidgetId {
        *self
            .ids
            .entry(key.to_owned())
            .or_insert_with(WidgetId::next)
    }
    /// Main scroll of the page: named (`gallery/<page>/scroll`), so the offset
    /// survives hot reload. Only the first access creates the state.
    fn page_scroll_state(&mut self, page: &str) -> ScrollState {
        self.scroll
            .entry(format!("page:{page}"))
            .or_insert_with(|| ScrollState::named(&crate::page::state_key(page, "scroll")))
            .clone()
    }
    fn scroll_state(&mut self, key: String) -> ScrollState {
        self.scroll.entry(key).or_default().clone()
    }
    /// Posts `job` to the host when there is one (metrics controls).
    fn post(
        sender: &Option<iron_engine_ui::core::conductor::MainHandle>,
        job: impl FnOnce(&mut (dyn iron_engine_ui::core::conductor::MainContext + 'static))
            + Send
            + 'static,
    ) {
        if let Some(sender) = sender {
            let _ = sender.post(job);
        }
    }

    /// The router's view: from the tree, from the parked viewport, or new.
    fn take_view(&mut self) -> Box<dyn Widget> {
        if let Some(id) = self.view_id {
            if let Some(view) = take_typed::<GalleryView>(&mut self.root, id) {
                return view;
            }
            if let Some(mut parked) = self.parked_viewport.take() {
                if let Some(view) = take_typed::<GalleryView>(parked.as_mut(), id) {
                    return view;
                }
            }
        }
        let mut view = GalleryView::new(self.router.clone(), |_| {
            Box::new(PageSlot::new()) as Box<dyn Widget>
        })
        // The route of a page changes in place (its tab): the fill below
        // follows it, so the screen and its demo stay.
        .with_update(|_, _| {})
        .with_hidden_limit(KEEP_HIDDEN)
        .with_key("iron-gallery");
        if let Some(wake) = &self.wake {
            view.set_wakeup_notifier(wake.0.clone());
        }
        self.view_id = Some(view.id());
        Box::new(view)
    }

    fn rebuild(&mut self) {
        // A new section starts with a clean drawer filter (screen
        // state, not a route), cleared before the watch is read.
        let rail_tab = untrack(|| self.nav.route()).shell();
        if self.last_rail_tab.is_some()
            && rail_tab != self.last_rail_tab
            && !untrack(|| self.nav.filter.try_get())
                .unwrap_or_default()
                .is_empty()
        {
            self.nav.filter.set(String::new());
        }
        self.last_rail_tab = rail_tab;
        // Rebuilding now answers every change reported so far.
        let _ = self.watch.take();
        let s = self.nav.snapshot();
        let restored = s.restore != self.restore_seen;
        self.restore_seen = s.restore;
        if restored && KEEP_DEMO_STATE.with(|keep| keep.replace(false)) {
            // Taken now, after the keys of this frame reached the old demo.
            let state = snapshot_named();
            restore_named_on_rebuild(&state);
        } else if restored {
            // From zero: the page is read from its top again.
            self.page_scroll_state(s.telemetry_page()).store(0.0, 0.0);
        }
        self.nav.on_page.set(s.page().is_some());
        let mut shell = FlexContainer::col();
        shell.style.width = CssValue::Percent(100.0);
        shell.style.height = CssValue::Percent(100.0);
        // The chrome is rebuilt every time: its nodes live in a fresh owner
        // and the previous chrome's owner is dropped below.
        let chrome = Owner::new();
        let app_bar = chrome.run(|| self.app_bar(&s));
        shell.add_child(app_bar);
        let mut body = FlexContainer::row();
        body.style.flex_grow = 1.0;
        body.style.min_height = CssValue::Dp(0.0);
        // Phones carry the sections in a bar at the bottom; wider windows in
        // the rail. The rail (and bar) of the previous tree stays (their
        // destinations never change), so the indicator animates.
        let index = s.location().index();
        let bottom_bar: Option<Box<dyn Widget>> = if self.compact {
            let bar_id = self.stable_id("navbar");
            Some(
                match take_typed::<Md3NavigationBar>(&mut self.root, bar_id) {
                    Some(mut old) => {
                        if let Some(bar) = old.as_any_mut().downcast_mut::<Md3NavigationBar>() {
                            if bar.selected() != index {
                                bar.select(index);
                            }
                        }
                        old
                    }
                    None => Box::new(chrome.run(|| self.navigation_bar(&s))),
                },
            )
        } else {
            let rail_id = self.stable_id("rail");
            let rail: Box<dyn Widget> =
                match take_typed::<Md3NavigationRail>(&mut self.root, rail_id) {
                    Some(mut old) => {
                        if let Some(rail) = old.as_any_mut().downcast_mut::<Md3NavigationRail>() {
                            if rail.selected() != index {
                                rail.select(index);
                            }
                        }
                        old
                    }
                    None => Box::new(chrome.run(|| self.rail(&s))),
                };
            body.add_child_box(rail);
            None
        };
        // List-detail: wide windows show the page list next to the page;
        // narrow ones show one of them, the list while it is open.
        let mut list_only = false;
        let mut drawer_shown = false;
        if let Some(section) = s.section() {
            if s.drawer.unwrap_or(!self.narrow) {
                let drawer = chrome.run(|| self.drawer(&s, section));
                drawer_shown = true;
                // Not on the first build: the window opens without motion.
                if self.drawer_shown || !self.built || !self.entry_motion {
                    body.add_child(drawer);
                } else {
                    let entry = chrome.run(entry_motion);
                    body.add_child(self.drawer_entering(drawer, entry));
                }
                list_only = self.narrow;
            }
        }
        self.drawer_shown = drawer_shown;
        let previous_chrome = self.chrome_owner.replace(chrome);
        drop(previous_chrome);
        // The router's view shows the screen of the route (entering
        // with motion by cause); the gallery fills the one shown.
        let mut view = self.take_view();
        if let Some(view) = view.downcast_mut::<GalleryView>() {
            view.set_motion(self.entry_motion);
            view.sync();
            if let Some(slot) = view
                .top_screen_mut()
                .and_then(|screen| screen.downcast_mut::<PageSlot>())
            {
                self.fill_page(slot, &s, restored);
            }
        }
        let mut holder = FlexContainer::col();
        holder.style.width = CssValue::Percent(100.0);
        holder.style.flex_shrink = 0.0;
        holder.add_child_box(view);
        let viewport_id = self.stable_id("viewport");
        let viewport_state = self.page_scroll_state(s.telemetry_page());
        let mut viewport = Md3ScrollView::new(holder)
            .with_label(tr("Page content"))
            .with_id(viewport_id)
            .with_state(viewport_state);
        viewport.style.flex_grow = 1.0;
        viewport.style.min_width = CssValue::Dp(0.0);
        if list_only {
            // The page waits off the tree, its screens keeping their state.
            self.parked_viewport = Some(Box::new(viewport));
        } else {
            self.parked_viewport = None;
            body.add_child(viewport);
        }
        shell.add_child(body);
        if let Some(bar) = bottom_bar {
            shell.add_child_box(bar);
        }
        if self.under_bars {
            let mut gestures = FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(env_value("env(safe-area-inset-bottom)"));
            gestures.flex_shrink = 0.0;
            shell.add_child(
                Md3Card::new(CardVariant::Filled)
                    .with_color_role(iron_engine_ui::design::ColorRole::SurfaceContainer)
                    .with_style(
                        iron_engine_ui::design::app_style::StyleOverride::NONE
                            .radii(iron_engine_ui::design::tokens::CornerRadius4::all(0.0)),
                    )
                    .with_hover_lift(false)
                    .with_layout_style(gestures),
            );
        }
        if let Some(base) = self
            .root
            .children_mut()
            .first_mut()
            .and_then(|palette| palette.children_mut().first_mut())
        {
            *base = Box::new(shell);
        }
        self.built = true;
    }

    /// Fills the screen of the route shown with its page. The page's demo
    /// survives (in the screen's previous page, or parked behind another
    /// tab) unless "Restore demo" asked for a new one.
    fn fill_page(&mut self, slot: &mut PageSlot, s: &NavSnapshot, restored: bool) {
        let selected = s.page();
        let retained = match slot.demo {
            Some((id, widget)) if Some(id) == selected && !restored => {
                take_widget(&mut slot.inner, widget)
                    .or_else(|| slot.parked.take().filter(|parked| parked.id() == widget))
            }
            _ => {
                slot.parked = None;
                None
            }
        };
        let page: FlexContainer = match selected {
            None => {
                slot.release_demo(None);
                slot.demo = None;
                slot.page_owner = None;
                let home = self.home();
                self.page_column(Box::new(home))
            }
            Some(id) => {
                let item = get_catalog().into_iter().find(|i| i.id == id);
                match item {
                    Some(item) => {
                        // The platforms page depends on the filter: it is built anew.
                        // A page built anew gets a fresh owner; the previous
                        // demo's owner is dropped here, freeing its signals.
                        let demo =
                            if id == crate::demos::platforms::catalog_by_platform::PLATFORMS_PAGE {
                                let platform = self.nav.platform;
                                let owner = Owner::new();
                                let demo = owner.run(|| {
                                    crate::demos::platforms::catalog_by_platform::build_page(
                                        s.platform,
                                        move |index| {
                                            platform.set(index);
                                        },
                                    )
                                });
                                slot.page_owner = Some(owner);
                                demo
                            } else if let Some(demo) = retained {
                                demo
                            } else {
                                let owner = Owner::new();
                                let demo = owner.run(|| mount_demo(id));
                                slot.page_owner = Some(owner);
                                demo
                            };
                        slot.release_demo(Some(demo.id()));
                        slot.demo = Some((id, demo.id()));
                        let page = self.component_page(slot, s, &item, demo);
                        self.page_column(Box::new(page))
                    }
                    None => {
                        slot.release_demo(None);
                        slot.demo = None;
                        slot.page_owner = None;
                        self.page_column(Box::new(FlexContainer::col()))
                    }
                }
            }
        };
        slot.set_content(page);
    }

    // ------------------------------------------------------------ app bar

    fn app_bar(&mut self, s: &NavSnapshot) -> Md3Card {
        let nav = self.nav;
        let narrow = self.narrow;
        let mut style = FlexDivStyle::row()
            .with_width(CssValue::Percent(100.0))
            .with_padding(8.0, if self.compact { 4.0 } else { 16.0 }, 8.0, 4.0)
            .with_gap(if self.compact { 4.0 } else { 12.0 })
            .with_align_items(iron_engine_ui::layout::AlignItems::Center);
        // To the edges of the screen: the colors of the bars go under the
        // clock and the gesture area, their buttons do not.
        if self.under_bars {
            style.padding_top = env_value("calc(8px + env(safe-area-inset-top))");
        }
        style.min_height = CssValue::Dp(64.0);
        style.flex_shrink = 0.0;
        let mut bar = Md3Card::new(CardVariant::Filled)
            .with_color_role(iron_engine_ui::design::ColorRole::SurfaceContainer)
            .with_style(
                iron_engine_ui::design::app_style::StyleOverride::NONE
                    .radii(iron_engine_ui::design::tokens::CornerRadius4::all(0.0)),
            )
            .with_hover_lift(false)
            .with_layout_style(style);
        let drawer_visible = match s.location() {
            RailTab::Home => false,
            RailTab::Section(_) => s.drawer.unwrap_or(!narrow),
        };
        // The gallery starts on the home page, which has no drawer: there the
        // menu opens the section shown on the rail with its drawer, instead of
        // being a dead (disabled) control.
        let on_home = s.location() == RailTab::Home;
        let mut menu = Md3IconButton::new(
            Md3IconPaths::MENU,
            if on_home {
                tr("Open Components navigation")
            } else {
                tr("Toggle navigation")
            },
        )
        .with_tooltip(tr("Navigation"))
        .with_on_click(move || {
            if on_home {
                batch(|| {
                    nav.open_section(GallerySection::Components);
                    nav.drawer.set(Some(true));
                });
            } else {
                nav.drawer.set(Some(!drawer_visible));
            }
        });
        menu.id = self.stable_id("appbar:menu");
        bar.add_child(menu);
        if nav.can_go_back() {
            let mut back = Md3IconButton::new(Md3IconPaths::ARROW_BACK, tr("Back"))
                .with_tooltip_shortcut(tr("Back"), "Alt+←")
                .with_on_click(move || {
                    nav.go_back();
                });
            back.id = self.stable_id("appbar:back");
            bar.add_child(back);
        }
        let mut brand = FlexContainer::row();
        brand.style = brand
            .style
            .with_gap(10.0)
            .with_align_items(iron_engine_ui::layout::AlignItems::Center);
        brand.style.flex_shrink = 0.0;
        // Phones: the title alone, so the actions keep their 48 dp targets.
        if !self.compact {
            let mut logo = Md3IconButton::new(Md3IconPaths::WIDGETS, tr("Home"))
                .with_tooltip(tr("Home"))
                .with_on_click(move || nav.go_home());
            logo.id = self.stable_id("appbar:logo");
            brand.add_child(logo);
        }
        brand.add_child(text(
            "Iron Gallery",
            if self.compact {
                TypeRole::TitleMedium
            } else {
                TypeRole::TitleLarge
            },
        ));
        if !narrow {
            brand.add_child(muted(
                concat!("v", env!("CARGO_PKG_VERSION")),
                TypeRole::LabelMedium,
            ));
        }
        bar.add_child(brand);
        let mut spacer = FlexContainer::row();
        spacer.style.flex_grow = 1.0;
        spacer.style.min_width = CssValue::Dp(8.0);
        bar.add_child(spacer);
        let palette = self.palette.clone();
        let search_id = self.stable_id("appbar:search");
        if self.compact {
            // Phones: an icon, the title keeps its room.
            let mut search = Md3IconButton::new(Md3IconPaths::SEARCH, tr("Search pages"))
                .with_tooltip_shortcut(tr("Search pages"), "Ctrl+K")
                .with_on_click(move || palette.open());
            search.id = search_id;
            bar.add_child(search);
        } else {
            bar.add_child(with_stable_id(
                Md3Button::new(
                    if narrow {
                        tr("Search")
                    } else {
                        tr("Search pages · Ctrl+K")
                    },
                    ButtonVariant::Tonal,
                )
                .with_icon(Md3IconPaths::SEARCH)
                .with_on_click(move || palette.open()),
                search_id,
            ));
        }
        let sender = self.metrics_sender.clone();
        let dark = untrack(|| nav.prefs.dark.try_get()).unwrap_or(false);
        let mut theme = Md3IconButton::new(Md3IconPaths::DARK_MODE, tr("Toggle light/dark theme"))
            .toggleable(Some(Md3IconPaths::LIGHT_MODE))
            .with_selected(dark)
            .with_tooltip(tr("Light or dark theme"))
            .with_on_change(move |on| {
                nav.prefs.dark.set(on);
                announce(
                    if on {
                        tr("Dark theme")
                    } else {
                        tr("Light theme")
                    },
                    AccessibleLive::Polite,
                );
                Self::post(&sender, move |ctx| {
                    ctx.set_dark_mode(on);
                });
            });
        theme.id = self.stable_id("appbar:theme");
        bar.add_child(theme);
        let mut gear = Md3IconButton::new(Md3IconPaths::SETTINGS, tr("Settings"))
            .with_tooltip(tr("Settings"))
            .with_variant(IconButtonVariant::Standard);
        gear.id = self.stable_id("appbar:settings");
        // With "Mais ajustes" open the panel is ~900 dp tall: cap it so short windows scroll to the
        // lower groups instead of clipping them.
        let mut settings = Md3ScrollView::new(self.settings_panel())
            .with_label(tr("Adjustments"))
            .with_state(self.scroll_state("settings:scroll".to_owned()));
        settings.style.height = CssValue::Auto;
        settings.style.max_height = CssValue::Vh(70.0);
        bar.add_child(
            Md3Popover::new(gear, settings)
                .with_side(AnchorSide::Bottom, AnchorAlign::End)
                .with_arrow(true)
                .with_max_width(360.0)
                .with_controller(self.settings.clone())
                .with_label(tr("Settings")),
        );
        bar
    }

    /// Settings popover: text scale, density, contrast, font and motion.
    /// Each change is a job posted to the host, applied to every
    /// window; the mounted demo keeps its state.
    fn settings_panel(&self) -> FlexContainer {
        let prefs = self.nav.prefs;
        let restore = self.nav.restore;
        let sender = self.metrics_sender.clone();
        let mut panel = FlexContainer::col();
        panel.style = panel.style.with_gap(12.0).with_padding_all(4.0);
        panel.style.width = CssValue::Dp(320.0);
        panel.add_child(text(tr("Settings"), TypeRole::TitleMedium));
        let current = |signal: Signal<usize>| untrack(|| signal.try_get()).unwrap_or(0);
        // Text.
        let s = sender.clone();
        add_group(
            &mut panel,
            tr("Text size (%)"),
            &["100", "125", "150", "200"],
            current(prefs.text_scale),
            move |index| {
                prefs.text_scale.set(index);
                let scale = TEXT_SCALES.get(index).copied().unwrap_or(1.0);
                Self::post(&s, move |ctx| {
                    if let Ok(metrics) = ctx.theme().ui_metrics().with_text_scale(scale) {
                        ctx.set_ui_metrics(metrics);
                    }
                });
            },
        );
        // Density.
        let s = sender.clone();
        add_group(
            &mut panel,
            tr("Density"),
            &[tr("Compact"), tr("Standard"), tr("Comfortable")],
            current(prefs.density),
            move |index| {
                prefs.density.set(index);
                let density = match index {
                    0 => UiDensity::Compact,
                    2 => UiDensity::Comfortable,
                    _ => UiDensity::Standard,
                };
                Self::post(&s, move |ctx| {
                    ctx.set_ui_metrics(ctx.theme().ui_metrics().with_density(density));
                });
            },
        );
        // Contrast.
        let s = sender.clone();
        add_group(
            &mut panel,
            tr("Contrast"),
            &[tr("Standard"), tr("Medium"), tr("High")],
            current(prefs.contrast),
            move |index| {
                prefs.contrast.set(index);
                let contrast = match index {
                    1 => iron_engine_ui::design::color::ContrastLevel::Medium,
                    2 => iron_engine_ui::design::color::ContrastLevel::High,
                    _ => iron_engine_ui::design::color::ContrastLevel::Standard,
                };
                Self::post(&s, move |ctx| {
                    ctx.set_contrast(contrast);
                });
            },
        );
        // The rarer choices wait behind one disclosure.
        let mut more = FlexContainer::col();
        more.style = more.style.with_gap(12.0);
        // Font.
        let s = sender.clone();
        add_group(
            &mut more,
            tr("Font"),
            &["Geist", "Roboto"],
            current(prefs.font),
            move |index| {
                prefs.font.set(index);
                let family = if index == 1 {
                    iron_engine_ui::core::theme::FontFamily::Roboto
                } else {
                    iron_engine_ui::core::theme::FontFamily::Geist
                };
                Self::post(&s, move |ctx| {
                    let mut settings = ctx.theme().font_settings().clone();
                    settings.family = family;
                    ctx.set_font_settings(settings);
                });
            },
        );
        // Theme preset: a labelled select over `ThemePreset::all()`.
        let presets = ThemePreset::all();
        let options = std::iter::once(tr("Default (current theme)"))
            .chain(presets.iter().map(|p| p.name))
            .collect::<Vec<_>>();
        let mut preset_select = Md3Select::new(tr("Theme preset"), options);
        let _ = preset_select.set_selected_index(Some(current(prefs.preset)));
        let s = sender.clone();
        let preset_select = preset_select.with_on_change(move |selected| {
            let Some(&index) = selected.first() else {
                return;
            };
            prefs.preset.set(index);
            // 0 restores the default seed and variant; contrast stays as set.
            let preset = index.checked_sub(1).and_then(|i| presets.get(i)).copied();
            Self::post(&s, move |ctx| match preset {
                Some(p) => {
                    ctx.set_seed_variant(p.seed, p.variant);
                    ctx.set_contrast(p.contrast);
                }
                None => {
                    ctx.set_seed_variant(
                        iron_engine_ui::design::MATERIAL3_SEED,
                        iron_engine_ui::design::color::Variant::TonalSpot,
                    );
                }
            });
        });
        more.add_child(preset_select);
        // Direction of the text and of the layout.
        let s = sender.clone();
        add_group(
            &mut more,
            tr("Direction"),
            &[tr("Left → right"), tr("Right → left")],
            current(prefs.direction),
            move |index| {
                prefs.direction.set(index);
                let direction = if index == 1 {
                    iron_engine_ui::core::theme::TextDirection::Rtl
                } else {
                    iron_engine_ui::core::theme::TextDirection::Ltr
                };
                Self::post(&s, move |ctx| {
                    ctx.set_text_direction(direction);
                });
            },
        );
        // Language of the built-in texts of the components.
        let s = sender.clone();
        add_group(
            &mut more,
            tr("Interface language"),
            &LOCALES.map(|(label, _)| label),
            current(prefs.locale),
            move |index| {
                prefs.locale.set(index);
                let tag = LOCALES.get(index).map_or("en-US", |(_, tag)| *tag);
                crate::i18n::set_portuguese(tag == "pt-BR");
                Self::post(&s, move |ctx| {
                    ctx.set_locale_tag(tag);
                });
                // The pages already built keep the old language: rebuild the
                // shown one, as a restore does.
                restore.update(|n| *n += 1);
            },
        );
        let glass_sender = sender.clone();
        // Motion: "Normal" wins over the system's request; "Follow system"
        // lets Windows "Animation effects" (or a real
        // accessibility preference) reduce motion to a short fade.
        let motion = current(prefs.motion);
        add_group(
            &mut more,
            tr("Motion"),
            &MOTION_POLICIES.map(|(label, _)| tr(label)),
            motion,
            move |index| {
                prefs.motion.set(index);
                let policy = motion_policy_at(index);
                Self::post(&sender, move |ctx| {
                    ctx.set_motion_policy(policy);
                });
            },
        );
        if untrack(|| self.nav.host_reduced.try_get()).unwrap_or(false) && motion == 0 {
            more.add_child(muted(
                tr("The system asks for reduced motion: animations use a short fade."),
                TypeRole::BodySmall,
            ));
        }
        // Glass on the navigation layer (bars, menus, sheets, FAB). Last, so it
        // does not shift the groups above.
        add_group(
            &mut more,
            tr("Glass on components"),
            &[tr("Off"), tr("On")],
            current(prefs.glass),
            move |index| {
                prefs.glass.set(index);
                Self::post(&glass_sender, move |ctx| {
                    set_glass_material(ctx, index == 1);
                });
            },
        );
        panel.add_child(
            Md3Accordion::new(vec![AccordionItem::new(tr("More adjustments"), more)])
                .with_expanded(self.nav.more_settings),
        );
        panel
    }

    // ------------------------------------------------------- rail, drawer

    fn rail(&mut self, s: &NavSnapshot) -> Md3NavigationRail {
        let nav = self.nav;
        let mut destinations = vec![NavDestination::new(tr("Home"), Md3IconPaths::HOME)];
        destinations.extend(
            GallerySection::ALL
                .iter()
                .map(|section| NavDestination::new(section.title(), section.icon())),
        );
        let mut rail = Md3NavigationRail::new(tr("Gallery sections"), destinations)
            .with_selected(s.location().index())
            .with_on_selected(move |index| match RailTab::at(index) {
                Some(RailTab::Home) => nav.go_home(),
                Some(RailTab::Section(section)) => nav.open_section(section),
                None => {}
            });
        rail.id = self.stable_id("rail");
        rail
    }

    /// The sections at the bottom of a phone screen (same destinations and
    /// order as the rail).
    fn navigation_bar(&mut self, s: &NavSnapshot) -> Md3NavigationBar {
        let nav = self.nav;
        let mut destinations = vec![NavDestination::new(tr("Home"), Md3IconPaths::HOME)];
        destinations.extend(
            GallerySection::ALL
                .iter()
                .map(|section| NavDestination::new(section.title(), section.icon())),
        );
        let mut bar = Md3NavigationBar::new(tr("Gallery sections"), destinations)
            .with_selected(s.location().index())
            .with_on_selected(move |index| match RailTab::at(index) {
                Some(RailTab::Home) => nav.go_home(),
                Some(RailTab::Section(section)) => nav.open_section(section),
                None => {}
            });
        bar.id = self.stable_id("navbar");
        bar
    }

    fn drawer(&mut self, s: &NavSnapshot, section: GallerySection) -> Md3Card {
        let nav = self.nav;
        let narrow = self.narrow;
        let catalog = get_catalog();
        let selected = s.page().unwrap_or_default();
        let needle = fold(&s.filter);
        // One pane: the list takes the whole body.
        let mut style = FlexDivStyle::col()
            .with_width(if narrow {
                CssValue::Percent(100.0)
            } else {
                CssValue::Dp(DRAWER_WIDTH_DP)
            })
            .with_height(CssValue::Percent(100.0));
        style.flex_shrink = 0.0;
        if narrow {
            style.flex_grow = 1.0;
        }
        let mut drawer = Md3Card::new(CardVariant::Filled)
            .with_color_role(iron_engine_ui::design::ColorRole::SurfaceContainerLow)
            .with_style(
                iron_engine_ui::design::app_style::StyleOverride::NONE
                    .radii(iron_engine_ui::design::tokens::CornerRadius4::all(0.0)),
            )
            .with_hover_lift(false)
            .with_layout_style(style);
        // Filter field.
        let mut field_box = FlexContainer::col();
        field_box.style = field_box.style.with_padding(12.0, 12.0, 4.0, 12.0);
        field_box.style.flex_shrink = 0.0;
        // The field survives the rebuild each keystroke causes, with
        // its focus and caret; it binds in the app's owner for that reason.
        let filter_id = self.stable_id("drawer:filter");
        let field: Box<dyn Widget> = take_typed::<Md3TextField>(&mut self.root, filter_id)
            .unwrap_or_else(|| {
                let mut field = self._owner.run(|| {
                    Md3TextField::outlined(tr("Filter pages"))
                        .with_leading_icon(Md3IconPaths::SEARCH)
                        .with_trailing_action(TrailingAction::Clear)
                        .with_value(nav.filter)
                });
                field.id = filter_id;
                Box::new(field)
            });
        field_box.add_child_box(field);
        drawer.add_child(field_box);
        // One accordion group per category, in the fixed order.
        let mut groups = Vec::new();
        for category in ordered_categories(&catalog, section) {
            let pages: Vec<&CatalogItem> = catalog
                .iter()
                .filter(|i| i.section == section && i.category == category)
                .filter(|i| needle.is_empty() || matches(i, &needle))
                .collect();
            if pages.is_empty() {
                continue;
            }
            let ids: Vec<&'static str> = pages.iter().map(|i| i.id).collect();
            let items = pages
                .iter()
                .map(|i| ListItem::new(tr(i.title)))
                .collect::<Vec<_>>();
            let position = ids.iter().position(|id| *id == selected);
            let mut list = Md3List::new(tr(category), items)
                .with_selection(ListSelection::Single)
                .with_on_change(move |indices| {
                    if let Some(id) = indices.first().and_then(|i| ids.get(*i)) {
                        nav.select(id);
                        if narrow {
                            nav.drawer.set(None);
                        }
                    }
                });
            if let Some(position) = position {
                list = list.with_selected_indices(vec![position]);
            }
            list.id = self.stable_id(&format!("list:{section:?}:{category}"));
            groups.push(
                AccordionItem::new(tr(category), list).with_supporting_text(format!(
                    "{} {}",
                    pages.len(),
                    match (is_pt(), pages.len() == 1) {
                        (true, true) => "página",
                        (true, false) => "páginas",
                        (false, true) => "page",
                        (false, false) => "pages",
                    }
                )),
            );
        }
        let count = groups.len();
        let mut menu = FlexContainer::col();
        menu.style = menu.style.with_padding(0.0, 8.0, 16.0, 8.0);
        menu.style.flex_shrink = 0.0;
        if count == 0 {
            let mut empty = FlexContainer::col();
            empty.style = empty.style.with_padding_all(16.0);
            empty.add_child(muted(
                tr("No page matches the filter."),
                TypeRole::BodyMedium,
            ));
            menu.add_child(empty);
        } else if needle.is_empty() {
            let index = GallerySection::ALL
                .iter()
                .position(|x| *x == section)
                .unwrap_or(0);
            // Section headers keep their ids across rebuilds, so a header
            // with keyboard focus keeps it when another page opens.
            menu.add_child(keyed(("drawer:accordion", section), || {
                Md3Accordion::new(groups).with_expanded(nav.expanded[index])
            }));
        } else {
            menu.add_child(keyed(("drawer:accordion:filter", section), || {
                Md3Accordion::new(groups).with_expanded(vec![true; count])
            }));
        }
        let drawer_id = self.stable_id("drawer");
        let state = self.scroll_state(format!("drawer:{section:?}"));
        let mut scroll = Md3ScrollView::new(menu)
            .with_label(tr("Pages"))
            .with_id(drawer_id)
            .with_state(state);
        scroll.style.flex_grow = 1.0;
        scroll.style.min_height = CssValue::Dp(0.0);
        drawer.add_child(scroll);
        drawer
    }

    // -------------------------------------------------------------- pages

    /// Centered column of at most [`CONTENT_MAX_WIDTH_DP`].
    fn page_column(&self, content: Box<dyn Widget>) -> FlexContainer {
        let mut outer = FlexContainer::col();
        outer.style = outer
            .style
            .with_width(CssValue::Percent(100.0))
            .with_padding_all(if self.compact { 16.0 } else { 24.0 })
            .with_align_items(iron_engine_ui::layout::AlignItems::Center);
        outer.style.flex_shrink = 0.0;
        let mut inner = FlexContainer::col();
        inner.style = inner
            .style
            .with_width(CssValue::Percent(100.0))
            .with_gap(16.0);
        inner.style.max_width = CssValue::Dp(CONTENT_MAX_WIDTH_DP);
        inner.style.flex_shrink = 0.0;
        inner.add_child_box(content);
        outer.add_child(inner);
        outer
    }

    fn home(&mut self) -> FlexContainer {
        let nav = self.nav;
        let catalog = get_catalog();
        let mut page = FlexContainer::col();
        page.style = page.style.with_gap(24.0);
        page.style.flex_shrink = 0.0;
        // Hero.
        let mut hero_style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_padding_all(if self.compact { 20.0 } else { 32.0 })
            .with_gap(12.0);
        hero_style.flex_shrink = 0.0;
        let mut hero = Md3Card::new(CardVariant::Filled)
            .with_color_role(iron_engine_ui::design::ColorRole::PrimaryContainer)
            .with_style(
                iron_engine_ui::design::app_style::StyleOverride::NONE
                    .radii(iron_engine_ui::design::tokens::CornerRadius4::all(28.0)),
            )
            .with_hover_lift(false)
            .with_layout_style(hero_style);
        hero.add_child(
            text(
                "Iron Engine UI",
                if self.compact {
                    TypeRole::HeadlineMedium
                } else {
                    TypeRole::DisplaySmall
                },
            )
            .with_color_role(iron_engine_ui::design::ColorRole::OnPrimaryContainer),
        );
        hero.add_child(
            text(
                tr("Rust UI library with its own GPU renderer and Material 3 \
                    Expressive components: the same code runs on the desktop and in the browser."),
                TypeRole::BodyLarge,
            )
            .with_color_role(iron_engine_ui::design::ColorRole::OnPrimaryContainer),
        );
        hero.add_child(
            text(
                if is_pt() {
                    format!(
                        "{} páginas de exemplos vivos, com código e notas de teclado em cada uma",
                        catalog.len()
                    )
                } else {
                    format!(
                        "{} pages of live examples, each with code and keyboard notes",
                        catalog.len()
                    )
                },
                TypeRole::LabelLarge,
            )
            .with_color_role(iron_engine_ui::design::ColorRole::OnPrimaryContainer),
        );
        let mut actions = FlexContainer::row();
        actions.style = actions.style.with_gap(8.0);
        actions.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
        let start_id = self.stable_id("home:start");
        actions.add_child(with_stable_id(
            Md3Button::new(tr("Getting started"), ButtonVariant::Filled)
                .with_icon(Md3IconPaths::ARROW_FORWARD)
                .with_on_click(move || nav.select("getting_started")),
            start_id,
        ));
        let explore_id = self.stable_id("home:explore");
        actions.add_child(with_stable_id(
            Md3Button::new(tr("View components"), ButtonVariant::Tonal)
                .with_icon(Md3IconPaths::WIDGETS)
                .with_on_click(move || nav.select(GallerySection::Components.first_page())),
            explore_id,
        ));
        let theme_id = self.stable_id("home:theme");
        actions.add_child(with_stable_id(
            Md3Button::new(tr("Theme editor"), ButtonVariant::Outlined)
                .with_icon(Md3IconPaths::PALETTE)
                .with_on_click(move || nav.select("theme-editor")),
            theme_id,
        ));
        hero.add_child(actions);
        page.add_child(hero);
        // Most used.
        page.add_child(text(tr("Start here"), TypeRole::TitleMedium));
        let mut quick = FlexContainer::row();
        quick.style = quick.style.with_gap(12.0);
        quick.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
        for id in MOST_USED {
            let Some(item) = catalog.iter().find(|i| i.id == *id) else {
                continue;
            };
            let page_id = item.id;
            let mut tile = Md3SelectableTile::new(tr(item.title))
                .with_child(
                    Md3Icon::new(
                        category_icon(item.category),
                        iron_engine_ui::design::color::Argb::from_rgb(0, 0, 0),
                        28.0,
                    )
                    .with_color_role(iron_engine_ui::design::ColorRole::Primary),
                )
                .with_child(
                    text(tr(item.title), TypeRole::TitleSmall)
                        .with_align(iron_engine_ui::widgets::TextAlign::Center),
                )
                .with_child(muted(tr(item.category), TypeRole::LabelSmall))
                .with_on_activate(move || nav.select(page_id));
            // Fluid: at least 140 dp, growing to fill the row.
            tile.style_mut().width = CssValue::Dp(140.0);
            tile.style_mut().flex_grow = 1.0;
            tile.style_mut().max_width = CssValue::Dp(240.0);
            quick.add_child(tile);
        }
        page.add_child(quick);
        // Categories, under the title of their section.
        for section in GallerySection::ALL {
            page.add_child(text(section.title(), TypeRole::TitleMedium));
            let mut grid = FlexContainer::row();
            grid.style = grid.style.with_gap(12.0);
            grid.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
            for category in ordered_categories(&catalog, section) {
                let pages: Vec<&CatalogItem> = catalog
                    .iter()
                    .filter(|i| i.section == section && i.category == category)
                    .collect();
                let Some(first) = pages.first().map(|i| i.id) else {
                    continue;
                };
                let mut tile = Md3SelectableTile::new(tr(category))
                    .with_child(text(tr(category), TypeRole::TitleMedium))
                    .with_child(muted(
                        if is_pt() {
                            format!("{} páginas", pages.len())
                        } else {
                            format!("{} pages", pages.len())
                        },
                        TypeRole::LabelMedium,
                    ))
                    .with_child(text(category_blurb(category), TypeRole::BodySmall))
                    .with_on_activate(move || nav.select(first));
                // Fluid: one per row on a phone, several on wider windows.
                tile.style_mut().width = CssValue::Dp(232.0);
                tile.style_mut().flex_grow = 1.0;
                tile.style_mut().max_width = CssValue::Dp(400.0);
                tile.style_mut().align_items = Some(iron_engine_ui::layout::AlignItems::FlexStart);
                tile.style_mut().justify_content =
                    Some(iron_engine_ui::layout::JustifyContent::FlexStart);
                grid.add_child(tile);
            }
            page.add_child(grid);
        }
        // What's new.
        page.add_child(text(tr("What's new"), TypeRole::TitleMedium));
        let news: Vec<&CatalogItem> = RECENT_PAGES
            .iter()
            .filter_map(|id| catalog.iter().find(|i| i.id == *id))
            .collect();
        let targets: Vec<&'static str> = news.iter().map(|i| i.id).collect();
        let items = news
            .iter()
            .map(|i| {
                ListItem::new(tr(i.title))
                    .with_supporting(tr(i.description))
                    .with_leading(ListLeading::Icon(i.section.icon()))
            })
            .collect();
        let mut list = Md3List::new(tr("What's new"), items).with_on_click(move |index| {
            if let Some(id) = targets.get(index) {
                nav.select(id);
            }
        });
        list.id = self.stable_id("home:news");
        let mut news_style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_padding_all(8.0);
        news_style.flex_shrink = 0.0;
        let mut card = Md3Card::new(CardVariant::Filled)
            .with_color_role(iron_engine_ui::design::ColorRole::SurfaceContainerLow)
            .with_style(
                iron_engine_ui::design::app_style::StyleOverride::NONE
                    .radii(iron_engine_ui::design::tokens::CornerRadius4::all(16.0)),
            )
            .with_hover_lift(false)
            .with_layout_style(news_style);
        card.add_child(list);
        page.add_child(card);
        page
    }

    /// On an Animations page, while the host reduces motion because
    /// the system asked and the settings follow the system, a discreet notice
    /// says so and offers "Turn on animations" (the "Normal" choice). Nothing on
    /// other pages, nor once the choice is made.
    fn reduced_motion_notice(&self, item: &CatalogItem) -> Option<Md3InlineAlert> {
        if item.section != GallerySection::Animations {
            return None;
        }
        let follows = untrack(|| self.nav.prefs.motion.try_get()).unwrap_or(0) == 0;
        if !follows || !untrack(|| self.nav.host_reduced.try_get()).unwrap_or(false) {
            return None;
        }
        let prefs = self.nav.prefs;
        let sender = self.metrics_sender.clone();
        let turn_on = Md3Button::new(tr("Turn on animations"), ButtonVariant::Text).with_on_click(
            move || {
                prefs.motion.set(1);
                Self::post(&sender, |ctx| {
                    ctx.set_motion_policy(MotionPolicy::Full);
                });
            },
        );
        Some(
            Md3InlineAlert::new(
                Severity::Info,
                tr("The system asks for reduced motion (on Windows, \"Animation effects\" is off): \
                    animations on this page use only a short fade."),
            )
            .with_actions(vec![Box::new(turn_on)]),
        )
    }
    fn component_page(
        &mut self,
        slot: &mut PageSlot,
        s: &NavSnapshot,
        item: &CatalogItem,
        demo: Box<dyn Widget>,
    ) -> FlexContainer {
        let nav = self.nav;
        let mut page = FlexContainer::col();
        page.style = page.style.with_gap(16.0);
        page.style.flex_shrink = 0.0;
        // Page toolbar: breadcrumb and the restore action.
        let mut toolbar = FlexContainer::row();
        toolbar.style = toolbar
            .style
            .with_gap(12.0)
            .with_align_items(iron_engine_ui::layout::AlignItems::Center)
            .with_justify_content(iron_engine_ui::layout::JustifyContent::SpaceBetween);
        toolbar.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
        let (section, category) = (item.section, item.category);
        if self.narrow && s.drawer != Some(true) {
            let list_id = self.stable_id("action:list");
            toolbar.add_child(with_stable_id(
                Md3Button::new(tr("Page list"), ButtonVariant::Text)
                    .with_icon(Md3IconPaths::ARROW_BACK)
                    .with_on_click(move || nav.drawer.set(Some(true))),
                list_id,
            ));
        }
        // Keyed: it keeps the keyboard focus when another page opens.
        // Home and the section are links with the address of
        // their route (the web mirror makes them `<a href>`); Ctrl+click or
        // the middle button open them in a new browser tab.
        let router = self.router.clone();
        let home_route = GalleryRoute::Home;
        let section_route = untrack(|| section_top(&router, section));
        let (home_href, section_href) = (
            router.href(&home_route),
            section_route.as_ref().map(|r| router.href(r)),
        );
        toolbar.add_child(keyed("page:breadcrumb", || {
            let section_item = BreadcrumbItem::new(section.title());
            let section_item = match section_href {
                Some(href) => section_item.with_href(href),
                None => section_item,
            };
            Md3Breadcrumb::new(vec![
                BreadcrumbItem::new(tr("Home"))
                    .with_icon(Md3IconPaths::HOME)
                    .with_href(home_href),
                section_item,
                BreadcrumbItem::new(tr(item.category)),
                BreadcrumbItem::new(tr(item.title)),
            ])
            .with_on_navigate(move |index| match index {
                0 => nav.go_home(),
                1 => nav.open_section(section),
                2 => nav.reveal_category(section, category),
                _ => {}
            })
            .with_on_open_in_new_tab(move |index| {
                let route = match index {
                    0 => Some(home_route.clone()),
                    1 => section_route.clone(),
                    _ => None,
                };
                // Without a browser (desktop) it is a plain click.
                if !route.is_some_and(|r| router.open_in_new_tab(&r)) {
                    match index {
                        0 => nav.go_home(),
                        1 => nav.open_section(section),
                        _ => {}
                    }
                }
            })
        }));
        let reset_id = self.stable_id("action:reset");
        let shows_demo =
            s.tab() == PageTab::Example || !template::tabs_for(item).contains(&s.tab());
        if !shows_demo {
            // The demo is parked behind this tab: restoring it would show nothing.
        } else if self.compact {
            let mut reset = Md3IconButton::new(Md3IconPaths::REFRESH, tr("Restore demo"))
                .with_variant(IconButtonVariant::Outlined)
                .with_tooltip(tr("Restore demo"))
                .with_on_click(move || nav.restore_demo());
            reset.id = reset_id;
            toolbar.add_child(reset);
        } else {
            toolbar.add_child(with_stable_id(
                Md3Button::new(tr("Restore demo"), ButtonVariant::Outlined)
                    .with_icon(Md3IconPaths::REFRESH)
                    .with_on_click(move || nav.restore_demo()),
                reset_id,
            ));
        }
        page.add_child(toolbar);
        page.add_child(template::header(item));
        if let Some(notice) = self.reduced_motion_notice(item) {
            page.add_child(notice);
        }
        // Tabs of the template; a tab the page lacks (Playground) falls back
        // to Exemplo.
        let shown = template::tabs_for(item);
        let current = if shown.contains(&s.tab()) {
            s.tab()
        } else {
            PageTab::Example
        };
        // A new tab of the same page enters with motion (the page
        // itself enters through the router's view).
        let panel_entry = (self.entry_motion && slot.shown_tab.is_some_and(|tab| tab != current))
            .then(|| {
                self.chrome_owner
                    .as_ref()
                    .map(|owner| owner.run(entry_motion))
            })
            .flatten();
        slot.shown_tab = Some(current);
        let selected = shown.iter().position(|t| *t == current).unwrap_or(0);
        let tabs_id = self.stable_id("tabs");
        // Same page: the tabs of the previous tree stay, so the indicator
        // slides to the new tab instead of jumping (a fresh `Md3Tabs` starts
        // snapped on its selection).
        let kept = if slot.tabs_page == Some(item.id) {
            take_typed::<Md3Tabs>(&mut slot.inner, tabs_id)
        } else {
            None
        };
        slot.tabs_page = Some(item.id);
        let tabs: Box<dyn Widget> = match kept {
            Some(mut old) => {
                if let Some(tabs) = old.as_any_mut().downcast_mut::<Md3Tabs>() {
                    if tabs.selected() != selected {
                        tabs.select(selected);
                    }
                }
                old
            }
            None => {
                let targets = shown.clone();
                let mut tabs = Md3Tabs::new(
                    tr("Page sections"),
                    shown
                        .iter()
                        .map(|t| TabItem::new(t.label()).with_icon(t.icon()))
                        .collect(),
                    TabsVariant::Secondary,
                )
                .with_manual_activation(true)
                .with_selected(selected)
                .with_on_selected(move |index| {
                    if let Some(tab) = targets.get(index) {
                        nav.set_tab(*tab);
                    }
                });
                tabs.id = tabs_id;
                Box::new(tabs)
            }
        };
        page.add_child_box(tabs);
        let mut panel = template::panel(self.compact, 160.0);
        if current != PageTab::Playground {
            slot.playground_owner = None;
        }
        // The demo stays mounted on Exemplo and parked (keeping its state)
        // behind every other tab.
        let demo = if current == PageTab::Example {
            slot.parked = None;
            Some(demo)
        } else {
            slot.parked = Some(demo);
            None
        };
        let body: Vec<Box<dyn Widget>> = match current {
            PageTab::Example => {
                let mut stage = FlexContainer::col();
                stage.style.flex_shrink = 0.0;
                if let Some(demo) = demo {
                    stage.add_child_box(demo);
                }
                vec![Box::new(stage)]
            }
            PageTab::Playground => {
                let owner = Owner::new();
                let id = item.id;
                let built = item.playground.map(|build| {
                    Box::new(owner.run(|| Md3FailureBoundary::boxed(build()).with_label(id)))
                        as Box<dyn Widget>
                });
                slot.playground_owner = Some(owner);
                built.into_iter().collect()
            }
            PageTab::Code => template::code_tab(item),
            PageTab::Accessibility => template::a11y_tab(item),
            PageTab::Related => template::related_tab(item, move |_, id| nav.select(id)),
        };
        for widget in body {
            panel.add_child_box(widget);
        }
        match panel_entry {
            Some(entry) => page.add_child(entering(panel, entry)),
            None => page.add_child(panel),
        }
        page
    }

    /// The drawer sliding in from its own edge of the window.
    fn drawer_entering(&self, drawer: Md3Card, entry: MotionController) -> Md3Transform {
        let rtl = untrack(|| self.nav.prefs.direction.try_get()) == Some(1);
        let mut style = FlexDivStyle::col().with_height(CssValue::Percent(100.0));
        style.flex_shrink = 0.0;
        if self.narrow {
            style.width = CssValue::Percent(100.0);
            style.flex_grow = 1.0;
        }
        Md3Transform::new(Affine2::IDENTITY, drawer)
            .with_layout_style(style)
            .with_motion(
                entry,
                TransformPose {
                    translation: [
                        if rtl {
                            DRAWER_SLIDE_DP
                        } else {
                            -DRAWER_SLIDE_DP
                        },
                        0.0,
                    ],
                    opacity: ENTRY_OPACITY,
                    ..Default::default()
                },
                TransformPose::default(),
            )
    }
}

/// First opacity of an entry: nearly invisible, yet above zero, because a
/// fully transparent transform ignores the pointer.
const ENTRY_OPACITY: f32 = 0.02;

/// A spring that runs once from 0 to 1 (reduced motion jumps to the end):
/// the drawer and the tab panel (the router's view animates the pages).
fn entry_motion() -> MotionController {
    let motion = MotionController::default();
    motion.set_spring(SpringPreset::FastEffects);
    motion.set_target(1.0);
    motion
}

/// `content` fading in while it grows from just under its size, from the top
/// edge so a long page does not jump. Paint only: layout and state are kept.
fn entering(content: impl Widget + 'static, entry: MotionController) -> Md3Transform {
    let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
    style.flex_shrink = 0.0;
    Md3Transform::new(Affine2::IDENTITY, content)
        .with_layout_style(style)
        .with_pivot([0.5, 0.0])
        .with_motion(
            entry,
            TransformPose {
                scale: [ENTRY_SCALE, ENTRY_SCALE],
                opacity: ENTRY_OPACITY,
                ..Default::default()
            },
            TransformPose::default(),
        )
}

thread_local! {
    /// The next "Restore demo" keeps the named state (see
    /// [`ProbeDriver::rebuild_demo`]).
    static KEEP_DEMO_STATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Navigation handle for scripted probes (see [`GalleryApp::probe_driver`]).
#[derive(Debug, Clone, Copy)]
pub struct ProbeDriver {
    nav: Nav,
}
impl ProbeDriver {
    /// Every catalog page id, in registry order.
    pub fn page_ids() -> Vec<&'static str> {
        get_catalog().into_iter().map(|item| item.id).collect()
    }
    /// Opens catalog page `id` (or `home`); `false` when the id is unknown.
    pub fn navigate(&self, id: &str) -> bool {
        if id == HOME_PAGE {
            self.nav.go_home();
            return true;
        }
        if PageId::find(id).is_none() {
            return false;
        }
        self.nav.select(id);
        true
    }
    /// Opens a link the router reads (`/inputs?tab=code`, `inputs`,
    /// `home`); `false` when it names no route.
    pub fn open_url(&self, url: &str) -> bool {
        self.nav
            .router()
            .is_some_and(|router| router.open_url(url).is_ok())
    }
    /// A page (not the home screen) is shown.
    pub fn on_page(&self) -> bool {
        untrack(|| self.nav.route()).page_id().is_some()
    }
    /// The demo of the page shown is rebuilt from zero at the next
    /// layout: new widget instances, new signals and effects, the defaults
    /// of the page. What "Restore demo" does, without its notice.
    /// `false` on the home screen.
    pub fn recreate_demo(&self) -> bool {
        let on_page = self.on_page();
        if on_page {
            self.nav.restore.update(|n| *n += 1);
        }
        on_page
    }
    /// The demo of the page shown is rebuilt at the next layout (new
    /// widget instances) with its named state as it is then, as the stress
    /// rebuild of tests asks: an app rebuilding its view from its model.
    pub fn rebuild_demo(&self) {
        KEEP_DEMO_STATE.with(|keep| keep.set(true));
        self.nav.restore.update(|n| *n += 1);
    }

    /// Shows tab `index` of the page template (Example, Playground, Code,
    /// Accessibility, Related).
    pub fn tab(&self, index: usize) {
        let tab = match index {
            1 => PageTab::Playground,
            2 => PageTab::Code,
            3 => PageTab::Accessibility,
            4 => PageTab::Related,
            _ => PageTab::Example,
        };
        self.nav.set_tab(tab);
    }
    /// Shows or hides the drawer.
    pub fn drawer(&self, open: bool) {
        self.nav.drawer.set(Some(open));
    }
}

/// Commands of the palette: every page, the home page and page actions.
fn build_registry(nav: Nav) -> CommandRegistry {
    let registry = CommandRegistry::new();
    let _ = registry.register(
        Command::new("home", tr("Home page"))
            .with_section(tr("Gallery"))
            .with_keywords(if is_pt() {
                ["início", "home"]
            } else {
                ["home", "start"]
            })
            .with_icon(Md3IconPaths::HOME)
            .with_on_run(move || nav.go_home()),
    );
    let _ = registry.register(
        Command::new("shortcuts", tr("Keyboard shortcuts"))
            .with_section(tr("Gallery"))
            .with_keywords(if is_pt() {
                ["ajuda", "help", "teclas", "keyboard"]
            } else {
                ["help", "keys", "keyboard", "shortcuts"]
            })
            .with_icon(Md3IconPaths::INFO)
            .with_on_run(move || nav.select("getting_started")),
    );
    let _ = registry.register(
        Command::new("help.web", tr("Help: Material Design (web page)"))
            .with_section(tr("Gallery"))
            .with_keywords(if is_pt() {
                ["ajuda", "help", "web", "wikipedia", "rota"]
            } else {
                ["help", "web", "wikipedia", "route", "browser"]
            })
            .with_icon(Md3IconPaths::INFO)
            .with_on_run(move || nav.open_help()),
    );
    let _ = registry.register(
        Command::new("nav.back", tr("Go to the previous page"))
            .with_section(tr("Gallery"))
            .with_keywords(if is_pt() {
                ["voltar", "back", "histórico"]
            } else {
                ["back", "previous", "history"]
            })
            .with_shortcut(KeyChord::new(KeyCode::ArrowLeft).alt())
            .with_icon(Md3IconPaths::ARROW_BACK)
            .with_on_run(move || {
                nav.go_back();
            }),
    );
    let _ = registry.register(
        Command::new("nav.forward", tr("Go to the next page"))
            .with_section(tr("Gallery"))
            .with_keywords(if is_pt() {
                ["avançar", "forward", "histórico"]
            } else {
                ["forward", "next", "history"]
            })
            .with_shortcut(KeyChord::new(KeyCode::ArrowRight).alt())
            .with_icon(Md3IconPaths::ARROW_FORWARD)
            .with_on_run(move || {
                nav.go_forward();
            }),
    );
    for item in get_catalog() {
        let (section, id) = (item.section, item.id);
        let _ = registry.register(
            Command::new(format!("page.{id}"), tr(item.title))
                .with_section(tr(item.category))
                .with_keywords(search_terms(&item))
                .with_icon(section.icon())
                .with_on_run(move || nav.select(id)),
        );
    }
    let _ = registry.register(
        Command::new("page.code", tr("View page code"))
            .with_section(tr("Gallery"))
            .with_icon(Md3IconPaths::CODE)
            .with_enabled(nav.on_page)
            .with_on_run(move || nav.set_tab(PageTab::Code)),
    );
    let _ = registry.register(
        Command::new("page.restore", tr("Restore demo"))
            .with_section(tr("Gallery"))
            .with_icon(Md3IconPaths::REFRESH)
            .with_enabled(nav.on_page)
            .with_on_run(move || nav.restore_demo()),
    );
    registry
}

/// What the palette matches a page by, besides its title: names around it,
/// the singular of each title word (Portuguese plurals such as "Botões"), English terms
/// and the library types of its code sample.
fn search_terms(item: &CatalogItem) -> Vec<String> {
    let mut terms = vec![
        item.category.to_owned(),
        tr(item.category).to_owned(),
        tr(item.title).to_owned(),
        item.section.title().to_owned(),
        item.id.to_owned(),
    ];
    for word in fold(item.title).split_whitespace() {
        let singular = word
            .strip_suffix("oes")
            .or_else(|| word.strip_suffix("aes"))
            .map(|stem| format!("{stem}ao"))
            .or_else(|| word.strip_suffix('s').map(str::to_owned));
        terms.extend(singular);
    }
    terms.extend(search_synonyms(item.id).iter().map(|t| (*t).to_owned()));
    terms.extend(
        template::components_used(item)
            .iter()
            .map(|c| c.name.to_owned()),
    );
    terms
}

/// A labelled segmented button of the settings popover.
fn add_group(
    panel: &mut FlexContainer,
    title: &str,
    labels: &[&str],
    selected: usize,
    on_change: impl Fn(usize) + 'static,
) {
    let segments = labels
        .iter()
        .map(|l| SegmentedButtonSegment::new(*l))
        .collect();
    let Ok(group) = Md3SegmentedButton::new(title, segments, SegmentedButtonMode::Single) else {
        return;
    };
    panel.add_child(muted(title, TypeRole::LabelLarge));
    panel.add_child(
        group
            .with_selected_indices(vec![selected.min(labels.len().saturating_sub(1))])
            .with_on_change(move |indices| {
                if let Some(index) = indices.first() {
                    on_change(*index);
                }
            }),
    );
}

/// Lowercase without accents, for the drawer filter: the command palette's
/// folding, so both searches agree.
fn fold(text: &str) -> String {
    text.chars()
        .map(iron_engine_ui::widgets::command_palette::fold_char)
        .collect()
}
fn matches(item: &CatalogItem, needle: &str) -> bool {
    [item.title, item.category, item.description]
        .iter()
        .any(|t| fold(t).contains(needle) || fold(tr(t)).contains(needle))
        || item.id.contains(needle)
}
/// Takes widget `id` out of `parent` when it is a `T` (a placeholder takes
/// its place), so a rebuild can keep it with its running animations.
fn take_typed<T: Widget + 'static>(
    parent: &mut dyn Widget,
    id: WidgetId,
) -> Option<Box<dyn Widget>> {
    iron_engine_ui::core::widget::take_widget_if(parent, id, |w| w.as_any().is::<T>(), placeholder)
}
/// Takes widget `id` out of `parent`, whatever its type.
fn take_widget(parent: &mut dyn Widget, id: WidgetId) -> Option<Box<dyn Widget>> {
    iron_engine_ui::core::widget::take_widget(parent, id, placeholder)
}
/// What stays in the slot of a widget moved out for a rebuild.
fn placeholder() -> Box<dyn Widget> {
    Box::new(Label::new(""))
}
impl Widget for GalleryApp {
    fn id(&self) -> WidgetId {
        self.id
    }
    // The app is its root column (same children, layout node and
    // marks). Its layout also rebuilds the shell on a route, a watched signal,
    // a narrow or compact window or a host theme the toggle does not show
    // yet: it is clean only when none of those waits. A new window size
    // misses the reused frame, so the layout runs then.
    fn dirty_flags(&self) -> Option<&iron_engine_ui::core::dirty::DirtyFlags> {
        self.root.dirty_flags()
    }
    fn retained_layout(&self) -> bool {
        self.root.retained_layout()
    }
    fn layout_clean(&self) -> bool {
        let theme_waits = self
            .host_dark
            .get()
            .is_some_and(|dark| untrack(|| self.nav.prefs.dark.try_get()) != Some(dark));
        !theme_waits
            && self.under_bars == content_under_bars()
            && !self.watch.is_pending()
            && !self.router.has_work()
            && self.root.layout_clean()
    }
    fn tick_idle(&self) -> bool {
        self.root.tick_idle()
    }
    /// `render` follows the page and the theme (the state file, the toggle):
    /// it runs whenever the tree is painted.
    fn retains_paint(&self) -> bool {
        false
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        // Commands other threads sent the router run before the
        // route is read, so the shell and the page change in one frame.
        self.router.drain();
        let narrow = c.viewport_width < NARROW_VIEWPORT_DP;
        let compact = c.viewport_width < COMPACT_VIEWPORT_DP;
        // Follow the host's theme (system preference, F2) in the toggle.
        let mut theme_changed = false;
        if let Some(dark) = self.host_dark.get() {
            if untrack(|| self.nav.prefs.dark.try_get()) != Some(dark) {
                self.nav.prefs.dark.set(dark);
                theme_changed = true;
            }
        }
        let under_bars = content_under_bars();
        if self.watch.take()
            || narrow != self.narrow
            || compact != self.compact
            || under_bars != self.under_bars
            || theme_changed
        {
            self.under_bars = under_bars;
            self.narrow = narrow;
            self.compact = compact;
            self.rebuild();
        }
        self.root.laid_out(e, c)
    }
    fn set_wakeup_notifier(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.watch.set_wake(wake.clone());
        self.router.set_waker(wake.clone());
        if let Some(parked) = &mut self.parked_viewport {
            parked.set_wakeup_notifier(wake.clone());
        }
        self.wake = Some(HostWake(wake.clone()));
        self.root.set_wakeup_notifier(wake);
    }
    /// The host's effective reduced motion, remembered for the notice
    /// on the Animations pages (a change rebuilds through the `Watch`; the
    /// same value again costs nothing).
    fn set_reduced_motion(&mut self, reduced: bool) {
        if untrack(|| self.nav.host_reduced.try_get()) != Some(reduced) {
            self.nav.host_reduced.set(reduced);
        }
        self.root.set_reduced_motion(reduced);
    }
    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        t: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        // The state file follows the page and the theme (writes on change only).
        #[cfg(not(target_arch = "wasm32"))]
        self.persist_dev_state();
        // A painted theme the toggle does not show yet asks for one more
        // frame, whose layout syncs the toggle (only on a change: no idle work).
        let dark = t.is_dark();
        if self.host_dark.replace(Some(dark)) != Some(dark)
            && untrack(|| self.nav.prefs.dark.try_get()) != Some(dark)
        {
            if let Some(wake) = &self.wake {
                (wake.0)();
            }
        }
        out.push(GpuPrimitiveInstance {
            bounds: r.to_array(),
            clip_bounds: clip.to_array(),
            bg_color: t.scheme().surface.to_linear_f32_rgba(),
            ..Default::default()
        });
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        self.root.children()
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.root.children_mut()
    }
    fn handle_event(&mut self, _: &DomEvent, _: LayoutRect) -> EventResponse {
        EventResponse::Ignored
    }
    /// The Back gesture: what is open first, then the router's
    /// view (also while the page list covers it), which previews going back
    /// in the section; `None` (cancelled) changes nothing.
    fn predictive_back(&mut self, progress: Option<f32>) -> bool {
        self.root.predictive_back(progress)
            || self
                .parked_viewport
                .as_mut()
                .is_some_and(|view| view.predictive_back(progress))
    }
    /// Global shortcuts (and the side mouse buttons, which the host
    /// sends as the browser Back and Forward keys) reach the router's view
    /// also while the page list covers it.
    fn handle_global_shortcut(&mut self, event: &DomEvent, boxes: &LayoutBoxes) -> EventResponse {
        let response = self.root.handle_global_shortcut(event, boxes);
        if response != EventResponse::Ignored {
            return response;
        }
        self.parked_viewport
            .as_mut()
            .map_or(EventResponse::Ignored, |view| {
                view.handle_global_shortcut(event, boxes)
            })
    }
    /// System Back (committed) closes what is open, then the router
    /// goes back in the section; `false` at its first page (the platform
    /// then does its own back).
    fn dismiss_active_modal(&mut self) -> bool {
        self.root.dismiss_active_modal()
            || self
                .parked_viewport
                .as_mut()
                .is_some_and(|view| view.dismiss_active_modal())
    }
}
/// Builds the demo of page `id` inside a failure boundary: a demo that
/// panics turns into an error card with Reload instead of taking the gallery
/// down. The build time goes to the observer (Ctrl+Shift+D).
fn mount_demo(id: &'static str) -> Box<dyn Widget> {
    let observer = iron_engine_ui::observe::global();
    let start = iron_engine_ui::observe::now_ms();
    let demo = build_demo(id);
    if observer.is_enabled() {
        observer.span(
            "main",
            "page_build",
            0,
            start,
            iron_engine_ui::observe::now_ms(),
        );
    }
    Box::new(
        Md3FailureBoundary::boxed(demo)
            .with_label(id)
            .with_reload(move || build_demo(id)),
    )
}

fn env_value(css: &str) -> CssValue {
    CssValue::parse(css).unwrap_or(CssValue::Dp(0.0))
}

pub fn build_demo(id: &str) -> Box<dyn Widget> {
    get_catalog()
        .into_iter()
        .find(|item| item.id == id)
        .map_or_else(
            || Box::new(Label::new(tr("Demo unavailable"))) as Box<dyn Widget>,
            |item| (item.build)(),
        )
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

/// Glass (or solid) material on the navigation layer and on menus, as one
/// surface rule in the app theme.
fn set_glass_material(
    ctx: &mut (dyn iron_engine_ui::core::conductor::MainContext + 'static),
    on: bool,
) {
    use iron_engine_ui::design::{
        GlassKind, MaterialKind, SlotPatch, StyleSlot, SurfaceGroup, SurfacePatch,
    };
    let material = if on {
        MaterialKind::Glass(GlassKind::Regular)
    } else {
        MaterialKind::Solid
    };
    let patch = SurfacePatch::default().with_material(material);
    ctx.set_surface_group(SurfaceGroup::Navigation, patch);
    ctx.set_slot_style(StyleSlot::Menu, SlotPatch::default().with_surface(patch));
}
