//! Path of the accordion header chevron.

use super::*;

/// Filled chevron ("expand more", viewBox 24) rotated by `angle` radians
/// about the center. 0 points down.
// Shared with iron-components.
#[doc(hidden)]
pub fn chevron_path(angle: f32) -> String {
    const POINTS: [(f32, f32); 6] = [
        (16.59, 8.59),
        (12.0, 13.17),
        (7.41, 8.59),
        (6.0, 10.0),
        (12.0, 16.0),
        (18.0, 10.0),
    ];
    let (sin, cos) = angle.sin_cos();
    let mut path = String::with_capacity(96);
    for (i, (x, y)) in POINTS.iter().enumerate() {
        let (dx, dy) = (x - 12.0, y - 12.0);
        let rx = 12.0 + dx * cos - dy * sin;
        let ry = 12.0 + dx * sin + dy * cos;
        let _ = write!(path, "{}{rx:.2} {ry:.2}", if i == 0 { 'M' } else { 'L' });
    }
    path.push('Z');
    path
}

// ------------------------------------------------------------------- header
