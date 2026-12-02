//! Independent consumer: cargo run -p iron-engine-ui --example motion_layout_toolbox
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let motion = MotionController::default();
    let width = Signal::new(640.0_f32);
    let mut page = FlexContainer::col();
    page.style = page.style.with_padding_all(24.0).with_gap(12.0);
    page.add_child(Md3Text::heading("Motion e layout públicos"));
    let state = motion.clone();
    page.add_child(
        Md3Button::new("Inverter alvo", ButtonVariant::Filled)
            .with_on_click(move || state.reverse()),
    );
    let status = Md3Text::new("");
    page.add_child(StateObserver::for_text(
        Md3MotionView::new(MotionKind::Spring, motion),
        &status,
        |view| view.status(),
    ));
    page.add_child(status);
    let state = width;
    page.add_child(
        Md3Button::new("Alternar largura", ButtonVariant::Outlined)
            .with_on_click(move || state.set(if state.get() == 640.0 { 320.0 } else { 640.0 })),
    );
    let mut panels = AdaptiveBox::new(500.0)
        .with_child(Md3Text::new("Painel A"))
        .with_child(Md3Text::new("Painel B"));
    panels.style.max_width = CssValue::Percent(100.0);
    panels.style.gap_col = CssValue::Dp(12.0);
    page.add_child(StateObserver::new(panels, |_| {}).with_layout_input(
        move || width.get(),
        |panels, width| panels.style.width = CssValue::Dp(width),
    ));
    WinitApp::new("Iron Engine UI · Motion/layout toolbox", 800, 700)
        .with_root(Md3ScrollView::new(page))
        .run()
}
