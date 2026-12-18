//! Dial of `Md3TimePicker`: texts, geometry and interaction.

use super::*;

impl Md3TimePicker {
    pub(super) fn text(&self) -> TimeText {
        TimeText {
            metrics: self.metrics,
            strings: self.strings,
            hours: self.hours,
            minutes: self.minutes,
            is_pm: self.is_pm,
            mode: self.mode,
            h24: self.h24,
        }
    }
    pub(super) fn text_sections(&self, width: f32) -> [(Vec<String>, TypeStyle, f32); 3] {
        self.text().sections(width)
    }
    /// Rectangle of the digital time text within `rect`.
    pub fn digital_bounds(&self, rect: LayoutRect) -> LayoutRect {
        let sections = self.text_sections(rect.width);
        LayoutRect::new(
            rect.x + 20.0,
            rect.y + 8.0 + sections[0].0.len() as f32 * sections[0].2,
            (rect.width - 40.0).max(0.0),
            sections[1].0.len() as f32 * sections[1].2,
        )
    }
    /// Boxes of the hour and minute digits on the first line of the display.
    pub fn digit_bounds(&self, rect: LayoutRect) -> (LayoutRect, LayoutRect) {
        let digital = self.digital_bounds(rect);
        let sections = self.text_sections(rect.width);
        let style = &sections[1].1;
        let hh = format!("{:02}", self.text().hours_shown());
        let hour_w = TextLayout::shape_styled(&hh, style).width;
        let min_x = TextLayout::shape_styled(&format!("{hh} : "), style).width;
        let min_w = TextLayout::shape_styled(&format!("{:02}", self.minutes), style).width;
        let h = sections[1].2;
        (
            LayoutRect::new(digital.x, digital.y, hour_w, h),
            LayoutRect::new(digital.x + min_x, digital.y, min_w, h),
        )
    }
    /// AM/PM glyph bounds after digital-display wrapping; used by pointer input.
    pub fn period_bounds(&self, rect: LayoutRect) -> Option<LayoutRect> {
        if self.h24 {
            return None;
        }
        let digital = self.digital_bounds(rect);
        let sections = self.text_sections(rect.width);
        let period = self.text().period();
        sections[1].0.iter().enumerate().find_map(|(i, line)| {
            line.strip_suffix(period).map(|prefix| {
                LayoutRect::new(
                    digital.x + TextLayout::shape_styled(prefix, &sections[1].1).width,
                    digital.y + i as f32 * sections[1].2,
                    TextLayout::shape_styled(period, &sections[1].1).width,
                    sections[1].2,
                )
            })
        })
    }
    pub(super) fn dial_center_y(&self, width: f32) -> f32 {
        self.text().dial_center_y(width)
    }
    /// Center and radius of the dial within `rect` (pointer and tests).
    pub fn dial_geometry(&self, rect: LayoutRect) -> (f32, f32, f32) {
        (
            rect.x + rect.width * 0.5,
            rect.y + self.dial_center_y(rect.width),
            Self::dial_radius(rect.width),
        )
    }
    pub(super) fn dial_radius(width: f32) -> f32 {
        ((width - 32.0) * 0.5).clamp(0.0, 70.0)
    }
    /// Radius of the inner ring (hours 12 to 23 in 24 h mode).
    pub(super) fn inner_ring(knob_r: f32) -> f32 {
        knob_r * 0.6
    }
    pub(super) fn on_inner_ring(&self) -> bool {
        self.h24 && self.mode == DialMode::Hours && self.hours_24() >= 12
    }
    /// Keeps the time inside the limits and reports it.
    pub(super) fn notify_selected(&mut self) {
        self.apply_time_limits();
        if let Some(cb) = &self.on_time_selected {
            cb(self.hours, self.minutes, self.is_pm);
        }
    }
    /// Picks the value at point `(x, y)` on the dial. `strict` requires the point
    /// to be inside the ring (click); when dragging any distance counts.
    pub(super) fn pick_dial(&mut self, rect: LayoutRect, x: f32, y: f32, strict: bool) -> bool {
        let cx = rect.x + (rect.width * 0.5);
        let cy = rect.y + self.dial_center_y(rect.width);
        let dx = x - cx;
        let dy = y - cy;
        let dist = (dx * dx + dy * dy).sqrt();
        let radius = Self::dial_radius(rect.width);
        if strict && !(10.0..=(radius + 5.0)).contains(&dist) {
            return false;
        }
        let mut deg = dy.atan2(dx).to_degrees() + 90.0;
        if deg < 0.0 {
            deg += 360.0;
        }
        match self.mode {
            DialMode::Hours => {
                let val = ((deg / 30.0).round() as u32) % 12;
                if self.h24 {
                    let knob_r = radius - 16.0;
                    let inner_edge = (Self::inner_ring(knob_r) + knob_r) * 0.5;
                    let h = if dist < inner_edge { val + 12 } else { val };
                    self.set_hours_24(h);
                } else {
                    self.hours = if val == 0 { 12 } else { val };
                }
            }
            DialMode::Minutes => {
                let val = (deg / 6.0).round() as u32;
                self.minutes = if val >= 60 { 0 } else { val };
            }
        }
        // The hand stays on the times the limits allow.
        self.apply_time_limits();
        true
    }
}
