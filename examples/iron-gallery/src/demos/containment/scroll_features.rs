//! "Scrolling" page: overscroll spring vs `OverscrollEffect::None`,
//! scroll snap, smooth scrolling by code, sticky headers and a styled
//! scrollbar, all on `Md3ScrollView`.
//!
//! Only public API. At rest nothing ticks: a spring runs only after a
//! gesture or a button press, until it settles.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, muted, section, GAP_SECTION};
use iron_engine_ui::core::conductor::current_main_handle;
use iron_engine_ui::core::scroll_controller::{
    OverscrollEffect, ScrollAlign, ScrollBehavior, ScrollbarMode, ScrollbarStyle, SnapAlign,
    SnapAxis, SnapType,
};
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::layout::AlignItems;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{ScrollItem, StickyEdge};

pub const PAGE: Page = Page::new(
    "scroll_features",
    build_scroll_features_demo,
    GallerySection::Components,
    "Containment",
    "Scrolling",
    "Md3ScrollView with a spring or a hard stop, snap per item, sticky headers and a styled scrollbar.",
    "let view = Md3ScrollView::new(column)\n    .with_state(state.clone())\n    .with_overscroll(OverscrollEffect::None)\n    .with_snap(SnapType::Mandatory(SnapAxis::Y))\n    .with_scrollbar(ScrollbarStyle {\n        mode: ScrollbarMode::Classic,\n        thickness: 10.0,\n        ..ScrollbarStyle::default()\n    });\nlet header = ScrollItem::new(title).with_sticky(StickyEdge::Top);\nlet card = ScrollItem::new(card).with_snap_align(SnapAlign::Start);\n// From a button:\nstate.request_scroll_to_with(0.0, 0.0, ScrollBehavior::Smooth);\nstate.request_scroll_into_view(row_id, ScrollAlign::Nearest, ScrollAlign::Center, ScrollBehavior::Smooth);",
);

/// Height of every sample viewport.
const VIEW_HEIGHT: f32 = 200.0;

/// A scroll view `width` dp wide (never wider than its parent) and
/// [`VIEW_HEIGHT`] tall.
fn viewport(view: Md3ScrollView, width: f32) -> Md3ScrollView {
    let mut view = view;
    view.style = FlexDivStyle::col()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(VIEW_HEIGHT));
    view.style.max_width = CssValue::Percent(100.0);
    view.style.flex_shrink = 0.0;
    view
}

/// An outlined frame around a scroll view, so its edges show.
fn framed(view: Md3ScrollView) -> Md3Card {
    let mut style = FlexDivStyle::col();
    style.max_width = CssValue::Percent(100.0);
    Md3Card::new(CardVariant::Outlined)
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE
                .radii(iron_engine_ui::design::tokens::CornerRadius4::all(12.0)),
        )
        .with_hover_lift(false)
        .with_layout_style(style)
        .with_child(view)
}

fn rows(prefix: &str, count: usize) -> FlexContainer {
    let mut col = column(0.0);
    col.style = col.style.with_padding_all(12.0).with_gap(10.0);
    for n in 1..=count {
        col.add_child(Label::new(format!("{prefix} {n}")).with_role(TypeRole::BodyLarge));
    }
    col
}

fn captioned(caption: &str, content: impl Widget + 'static) -> FlexContainer {
    let mut col = column(6.0);
    col.style.max_width = CssValue::Percent(100.0);
    col.add_child(muted(caption, TypeRole::LabelMedium));
    col.add_child(content);
    col
}

fn overscroll_section() -> FlexContainer {
    let mut row = wrap_row(16.0);
    row.add_child(captioned(
        tr("OverscrollEffect::Spring (default)"),
        framed(viewport(
            Md3ScrollView::new(rows(tr("Item"), 20)).with_label(tr("List with an elastic edge")),
            220.0,
        )),
    ));
    row.add_child(captioned(
        "OverscrollEffect::None",
        framed(viewport(
            Md3ScrollView::new(rows(tr("Item"), 20))
                .with_label(tr("List with a hard stop"))
                .with_overscroll(OverscrollEffect::None),
            220.0,
        )),
    ));
    section(
        tr("Elastic edge or hard stop"),
        tr("Scroll past the end: the first one stretches and springs back; the second one stops at the edge. With reduced motion neither stretches."),
        row,
    )
}

fn snap_section() -> FlexContainer {
    let mut content = column(12.0);
    content.style = content.style.with_padding_all(12.0);
    for n in 1..=8 {
        let card = Md3Card::new(CardVariant::Filled)
            .with_color_role(iron_engine_ui::design::ColorRole::SecondaryContainer)
            .with_hover_lift(false)
            .with_layout_style(
                FlexDivStyle::col()
                    .with_height(CssValue::Dp(VIEW_HEIGHT - 24.0))
                    .with_padding_all(16.0)
                    .with_justify_content(iron_engine_ui::layout::JustifyContent::Center),
            )
            .with_child(
                Label::new(if is_pt() {
                    format!("Cartão {n}")
                } else {
                    format!("Card {n}")
                })
                .with_role(TypeRole::HeadlineSmall),
            );
        content.add_child(ScrollItem::new(card).with_snap_align(SnapAlign::Start));
    }
    section(
        tr("Snap per item"),
        tr("SnapType::Mandatory: after each gesture or key press the scroll stops at the start of a card."),
        framed(viewport(
            Md3ScrollView::new(content)
                .with_label(tr("Cards with snapping"))
                .with_snap(SnapType::Mandatory(SnapAxis::Y)),
            320.0,
        )),
    )
}

fn by_code_section() -> FlexContainer {
    let state = ScrollState::new();
    let mut content = column(0.0);
    content.style = content.style.with_padding_all(12.0).with_gap(10.0);
    let mut target = WidgetId::next();
    for n in 1..=40 {
        let label = Label::new(if is_pt() {
            format!("Linha {n}")
        } else {
            format!("Row {n}")
        })
        .with_role(TypeRole::BodyLarge);
        if n == 30 {
            target = label.id();
        }
        content.add_child(label);
    }
    let mut buttons = wrap_row(8.0);
    let to_top = state.clone();
    buttons.add_child(
        Md3Button::new(tr("Go to start"), ButtonVariant::Tonal).with_on_click(move || {
            to_top.request_scroll_to_with(0.0, 0.0, ScrollBehavior::Smooth);
        }),
    );
    let to_row = state.clone();
    buttons.add_child(
        Md3Button::new(tr("Show row 30"), ButtonVariant::Tonal).with_on_click(move || {
            to_row.request_scroll_into_view(
                target,
                ScrollAlign::Nearest,
                ScrollAlign::Center,
                ScrollBehavior::Smooth,
            );
        }),
    );
    let mut col = column(GAP_SECTION);
    col.add_child(buttons);
    col.add_child(framed(viewport(
        Md3ScrollView::new(content)
            .with_label(tr("List scrolled by code"))
            .with_state(state),
        320.0,
    )));
    section(
        tr("Smooth scrolling by code"),
        tr("ScrollBehavior::Smooth animates with the theme spring and never overshoots the target."),
        col,
    )
}

fn sticky_section() -> FlexContainer {
    let mut content = column(0.0);
    for (group, items) in [(tr("Fruits"), 6), (tr("Vegetables"), 6), (tr("Grains"), 6)] {
        let header = Md3Card::new(CardVariant::Filled)
            .with_color_role(iron_engine_ui::design::ColorRole::PrimaryContainer)
            .with_style(
                iron_engine_ui::design::app_style::StyleOverride::NONE
                    .radii(iron_engine_ui::design::tokens::CornerRadius4::all(0.0)),
            )
            .with_hover_lift(false)
            .with_layout_style(FlexDivStyle::col().with_padding(8.0, 12.0, 8.0, 12.0))
            .with_child(Label::new(group).with_role(TypeRole::TitleSmall));
        let mut part = column(0.0);
        part.add_child(ScrollItem::new(header).with_sticky(StickyEdge::Top));
        part.add_child(rows(group, items));
        content.add_child(part);
    }
    section(
        tr("Sticky header per section"),
        tr("Each header stays pinned to the top while its section is visible and is pushed out by the next one."),
        framed(viewport(
            Md3ScrollView::new(content).with_label(tr("List with sticky headers")),
            320.0,
        )),
    )
}

fn scrollbar_section() -> FlexContainer {
    let classic = ScrollbarStyle {
        mode: ScrollbarMode::Classic,
        thickness: 10.0,
        margin: 2.0,
        radius: 5.0,
        thumb: Some(Argb::from_rgb(0x67, 0x50, 0xA4)),
        thumb_hover: Some(Argb::from_rgb(0x7F, 0x67, 0xBE)),
        thumb_active: Some(Argb::from_rgb(0x4F, 0x37, 0x8B)),
        track: Some(Argb::from_argb(0x33, 0x67, 0x50, 0xA4)),
        ..ScrollbarStyle::default()
    };
    let thin = ScrollbarStyle {
        thickness: 2.0,
        radius: 1.0,
        thumb: Some(Argb::from_rgb(0xC2, 0x5E, 0x00)),
        ..ScrollbarStyle::default()
    };
    let mut row = wrap_row(16.0);
    row.style.align_items = Some(AlignItems::FlexStart);
    row.add_child(captioned(
        tr("Classic: track and reserved gutter"),
        framed(viewport(
            Md3ScrollView::new(rows(tr("Item"), 20))
                .with_label(tr("List with a classic scrollbar"))
                .with_scrollbar(classic),
            220.0,
        )),
    ));
    row.add_child(captioned(
        tr("Thin, colored overlay"),
        framed(viewport(
            Md3ScrollView::new(rows(tr("Item"), 20))
                .with_label(tr("List with a thin scrollbar"))
                .with_scrollbar(thin),
            220.0,
        )),
    ));
    section(
        tr("Styled scrollbar"),
        tr("Thickness, radius, thumb and track colors; the thumb can be dragged."),
        row,
    )
}

fn pull_section() -> FlexContainer {
    let scroll = ScrollState::new();
    let refreshing = Signal::new(false);
    // The answer of a server that takes a second and a half; dropping the
    // handle would cancel it.
    let timer = std::cell::RefCell::new(None);
    let main = current_main_handle();
    let view = Md3PullToRefresh::new(
        Md3ScrollView::new(rows(tr("Item"), 20))
            .with_label(tr("List that refreshes"))
            .with_state(scroll.clone()),
        scroll,
        refreshing,
    )
    .on_refresh(move || match &main {
        Some(main) => {
            *timer.borrow_mut() = main
                .run_after(std::time::Duration::from_millis(1500), move |_| {
                    refreshing.set(false);
                })
                .ok();
        }
        None => refreshing.set(false),
    })
    .with_layout_style(
        FlexDivStyle::col()
            .with_width(CssValue::min_of(vec![
                CssValue::Dp(320.0),
                CssValue::Percent(100.0),
            ]))
            .with_height(CssValue::Dp(VIEW_HEIGHT)),
    );
    let mut style = FlexDivStyle::col();
    style.max_width = CssValue::Percent(100.0);
    section(
        tr("Pull to refresh"),
        tr("Pull the list down with a finger or a trackpad and let go past the threshold. F5 does the same from the keyboard."),
        Md3Card::new(CardVariant::Outlined)
            .with_hover_lift(false)
            .with_layout_style(style)
            .with_child(view),
    )
}

/// Example tab of the page.
pub fn build_scroll_features_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(overscroll_section());
    col.add_child(pull_section());
    col.add_child(snap_section());
    col.add_child(by_code_section());
    col.add_child(sticky_section());
    col.add_child(scrollbar_section());
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn every_sample_is_drawn_and_the_page_settles() {
        let mut root = build_scroll_features_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Card 1"));
        assert!(f.text.iter().any(|t| t.text == "Fruits"));
        assert!(f.text.iter().any(|t| t.text == "Row 1"));
        let mut idle = false;
        for _ in 0..600 {
            if !root.tick(1.0 / 60.0) {
                idle = true;
                break;
            }
            f.draw(&mut root);
        }
        assert!(idle, "the page must be idle at rest");
    }
}
