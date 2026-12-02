//! Bézier curve editor with the four numbers shown live. Only composes the
//! library's public APIs.

use crate::i18n::tr;
use crate::presentation::Label;
use crate::template::{column, section, GAP_SECTION};
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::design::motion::CubicBezier;
use iron_engine_ui::prelude::{Md3Switch, Signal};
use iron_engine_ui::widgets::Md3BezierEditor;

fn css([x1, y1, x2, y2]: [f32; 4]) -> String {
    format!("cubic-bezier({x1:.2}, {y1:.2}, {x2:.2}, {y2:.2})")
}

pub fn bezier_demo() -> Box<dyn Widget> {
    let mut col = column(GAP_SECTION);
    let live = Label::new(tr(
        "Drag a handle (or focus it and use the arrows; Shift moves 0.1).",
    ));
    let committed = Label::new(tr(
        "Release the handle to confirm (the app records the undo step here).",
    ));
    let (text, done) = (live.signal(), committed.signal());
    // The preview animates nonstop while it is visible: it is turned on with
    // the switch, so the page stays still (idle probe) until someone asks.
    let preview = Signal::new(false);
    col.add_child(Md3Switch::new(preview).with_label(tr("Motion preview")));
    col.add_child(section(
        tr("Curve to the next keyframe"),
        tr("Time on the horizontal axis, progress on the vertical; progress can go past 0 and 1. The dot shows the motion; the thumbnails apply ready-made curves."),
        Md3BezierEditor::new(tr("Custom curve"))
            .with_value(0.2, 0.0, 0.0, 1.0)
            .with_preview(preview)
            .with_presets(vec![
                (tr("Linear").into(), CubicBezier::new(0.0, 0.0, 1.0, 1.0)),
                (tr("Smooth").into(), CubicBezier::new(0.42, 0.0, 0.58, 1.0)),
                (tr("Accelerate").into(), CubicBezier::new(0.42, 0.0, 1.0, 1.0)),
                (tr("Brake").into(), CubicBezier::new(0.0, 0.0, 0.58, 1.0)),
            ])
            .with_on_change(move |b| {
                text.set(format!("{}: {}", tr("Live"), css([b.x1, b.y1, b.x2, b.y2])))
            })
            .with_on_commit(move |b| {
                done.set(format!("{}: {}", tr("Confirmed"), css([b.x1, b.y1, b.x2, b.y2])))
            }),
    ));
    col.add_child(live);
    col.add_child(committed);
    Box::new(col)
}
