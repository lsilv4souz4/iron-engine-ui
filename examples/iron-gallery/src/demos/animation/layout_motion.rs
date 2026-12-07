//! "Between layouts": a keyed list that animates, and a shared element.
use super::stage::{action, block};
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::tr;
use crate::page::Page;
use crate::template::{column, section};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

fn row_of(item: &u32) -> Box<dyn Widget> {
    Box::new(
        Md3Card::new(CardVariant::Filled)
            .with_child(Md3Text::new(format!("Item {item}")))
            .with_layout_style(
                FlexDivStyle::col()
                    .with_width(CssValue::Dp(240.0))
                    .with_padding_all(12.0)
                    .with_flex_shrink(0.0),
            ),
    )
}

fn hero(shared: &SharedElement, size: f32, left: f32) -> Vec<Box<dyn Widget>> {
    let spacer = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(left))
            .with_height(CssValue::Dp(1.0)),
    );
    let view = Md3Animated::new(
        MotionProps::new(),
        block(
            size,
            size,
            iron_engine_ui::design::app_style::FillRole::Tertiary,
        ),
    )
    .with_layout_style(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(size))
            .with_height(CssValue::Dp(size))
            .with_flex_shrink(0.0),
    )
    .with_shared_element(shared);
    vec![Box::new(spacer), Box::new(view)]
}

pub fn build_layout_demo() -> Box<dyn Widget> {
    let items = Signal::new(vec![1u32, 2, 3, 4, 5]);
    let next = Signal::new(6u32);
    let transition = LayoutTransition::new()
        .with_duration(0.35)
        .with_ease(Ease::emphasized());
    let list =
        KeyedList::new(items, |item: &u32| *item, row_of).with_layout_transition(&transition);
    let mut buttons = wrap_row(8.0);
    buttons.add_child(action(tr("Reverse"), move || {
        items.update(|list| list.reverse());
    }));
    buttons.add_child(action(tr("Rotate"), move || {
        items.update(|list| list.rotate_left(1));
    }));
    buttons.add_child(action(tr("Insert"), move || {
        let item = next.get();
        next.set(item + 1);
        items.update(|list| list.insert(1.min(list.len()), item));
    }));
    buttons.add_child(action(tr("Remove"), move || {
        items.update(|list| {
            list.pop();
        });
    }));
    let mut lists = column(8.0);
    lists.add_child(buttons);
    lists.add_child(list);

    let screen = Signal::new(false);
    let shared = SharedElement::new().with_duration(0.4);
    let mut screens = FlexContainer::row();
    screens.style = FlexDivStyle::row()
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(160.0))
        .with_flex_shrink(0.0);
    screens.add_child(DynamicView::new(
        move || screen.try_get().unwrap_or(false),
        move |big: &bool| {
            if *big {
                hero(&shared, 140.0, 180.0)
            } else {
                hero(&shared, 56.0, 0.0)
            }
        },
    ));
    let mut shared_section = column(8.0);
    shared_section.add_child(action(tr("Switch screen"), move || {
        screen.update(|s| *s = !*s)
    }));
    shared_section.add_child(screens);

    let mut page = column(16.0);
    page.add_child(section(
        tr("Keyed list"),
        tr("Each item slides from where it was to its new place."),
        lists,
    ));
    page.add_child(section(
        tr("Shared element"),
        tr("The piece on the new screen starts where the old one was."),
        shared_section,
    ));
    Box::new(page)
}

pub const PAGE: Page = Page::new(
    "anim_layout",
    build_layout_demo,
    GallerySection::Animations,
    "Choreography",
    "Between layouts",
    "A keyed list that reorders, enters and leaves with animation, and an element shared between screens.",
    "let transition = LayoutTransition::new().with_duration(0.35).with_ease(Ease::emphasized());\nlet list = KeyedList::new(items, |i: &u32| *i, build_row).with_layout_transition(&transition);\n\nlet hero = SharedElement::new();\nlet photo = Md3Animated::new(MotionProps::new(), image).with_shared_element(&hero);",
);
