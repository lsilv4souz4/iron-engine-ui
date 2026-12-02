// In-place edit, scroll to top and deferred mount demo: public APIs only.

use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::{
    Md3Deferred, Md3Inplace, Md3ScrollToTop, Md3ScrollView, ScrollState,
};

const SECTION_LINES: usize = 40;
const HEAVY_BLOCKS: usize = 3;
const HEAVY_LINES: usize = 60;

/// A "heavy" block (many lines): it is mounted only when it enters the
/// viewport.
fn heavy_block(index: usize) -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(4.0);
    col.add_child(Label::new(if is_pt() {
        format!("Bloco pesado {} (montado sob demanda)", index + 1)
    } else {
        format!("Heavy block {} (mounted on demand)", index + 1)
    }));
    for line in 0..HEAVY_LINES {
        col.add_child(Label::new(if is_pt() {
            format!(
                "Bloco {} - linha {}: texto de exemplo para ocupar altura.",
                index + 1,
                line + 1
            )
        } else {
            format!(
                "Block {} - line {}: sample text to take up height.",
                index + 1,
                line + 1
            )
        }));
    }
    Box::new(col)
}

pub fn utilities_demo() -> Box<dyn Widget> {
    let mut page = FlexContainer::col();
    page.style.gap_row = CssValue::Dp(12.0);
    page.style = page.style.with_padding_all(16.0);

    page.add_child(Label::new(
        tr("In-place edit: click the title (or press Enter on it) to edit, Enter confirms and Esc cancels."),
    ));
    page.add_child(Md3Inplace::new("Quarterly report").with_on_commit(|_value| {}));

    // Long page: the button appears after 400 dp of scrolling.
    let state = ScrollState::new();
    let mut long = FlexContainer::col();
    long.style.gap_row = CssValue::Dp(6.0);
    for line in 0..SECTION_LINES {
        long.add_child(Label::new(if is_pt() {
            format!("Seção longa, linha {}", line + 1)
        } else {
            format!("Long section, line {}", line + 1)
        }));
    }
    for index in 0..HEAVY_BLOCKS {
        long.add_child(Md3Deferred::new(move || heavy_block(index)).with_placeholder_height(240.0));
    }
    page.add_child(Md3ScrollView::new(long).with_state(state.clone()));
    page.add_child(Md3ScrollToTop::new(state));

    Box::new(page)
}
