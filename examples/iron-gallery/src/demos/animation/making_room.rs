//! "Panels and bars that make room": entrances out of an element, bars that shrink, and a picture that goes on under a side bar.
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{section, text};
use iron_engine_ui::core::scroll_controller::ScrollState;
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

pub const PAGE: Page = Page::new(
    "making_room",
    build,
    GallerySection::Animations,
    "Choreography",
    "Panels and bars that make room",
    "Panels out of a button, bars that shrink with the scroll and a picture under a side bar.",
    "let button = SharedElement::new();\nlet opener = Md3Animated::new(MotionProps::new(), opener).with_shared_element(&button);\nlet modal = Md3Modal::new(page, content, controller).with_entrance(PanelEntrance::From(button));\nlet bar = Md3NavigationBar::new(\"Main\", destinations).with_minimize_on_scroll(&scroll);\nlet side = Md3Material::glass(GlassVariant::Regular, menu).with_extended_backdrop(MaterialEdge::Right);",
);

fn stage(width: f32, height: f32) -> FlexDivStyle {
    let mut style = FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(height));
    style.max_width = CssValue::Percent(100.0);
    style.flex_shrink = 0.0;
    style
}

/// A button others come out of.
fn opener(label: &'static str, from: &SharedElement, open: impl Fn() + 'static) -> Md3Animated {
    Md3Animated::new(
        MotionProps::new(),
        Md3Button::new(tr(label), ButtonVariant::Tonal).with_on_click(open),
    )
    .with_shared_element(from)
}

fn entrances() -> Md3Modal {
    let (dialog, sheet) = (ModalController::new(), SheetController::new());
    let (from_dialog, from_sheet) = (SharedElement::new(), SharedElement::new());
    let (show, rise) = (dialog.clone(), sheet.clone());
    let buttons = wrap_row(16.0)
        .with_child(opener("Open dialog", &from_dialog, move || show.open()))
        .with_child(opener("Open sheet", &from_sheet, move || rise.show()));
    let mut base = FlexContainer::new(stage(640.0, 320.0)).with_child(buttons);
    base.style = base.style.with_padding_all(16.0);
    let close = dialog.clone();
    let content = FlexContainer::col()
        .with_child(Md3Text::new(tr(
            "It came out of the button and goes back there.",
        )))
        .with_child(
            Md3Button::new(tr("Close"), ButtonVariant::Text).with_on_click(move || close.close()),
        );
    let with_sheet = Md3BottomSheet::modal(base, Md3Text::new(tr("Sheet content.")), sheet)
        .with_title(tr("Actions"))
        .with_entrance(PanelEntrance::From(from_sheet));
    Md3Modal::new(with_sheet, content, dialog).with_entrance(PanelEntrance::From(from_dialog))
}

fn bars() -> FlexContainer {
    let scroll = ScrollState::new();
    let mut rows = FlexContainer::col();
    rows.style = rows.style.with_padding_all(16.0);
    for index in 1..=40 {
        rows.add_child(Md3Text::new(format!("{} {index}", tr("Item"))));
    }
    let mut list = FlexContainer::col().with_child(
        Md3ScrollView::new(rows)
            .with_state(scroll.clone())
            .with_label(tr("List")),
    );
    list.style = list
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(0.0));
    list.style.flex_grow = 1.0;
    let destinations = vec![
        NavDestination::new(tr("Home"), Md3IconPaths::HOME),
        NavDestination::new(tr("Favorites"), Md3IconPaths::FAVORITE),
        NavDestination::new(tr("Profile"), Md3IconPaths::PERSON),
    ];
    FlexContainer::new(stage(420.0, 360.0))
        .with_child(list)
        .with_child(
            Md3NavigationBar::new(tr("Bar that shrinks"), destinations)
                .with_minimize_on_scroll(&scroll),
        )
}

/// A picture made of hills, so the mirror shows.
fn picture() -> FlexContainer {
    let sky = Gradient::linear(
        180.0,
        [
            (0.0, Argb::from_rgb(60, 90, 190)),
            (0.6, Argb::from_rgb(250, 160, 130)),
            (1.0, Argb::from_rgb(90, 50, 90)),
        ],
    );
    let mut picture = FlexContainer::row();
    picture.set_box_style(Some(BoxStyle::new().background(sky)));
    picture.style.align_items = Some(iron_engine_ui::layout::AlignItems::FlexEnd);
    for (index, height) in [120.0, 190.0, 90.0, 230.0, 150.0, 60.0]
        .into_iter()
        .enumerate()
    {
        let mut hill = FlexContainer::col();
        hill.style.flex_grow = 1.0;
        hill.style.height = CssValue::Dp(height);
        let shade = 40 + 24 * index as u8;
        hill.set_box_style(Some(BoxStyle::new().background(Argb::from_rgb(
            shade,
            60 + shade / 2,
            110,
        ))));
        picture.add_child(hill);
    }
    picture.style.width = CssValue::Percent(100.0);
    picture.style.height = CssValue::Percent(100.0);
    picture
}

fn extended() -> FlexContainer {
    let pane = |left: f32, width: CssValue| {
        FlexDivStyle::col()
            .with_position(LayoutPosition::Absolute)
            .with_inset(
                CssValue::Dp(0.0),
                CssValue::Auto,
                CssValue::Auto,
                CssValue::Dp(left),
            )
            .with_width(width)
            .with_height(CssValue::Percent(100.0))
    };
    let mut photo = FlexContainer::new(pane(200.0, CssValue::Dp(440.0))).with_child(picture());
    photo.style.flex_shrink = 0.0;
    let mut menu = FlexContainer::col();
    for item in ["Home", "Favorites", "Profile"] {
        menu.add_child(text(tr(item), TypeRole::TitleMedium));
    }
    menu.style.gap_row = CssValue::Dp(12.0);
    let side = Md3Material::glass(GlassVariant::Regular, menu)
        .with_layout_style(pane(0.0, CssValue::Dp(200.0)).with_padding_all(20.0))
        .with_extended_backdrop(MaterialEdge::Right);
    let mut whole = FlexContainer::new(stage(640.0, 280.0));
    whole.style.position = LayoutPosition::Relative;
    whole.add_child(photo);
    whole.add_child(side);
    whole
}

pub fn build() -> Box<dyn Widget> {
    Box::new(
        FlexContainer::col()
            .with_child(section(
                tr("Out of a button"),
                tr("The panel grows from what opened it and goes back there. Reduced motion only fades."),
                entrances(),
            ))
            .with_child(section(
                tr("A bar that shrinks"),
                tr("Scroll the list down: the labels leave and the bar keeps the touch target. It returns on the way up."),
                bars(),
            ))
            .with_child(section(
                tr("A picture under a side bar"),
                tr("The glass continues the picture beside it, mirrored and blurred."),
                extended(),
            )),
    )
}
