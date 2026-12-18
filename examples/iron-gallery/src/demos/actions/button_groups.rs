//! "Button groups" page of the Actions family: standard group, connected group and split button.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_INLINE};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, IconButtonSize, Md3ButtonGroup,
    Md3SplitButton, SplitButtonVariant,
};
use md3_icons::Md3IconPaths;

pub fn build_button_groups_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "Press a button of the standard group: it grows and its neighbors give way.",
    ));

    let mut standard = column(GAP_INLINE);
    let text = status.signal();
    standard.add_child(
        Md3ButtonGroup::new(
            tr("Editing"),
            vec![
                ButtonGroupItem::text(tr("Cut")),
                ButtonGroupItem::text(tr("Copy")),
                ButtonGroupItem::text(tr("Paste")),
            ],
            ButtonGroupVariant::Standard,
        )
        .with_on_click(move |i| {
            text.set(if is_pt() {
                format!("Ação {i}")
            } else {
                format!("Action {i}")
            })
        }),
    );
    let text = status.signal();
    standard.add_child(
        Md3ButtonGroup::new(
            tr("View"),
            vec![
                ButtonGroupItem::icon(Md3IconPaths::HOME, tr("Home")),
                ButtonGroupItem::icon(Md3IconPaths::FOLDER, tr("Folders")),
                ButtonGroupItem::icon(Md3IconPaths::SETTINGS, tr("Settings")),
            ],
            ButtonGroupVariant::Standard,
        )
        .with_size(IconButtonSize::Medium)
        .with_selection(ButtonGroupSelection::Single)
        .with_selected_indices(vec![0])
        .with_on_change(move |s| {
            text.set(if is_pt() {
                format!("Visualização: {s:?}")
            } else {
                format!("View: {s:?}")
            })
        }),
    );
    col.add_child(section(tr("Standard group (actions)"), "", standard));

    let mut connected = column(GAP_INLINE);
    let text = status.signal();
    connected.add_child(
        Md3ButtonGroup::new(
            tr("Period"),
            vec![
                ButtonGroupItem::text(tr("Day")),
                ButtonGroupItem::text(tr("Week")),
                ButtonGroupItem::text(tr("Month")),
                ButtonGroupItem::text(tr("Year")),
            ],
            ButtonGroupVariant::Connected,
        )
        .with_selection(ButtonGroupSelection::Single)
        .with_selected_indices(vec![1])
        .with_on_change(move |s| {
            text.set(if is_pt() {
                format!("Período: {s:?}")
            } else {
                format!("Period: {s:?}")
            })
        }),
    );
    let text = status.signal();
    connected.add_child(
        Md3ButtonGroup::new(
            tr("Formatting"),
            vec![
                ButtonGroupItem::icon(Md3IconPaths::EDIT, tr("Edit")),
                ButtonGroupItem::icon(Md3IconPaths::FAVORITE, tr("Add to favorites")),
                ButtonGroupItem::icon(Md3IconPaths::SHARE, tr("Share")),
            ],
            ButtonGroupVariant::Connected,
        )
        .with_selection(ButtonGroupSelection::Multi)
        .with_on_change(move |s| {
            text.set(if is_pt() {
                format!("Formatação: {s:?}")
            } else {
                format!("Formatting: {s:?}")
            })
        }),
    );
    col.add_child(section(
        tr("Connected group (single and multiple selection)"),
        "",
        connected,
    ));

    let mut splits = wrap_row(12.0);
    for (name, variant) in [
        ("Filled", SplitButtonVariant::Filled),
        ("Tonal", SplitButtonVariant::Tonal),
        ("Outlined", SplitButtonVariant::Outlined),
        ("Elevated", SplitButtonVariant::Elevated),
    ] {
        let (a, b) = (status.signal(), status.signal());
        splits.add_child(
            Md3SplitButton::new(
                name,
                if is_pt() {
                    format!("Mais opções ({name})")
                } else {
                    format!("More options ({name})")
                },
            )
            .with_variant(variant)
            .with_on_click(move || {
                a.set(if is_pt() {
                    format!("{name}: ação principal")
                } else {
                    format!("{name}: main action")
                })
            })
            .with_on_menu_toggle(move |open| {
                b.set(if is_pt() {
                    format!("{name}: menu aberto = {open}")
                } else {
                    format!("{name}: menu open = {open}")
                })
            }),
        );
    }
    splits.add_child(
        Md3SplitButton::new(tr("Save"), tr("More save options"))
            .with_icon(Md3IconPaths::CHECK)
            .with_size(IconButtonSize::Medium),
    );
    splits.add_child(Md3SplitButton::new(tr("Disabled"), tr("More")).with_disabled(true));
    col.add_child(section("Split buttons", "", splits));
    col.add_child(status);
    Box::new(col)
}

const VARIANT_OPTIONS: [&str; 2] = ["Standard", "Connected"];
const SELECTION_OPTIONS: [&str; 3] = ["None", "Single", "Multiple"];

/// Group of three text buttons for the variant and selection indices
/// (0 = standard/none; 1 = connected/single; 2 = multiple).
fn playground_group(variant: usize, selection: usize) -> Md3ButtonGroup {
    let variant = if variant == 1 {
        ButtonGroupVariant::Connected
    } else {
        ButtonGroupVariant::Standard
    };
    let mut group = Md3ButtonGroup::new(
        tr("Period"),
        vec![
            ButtonGroupItem::text(tr("Day")),
            ButtonGroupItem::text(tr("Week")),
            ButtonGroupItem::text(tr("Month")),
        ],
        variant,
    )
    .with_selection(match selection {
        1 => ButtonGroupSelection::Single,
        2 => ButtonGroupSelection::Multi,
        _ => ButtonGroupSelection::None,
    });
    if selection != 0 {
        group = group.with_selected_indices(vec![0]);
    }
    group
}

/// Playground: group variant and selection mode.
pub fn build_button_groups_playground() -> Box<dyn Widget> {
    let variant = Signal::new(0usize);
    let selection = Signal::new(0usize);
    let key = move || {
        (
            variant.try_get().unwrap_or(0),
            selection.try_get().unwrap_or(0),
        )
    };
    Playground::new(key, |&(variant, selection)| {
        Box::new(playground_group(variant, selection))
    })
    .select(tr("Variant"), &VARIANT_OPTIONS.map(tr), variant)
    .select(tr("Selection"), &SELECTION_OPTIONS.map(tr), selection)
    .code(move || {
        let (variant, selection) = key();
        let variant = if variant == 1 {
            "Connected"
        } else {
            "Standard"
        };
        let selection = match selection {
            1 => "\n    .with_selection(ButtonGroupSelection::Single)\n    .with_selected_indices(vec![0])",
            2 => "\n    .with_selection(ButtonGroupSelection::Multi)\n    .with_selected_indices(vec![0])",
            _ => "",
        };
        format!(
            "let period = Md3ButtonGroup::new(\n    \"Period\",\n    vec![\n        ButtonGroupItem::text(\"Day\"),\n        ButtonGroupItem::text(\"Week\"),\n        ButtonGroupItem::text(\"Month\"),\n    ],\n    ButtonGroupVariant::{variant},\n){selection};"
        )
    })
    .build()
}

pub const PAGE: Page = Page::new("button_groups",build_button_groups_demo,GallerySection::Components,"Actions","Button groups","Widening group, connected selection group and split button with a menu.","let period = Md3ButtonGroup::new(\n    \"Period\",\n    vec![ButtonGroupItem::text(\"Day\"), ButtonGroupItem::text(\"Week\")],\n    ButtonGroupVariant::Connected,\n)\n.with_selection(ButtonGroupSelection::Single)\n.with_on_change(|s| println!(\"{s:?}\"));\nlet save = Md3SplitButton::new(\"Save\", \"More options\")\n    .with_on_click(|| println!(\"save\"))\n    .with_on_menu_toggle(|open| println!(\"{open}\"));").with_a11y(keys::ACTIONS).with_playground(build_button_groups_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{ids_of, Frame};

    #[test]
    fn playground_group_draws_its_items() {
        let mut root: Box<dyn Widget> = build_button_groups_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert_eq!(ids_of::<Md3ButtonGroup>(root.as_ref()).len(), 1);
        assert!(f.boxes.len() > 3);
    }

    /// In the standard group, text-only labels used to come out cut
    /// ("Cu…"); with the natural width they fit whole.
    #[test]
    fn standard_group_labels_are_not_cut() {
        let mut root = build_button_groups_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        for label in ["Cut", "Copy", "Paste"] {
            assert!(f.text.iter().any(|t| t.text == label), "{label} is cut off");
        }
    }
}
