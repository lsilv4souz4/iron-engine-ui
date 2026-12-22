//! Meter group (`Md3MeterGroup`, in both orientations and with the legend in
//! different positions) and timeline (`Md3Timeline`, alternating vertical and
//! horizontal). Only composes public library APIs.

use crate::i18n::tr;
use iron_engine_ui::core::widget::{FlexContainer, Widget};
use iron_engine_ui::css::values::CssValue;
use iron_engine_ui::widgets::{
    Md3MeterGroup, Md3Timeline, Meter, MeterLabelPosition, MeterOrientation, TimelineAlign,
    TimelineEvent, TimelineOrientation,
};

/// Horizontal meters (legend below) and vertical meters (legend on the
/// right), and an alternating timeline with a content event.
pub fn meters_timeline_demo() -> Box<dyn Widget> {
    let mut col = FlexContainer::col();
    col.style.gap_row = CssValue::Dp(24.0);
    col.style = col.style.with_padding_all(16.0);

    let meters = || {
        vec![
            Meter::new(tr("Documents"), 42.0),
            Meter::new(tr("Images"), 28.0),
            Meter::new(tr("Videos"), 15.0),
            Meter::new(tr("Other"), 9.0),
        ]
    };
    col.add_child(
        Md3MeterGroup::new(meters())
            .with_label(tr("Storage"))
            .with_label_position(MeterLabelPosition::End),
    );
    col.add_child(
        Md3MeterGroup::new(meters())
            .with_label(tr("Vertical storage"))
            .with_orientation(MeterOrientation::Vertical)
            .with_label_position(MeterLabelPosition::End),
    );

    let events = vec![
        TimelineEvent::new(tr("Project created"))
            .with_subtitle(tr("Repository and license"))
            .with_time("08:00"),
        TimelineEvent::new(tr("Design review"))
            .with_subtitle(tr("Tokens and typography"))
            .with_time("10:30"),
        TimelineEvent::new(tr("Delivery"))
            .with_subtitle(tr("Version 1.0"))
            .with_time("17:00"),
    ];
    col.add_child(
        Md3Timeline::new(events)
            .with_label(tr("Schedule"))
            .with_align(TimelineAlign::Alternate)
            .with_orientation(TimelineOrientation::Vertical),
    );

    let horizontal = vec![
        TimelineEvent::new(tr("Plan")).with_time(tr("Week 1")),
        TimelineEvent::new(tr("Build")).with_time(tr("Week 2")),
        TimelineEvent::new(tr("Test")).with_time(tr("Week 3")),
    ];
    col.add_child(crate::demos::common::wide(
        Md3Timeline::new(horizontal)
            .with_label(tr("Steps"))
            .with_orientation(TimelineOrientation::Horizontal),
    ));

    Box::new(col)
}
