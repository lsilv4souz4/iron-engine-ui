//! "Deferred loading" page: blocks that are built only when something asks
//! for them (an action, a condition, the idle moment of the app), and a
//! block whose data loads off the UI thread, with its waiting, loading and
//! error states. Nothing here runs until asked, so the page rests.
use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const PAGE: Page = Page::new(
    "deferred_loading",
    build,
    GallerySection::Components,
    "Rendering",
    "Deferred loading",
    "Blocks built only when needed, and data loaded off the UI thread with its states.",
    "// Built at the first click or Enter on its placeholder.\nlet block = Md3Deferred::new(|| Box::new(heavy_panel()))\n    .with_trigger(DeferTrigger::Interaction)\n    .with_label(\"Show details\")\n    .with_placeholder(Md3Text::new(\"Show details\"));\n\n// Data prepared off the UI thread; the error state can try again.\nlet report = Md3Deferred::try_background(load_report, |report| Box::new(report_view(report)))\n    .with_prefetch(DeferTrigger::Idle)\n    .with_loading(|| Box::new(Md3Text::new(\"Loading…\")))\n    .with_error(|message, retry| {\n        Box::new(Md3Button::new(\"Try again\", ButtonVariant::Tonal).with_on_click(move || retry.retry()))\n    });\n\n// What the block is doing, for the rest of the screen.\nlet state: Signal<DeferState> = report.state();",
);

/// What a block built late shows: a few lines, as a real panel would.
fn content(lines: [&'static str; 2]) -> Box<dyn Widget> {
    let mut col = column(8.0);
    for line in lines {
        col.add_child(Md3Text::new(line));
    }
    Box::new(col)
}

/// The block and a line that says what it is doing.
fn with_state(block: Md3Deferred) -> FlexContainer {
    let state = block.state();
    let mut col = column(8.0);
    col.add_child(Md3Text::new(Prop::derived(move || {
        String::from(match state.get() {
            DeferState::Ready => tr("State: ready"),
            DeferState::Loading => tr("State: loading"),
            DeferState::Failed => tr("State: failed"),
            _ => tr("State: waiting"),
        })
    })));
    col.add_child(block);
    col
}

fn build() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(section(
        tr("Built when you ask"),
        tr("Click the line below, or focus it and press Enter. Until then its content does not exist."),
        with_state(
            Md3Deferred::new(|| {
                content([
                    tr("This panel was built by your action."),
                    tr("Its widgets did not exist before, and took no time when the page opened."),
                ])
            })
            .with_trigger(DeferTrigger::Interaction)
            .with_label(tr("Show the panel"))
            .with_placeholder(Md3Text::new(tr("Show the panel")))
            .with_placeholder_height(48.0),
        ),
    ));

    // Owned by the page, as the page is built inside its scope.
    let wanted = Signal::new(false);
    let mut by_condition = column(12.0);
    by_condition.add_child(
        crate::demos::common::wrap_row(12.0)
            .with_child(
                Md3Switch::new(false)
                    .with_label(tr("Advanced options"))
                    .with_on_change(move |on| wanted.set(on)),
            )
            .with_child(Md3Text::new(tr("Advanced options"))),
    );
    by_condition.add_child(with_state(
        Md3Deferred::new(|| {
            content([
                tr("Advanced options, built the first time the switch was turned on."),
                tr("Turning it off does not remove them: a block is built once."),
            ])
        })
        .with_trigger(DeferTrigger::when(wanted))
        .with_placeholder_height(0.0),
    ));
    col.add_child(section(
        tr("Built by a condition"),
        tr("The block waits for a value of the app."),
        by_condition,
    ));

    col.add_child(section(
        tr("Built when the app is idle"),
        tr("After the first frame, when there is no input and no animation, the app builds what was left for later."),
        with_state(
            Md3Deferred::new(|| {
                content([
                    tr("Built in the idle moment, without delaying the opening of the page."),
                    tr("Several blocks like this share a time budget per frame."),
                ])
            })
            .with_trigger(DeferTrigger::Idle)
            .with_placeholder_height(48.0),
        ),
    ));

    // The first load fails on purpose, to show the error state.
    let attempts = Arc::new(AtomicU32::new(0));
    let load = move || {
        std::thread::sleep(Duration::from_millis(600));
        if attempts.fetch_add(1, Ordering::Relaxed) == 0 {
            Err(tr("The server did not answer."))
        } else {
            Ok(tr("Report loaded on the second try."))
        }
    };
    col.add_child(section(
        tr("Data loaded off the UI thread"),
        tr("The work starts at your click and runs on another thread. The first try fails on purpose."),
        with_state(
            Md3Deferred::try_background(load, |line| {
                content([line, tr("The screen stayed free while the data loaded.")])
            })
            .with_trigger(DeferTrigger::Interaction)
            .with_label(tr("Load the report"))
            .with_placeholder(Md3Text::new(tr("Load the report")))
            .with_loading(|| Box::new(Md3Text::new(tr("Loading the report…"))))
            .with_error(|message, retry| {
                let mut col = column(8.0);
                col.add_child(Md3Text::new(message.to_owned()));
                col.add_child(
                    Md3Button::new(tr("Try again"), ButtonVariant::Tonal)
                        .with_on_click(move || retry.retry()),
                );
                Box::new(col)
            })
            .with_placeholder_height(48.0),
        ),
    ));
    Box::new(col)
}
