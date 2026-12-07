//! Page "Bar, rail and drawer": standard navigation bar, rail and drawer.
//!
//! The example has sections (bar, bar with the icon beside the label, rail
//! and drawer). The playground sets the number of destinations, the style
//! and the icon placement.

use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_SECTION};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    BadgeContent, DrawerEntry, Md3NavigationBar, Md3NavigationDrawer, Md3NavigationRail,
    NavDestination, NavigationBarStyle,
};
use md3_icons::Md3IconPaths;

use crate::catalog::GallerySection;
use crate::page::{keys, Page};

fn destinations() -> Vec<NavDestination> {
    vec![
        NavDestination::new(tr("Home"), Md3IconPaths::HOME),
        NavDestination::new(tr("Favorites"), Md3IconPaths::FAVORITE_BORDER)
            .with_selected_icon(Md3IconPaths::FAVORITE)
            .with_badge(BadgeContent::Dot),
        NavDestination::new(tr("Alerts"), Md3IconPaths::NOTIFICATIONS)
            .with_badge(BadgeContent::Count(12)),
        NavDestination::new(tr("Profile"), Md3IconPaths::PERSON),
    ]
}

pub fn build_navigation_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "Select a destination; arrow keys move focus, Enter selects.",
    ));
    let text = status.signal();
    col.add_child(section(
        tr("Navigation bar (icon above the label)"),
        "",
        Md3NavigationBar::new(tr("Main bar"), destinations()).with_on_selected(move |i| {
            text.set(if is_pt() {
                format!("Barra: destino {i}")
            } else {
                format!("Bar: destination {i}")
            });
        }),
    ));
    let text = status.signal();
    col.add_child(section(
        tr("Bar with the icon beside the label"),
        "",
        Md3NavigationBar::new(tr("Horizontal bar"), destinations())
            .with_bar_style(NavigationBarStyle::IconStart)
            .with_selected(2)
            .with_on_selected(move |i| {
                text.set(if is_pt() {
                    format!("Barra horizontal: destino {i}")
                } else {
                    format!("Horizontal bar: destination {i}")
                })
            }),
    ));
    let mut row = FlexContainer::row();
    row.style.gap_col = CssValue::Dp(16.0);
    row.style.height = CssValue::Dp(300.0);
    row.style.min_height = CssValue::Dp(300.0);
    let (a, b) = (status.signal(), status.signal());
    row.add_child(
        Md3NavigationRail::new(tr("Rail"), destinations())
            .with_menu_button(true)
            .with_on_selected(move |i| {
                a.set(if is_pt() {
                    format!("Trilho: destino {i}")
                } else {
                    format!("Rail: destination {i}")
                })
            })
            .with_on_expanded_change(move |e| {
                b.set(if is_pt() {
                    format!("Trilho expandido = {e}")
                } else {
                    format!("Rail expanded = {e}")
                })
            }),
    );
    let text = status.signal();
    row.add_child(
        Md3NavigationDrawer::standard(
            tr("Drawer"),
            vec![
                DrawerEntry::Header(tr("Mailboxes").into()),
                DrawerEntry::Destination(NavDestination::new(tr("Inbox"), Md3IconPaths::HOME)),
                DrawerEntry::Destination(
                    NavDestination::new(tr("Favorites"), Md3IconPaths::FAVORITE_BORDER)
                        .with_badge(BadgeContent::Count(3)),
                ),
                DrawerEntry::Divider,
                DrawerEntry::Header(tr("Labels").into()),
                DrawerEntry::Destination(NavDestination::new(tr("Folders"), Md3IconPaths::FOLDER)),
                DrawerEntry::Destination(
                    NavDestination::new(tr("Archived"), Md3IconPaths::DELETE).with_disabled(true),
                ),
            ],
        )
        .with_on_selected(move |i| {
            text.set(if is_pt() {
                format!("Gaveta: destino {i}")
            } else {
                format!("Drawer: destination {i}")
            })
        }),
    );
    let mut rail_and_drawer = column(GAP_SECTION);
    rail_and_drawer.add_child(row);
    col.add_child(section(
        tr("Collapsed/expanded rail (menu button) and standard drawer"),
        "",
        rail_and_drawer,
    ));
    let mut compact = FlexContainer::row();
    compact.style.height = CssValue::Dp(300.0);
    compact.style.min_height = CssValue::Dp(300.0);
    let (a, b) = (status.signal(), status.signal());
    compact.add_child(
        Md3NavigationRail::new(tr("Compact rail"), destinations())
            .with_compact(true)
            .with_menu_button(true)
            .with_on_selected(move |i| {
                a.set(if is_pt() {
                    format!("Trilho compacto: destino {i}")
                } else {
                    format!("Compact rail: destination {i}")
                })
            })
            .with_on_expanded_change(move |e| {
                b.set(if is_pt() {
                    format!("Trilho compacto expandido = {e}")
                } else {
                    format!("Compact rail expanded = {e}")
                })
            }),
    );
    col.add_child(section(
        tr("Compact rail (icons only, 56 dp)"),
        tr("The label becomes a tooltip on hover and keyboard focus and stays the accessible name; the menu button expands the rail with labels."),
        compact,
    ));
    col.add_child(status);
    Box::new(col)
}

/// Playground: number of destinations, style and icon beside the label.
pub fn build_navigation_playground() -> Box<dyn Widget> {
    let count = Signal::new(3usize);
    let icon_start = Signal::new(false);
    let key = move || {
        (
            count.try_get().unwrap_or(3),
            icon_start.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(count, icon_start)| {
        let mut bar = Md3NavigationBar::new(
            tr("Main bar"),
            destinations().into_iter().take(count + 2).collect(),
        );
        if icon_start {
            bar = bar.with_bar_style(NavigationBarStyle::IconStart);
        }
        Box::new(bar)
    })
    .select(tr("Destinations"), &["2", "3", "4"], count)
    .switch(tr("Icon beside the label"), icon_start)
    .code(move || {
        let (count, icon_start) = key();
        let mut code = format!(
            "let bar = Md3NavigationBar::new(\n    \"Main\",\n    vec![/* {} destinations */],\n)",
            count + 2
        );
        if icon_start {
            code.push_str("\n    .with_style(NavigationBarStyle::IconStart)");
        }
        code.push(';');
        code
    })
    .build()
}

pub const PAGE: Page = Page::new("navigation_components", build_navigation_demo, GallerySection::Components,"Navigation","Bar, rail and drawer","Navigation bar, collapsed or expanded rail and standard drawer, with badges and indicator.","let bar = Md3NavigationBar::new(\n    \"Main\",\n    vec![\n        NavDestination::new(\"Home\", Md3IconPaths::HOME),\n        NavDestination::new(\"Alerts\", Md3IconPaths::NOTIFICATIONS)\n            .with_badge(BadgeContent::Count(12)),\n    ],\n)\n.with_on_selected(|i| println!(\"{i}\"));\nlet rail = Md3NavigationRail::new(\"Rail\", vec![NavDestination::new(\"Home\", Md3IconPaths::HOME)])\n    .with_menu_button(true);\nlet compact = Md3NavigationRail::new(\"Rail\", destinations).with_compact(true);").with_a11y(keys::NAVIGATION).with_playground(build_navigation_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::find_id;
    use iron_engine_ui::core::widget::{render_widget_tree, RenderOutput, TextDrawCommand};
    use iron_engine_ui::js::events::DomEvent;
    use iron_engine_ui::layout::LayoutEngine;
    use iron_engine_ui::prelude::*;
    use std::collections::HashMap;

    /// A frame tall enough for the whole page: (overlay text, boxes).
    fn draw(root: &mut Box<dyn Widget>) -> (Vec<TextDrawCommand>, HashMap<WidgetId, LayoutRect>) {
        let (mut overlay_text, mut boxes) = (Vec::new(), HashMap::new());
        render_widget_tree(
            root,
            &mut LayoutEngine::new(),
            &CssContext::new(1280.0, 2400.0),
            &ThemeManager::default(),
            1280.0,
            2400.0,
            &mut RenderOutput::new(
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
                &mut overlay_text,
                &mut Vec::new(),
                &mut boxes,
            ),
        );
        root.update_layout_boxes(&boxes);
        (overlay_text, boxes)
    }

    /// The page shows the compact rail at 56 dp; hovering a destination
    /// shows its label as a tooltip, and the page is idle at rest.
    #[test]
    fn compact_rail_example_is_56_dp_and_shows_the_label_as_tooltip() -> Result<(), String> {
        let mut root = build_navigation_demo();
        let id = find_id::<Md3NavigationRail>(root.as_ref(), |r| r.is_compact());
        let id = id.ok_or("compact rail missing")?;
        let (overlay, boxes) = draw(&mut root);
        let rect = boxes[&id];
        assert!((rect.width - 56.0).abs() < 0.5, "width {}", rect.width);
        assert!(!overlay.iter().any(|t| t.text == "Favorites"));
        let item = iron_engine_ui::core::widget::find_widget(root.as_ref(), id)
            .and_then(|w| w.as_any().downcast_ref::<Md3NavigationRail>())
            .map(|r| r.item_rects(rect)[1]);
        let item = item.ok_or("no items")?;
        root.dispatch_event_to_target(
            id,
            &DomEvent::pointer_move(item.x + item.width * 0.5, item.y + item.height * 0.5),
            rect,
        );
        let (overlay, _) = draw(&mut root);
        let tip = overlay.iter().find(|t| t.text == "Favorites");
        assert!(
            tip.is_some_and(|t| t.x >= rect.x + rect.width),
            "tooltip beside the rail"
        );
        assert!((0..20).any(|_| !root.tick(1.0)), "the page settles");
        assert!(!root.tick(1.0), "idle at rest");
        Ok(())
    }
}
