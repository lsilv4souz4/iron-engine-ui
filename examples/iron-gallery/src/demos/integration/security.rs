//! "Security" page: profile, limited attempts, sensitive fields and lock.
//!
//! The security state (profile, audit) comes from `crate::security_state`,
//! shared with `--mcp`.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::security_state;
use crate::template::section;
use iron_engine_ui::core::conductor::current_main_handle;
use iron_engine_ui::prelude::*;
use iron_engine_ui::security::{
    AttemptGuard, AttemptPolicy, IdleLock, Md3IdleLockGate, Md3LockScreen, Md3SecuritySettings,
};
use iron_engine_ui::widgets::{Md3OtpField, Md3PasswordField, Md3TextField};
use std::time::Duration;

pub const PAGE: Page = Page::new("security",security_demo,GallerySection::Components,"Integration","Security","Limited attempts, sensitive fields, idle lock and capture protection.","let guard = AttemptGuard::new(AttemptPolicy::default());\nlet password = Md3PasswordField::new(\"Password\")\n    .with_attempt_policy(guard, \"demo\", |s| s == \"1234\");\nlet token = Md3TextField::new(\"Token\").with_sensitive_copy(Duration::from_secs(10));");

/// "Security" page: settings, limited attempts, sensitive fields, idle lock
/// and capture protection.
pub fn security_demo() -> Box<dyn Widget> {
    let mut col = page();

    let mut settings =
        Md3SecuritySettings::new(security_state::policy()).with_audit(security_state::audit());
    if let Some(store) = security_state::store() {
        settings = settings.with_store(store);
    }
    col.add_child(section(tr("Security profile"), "", settings));

    let mut attempts = FlexContainer::col();
    let guard = AttemptGuard::new(AttemptPolicy {
        max_attempts: 3,
        ..AttemptPolicy::default()
    })
    .with_audit(security_state::audit());
    attempts.add_child(
        Md3PasswordField::new(tr("Test password"))
            .with_supporting_text(tr("The right password is 1234"))
            .with_attempt_policy(guard.clone(), "demo", |s| s == "1234"),
    );
    attempts.add_child(crate::demos::common::wide_control(
        Md3OtpField::new(6).with_attempt_policy(guard, "otp", |s| s == "123456"),
    ));
    col.add_child(section(tr("Limited attempts"), "", attempts));

    let mut sensitive = FlexContainer::col();
    sensitive.add_child(Md3TextField::new(tr("Card number (sensitive)")).with_sensitive(true));
    sensitive.add_child(
        Md3TextField::new(tr("Copyable token (clears in 10 s)"))
            .with_sensitive_copy(Duration::from_secs(10)),
    );
    col.add_child(section(tr("Sensitive fields"), "", sensitive));

    let lock = IdleLock::new(Some(Duration::from_secs(30)));
    let unlock = lock.clone();
    let screen = Md3LockScreen::new(
        AttemptGuard::new(AttemptPolicy::default()).with_audit(security_state::audit()),
        |s| s == "1234",
        move || unlock.unlock(),
    );
    let mut idle = FlexContainer::col();
    idle.add_child(Md3IdleLockGate::new(
        lock.clone(),
        Md3Text::new(tr("Protected content: disappears after 30 s without use")),
        screen,
    ));
    let block = lock.clone();
    idle.add_child(
        Md3Button::new(tr("Lock now"), ButtonVariant::Outlined).with_on_click(move || block.lock()),
    );
    col.add_child(section(tr("Idle lock"), "", idle));

    let mut capture = FlexContainer::col();
    capture.add_child(Md3Text::new(
        tr("Best-effort protection: the main window is excluded from captures when the system allows it."),
    ));
    capture.add_child(
        Md3Button::new(tr("Protect window from capture"), ButtonVariant::Filled).with_on_click(
            || {
                if let Some(h) = current_main_handle() {
                    let _ = h.post(|ctx| {
                        // Best-effort: the platform may refuse; the bool is not shown.
                        let _applied = ctx.set_capture_protection(true);
                    });
                }
            },
        ),
    );
    col.add_child(section(tr("Screen capture"), "", capture));
    Box::new(col)
}
