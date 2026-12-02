//! "Background work" page: a worker with RemoteSignal and cancellation on leave.
use crate::catalog::GallerySection;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("background_work",build_background_work_demo,GallerySection::Components,"Feedback and progress","Background work","A worker reports progress through RemoteSignal, without the host, and cancels when the page is left.","let progress = Signal::new(0.0_f32);\nlet remote = progress.remote_scoped(&main_handle, scope.token());\nconductor::spawn_dedicated(\"export\", move || {\n    for step in 1..=50 {\n        if remote.set(step as f32 / 50.0).is_err() { return; } // page unmounted\n    }\n});");

/// A worker thread reports progress through `RemoteSignal`s. It
/// receives two remote writers and a cancellation token; it never sees the
/// host, the widgets or the signals, and the page holds no `Rc<RefCell>`.
/// The page owns a `TaskScope`: leaving it unmounts the page, cancels the
/// worker and skips every write still queued for the UI thread.
pub fn build_background_work_demo() -> Box<dyn Widget> {
    let scope = TaskScope::new();
    let page = scope.token();
    // Three graph signals owned by the page. The indicator and the
    // status text read them; no bridge, no manual redraw.
    let owner = Owner::new();
    let (progress, status_text, running) = owner.run(|| {
        (
            Signal::new(0.0_f32),
            Signal::new(String::from(tr(
                "Stopped. The work runs on its own thread, created by the conductor.",
            ))),
            Signal::new(None::<CancellationToken>),
        )
    });
    let status = Md3Text::new(status_text);

    let mut root = crate::demos::common::page();
    let mut controls = column(12.0);
    controls.add_child(
        Md3Button::new(tr("Start work"), ButtonVariant::Filled).with_on_click(move || {
            if let Some(previous) = running.try_with(|token| token.clone()).flatten() {
                previous.cancel();
            }
            let Some(main) = current_main_handle() else {
                status_text.set(tr("No host: run the gallery as an application.").into());
                return;
            };
            let token = page.child();
            // CancellationToken has no equality: force the write.
            running.set(Some(token.clone()));
            progress.set(0.0);
            status_text.set(tr("Working…").into());
            let remote_progress = progress.remote_scoped(&main, token.clone());
            let remote_status = status_text.remote_scoped(&main, token.clone());
            let worker = move || {
                const STEPS: u32 = 50;
                for step in 1..=STEPS {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    // Err: cancelled or page unmounted. Stop working.
                    if token.is_cancelled()
                        || remote_progress.set(step as f32 / STEPS as f32).is_err()
                    {
                        return;
                    }
                    let _ = remote_status.set(if is_pt() {
                        format!("Processando lote {step} de {STEPS}")
                    } else {
                        format!("Processing batch {step} of {STEPS}")
                    });
                }
                let _ = remote_status.set(tr("Done by the worker.").into());
            };
            if iron_engine_ui::core::conductor::spawn_dedicated("gallery-background-work", worker)
                .is_err()
            {
                status_text.set(
                    tr("Could not start the thread (the browser has no threads in this version).")
                        .into(),
                );
            }
        }),
    );
    controls.add_child(
        Md3Button::new(tr("Cancel"), ButtonVariant::Outlined).with_on_click(move || {
            if let Some(token) = running.try_with(|token| token.clone()).flatten() {
                token.cancel();
                running.set(None);
                status_text.set(tr("Canceled; pending writes discarded.").into());
            }
        }),
    );
    root.add_child(section(
        "Worker",
        tr("The worker receives only RemoteSignals and a token; the interface applies each value on the main thread."),
        controls,
    ));
    let mut feedback = column(12.0);
    feedback.add_child(Md3ProgressIndicator::linear_from(
        Prop::from(progress).some(),
    ));
    feedback.add_child(status);
    root.add_child(section(
        tr("Progress"),
        tr("Bar and status text; the main thread applies the remote writes."),
        feedback,
    ));
    // The page keeps the scope and the owner alive; unmounting drops both.
    Box::new(StateObserver::new(root, move |_| {
        let _owned = (&scope, &owner);
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn background_worker_updates_the_page_and_cancel_discards_late_writes() -> Result<(), String> {
        use iron_engine_ui::core::conductor::HeadlessHost;
        let mut host = HeadlessHost::new(); // becomes the current main handle
        let baseline = iron_engine_ui::core::graph::live_node_count();
        let mut root = build_background_work_demo();
        let start = button_id(root.as_ref(), "Start work").ok_or("Start button")?;
        let cancel = button_id(root.as_ref(), "Cancel").ok_or("Cancel button")?;
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        f.click_id(&mut root, &mut manager, start);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut seen = false;
        while !seen && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let _report = host.drain();
            f.text.clear();
            f.draw(&mut root);
            seen = f
                .text
                .iter()
                .any(|t| t.text.starts_with("Processing batch"));
        }
        assert!(seen, "the worker's writes reached the page");
        f.click_id(&mut root, &mut manager, cancel);
        std::thread::sleep(std::time::Duration::from_millis(120));
        let _report = host.drain();
        f.text.clear();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text.starts_with("Canceled")));
        // Unmounting the page with a run in flight cancels it as well.
        f.click_id(&mut root, &mut manager, start);
        drop(root);
        // The page's signals die with its owner and its token is cancelled:
        // the worker's next write fails and ends the thread (a full run would
        // take 2 s); a write already queued finds no target and changes nothing.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _report = host.drain();
        assert_eq!(
            iron_engine_ui::core::graph::live_node_count(),
            baseline,
            "the page's signals were freed on unmount"
        );
        Ok(())
    }
}
