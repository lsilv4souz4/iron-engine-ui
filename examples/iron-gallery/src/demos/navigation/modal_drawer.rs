//! Page "Modal drawer": a drawer that opens over the window.

use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    BadgeContent, ButtonVariant, DrawerController, DrawerEntry, Md3Button, Md3NavigationDrawer,
    NavDestination,
};
use md3_icons::Md3IconPaths;

use crate::catalog::GallerySection;
use crate::page::{keys, Page};

/// Playground: a modal drawer opened by the "Open" button, with a configurable badge and divider.
pub fn build_modal_drawer_playground() -> Box<dyn Widget> {
    let badge = Signal::new(true);
    let divider = Signal::new(true);
    let key = move || {
        (
            badge.try_get().unwrap_or(true),
            divider.try_get().unwrap_or(true),
        )
    };
    Playground::new(key, |&(badge, divider)| {
        let controller = DrawerController::new();
        let mut alerts = NavDestination::new(tr("Alerts"), Md3IconPaths::NOTIFICATIONS);
        if badge {
            alerts = alerts.with_badge(BadgeContent::Count(5));
        }
        let mut entries = vec![
            DrawerEntry::Header("Mail".into()),
            DrawerEntry::Destination(NavDestination::new(tr("Inbox"), Md3IconPaths::HOME)),
            DrawerEntry::Destination(alerts),
        ];
        if divider {
            entries.push(DrawerEntry::Divider);
        }
        entries.push(DrawerEntry::Destination(NavDestination::new(
            tr("Adjustments"),
            Md3IconPaths::SETTINGS,
        )));
        let open = controller.clone();
        let mut stage = FlexContainer::col();
        stage.add_child(
            Md3Button::new(tr("Open"), ButtonVariant::Filled).with_on_click(move || open.open()),
        );
        stage.add_child(Md3NavigationDrawer::modal(
            tr("Modal drawer"),
            entries,
            controller,
        ));
        Box::new(stage)
    })
    .switch(tr("Badge on Alerts"), badge)
    .switch(tr("Divider before Preferences"), divider)
    .code(move || {
        let (badge, divider) = key();
        let mut code = String::from(
            "let drawer = DrawerController::new();\nlet modal = Md3NavigationDrawer::modal(\n    \"Gaveta modal\",\n    vec![\n        DrawerEntry::Header(\"Mail\".into()),\n        DrawerEntry::Destination(NavDestination::new(\"Inbox\", Md3IconPaths::HOME)),\n        DrawerEntry::Destination(NavDestination::new(\"Alerts\", Md3IconPaths::NOTIFICATIONS)",
        );
        if badge {
            code.push_str(".with_badge(BadgeContent::Count(5))");
        }
        code.push_str("),\n");
        if divider {
            code.push_str("        DrawerEntry::Divider,\n");
        }
        code.push_str(
            "        DrawerEntry::Destination(NavDestination::new(\"Preferences\", Md3IconPaths::SETTINGS)),\n    ],\n    drawer.clone(),\n);\ndrawer.open();",
        );
        code
    })
    .build()
}

pub fn build_modal_drawer_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "The modal drawer opens over the window; Escape or the scrim closes it.",
    ));
    let controller = DrawerController::new();
    let text = status.signal();
    col.add_child(section(
        tr("Modal drawer"),
        tr("Open the drawer with the button; it closes when a destination is chosen."),
        Md3NavigationDrawer::modal(
            tr("Modal drawer"),
            vec![
                DrawerEntry::Header("Mail".into()),
                DrawerEntry::Destination(NavDestination::new(tr("Inbox"), Md3IconPaths::HOME)),
                DrawerEntry::Destination(
                    NavDestination::new("Alertas", Md3IconPaths::NOTIFICATIONS)
                        .with_badge(BadgeContent::Count(5)),
                ),
                DrawerEntry::Divider,
                DrawerEntry::Destination(NavDestination::new("Ajustes", Md3IconPaths::SETTINGS)),
            ],
            controller.clone(),
        )
        .with_on_selected(move |i| {
            text.set(if is_pt() {
                format!("Escolheu o destino {i}; a gaveta fechou.")
            } else {
                format!("Chose destination {i}; the drawer closed.")
            })
        }),
    ));
    let open = controller.clone();
    col.add_child(section(
        tr("Open"),
        "",
        Md3Button::new(tr("Open drawer"), ButtonVariant::Filled).with_on_click(move || open.open()),
    ));
    col.add_child(status);
    Box::new(col)
}

pub const PAGE: Page = Page::new("navigation_modal", build_modal_drawer_demo, GallerySection::Components,"Navigation","Modal drawer","Drawer over the window with scrim, trapped focus, Escape and closing when a destination is chosen.","let drawer = DrawerController::new();\nlet modal = Md3NavigationDrawer::modal(\n    \"Drawer\",\n    vec![\n        DrawerEntry::Header(\"Mail\".into()),\n        DrawerEntry::Destination(NavDestination::new(\"Inbox\", Md3IconPaths::HOME)),\n    ],\n    drawer.clone(),\n);\ndrawer.open();").with_a11y(keys::OVERLAYS).with_playground(build_modal_drawer_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn playground_drawer_opens_from_the_stage_button() -> Result<(), String> {
        let mut root = build_modal_drawer_playground();
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        let open = button_id(root.as_ref(), "Open").ok_or("Open button")?;
        f.click_id(&mut root, &mut manager, open);
        f.draw(&mut root);
        assert!(f.overlay_text.iter().any(|t| t.text == "Inbox"));
        Ok(())
    }
}
