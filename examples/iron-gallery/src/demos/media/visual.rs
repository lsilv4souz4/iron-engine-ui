use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::prelude::Signal;
// Interactive demos of MD3 components: icons, badges and dividers.

use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::widgets::{Md3Badge, Md3Divider, Md3Icon};
use md3_icons::Md3IconPaths;

pub const PAGE: Page = Page::new("visual",build_visual_demo,GallerySection::Components,"Media and icons","Vector icons, badges and dividers","Vector icons, badges and dividers.","let icon = Md3Icon::from_path(Md3IconPaths::HOME);\nlet badge = Md3Badge::count_default(3);\nlet divider = Md3Divider::horizontal_default();")
.with_playground(build_visual_playground);

/// Playground: vector icon size (dp), with the sample theme color.
pub fn build_visual_playground() -> Box<dyn Widget> {
    let size = Signal::new(48.0f32);
    let key = move || size.try_get().unwrap_or(48.0).round() as i32;
    Playground::new(key, |&px| {
        Box::new(Md3Icon::new(
            Md3IconPaths::HOME,
            Argb::from_rgb(103, 80, 164),
            px as f32,
        ))
    })
    .slider(tr("Size (dp)"), 16.0, 96.0, size)
    .code(move || {
        format!(
            "let icon = Md3Icon::new(Md3IconPaths::HOME, Argb::from_rgb(103, 80, 164), {}.0);",
            key()
        )
    })
    .build()
}

pub fn build_visual_demo() -> Box<dyn Widget> {
    let mut col = page();

    let mut row_icons = FlexContainer::row();
    row_icons.style.gap_col = CssValue::Dp(16.0);
    row_icons.add_child(Md3Icon::from_path(Md3IconPaths::HOME));
    row_icons.add_child(Md3Icon::from_path(Md3IconPaths::SETTINGS));
    row_icons.add_child(Md3Icon::from_path(Md3IconPaths::CHECK));
    row_icons.add_child(Md3Icon::from_path(Md3IconPaths::ADD));
    row_icons.add_child(Md3Icon::from_path(Md3IconPaths::SEARCH));

    let mut row_badges = FlexContainer::row();
    row_badges.style.gap_col = CssValue::Dp(16.0);
    row_badges.add_child(Md3Badge::count_default(3));
    row_badges.add_child(Md3Badge::count_default(99));
    row_badges.add_child(Md3Badge::dot_default());

    row_icons.add_child(Md3Icon::new(
        Md3IconPaths::HOME,
        Argb::from_rgb(103, 80, 164),
        48.0,
    ));
    col.add_child(section(
        tr("Vector icons: 24 dp and custom sizes."),
        "",
        row_icons,
    ));
    col.add_child(Md3Divider::horizontal_default());
    col.add_child(section(
        tr("Badges"),
        tr("Counter, high counter and dot."),
        row_badges,
    ));
    Box::new(col)
}
