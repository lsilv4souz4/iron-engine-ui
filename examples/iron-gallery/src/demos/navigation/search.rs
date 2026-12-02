//! Page "Search bar and search view": docked and full-screen search.

use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    ListItem, ListLeading, ListTrailing, Md3SearchBar, SearchAction, SearchViewVariant,
};
use md3_icons::Md3IconPaths;

use crate::catalog::GallerySection;
use crate::page::{keys, Page};

fn fruit_suggestions() -> Vec<ListItem> {
    vec![
        ListItem::new(tr("Apple"))
            .with_leading(ListLeading::Icon(Md3IconPaths::SEARCH))
            .with_trailing(ListTrailing::Icon(Md3IconPaths::ARROW_FORWARD)),
        ListItem::new(tr("Banana"))
            .with_supporting(tr("Fruit"))
            .with_leading(ListLeading::Icon(Md3IconPaths::SEARCH)),
        ListItem::new(tr("Cherry")).with_leading(ListLeading::Icon(Md3IconPaths::SEARCH)),
        ListItem::new(tr("Apricot")).with_leading(ListLeading::Icon(Md3IconPaths::SEARCH)),
        ListItem::new(tr("Fig")).with_leading(ListLeading::Icon(Md3IconPaths::SEARCH)),
        ListItem::new(tr("Guava")).with_leading(ListLeading::Icon(Md3IconPaths::SEARCH)),
    ]
}

const VARIANTS: [&str; 2] = ["Docked", "Full screen"];

/// Playground: variant, leading icon, account action and disabled state.
pub fn build_search_playground() -> Box<dyn Widget> {
    let variant = Signal::new(0usize);
    let leading = Signal::new(false);
    let avatar = Signal::new(true);
    let disabled = Signal::new(false);
    let key = move || {
        (
            variant.try_get().unwrap_or(0),
            leading.try_get().unwrap_or(false),
            avatar.try_get().unwrap_or(true),
            disabled.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(variant, leading, avatar, disabled)| {
        let mut bar = Md3SearchBar::new(tr("Search fruit")).with_suggestions(fruit_suggestions());
        if variant == 1 {
            bar = bar.with_variant(SearchViewVariant::FullScreen);
        }
        if leading {
            bar = bar.with_leading_icon(Md3IconPaths::MENU);
        }
        if avatar {
            bar = bar.with_actions(vec![SearchAction::avatar("LS", tr("Account"))]);
        }
        if disabled {
            bar = bar.with_disabled(true);
        }
        Box::new(bar)
    })
    .select(tr("Variant"), &[tr(VARIANTS[0]), tr(VARIANTS[1])], variant)
    .switch(tr("Leading icon"), leading)
    .switch(tr("Account action (avatar)"), avatar)
    .switch(tr("Disabled bar"), disabled)
    .code(move || {
        let (variant, leading, avatar, disabled) = key();
        let mut code = String::from("let search = Md3SearchBar::new(\"Search fruit\")");
        if variant == 1 {
            code.push_str("\n    .with_variant(SearchViewVariant::FullScreen)");
        }
        if leading {
            code.push_str("\n    .with_leading_icon(Md3IconPaths::MENU)");
        }
        if avatar {
            code.push_str("\n    .with_actions(vec![SearchAction::avatar(\"LS\", \"Account\")])");
        }
        if disabled {
            code.push_str("\n    .with_disabled(true)");
        }
        code.push(';');
        code
    })
    .build()
}

pub fn build_search_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr("Click or type to open the search view."));
    let (q, s, p) = (status.signal(), status.signal(), status.signal());
    col.add_child(section(
        tr("Search bar with a docked view"),
        "",
        Md3SearchBar::new(tr("Search fruit"))
            .with_suggestions(fruit_suggestions())
            .with_actions(vec![SearchAction::avatar("LS", tr("Account"))])
            .with_on_query_change(move |t| {
                q.set(if is_pt() {
                    format!("Consulta: \"{t}\"")
                } else {
                    format!("Query: \"{t}\"")
                })
            })
            .with_on_submit(move |t| {
                s.set(if is_pt() {
                    format!("Enviou: \"{t}\"")
                } else {
                    format!("Submitted: \"{t}\"")
                })
            })
            .with_on_suggestion(move |i| {
                p.set(if is_pt() {
                    format!("Sugestão {i} escolhida")
                } else {
                    format!("Suggestion {i} chosen")
                })
            }),
    ));
    let (q, s) = (status.signal(), status.signal());
    col.add_child(section(
        tr("Full-screen search view"),
        "",
        Md3SearchBar::new(tr("Search in full screen"))
            .with_variant(SearchViewVariant::FullScreen)
            .with_leading_icon(Md3IconPaths::MENU)
            .with_actions(vec![SearchAction::icon(
                Md3IconPaths::MORE_VERT,
                tr("More options"),
            )])
            .with_suggestions(fruit_suggestions())
            .with_on_query_change(move |t| {
                q.set(if is_pt() {
                    format!("Tela cheia: \"{t}\"")
                } else {
                    format!("Full screen: \"{t}\"")
                })
            })
            .with_on_submit(move |t| {
                s.set(if is_pt() {
                    format!("Tela cheia enviou: \"{t}\"")
                } else {
                    format!("Full screen submitted: \"{t}\"")
                })
            }),
    ));
    col.add_child(section(
        tr("Disabled search bar"),
        "",
        Md3SearchBar::new(tr("Unavailable")).with_disabled(true),
    ));
    col.add_child(status);
    Box::new(col)
}

pub const PAGE: Page = Page::new("search", build_search_demo, GallerySection::Components,"Text input","Search bar and view","Search bar that opens a docked or full-screen view, with suggestions in Md3List.","let search = Md3SearchBar::new(\"Search fruit\")\n    .with_suggestions(vec![ListItem::new(\"Apple\"), ListItem::new(\"Banana\")])\n    .with_on_query_change(|q| println!(\"{q}\"))\n    .with_on_submit(|q| println!(\"submitted {q}\"));\nlet full = Md3SearchBar::new(\"Search\").with_variant(SearchViewVariant::FullScreen);").with_a11y(keys::NAVIGATION).with_playground(build_search_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_search_draws_the_placeholder() {
        let mut root = build_search_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text.contains("Search fruit")));
    }
}
