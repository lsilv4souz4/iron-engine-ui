//! Avatars (initials with a color stable per name, icon, image with async
//! decoding, the five sizes, the two shapes and a badge) and an overlapping
//! group with a "+n" chip. Only composes public library APIs.

use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::badge::BadgeContent;
use iron_engine_ui::widgets::{
    AvatarContent, AvatarShape, AvatarSize, ImageSource, Md3Avatar, Md3AvatarGroup,
};
use md3_icons::Md3IconPaths;

use crate::demos::common::page;
use crate::i18n::tr;
use crate::presentation::Label;

const PHOTO_BMP: &[u8] = include_bytes!("../../../assets/images/photo.bmp");

const PEOPLE: [&str; 7] = [
    "Anna Smith",
    "Bruno Lee",
    "Carla Diaz",
    "David Nolan",
    "Erica Ross",
    "Frank Miller",
    "Gabi Prado",
];

fn row() -> FlexContainer {
    let mut row = FlexContainer::row();
    row.style.gap_col = CssValue::Dp(16.0);
    row
}

/// Sizes, shapes, contents, badge and group.
pub fn avatar_demo() -> Box<dyn Widget> {
    let mut col = page();

    col.add_child(Label::new(tr(
        "Sizes xs to xl (initials, color stable per name)",
    )));
    let mut sizes = row();
    for (size, name) in [
        AvatarSize::Xs,
        AvatarSize::Sm,
        AvatarSize::Md,
        AvatarSize::Lg,
        AvatarSize::Xl,
    ]
    .into_iter()
    .zip(PEOPLE)
    {
        sizes.add_child(Md3Avatar::initials(name).with_size(size));
    }
    col.add_child(sizes);

    col.add_child(Label::new(tr("Shapes, icon, image and badge")));
    let mut kinds = row();
    kinds.add_child(
        Md3Avatar::initials("Anna Smith")
            .with_size(AvatarSize::Lg)
            .with_shape(AvatarShape::Rounded),
    );
    kinds.add_child(
        Md3Avatar::new(AvatarContent::Icon(Md3IconPaths::PERSON))
            .with_size(AvatarSize::Lg)
            .with_label(tr("Guest")),
    );
    kinds.add_child(
        Md3Avatar::new(AvatarContent::Image(ImageSource::bmp(PHOTO_BMP)))
            .with_size(AvatarSize::Lg)
            .with_label("Carla Diaz"),
    );
    kinds.add_child(
        Md3Avatar::initials("Bruno Lee")
            .with_size(AvatarSize::Lg)
            .with_badge(BadgeContent::Count(4)),
    );
    kinds.add_child(
        Md3Avatar::initials("David Nolan")
            .with_size(AvatarSize::Lg)
            .with_badge(BadgeContent::Dot),
    );
    col.add_child(kinds);

    col.add_child(Label::new(tr("Group (max 4, +n chip)")));
    col.add_child(
        Md3AvatarGroup::new(PEOPLE.iter().map(|n| Md3Avatar::initials(*n)).collect()).with_max(4),
    );

    Box::new(col)
}
