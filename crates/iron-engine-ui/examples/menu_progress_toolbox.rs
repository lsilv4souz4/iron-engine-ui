//! Independent consumer: cargo run -p iron-engine-ui --example menu_progress_toolbox
use iron_engine_ui::prelude::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut page = FlexContainer::col();
    page.style = page.style.with_gap(16.0).with_padding_all(24.0);
    page.add_child(Md3Text::heading("Menu and progress"));
    let output = Md3Text::new("Select an action");
    let text = output.signal();
    let progress = ProgressController::default();
    let state = progress.clone();
    page.add_child(
        Md3MenuButton::new(
            "Actions",
            vec![
                Md3MenuItem::new("start", "Start"),
                Md3MenuItem::new("pause", "Pause"),
                Md3MenuItem::new("unavailable", "Unavailable").disabled(),
                Md3MenuItem::new("reset", "Reset"),
            ],
        )
        .with_tooltip("Control the simulation from the menu")
        .with_on_selected(move |id| {
            match id {
                "start" => state.set_running(true),
                "pause" => state.set_running(false),
                "reset" => state.reset(),
                _ => {}
            }
            text.set(format!("Action: {id}"));
        }),
    );
    page.add_child(output);
    // Simulation is explicit. A real task reports progress through set_value.
    page.add_child(Md3ProgressView::new(progress).with_auto_advance(0.15));
    WinitApp::new("Iron Engine UI · Menu/progress toolbox", 640, 480)
        .with_root(Md3ScrollView::new(page))
        .run()
}
