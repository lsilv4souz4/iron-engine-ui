//! `with_symbol(name)` on navigation destinations, tabs, chips and FAB.
//! With the embedded font, the symbol is drawn; without it, it falls back to the SVG icon.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::TextDrawCommand;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::Widget;
use iron_engine_ui::widgets::{
    DrawerEntry, FabMenuItem, Md3Chip, Md3Fab, Md3FabMenu, Md3NavigationBar, Md3NavigationDrawer,
    Md3NavigationRail, Md3Tabs, NavDestination, TabItem, TabsVariant,
};
use md3_icons::MaterialSymbolStyle;

const PLAY: char = '\u{e037}';
const PAUSE: char = '\u{e034}';

/// Checks that painting used the symbol (font available) or the SVG icon (fallback).
fn assert_symbol_or_icon(cmds: &[TextDrawCommand], codepoint: char, icon_path: &str) {
    if MaterialSymbolStyle::Outlined.is_available() {
        assert!(
            cmds.iter()
                .any(|c| c.material_symbol.map(|(ch, _)| ch) == Some(codepoint)),
            "symbol {codepoint:?} was not drawn: {cmds:?}"
        );
    } else {
        assert!(
            cmds.iter().any(|c| c.icon_path == Some(icon_path)),
            "SVG fallback {icon_path} was not drawn: {cmds:?}"
        );
    }
}

fn paint(widget: &dyn Widget, rect: LayoutRect) -> Vec<TextDrawCommand> {
    let mut out = Vec::new();
    widget.render_text(rect, rect, &ThemeManager::default(), &mut out);
    out
}

#[test]
fn nav_destination_takes_symbols_by_name() {
    let d = NavDestination::new("Home", "home")
        .with_symbol("play_arrow")
        .with_selected_symbol("pause");
    assert_eq!(d.symbol, Some(PLAY));
    assert_eq!(d.selected_symbol, Some(PAUSE));
    assert_eq!(d.symbol_style, MaterialSymbolStyle::Outlined);
    let unknown = NavDestination::new("x", "home").with_symbol("nao_existe");
    assert_eq!(unknown.symbol, None);
    let filled = NavDestination::new("x", "home").with_symbol_style(MaterialSymbolStyle::Rounded);
    assert_eq!(filled.symbol_style, MaterialSymbolStyle::Rounded);
}

#[test]
fn navigation_rail_draws_selected_symbol() {
    let rail = Md3NavigationRail::new(
        "nav",
        vec![
            NavDestination::new("A", "home")
                .with_symbol("play_arrow")
                .with_selected_symbol("pause"),
            NavDestination::new("B", "search").with_symbol("play_arrow"),
        ],
    );
    let cmds = paint(&rail, LayoutRect::new(0.0, 0.0, 80.0, 400.0));
    // The first destination is selected by default: it uses selected_symbol.
    assert_symbol_or_icon(&cmds, PAUSE, "home");
}

#[test]
fn navigation_bar_draws_symbol_with_fallback() {
    let bar = Md3NavigationBar::new(
        "bar",
        vec![NavDestination::new("A", "home").with_symbol("play_arrow")],
    );
    let cmds = paint(&bar, LayoutRect::new(0.0, 0.0, 360.0, 80.0));
    assert_symbol_or_icon(&cmds, PLAY, "home");
}

#[test]
fn navigation_drawer_draws_symbol_with_fallback() {
    let drawer = Md3NavigationDrawer::standard(
        "drawer",
        vec![DrawerEntry::Destination(
            NavDestination::new("A", "home").with_symbol("play_arrow"),
        )],
    );
    let cmds = paint(&drawer, LayoutRect::new(0.0, 0.0, 360.0, 600.0));
    assert_symbol_or_icon(&cmds, PLAY, "home");
}

#[test]
fn tab_item_takes_symbol_by_name() {
    let tab = TabItem::new("A").with_symbol("play_arrow");
    assert_eq!(tab.symbol, Some(PLAY));
    assert_eq!(TabItem::new("A").with_symbol("nao_existe").symbol, None);
}

#[test]
fn tabs_draw_symbol_with_fallback() {
    let tabs = Md3Tabs::new(
        "abas",
        vec![TabItem::new("A")
            .with_icon("home")
            .with_symbol("play_arrow")],
        TabsVariant::Primary,
    );
    let cmds = paint(&tabs, LayoutRect::new(0.0, 0.0, 360.0, 48.0));
    assert_symbol_or_icon(&cmds, PLAY, "home");
}

#[test]
fn chip_takes_leading_symbol_by_name() {
    let chip = Md3Chip::new("Filter").with_leading_symbol("play_arrow");
    assert_eq!(chip.leading_symbol(), Some(PLAY));
    assert_eq!(
        Md3Chip::new("x")
            .with_leading_symbol("nao_existe")
            .leading_symbol(),
        None
    );
}

#[test]
fn chip_draws_leading_symbol_with_fallback() {
    let chip = Md3Chip::new("Filter")
        .with_leading_icon("home")
        .with_leading_symbol("play_arrow");
    let cmds = paint(&chip, LayoutRect::new(0.0, 0.0, 200.0, 32.0));
    assert_symbol_or_icon(&cmds, PLAY, "home");
}

#[test]
fn fab_takes_symbol_by_name() {
    let fab = Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "New").with_symbol("add");
    assert_eq!(fab.symbol, Some('\u{e145}'));
    assert_eq!(fab.symbol_style, MaterialSymbolStyle::Outlined);
}

#[test]
fn fab_draws_symbol_with_fallback() {
    let fab = Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "New").with_symbol("play_arrow");
    let cmds = paint(&fab, LayoutRect::new(0.0, 0.0, 56.0, 56.0));
    assert_symbol_or_icon(&cmds, PLAY, md3_icons::Md3IconPaths::ADD);
}

#[test]
fn fab_menu_and_items_take_symbols_by_name() {
    let item = FabMenuItem::new("Play", "home").with_symbol("play_arrow");
    assert_eq!(item.symbol, Some(PLAY));
    let menu = Md3FabMenu::new("menu", "home", vec![item]).with_symbol("pause");
    let cmds = paint(&menu, LayoutRect::new(0.0, 0.0, 56.0, 56.0));
    assert_symbol_or_icon(&cmds, PAUSE, "home");
}
