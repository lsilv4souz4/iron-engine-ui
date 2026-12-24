//! "Tabs" page: primary and secondary tabs, with icons and scrolling.
//!
//! Example in sections (Primary with icon, Secondary, Scrollable) and a
//! Playground with variant, icons and number of tabs.

use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_SECTION};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    ButtonVariant, Md3Button, Md3Tabs, TabItem, TabsDensity, TabsVariant,
};
use md3_icons::Md3IconPaths;

use crate::catalog::GallerySection;
use crate::page::{keys, Page};

pub fn build_tabs_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "Click a tab or use the arrow keys with the list focused.",
    ));
    let text = status.signal();
    let mut primary = column(GAP_SECTION);
    primary.add_child(
        Md3Tabs::new(
            tr("Library"),
            vec![
                TabItem::new(tr("Home")).with_icon(Md3IconPaths::HOME),
                TabItem::new(tr("Folders")).with_icon(Md3IconPaths::FOLDER),
                TabItem::new(tr("Profile")).with_icon(Md3IconPaths::PERSON),
            ],
            TabsVariant::Primary,
        )
        .with_on_selected(move |i| {
            text.set(if is_pt() {
                format!("Primária: aba {i}")
            } else {
                format!("Primary: tab {i}")
            })
        }),
    );
    col.add_child(section(tr("Primary with icon"), "", primary));
    let text = status.signal();
    let mut secondary = column(GAP_SECTION);
    secondary.add_child(
        Md3Tabs::new(
            tr("Details"),
            vec![
                TabItem::new(tr("Summary")),
                TabItem::new(tr("Specifications")),
                TabItem::new(tr("Reviews")),
            ],
            TabsVariant::Secondary,
        )
        .with_on_selected(move |i| {
            text.set(if is_pt() {
                format!("Secundária: aba {i}")
            } else {
                format!("Secondary: tab {i}")
            })
        }),
    );
    col.add_child(section(tr("Secondary tabs"), "", secondary));
    let text = status.signal();
    let mut scrollable = column(GAP_SECTION);
    scrollable.add_child(
        Md3Tabs::new(
            tr("Months"),
            [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ]
            .into_iter()
            .map(|month| TabItem::new(tr(month)))
            .collect(),
            TabsVariant::Primary,
        )
        .with_on_selected(move |i| {
            text.set(if is_pt() {
                format!("Mês: {}", i + 1)
            } else {
                format!("Month: {}", i + 1)
            })
        }),
    );
    col.add_child(section(
        tr("Scrollable (use the mouse wheel)"),
        "",
        scrollable,
    ));
    col.add_child(section(
        tr("Editor tabs (compact and closable)"),
        tr("TabsDensity::Compact (36 dp, small indicator) with TabItem::with_closable and with_dirty: the unsaved-changes dot takes the place of the X when not hovered. Close with the X, with Delete or Ctrl+W on the focused tab, or with the screen reader. The tabs come from a Signal (with_items_signal): closing removes the tab from the list."),
        editor_tabs(status.signal()),
    ));
    col.add_child(status);
    Box::new(col)
}

const TAB_NAMES: [&str; 4] = ["Home", "Folders", "Profile", "Adjustments"];

/// Playground: variant, icons and number of tabs.
pub fn build_tabs_playground() -> Box<dyn Widget> {
    let variant = Signal::new(0usize);
    let icons = Signal::new(true);
    let count = Signal::new(2usize);
    let key = move || {
        (
            variant.try_get().unwrap_or(0),
            icons.try_get().unwrap_or(true),
            count.try_get().unwrap_or(2),
        )
    };
    Playground::new(key, |&(v, icons, count)| {
        let variant = if v == 0 {
            TabsVariant::Primary
        } else {
            TabsVariant::Secondary
        };
        let icon_for = [
            Md3IconPaths::HOME,
            Md3IconPaths::FOLDER,
            Md3IconPaths::PERSON,
            Md3IconPaths::SETTINGS,
        ];
        let items = TAB_NAMES
            .iter()
            .enumerate()
            .take(count + 2)
            .map(|(i, name)| {
                let item = TabItem::new(tr(name));
                if icons {
                    item.with_icon(icon_for[i])
                } else {
                    item
                }
            })
            .collect();
        Box::new(Md3Tabs::new(tr("Library"), items, variant))
    })
    .select(tr("Variant"), &[tr("Primary"), tr("Secondary")], variant)
    .select(tr("Tabs"), &["2", "3", "4"], count)
    .switch(tr("Icons"), icons)
    .code(move || {
        let (v, icons, count) = key();
        let variant = if v == 0 { "Primary" } else { "Secondary" };
        let mut code = String::from("let tabs = Md3Tabs::new(\n    \"Library\",\n    vec![");
        for (i, name) in TAB_NAMES.iter().enumerate().take(count + 2) {
            if i > 0 {
                code.push_str(", ");
            }
            code.push_str(&format!("TabItem::new(\"{name}\")"));
            if icons {
                code.push_str(".with_icon(Md3IconPaths::HOME)");
            }
        }
        code.push_str(&format!("],\n    TabsVariant::{variant},\n)"));
        code.push(';');
        code
    })
    .build()
}

pub const PAGE: Page = Page::new("tabs", build_tabs_demo, GallerySection::Components,"Navigation","Tabs","Primary and secondary tabs, a spring indicator and scrolling when they do not fit.","let tabs = Md3Tabs::new(\n    \"Library\",\n    vec![TabItem::new(\"Home\").with_icon(Md3IconPaths::HOME), TabItem::new(\"Folders\")],\n    TabsVariant::Primary,\n)\n.with_on_selected(|i| println!(\"{i}\"));\nlet editor = Md3Tabs::new(\"Files\", Vec::new(), TabsVariant::Primary)\n    .with_density(TabsDensity::Compact)\n    .with_items_signal(files)\n    .with_on_close(|i| println!(\"close {i}\"));").with_a11y(keys::TABS).with_playground(build_tabs_playground);

/// Open files of the editor tabs example.
fn open_files() -> Vec<TabItem> {
    vec![
        TabItem::new("main.rs").with_closable(true).with_dirty(true),
        TabItem::new("lib.rs").with_closable(true),
        TabItem::new("Cargo.toml").with_closable(true),
        TabItem::new("README"),
    ]
}

/// Compact tabs bound to a signal; closing removes the tab from the list.
fn editor_tabs(status: Signal<String>) -> FlexContainer {
    let files = Signal::new(open_files());
    // 12 dp between the 36 dp tabs and the 40 dp button, so each keeps its
    // 48 dp touch area.
    let mut col = column(12.0);
    col.add_child(
        Md3Tabs::new(tr("Open files"), Vec::new(), TabsVariant::Primary)
            .with_density(TabsDensity::Compact)
            .with_items_signal(files)
            .with_on_selected(move |i| {
                status.set(if is_pt() {
                    format!("Editor: aba {i}")
                } else {
                    format!("Editor: tab {i}")
                })
            })
            .with_on_close(move |i| {
                let mut list = files.get();
                if i < list.len() {
                    let closed = list.remove(i);
                    status.set(if is_pt() {
                        format!("Fechada: {}", closed.label)
                    } else {
                        format!("Closed: {}", closed.label)
                    });
                }
                files.set(list);
            }),
    );
    col.add_child(
        Md3Button::new(tr("Reopen the files"), ButtonVariant::Outlined)
            .with_on_click(move || files.set(open_files())),
    );
    col
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{find_id, Frame};
    use iron_engine_ui::js::events::{DomEvent, DomEventKind};

    fn tabs_of(root: &dyn Widget, id: iron_engine_ui::prelude::WidgetId) -> Option<&Md3Tabs> {
        iron_engine_ui::core::widget::find_widget(root, id)
            .and_then(|w| w.as_any().downcast_ref::<Md3Tabs>())
    }

    /// The page shows the compact editor tabs (36 dp; 48 dp on touch); Delete on
    /// the focused tab closes main.rs, which leaves the signal's list; idle
    /// afterwards.
    #[test]
    fn editor_tabs_example_closes_by_keyboard_through_the_signal() -> Result<(), String> {
        let mut root = build_tabs_demo();
        let id = find_id::<Md3Tabs>(root.as_ref(), |t| t.density() == TabsDensity::Compact)
            .ok_or("editor tabs")?;
        let mut frame = Frame::default();
        frame.draw(&mut root);
        let rect = frame.boxes.get(&id).copied().ok_or("tabs box")?;
        // The test frame is 320 dp wide, a touch window: the editor tabs take
        // a 48 dp touch target there (36 dp with a pointer).
        assert!((rect.height - 48.0).abs() < 0.5, "height {}", rect.height);
        assert_eq!(tabs_of(root.as_ref(), id).map(|t| t.tabs().len()), Some(4));
        root.dispatch_event_to_target(id, &DomEvent::new(DomEventKind::Focus), rect);
        root.dispatch_event_to_target(
            id,
            &DomEvent::new(DomEventKind::KeyDown {
                key_code: 46,
                shift: false,
                ctrl: false,
                alt: false,
            }),
            rect,
        );
        let mut frame = Frame::default();
        frame.draw(&mut root);
        let labels: Vec<String> = tabs_of(root.as_ref(), id)
            .map(|t| t.tabs().iter().map(|i| i.label.clone()).collect())
            .unwrap_or_default();
        assert_eq!(labels, ["lib.rs", "Cargo.toml", "README"]);
        assert!((0..20).any(|_| !root.tick(1.0)), "the page settles");
        assert!(!root.tick(1.0), "idle at rest");
        Ok(())
    }
}
