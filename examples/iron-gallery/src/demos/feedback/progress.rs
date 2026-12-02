//! "Progress" page: library indicators; advance the progress with the button.
use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section, Playground};
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("feedback",build_progress_demo,GallerySection::Components,"Feedback and progress","Progress","Library indicators, with a button that advances the progress.","let progress = ProgressController::default();\nprogress.set_value(0.5);\nlet view = Md3ProgressView::new(progress);").with_playground(build_progress_playground);

pub fn build_progress_demo() -> Box<dyn Widget> {
    let controller = ProgressController::default();
    let mut root = page();
    let mut controls = column(12.0);
    // Each action is its own responsive flow item; no fixed offsets or custom rendering.
    let state = controller.clone();
    controls.add_child(
        Md3Button::new(tr("Advance 10%"), ButtonVariant::Filled).with_on_click(move || {
            state.set_running(false);
            state.set_value(state.snapshot().value.unwrap_or(0.0) + 0.1);
        }),
    );
    let state = controller.clone();
    controls.add_child(
        Md3Button::new(tr("Run / pause"), ButtonVariant::Outlined).with_on_click(move || {
            state.set_running(!state.snapshot().running);
        }),
    );
    let state = controller.clone();
    controls.add_child(
        Md3Button::new(tr("Reset progress"), ButtonVariant::Text)
            .with_on_click(move || state.reset()),
    );
    let state = controller.clone();
    controls.add_child(
        Md3Button::new(tr("Determinate / indeterminate"), ButtonVariant::Tonal).with_on_click(
            move || {
                let indeterminate = state.snapshot().value.is_some();
                state.set_indeterminate(indeterminate);
                state.set_running(indeterminate);
            },
        ),
    );
    root.add_child(section(
        tr("Controls"),
        tr("Advance, pause, reset or switch between determinate and indeterminate."),
        controls,
    ));
    root.add_child(section(
        tr("Indicator"),
        tr("Linear and circular, with the status label right below."),
        Md3ProgressView::new(controller).with_auto_advance(0.15),
    ));
    Box::new(root)
}

/// Playground: value, indeterminate mode and running state of `Md3ProgressView`.
pub fn build_progress_playground() -> Box<dyn Widget> {
    let value = Signal::new(0.0_f32);
    let indeterminate = Signal::new(false);
    let running = Signal::new(false);
    let key = move || {
        (
            value.try_get().unwrap_or(0.0),
            indeterminate.try_get().unwrap_or(false),
            running.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(value, indeterminate, running)| {
        let controller = ProgressController::default();
        controller.set_value(value / 100.0);
        controller.set_indeterminate(indeterminate);
        controller.set_running(running);
        Box::new(Md3ProgressView::new(controller))
    })
    .slider(tr("Value (%)"), 0.0, 100.0, value)
    .switch(tr("Indeterminate"), indeterminate)
    .switch(tr("Running"), running)
    .code(move || {
        let (value, indeterminate, running) = key();
        let mode = if indeterminate {
            "controller.set_indeterminate(true);".to_string()
        } else {
            format!("controller.set_value({:.2});", value / 100.0)
        };
        format!(
            "let controller = ProgressController::default();\n{mode}\ncontroller.set_running({running});\nlet view = Md3ProgressView::new(controller);"
        )
    })
    .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{button_id, ids_of, Frame};
    use iron_engine_ui::core::interaction::InteractionManager;

    #[test]
    fn composed_progress_demo_buttons_update_flow_content_and_reset() -> Result<(), String> {
        let mut root = build_progress_demo();
        let advance = button_id(root.as_ref(), "Advance 10%").ok_or("Advance 10% button")?;
        let run = button_id(root.as_ref(), "Run / pause").ok_or("Run button")?;
        let reset = button_id(root.as_ref(), "Reset progress").ok_or("Reset button")?;
        let mode = button_id(root.as_ref(), "Determinate / indeterminate")
            .ok_or("Determinate / indeterminate button")?;
        let view = ids_of::<Md3ProgressView>(root.as_ref())
            .first()
            .copied()
            .ok_or("Md3ProgressView")?;
        let mut f = Frame::default();
        let mut manager = InteractionManager::new();
        f.draw(&mut root);
        f.click_id(&mut root, &mut manager, advance);
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text.contains("10%")));
        f.click_id(&mut root, &mut manager, run);
        root.tick(1.0);
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text.contains("25%")));
        f.click_id(&mut root, &mut manager, mode);
        root.tick(0.1);
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text.contains("indeterminate")));
        f.click_id(&mut root, &mut manager, run);
        root.tick(0.1);
        root.tick(0.1);
        assert!(!root.tick(0.1));
        f.click_id(&mut root, &mut manager, reset);
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Progress: 0% · Paused"));
        let last_button = f.boxes.get(&mode).copied().ok_or("button layout")?;
        let view_box = f.boxes.get(&view).copied().ok_or("view layout")?;
        assert!(view_box.y >= last_button.y + last_button.height);
        assert!(
            view_box.height >= 100.0,
            "indicators and wrapping status must reserve layout height"
        );
        Ok(())
    }

    #[test]
    fn playground_progress_draws_the_view_for_the_controls() {
        let mut root = build_progress_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Progress: 0% · Paused"));
    }
}
