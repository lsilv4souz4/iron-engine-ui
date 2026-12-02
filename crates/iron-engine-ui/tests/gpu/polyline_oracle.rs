//! Independent closest-polyline oracle, not the shader's implicit field.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]
use iron_engine_ui::render::CornerGeometry;
fn curve() -> Vec<[f64; 2]> {
    (0..=8192)
        .map(|i| {
            let t = i as f64 * std::f64::consts::FRAC_PI_2 / 8192.;
            [t.cos().max(0.).sqrt(), t.sin().max(0.).sqrt()]
        })
        .collect()
}
fn reference(point: [f64; 2], curve: &[[f64; 2]]) -> f64 {
    let distance = curve
        .windows(2)
        .map(|p| {
            let (dx, dy) = (p[1][0] - p[0][0], p[1][1] - p[0][1]);
            let t = (((point[0] - p[0][0]) * dx + (point[1] - p[0][1]) * dy) / (dx * dx + dy * dy))
                .clamp(0., 1.);
            (point[0] - p[0][0] - t * dx).hypot(point[1] - p[0][1] - t * dy)
        })
        .fold(f64::INFINITY, f64::min);
    distance
        * if point[0].powi(4) + point[1].powi(4) < 1. {
            -1.
        } else {
            1.
        }
}
#[test]
fn continuous_field_error_is_quantified_in_normal_bands_against_independent_oracle(
) -> Result<(), &'static str> {
    let curve = curve();
    for (band, bound) in [
        (0.01, 0.000008),
        (0.025, 0.00005),
        (0.05, 0.0002),
        (0.125, 0.0014),
        (0.25, 0.0065),
        (0.5, 0.035),
    ] {
        let mut maximum = 0_f64;
        for i in 0..=64 {
            let [x, y] = curve[i * 128];
            let n = x.powi(3).hypot(y.powi(3));
            for fraction in [-1., -0.5, 0., 0.5, 1.] {
                let point = [
                    x + x.powi(3) / n * band * fraction,
                    y + y.powi(3) / n * band * fraction,
                ];
                if point.iter().any(|v| *v < 0.) {
                    continue;
                }
                let exact = reference(point, &curve);
                for radius in [1., 4., 16., 64., 128.] {
                    let field = CornerGeometry::Continuous
                        .distance(
                            [(point[0] * radius) as f32, (point[1] * radius) as f32],
                            [radius as f32; 2],
                            radius as f32,
                        )
                        .ok_or("finite field")? as f64
                        / radius;
                    maximum = maximum.max((field - exact).abs());
                }
            }
        }
        println!("normal_band_radius,{band},max_error_radius,{maximum:.9},sample_bound,{bound}");
        assert!(maximum < bound, "band {band}: {maximum}");
    }
    Ok(())
}
