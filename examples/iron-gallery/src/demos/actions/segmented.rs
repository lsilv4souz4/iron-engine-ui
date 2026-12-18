//! "Segmented buttons" page of the Actions family.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment};
use md3_icons::Md3IconPaths;

pub fn build_segmented_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "Single selection swaps the segment; multiple toggles each one.",
    ));
    let text = status.signal();
    let single = Md3SegmentedButton::new(
        tr("Period"),
        vec![
            SegmentedButtonSegment::new(tr("Day")),
            SegmentedButtonSegment::new(tr("Week")),
            SegmentedButtonSegment::new(tr("Month")),
            SegmentedButtonSegment::new(tr("Year")),
        ],
        SegmentedButtonMode::Single,
    );
    if let Ok(single) = single {
        col.add_child(section(
            tr("Single selection"),
            "",
            single
                .with_selected_indices(vec![1])
                .with_on_change(move |s| {
                    text.set(if is_pt() {
                        format!("Período: {s:?}")
                    } else {
                        format!("Period: {s:?}")
                    })
                }),
        ));
    }
    let text = status.signal();
    let multi = Md3SegmentedButton::new(
        tr("Text style"),
        vec![
            SegmentedButtonSegment::new(tr("Bold")).with_icon(Md3IconPaths::EDIT),
            SegmentedButtonSegment::new(tr("Italic")),
            SegmentedButtonSegment::new(tr("Underline")),
        ],
        SegmentedButtonMode::Multi,
    );
    if let Ok(multi) = multi {
        col.add_child(section(
            tr("Multiple selection"),
            "",
            multi.with_on_change(move |s| {
                text.set(if is_pt() {
                    format!("Estilos: {s:?}")
                } else {
                    format!("Styles: {s:?}")
                })
            }),
        ));
    }
    if let Ok(disabled) = Md3SegmentedButton::new(
        tr("Disabled"),
        vec![
            SegmentedButtonSegment::new("A"),
            SegmentedButtonSegment::new("B"),
        ],
        SegmentedButtonMode::Single,
    ) {
        col.add_child(section(
            tr("Disabled"),
            "",
            disabled.with_selected_indices(vec![0]).with_disabled(true),
        ));
    }
    col.add_child(status);
    Box::new(col)
}

/// Playground: mode (single or multiple) and disabled.
pub fn build_segmented_playground() -> Box<dyn Widget> {
    let mode = Signal::new(0usize);
    let disabled = Signal::new(false);
    let key = move || {
        (
            mode.try_get().unwrap_or(0) == 1,
            disabled.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(multi, disabled)| {
        let mode = if multi {
            SegmentedButtonMode::Multi
        } else {
            SegmentedButtonMode::Single
        };
        let built = Md3SegmentedButton::new(
            tr("Period"),
            vec![
                SegmentedButtonSegment::new(tr("Day")),
                SegmentedButtonSegment::new(tr("Week")),
                SegmentedButtonSegment::new(tr("Month")),
            ],
            mode,
        );
        match built {
            Ok(group) => Box::new(group.with_selected_indices(vec![0]).with_disabled(disabled)),
            Err(_) => Box::new(Label::new(tr("Invalid segments"))),
        }
    })
    .select(tr("Mode"), &[tr("Single selection"), tr("Multiple selection")], mode)
    .switch(tr("Disabled"), disabled)
    .code(move || {
        let (multi, disabled) = key();
        let mode = if multi { "Multi" } else { "Single" };
        let mut code = format!(
            "let period = Md3SegmentedButton::new(\n    \"Period\",\n    vec![\n        SegmentedButtonSegment::new(\"Day\"),\n        SegmentedButtonSegment::new(\"Week\"),\n        SegmentedButtonSegment::new(\"Month\"),\n    ],\n    SegmentedButtonMode::{mode},\n)?\n.with_selected_indices(vec![0]);"
        );
        if disabled {
            code.push_str("\nperiod = period.with_disabled(true);");
        }
        code
    })
    .build()
}

pub const PAGE: Page = Page::new(
    "segmented",
    build_segmented_demo,
    GallerySection::Components,
    "Actions",
    "Segmented buttons",
    "Single and multiple selection, 2 to 5 segments, check on the selected one.",
    "let period = Md3SegmentedButton::new(\n    \"Period\",\n    vec![SegmentedButtonSegment::new(\"Day\"), SegmentedButtonSegment::new(\"Week\")],\n    SegmentedButtonMode::Single,\n)?\n.with_selected_indices(vec![0])\n.with_on_change(|selected| println!(\"{selected:?}\"));",
)
.with_a11y(keys::ACTIONS)
.with_playground(build_segmented_playground);
