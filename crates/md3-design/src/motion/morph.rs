//! SVG Path Generator and Interpolator for Morphing Animations (MorphPathEngine)

#[derive(Debug, Clone, Copy, Default)]
/// Generates animated SVG paths for icons and indicators.
pub struct MorphPathEngine;

impl MorphPathEngine {
    /// Filled outline of the animated check path in the same 24x24 coordinate space.
    /// Unlike point sampling, closed segment polygons rasterize consistently at DPI.
    pub fn checkbox_check_outline_path(progress: f32, thickness: f32) -> String {
        if !progress.is_finite() || !thickness.is_finite() || thickness <= 0.0 {
            return String::new();
        }
        let path = Self::checkbox_check_path(progress);
        let numbers: Vec<f32> = path
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        let (points, _) = numbers.as_chunks::<2>();
        let mut result = String::new();
        for pair in points.windows(2) {
            let [a, b] = pair else { continue };
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy);
            if len <= f32::EPSILON {
                continue;
            }
            let nx = -dy / len * thickness.min(8.0) * 0.5;
            let ny = dx / len * thickness.min(8.0) * 0.5;
            use std::fmt::Write;
            let _ = write!(
                result,
                "M {:.3} {:.3} L {:.3} {:.3} L {:.3} {:.3} L {:.3} {:.3} Z ",
                a[0] + nx,
                a[1] + ny,
                b[0] + nx,
                b[1] + ny,
                b[0] - nx,
                b[1] - ny,
                a[0] - nx,
                a[1] - ny
            );
        }
        result
    }
    /// Generates the SVG command for an elastic circular progress arc
    pub fn circular_arc(
        cx: f32,
        cy: f32,
        radius: f32,
        start_angle_deg: f32,
        sweep_angle_deg: f32,
    ) -> String {
        let start_rad = (start_angle_deg - 90.0) * std::f32::consts::PI / 180.0;
        // MOT-09: 0% draws nothing and 100% draws the full ring. One SVG arc
        // cannot close on itself, so a full circle is two half arcs.
        if !sweep_angle_deg.is_finite() || sweep_angle_deg <= 0.0 || radius <= 0.0 {
            return String::new();
        }
        if sweep_angle_deg >= 360.0 {
            let (x1, y1) = (cx + radius * start_rad.cos(), cy + radius * start_rad.sin());
            let (x2, y2) = (cx - radius * start_rad.cos(), cy - radius * start_rad.sin());
            return format!(
                "M {x1:.2} {y1:.2} A {radius:.2} {radius:.2} 0 1 1 {x2:.2} {y2:.2} A {radius:.2} {radius:.2} 0 1 1 {x1:.2} {y1:.2}"
            );
        }
        let sweep = sweep_angle_deg;
        let end_rad = (start_angle_deg + sweep - 90.0) * std::f32::consts::PI / 180.0;

        let x1 = cx + radius * start_rad.cos();
        let y1 = cy + radius * start_rad.sin();
        let x2 = cx + radius * end_rad.cos();
        let y2 = cy + radius * end_rad.sin();

        let large_arc_flag = if sweep > 180.0 { 1 } else { 0 };

        format!(
            "M {:.2} {:.2} A {:.2} {:.2} 0 {} 1 {:.2} {:.2}",
            x1, y1, radius, radius, large_arc_flag, x2, y2
        )
    }

    /// Generates the SVG vector for the Checkbox's animated checkmark (progress 0.0 to 1.0)
    pub fn checkbox_check_path(progress: f32) -> String {
        let p = progress.clamp(0.0, 1.0);
        if p <= 0.0 {
            return String::new();
        }

        // Ponto 1: (4, 9), Ponto 2: (7, 13), Ponto 3: (14, 5)
        if p <= 0.4 {
            let t = p / 0.4;
            let x = 4.0 + (7.0 - 4.0) * t;
            let y = 9.0 + (13.0 - 9.0) * t;
            format!("M 4 9 L {:.2} {:.2}", x, y)
        } else {
            let t = (p - 0.4) / 0.6;
            let x = 7.0 + (14.0 - 7.0) * t;
            let y = 13.0 + (5.0 - 13.0) * t;
            format!("M 4 9 L 7 13 L {:.2} {:.2}", x, y)
        }
    }
}
