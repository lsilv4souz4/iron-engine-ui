//! Clock text data (`TimeText`), copied to the measured layout node.

use super::*;

/// Clock text data, copied to the measured layout node (without cloning
/// the widget).
#[derive(Clone, Copy)]
pub(super) struct TimeText {
    pub(super) metrics: UiMetrics,
    pub(super) strings: &'static UiStrings,
    pub(super) hours: u32,
    pub(super) minutes: u32,
    pub(super) is_pm: bool,
    pub(super) mode: DialMode,
    pub(super) h24: bool,
}

impl TimeText {
    pub(super) fn hours_shown(&self) -> u32 {
        if self.h24 {
            self.hours % 12 + if self.is_pm { 12 } else { 0 }
        } else {
            self.hours
        }
    }
    pub(super) fn period(&self) -> &'static str {
        if self.is_pm {
            "PM"
        } else {
            "AM"
        }
    }
    pub(super) fn digital(&self) -> String {
        if self.h24 {
            format!("{:02} : {:02}", self.hours_shown(), self.minutes)
        } else {
            format!("{:02} : {:02} {}", self.hours, self.minutes, self.period())
        }
    }
    pub(super) fn mode_label(&self) -> &'static str {
        if self.mode == DialMode::Hours {
            self.strings.time_picker_select_hours
        } else {
            self.strings.time_picker_select_minutes
        }
    }
    pub(super) fn sections(&self, width: f32) -> [(Vec<String>, TypeStyle, f32); 3] {
        let inner = (width - 40.0).max(1.0);
        // MD3 time picker: headline LabelMedium; time display in
        // DisplayMedium (the 57 dp DisplayLarge does not fit with AM/PM in the
        // maximum width of 320 dp); mode label LabelLarge.
        let digits = self.metrics.type_style(TypeRole::DisplayMedium);
        let digital = self.digital();
        let mut sections = [
            (
                self.strings.time_picker_title.to_owned(),
                TypeRole::LabelMedium,
            ),
            (digital.clone(), TypeRole::DisplayMedium),
            (self.mode_label().to_owned(), TypeRole::LabelLarge),
        ]
        .map(|(text, role)| {
            let style = self.metrics.type_style(role);
            let line_height = style.line_height;
            (
                wrap_lines_weighted(&text, style.size, style.weight, inner),
                style,
                line_height,
            )
        });
        if !self.h24 && TextLayout::shape_styled(&digital, &digits).width > inner {
            sections[1].0 = wrap_lines_weighted(
                &format!("{:02} : {:02}", self.hours, self.minutes),
                digits.size,
                digits.weight,
                inner,
            );
            sections[1].0.push(self.period().to_owned());
        }
        sections
    }
    pub(super) fn dial_center_y(&self, width: f32) -> f32 {
        (self
            .sections(width)
            .iter()
            .map(|(lines, _, h)| lines.len() as f32 * h)
            .sum::<f32>()
            + 88.0)
            .max(180.0)
    }
}
