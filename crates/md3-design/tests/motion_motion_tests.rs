//! Motion unit tests for curves, calendar, carousel, ripple and dial.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;
#[cfg(test)]
mod tests {
    use md3_design::motion::bezier::CubicBezier;
    use md3_design::motion::calendar::{CalendarDate, CalendarEngine};
    use md3_design::motion::carousel::CarouselEngine;
    use md3_design::motion::morph::MorphPathEngine;
    use md3_design::motion::ripple::{RipplePhase, RippleState};
    use md3_design::motion::spring::{SpringPreset, SpringSolver};
    use md3_design::motion::timedial::{DialMode, TimeDialEngine};

    #[test]
    fn test_spring_solver_convergence() {
        let mut spring = SpringSolver::new(0.0, SpringPreset::FastSpatial);
        spring.set_target(100.0);
        let dt = 1.0 / 60.0;
        let mut steps = 0;
        while spring.step(dt) && steps < 300 {
            steps += 1;
        }
        assert!((spring.position - 100.0).abs() < 0.01);
    }

    #[test]
    fn test_cubic_bezier_bounds() {
        let curve = CubicBezier::emphasized();
        assert_eq!(curve.evaluate(0.0), 0.0);
        assert_eq!(curve.evaluate(1.0), 1.0);
        let mid = curve.evaluate(0.5);
        assert!(mid > 0.0 && mid < 1.0);
    }

    #[test]
    fn test_ripple_state_lifecycle() {
        let mut ripple = RippleState::default();
        assert_eq!(ripple.phase, RipplePhase::Idle);

        ripple.start_press(20.0, 20.0, 100.0, 50.0);
        assert_eq!(ripple.phase, RipplePhase::Expanding);
        assert!(ripple.max_radius > 50.0);

        ripple.update(0.3);
        assert_eq!(ripple.phase, RipplePhase::Holding);

        ripple.release();
        assert_eq!(ripple.phase, RipplePhase::Fading);

        while ripple.update(0.05) {}
        assert_eq!(ripple.phase, RipplePhase::Idle);
    }

    #[test]
    fn test_calendar_engine_october_2026() {
        let grid = CalendarEngine::generate_month(2026, 10);
        assert_eq!(grid.year, 2026);
        assert_eq!(grid.month, 10);
        assert_eq!(grid.cells.len(), 42);
        // 1 October 2026 is a Thursday (day_of_week = 4)
        assert_eq!(CalendarDate::new(2026, 10, 1).day_of_week(), 4);
    }

    #[test]
    fn test_time_dial_engine() {
        assert_eq!(TimeDialEngine::value_from_angle(0.0, DialMode::Hours), 12);
        assert_eq!(TimeDialEngine::value_from_angle(90.0, DialMode::Hours), 3);
        assert_eq!(TimeDialEngine::value_from_angle(180.0, DialMode::Hours), 6);
        assert_eq!(TimeDialEngine::value_from_angle(270.0, DialMode::Hours), 9);
    }

    #[test]
    fn test_morph_path_engine_arc_and_checkbox() {
        let arc = MorphPathEngine::circular_arc(24.0, 24.0, 20.0, 0.0, 90.0);
        assert!(arc.starts_with("M "));
        assert!(arc.contains(" A "));

        let check_empty = MorphPathEngine::checkbox_check_path(0.0);
        assert!(check_empty.is_empty());

        let check_mid = MorphPathEngine::checkbox_check_path(0.3);
        assert!(check_mid.starts_with("M 4 9 L "));

        let check_full = MorphPathEngine::checkbox_check_path(1.0);
        assert!(check_full.starts_with("M 4 9 L 7 13 L "));
    }

    #[test]
    fn test_carousel_engine_compression() {
        let keyline_center = CarouselEngine::calculate_keylines(800.0, 0, 0.0, 220.0, 16.0);
        // Near the center vs far from the center
        let keyline_far = CarouselEngine::calculate_keylines(800.0, 5, 0.0, 220.0, 16.0);
        assert!(keyline_center.width >= keyline_far.width);
    }
}
