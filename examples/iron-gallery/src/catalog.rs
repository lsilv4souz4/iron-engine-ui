//! Public API examples used by the gallery catalog.

use crate::i18n::tr;
use md3_icons::Md3IconPaths;

/// Top-level sections of the navigation rail (the home page is not one: it
/// has no catalog pages of its own).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GallerySection {
    Components,
    Animations,
    /// Typography, color and surfaces: the foundations every component uses.
    Foundations,
}
impl GallerySection {
    pub const ALL: [GallerySection; 3] = [
        GallerySection::Components,
        GallerySection::Animations,
        GallerySection::Foundations,
    ];
    pub fn title(self) -> &'static str {
        match self {
            GallerySection::Components => tr("Components"),
            GallerySection::Animations => tr("Animations"),
            GallerySection::Foundations => tr("Foundations"),
        }
    }
    /// SVG icon (drawn on the web build too, which has no symbol fonts).
    pub fn icon(self) -> &'static str {
        match self {
            GallerySection::Components => Md3IconPaths::WIDGETS,
            GallerySection::Animations => Md3IconPaths::ANIMATION,
            GallerySection::Foundations => Md3IconPaths::PALETTE,
        }
    }
    /// First page shown when the section opens for the first time.
    pub fn first_page(self) -> &'static str {
        match self {
            GallerySection::Components => "buttons",
            GallerySection::Animations => "springs",
            GallerySection::Foundations => "theme-editor",
        }
    }
}

/// The pages people open most, in the order the home page lists them.
pub const MOST_USED: &[&str] = &[
    "buttons",
    "inputs",
    "modal",
    "menus",
    "data_r9",
    "tabs",
    "lists",
    "charts_r9",
    "selection",
    "navigation_components",
];

/// Pages with the most recent work of the engine (home "What's new").
pub const RECENT_PAGES: &[&str] = &["data_r9", "menus", "layout_flex", "interop"];

/// Icon of a category on the home page, so tiles differ from one another.
pub fn category_icon(category: &str) -> &'static str {
    match category {
        "Actions" => Md3IconPaths::ADD,
        "Text input" => Md3IconPaths::EDIT,
        "Selection and values" => Md3IconPaths::CHECK_BOX,
        "Navigation" => Md3IconPaths::MENU,
        "Menus" => Md3IconPaths::MORE_VERT,
        "Overlays" => Md3IconPaths::FILTER_NONE,
        "Feedback and progress" => Md3IconPaths::NOTIFICATIONS,
        "Containment" => Md3IconPaths::FOLDER,
        "Layout" => Md3IconPaths::CROP_SQUARE,
        "Data" => Md3IconPaths::FOLDER_OPEN,
        "Documents and code" => Md3IconPaths::CODE,
        "Media and icons" => Md3IconPaths::FAVORITE,
        "Charts and drawing" => Md3IconPaths::SHARE,
        _ => Md3IconPaths::WIDGETS,
    }
}

/// Words people search for a page that its title does not contain.
pub fn search_synonyms(id: &str) -> &'static [&'static str] {
    match id {
        "buttons" => &["button", "botao", "fab"],
        "icon_buttons" => &["icon button", "toggle"],
        "inputs" => &["input", "text field", "textfield", "campo", "formulario"],
        "selection" => &["checkbox", "switch", "chip", "toggle"],
        "radio" => &["radio button"],
        "sliders" => &["slider", "range"],
        "pickers" => &["date picker", "color picker", "time picker", "calendario"],
        "date_range" => &["date range", "calendario"],
        "date_limits" => &["calendar", "calendario", "hebrew", "islamic", "min date"],
        "modal" => &["dialog", "dialogo", "alert"],
        "bottom_sheet" => &["bottom sheet", "sheet"],
        "side_sheet" => &["side sheet", "sheet"],
        "tabs" => &["tab", "aba"],
        "lists" => &["list", "lista"],
        "data_r9" => &["table", "grid", "tabela", "tree", "treegrid"],
        "surfaces" => &["card", "cartao"],
        "menus" => &["menu", "tooltip", "dica"],
        "menus_r9" => &["menubar", "command palette"],
        "charts_r9" => &["chart", "grafico"],
        "navigation_components" => &["navigation bar", "rail", "drawer"],
        "search" => &["search"],
        "icons" => &["icon", "icone"],
        "feedback" => &["progress", "spinner"],
        "theme-editor" => &["theme", "tema"],
        _ => &[],
    }
}

/// One line about each category, for the home page cards.
pub fn category_blurb(category: &str) -> &'static str {
    match category {
        "Get started" => tr("First program and coverage by platform."),
        "Actions" => tr("Buttons, FABs, groups and toolbars."),
        "Text input" => tr("Text, password and OTP fields, files, dictation and search."),
        "Selection and values" => {
            tr("Radio, switch, checkbox, chips, sliders and color, date and range pickers.")
        }
        "Navigation" => tr("Bar, rail, drawer, scaffold and tabs."),
        "Menus" => tr("Action menu, tooltip, menu bar and command palette."),
        "Overlays" => tr("Dialog, bottom and side sheets, popover, confirmation and snackbar."),
        "Feedback and progress" => tr("Progress indicators, badges and background work."),
        "Containment" => tr("Cards, accordion, panels, stepper, scrolling and docking."),
        "Layout" => tr("Rows, columns, positioning and the engine's own flexbox."),
        "Data" => tr("Virtual lists, grid and tree, table with sorting and paging."),
        "Documents and code" => {
            tr("Rich text, Markdown, document editor, syntax highlighting and diffs.")
        }
        "Media and icons" => tr("Material and vector icons, images, avatars and image formats."),
        "Charts and drawing" => {
            tr("Line, area, bar, scatter and pie charts; 2D canvas and 3D scene.")
        }
        "Screen patterns" => tr("Ready-made app parts, settings screen, chat and questionnaire."),
        "Integration" => tr("WebView, MCP, security, JSON interop, clipboard."),
        "Rendering" => tr("Glyph atlas, tile damage and YUV video."),
        "Physics and curves" => tr("Springs, curves, fling, timers and animated transforms."),
        "States and shapes" => tr("Ripple, interaction states, shape morph and carousel."),
        "Choreography" => {
            tr("Timelines, keyframes, cascade, scrolling, vector and text in motion.")
        }
        "Typography and text" => tr("Geist and Roboto, type scale and CSS-style text."),
        "Color and theme" => tr("Theme editor, color from an image, scoped theme and OKLCH color."),
        "Shape and surface" => tr("G2 continuous corners, optical materials, glass and box style."),
        _ => "",
    }
}

use crate::page::Page;
/// The catalog entries are the page descriptors themselves.
pub type CatalogItem = Page;
/// Fixed navigation order of the component and foundation categories.
/// Categories not listed here (the animation section) keep their order of
/// first appearance, after the listed ones.
pub const CATEGORY_ORDER: &[&str] = &[
    "Actions",
    "Text input",
    "Selection and values",
    "Navigation",
    "Menus",
    "Overlays",
    "Feedback and progress",
    "Containment",
    "Layout",
    "Data",
    "Documents and code",
    "Media and icons",
    "Charts and drawing",
    "Screen patterns",
    "Integration",
    "Rendering",
    "Get started",
    "Typography and text",
    "Color and theme",
    "Shape and surface",
];
/// Categories of `section` in navigation order.
pub fn ordered_categories(catalog: &[CatalogItem], section: GallerySection) -> Vec<&'static str> {
    let mut categories: Vec<&'static str> = Vec::new();
    for item in catalog.iter().filter(|i| i.section == section) {
        if !categories.contains(&item.category) {
            categories.push(item.category);
        }
    }
    let rank = |c: &&str| {
        CATEGORY_ORDER
            .iter()
            .position(|o| o == c)
            .unwrap_or(CATEGORY_ORDER.len())
    };
    categories.sort_by_key(rank);
    categories
}
/// Every registered page, in registry order (desktop and web alike).
pub fn get_catalog() -> Vec<CatalogItem> {
    crate::registry::PAGES.to_vec()
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Every listed page sits in its own category, and the component
    /// categories follow the fixed navigation order.
    #[test]
    fn pages_have_coherent_categories() -> Result<(), String> {
        let catalog = get_catalog();
        for (id, category) in [
            ("inputs", "Text input"),
            ("specialized_inputs", "Text input"),
            ("containment", "Containment"),
            ("overlays_r9", "Overlays"),
            ("menus_r9", "Menus"),
            ("data_r9", "Data"),
            ("media_r9", "Media and icons"),
            ("charts_r9", "Charts and drawing"),
            ("typography", "Typography and text"),
        ] {
            let item = catalog
                .iter()
                .find(|i| i.id == id)
                .ok_or_else(|| format!("missing page {id}"))?;
            assert_eq!(item.category, category, "{id}");
        }
        // Components then Foundations walk the fixed order end to end.
        let mut ordered = ordered_categories(&catalog, GallerySection::Components);
        ordered.extend(ordered_categories(&catalog, GallerySection::Foundations));
        assert_eq!(ordered, CATEGORY_ORDER.to_vec());
        Ok(())
    }

    /// Every id the home page and the section defaults name is a real page
    /// of the right section, and every category has a home-card line.
    #[test]
    fn home_lists_and_section_defaults_name_real_pages() -> Result<(), String> {
        let catalog = get_catalog();
        let find = |id: &str| {
            catalog
                .iter()
                .find(|i| i.id == id)
                .ok_or_else(|| format!("missing page {id}"))
        };
        for id in MOST_USED.iter().chain(RECENT_PAGES) {
            find(id)?;
        }
        for section in GallerySection::ALL {
            assert_eq!(find(section.first_page())?.section, section);
        }
        for item in &catalog {
            assert!(
                !category_blurb(item.category).is_empty(),
                "{}",
                item.category
            );
            assert!(!item.keyboard_notes().is_empty());
        }
        Ok(())
    }
}

#[cfg(test)]
mod taxonomy_tests {
    use super::*;
    use std::collections::BTreeMap;

    /// One concept per category, no category with a single page, and no page
    /// carrying the name of its category (which produced the breadcrumb
    /// "Fields › Fields" and the home tile "Data · Data").
    #[test]
    fn taxonomy_has_no_homonyms_and_no_single_page_categories() {
        let catalog = get_catalog();
        let mut per_category: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for item in &catalog {
            assert_ne!(
                item.title, item.category,
                "{}: title repeats the category",
                item.id
            );
            per_category.entry(item.category).or_default().push(item.id);
        }
        for (category, ids) in &per_category {
            assert!(ids.len() >= 2, "{category} has a single page: {ids:?}");
            assert!(
                !category_blurb(category).is_empty(),
                "{category} has no blurb"
            );
        }
        // Components and Foundations walk the fixed order; the animation
        // categories keep their order of first appearance.
        let mut listed: Vec<&str> = catalog
            .iter()
            .filter(|i| i.section != GallerySection::Animations)
            .map(|i| i.category)
            .collect();
        listed.sort_unstable();
        listed.dedup();
        let mut expected = CATEGORY_ORDER.to_vec();
        expected.sort_unstable();
        assert_eq!(listed, expected);
        // Every page keeps its id: links, probes and telemetry stay valid.
        assert_eq!(catalog.len(), 97);
    }

    /// One sentence that fits the home tiles and the page header.
    #[test]
    fn descriptions_are_one_short_sentence() {
        for item in get_catalog() {
            let d = item.description;
            assert!(d.chars().count() <= 100, "{}: {d}", item.id);
            assert!(d.ends_with('.') && !d.contains(';'), "{}: {d}", item.id);
        }
    }
}
