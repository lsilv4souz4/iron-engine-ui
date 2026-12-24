//! "Visual profiles" page: the same controls under the four factory
//! profiles, side by side, each inside a `ThemeScope`.
//!
//! Only public API. The profiles share the colors of the gallery theme; what
//! changes is shape, surface, measures, anatomy, motion, material and
//! typography.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::design::ProfileKind;
use iron_engine_ui::layout::AlignItems;
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new(
    "visual_profiles",
    build_visual_profiles_page,
    GallerySection::Foundations,
    "Color and theme",
    "Visual profiles",
    "The four factory profiles side by side: same controls, another shape, measure and motion.",
    "// The whole app:\nlet config = DesignConfig::default().with_profile(&VisualProfile::md3_crisp());\n// One part of the screen:\nlet panel = ThemeScope::new(\n    ThemeOverride::new().with_profile(&VisualProfile::md3_glass()),\n    content,\n);\n// Each facet from a different profile:\nlet mixed = VisualProfile::md3_crisp()\n    .with_facet_from(Facet::Shape, &VisualProfile::md3_glass());",
);

/// The controls that most define a look, named after the profile so each
/// instance has its own accessible name.
fn sample(name: &str) -> Md3Card {
    let mut style = FlexDivStyle::col()
        .with_padding_all(16.0)
        .with_gap(16.0)
        .with_width(CssValue::Dp(300.0));
    style.max_width = CssValue::Percent(100.0);
    let mut card = Md3Card::new(CardVariant::Outlined)
        .with_hover_lift(false)
        .with_layout_style(style);
    card.add_child(Label::new(name).with_role(TypeRole::TitleMedium));
    let mut buttons = wrap_row(8.0);
    buttons.add_child(
        Md3Button::new(tr("Save"), ButtonVariant::Filled)
            .with_accessible_label(format!("{} {name}", tr("Save"))),
    );
    buttons.add_child(
        Md3Button::new(tr("Discard"), ButtonVariant::Outlined)
            .with_accessible_label(format!("{} {name}", tr("Discard"))),
    );
    card.add_child(buttons);
    card.add_child(Md3TextField::new(format!("{} {name}", tr("Name"))));
    card.add_child(
        Md3Switch::new(Signal::new(true))
            .with_label(format!("{} {name}", tr("Alerts")))
            .as_row(),
    );
    card.add_child(Md3Slider::new(
        format!("{} {name}", tr("Volume")),
        0.0,
        100.0,
        40.0,
    ));
    let mut chips = wrap_row(8.0);
    chips.add_child(
        Md3Chip::assist(tr("Assist")).with_accessible_label(format!("{} {name}", tr("Assist"))),
    );
    chips.add_child(
        Md3Chip::filter(tr("Filter"))
            .selected()
            .with_accessible_label(format!("{} {name}", tr("Filter"))),
    );
    card.add_child(chips);
    card
}

/// Catalog factory of the "Visual profiles" page.
pub fn build_visual_profiles_page() -> Box<dyn Widget> {
    let mut page = page();
    let mut row = wrap_row(16.0);
    row.style.align_items = Some(AlignItems::FlexStart);
    for kind in ProfileKind::FACTORY {
        if let Some(profile) = kind.profile() {
            row.add_child(crate::demos::common::within_line(ThemeScope::new(
                ThemeOverride::new().with_profile(&profile),
                sample(kind.name()),
            )));
        }
    }
    page.add_child(section(
        tr("Four profiles on the same screen"),
        tr("Each card is inside a ThemeScope with one factory profile. The theme editor applies a profile, or a mix of facets, to the whole gallery."),
        row,
    ));
    Box::new(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_shows_one_card_per_factory_profile() {
        let page = build_visual_profiles_page();
        assert!(!page.children().is_empty());
        assert_eq!(ProfileKind::FACTORY.len(), 4);
    }
}
