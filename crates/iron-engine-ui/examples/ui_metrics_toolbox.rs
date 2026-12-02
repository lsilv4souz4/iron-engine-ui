//! Public consumer: global logical metrics, independent of the monitor DPI.
//! Run with --text-scale=2 --density=comfortable.
use iron_engine_ui::{prelude::*, window::WinitApp};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut metrics = UiMetrics::default();
    for arg in std::env::args().skip(1) {
        if let Some(scale) = arg.strip_prefix("--text-scale=") {
            metrics = metrics.with_text_scale(scale.parse()?)?;
        }
        if let Some(density) = arg.strip_prefix("--density=") {
            metrics = metrics.with_density(match density {
                "compact" => UiDensity::Compact,
                "standard" => UiDensity::Standard,
                "comfortable" => UiDensity::Comfortable,
                _ => return Err("Unknown density".into()),
            });
        }
    }
    let mut app = WinitApp::new("UI metrics · toolbox", 800, 700).with_ui_metrics(metrics);
    let handle = app.main_handle();
    let zoom = Md3MenuButton::new(
        "Text scale",
        vec![
            Md3MenuItem::new("100", "100%"),
            Md3MenuItem::new("200", "200%"),
        ],
    )
    .with_on_selected(move |id| {
        let scale = if id == "200" { 2. } else { 1. };
        let _ = handle.post(move |ctx| {
            if let Ok(metrics) = ctx.theme().ui_metrics().with_text_scale(scale) {
                ctx.set_ui_metrics(metrics);
            }
        });
    });
    let mut field = Md3TextField::new("Email address").with_value("name@domain.com");
    field.set_error_text(Some(
        "Validation message: text, geometry and cursor follow the global policy.".into(),
    ));
    let mut column = FlexContainer::col()
        .with_child(Md3Text::heading("Density and text at 200%"))
        .with_child(zoom)
        .with_child(field)
        .with_child(Md3Button::new("Save all changes", ButtonVariant::Filled))
        .with_child(Md3Chip::new("Active filters"))
        .with_child(Md3ColorPicker::default())
        .with_child(Md3DatePicker::default());
    column.style = column.style.with_padding_all(24.).with_gap(16.);
    app.set_root(Md3ScrollView::new(column));
    app.run()
}
