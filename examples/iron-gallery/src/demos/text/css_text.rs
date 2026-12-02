//! "CSS text" page: justified text, ellipsis and
//! line clamp, hyphenation (soft hyphens and automatic patterns), balanced
//! lines, OpenType features and variable-font axes on `Md3Text`.
//!
//! Only public API; every text is static (no ticking at rest).

use crate::catalog::GallerySection;
use crate::demos::common::{page, wrap_row};
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::presentation::Label;
use crate::template::{column, muted, section, Playground, GAP_SECTION};
use iron_engine_ui::layout::AlignItems;
use iron_engine_ui::prelude::*;
use iron_engine_ui::text::hyphenation::{HyphenationLanguage, Hyphens};
use iron_engine_ui::text::opentype::{FontFeatures, FontVariations};

pub const PAGE: Page = Page::new(
    "css_text",
    build_css_text_demo,
    GallerySection::Foundations,
    "Typography and text",
    "CSS-style text",
    "Justified text, ellipsis, line clamp, hyphenation, balanced lines and variable fonts.",
    "let paragraph = Md3Text::new(TEXT)\n    .with_align(TextAlign::Justify)\n    .with_hyphens(Hyphens::Auto(HyphenationLanguage::English))\n    .with_max_lines(3);\nlet title = Md3Text::new(\"A short title that wraps onto two lines\").with_balanced_lines(true);\nlet one_line = Md3Text::new(TEXT).with_overflow(TextOverflow::Ellipsis);\nlet prices = Md3Text::new(\"$1,111.11\")\n    .with_font_features(FontFeatures::new().tabular_numbers().slashed_zero());\nlet bold = Md3Text::new(\"Weight 700\").with_font_variations(FontVariations::new().weight(700.0));",
)
.with_playground(build_css_text_playground);

/// Sample paragraph (long words for the hyphenation).
const PARAGRAPH: &str = "The library draws text with its own typesetting engine: \
    line breaking, justification, hyphenation and OpenType features work the same on \
    desktop, mobile and the web, without relying on external rendering libraries.";

/// Long words with soft hyphens (U+00AD) where they may break.
const SOFT_HYPHENS: &str =
    "Develop\u{AD}ment inter\u{AD}na\u{AD}tion\u{AD}al\u{AD}i\u{AD}za\u{AD}tion";

/// The same words without soft hyphens (for the automatic patterns).
const PLAIN_WORDS: &str = "Development internationalization";

/// Language of the automatic hyphenation patterns: that of the sample texts.
fn hyphenation_language() -> HyphenationLanguage {
    if is_pt() {
        HyphenationLanguage::Portuguese
    } else {
        HyphenationLanguage::English
    }
}

const ALIGNS: [&str; 4] = [
    "Align start",
    "Align center",
    "Align end",
    "Align justified",
];
const HYPHENS: [&str; 3] = ["No hyphenation", "Manual (U+00AD)", "Automatic"];

fn align_of(index: usize) -> (TextAlign, &'static str) {
    match index {
        1 => (TextAlign::Center, "Center"),
        2 => (TextAlign::End, "End"),
        3 => (TextAlign::Justify, "Justify"),
        _ => (TextAlign::Start, "Start"),
    }
}

fn hyphens_of(index: usize) -> (Hyphens, &'static str) {
    match index {
        0 => (Hyphens::None, "Hyphens::None"),
        2 if is_pt() => (
            Hyphens::Auto(HyphenationLanguage::Portuguese),
            "Hyphens::Auto(HyphenationLanguage::Portuguese)",
        ),
        2 => (
            Hyphens::Auto(HyphenationLanguage::English),
            "Hyphens::Auto(HyphenationLanguage::English)",
        ),
        _ => (Hyphens::Manual, "Hyphens::Manual"),
    }
}

/// Box of `width` dp (never wider than its parent) holding `text`.
fn boxed(width: f32, text: Label) -> FlexContainer {
    let mut style = FlexDivStyle::col().with_width(CssValue::Dp(width));
    style.max_width = CssValue::Percent(100.0);
    style.flex_shrink = 1.0;
    FlexContainer::new(style).with_child(text)
}

fn captioned(caption: &str, content: impl Widget + 'static) -> FlexContainer {
    let mut col = column(4.0);
    col.style.flex_shrink = 1.0;
    col.style.max_width = CssValue::Percent(100.0);
    col.add_child(muted(caption, TypeRole::LabelMedium));
    col.add_child(content);
    col
}

/// Playground: alignment, line clamp, hyphenation and weight of one paragraph.
pub fn build_css_text_playground() -> Box<dyn Widget> {
    let align = Signal::new(3usize);
    let lines = Signal::new(0.0f32);
    let hyphens = Signal::new(2usize);
    let weight = Signal::new(400.0f32);
    let key = move || {
        (
            align.try_get().unwrap_or(3),
            lines.try_get().unwrap_or(0.0).round() as usize,
            hyphens.try_get().unwrap_or(2),
            weight.try_get().unwrap_or(400.0).round(),
        )
    };
    Playground::new(key, |&(align, lines, hyphens, weight)| {
        let text = Label::new(tr(PARAGRAPH))
            .with_align(align_of(align).0)
            .with_max_lines(lines)
            .with_hyphens(hyphens_of(hyphens).0)
            .with_font_variations(FontVariations::new().weight(weight));
        Box::new(boxed(280.0, text))
    })
    .select(tr("Alignment"), &ALIGNS.map(tr), align)
    .slider(tr("Line limit (0 = no limit)"), 0.0, 6.0, lines)
    .select(tr("Hyphenation"), &HYPHENS.map(tr), hyphens)
    .slider(tr("Weight (wght axis)"), 100.0, 900.0, weight)
    .code(move || {
        let (align, lines, hyphens, weight) = key();
        format!(
            "let text = Md3Text::new(PARAGRAPH)\n    .with_align(TextAlign::{})\n    .with_max_lines({lines})\n    .with_hyphens({})\n    .with_font_variations(FontVariations::new().weight({weight:.0}.0));",
            align_of(align).1,
            hyphens_of(hyphens).1,
        )
    })
    .build()
}

fn justify_section() -> FlexContainer {
    let mut row = wrap_row(24.0);
    row.style.align_items = Some(AlignItems::FlexStart);
    row.add_child(captioned(
        "TextAlign::Start",
        boxed(300.0, Label::new(tr(PARAGRAPH))),
    ));
    row.add_child(captioned(
        "TextAlign::Justify",
        boxed(
            300.0,
            Label::new(tr(PARAGRAPH)).with_align(TextAlign::Justify),
        ),
    ));
    section(
        tr("Justified text"),
        tr("The spaces between words grow until the line fills the width; the last line of the paragraph stays start-aligned."),
        row,
    )
}

fn clamp_section() -> FlexContainer {
    let mut col = column(GAP_SECTION);
    col.add_child(captioned(
        tr("TextOverflow::Ellipsis (one line)"),
        boxed(
            300.0,
            Label::new(tr(PARAGRAPH)).with_overflow(TextOverflow::Ellipsis),
        ),
    ));
    col.add_child(captioned(
        tr("with_max_lines(2): the accessible label keeps the whole text"),
        boxed(300.0, Label::new(tr(PARAGRAPH)).with_max_lines(2)),
    ));
    col.add_child(captioned(
        tr("with_balanced_lines(true): lines of similar length"),
        boxed(
            300.0,
            Label::new(tr("A short title that needs two lines to fit"))
                .with_role(TypeRole::TitleLarge)
                .with_balanced_lines(true),
        ),
    ));
    section(
        tr("Ellipsis, line clamp and balance"),
        tr("line-clamp ends the last line with an ellipsis, cut at a grapheme boundary."),
        col,
    )
}

fn hyphen_section() -> FlexContainer {
    let mut row = wrap_row(24.0);
    row.style.align_items = Some(AlignItems::FlexStart);
    for (caption, text, hyphens) in [
        ("Hyphens::None", tr(SOFT_HYPHENS), Hyphens::None),
        (
            "Hyphens::Manual (U+00AD)",
            tr(SOFT_HYPHENS),
            Hyphens::Manual,
        ),
        (
            if is_pt() {
                "Hyphens::Auto, padrões pt"
            } else {
                "Hyphens::Auto, English patterns"
            },
            tr(PLAIN_WORDS),
            Hyphens::Auto(hyphenation_language()),
        ),
    ] {
        row.add_child(captioned(
            caption,
            boxed(
                120.0,
                Label::new(text)
                    .with_role(TypeRole::TitleMedium)
                    .with_hyphens(hyphens),
            ),
        ));
    }
    section(
        tr("Hyphenation"),
        tr("120 dp boxes: the hyphen only shows where the word breaks. The automatic patterns are built in, for Portuguese and English."),
        row,
    )
}

fn features_section() -> FlexContainer {
    let mut col = column(GAP_SECTION);
    let mut numbers = wrap_row(24.0);
    numbers.style.align_items = Some(AlignItems::FlexStart);
    for (caption, features) in [
        (
            tr("Proportional"),
            FontFeatures::new().proportional_numbers(),
        ),
        (
            tr("Tabular + slashed zero"),
            FontFeatures::new().tabular_numbers().slashed_zero(),
        ),
    ] {
        let mut figures = column(2.0);
        let prices = if is_pt() {
            ["R$ 1.111,11", "R$ 8.888,00", "R$ 1.010,10"]
        } else {
            ["$1,111.11", "$8,888.00", "$1,010.10"]
        };
        for value in prices {
            figures.add_child(
                Label::new(value)
                    .with_role(TypeRole::TitleMedium)
                    .with_font_features(features),
            );
        }
        numbers.add_child(captioned(caption, figures));
    }
    col.add_child(numbers);
    let mut styles = wrap_row(24.0);
    for (caption, features) in [
        (tr("Small caps (smcp)"), FontFeatures::new().small_caps()),
        (tr("Fractions (frac)"), FontFeatures::new().fractions()),
        (
            tr("No ligatures"),
            FontFeatures::new().common_ligatures(false),
        ),
    ] {
        styles.add_child(captioned(
            caption,
            Label::new("Office 1/2 fifty")
                .with_role(TypeRole::TitleMedium)
                .with_font_features(features),
        ));
    }
    col.add_child(styles);
    section(
        tr("OpenType features"),
        tr("font-feature-settings per text run; a feature the font does not have is ignored."),
        col,
    )
}

fn variations_section() -> FlexContainer {
    let mut row = wrap_row(16.0);
    row.style.align_items = Some(AlignItems::Baseline);
    for weight in [100.0, 300.0, 500.0, 700.0, 900.0] {
        row.add_child(
            Label::new(if is_pt() {
                format!("Peso {weight:.0}")
            } else {
                format!("Weight {weight:.0}")
            })
            .with_role(TypeRole::TitleLarge)
            .with_font_variations(FontVariations::new().weight(weight)),
        );
    }
    let mut widths = wrap_row(16.0);
    widths.style.align_items = Some(AlignItems::Baseline);
    for width in [75.0, 100.0] {
        widths.add_child(
            Label::new(if is_pt() {
                format!("Largura {width:.0}")
            } else {
                format!("Width {width:.0}")
            })
            .with_role(TypeRole::TitleLarge)
            .with_font_variations(FontVariations::new().width(width)),
        );
    }
    let mut col = column(GAP_SECTION);
    col.add_child(row);
    col.add_child(widths);
    section(
        tr("Variable font axes"),
        tr("font-variation-settings: wght and wdth of the built-in variable font, clamped to the font range."),
        col,
    )
}

/// Example tab of the page.
pub fn build_css_text_demo() -> Box<dyn Widget> {
    let mut col = page();
    col.add_child(justify_section());
    col.add_child(clamp_section());
    col.add_child(hyphen_section());
    col.add_child(features_section());
    col.add_child(variations_section());
    Box::new(col)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn page_draws_every_section_and_the_playground() {
        let mut root = build_css_text_demo();
        let mut f = Frame::default();
        f.draw(&mut root);
        assert!(f.text.iter().any(|t| t.text == "Weight 900"));
        assert!(f.text.iter().any(|t| t.text.contains('…')), "ellipsis");
        let mut playground = build_css_text_playground();
        let mut f = Frame::default();
        f.draw(&mut playground);
        assert!(f.text.iter().any(|t| t.text.contains("library")));
    }
}
