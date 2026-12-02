//! Accordion (several open, and exclusive), disclosure, panel, fieldset and
//! expansion panel.

use crate::demos::common::page;
use crate::i18n::tr;
use crate::template::{column, section, GAP_SECTION};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::{
    AccordionItem, ButtonVariant, Md3Accordion, Md3Button, Md3Disclosure, Md3ExpansionPanel,
    Md3Fieldset, Md3Panel, Md3Text,
};

fn faq(exclusive: bool) -> Md3Accordion {
    Md3Accordion::new(vec![
        AccordionItem::new(
            tr("Shipping"),
            Md3Text::new(tr(
                "Orders ship within 2 business days and arrive within 5.",
            )),
        )
        .with_leading_icon("local_shipping"),
        AccordionItem::new(
            tr("Exchanges and returns"),
            Md3Text::new(tr("You have 30 days to exchange or return any item.")),
        )
        .with_supporting_text(tr("Return policy"))
        .with_leading_icon("autorenew"),
        AccordionItem::new(tr("Payment"), Md3Text::new(tr("Card, Pix or bank slip.")))
            .with_leading_icon("payments"),
        AccordionItem::new(tr("Extended warranty"), Md3Text::new(tr("Unavailable.")))
            .with_supporting_text(tr("Coming soon"))
            .with_disabled(true),
    ])
    .with_exclusive(exclusive)
    .with_expanded(vec![true, false, false, false])
}

/// Containment page: accordion, disclosure and panels.
pub fn accordion_panels_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(section(
        tr("Accordion: several open (default)"),
        "",
        faq(false),
    ));
    col.add_child(section(tr("Exclusive accordion"), "", faq(true)));
    col.add_child(section(
        tr("Disclosure"),
        "",
        Md3Disclosure::new(
            tr("Show technical details"),
            Md3Text::new(tr("Version 9.4, built for wasm32 and desktop.")),
        ),
    ));
    col.add_child(section(
        tr("Panel with actions and toggle"),
        "",
        Md3Panel::new(
            tr("Order summary"),
            Md3Text::new(tr("3 items, free shipping, total $249.90.")),
        )
        .with_action(Md3Button::new(tr("Edit"), ButtonVariant::Text))
        .with_toggle(true),
    ));
    let mut fieldsets = column(GAP_SECTION);
    fieldsets.add_child(Md3Fieldset::new(
        tr("Delivery address"),
        Md3Text::new(tr("120 Acacia Street, Springfield")),
    ));
    fieldsets.add_child(
        Md3Fieldset::new(
            tr("Advanced options"),
            Md3Text::new(tr("No active option.")),
        )
        .with_toggle(true)
        .with_expanded(false),
    );
    col.add_child(section(tr("Fieldset"), "", fieldsets));
    col.add_child(section(
        tr("Expansion panel"),
        "",
        Md3ExpansionPanel::new(
            tr("Express delivery"),
            Md3Text::new(tr("Orders placed before 2 pm ship the same day.")),
        )
        .with_supporting_text(tr("Arrives tomorrow"))
        .with_leading_icon("local_shipping"),
    ));
    Box::new(col)
}
