//! A destination's badge is painted after its icon: in the flat paint every
//! icon of a layer comes after every shape of it, so the badge belongs to the
//! layer above, or to a later group of an ordered paint.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use crate::support::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use iron_engine_ui::widgets::{
    BadgeContent, DrawerController, DrawerEntry, Md3NavigationBar, Md3NavigationDrawer,
    Md3NavigationRail, NavDestination,
};

fn destinations() -> Vec<NavDestination> {
    vec![
        NavDestination::new("Inbox", "home"),
        NavDestination::new("Alerts", "bell").with_badge(BadgeContent::Count(12)),
    ]
}

fn entries() -> Vec<DrawerEntry> {
    destinations()
        .into_iter()
        .map(DrawerEntry::Destination)
        .collect()
}

#[test]
fn the_badge_of_a_bar_a_rail_and_a_drawer_lies_above_the_icon() {
    let roots: [(&str, Box<dyn Widget>); 3] = [
        (
            "bar",
            Box::new(Md3NavigationBar::new("Main", destinations())),
        ),
        (
            "rail",
            Box::new(Md3NavigationRail::new("Main", destinations())),
        ),
        (
            "drawer",
            Box::new(Md3NavigationDrawer::standard("Main", entries())),
        ),
    ];
    for (name, mut root) in roots {
        let frame = Frame::draw(&mut root, 480.0, 400.0);
        assert!(
            frame.text.iter().all(|t| t.text != "12"),
            "{name}: not in the layer of the icons"
        );
        assert!(frame.overlay_text.iter().any(|t| t.text == "12"), "{name}");
        assert_eq!(frame.overlay_instances.len(), 1, "{name}: one pill");
    }
}

#[test]
fn an_open_modal_drawer_paints_its_badges_in_a_later_group() {
    let controller = DrawerController::new();
    let mut drawer = Md3NavigationDrawer::modal("Main", entries(), controller.clone());
    controller.open();
    let window = LayoutRect::new(0.0, 0.0, 480.0, 400.0);
    std_layout(&mut drawer, 480.0).unwrap();
    assert!(settle(&mut drawer).is_some());
    let theme = ThemeManager::default();
    let (mut shapes, mut text) = (Vec::new(), Vec::new());
    drawer.render_overlay(window, window, &theme, &mut shapes);
    drawer.render_overlay_text(window, window, &theme, &mut text);
    let mut out = Vec::new();
    drawer.ordered_paint(window, window, &theme, &shapes, &text, true, &mut out);
    let [PaintCommand::Transform { commands, .. }] = out.as_slice() else {
        panic!("one group: {out:?}");
    };
    let at = |label: &str| {
        commands
            .iter()
            .position(|c| format!("{c:?}").contains(&format!("\"{label}\"")))
            .unwrap()
    };
    assert!(at("12") > at("Alerts"), "the badge comes after the rest");
}
