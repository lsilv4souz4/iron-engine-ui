//! "Radio buttons" page of the selection family.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{Md3RadioButton, Md3RadioGroup, RadioGroupController};

const THEME_OPTIONS: [&str; 3] = ["System", "Light", "Dark"];

pub fn build_radio_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "Use Tab to reach the group and the arrow keys to change the option.",
    ));
    let theme = RadioGroupController::new(Some(0));
    let text = status.signal();
    col.add_child(section(
        tr("Single-selection group"),
        "",
        Md3RadioGroup::new(tr("Theme"), THEME_OPTIONS.map(tr), theme).with_on_change(move |i| {
            text.set(if is_pt() {
                format!("Tema: opção {i}")
            } else {
                format!("Theme: option {i}")
            })
        }),
    ));
    let shared = RadioGroupController::new(None);
    let mut row = wrap_row(8.0);
    for (i, label) in [tr("Small"), tr("Medium"), tr("Large")]
        .into_iter()
        .enumerate()
    {
        let text = status.signal();
        row.add_child(
            Md3RadioButton::new(label)
                .in_group(&shared, i)
                .with_on_select(move || {
                    text.set(if is_pt() {
                        format!("Tamanho: {label}")
                    } else {
                        format!("Size: {label}")
                    })
                }),
        );
    }
    row.add_child(Md3RadioButton::new(tr("Disabled")).with_disabled(true));
    col.add_child(section(
        tr("Standalone radios tied to a controller"),
        "",
        row,
    ));
    col.add_child(status);
    Box::new(col)
}

/// Playground: selected option and a group with no selection.
pub fn build_radio_playground() -> Box<dyn Widget> {
    let selected = Signal::new(0usize);
    let none = Signal::new(false);
    let key = move || {
        (
            selected.try_get().unwrap_or(0),
            none.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(selected, none)| {
        let controller = RadioGroupController::new(if none { None } else { Some(selected) });
        Box::new(Md3RadioGroup::new(
            tr("Theme"),
            THEME_OPTIONS.map(tr),
            controller,
        ))
    })
    .select(tr("Selected"), &THEME_OPTIONS.map(tr), selected)
    .switch(tr("No selection"), none)
    .code(move || {
        let (selected, none) = key();
        let initial = if none {
            "None".to_string()
        } else {
            format!("Some({selected})")
        };
        format!(
            "let theme = RadioGroupController::new({initial});\nlet group = Md3RadioGroup::new(\n    \"Theme\",\n    [\"System\", \"Light\", \"Dark\"],\n    theme,\n);"
        )
    })
    .build()
}

pub const PAGE: Page = Page::new(
    "radio",
    build_radio_demo,
    GallerySection::Components,
    "Selection and values",
    "Radio buttons",
    "Single-selection group with arrow keys, and standalone radios tied to a controller.",
    "let theme = RadioGroupController::new(Some(0));\nlet group = Md3RadioGroup::new(\"Theme\", [\"System\", \"Light\", \"Dark\"], theme.clone())\n    .with_on_change(|i| println!(\"{i}\"));\nlet small = Md3RadioButton::new(\"Small\").in_group(&theme, 0);",
)
.with_a11y(keys::CHOICE)
.with_playground(build_radio_playground);
