//! "Expressive progress" page: linear and circular, flat and wavy.
use std::cell::Cell;
use std::rc::Rc;

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    ButtonVariant, LoadingIndicatorVariant, Md3Button, Md3CircularProgressIndicator,
    Md3LinearProgressIndicator, Md3LoadingIndicator, Md3ToggleButton, ProgressController,
    ToggleButtonVariant,
};

pub const PAGE: Page = Page::new("progress_expressive",build_progress_expressive_demo,GallerySection::Components,"Feedback and progress","Expressive progress","Linear and circular, flat and wavy, with a track gap, stop indicator and morphing loading.","let progress = ProgressController::default();\nprogress.set_value(0.4);\nlet wavy = Md3LinearProgressIndicator::bound(\"Download\", progress.clone()).with_wavy(true);\nlet spinner = Md3CircularProgressIndicator::indeterminate(\"Wait\");\nlet loader = Md3LoadingIndicator::new(\"Loading\")\n    .with_variant(LoadingIndicatorVariant::Contained);",
)
.with_playground(build_progress_expressive_playground);

pub fn build_progress_expressive_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr("Animation paused: the page stays at rest. Use Animate."));
    let determinate = ProgressController::default();
    determinate.set_value(0.4);
    let indeterminate = ProgressController::default();
    indeterminate.set_indeterminate(true);
    let loading = Rc::new(Cell::new(false));

    let mut controls = wrap_row(8.0);
    let (d, i, l, text) = (
        determinate.clone(),
        indeterminate.clone(),
        loading.clone(),
        status.signal(),
    );
    controls.add_child(
        Md3ToggleButton::new(tr("Animate"), ToggleButtonVariant::Tonal).with_on_toggle(move |on| {
            d.set_running(on);
            i.set_running(on);
            l.set(on);
            text.set(if on {
                tr("Animating (only while visible; static with reduced motion)").into()
            } else {
                tr("Animation paused").into()
            });
        }),
    );
    for (label, delta) in [("−10%", -0.1_f32), ("+10%", 0.1)] {
        let (d, text) = (determinate.clone(), status.signal());
        controls.add_child(
            Md3Button::new(label, ButtonVariant::Outlined).with_on_click(move || {
                let value = d.snapshot().value.unwrap_or(0.0);
                d.set_value(value + delta);
                let percent = d.snapshot().value.unwrap_or(0.0) * 100.0;
                text.set(if is_pt() {
                    format!("Progresso: {percent:.0}%")
                } else {
                    format!("Progress: {percent:.0}%")
                });
            }),
        );
    }
    col.add_child(section(tr("Controls"), "", controls));

    let mut linear = crate::template::column(8.0);
    linear.add_child(Md3LinearProgressIndicator::bound(
        tr("Download (flat)"),
        determinate.clone(),
    ));
    linear.add_child(
        Md3LinearProgressIndicator::bound(tr("Download (wavy)"), determinate.clone())
            .with_wavy(true),
    );
    linear.add_child(Md3LinearProgressIndicator::bound(
        tr("Loading (flat)"),
        indeterminate.clone(),
    ));
    linear.add_child(
        Md3LinearProgressIndicator::bound(tr("Loading (wavy)"), indeterminate.clone())
            .with_wavy(true),
    );
    linear.add_child(Md3LinearProgressIndicator::determinate(
        tr("Static 70%"),
        0.7,
    ));
    col.add_child(section(
        tr("Linear: flat, wavy and indeterminate"),
        "",
        linear,
    ));

    let mut circles = wrap_row(24.0);
    circles.add_child(Md3CircularProgressIndicator::bound(
        tr("Syncing"),
        determinate.clone(),
    ));
    circles.add_child(
        Md3CircularProgressIndicator::bound(tr("Syncing (wavy)"), determinate.clone())
            .with_wavy(true),
    );
    circles.add_child(Md3CircularProgressIndicator::bound(
        tr("Wait"),
        indeterminate.clone(),
    ));
    circles.add_child(
        Md3CircularProgressIndicator::bound(tr("Wait (wavy)"), indeterminate).with_wavy(true),
    );
    circles.add_child(Md3LoadingIndicator::new(tr("Loading")).with_running_flag(loading.clone()));
    circles.add_child(
        Md3LoadingIndicator::new(tr("Loading (contained)"))
            .with_variant(LoadingIndicatorVariant::Contained)
            .with_running_flag(loading),
    );
    circles.add_child(Md3LoadingIndicator::determinate("Upload 60%", 0.6));
    col.add_child(section(tr("Circular and loading indicator"), "", circles));
    col.add_child(status);
    Box::new(col)
}

/// Playground: value of the linear indicator, flat or wavy.
pub fn build_progress_expressive_playground() -> Box<dyn Widget> {
    let value = Signal::new(40.0f32);
    let wavy = Signal::new(false);
    // The value is rounded so the stage rebuilds once per whole percent.
    let key = move || {
        (
            value.try_get().unwrap_or(40.0).round() as i32,
            wavy.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(v, wavy)| {
        Box::new(
            Md3LinearProgressIndicator::determinate("Download", v as f32 / 100.0).with_wavy(wavy),
        )
    })
    .slider(tr("Value"), 0.0, 100.0, value)
    .switch(tr("Wavy"), wavy)
    .code(move || {
        let (v, wavy) = key();
        let mut code = format!(
            "let progress = Md3LinearProgressIndicator::determinate(\"Download\", {:.2});",
            v as f32 / 100.0
        );
        if wavy {
            code.push_str("\nlet progress = progress.with_wavy(true);");
        }
        code
    })
    .build()
}
