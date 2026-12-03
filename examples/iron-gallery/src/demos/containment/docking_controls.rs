//! Demo controls compose public persistence commands; no local workspace adapter or I/O.
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::template::{column, section, GAP_SECTION};
use iron_engine_core::locale::{Locale, UiStrings};
use iron_engine_ui::prelude::*;
pub fn with_controls(
    demo: Box<dyn Widget>,
    controller: DockPersistenceController,
) -> Box<dyn Widget> {
    let mut root = FlexContainer::col();
    root.style.width = CssValue::Percent(100.0);
    root.style.gap_row = CssValue::Dp(12.0);
    let mut persistence = column(GAP_SECTION);
    let mut actions = wrap_row(8.0);
    let save = controller.clone();
    actions.add_child(
        Md3Button::new(tr("Save layout"), ButtonVariant::Outlined).with_on_click(move || {
            save.save();
        }),
    );
    let load = controller.clone();
    actions.add_child(
        Md3Button::new(tr("Restore saved layout"), ButtonVariant::Outlined).with_on_click(
            move || {
                load.load();
            },
        ),
    );
    persistence.add_child(actions);
    persistence.add_child(Md3Text::from_signal(controller.status_signal()));
    // A way forward when saving or restoring fails. The labels come from the
    // library's strings, as an app would use them.
    let strings = UiStrings::of(if is_pt() { Locale::PtBr } else { Locale::EnUs });
    let mut recovery = wrap_row(8.0);
    let retry = controller.clone();
    recovery.add_child(
        Md3Button::new(strings.persistence_retry, ButtonVariant::Text).with_on_click(move || {
            retry.retry();
        }),
    );
    let factory = controller.clone();
    recovery.add_child(
        Md3Button::new(strings.persistence_factory_layout, ButtonVariant::Text).with_on_click(
            move || {
                factory.restore_factory();
            },
        ),
    );
    persistence.add_child(recovery);
    persistence.add_child(Md3Text::new(strings.persistence_problem_hint));
    root.add_child(section(
        tr("Layout persistence"),
        tr("Saves only the layout; editor files are not written. If something fails, try again or go back to the factory layout."),
        persistence,
    ));
    root.add_child_box(demo);
    Box::new(root)
}
