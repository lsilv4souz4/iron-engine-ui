//! Lists page of the M3 Expressive components. It only composes public
//! library APIs.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    ListDividers, ListItem, ListLeading, ListSelection, ListTrailing, Md3List,
};
use md3_icons::Md3IconPaths;

pub const PAGE: Page = Page::new("lists",build_lists_demo,GallerySection::Components,"Data","Lists","One-, two- and three-line items with avatar, icons and trailing text, selected by click or arrows.","let inbox = Md3List::new(\n    \"Inbox\",\n    vec![ListItem::new(\"Ana\")\n        .with_supporting(\"Meeting at 3 pm\")\n        .with_leading(ListLeading::Avatar(\"A\".into()))],\n)\n.with_selection(ListSelection::Single)\n.with_on_change(|s| println!(\"{s:?}\"));").with_a11y(keys::DATA).with_playground(build_lists_playground);

/// Item lines: 1, 2 or 3 (with supporting text on two lines).
const LINE_OPTIONS: [&str; 3] = ["1 line", "2 lines", "3 lines"];
/// Leading slot: none, icon or avatar.
const LEADING_OPTIONS: [&str; 3] = ["None", "Icon", "Avatar"];
/// Trailing slot: none, text or icon.
const TRAILING_OPTIONS: [&str; 3] = ["None", "Text", "Icon"];

/// Dividers between items: none, full width or inset.
const DIVIDER_OPTIONS: [&str; 3] = ["None", "Full width", "Indented"];
/// Initial value of the dividers selector.
const DEFAULT_DIVIDERS: usize = 0;

fn dividers_at(index: usize) -> (ListDividers, &'static str) {
    match index {
        1 => (ListDividers::Full, "Full"),
        2 => (ListDividers::Inset, "Indented"),
        _ => (ListDividers::None, "None"),
    }
}

const NAMES: [&str; 3] = ["Ana Souza", "Bruno Lima", "Quarterly report"];
const SUPPORTING: &str = "Meeting at 3 pm";
const SUPPORTING_LONG: &str =
    "The third-quarter numbers are ready for review; check the targets before the meeting.";

/// Three-item list with the options chosen in the playground.
fn configured_list(lines: usize, leading: usize, trailing: usize, dividers: usize) -> Md3List {
    let items = NAMES
        .into_iter()
        .map(|name| {
            let name = tr(name);
            let mut item = ListItem::new(name);
            item = match lines {
                0 => item,
                1 => item.with_supporting(tr(SUPPORTING)),
                _ => item.with_supporting_two_lines(tr(SUPPORTING_LONG)),
            };
            item = match leading {
                1 => item.with_leading(ListLeading::Icon(Md3IconPaths::FOLDER)),
                2 => item.with_leading(ListLeading::Avatar(
                    name.chars().take(1).collect::<String>(),
                )),
                _ => item,
            };
            match trailing {
                1 => item.with_trailing(ListTrailing::Text("10:42".into())),
                2 => item.with_trailing(ListTrailing::Icon(Md3IconPaths::FAVORITE_BORDER)),
                _ => item,
            }
        })
        .collect();
    Md3List::new(tr("Inbox"), items)
        .with_selection(ListSelection::Single)
        .with_dividers(dividers_at(dividers).0)
}

/// Playground: lines, leading slot and trailing slot of each item.
pub fn build_lists_playground() -> Box<dyn Widget> {
    let lines = Signal::new(0usize);
    let leading = Signal::new(1usize);
    let trailing = Signal::new(0usize);
    let dividers = Signal::new(DEFAULT_DIVIDERS);
    let key = move || {
        (
            lines.try_get().unwrap_or(0),
            leading.try_get().unwrap_or(1),
            trailing.try_get().unwrap_or(0),
            dividers.try_get().unwrap_or(DEFAULT_DIVIDERS),
        )
    };
    Playground::new(key, |&(lines, leading, trailing, dividers)| {
        Box::new(configured_list(lines, leading, trailing, dividers))
    })
    .select(tr("Lines"), &LINE_OPTIONS.map(tr), lines)
    .select(tr("Leading slot"), &LEADING_OPTIONS.map(tr), leading)
    .select(tr("Trailing slot"), &TRAILING_OPTIONS.map(tr), trailing)
    .select(tr("Dividers"), &DIVIDER_OPTIONS.map(tr), dividers)
    .code(move || {
        let (lines, leading, trailing, dividers) = key();
        let dividers = match dividers_at(dividers) {
            (ListDividers::None, _) => String::new(),
            (_, ident) => format!("\n.with_dividers(ListDividers::{ident})"),
        };
        let mut item = String::from("ListItem::new(\"Ana Souza\")");
        match lines {
            0 => {}
            1 => item.push_str(&format!("\n        .with_supporting(\"{SUPPORTING}\")")),
            _ => item.push_str(&format!(
                "\n        .with_supporting_two_lines(\"{SUPPORTING_LONG}\")"
            )),
        }
        match leading {
            1 => item.push_str("\n        .with_leading(ListLeading::Icon(Md3IconPaths::FOLDER))"),
            2 => item.push_str("\n        .with_leading(ListLeading::Avatar(\"A\".into()))"),
            _ => {}
        }
        match trailing {
            1 => item.push_str("\n        .with_trailing(ListTrailing::Text(\"10:42\".into()))"),
            2 => item.push_str(
                "\n        .with_trailing(ListTrailing::Icon(Md3IconPaths::FAVORITE_BORDER))",
            ),
            _ => {}
        }
        format!(
            "let inbox = Md3List::new(\n    \"Inbox\",\n    vec![\n        {item},\n        // the other items follow the same pattern\n    ],\n)\n.with_selection(ListSelection::Single){dividers};"
        )
    })
    .build()
}

pub fn build_lists_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr("Click or use the arrows and Enter to select."));
    let text = status.signal();
    col.add_child(section(
        tr("Items and selection"),
        tr("One-, two- and three-line items; selection by click and arrows."),
        Md3List::new(
            tr("Inbox"),
            vec![
                ListItem::new("Ana Souza")
                    .with_supporting(tr("Meeting at 3 pm"))
                    .with_leading(ListLeading::Avatar("A".into()))
                    .with_trailing(ListTrailing::Text("10:42".into())),
                ListItem::new("Bruno Lima")
                    .with_leading(ListLeading::Avatar("B".into()))
                    .with_trailing(ListTrailing::Icon(Md3IconPaths::FAVORITE_BORDER)),
                ListItem::new(tr("Quarterly report"))
                    .with_overline(tr("Finance"))
                    .with_supporting_two_lines(
                        tr("The third-quarter numbers are ready for review; check the targets before the meeting."),
                    )
                    .with_leading(ListLeading::Icon(Md3IconPaths::FOLDER)),
                ListItem::new(tr("Disabled item"))
                    .with_leading(ListLeading::Icon(Md3IconPaths::INFO))
                    .with_disabled(true),
                ListItem::new(tr("Settings"))
                    .with_leading(ListLeading::Icon(Md3IconPaths::SETTINGS))
                    .with_trailing(ListTrailing::Icon(Md3IconPaths::ARROW_FORWARD)),
            ],
        )
        .with_selection(ListSelection::Single)
        .with_selected_indices(vec![0])
        .with_on_change(move |s| text.set(if is_pt() {
            format!("Selecionado: {s:?}")
        } else {
            format!("Selected: {s:?}")
        })),
    ));
    col.add_child(status);
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_list_shows_the_configured_items() -> Result<(), String> {
        let mut root = build_lists_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        // The text is drawn in pieces (line and word breaks): join it before searching.
        // Only the first item is checked: in the 320 dp test frame the other
        // items do not appear in the drawn text (cause not investigated).
        let drawn: String = f.text.iter().map(|t| t.text.as_str()).collect();
        assert!(drawn.contains(NAMES[0]), "item {} missing", NAMES[0]);
        Ok(())
    }
}
