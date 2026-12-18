//! "Sliders" page of the selection family: continuous and discrete, with
//! tick marks.
//!
//! Reference page of the template: an example in sections and a playground
//! with value, steps and disabled state.

use crate::catalog::GallerySection;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_PAGE};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{Md3Slider, SliderTicks, SliderValueLabel};

pub fn build_sliders_demo() -> Box<dyn Widget> {
    let mut col = column(GAP_PAGE);
    let status = Label::new(tr(
        "Drag the handle or use the arrow keys, PageUp/PageDown, Home and End.",
    ));
    let text = status.signal();
    col.add_child(section(
        tr("Continuous"),
        "",
        Md3Slider::new(tr("Volume"), 0.0, 100.0, 40.0)
            .with_value_formatter(|v| format!("{v:.0}%"))
            .with_on_change(move |v| text.set(format!("Volume: {v:.1}"))),
    ));
    let text = status.signal();
    col.add_child(section(
        tr("Discrete (4 intermediate steps)"),
        "",
        Md3Slider::new(tr("Quality"), 0.0, 100.0, 60.0)
            .with_steps(4)
            .with_on_change(move |v| {
                text.set(if is_pt() {
                    format!("Qualidade: {v:.0}")
                } else {
                    format!("Quality: {v:.0}")
                })
            }),
    ));
    // Tick marks and the value label: when each one shows.
    let mut marks = column(GAP_PAGE);
    marks.add_child(
        Md3Slider::new(tr("Brightness"), 0.0, 100.0, 70.0)
            .with_ticks(SliderTicks::Always)
            .with_value_label(SliderValueLabel::Always)
            .with_value_formatter(|v| format!("{v:.0}%")),
    );
    marks.add_child(
        Md3Slider::new(tr("Rating"), 0.0, 10.0, 6.0)
            .with_steps(9)
            .with_ticks(SliderTicks::Hidden)
            .with_value_label(SliderValueLabel::OnFocus),
    );
    col.add_child(section(
        tr("Tick marks and value label"),
        tr("Brightness: stop indicators at both ends and the label always visible. Rating: discrete with no ticks, the label shows while the slider has the focus."),
        marks,
    ));
    col.add_child(section(
        tr("Disabled"),
        "",
        Md3Slider::new(tr("Locked"), 0.0, 1.0, 0.3).with_disabled(true),
    ));
    col.add_child(status);
    Box::new(col)
}

/// Playground: initial value, steps and disabled.
pub fn build_sliders_playground() -> Box<dyn Widget> {
    let value = Signal::new(40.0f32);
    let steps = Signal::new(0usize);
    let disabled = Signal::new(false);
    // The value is rounded so the stage rebuilds once per whole unit.
    let key = move || {
        (
            value.try_get().unwrap_or(40.0).round() as i32,
            steps.try_get().unwrap_or(0),
            disabled.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(v, steps, disabled)| {
        let mut slider = Md3Slider::new(tr("Value"), 0.0, 100.0, v as f32)
            .with_value_formatter(|v| format!("{v:.0}"))
            .with_disabled(disabled);
        if steps > 0 {
            slider = slider.with_steps(steps as u32);
        }
        Box::new(slider)
    })
    .slider(tr("Initial value"), 0.0, 100.0, value)
    .select(
        tr("Steps"),
        &[tr("Continuous"), "1", "2", "3", "4", "5"],
        steps,
    )
    .switch(tr("Disabled"), disabled)
    .code(move || {
        let (v, steps, disabled) = key();
        let mut code = format!("let slider = Md3Slider::new(\"Value\", 0.0, 100.0, {v}.0)");
        if steps > 0 {
            code.push_str(&format!("\n    .with_steps({steps})"));
        }
        if disabled {
            code.push_str("\n    .with_disabled(true)");
        }
        code.push(';');
        code
    })
    .build()
}

pub const PAGE: Page = Page::new(
    "sliders",
    build_sliders_demo,
    GallerySection::Components,
    "Selection and values",
    "Sliders",
    "Continuous and discrete with tick marks, bar handle and a value label while dragging.",
    "let volume = Md3Slider::new(\"Volume\", 0.0, 100.0, 40.0)\n    .with_value_formatter(|v| format!(\"{v:.0}%\"))\n    .with_on_change(|v| println!(\"{v}\"));\nlet quality = Md3Slider::new(\"Quality\", 0.0, 100.0, 60.0).with_steps(4);",
)
.with_a11y(keys::CHOICE)
.with_playground(build_sliders_playground);
