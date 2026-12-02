//! Page descriptor shared by every gallery page.
//!
//! A page is plain data: the catalog, the navigation, the command palette,
//! the home cards and the tests all read the same [`Page`] values from
//! [`crate::registry::PAGES`]. Adding a page means writing its build
//! function next to the demo and one `Page::new(...)` line in the registry.

use crate::catalog::GallerySection;
use iron_engine_ui::core::Widget;

/// Builds the page widget tree (called on every visit).
pub type DemoFactory = fn() -> Box<dyn Widget>;

/// Keyboard summary rows `(keys, effect)` of the Accessibility tab.
pub type KeyNotes = &'static [(&'static str, &'static str)];

/// Where a page makes sense. Metadata only: every page is compiled and opens
/// on both targets (a page that needs a native feature shows a notice on the
/// web build instead of being hidden).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PagePlatform {
    Both,
    /// Needs a native resource (webview, MCP server, files).
    Desktop,
}

/// One catalog page.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    /// Stable id: `--page=<id>`, `?page=<id>`, telemetry and the idle probes.
    pub id: &'static str,
    pub build: DemoFactory,
    pub section: GallerySection,
    pub category: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Code sample of the Code tab (empty: no sample).
    pub code_snippet: &'static str,
    pub platform: PagePlatform,
    /// Keyboard rows of the Accessibility tab; `None` uses [`GENERAL_KEYS`].
    pub a11y: Option<KeyNotes>,
    /// Playground tab: properties that drive the live widget (template).
    pub playground: Option<DemoFactory>,
}

impl Page {
    /// A page with every required field; optional ones via the `with_*` calls.
    pub const fn new(
        id: &'static str,
        build: DemoFactory,
        section: GallerySection,
        category: &'static str,
        title: &'static str,
        description: &'static str,
        code_snippet: &'static str,
    ) -> Self {
        Self {
            id,
            build,
            section,
            category,
            title,
            description,
            code_snippet,
            platform: PagePlatform::Both,
            a11y: None,
            playground: None,
        }
    }
    /// Adds the Playground tab (`template::Playground`).
    pub const fn with_playground(mut self, build: DemoFactory) -> Self {
        self.playground = Some(build);
        self
    }
    pub const fn with_a11y(mut self, notes: KeyNotes) -> Self {
        self.a11y = Some(notes);
        self
    }
    pub const fn with_platform(mut self, platform: PagePlatform) -> Self {
        self.platform = platform;
        self
    }
    /// Keyboard rows shown for this page.
    pub fn keyboard_notes(&self) -> KeyNotes {
        self.a11y.unwrap_or(GENERAL_KEYS)
    }
}

/// Name of a hot reload named state of page `id`: `gallery/<id>/<name>` (the
/// convention of the page scroll and of every `Signal::named` in the demos).
pub fn state_key(id: &str, name: &str) -> String {
    format!("gallery/{id}/{name}")
}

/// Keyboard rows that hold on every page.
pub const GENERAL_KEYS: KeyNotes = &[
    ("Tab / Shift+Tab", "Moves focus between controls"),
    ("Enter / Space", "Activate the focused control"),
    ("Ctrl+K", "Opens the gallery command palette"),
];

/// Keyboard rows shared by families of pages.
pub mod keys {
    use super::KeyNotes;
    pub const ACTIONS: KeyNotes = &[
        ("Tab / Shift+Tab", "Moves focus between buttons"),
        ("Enter / Space", "Activates the focused button"),
        ("Arrows", "Move within groups and toolbars (one Tab stop)"),
    ];
    pub const FIELDS: KeyNotes = &[
        ("Tab", "Enters and leaves each field"),
        ("Ctrl+A, Ctrl+C, Ctrl+V", "Select, copy and paste"),
        ("Arrows / Home / End", "Move the cursor in the text"),
        ("Escape", "Closes open suggestions and lists"),
    ];
    pub const CHOICE: KeyNotes = &[
        ("Space", "Toggles the focused option"),
        ("Arrows", "Change the group option or the slider value"),
        ("Home / End", "Minimum and maximum value"),
    ];
    pub const TABS: KeyNotes = &[
        ("Arrows", "Move between tabs and headers (roving)"),
        ("Enter / Space", "Activate the tab or open the section"),
        ("Home / End", "First and last tab"),
    ];
    pub const OVERLAYS: KeyNotes = &[
        ("Tab", "Stays trapped inside the open overlay"),
        ("Escape", "Closes and returns focus to the trigger"),
    ];
    pub const MENUS: KeyNotes = &[
        ("Enter / Down arrow", "Opens the menu"),
        ("Arrows", "Move through items and submenus"),
        ("Alt + letter", "Menu bar mnemonic"),
        ("Ctrl+K", "Opens the command palette"),
        ("Escape", "Closes the menu"),
    ];
    pub const DATA: KeyNotes = &[
        ("Arrows", "Move the active row (or cell)"),
        ("Page Up / Page Down", "One page at a time"),
        ("Space / Enter", "Select or open the item"),
        ("Right / Left arrow", "Expand and collapse tree nodes"),
    ];
    pub const CHARTS: KeyNotes = &[
        ("Tab", "Enters the chart"),
        ("Arrows", "Walk the hidden data table, point by point"),
        ("+ / -", "Zoom the scatter plot"),
    ];
    pub const NAVIGATION: KeyNotes = &[
        ("Arrows", "Move between destinations (roving)"),
        ("Enter / Space", "Choose the destination"),
        ("Escape", "Closes the open search"),
    ];
}
