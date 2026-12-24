//! "Selection" page of the selection family: switch, tri-state checkbox and
//! chips.

use crate::catalog::GallerySection;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::{Label, Observed};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::{CheckState, Md3Checkbox, Md3Chip, Md3Switch};
use md3_icons::Md3IconPaths;

pub fn build_selection_demo() -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(16.0);
    col.style = col.style.with_padding_all(16.0);

    let status = Label::new(tr("Select a control to see its value."));
    // Switches as settings rows: text on the left, switch on the right.
    // The library's row (`as_row`): 56 dp, the whole row is the target.
    let mut row_switches = crate::template::column(0.0);
    row_switches.style.width = CssValue::Dp(320.0);
    row_switches.style.max_width = CssValue::Percent(100.0);
    for (text, on, off) in [
        (tr("Wi-Fi"), true, false),
        (tr("Airplane mode"), false, false),
        (tr("Sync (disabled)"), false, true),
    ] {
        let mut switch = Md3Switch::new(on).with_label(text.to_string()).as_row();
        switch.disabled = off;
        row_switches.add_child(Observed::for_text(switch, &status, move |s| {
            let state = match (is_pt(), s.is_selected) {
                (true, true) => "ligado",
                (true, false) => "desligado",
                (false, true) => "on",
                (false, false) => "off",
            };
            format!("{text}: {state}")
        }));
    }

    // Icons in the thumb, and the change callback (fired only by the user).
    let mut row_icons = FlexContainer::row();
    row_icons.style.gap_col = CssValue::Dp(24.0);
    let text = status.signal();
    row_icons.add_child(
        Md3Switch::new(true)
            .with_label(tr("Notifications"))
            .with_thumb_icon(Md3IconPaths::CLOSE)
            .with_selected_thumb_icon(Md3IconPaths::CHECK)
            .with_on_change(move |on| {
                text.set(format!("{}: {}", tr("Notifications"), on_off(on)));
            }),
    );
    let text = status.signal();
    row_icons.add_child(
        Md3Switch::new(false)
            .with_label(tr("Dark theme"))
            .with_selected_thumb_icon(Md3IconPaths::DARK_MODE)
            .with_on_change(move |on| {
                text.set(format!("{}: {}", tr("Dark theme"), on_off(on)));
            }),
    );
    let text = status.signal();
    row_icons.add_child(
        Md3Checkbox::new(CheckState::Unchecked)
            .with_label(tr("Accept the terms"))
            .with_on_change(move |state| {
                text.set(format!(
                    "{}: {}",
                    tr("Accept the terms"),
                    match state {
                        CheckState::Checked => tr("Checked"),
                        CheckState::Unchecked => tr("Unchecked"),
                        CheckState::Indeterminate => tr("Indeterminate"),
                    }
                ));
            }),
    );

    let mut row_checks = FlexContainer::row();
    row_checks.style.gap_col = CssValue::Dp(16.0);
    row_checks.add_child(Observed::for_text(
        Md3Checkbox::new(CheckState::Checked).with_label(tr("Checked")),
        &status,
        |c| format!("Checkbox: {:?}", c.state),
    ));
    row_checks.add_child(Observed::for_text(
        Md3Checkbox::new(CheckState::Unchecked).with_label(tr("Unchecked")),
        &status,
        |c| format!("Checkbox: {:?}", c.state),
    ));
    row_checks.add_child(Observed::for_text(
        Md3Checkbox::new(CheckState::Indeterminate).with_label(tr("Indeterminate")),
        &status,
        |c| format!("Checkbox: {:?}", c.state),
    ));

    let mut disabled_check = Md3Checkbox::new(CheckState::Checked).with_label(tr("Disabled"));
    disabled_check.disabled = true;
    row_checks.add_child(disabled_check);

    let mut row_chips = crate::demos::common::wrap_row(12.0);
    // A chip is 32 dp tall: 16 dp between lines leave each its 48 dp target.
    row_chips.style.gap_row = CssValue::Dp(16.0);
    row_chips.add_child(Observed::for_text(
        Md3Chip::new(tr("Active filter")).selected(),
        &status,
        |c| {
            if is_pt() {
                format!("Filtro: {}", c.is_selected())
            } else {
                format!("Filter: {}", c.is_selected())
            }
        },
    ));
    row_chips.add_child(Md3Chip::new("Rust 1.90"));
    row_chips.add_child(Md3Chip::new("Wgpu 30"));

    col.add_child(crate::template::section(
        tr("Switch"),
        tr("Turns an option on or off right away, with no save button."),
        row_switches,
    ));
    col.add_child(crate::template::section(
        tr("Thumb icons and change callback"),
        tr("with_thumb_icon and with_selected_thumb_icon draw inside the thumb; with_on_change runs only when the user changes the control."),
        row_icons,
    ));
    col.add_child(crate::template::section(tr("Checkbox"), "", row_checks));
    col.add_child(crate::template::section(tr("Chips"), "", row_chips));
    col.add_child(Label::new(tr(
        "Mixed checkbox: click to clear it; Enter or Space toggles the selection.",
    )));
    col.add_child(status);
    Box::new(col)
}

pub const PAGE: Page = Page::new(
    "selection",
    build_selection_demo,
    GallerySection::Components,
    "Selection and values",
    "Switch, checkbox and chips",
    "Switch, tri-state checkbox and chips.",
    "let switch = Md3Switch::new(false);\nlet check = Md3Checkbox::new(CheckState::Indeterminate);",
)
.with_a11y(keys::CHOICE)
.with_playground(build_selection_playground);

/// Playground: control (switch, checkbox, chip), checked and disabled.
pub fn build_selection_playground() -> Box<dyn Widget> {
    use crate::template::Playground;
    use iron_engine_ui::prelude::Signal;
    let control = Signal::new(0usize);
    let checked = Signal::new(true);
    let disabled = Signal::new(false);
    let key = move || {
        (
            control.try_get().unwrap_or(0),
            checked.try_get().unwrap_or(false),
            disabled.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(control, checked, disabled)| -> Box<dyn Widget> {
        match control {
            1 => {
                let mut check = Md3Checkbox::new(if checked {
                    CheckState::Checked
                } else {
                    CheckState::Unchecked
                });
                check.disabled = disabled;
                Box::new(check)
            }
            2 => {
                let mut chip = Md3Chip::filter(tr("Sample filter")).with_selected(checked);
                chip.set_disabled(disabled);
                Box::new(chip)
            }
            _ => {
                let mut switch = Md3Switch::new(checked);
                switch.disabled = disabled;
                Box::new(switch)
            }
        }
    })
    .select(
        tr("Control"),
        &[tr("Switch"), tr("Checkbox"), tr("Filter chip")],
        control,
    )
    .switch(tr("Checked"), checked)
    .switch(tr("Disabled"), disabled)
    .code(move || {
        let (control, checked, disabled) = key();
        let (build, disable) = match control {
            1 => (
                format!(
                    "let mut check = Md3Checkbox::new(CheckState::{});",
                    if checked { "Checked" } else { "Unchecked" }
                ),
                "check.disabled = true;",
            ),
            2 => (
                format!(
                    "let mut chip = Md3Chip::filter(\"Sample filter\").with_selected({checked});"
                ),
                "chip.set_disabled(true);",
            ),
            _ => (
                format!("let mut switch = Md3Switch::new({checked});"),
                "switch.disabled = true;",
            ),
        };
        if disabled {
            format!("{build}\n{disable}")
        } else {
            build
        }
    })
    .build()
}

/// "On" or "Off" in the current language, for the status lines.
fn on_off(on: bool) -> &'static str {
    if on {
        tr("On")
    } else {
        tr("Off")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    /// The page must show a visible switch example: it has a "Switch"
    /// section with labelled settings rows.
    #[test]
    fn page_has_a_labelled_switch_section() {
        let mut root = build_selection_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        for text in ["Switch", "Wi-Fi", "Airplane mode", "Sync (disabled)"] {
            assert!(f.text.iter().any(|t| t.text == text), "{text}");
        }
    }
}
