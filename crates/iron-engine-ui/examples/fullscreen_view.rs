//! App-F1: a preview that goes fullscreen through the toolbar button (or
//! Esc to go back). `FullscreenView` moves the child elsewhere without rebuilding it
//! and asks the window for fullscreen with `with_window_fullscreen(true)`.
//!
//! cargo run --release -p iron-engine-ui --example fullscreen_view
use iron_engine_ui::prelude::*;
use md3_design::color::Argb;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let controller = FullscreenController::new();

    // Preview: a colored box with a label; the same widget appears inline and in
    // full screen.
    let preview = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0))
            .with_gap(8.0),
    )
    .with_child(Md3Text::new("Preview"))
    .with_child(Md3Surface {
        bg_color: Argb::from_rgb(0x1E, 0x88, 0x5A),
        use_theme_colors: false,
        flex_style: FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Percent(100.0)),
        ..Md3Surface::default()
    });

    let toggle = controller.clone();
    let toolbar = FlexContainer::new(FlexDivStyle::row().with_gap(8.0)).with_child(
        Md3Button::new("Tela cheia (F)", ButtonVariant::Filled).with_on_click(move || {
            toggle.toggle();
        }),
    );

    let view = FullscreenView::new(preview, controller)
        .with_label("Full-screen preview")
        .with_window_fullscreen(true)
        .with_style(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Px(300.0)),
        );

    let root = FlexContainer::new(FlexDivStyle::col().with_gap(12.0).with_padding_all(16.0))
        .with_child(toolbar)
        .with_child(view);

    WinitApp::new("Iron Engine UI · Tela cheia", 800, 600)
        .with_root(root)
        .run()
}
