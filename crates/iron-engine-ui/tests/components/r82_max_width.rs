//! Every component with a width limit takes it in `with_max_width`,
//! through the one type `MaxWidth`. Without the option each keeps the width
//! it had; with it, the limit given; with `None`, the room it is given.

use crate::support::*;
use iron_engine_ui::css::MaxWidth;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    AttachmentInfo, Md3Attachment, Md3BlockUi, Md3BottomSheet, Md3ChipsField, Md3ColorPicker,
    Md3DatePicker, Md3DateRangePicker, Md3EmptyState, Md3InputGroup, Md3Popover, Md3SearchBar,
    Md3SideSheet, Md3Snackbar, Md3SpectrumPicker, Md3TextArea, Md3TextField, Md3TimePicker,
    Md3ToastHost, Md3TooltipBox, Notification, NotificationController, SheetController,
    SnackbarController, TooltipContent,
};
use md3_design::color::Argb;

const ROOM: f32 = 2000.0;

/// The default limit is the width in a wide container; a wider limit, the
/// three spellings of it and no limit at all are followed by the layout.
macro_rules! follows_the_limit {
    ($name:literal, $make:expr) => {{
        let mut default = $make;
        let limit = default
            .max_width()
            .ok_or(concat!($name, ": the default is a limit"))?;
        assert_eq!(std_layout(&mut default, ROOM)?.width, limit, $name);

        let wider = limit + 120.0;
        let mut by_number = $make.with_max_width(wider);
        assert_eq!(by_number.max_width(), Some(wider), $name);
        assert_eq!(std_layout(&mut by_number, ROOM)?.width, wider, $name);
        let mut by_option = $make.with_max_width(Some(wider));
        assert_eq!(std_layout(&mut by_option, ROOM)?.width, wider, $name);
        let mut by_type = $make.with_max_width(MaxWidth::dp(wider));
        assert_eq!(std_layout(&mut by_type, ROOM)?.width, wider, $name);
        // Less room than the limit: the room.
        assert_eq!(std_layout(&mut by_number, limit)?.width, limit, $name);

        let mut free = $make.with_max_width(None);
        assert_eq!(free.max_width(), None, $name);
        assert_eq!(std_layout(&mut free, ROOM)?.width, ROOM, $name);
        // Not a positive number: no limit either.
        assert_eq!($make.with_max_width(f32::NAN).max_width(), None, $name);
    }};
}

#[test]
fn r82_fields_follow_the_limit() -> Result<(), String> {
    follows_the_limit!("text field", Md3TextField::new("Name"));
    follows_the_limit!("text area", Md3TextArea::new("Notes"));
    follows_the_limit!("input group", Md3InputGroup::new(Md3TextField::new("Site")));
    follows_the_limit!("chips field", Md3ChipsField::new("Tags"));
    follows_the_limit!("search bar", Md3SearchBar::new("Search"));
    Ok(())
}

#[test]
fn r82_pickers_follow_the_limit() -> Result<(), String> {
    let seed = Argb::from_rgb(103, 80, 164);
    follows_the_limit!("colour picker", Md3ColorPicker::new(seed));
    follows_the_limit!("spectrum picker", Md3SpectrumPicker::new(seed));
    follows_the_limit!("date picker", Md3DatePicker::new(2026, 11));
    follows_the_limit!("date range picker", Md3DateRangePicker::new(2026, 11));
    follows_the_limit!("time picker", Md3TimePicker::new(10, 30, false));
    Ok(())
}

#[test]
fn r82_content_blocks_follow_the_limit() -> Result<(), String> {
    follows_the_limit!("empty state", Md3EmptyState::new("Nothing here"));
    Ok(())
}

#[test]
fn r82_defaults_are_the_widths_from_before() {
    let seed = Argb::from_rgb(103, 80, 164);
    assert_eq!(Md3TextField::new("a").max_width(), Some(320.0));
    assert_eq!(Md3TextArea::new("a").max_width(), Some(480.0));
    assert_eq!(
        Md3InputGroup::new(Md3TextField::new("a")).max_width(),
        Some(480.0)
    );
    assert_eq!(Md3ChipsField::new("a").max_width(), Some(480.0));
    assert_eq!(Md3ColorPicker::new(seed).max_width(), Some(640.0));
    assert_eq!(Md3SpectrumPicker::new(seed).max_width(), Some(320.0));
    assert_eq!(Md3DatePicker::new(2026, 11).max_width(), Some(360.0));
    assert_eq!(Md3TimePicker::new(10, 30, false).max_width(), Some(320.0));
    assert_eq!(
        Md3Attachment::new(AttachmentInfo::new("a", "a.pdf")).max_width(),
        Some(360.0)
    );
    assert_eq!(
        Md3BlockUi::new(FlexContainer::col()).max_width(),
        Some(280.0)
    );
    assert_eq!(
        Md3Popover::new(FlexContainer::col(), FlexContainer::col()).max_width(),
        Some(360.0)
    );
    let tip = |content| Md3TooltipBox::new(FlexContainer::col(), content);
    assert_eq!(tip(TooltipContent::plain("a")).max_width(), Some(200.0));
    assert_eq!(
        tip(TooltipContent::rich(None, "a")).max_width(),
        Some(320.0)
    );
    assert_eq!(
        Md3ToastHost::new(NotificationController::new(), FlexContainer::col()).max_width(),
        Some(360.0)
    );
}

#[test]
fn r82_snackbar_container_follows_the_limit() {
    let room = LayoutRect::new(0.0, 0.0, ROOM, 800.0);
    let bar = Md3Snackbar::new(SnackbarController::new());
    let limit = bar.max_width().unwrap_or(0.0);
    assert!(limit > 0.0, "the theme gives a limit");
    assert_eq!(bar.container_rect(room).width, limit);
    let wide = Md3Snackbar::new(SnackbarController::new()).with_max_width(limit + 200.0);
    assert_eq!(wide.container_rect(room).width, limit + 200.0);
    let free = Md3Snackbar::new(SnackbarController::new()).with_max_width(None);
    assert_eq!(free.max_width(), None);
    assert_eq!(free.container_rect(room).width, ROOM);
}

#[test]
fn r82_sheets_follow_the_limit() {
    let viewport = LayoutRect::new(0.0, 0.0, ROOM, 900.0);
    let side = || {
        Md3SideSheet::standard(
            FlexContainer::col(),
            FlexContainer::col(),
            SheetController::new(),
        )
    };
    let default = side();
    let limit = default.max_width().unwrap_or(0.0);
    assert_eq!(limit, 400.0, "the side sheet limit of the theme");
    assert_eq!(default.panel_rect(viewport).width, 400.0);
    // A width above the limit is held to it, as before.
    assert_eq!(side().with_width(640.0).panel_rect(viewport).width, 400.0);
    // With a higher limit the same width is given.
    let wide = side().with_max_width(720.0).with_width(640.0);
    assert_eq!(wide.max_width(), Some(720.0));
    assert_eq!(wide.panel_rect(viewport).width, 640.0);
    // Without a limit only the window holds it.
    let free = side().with_max_width(None).with_width(1200.0);
    assert_eq!(free.max_width(), None);
    assert_eq!(free.panel_rect(viewport).width, 1200.0);
    // The limit alone does not widen the sheet: the width does.
    assert_eq!(
        side().with_max_width(720.0).panel_rect(viewport).width,
        400.0
    );

    let bottom = || {
        Md3BottomSheet::modal(
            FlexContainer::col(),
            FlexContainer::col(),
            SheetController::new(),
        )
    };
    let default = bottom();
    let limit = default.max_width().unwrap_or(0.0);
    assert!(
        limit > 0.0 && limit < ROOM,
        "the bottom sheet limit of the theme"
    );
    assert_eq!(default.panel_rect(viewport).width, limit);
    assert_eq!(
        bottom()
            .with_max_width(limit + 300.0)
            .panel_rect(viewport)
            .width,
        limit + 300.0
    );
    assert_eq!(
        bottom().with_max_width(None).panel_rect(viewport).width,
        ROOM
    );
}

#[test]
fn r82_tooltip_wraps_at_the_limit() {
    let text = "a tip long enough to go past two hundred points of width without effort";
    let viewport = LayoutRect::new(0.0, 0.0, ROOM, 900.0);
    let anchor = LayoutRect::new(900.0, 400.0, 48.0, 48.0);
    let tip = |max: Option<MaxWidth>| {
        let tip = Md3TooltipBox::new(FlexContainer::col(), TooltipContent::plain(text));
        match max {
            Some(max) => tip.with_max_width(max),
            None => tip,
        }
    };
    let default = tip(None).tooltip_rect(anchor, viewport);
    assert!(default.width <= 200.0, "{default:?}");
    let wide = tip(Some(MaxWidth::dp(400.0))).tooltip_rect(anchor, viewport);
    assert!(wide.width > 200.0 && wide.width <= 400.0, "{wide:?}");
    assert!(wide.height < default.height, "fewer lines when wider");
    let free = tip(Some(MaxWidth::NONE)).tooltip_rect(anchor, viewport);
    assert!(free.width > wide.width, "{free:?}");
    assert!(free.height <= wide.height);
}

#[test]
fn r82_toasts_follow_the_limit() {
    let room = LayoutRect::new(0.0, 0.0, ROOM, 900.0);
    let width = |max: Option<MaxWidth>| {
        let controller = NotificationController::new();
        let host = Md3ToastHost::new(controller.clone(), FlexContainer::col());
        let mut host = match max {
            Some(max) => host.with_max_width(max),
            None => host,
        };
        controller.show(Notification::new("File saved"));
        host.tick(FRAME);
        let _ = std_layout(&mut host, ROOM);
        let _ = settle(&mut host);
        host.toast_rects(room).first().map(|(_, r)| r.width)
    };
    assert_eq!(width(None), Some(360.0));
    assert_eq!(width(Some(MaxWidth::dp(520.0))), Some(520.0));
    let free = width(Some(MaxWidth::NONE)).unwrap_or(0.0);
    assert!(free > 520.0 && free <= ROOM, "{free}");
}

/// The attachment hugs its content: the limit is where a long name stops.
#[test]
fn r82_attachment_stops_at_the_limit() -> Result<(), String> {
    let name = format!("{}.pdf", "annual-consolidated-report-".repeat(12));
    let make = || Md3Attachment::new(AttachmentInfo::new("a1", name.clone()));
    assert_eq!(std_layout(&mut make(), ROOM)?.width, 360.0);
    let mut wide = make().with_max_width(600.0);
    assert_eq!(wide.max_width(), Some(600.0));
    assert_eq!(std_layout(&mut wide, ROOM)?.width, 600.0);
    let mut free = make().with_max_width(None);
    assert!(std_layout(&mut free, ROOM)?.width > 600.0);
    // A short name keeps its own width under any limit.
    let short = || Md3Attachment::new(AttachmentInfo::new("a2", "a.pdf"));
    assert_eq!(
        std_layout(&mut short(), ROOM)?.width,
        std_layout(&mut short().with_max_width(None), ROOM)?.width
    );
    Ok(())
}
