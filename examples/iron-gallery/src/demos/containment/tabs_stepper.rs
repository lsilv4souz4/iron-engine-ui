//! Tabs with panels and stepper.

use crate::demos::common::page;
use crate::i18n::tr;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::{
    ButtonVariant, Md3Button, Md3Stepper, Md3Steps, Md3Tabs, Step, StepperMode, StepperOrientation,
    TabItem, TabsVariant,
};

fn panel(text: &str, action: &str) -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(8.0);
    col.style = col.style.with_padding_all(16.0);
    col.add_child(Label::new(text));
    col.add_child(Md3Button::new(action, ButtonVariant::Tonal));
    Box::new(col)
}

fn tab_view(name: &str, variant: TabsVariant, manual: bool) -> Box<dyn Widget> {
    let items = ["General", "Network", "Account"]
        .into_iter()
        .map(|name| TabItem::new(tr(name)))
        .collect();
    Box::new(
        Md3Tabs::new(name, items, variant)
            .with_manual_activation(manual)
            .with_panels(vec![
                panel(tr("General app preferences."), tr("Save general")),
                panel(tr("Proxy, ports and timeout."), tr("Test connection")),
                panel(tr("Account data and session."), tr("Sign out")),
            ]),
    )
}

/// Demo page of `Md3TabView` and `Md3Stepper`.
pub fn tabs_stepper_demo() -> Box<dyn Widget> {
    let mut col = page();
    let mut auto = FlexContainer::col();
    auto.add_child_box(tab_view(tr("Preferences"), TabsVariant::Primary, false));
    col.add_child(section(
        tr("Tabs with panels (automatic activation)"),
        "",
        auto,
    ));
    let mut manual = FlexContainer::col();
    manual.add_child_box(tab_view(tr("Settings"), TabsVariant::Secondary, true));
    col.add_child(section(
        tr("Tabs with panels (manual activation)"),
        "",
        manual,
    ));
    col.add_child(section(
        tr("Linear horizontal stepper"),
        "",
        Md3Stepper::new(tr("Registration"), wizard_steps()),
    ));
    col.add_child(section(
        tr("Free vertical stepper"),
        "",
        Md3Stepper::new(tr("Export"), wizard_steps())
            .with_mode(StepperMode::Free)
            .with_orientation(StepperOrientation::Vertical),
    ));
    col.add_child(section(
        tr("Step indicator"),
        "",
        Md3Steps::new(
            tr("Order"),
            vec![tr("Shipping"), tr("Processing"), tr("Delivery")],
        )
        .with_active(1),
    ));
    Box::new(col)
}

fn wizard_steps() -> Vec<Step> {
    vec![
        Step::new(tr("Account"))
            .with_subtitle(tr("Name and email"))
            .with_content_box(panel(tr("Enter your name and email."), tr("Continue"))),
        Step::new(tr("Address"))
            .with_content_box(panel(tr("Postal code, street and number."), tr("Validate"))),
        Step::new(tr("Review")).with_content_box(panel(tr("Check the data."), tr("Finish"))),
    ]
}
