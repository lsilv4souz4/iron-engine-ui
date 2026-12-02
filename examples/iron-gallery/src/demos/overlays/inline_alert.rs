// Inline alert demo: public APIs only.

use crate::demos::common::page;
use crate::i18n::tr;
use crate::presentation::Label;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::widgets::{ButtonVariant, Md3Button, Md3InlineAlert, Severity};

pub fn inline_alert_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(
        tr("Inline alert: four severities in a tonal container. Warning and error announce with priority; info and success announce without interrupting. The close button is named \"Close alert\"."),
    ));
    col.add_child(Md3InlineAlert::new(
        Severity::Info,
        tr("Your list was saved as a draft."),
    ));
    col.add_child(
        Md3InlineAlert::new(Severity::Success, tr("Payment confirmed."))
            .with_title(tr("All good"))
            .with_closable(true)
            .with_on_close(|| {}),
    );
    col.add_child(
        Md3InlineAlert::new(
            Severity::Warning,
            tr("The session expires in five minutes."),
        )
        .with_title(tr("Attention"))
        .with_actions(vec![Box::new(Md3Button::new(
            tr("Extend"),
            ButtonVariant::Text,
        ))]),
    );
    col.add_child(
        Md3InlineAlert::new(Severity::Error, tr("The file could not be sent."))
            .with_title(tr("Upload failed"))
            .with_closable(true)
            .with_on_close(|| {}),
    );
    Box::new(col)
}
