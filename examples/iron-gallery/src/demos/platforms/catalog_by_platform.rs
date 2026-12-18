//! The "Platforms" page of the gallery. It lists every catalog
//! component with its category and platform badge, filtered by the platform
//! chosen in a segmented button. The filter index lives in the gallery
//! navigation state, so it survives page changes and rebuilds.

use crate::catalog::GallerySection;
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::section;
use iron_engine_ui::catalog::{self, ComponentInfo, Platform};
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::core::Widget;
use iron_engine_ui::prelude::TypeRole;
use iron_engine_ui::widgets::{Md3SegmentedButton, SegmentedButtonMode, SegmentedButtonSegment};

/// Catalog id of the platforms page.
pub const PLATFORMS_PAGE: &str = "platforms";

/// Filter options, in segment order: label and platform (`None` = all).
pub const FILTERS: [(&str, Option<Platform>); 4] = [
    ("All", None),
    ("Desktop", Some(Platform::Desktop)),
    ("Mobile", Some(Platform::Mobile)),
    ("Both", Some(Platform::Both)),
];

/// Components shown by filter index `filter` (out of range: all of them).
pub fn visible(filter: usize) -> impl Iterator<Item = &'static ComponentInfo> {
    let platform = FILTERS.get(filter).and_then(|(_, p)| *p);
    catalog::components()
        .iter()
        .filter(move |c| platform.is_none_or(|p| c.platform == p))
}

/// Summary line with the separate counts, e.g. "Desktop 11 · Mobile 5 · Both 95".
pub fn counts_line() -> String {
    Platform::ALL
        .iter()
        .map(|p| format!("{} {}", p.label(), catalog::count(*p)))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The platforms page with the filter at `selected`; `on_filter` receives the
/// index of every segment the user picks.
pub fn build_page(selected: usize, on_filter: impl Fn(usize) + 'static) -> Box<dyn Widget> {
    let mut page = FlexContainer::col();
    page.style = page.style.with_gap(12.0);
    let segments = FILTERS
        .iter()
        .map(|(label, _)| SegmentedButtonSegment::new(tr(label)))
        .collect();
    if let Ok(group) =
        Md3SegmentedButton::new(tr("Platform"), segments, SegmentedButtonMode::Single)
    {
        let index = selected.min(FILTERS.len().saturating_sub(1));
        page.add_child(section(
            tr("Platform filter"),
            "",
            group
                .with_selected_indices(vec![index])
                .with_on_change(move |indices| {
                    if let Some(index) = indices.first() {
                        on_filter(*index);
                    }
                }),
        ));
    }
    page.add_child(Label::new(counts_line()).with_role(TypeRole::BodyMedium));
    let mut rows = FlexContainer::col();
    rows.style = rows.style.with_gap(4.0);
    for info in visible(selected) {
        let mut row = FlexContainer::row();
        row.style = row
            .style
            .with_gap(12.0)
            .with_align_items(iron_engine_ui::layout::AlignItems::Center);
        row.style.wrap = iron_engine_ui::layout::FlexWrap::Wrap;
        row.add_child(Label::new(info.name).with_role(TypeRole::BodyLarge));
        row.add_child(Label::new(info.category.label()).with_role(TypeRole::BodyMedium));
        // The platform is information, not an action: a label, not
        // an assist chip (a chip is a keyboard stop with nothing to do).
        row.add_child(Label::new(info.platform.label()).with_role(TypeRole::LabelLarge));
        rows.add_child(row);
    }
    page.add_child(section(tr("Components"), "", rows));
    Box::new(page)
}

pub const PAGE: Page = Page::new(
    "platforms",
    build_all_platforms,
    GallerySection::Foundations,
    "Get started",
    "Platform coverage",
    "Every catalog component with its platform (Desktop, Mobile or Both), filterable.",
    "let n = iron_engine_ui::catalog::count(iron_engine_ui::catalog::Platform::Mobile);",
);

/// Catalog factory: the page with no filter. The gallery builds the page
/// itself, with the filter of its navigation state.
pub fn build_all_platforms() -> Box<dyn Widget> {
    build_page(0, |_| {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_filter_shows_exactly_the_catalog_count() {
        assert_eq!(visible(0).count(), catalog::components().len());
        for (index, (_, platform)) in FILTERS.iter().enumerate().skip(1) {
            let Some(platform) = platform else { continue };
            assert_eq!(visible(index).count(), catalog::count(*platform));
            assert!(visible(index).all(|c| c.platform == *platform));
        }
        let total: usize = Platform::ALL.iter().map(|p| catalog::count(*p)).sum();
        assert_eq!(total, catalog::components().len());
    }

    #[test]
    fn page_builds_for_every_filter_and_out_of_range_index() {
        for index in 0..=FILTERS.len() + 1 {
            let page = build_page(index, |_| {});
            assert!(!page.children().is_empty());
        }
        assert!(counts_line().starts_with("Desktop "));
    }
}
