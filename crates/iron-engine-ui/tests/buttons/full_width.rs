//! IMM-V1: `Md3Button::with_full_width` fills the parent's width, and a
//! label that wraps is drawn on centred lines.

use crate::support::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{ButtonVariant, Md3Button};

#[test]
fn imm_v1_full_width_buttons_share_both_edges() -> Result<(), String> {
    for label in ["Original", "Preto e branco", "Sépia"] {
        let mut hug = Md3Button::new(label, ButtonVariant::Tonal);
        let mut wide = Md3Button::new(label, ButtonVariant::Tonal).with_full_width(true);
        let hug = std_layout(&mut hug, 320.0)?;
        let wide = std_layout(&mut wide, 320.0)?;
        assert!(hug.width < 320.0, "{label}: hugs its label ({})", hug.width);
        assert_eq!((wide.x, wide.width), (0.0, 320.0), "{label}");
    }
    // Turning it off goes back to the label's width.
    let mut b = Md3Button::new("Sépia", ButtonVariant::Tonal).with_full_width(true);
    assert_eq!(std_layout(&mut b, 320.0)?.width, 320.0);
    b.set_full_width(false);
    assert!(std_layout(&mut b, 320.0)?.width < 320.0);
    Ok(())
}

#[test]
fn imm_v1_wrapped_label_lines_are_centred() -> Result<(), String> {
    let mut b = Md3Button::new("Preto e branco", ButtonVariant::Tonal).with_full_width(true);
    let r = std_layout(&mut b, 120.0)?;
    let text = paint(&b, r).1;
    let style = UiMetrics::default().type_style(TypeRole::LabelLarge);
    let lines: Vec<(f32, f32)> = text
        .iter()
        .filter(|c| c.icon_path.is_none() && !c.text.as_str().is_empty())
        .map(|c| {
            let w = iron_engine_ui::text::layout::TextLayout::shape_styled(c.text.as_str(), &style)
                .width;
            (c.x, w)
        })
        .collect();
    assert_eq!(lines.len(), 2, "the label wraps in 120 dp: {lines:?}");
    let middle = r.x + r.width * 0.5;
    for (x, w) in &lines {
        assert!(
            (x + w * 0.5 - middle).abs() < 0.5,
            "line at {x} ({w} wide) is not centred on {middle}"
        );
    }
    assert_ne!(
        lines[0].0, lines[1].0,
        "lines of different widths start apart"
    );
    Ok(())
}
