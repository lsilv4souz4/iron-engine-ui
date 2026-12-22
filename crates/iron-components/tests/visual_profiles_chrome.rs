//! The visual profiles on the navigation, command, menu, window and notice
//! components: each takes its sizes from the theme, follows a change of
//! profile on a mounted instance and paints the first picture again when the
//! built-in profile comes back.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::NavDestination;
use iron_components::widgets::{
    BreadcrumbItem, Md3BlockUi, Md3Breadcrumb, Md3NavigationRail, Md3TitleBar,
};
use iron_controls::badge::{BadgeContent, Md3BadgedBox};
use iron_controls::inline_alert::{Md3InlineAlert, Severity};
use iron_controls::menus::menubar::{Md3MenuBar, MenuModel};
use iron_controls::status_bar::{Md3StatusBar, StatusItem};
use iron_controls::text::Md3Text;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use md3_design::{DesignConfig, ProfileKind};
use state_contract::Stage;

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

type Make = fn() -> Box<dyn Widget>;

fn rail() -> Md3NavigationRail {
    Md3NavigationRail::new(
        "Sections",
        vec![
            NavDestination::new("Home", "home"),
            NavDestination::new("Files", "folder"),
            NavDestination::new("Settings", "settings"),
        ],
    )
}

const ALL: [(&str, Make); 8] = [
    ("title bar", || Box::new(Md3TitleBar::new("Document"))),
    ("block ui", || {
        Box::new(Md3BlockUi::new(Md3Text::new("Body")))
    }),
    ("breadcrumb", || {
        Box::new(Md3Breadcrumb::new(vec![
            BreadcrumbItem::new("Home"),
            BreadcrumbItem::new("Files"),
            BreadcrumbItem::new("Report"),
        ]))
    }),
    ("rail", || Box::new(rail())),
    ("compact rail", || Box::new(rail().with_compact(true))),
    ("status bar", || {
        Box::new(
            Md3StatusBar::new()
                .with_leading(StatusItem::Text("Ready".to_owned().into()))
                .with_leading(StatusItem::Icon {
                    icon: "cloud_done",
                    text: Some("Saved".to_owned().into()),
                }),
        )
    }),
    ("inline alert", || {
        Box::new(Md3InlineAlert::new(Severity::Info, "Nothing to do"))
    }),
    ("badge", || {
        Box::new(Md3BadgedBox::new(
            Md3Text::new("Inbox"),
            BadgeContent::Count(7),
        ))
    }),
];

/// Box and primitives of `make()` laid out for the first time with `theme`.
fn fresh(
    make: Make,
    theme: &ThemeManager,
) -> (
    iron_engine_core::layout::engine::LayoutRect,
    Vec<iron_engine_core::scene::instance::GpuPrimitiveInstance>,
) {
    let stage = Stage::boxed(make(), theme);
    (stage.rect, stage.paint_all(theme))
}

#[test]
fn a_mounted_component_follows_the_profile_and_comes_back() {
    let first = theme_of(ProfileKind::Md3Default);
    for (name, make) in ALL {
        let stage = Stage::boxed(make(), &first);
        let (rect, picture) = (stage.rect, stage.paint_all(&first));
        let mut root = stage.root;
        for kind in [
            ProfileKind::Md3Glass,
            ProfileKind::Md3Crisp,
            ProfileKind::Md3Minimal,
        ] {
            let theme = theme_of(kind);
            let stage = Stage::boxed(root, &theme);
            // The instance that lived through the change is laid out as one
            // born with the profile: nothing sized at mount time is kept.
            let (new_rect, _) = fresh(make, &theme);
            assert_eq!(stage.rect, new_rect, "{name} in {kind:?}");
            let prims = stage.paint_all(&theme);
            let born = fresh(make, &theme).1;
            assert_eq!(prims.len(), born.len(), "{name} in {kind:?}");
            for (a, b) in prims.iter().zip(&born) {
                assert_eq!(a.bounds, b.bounds, "{name} in {kind:?}");
            }
            root = stage.root;
        }
        let back = Stage::boxed(root, &first);
        assert_eq!(back.rect, rect, "{name}");
        assert_eq!(back.paint_all(&first), picture, "{name}");
    }
}

#[test]
fn the_title_bar_and_the_status_bar_take_their_height_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let c = *theme.component_metrics();
        let bar = Stage::new(Md3TitleBar::new("Document"), &theme);
        assert_eq!(bar.rect.height, c.title_bar.height, "{kind:?}");
        let status = Stage::new(Md3StatusBar::new(), &theme);
        assert_eq!(status.rect.height, c.status_bar.height, "{kind:?}");
    }
}

#[test]
fn the_compact_rail_takes_its_width_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let stage = Stage::new(rail().with_compact(true), &theme);
        assert_eq!(
            stage.rect.width,
            theme.component_metrics().rail_compact.width,
            "{kind:?}"
        );
    }
}

#[test]
fn a_menu_bar_lays_out_in_every_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let stage = Stage::new(
            Md3MenuBar::new(vec![
                MenuModel::new("File", Vec::new()),
                MenuModel::new("Edit", Vec::new()),
            ]),
            &theme,
        );
        assert!(
            stage.rect.width > 0.0 && stage.rect.height > 0.0,
            "{kind:?}"
        );
    }
}
