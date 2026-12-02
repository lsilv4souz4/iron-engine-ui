//! Trigonometric Analog Clock Engine for Md3TimePicker

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
/// Dial mode: hours or minutes.
pub enum DialMode {
    #[default]
    /// Hours dial, from 1 to 12.
    Hours,
    /// Minutes dial, from 0 to 59.
    Minutes,
}

#[derive(Debug, Clone, Copy, Default)]
/// Angle and value calculations of the clock dial.
pub struct TimeDialEngine;

impl TimeDialEngine {
    /// Converts a coordinate (touch_x, touch_y) relative to the dial center into an angle (0..360 degrees)
    pub fn angle_from_center(center_x: f32, center_y: f32, touch_x: f32, touch_y: f32) -> f32 {
        let dx = touch_x - center_x;
        let dy = touch_y - center_y;
        let radians = dy.atan2(dx);
        let mut degrees = radians * 180.0 / std::f32::consts::PI + 90.0;
        if degrees < 0.0 {
            degrees += 360.0;
        }
        degrees
    }

    /// Computes the hour value (1..=12) or minute value (0..=59) based on the angle and the mode
    pub fn value_from_angle(degrees: f32, mode: DialMode) -> u32 {
        match mode {
            DialMode::Hours => {
                let hour = ((degrees + 15.0) / 30.0).floor() as u32 % 12;
                if hour == 0 {
                    12
                } else {
                    hour
                }
            }
            DialMode::Minutes => ((degrees + 3.0) / 6.0).floor() as u32 % 60,
        }
    }

    /// Converts an hour value (1..12) or minute value (0..59) back into the hand's angle
    pub fn angle_from_value(value: u32, mode: DialMode) -> f32 {
        match mode {
            DialMode::Hours => (value % 12) as f32 * 30.0,
            DialMode::Minutes => (value % 60) as f32 * 6.0,
        }
    }
}
