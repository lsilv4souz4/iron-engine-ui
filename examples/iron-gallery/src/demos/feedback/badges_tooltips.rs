//! "Badges and tooltips" page: badges and plain and rich tooltips.
use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::tr;
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{section, Playground};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::Signal;
use iron_engine_ui::widgets::{
    BadgeContent, IconButtonVariant, Md3BadgedBox, Md3Icon, Md3IconButton, Md3TooltipBox,
    TooltipContent,
};
use md3_icons::Md3IconPaths;

const TOOLTIP_OPTIONS: [&str; 3] = ["Share link", "Move to trash", "Open details"];

/// Playground: badge number (0 hides it), visibility and tooltip text.
pub fn build_badges_tooltips_playground() -> Box<dyn Widget> {
    let count = Signal::new(3.0_f32);
    let visible = Signal::new(true);
    let tooltip = Signal::new(0usize);
    let key = move || {
        (
            count.try_get().unwrap_or(3.0).max(0.0) as u32,
            visible.try_get().unwrap_or(true),
            tooltip.try_get().unwrap_or(0),
        )
    };
    Playground::new(key, |&(count, visible, tooltip)| {
        let mut inbox = Md3BadgedBox::new(
            Md3IconButton::new(Md3IconPaths::NOTIFICATIONS, tr("Notifications")),
            BadgeContent::Count(count),
        );
        if !visible {
            inbox.set_badge(None);
        }
        let text = TOOLTIP_OPTIONS.get(tooltip).copied().unwrap_or(TOOLTIP_OPTIONS[0]);
        let share = Md3TooltipBox::new(
            Md3IconButton::new(Md3IconPaths::SHARE, tr("Share")),
            TooltipContent::plain(tr(text)),
        );
        let mut row = wrap_row(16.0);
        row.add_child(inbox);
        row.add_child(share);
        Box::new(row)
    })
    .slider(tr("Badge number"), 0.0, 1000.0, count)
    .switch(tr("Badge visible"), visible)
    .select(tr("Tooltip text"), &TOOLTIP_OPTIONS.map(tr), tooltip)
    .code(move || {
        let (count, visible, tooltip) = key();
        let text = TOOLTIP_OPTIONS.get(tooltip).copied().unwrap_or(TOOLTIP_OPTIONS[0]);
        let hide = if visible { "" } else { "\ninbox.set_badge(None);" };
        format!(
            "let inbox = Md3BadgedBox::new(\n    Md3IconButton::new(Md3IconPaths::NOTIFICATIONS, \"Notifications\"),\n    BadgeContent::Count({count}),\n);{hide}\nlet share = Md3TooltipBox::new(\n    Md3IconButton::new(Md3IconPaths::SHARE, \"Share\"),\n    TooltipContent::plain(\"{text}\"),\n);"
        )
    })
    .build()
}

pub const PAGE: Page = Page::new("badges_tooltips",build_badges_tooltips_demo,GallerySection::Components,"Feedback and progress","Badges and tooltips","Dot or number badge (up to 999+) on icon buttons, and plain and rich tooltips on hover or focus.","let inbox = Md3BadgedBox::new(\n    Md3IconButton::new(Md3IconPaths::NOTIFICATIONS, \"Notifications\"),\n    BadgeContent::Count(3),\n);\nlet share = Md3TooltipBox::new(\n    Md3IconButton::new(Md3IconPaths::SHARE, \"Share\"),\n    TooltipContent::plain(\"Share link\"),\n);").with_playground(build_badges_tooltips_playground);

pub fn build_badges_tooltips_demo() -> Box<dyn Widget> {
    let mut col = page();
    let status = Label::new(tr(
        "Hover or focus with Tab to see the tooltips; Esc closes.",
    ));

    let mut badges = wrap_row(16.0);
    badges.style.align_items = Some(iron_engine_ui::layout::AlignItems::Center);
    let text = status.signal();
    badges.add_child(
        Md3BadgedBox::new(
            Md3IconButton::new(Md3IconPaths::NOTIFICATIONS, tr("Notifications"))
                .with_on_click(move || text.set(tr("Notifications opened").into())),
            BadgeContent::Count(3),
        )
        .with_accessible_description(tr("3 new notifications")),
    );
    badges.add_child(Md3BadgedBox::new(
        Md3IconButton::new(Md3IconPaths::PERSON, tr("Account")),
        BadgeContent::Dot,
    ));
    badges.add_child(Md3BadgedBox::new(
        Md3IconButton::new(Md3IconPaths::FOLDER, tr("Files"))
            .with_variant(IconButtonVariant::Tonal),
        BadgeContent::Count(1500),
    ));
    badges.add_child(Md3BadgedBox::new(
        Md3Icon::from_path(Md3IconPaths::HOME),
        BadgeContent::Text(tr("New").into()),
    ));
    col.add_child(section(
        tr("Badges: dot, number and 999+ limit"),
        "",
        badges,
    ));

    let mut tips = wrap_row(16.0);
    let text = status.signal();
    tips.add_child(Md3TooltipBox::new(
        Md3IconButton::new(Md3IconPaths::SHARE, tr("Share"))
            .with_on_click(move || text.set(tr("Link copied").into())),
        TooltipContent::plain(tr("Share link")),
    ));
    tips.add_child(Md3TooltipBox::new(
        Md3IconButton::new(Md3IconPaths::DELETE, tr("Delete"))
            .with_variant(IconButtonVariant::Outlined),
        TooltipContent::plain(tr("Move to trash")),
    ));
    tips.add_child(Md3TooltipBox::new(
        Md3IconButton::new(Md3IconPaths::INFO, tr("About storage"))
            .with_variant(IconButtonVariant::Filled),
        TooltipContent::rich(
            Some(tr("Offline storage").into()),
            tr("Marked files stay available offline after the first sync."),
        ),
    ));
    // A rich tooltip with actions stays open while the pointer moves onto
    // its buttons; the persistent one stays until Escape or a click outside.
    let learn = status.signal();
    let enable = status.signal();
    tips.add_child(
        Md3TooltipBox::new(
            Md3IconButton::new(Md3IconPaths::SETTINGS, tr("Backup"))
                .with_variant(IconButtonVariant::Tonal),
            TooltipContent::rich(
                Some(tr("Automatic backup").into()),
                tr("Copies new photos to the cloud while the device charges."),
            )
            .with_action(tr("Learn more"), move || {
                learn.set(tr("Tooltip action: Learn more").into())
            })
            .with_action(tr("Turn on"), move || {
                enable.set(tr("Tooltip action: Turn on").into())
            }),
        )
        .with_persistent(true),
    );
    col.add_child(section(
        tr("Plain and rich tooltips"),
        tr("The last one has two actions and stays open until Escape, a click outside or an action."),
        tips,
    ));
    col.add_child(status);
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::{find_mut, Frame};

    #[test]
    fn playground_badge_shows_the_count() -> Result<(), String> {
        let mut root = build_badges_tooltips_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "3"));
        let badge = find_mut::<Md3BadgedBox>(root.as_mut()).ok_or("Md3BadgedBox")?;
        assert_eq!(badge.badge_text().as_deref(), Some("3"));
        Ok(())
    }
}
