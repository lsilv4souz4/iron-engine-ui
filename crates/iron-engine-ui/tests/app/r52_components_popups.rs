//! `has_open_popup` of the components that answer for a popup of
//! their own. A container among them also answers for the popups of its
//! children (`own || child_has_open_popup(self)`); the others hold no child
//! widget, so their own answer is the whole answer.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    DrawerController, FabMenuItem, Md3BottomSheet, Md3FabMenu, Md3NavigationDrawer, Md3SearchBar,
    Md3SideSheet, Md3Toolbar, SheetController,
};

fn open_fab() -> Md3FabMenu {
    Md3FabMenu::new(
        "R52 create",
        md3_icons::Md3IconPaths::ADD,
        vec![FabMenuItem::new("R52 note", md3_icons::Md3IconPaths::ADD)],
    )
    .with_expanded(true)
}

/// A popup open in the page under a standard sheet, or in an open sheet's
/// panel, is an open popup of the sheet. Before, a standard sheet answered
/// `false` whatever its page or panel had open.
#[test]
fn a_sheet_answers_for_the_popups_of_its_page_and_panel() {
    assert!(open_fab().has_open_popup(), "the probe popup is open");
    let page = Md3BottomSheet::standard(open_fab(), Md3Text::new("R52"), SheetController::new());
    assert!(page.has_open_popup(), "bottom sheet: a popup of its page");
    let page = Md3SideSheet::standard(open_fab(), Md3Text::new("R52"), SheetController::new());
    assert!(page.has_open_popup(), "side sheet: a popup of its page");

    let controller = SheetController::new();
    controller.expand();
    let panel = Md3BottomSheet::standard(Md3Text::new("R52"), open_fab(), controller);
    assert!(
        panel.has_open_popup(),
        "bottom sheet: a popup of its open panel"
    );

    let closed = Md3BottomSheet::standard(
        Md3Text::new("R52"),
        Md3Text::new("R52"),
        SheetController::new(),
    );
    assert!(!closed.has_open_popup(), "nothing open: no popup");
    let controller = SheetController::new();
    controller.expand();
    let modal = Md3BottomSheet::modal(Md3Text::new("R52"), Md3Text::new("R52"), controller);
    assert!(modal.has_open_popup(), "an open modal sheet is a popup");
}

/// The toolbar, the navigation drawer, the FAB menu and the search bar hold
/// no child widget (their menus, items and lists are drawn by them): their
/// own state is the whole answer, and it follows it.
#[test]
fn the_other_popup_owners_hold_no_child_and_answer_for_their_own_popup() {
    let toolbar = Md3Toolbar::new("R52 bar");
    let controller = DrawerController::new();
    let drawer = Md3NavigationDrawer::modal("R52 menu", Vec::new(), controller.clone());
    let fab = open_fab();
    let mut search = Md3SearchBar::new("R52 search");
    let leaves: [(&str, &dyn Widget); 4] = [
        ("toolbar", &toolbar),
        ("drawer", &drawer),
        ("fab menu", &fab),
        ("search", &search),
    ];
    for (what, widget) in leaves {
        assert!(widget.children().is_empty(), "{what} holds no child");
        assert!(
            widget.semantic_children().is_empty(),
            "{what} holds no semantic child"
        );
    }
    assert!(!toolbar.has_open_popup(), "toolbar: overflow menu closed");
    assert!(!drawer.has_open_popup(), "drawer: closed");
    controller.open();
    assert!(drawer.has_open_popup(), "drawer: open");
    assert!(fab.has_open_popup(), "fab menu: open");
    assert!(!search.has_open_popup(), "search: closed");
    search.set_expanded(true);
    assert!(search.has_open_popup(), "search: open");
}

/// The tooltip is its anchor's node through the one delegation
/// (`delegate_widget!`), so what the old structural list did not forward
/// reaches the anchor: its open popup, its focus scope, and finders see it.
/// Before, a tooltip around an open FAB menu answered `false`.
#[test]
fn a_tooltip_forwards_everything_to_its_anchor() {
    use iron_engine_ui::widgets::{Md3TooltipBox, TooltipContent};
    let anchor = open_fab();
    let anchor_id = anchor.id();
    let tooltip = Md3TooltipBox::new(anchor, TooltipContent::plain("R52 hint"));
    assert_eq!(tooltip.id(), anchor_id, "same node");
    assert!(tooltip.has_open_popup(), "the anchor's open menu");
    assert!(
        tooltip.keyboard_focus_scope().is_some(),
        "the anchor's focus scope"
    );
    let mut seen = Vec::new();
    tooltip.visit_children(&mut |child| seen.push(child.id()));
    assert_eq!(seen, vec![anchor_id], "finders see the anchor itself");
}
