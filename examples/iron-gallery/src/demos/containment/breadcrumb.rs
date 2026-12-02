// Breadcrumb demo: public APIs only.

use crate::demos::common::page;
use crate::i18n::tr;
use crate::template::{column, section, GAP_SECTION};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::{BreadcrumbItem, Md3Breadcrumb};

pub fn breadcrumb_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(section(
        tr("Collapsible trail"),
        tr("Navigation trail: the last item is the current page. With eight items, the trail collapses to the first one, an \"…\" button and the last ones; the button opens the hidden items. Tab to the trail, arrows to move, Enter to choose."),
        Md3Breadcrumb::new(vec![
            BreadcrumbItem::new(tr("Home")),
            BreadcrumbItem::new(tr("Customers")),
            BreadcrumbItem::new(tr("Contracts")),
            BreadcrumbItem::new(tr("Projects")),
            BreadcrumbItem::new(tr("Tasks")),
            BreadcrumbItem::new(tr("Team")),
            BreadcrumbItem::new(tr("Month")),
            BreadcrumbItem::new(tr("Detail")),
        ])
        .with_label(tr("Collapsible trail"))
        .with_on_navigate(|_| {}),
    ));
    let mut separator = column(GAP_SECTION);
    separator.add_child(
        Md3Breadcrumb::new(vec![
            BreadcrumbItem::new(tr("Home")).with_icon("home"),
            BreadcrumbItem::new(tr("Settings")),
            BreadcrumbItem::new(tr("Account")),
        ])
        .with_separator('/')
        .with_label(tr("Trail with a custom separator")),
    );
    col.add_child(section(tr("Custom separator"), "", separator));
    Box::new(col)
}
