//! "Containment" page: accordion, disclosure and panels, tabs with panels and
//! stepper, toolbar and split pane, and breadcrumb, composed from the other
//! demos.
//!
//! Each containment group is a section of the template's Example tab.

use crate::demos::common::page;
use crate::demos::containment::accordion_panels::accordion_panels_demo;
use crate::demos::containment::breadcrumb::breadcrumb_demo;
use crate::demos::containment::tabs_stepper::tabs_stepper_demo;
use crate::demos::containment::toolbar_split::toolbar_split_demo;
use crate::i18n::tr;
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_SECTION};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::prelude::Signal;

use crate::catalog::GallerySection;
use crate::page::{keys, Page};

/// Section whose content is an already built demo (a boxed widget).
fn boxed(child: Box<dyn Widget>) -> FlexContainer {
    let mut body = column(GAP_SECTION);
    body.add_child_box(child);
    body
}

pub fn build_containment_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(tr(
        "Containment: accordion, panels, tabs, stepper, toolbar, split pane and breadcrumb.",
    )));

    col.add_child(section(
        tr("Accordion and panels"),
        "",
        boxed(accordion_panels_demo()),
    ));

    col.add_child(section(
        tr("Tabs with panels and stepper"),
        "",
        boxed(tabs_stepper_demo()),
    ));

    col.add_child(section(
        tr("Toolbar and split pane"),
        "",
        boxed(toolbar_split_demo()),
    ));

    col.add_child(section("Breadcrumb", "", boxed(breadcrumb_demo())));

    Box::new(col)
}

const COMPONENTS: [&str; 4] = [
    "Accordion and panels",
    "Tabs and stepper",
    "Toolbar and split pane",
    "Breadcrumb",
];

const CODES: [&str; 4] = [
    "let faq = Md3Accordion::new(vec![AccordionItem::new(\"Question\", Md3Text::new(\"Answer\"))]);",
    "let tabs = Md3TabView::new(Md3Tabs::new(\"Library\", vec![TabItem::new(\"Home\"), TabItem::new(\"Folders\")], TabsVariant::Primary), panels);",
    "let toolbar = Md3Toolbar::new(/* actions */);\nlet split = Md3SplitPane::new(first, second);",
    "let crumbs = Md3Breadcrumb::new(vec![BreadcrumbItem::new(\"Home\"), BreadcrumbItem::new(\"Files\")]);",
];

/// Component chosen in the playground; the index follows the order of `COMPONENTS`.
fn component(index: usize) -> Box<dyn Widget> {
    match index {
        1 => tabs_stepper_demo(),
        2 => toolbar_split_demo(),
        3 => breadcrumb_demo(),
        _ => accordion_panels_demo(),
    }
}

/// Playground: picks one of the containment components of the page.
pub fn build_containment_playground() -> Box<dyn Widget> {
    let which = Signal::new(0usize);
    Playground::new(
        move || which.try_get().unwrap_or(0),
        |&index| component(index),
    )
    .select(tr("Component"), &COMPONENTS.map(tr), which)
    .code(move || {
        let index = which.try_get().unwrap_or(0).min(CODES.len() - 1);
        CODES[index].to_string()
    })
    .build()
}

pub const PAGE: Page = Page::new("containment", build_containment_demo, GallerySection::Components,"Containment","Accordion, panels and stepper","Accordion and disclosure, panels, tabs with panels, stepper, toolbar, split pane and breadcrumb.","let faq = Md3Accordion::new(vec![AccordionItem::new(\"Question\", Label::new(\"Answer\"))]);\nlet tabs = Md3TabView::new(Md3Tabs::new(\"Library\", vec![TabItem::new(\"Home\"), TabItem::new(\"Folders\")], TabsVariant::Primary), panels);\nlet crumbs = Md3Breadcrumb::new(vec![BreadcrumbItem::new(\"Home\"), BreadcrumbItem::new(\"Files\")]);").with_a11y(keys::TABS).with_playground(build_containment_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_containment_draws_the_accordion_by_default() {
        let mut root = build_containment_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Shipping"));
    }
}
