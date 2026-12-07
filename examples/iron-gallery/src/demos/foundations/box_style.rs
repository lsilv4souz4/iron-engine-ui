//! "Box style" page: `BoxStyle` on `Md3Surface`
//! and `FlexContainer` (background layers and gradients, border styles,
//! per-corner radii, outer and inset shadows, group effects) and the
//! per-component pointer cursor (`with_cursor`, `with_disabled_cursor`).
//!
//! Only public API; every style is static (no ticking at rest).

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, muted, section, Playground, GAP_SECTION};
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::design::tokens::CornerRadius4;
use iron_engine_ui::layout::AlignItems;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3Surface;

pub const PAGE: Page = Page::new(
    "box_style",
    build_box_style_demo,
    GallerySection::Foundations,
    "Shape and surface",
    "Box style",
    "BoxStyle on Md3Surface: layered backgrounds, gradients, borders, corners, shadows and group effects.",
    "let style = BoxStyle::new()\n    .background(Argb::from_rgb(0x21, 0x1F, 0x26))\n    .background(Gradient::linear(135.0, [(0.0, ORANGE), (1.0, MAGENTA)]))\n    .border(Border::new(3.0, BORDER).with_style(BorderStyle::Dashed))\n    .corner_radius(24.0)\n    .shadow(BoxShadow::new(0.0, 8.0, 24.0, SHADOW).with_spread(2.0));\nlet surface = Md3Surface::default().with_box_style(style);\nlet panel = FlexContainer::col()\n    .with_box_style(BoxStyle::new().filter(BoxFilter::Grayscale(1.0)))\n    .with_cursor(CursorIcon::Grab);\nlet save = Md3Button::new(\"Save\", ButtonVariant::Filled)\n    .with_cursor(CursorIcon::Pointer)\n    .with_disabled_cursor(CursorIcon::NotAllowed);",
)
.with_playground(build_box_style_playground);

const ORANGE: Argb = Argb::from_rgb(0xF5, 0x8A, 0x1F);
const MAGENTA: Argb = Argb::from_rgb(0xC2, 0x18, 0x7A);
const TEAL: Argb = Argb::from_rgb(0x00, 0x8C, 0x7E);
const INK: Argb = Argb::from_rgb(0x21, 0x1F, 0x26);
const BORDER: Argb = Argb::from_rgb(0x67, 0x50, 0xA4);
const SHADOW: Argb = Argb::from_argb(0x66, 0x00, 0x00, 0x00);

const BACKGROUNDS: [&str; 4] = ["Theme color", "Linear", "Radial", "Conic"];
const BORDERS: [&str; 5] = ["None", "Solid", "Dashed", "Dotted", "Double"];
const SHADOWS: [&str; 4] = ["MD3 elevation", "None", "Soft", "Inset"];

fn gradient_of(index: usize) -> Option<(Gradient, &'static str)> {
    match index {
        1 => Some((
            Gradient::linear(135.0, [(0.0, ORANGE), (1.0, MAGENTA)]),
            "Gradient::linear(135.0, [(0.0, ORANGE), (1.0, MAGENTA)])",
        )),
        2 => Some((
            Gradient::radial([(0.0, ORANGE), (1.0, TEAL)]),
            "Gradient::radial([(0.0, ORANGE), (1.0, TEAL)])",
        )),
        3 => Some((
            Gradient::conic(0.0, [(0.0, ORANGE), (0.5, TEAL), (1.0, ORANGE)]),
            "Gradient::conic(0.0, [(0.0, ORANGE), (0.5, TEAL), (1.0, ORANGE)])",
        )),
        _ => None,
    }
}

fn border_style_of(index: usize) -> Option<(BorderStyle, &'static str)> {
    match index {
        1 => Some((BorderStyle::Solid, "Solid")),
        2 => Some((BorderStyle::Dashed, "Dashed")),
        3 => Some((BorderStyle::Dotted, "Dotted")),
        4 => Some((BorderStyle::Double, "Double")),
        _ => None,
    }
}

/// The style and its code for the playground choices.
fn playground_style(
    background: usize,
    radius: f32,
    border: usize,
    width: f32,
    shadow: usize,
) -> (BoxStyle, String) {
    let mut style = BoxStyle::new().corner_radius(radius);
    let mut code = format!("let style = BoxStyle::new()\n    .corner_radius({radius:.0}.0)");
    if let Some((gradient, literal)) = gradient_of(background) {
        style = style.background(gradient);
        code.push_str(&format!("\n    .background({literal})"));
    }
    if let Some((line, name)) = border_style_of(border) {
        style = style.border(Border::new(width, BORDER).with_style(line));
        code.push_str(&format!(
            "\n    .border(Border::new({width:.0}.0, BORDER).with_style(BorderStyle::{name}))"
        ));
    }
    match shadow {
        1 => {
            style = style.no_shadow();
            code.push_str("\n    .no_shadow()");
        }
        2 => {
            style = style.shadow(BoxShadow::new(0.0, 8.0, 24.0, SHADOW).with_spread(2.0));
            code.push_str("\n    .shadow(BoxShadow::new(0.0, 8.0, 24.0, SHADOW).with_spread(2.0))");
        }
        3 => {
            style = style.shadow(BoxShadow::new(0.0, 4.0, 12.0, SHADOW).inset());
            code.push_str("\n    .shadow(BoxShadow::new(0.0, 4.0, 12.0, SHADOW).inset())");
        }
        _ => {}
    }
    code.push_str(";\nlet surface = Md3Surface {\n    elevation: Elevation::Level2,\n    ..Default::default()\n}\n.with_box_style(style);");
    (style, code)
}

/// A surface of `w` × `h` dp with the theme's container color and MD3
/// elevation level 2, styled with `style`.
fn surface(w: f32, h: f32, style: BoxStyle) -> Md3Surface {
    let mut surface = Md3Surface::default()
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE
                .fill(iron_engine_ui::design::app_style::FillRole::ContainerHigh)
                .elevation(iron_engine_ui::design::tokens::Elevation::Level2),
        )
        .with_box_style(style);
    surface.flex_style = FlexDivStyle::col()
        .with_width(CssValue::Dp(w))
        .with_height(CssValue::Dp(h));
    surface
}

fn captioned(caption: &str, content: impl Widget + 'static) -> FlexContainer {
    let mut col = column(6.0);
    col.add_child(content);
    col.add_child(muted(caption, TypeRole::LabelMedium));
    col
}

/// Playground: background, radius, border and shadow of one surface.
pub fn build_box_style_playground() -> Box<dyn Widget> {
    let background = Signal::new(1usize);
    let radius = Signal::new(24.0f32);
    let border = Signal::new(2usize);
    let width = Signal::new(3.0f32);
    let shadow = Signal::new(2usize);
    let key = move || {
        (
            background.try_get().unwrap_or(0),
            radius.try_get().unwrap_or(24.0).round(),
            border.try_get().unwrap_or(0),
            width.try_get().unwrap_or(3.0).round(),
            shadow.try_get().unwrap_or(0),
        )
    };
    Playground::new(key, |&(background, radius, border, width, shadow)| {
        let (style, _) = playground_style(background, radius, border, width, shadow);
        Box::new(surface(200.0, 120.0, style))
    })
    .select(tr("Background"), &BACKGROUNDS.map(tr), background)
    .slider(tr("Corner radius (dp)"), 0.0, 60.0, radius)
    .select(tr("Border"), &BORDERS.map(tr), border)
    .slider(tr("Border width (dp)"), 1.0, 8.0, width)
    .select(tr("Shadow"), &SHADOWS.map(tr), shadow)
    .code(move || {
        let (background, radius, border, width, shadow) = key();
        playground_style(background, radius, border, width, shadow).1
    })
    .build()
}

fn backgrounds_section() -> FlexContainer {
    let mut row = wrap_row(16.0);
    for (caption, style) in [
        (
            tr("Color + linear on top"),
            BoxStyle::new()
                .background(INK)
                .background(Gradient::linear(
                    90.0,
                    [(0.0, Argb::from_argb(0, 0xF5, 0x8A, 0x1F)), (1.0, ORANGE)],
                ))
                .corner_radius(16.0),
        ),
        (
            tr("Linear 135°"),
            BoxStyle::new()
                .background(Gradient::linear(135.0, [(0.0, ORANGE), (1.0, MAGENTA)]))
                .corner_radius(16.0),
        ),
        (
            tr("Radial"),
            BoxStyle::new()
                .background(Gradient::radial([(0.0, ORANGE), (1.0, TEAL)]))
                .corner_radius(16.0),
        ),
        (
            tr("Conic"),
            BoxStyle::new()
                .background(Gradient::conic(
                    0.0,
                    [(0.0, ORANGE), (0.33, TEAL), (0.66, MAGENTA), (1.0, ORANGE)],
                ))
                .corner_radius(60.0),
        ),
    ] {
        row.add_child(captioned(caption, surface(120.0, 120.0, style)));
    }
    section(
        tr("Backgrounds and gradients"),
        tr("Background layers are painted in the order they are added, the first at the bottom."),
        row,
    )
}

fn borders_section() -> FlexContainer {
    let mut row = wrap_row(16.0);
    for (caption, line) in [
        (tr("Solid"), BorderStyle::Solid),
        (tr("Dashed"), BorderStyle::Dashed),
        (tr("Dotted"), BorderStyle::Dotted),
        (tr("Double"), BorderStyle::Double),
    ] {
        row.add_child(captioned(
            caption,
            surface(
                120.0,
                80.0,
                BoxStyle::new()
                    .border(Border::new(4.0, BORDER).with_style(line))
                    .corner_radius(12.0)
                    .no_shadow(),
            ),
        ));
    }
    row.add_child(captioned(
        tr("Corners 0, 32, 8 and 48 dp"),
        surface(
            120.0,
            80.0,
            BoxStyle::new()
                .border(Border::new(2.0, BORDER))
                .corner_radii(CornerRadius4 {
                    top_left: 0.0,
                    top_right: 32.0,
                    bottom_right: 8.0,
                    bottom_left: 48.0,
                })
                .no_shadow(),
        ),
    ));
    section(tr("Borders and corners"), "", row)
}

fn shadows_section() -> FlexContainer {
    let mut row = wrap_row(24.0);
    for (caption, style) in [
        (
            tr("MD3 elevation (default)"),
            BoxStyle::new().corner_radius(16.0),
        ),
        (
            tr("Soft shadow with spread"),
            BoxStyle::new()
                .corner_radius(16.0)
                .shadow(BoxShadow::new(0.0, 8.0, 24.0, SHADOW).with_spread(2.0)),
        ),
        (
            tr("Two colored shadows"),
            BoxStyle::new()
                .corner_radius(16.0)
                .shadow(BoxShadow::new(
                    -6.0,
                    -6.0,
                    12.0,
                    Argb::from_argb(0x88, 0xF5, 0x8A, 0x1F),
                ))
                .shadow(BoxShadow::new(
                    6.0,
                    6.0,
                    12.0,
                    Argb::from_argb(0x88, 0x00, 0x8C, 0x7E),
                )),
        ),
        (
            tr("Inset shadow"),
            BoxStyle::new()
                .corner_radius(16.0)
                .shadow(BoxShadow::new(0.0, 4.0, 12.0, SHADOW).inset()),
        ),
    ] {
        row.add_child(captioned(caption, surface(120.0, 80.0, style)));
    }
    section(
        tr("Shadows"),
        tr("Outer, inset and several at once, in CSS order."),
        row,
    )
}

/// Container with a themed label, styled with `style`.
fn styled_panel(label: &str, style: BoxStyle) -> FlexContainer {
    let mut panel = FlexContainer::new(
        FlexDivStyle::col()
            .with_padding_all(16.0)
            .with_gap(8.0)
            .with_width(CssValue::Dp(160.0)),
    )
    .with_box_style(style);
    panel.add_child(Label::new(label).with_role(TypeRole::TitleSmall));
    panel.add_child(Md3Chip::assist("Chip").with_accessible_label(if is_pt() {
        format!("Chip em {label}")
    } else {
        format!("Chip on {label}")
    }));
    panel
}

fn effects_section() -> FlexContainer {
    let base = || {
        BoxStyle::new()
            .background(Gradient::linear(135.0, [(0.0, ORANGE), (1.0, MAGENTA)]))
            .corner_radius(16.0)
    };
    let mut row = wrap_row(16.0);
    row.add_child(styled_panel(tr("No effect"), base()));
    row.add_child(styled_panel(
        tr("Grayscale"),
        base().filter(BoxFilter::Grayscale(1.0)),
    ));
    row.add_child(styled_panel(tr("Opacity 50%"), base().opacity(0.5)));
    row.add_child(styled_panel(
        tr("Blur 2 dp"),
        base().filter(BoxFilter::Blur(2.0)),
    ));
    section(
        tr("Group effects"),
        tr("Filters and opacity apply to the container and all its children, as a group."),
        row,
    )
}

fn cursor_section() -> FlexContainer {
    let mut col = column(GAP_SECTION);
    let mut row = wrap_row(12.0);
    for (name, cursor) in [
        ("Pointer", CursorIcon::Pointer),
        ("Text", CursorIcon::Text),
        ("Grab", CursorIcon::Grab),
        ("Move", CursorIcon::Move),
        ("Crosshair", CursorIcon::Crosshair),
        ("Help", CursorIcon::Help),
        ("Wait", CursorIcon::Wait),
        ("ZoomIn", CursorIcon::ZoomIn),
        ("EwResize", CursorIcon::EwResize),
        ("NotAllowed", CursorIcon::NotAllowed),
    ] {
        let mut zone = FlexContainer::new(
            FlexDivStyle::col()
                .with_padding_all(12.0)
                .with_width(CssValue::Dp(112.0))
                .with_align_items(AlignItems::Center),
        )
        .with_box_style(
            BoxStyle::new()
                .border(Border::new(1.0, BORDER).with_style(BorderStyle::Dashed))
                .corner_radius(8.0),
        )
        .with_cursor(cursor);
        zone.add_child(Label::new(name).with_role(TypeRole::LabelLarge));
        row.add_child(zone);
    }
    col.add_child(row);
    let mut buttons = wrap_row(12.0);
    buttons.style.align_items = Some(AlignItems::Center);
    buttons.add_child(
        Md3Button::new(tr("Hand (Pointer)"), ButtonVariant::Filled)
            .with_cursor(CursorIcon::Pointer),
    );
    let mut disabled = Md3Button::new(tr("Disabled"), ButtonVariant::Outlined)
        .with_disabled_cursor(CursorIcon::NotAllowed);
    disabled.set_disabled(true);
    buttons.add_child(disabled);
    col.add_child(buttons);
    section(
        tr("Cursor per component"),
        tr("Hover each area. Children without their own cursor inherit the container's; a disabled button shows NotAllowed only when the app asks for it."),
        col,
    )
}

/// Example tab of the page.
pub fn build_box_style_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(backgrounds_section());
    col.add_child(borders_section());
    col.add_child(shadows_section());
    col.add_child(effects_section());
    col.add_child(cursor_section());
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_and_playground_draw_their_samples() {
        let mut root = build_box_style_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Grayscale"));
        assert!(f.text.iter().any(|t| t.text == "NotAllowed"));
        let (_, code) = playground_style(1, 24.0, 2, 3.0, 3);
        assert!(code.contains("BorderStyle::Dashed") && code.contains(".inset()"));
        let mut playground = build_box_style_playground();
        let mut f = Frame::default();
        f.draw(&mut playground);
        assert!(f.text.iter().any(|t| t.text == "Properties"));
    }
}
