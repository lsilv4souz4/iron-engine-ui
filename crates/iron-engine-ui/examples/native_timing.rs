//! Manual Windows scenario: interact, leave idle, then close the window. CSV
//! export happens after the event loop, never during the measured frame path.
use iron_engine_ui::{core::diagnostics::UiDiagnostics, prelude::*};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let diagnostics = UiDiagnostics::new(20_000);
    let controller = CarouselController::default();
    let pages = (0..30)
        .map(|index| {
            Box::new(
                FlexContainer::col()
                    .with_child(Md3Text::heading(format!("Page {index}")))
                    .with_child(Md3TextField::new("Name").with_value("e\u{301} 👩‍💻 אבג")),
            ) as Box<dyn Widget>
        })
        .collect();
    let next = controller.clone();
    let root=FlexContainer::col()
        .with_child(Md3Text::new("Drag pages, edit fields, leave idle for 30 seconds, then close. CPU submission is not physical presentation."))
        .with_child(Md3Button::new("Next",ButtonVariant::Filled).with_on_click(move || next.select((next.selected()+1)%30)))
        .with_child(Md3Carousel::new(pages,controller));
    let app =
        WinitApp::new("Iron UI — native timing", 1000, 700).with_diagnostics(diagnostics.clone());
    if std::env::args().any(|arg| arg == "--material") {
        app.with_root(Md3Material::new(MaterialStyle::default(), root).with_theme_surface())
            .run()?;
    } else {
        app.with_root(root).run()?;
    }
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "native-timing.csv".into());
    let frames = diagnostics.frame_snapshot();
    let gpu: std::collections::HashMap<_, _> = diagnostics
        .gpu_snapshot()
        .into_iter()
        .map(|s| ((s.window, s.timing.tag), s.timing.elapsed_ns))
        .collect();
    let mut csv =
        String::from("window,frame,build_us,submit_us,present_call_us,gpu_profile_tag,gpu_ns\n");
    for (index, frame) in frames.iter().enumerate() {
        let elapsed = |time: Option<iron_engine_ui::time::Instant>| {
            time.map(|value| {
                value
                    .saturating_duration_since(frame.started)
                    .as_micros()
                    .to_string()
            })
            .unwrap_or_default()
        };
        csv.push_str(&format!(
            "{:?},{index},{},{},{},{},{}\n",
            frame.window,
            elapsed(frame.scene_built),
            elapsed(frame.submitted),
            elapsed(frame.present_called),
            frame
                .composition
                .and_then(|s| s.gpu_profile_tag)
                .map(|tag| tag.to_string())
                .unwrap_or_default(),
            frame
                .composition
                .and_then(|s| s.gpu_profile_tag)
                .and_then(|tag| gpu.get(&(frame.window, tag)))
                .map(|ns| ns.to_string())
                .unwrap_or_default()
        ));
    }
    std::fs::write(output, csv)?;
    println!(
        "{:?}\n{:?}",
        diagnostics.latency_summary(),
        diagnostics.frame_counters()
    );
    Ok(())
}
