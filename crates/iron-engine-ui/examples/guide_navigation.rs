//! Navigation guide: navigation bar, rail and drawer, tabs and menu bar.
//!
//! cargo run -p iron-engine-ui --example guide_navigation
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

fn destinos() -> Vec<NavDestination> {
    vec![
        NavDestination::new("Home", Md3IconPaths::HOME),
        NavDestination::new("Search", Md3IconPaths::SEARCH),
        NavDestination::new("Folders", Md3IconPaths::FOLDER),
    ]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Bottom bar (compact) and side rail (medium), with the same destination model.
    let bar = Md3NavigationBar::new("Main navigation", destinos());
    let rail = Md3NavigationRail::new("Side navigation", destinos());

    // Standard drawer, with a header and divider.
    let drawer = Md3NavigationDrawer::standard(
        "Menu",
        vec![
            DrawerEntry::Header("Spaces".to_owned()),
            DrawerEntry::Destination(NavDestination::new("Inbox", Md3IconPaths::HOME)),
            DrawerEntry::Divider,
            DrawerEntry::Destination(NavDestination::new("Settings", Md3IconPaths::SETTINGS)),
        ],
    );

    // Primary tabs with one panel per tab.
    let tabs = Md3Tabs::new(
        "Sections",
        vec![TabItem::new("Summary"), TabItem::new("Details")],
        TabsVariant::Primary,
    );
    let tab_view = Md3TabView::new(
        tabs,
        vec![
            Box::new(Md3Text::new("Summary content")),
            Box::new(Md3Text::new("Details content")),
        ],
    );

    let page = FlexContainer::col()
        .with_child(bar)
        .with_child(rail)
        .with_child(drawer)
        .with_child(tab_view);

    WinitApp::new("Guide: navigation", 800, 900)
        .with_root(Md3ScrollView::new(page))
        .run()
}
