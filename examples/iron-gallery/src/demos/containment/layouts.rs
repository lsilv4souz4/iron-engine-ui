//! Public library composition and sample data; no local widget adapters.
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, section, Playground, GAP_SECTION};
use iron_engine_ui::prelude::*;

const DIRECTIONS: [&str; 2] = ["Row", "Column"];

/// Playground: direction, wrapping and gap of a set of cards.
pub fn build_layout_playground() -> Box<dyn Widget> {
    let direction = Signal::new(0usize);
    let wrapping = Signal::new(true);
    let gap = Signal::new(12.0f32);
    let key = move || {
        (
            direction.try_get().unwrap_or(0),
            wrapping.try_get().unwrap_or(true),
            gap.try_get().unwrap_or(12.0),
        )
    };
    Playground::new(key, |&(direction, wrapping, gap)| {
        let mut container = if direction == 0 {
            FlexContainer::row()
        } else {
            FlexContainer::col()
        };
        container.style = container.style.with_gap(gap);
        container.style.wrap = if wrapping {
            iron_engine_ui::layout::FlexWrap::Wrap
        } else {
            iron_engine_ui::layout::FlexWrap::NoWrap
        };
        for index in 1..=5 {
            container.add_child(
                Md3Card::new(CardVariant::Filled).with_child(Label::new(if is_pt() {
                    format!("Cartão {index}")
                } else {
                    format!("Card {index}")
                })),
            );
        }
        Box::new(container)
    })
    .select(tr("Direction"), &DIRECTIONS.map(tr), direction)
    .switch(tr("Line wrap (wrap)"), wrapping)
    .slider(tr("Gap (dp)"), 0.0, 48.0, gap)
    .code(move || {
        let (direction, wrapping, gap) = key();
        let constructor = if direction == 0 {
            "FlexContainer::row()"
        } else {
            "FlexContainer::col()"
        };
        let wrap = if wrapping { "Wrap" } else { "NoWrap" };
        format!(
            "let mut cards = {constructor};\ncards.style = cards.style.with_gap({gap:.0});\ncards.style.wrap = iron_engine_ui::layout::FlexWrap::{wrap};"
        )
    })
    .build()
}

pub fn build_layout_demo() -> Box<dyn Widget> {
    // The sample width is a signal the observer declares as a layout input
    // (a `Cell` polled on every layout would keep the page from resting).
    let width = Signal::new(640.0_f32);
    let mut root = FlexContainer::col();
    root.style.width = CssValue::Percent(100.0);
    root.style.gap_row = CssValue::Dp(16.0);
    let mut controls = wrap_row(8.0);
    for value in [320.0, 640.0, 960.0] {
        let state = width;
        controls.add_child(
            Md3Button::new(
                if is_pt() {
                    format!("Amostra {value:.0} dp")
                } else {
                    format!("Sample {value:.0} dp")
                },
                ButtonVariant::Outlined,
            )
            .with_on_click(move || state.set(value)),
        );
    }
    root.add_child(section(
        tr("Width sample"),
        tr("Below 500 dp, the row becomes a column; the real width limits the sample."),
        controls,
    ));
    let mut adaptive = AdaptiveBox::new(500.0);
    adaptive.style = FlexDivStyle::row()
        .with_width(CssValue::Dp(640.0))
        .with_gap(12.0);
    adaptive.style.max_width = CssValue::Percent(100.0);
    for name in [tr("Panel A"), tr("Panel B"), tr("Panel C")] {
        adaptive.add_child(Md3Card::new(CardVariant::Filled).with_child(Label::new(name)));
    }
    root.add_child(section(
        tr("Width adaptation"),
        "",
        StateObserver::new(adaptive, |_| {}).with_layout_input(
            move || width.get(),
            |sample, width| sample.style.width = CssValue::Dp(width),
        ),
    ));
    let mut boxes = column(GAP_SECTION);
    let mut row = FlexContainer::row();
    row.style = row.style.with_gap(12.0);
    for name in [tr("Row 1"), tr("Row 2")] {
        row.add_child(Md3Card::new(CardVariant::Outlined).with_child(Label::new(name)));
    }
    boxes.add_child(row);
    let mut column_demo = FlexContainer::col();
    column_demo.style = column_demo.style.with_gap(8.0);
    column_demo.add_child(Label::new(tr("Column 1")));
    column_demo.add_child(Label::new(tr("Column 2")));
    boxes.add_child(column_demo);
    root.add_child(section(tr("Box row and column"), "", boxes));
    let mut scene = FlexContainer::col();
    scene.style = FlexDivStyle::col()
        .with_height(CssValue::Dp(180.0))
        .with_padding_all(12.0)
        .with_gap(12.0);
    let mut relative = FlexContainer::row()
        .with_child(Md3Button::new(tr("Relative: +24 dp"), ButtonVariant::Tonal));
    relative.style = relative.style.with_inset(
        CssValue::Dp(0.0),
        CssValue::Auto,
        CssValue::Auto,
        CssValue::Dp(24.0),
    );
    scene.add_child(relative);
    scene.add_child(Label::new(tr("This item stays in the column flow.")));
    let mut absolute = FlexContainer::row().with_child(Md3Button::new(
        tr("Absolute: bottom right"),
        ButtonVariant::Filled,
    ));
    absolute.style = absolute
        .style
        .with_position(LayoutPosition::Absolute)
        .with_inset(
            CssValue::Auto,
            CssValue::Dp(12.0),
            CssValue::Dp(12.0),
            CssValue::Auto,
        );
    scene.add_child(absolute);
    root.add_child(section(
        tr("Relative and absolute"),
        tr("Relative keeps its space; absolute anchors to the parent without taking up flow."),
        scene,
    ));
    Box::new(root)
}
pub fn build_navigation_sample() -> Box<dyn Widget> {
    use iron_engine_ui::widgets::{Md3AdaptiveScaffold, Md3TopAppBar, NavigationItem};
    use md3_icons::Md3IconPaths;
    let mut root = FlexContainer::col();
    root.style.width = CssValue::Percent(100.0);
    root.style.gap_row = CssValue::Dp(12.0);

    let width = Signal::new(700.0_f32);
    let mut controls = wrap_row(8.0);
    for (name, w) in [(tr("Compact"), 360.0), ("Rail", 700.0), ("Drawer", 1000.0)] {
        let state = width;
        controls.add_child(
            Md3Button::new(name, ButtonVariant::Outlined).with_on_click(move || state.set(w)),
        );
    }
    root.add_child(section(
        tr("Sample width"),
        tr("The navigation respects the available width. Use clicks or arrow keys with focus."),
        controls,
    ));

    let status = Label::new(if is_pt() {
        "Página selecionada: Início"
    } else {
        "Selected page: Home"
    });
    let mut scaffold = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new(tr("Home"), Md3IconPaths::HOME, true),
        NavigationItem::new(tr("Projects"), Md3IconPaths::FOLDER, false),
        NavigationItem::new(tr("Adjustments"), Md3IconPaths::SETTINGS, false),
    ])
    .with_content(Label::new(tr(
        "Content independent of the gallery navigation",
    )));
    scaffold.style_mut().height = CssValue::Dp(320.0);
    scaffold.style_mut().max_width = CssValue::Percent(100.0);
    scaffold.style_mut().flex_shrink = 0.0;
    let mut app = column(12.0);
    app.add_child(Md3TopAppBar::new(tr("Sample app")));
    app.add_child(
        crate::presentation::Observed::for_text(scaffold, &status, |s| {
            let page = s
                .items()
                .get(s.selected_index())
                .map_or(tr("None"), |i| i.label.as_str());
            if is_pt() {
                format!("Página selecionada: {page}")
            } else {
                format!("Selected page: {page}")
            }
        })
        .with_layout_input(
            move || width.get(),
            |sample, width| sample.style_mut().width = CssValue::Dp(width),
        ),
    );
    app.add_child(status);
    root.add_child(section(tr("Sample app"), "", app));
    Box::new(root)
}

pub const PAGE: Page = Page::new("layouts", build_layout_demo, GallerySection::Components,"Layout","Boxes and positioning","Row, column, width adaptation and relative/absolute offsets.","let mut row = FlexContainer::row();\nrow.style = row.style.with_gap(12.0);\nlet style = FlexDivStyle::col().with_position(LayoutPosition::Absolute);").with_playground(build_layout_playground);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn playground_layout_draws_every_card() {
        let mut root = build_layout_playground();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Card 1"));
        assert!(f.text.iter().any(|t| t.text == "Card 5"));
    }

    /// The sample width is a declared layout input: the page rests, a button
    /// changes the width on the next frame, and it rests again. A `Cell`
    /// polled on every layout would keep the page busy.
    #[test]
    fn layout_demo_rests_and_the_sample_follows_its_buttons() {
        use crate::demos::common::test_frame::{button_id, find_id, RestHost};
        let mut page = FlexContainer::col();
        page.add_child_box(build_layout_demo());
        let mut host = RestHost::new(page);
        host.assert_rests("layouts");
        let sample = |host: &RestHost| {
            host.host
                .root_widget()
                .and_then(|root| find_id::<StateObserver<AdaptiveBox>>(root, |_| true))
                .and_then(|id| host.host.widget_rect(id))
                .map(|r| r.width)
        };
        // 640 dp, held to the window's 480.
        assert_eq!(sample(&host), Some(480.0), "the first width");
        let button = host
            .host
            .root_widget()
            .and_then(|root| button_id(root, "Sample 320 dp"));
        host.click(button);
        host.frames(1);
        assert_eq!(sample(&host), Some(320.0), "the next frame shows the width");
        host.assert_rests("layouts after the click");
    }
}
