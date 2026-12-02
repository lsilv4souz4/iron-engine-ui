//! CSS grid: responsive catalog with `repeat(auto-fill, minmax(160dp, 1fr))`.
//!
//! cargo run -p iron-engine-ui --example grid_catalog
use iron_engine_ui::css::GridStyle;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{CardVariant, Md3Card, Md3Text};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // As many 160 dp columns as fit in the width; the remaining space is divided.
    let mut catalogo = GridContainer::new(GridStyle::auto_fill(160.0).with_gap(12.0));
    for i in 1..=12 {
        let cartao =
            Md3Card::new(CardVariant::Filled).with_child(Md3Text::new(format!("Transition {i}")));
        catalogo = catalogo.with_child(cartao);
    }

    WinitApp::new("Grid: catalog", 800, 600)
        .with_root(Md3ScrollView::new(catalogo))
        .run()
}
