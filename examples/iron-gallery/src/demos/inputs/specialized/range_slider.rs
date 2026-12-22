//! Range slider, vertical slider and `on_release`. Only composes the
//! library's public APIs.

use crate::i18n::{is_pt, tr};
use crate::presentation::Label;
use crate::template::{column, section, GAP_SECTION};
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::locale::{Locale, NumberFormat};
use iron_engine_ui::widgets::{Md3RangeSlider, Md3Slider, SliderOrientation};

pub fn sliders_r9_demo() -> Box<dyn Widget> {
    let mut col = column(GAP_SECTION);

    let live = Label::new(tr("Drag a thumb: the value changes at every step."));
    let released = Label::new(tr("Release the thumb (or use the keyboard) to confirm."));

    let (text, done) = (live.signal(), released.signal());
    col.add_child(section(
        tr("Price range (two thumbs, R$ in pt-BR format)"),
        "",
        Md3RangeSlider::new(tr("Price"), 0.0, 1000.0, (150.0, 700.0))
            .with_number_format(NumberFormat::for_locale(Locale::PtBr))
            .with_thumb_labels(tr("Minimum price"), tr("Maximum price"))
            .with_on_change(move |(a, b)| text.set(format!("{}: {a:.0} – {b:.0}", tr("Price"))))
            .with_on_release(move |(a, b)| {
                done.set(format!("{}: {a:.0} – {b:.0}", tr("Confirmed")))
            }),
    ));

    let done = released.signal();
    col.add_child(section(
        tr("Discrete with a minimum distance of 2 (the thumbs do not cross)"),
        "",
        Md3RangeSlider::new(tr("Time of day"), 0.0, 24.0, (8.0, 18.0))
            .with_steps(23)
            .with_min_distance(2.0)
            .with_value_formatter(|v| format!("{v:.0} h"))
            .with_on_release(move |(a, b)| {
                done.set(if is_pt() {
                    format!("Horário: {a:.0} h às {b:.0} h")
                } else {
                    format!("Time: {a:.0} h to {b:.0} h")
                })
            }),
    ));

    let mut row = FlexContainer::row();
    row.style.gap_col = CssValue::Dp(48.0);
    for (i, name) in ["Bass", "Mid", "Treble"].into_iter().enumerate() {
        let name = tr(name);
        let done = released.signal();
        row.add_child(
            Md3Slider::new(name, -12.0, 12.0, (i as f32 - 1.0) * 4.0)
                .with_steps(23)
                .with_orientation(SliderOrientation::Vertical)
                .with_value_formatter(|v| format!("{v:+.0} dB"))
                .with_on_release(move |v| done.set(format!("{name}: {v:+.0} dB"))),
        );
    }
    let done = released.signal();
    row.add_child(
        Md3RangeSlider::new(tr("Window"), 0.0, 100.0, (30.0, 70.0))
            .with_orientation(SliderOrientation::Vertical)
            .with_on_release(move |(a, b)| done.set(format!("{}: {a:.0} – {b:.0}", tr("Window")))),
    );
    col.add_child(section(
        tr("Vertical (Up increases; label beside the thumb)"),
        "",
        crate::demos::common::wide(row),
    ));
    col.add_child(live);
    col.add_child(released);
    Box::new(col)
}
