//! "FAB menu and toolbar" page of the Actions family.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    FabMenuItem, FabMenuLayout, Md3FabMenu, Md3FloatingToolbar, ToolbarAction, ToolbarOrientation,
    ToolbarVariant,
};
use md3_icons::Md3IconPaths;

pub fn build_fab_toolbar_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr("Open the FAB menu; pick a toolbar action."));
    let (a, b) = (status.signal(), status.signal());
    col.add_child(section(
        "FAB menu",
        "",
        Md3FabMenu::new(
            tr("Create"),
            Md3IconPaths::ADD,
            vec![
                FabMenuItem::new(tr("Document"), Md3IconPaths::EDIT),
                FabMenuItem::new(tr("Folder"), Md3IconPaths::FOLDER),
                FabMenuItem::new(tr("Photo"), Md3IconPaths::PERSON).with_disabled(true),
            ],
        )
        .with_on_select(move |i| a.set(format!("FAB menu: item {i}")))
        .with_on_expanded_change(move |e| {
            b.set(if is_pt() {
                format!("FAB menu aberto = {e}")
            } else {
                format!("FAB menu open = {e}")
            })
        }),
    ));
    let a = status.signal();
    col.add_child(section(
        tr("Radial FAB menu"),
        tr("Round icon-only items in an arc around the FAB: FabMenuLayout::Radial."),
        Md3FabMenu::new(
            tr("Share"),
            Md3IconPaths::ADD,
            vec![
                FabMenuItem::new(tr("Edit"), Md3IconPaths::EDIT),
                FabMenuItem::new(tr("Folder"), Md3IconPaths::FOLDER),
                FabMenuItem::new(tr("Person"), Md3IconPaths::PERSON),
            ],
        )
        .with_layout(FabMenuLayout::Radial)
        .with_on_select(move |i| {
            a.set(if is_pt() {
                format!("FAB circular: item {i}")
            } else {
                format!("Radial FAB: item {i}")
            })
        }),
    ));
    let (a, t, f) = (status.signal(), status.signal(), status.signal());
    col.add_child(section(
        tr("Horizontal floating toolbar (standard) with FAB"),
        "",
        crate::demos::common::wide_control(
            Md3FloatingToolbar::new(
                tr("Editing"),
                vec![
                    ToolbarAction::new(tr("Edit"), Md3IconPaths::EDIT),
                    ToolbarAction::new(tr("Favorite"), Md3IconPaths::FAVORITE_BORDER)
                        .toggleable(false),
                    ToolbarAction::new(tr("Share"), Md3IconPaths::SHARE),
                    ToolbarAction::new(tr("Delete"), Md3IconPaths::DELETE).with_disabled(true),
                ],
            )
            .with_fab(Md3IconPaths::ADD, tr("New"))
            .with_on_action(move |i| {
                a.set(if is_pt() {
                    format!("Toolbar: ação {i}")
                } else {
                    format!("Toolbar: action {i}")
                })
            })
            .with_on_toggle(move |i, on| {
                t.set(if is_pt() {
                    format!("Toolbar: alternou {i} = {on}")
                } else {
                    format!("Toolbar: toggled {i} = {on}")
                })
            })
            .with_on_fab(move || f.set("Toolbar: FAB".to_string())),
        ),
    ));
    let mut row = wrap_row(24.0);
    row.add_child(
        Md3FloatingToolbar::new(
            tr("Vibrant"),
            vec![
                ToolbarAction::new(tr("Edit"), Md3IconPaths::EDIT),
                ToolbarAction::new(tr("Favorite"), Md3IconPaths::FAVORITE_BORDER).toggleable(true),
            ],
        )
        .with_variant(ToolbarVariant::Vibrant),
    );
    row.add_child(
        Md3FloatingToolbar::new(
            tr("Collapsed"),
            vec![ToolbarAction::new(tr("Edit"), Md3IconPaths::EDIT)],
        )
        .with_fab(Md3IconPaths::ADD, tr("New"))
        .with_expanded(false),
    );
    row.add_child(
        Md3FloatingToolbar::new(
            "Vertical",
            vec![
                ToolbarAction::new(tr("Edit"), Md3IconPaths::EDIT),
                ToolbarAction::new(tr("Share"), Md3IconPaths::SHARE),
                ToolbarAction::new(tr("More"), Md3IconPaths::MORE_VERT),
            ],
        )
        .with_orientation(ToolbarOrientation::Vertical),
    );
    col.add_child(section(
        tr("Vibrant, collapsed (FAB only) and vertical"),
        "",
        row,
    ));
    col.add_child(status);
    Box::new(col)
}

const COMPONENT_OPTIONS: [&str; 3] = ["FAB menu", "Horizontal toolbar", "Vertical toolbar"];

/// Playground: FAB menu or floating toolbar (horizontal/vertical), with the
/// vibrant variant for the toolbar.
pub fn build_fab_toolbar_playground() -> Box<dyn Widget> {
    let component = Signal::new(0usize);
    let vibrant = Signal::new(false);
    let expanded = Signal::new(false);
    let key = move || {
        (
            component.try_get().unwrap_or(0),
            vibrant.try_get().unwrap_or(false),
            expanded.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(component, vibrant, expanded)| {
        if component == 0 {
            return Box::new(
                Md3FabMenu::new(
                    tr("Create"),
                    Md3IconPaths::ADD,
                    vec![
                        FabMenuItem::new(tr("Document"), Md3IconPaths::EDIT),
                        FabMenuItem::new(tr("Folder"), Md3IconPaths::FOLDER),
                    ],
                )
                .with_expanded(expanded),
            );
        }
        let actions = vec![
            ToolbarAction::new(tr("Edit"), Md3IconPaths::EDIT),
            ToolbarAction::new(tr("Favorite"), Md3IconPaths::FAVORITE_BORDER).toggleable(false),
            ToolbarAction::new(tr("Share"), Md3IconPaths::SHARE),
        ];
        let mut toolbar = Md3FloatingToolbar::new(tr("Editing"), actions).with_fab(Md3IconPaths::ADD, tr("New"));
        if component == 2 {
            toolbar = toolbar.with_orientation(ToolbarOrientation::Vertical);
        }
        if vibrant {
            toolbar = toolbar.with_variant(ToolbarVariant::Vibrant);
        }
        Box::new(toolbar)
    })
    .select(tr("Component"), &COMPONENT_OPTIONS.map(tr), component)
    .switch(tr("Vibrant (toolbar)"), vibrant)
    .switch(tr("Start open (menu)"), expanded)
    .code(move || {
        let (component, vibrant, expanded) = key();
        if component == 0 {
            let open = if expanded { "\n.with_expanded(true)" } else { "" };
            return format!("let menu = Md3FabMenu::new(\n    \"Create\",\n    Md3IconPaths::ADD,\n    vec![\n        FabMenuItem::new(\"Document\", Md3IconPaths::EDIT),\n        FabMenuItem::new(\"Folder\", Md3IconPaths::FOLDER),\n    ],\n){open};");
        }
        let orientation = if component == 2 {
            "\n    .with_orientation(ToolbarOrientation::Vertical)"
        } else {
            ""
        };
        let variant = if vibrant {
            "\n    .with_variant(ToolbarVariant::Vibrant)"
        } else {
            ""
        };
        format!(
            "let toolbar = Md3FloatingToolbar::new(\n    \"Editing\",\n    vec![\n        ToolbarAction::new(\"Edit\", Md3IconPaths::EDIT),\n        ToolbarAction::new(\"Share\", Md3IconPaths::SHARE),\n    ],\n)\n.with_fab(Md3IconPaths::ADD, \"New\"){orientation}{variant};"
        )
    })
    .build()
}

pub const PAGE: Page = Page::new("fab_toolbar",build_fab_toolbar_demo,GallerySection::Components,"Actions","FAB menu and toolbar","FAB that opens an action menu, plus horizontal, vertical, vibrant and collapsible floating toolbars.","let menu = Md3FabMenu::new(\n    \"Create\",\n    Md3IconPaths::ADD,\n    vec![FabMenuItem::new(\"Document\", Md3IconPaths::EDIT)],\n)\n.with_on_select(|i| println!(\"{i}\"));\nlet toolbar = Md3FloatingToolbar::new(\n    \"Editing\",\n    vec![ToolbarAction::new(\"Edit\", Md3IconPaths::EDIT).toggleable(false)],\n)\n.with_fab(Md3IconPaths::ADD, \"New\");").with_a11y(keys::ACTIONS).with_playground(build_fab_toolbar_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_builds_and_lays_out_the_toolbar() {
        let mut root = build_fab_toolbar_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(!f.boxes.is_empty());
    }
}
