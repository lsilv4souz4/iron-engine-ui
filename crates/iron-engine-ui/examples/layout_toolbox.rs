//! Standalone native consumer: cargo run -p iron-engine-ui --example layout_toolbox
use iron_engine_ui::prelude::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut root = FlexContainer::col();
    root.style = FlexDivStyle::col()
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Percent(100.0))
        .with_padding_all(24.0)
        .with_gap(16.0);
    root.add_child(Md3TopAppBar::new("Layout toolbox"));
    let mut responsive = AdaptiveBox::new(600.0);
    responsive.style = FlexDivStyle::row().with_gap(16.0);
    responsive.add_child(
        Md3Card::new(CardVariant::Filled)
            .with_child(Md3Button::new("Primeiro painel", ButtonVariant::Filled)),
    );
    responsive.add_child(Md3Card::new(CardVariant::Outlined).with_child(Md3TextField::new("Nome")));
    root.add_child(responsive);
    if let Some(symbol) = find_symbol("home") {
        root.add_child(
            Md3Icon::from_symbol(symbol)
                .with_symbol_style(MaterialSymbolStyle::Rounded)
                .with_size(32.0),
        );
    }
    let mut scene = FlexContainer::col();
    scene.style = FlexDivStyle::col().with_height(CssValue::Dp(240.0));
    scene.add_child(Md3Button::new("No fluxo relativo", ButtonVariant::Tonal));
    let mut anchored = FlexContainer::row().with_child(Md3Button::new(
        "Ancorado no rodapé",
        ButtonVariant::Outlined,
    ));
    anchored.style = anchored
        .style
        .with_position(LayoutPosition::Absolute)
        .with_inset(
            CssValue::Auto,
            CssValue::Dp(16.0),
            CssValue::Dp(16.0),
            CssValue::Auto,
        );
    scene.add_child(anchored);
    root.add_child(scene);
    WinitApp::new("Iron Engine UI · Layout toolbox", 960, 640)
        .with_root(root)
        .run()?;
    Ok(())
}
