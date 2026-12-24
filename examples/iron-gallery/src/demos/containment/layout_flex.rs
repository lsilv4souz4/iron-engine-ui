//! "Flexible layout" page: the `FlexDivStyle` fields of the in-house layout
//! engine (align-self, aspect-ratio, flex-basis, flex-shrink, display: none,
//! logical padding, border and box-sizing, row-reverse, RTL, baseline
//! alignment) and the viewport units and `env()` values.
//!
//! Only public API. Everything is static: the playground and the units
//! table rebuild only when one of their signals changes.

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, muted, section, Playground, GAP_SECTION};
use iron_engine_ui::css::values::CssEnv;
use iron_engine_ui::layout::{AlignItems, AlignSelf, BoxSizing, Direction, Display, FlexWrap};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::DynamicView;

pub const PAGE: Page = Page::new(
    "layout_flex",
    build_layout_flex_demo,
    GallerySection::Components,
    "Layout",
    "Flexible layout",
    "Flexbox fields of the in-house engine: align-self, aspect-ratio, flex-basis and display: none.",
    "let item = FlexDivStyle::col()\n    .with_flex_basis(CssValue::Dp(120.0))\n    .with_flex_shrink(0.0)\n    .with_aspect_ratio(16.0 / 9.0)\n    .with_align_self(AlignSelf::Center);\nlet row = FlexDivStyle::row_reverse()\n    .with_padding_inline(24.0, 8.0) // start, end\n    .with_layout_direction(Direction::Rtl);\nlet hidden = FlexDivStyle::col().with_display(Display::None);\nlet boxed = FlexDivStyle::col()\n    .with_width(CssValue::Dp(120.0))\n    .with_border(6.0)\n    .with_box_sizing(BoxSizing::ContentBox);\nlet text_row = FlexDivStyle::row().with_align_items(AlignItems::Baseline);\nlet height = CssValue::parse(\"calc(100dvh - env(safe-area-inset-top))\")?;",
)
.with_playground(build_layout_flex_playground);

const DIRECTIONS: [&str; 2] = ["Row (row)", "Reversed row (row-reverse)"];
const ALIGN_SELF: [&str; 5] = ["Auto", "Start", "Center", "End", "Stretch"];
const RATIOS: [&str; 3] = ["1:1", "16:9", "3:4"];

fn align_self_of(index: usize) -> AlignSelf {
    match index {
        1 => AlignSelf::FlexStart,
        2 => AlignSelf::Center,
        3 => AlignSelf::FlexEnd,
        4 => AlignSelf::Stretch,
        _ => AlignSelf::Auto,
    }
}

fn align_self_name(index: usize) -> &'static str {
    match index {
        1 => "FlexStart",
        2 => "Center",
        3 => "FlexEnd",
        4 => "Stretch",
        _ => "Auto",
    }
}

fn ratio_of(index: usize) -> (f32, &'static str) {
    match index {
        1 => (16.0 / 9.0, "16.0 / 9.0"),
        2 => (3.0 / 4.0, "3.0 / 4.0"),
        _ => (1.0, "1.0"),
    }
}

/// A filled tile with a label, laid out with `style`.
fn tile(label: &str, style: FlexDivStyle) -> Md3Card {
    Md3Card::new(CardVariant::Filled)
        .with_color_role(iron_engine_ui::design::ColorRole::SecondaryContainer)
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE
                .radii(iron_engine_ui::design::tokens::CornerRadius4::all(8.0)),
        )
        .with_hover_lift(false)
        .with_layout_style(style.with_padding_all(8.0))
        .with_child(Label::new(label).with_role(TypeRole::LabelLarge))
}

/// An outlined frame that shows its own padding, laid out with `style`.
fn frame(style: FlexDivStyle) -> Md3Card {
    let mut style = style.with_gap(8.0);
    style.max_width = CssValue::Percent(100.0);
    Md3Card::new(CardVariant::Outlined)
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE
                .radii(iron_engine_ui::design::tokens::CornerRadius4::all(12.0)),
        )
        .with_hover_lift(false)
        .with_layout_style(style)
}

/// Border drawn by the box style, as wide as the layout border.
fn drawn_border(width: f32) -> BoxStyle {
    BoxStyle::new()
        .border(Border::new(
            width,
            iron_engine_ui::design::color::Argb::from_rgb(0x67, 0x50, 0xA4),
        ))
        .corner_radius(8.0)
}

/// Values of one playground state.
#[derive(Debug, Clone, PartialEq)]
struct Props {
    direction: usize,
    rtl: bool,
    hide_b: bool,
    basis: f32,
    no_shrink: bool,
    align_self: usize,
    ratio: usize,
    pad_start: f32,
    content_box: bool,
}

fn playground_stage(p: &Props) -> Box<dyn Widget> {
    let mut row = if p.direction == 1 {
        FlexDivStyle::row_reverse()
    } else {
        FlexDivStyle::row()
    }
    .with_align_items(AlignItems::FlexStart)
    .with_padding(8.0, 8.0, 8.0, 8.0)
    .with_padding_inline(p.pad_start, 8.0)
    .with_width(CssValue::Percent(100.0));
    if p.rtl {
        row = row.with_layout_direction(Direction::Rtl);
    }
    let mut container = frame(row);
    let a = FlexDivStyle::col()
        .with_flex_basis(CssValue::Dp(p.basis))
        .with_flex_shrink(if p.no_shrink { 0.0 } else { 1.0 });
    container.add_child(tile("A", a));
    let mut b = FlexDivStyle::col()
        .with_width(CssValue::Dp(72.0))
        .with_border(4.0)
        .with_box_sizing(if p.content_box {
            BoxSizing::ContentBox
        } else {
            BoxSizing::BorderBox
        })
        .with_align_self(align_self_of(p.align_self));
    if p.hide_b {
        b = b.with_display(Display::None);
    }
    container.add_child(tile("B", b).with_box_style(drawn_border(4.0)));
    let (ratio, _) = ratio_of(p.ratio);
    let c = FlexDivStyle::col()
        .with_width(CssValue::Dp(88.0))
        .with_aspect_ratio(ratio)
        .with_flex_shrink(0.0);
    container.add_child(tile("C", c));
    Box::new(container)
}

fn playground_code(p: &Props) -> String {
    let constructor = if p.direction == 1 {
        "row_reverse()"
    } else {
        "row()"
    };
    let direction = if p.rtl {
        "\n    .with_layout_direction(Direction::Rtl)"
    } else {
        ""
    };
    let sizing = if p.content_box {
        "ContentBox"
    } else {
        "BorderBox"
    };
    let display = if p.hide_b {
        "\n    .with_display(Display::None)"
    } else {
        ""
    };
    let (_, ratio) = ratio_of(p.ratio);
    format!(
        "let row = FlexDivStyle::{constructor}\n    .with_padding_inline({:.0}.0, 8.0){direction};\nlet a = FlexDivStyle::col()\n    .with_flex_basis(CssValue::Dp({:.0}.0))\n    .with_flex_shrink({});\nlet b = FlexDivStyle::col()\n    .with_width(CssValue::Dp(72.0))\n    .with_border(4.0)\n    .with_box_sizing(BoxSizing::{sizing})\n    .with_align_self(AlignSelf::{}){display};\nlet c = FlexDivStyle::col()\n    .with_width(CssValue::Dp(88.0))\n    .with_aspect_ratio({ratio});",
        p.pad_start,
        p.basis,
        if p.no_shrink { "0.0" } else { "1.0" },
        align_self_name(p.align_self),
    )
}

/// Playground: every new field on a row of three tiles.
pub fn build_layout_flex_playground() -> Box<dyn Widget> {
    let direction = Signal::new(0usize);
    let rtl = Signal::new(false);
    let hide_b = Signal::new(false);
    let basis = Signal::new(120.0f32);
    let no_shrink = Signal::new(false);
    let align_self = Signal::new(0usize);
    let ratio = Signal::new(0usize);
    let pad_start = Signal::new(24.0f32);
    let content_box = Signal::new(false);
    let key = move || Props {
        direction: direction.try_get().unwrap_or(0),
        rtl: rtl.try_get().unwrap_or(false),
        hide_b: hide_b.try_get().unwrap_or(false),
        basis: basis.try_get().unwrap_or(120.0),
        no_shrink: no_shrink.try_get().unwrap_or(false),
        align_self: align_self.try_get().unwrap_or(0),
        ratio: ratio.try_get().unwrap_or(0),
        pad_start: pad_start.try_get().unwrap_or(24.0),
        content_box: content_box.try_get().unwrap_or(false),
    };
    Playground::new(key, playground_stage)
        .select(tr("Direction"), &DIRECTIONS.map(tr), direction)
        .switch(tr("Right to left (RTL)"), rtl)
        .switch(tr("Hide B (display: none)"), hide_b)
        .slider(tr("flex-basis of A (dp)"), 40.0, 240.0, basis)
        .switch(tr("A does not shrink (flex-shrink 0)"), no_shrink)
        .select(tr("align-self of B"), &ALIGN_SELF.map(tr), align_self)
        .select(tr("aspect-ratio of C"), &RATIOS, ratio)
        .slider(tr("padding-inline start (dp)"), 0.0, 64.0, pad_start)
        .switch(tr("B with content-box"), content_box)
        .code(move || playground_code(&key()))
        .build()
}

/// Row of numbered tiles with `style`.
fn numbered(style: FlexDivStyle) -> Md3Card {
    let mut row = frame(style.with_padding_all(8.0));
    for n in ["1", "2", "3"] {
        row.add_child(tile(n, FlexDivStyle::col().with_width(CssValue::Dp(48.0))));
    }
    row
}

fn captioned(caption: &str, content: impl Widget + 'static) -> FlexContainer {
    let mut col = column(4.0);
    col.add_child(muted(caption, TypeRole::LabelMedium));
    col.add_child(content);
    col
}

fn directions_section() -> FlexContainer {
    let mut rows = wrap_row(16.0);
    rows.add_child(captioned("row()", numbered(FlexDivStyle::row())));
    rows.add_child(captioned(
        "row_reverse()",
        numbered(FlexDivStyle::row_reverse()),
    ));
    rows.add_child(captioned(
        "row() + Direction::Rtl",
        numbered(FlexDivStyle::row().with_layout_direction(Direction::Rtl)),
    ));
    section(
        tr("Order and direction"),
        tr("row-reverse flips the order; in RTL the same row starts from the right, without changing the widget code."),
        rows,
    )
}

fn sizing_section() -> FlexContainer {
    let mut col = column(GAP_SECTION);
    // Basis 200 + 200 in a 320 dp row: the shrinkable tile gives way.
    let mut shrink = frame(
        FlexDivStyle::row()
            .with_width(CssValue::Dp(320.0))
            .with_padding_all(8.0),
    );
    shrink.add_child(tile(
        tr("Does not shrink"),
        FlexDivStyle::col()
            .with_flex_basis(CssValue::Dp(200.0))
            .with_flex_shrink(0.0),
    ));
    shrink.add_child(tile(
        tr("Shrinks"),
        FlexDivStyle::col()
            .with_flex_basis(CssValue::Dp(200.0))
            .with_flex_shrink(1.0),
    ));
    col.add_child(captioned(
        tr("flex-basis 200 dp in a 320 dp row: only the second one shrinks"),
        crate::demos::common::wide(shrink),
    ));
    let mut ratios = wrap_row(12.0);
    ratios.style.align_items = Some(AlignItems::FlexStart);
    for (name, ratio) in [("1:1", 1.0), ("16:9", 16.0 / 9.0), ("3:4", 3.0 / 4.0)] {
        ratios.add_child(tile(
            name,
            FlexDivStyle::col()
                .with_width(CssValue::Dp(96.0))
                .with_aspect_ratio(ratio),
        ));
    }
    col.add_child(captioned(tr("aspect-ratio with a width of 96 dp"), ratios));
    section(
        tr("Basis, shrinking and ratio"),
        tr("flex-basis is the size before growing or shrinking; aspect-ratio derives the height from the width."),
        col,
    )
}

fn alignment_section() -> FlexContainer {
    let mut col = column(GAP_SECTION);
    let mut selfs = frame(
        FlexDivStyle::row()
            .with_height(CssValue::Dp(112.0))
            .with_padding_all(8.0),
    );
    for (name, align) in [
        (tr("Start"), AlignSelf::FlexStart),
        (tr("Center"), AlignSelf::Center),
        (tr("End"), AlignSelf::FlexEnd),
        (tr("Stretch"), AlignSelf::Stretch),
    ] {
        selfs.add_child(tile(name, FlexDivStyle::col().with_align_self(align)));
    }
    col.add_child(captioned(tr("align-self on each item"), selfs));
    let texts = || {
        [
            Label::new(tr("Title")).with_role(TypeRole::DisplaySmall),
            Label::new(tr("Subtitle")).with_role(TypeRole::TitleMedium),
            Label::new(tr("caption")).with_role(TypeRole::BodySmall),
        ]
    };
    let mut start = FlexContainer::new(
        FlexDivStyle::row()
            .with_align_items(AlignItems::FlexStart)
            .with_gap(12.0),
    );
    start.style.wrap = FlexWrap::Wrap;
    for t in texts() {
        start.add_child(t);
    }
    col.add_child(captioned("AlignItems::FlexStart", start));
    let mut baseline = FlexContainer::new(
        FlexDivStyle::row()
            .with_align_items(AlignItems::Baseline)
            .with_gap(12.0),
    );
    baseline.style.wrap = FlexWrap::Wrap;
    for t in texts() {
        baseline.add_child(t);
    }
    col.add_child(captioned(
        tr("AlignItems::Baseline: the texts sit on the same baseline"),
        baseline,
    ));
    section("Alinhamento", "", col)
}

fn display_section() -> FlexContainer {
    let mut row = frame(FlexDivStyle::row().with_padding_all(8.0));
    row.add_child(tile("A", FlexDivStyle::col()));
    row.add_child(tile(
        tr("B hidden"),
        FlexDivStyle::col().with_display(Display::None),
    ));
    row.add_child(tile("C", FlexDivStyle::col()));
    section(
        "display: none",
        tr("B stays in the widget tree, but takes no space and is not drawn."),
        row,
    )
}

fn box_section() -> FlexContainer {
    let mut col = column(GAP_SECTION);
    let mut boxes = wrap_row(16.0);
    boxes.style.align_items = Some(AlignItems::FlexStart);
    for (name, sizing) in [
        (tr("border-box: 140 dp in total"), BoxSizing::BorderBox),
        (tr("content-box: 140 dp + border"), BoxSizing::ContentBox),
    ] {
        boxes.add_child(
            tile(
                name,
                FlexDivStyle::col()
                    .with_width(CssValue::Dp(140.0))
                    .with_border(8.0)
                    .with_box_sizing(sizing),
            )
            .with_box_style(drawn_border(8.0)),
        );
    }
    col.add_child(boxes);
    let mut inline = wrap_row(16.0);
    for (name, direction) in [
        (tr("LTR: 48 dp on the left"), Direction::Ltr),
        (tr("RTL: 48 dp on the right"), Direction::Rtl),
    ] {
        let mut sample = frame(
            FlexDivStyle::row()
                .with_padding(8.0, 8.0, 8.0, 8.0)
                .with_padding_inline(48.0, 8.0)
                .with_layout_direction(direction),
        );
        sample.add_child(tile(tr("content"), FlexDivStyle::col()));
        inline.add_child(captioned(name, sample));
    }
    col.add_child(captioned("with_padding_inline(48.0, 8.0)", inline));
    section(
        tr("Border, box-sizing and logical padding"),
        tr("The border enters the layout like padding; padding-inline follows the start and end of the text."),
        col,
    )
}

/// Phone used by the units table: 390 × 844 dp, status bar and gesture bar.
const PHONE: (f32, f32) = (390.0, 844.0);
const SAFE_AREA: [f32; 4] = [47.0, 0.0, 34.0, 0.0];
const KEYBOARD: f32 = 336.0;

/// Rows `(css, resolved)` of the units table, with the keyboard open or not.
pub fn unit_rows(keyboard_open: bool) -> Vec<(&'static str, String)> {
    let env = CssEnv::new(SAFE_AREA, if keyboard_open { KEYBOARD } else { 0.0 })
        .with_keyboard_shown_height(KEYBOARD);
    let ctx = CssContext::new(PHONE.0, PHONE.1).with_env(env);
    [
        "100lvh",
        "100svh",
        "100dvh",
        "100dvw",
        "env(safe-area-inset-top)",
        "env(safe-area-inset-bottom)",
        "env(keyboard-inset-height)",
        "calc(100dvh - env(safe-area-inset-top))",
    ]
    .into_iter()
    .map(|css| {
        let resolved = match CssValue::parse(css) {
            Ok(value) => value
                .resolve_px(&ctx)
                .map_or_else(|| tr("no value").to_owned(), |v| format!("{v:.0} dp")),
            Err(error) if is_pt() => format!("erro: {error:?}"),
            Err(error) => format!("error: {error:?}"),
        };
        (css, resolved)
    })
    .collect()
}

fn units_section() -> FlexContainer {
    let keyboard = Signal::new(false);
    let mut col = column(GAP_SECTION);
    col.add_child(
        Md3Switch::new(keyboard)
            .with_label(tr("On-screen keyboard open"))
            .as_row(),
    );
    col.add_child(DynamicView::new(
        move || keyboard.try_get().unwrap_or(false),
        |&open| {
            unit_rows(open)
                .into_iter()
                .map(|(css, value)| {
                    let mut row = wrap_row(12.0);
                    row.style.align_items = Some(AlignItems::Baseline);
                    // A value to read, not a control.
                    row.add_child(Label::new(css).with_role(TypeRole::LabelLarge));
                    row.add_child(Label::new(value).with_role(TypeRole::BodyMedium));
                    Box::new(row) as Box<dyn Widget>
                })
                .collect()
        },
    ));
    section(
        tr("Viewport units and env()"),
        tr("Simulated phone of 390 × 844 dp with a 47 dp status bar, a 34 dp gesture bar and a 336 dp keyboard. lvh is the whole window, dvh subtracts what covers the screen right now and svh subtracts the keyboard as if it were open."),
        col,
    )
}

/// Example tab of the page.
pub fn build_layout_flex_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(directions_section());
    col.add_child(sizing_section());
    col.add_child(alignment_section());
    col.add_child(display_section());
    col.add_child(box_section());
    col.add_child(units_section());
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn units_follow_the_keyboard() {
        let closed = unit_rows(false);
        let open = unit_rows(true);
        let value = |rows: &[(&str, String)], css: &str| {
            rows.iter()
                .find(|(c, _)| *c == css)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        assert_eq!(value(&closed, "100lvh"), "844 dp");
        assert_eq!(value(&closed, "100dvh"), "763 dp");
        assert_eq!(value(&open, "100dvh"), "461 dp");
        assert_eq!(value(&open, "100svh"), value(&closed, "100svh"));
        assert_eq!(value(&closed, "env(safe-area-inset-top)"), "47 dp");
    }

    #[test]
    fn page_and_playground_draw_their_samples() {
        let mut root = build_layout_flex_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Subtitle"));
        assert!(f.text.iter().any(|t| t.text == "100dvh"));
        use iron_engine_ui::core::accessibility::AccessibilityTreeBuild as _;
        let tree = iron_engine_ui::core::accessibility::AccessibilityTree::build_from_tree(
            root.as_ref(),
            &f.boxes,
        );
        assert!(
            !tree
                .nodes
                .values()
                .any(|n| n.activates() && n.label.as_deref() == Some("100dvh")),
            "a unit is a value, not a button"
        );
        assert!(
            !f.text.iter().any(|t| t.text == "B hidden"),
            "display: none"
        );
        let mut playground = build_layout_flex_playground();
        let mut f = Frame::default();
        f.draw(&mut playground);
        assert!(f.text.iter().any(|t| t.text == "C"));
    }
}
