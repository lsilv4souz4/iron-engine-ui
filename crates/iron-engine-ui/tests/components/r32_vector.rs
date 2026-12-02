//! Trimming, measuring, following and morphing paths.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

fn square(x: f32, y: f32, size: f32) -> Path2D {
    let mut path = Path2D::new();
    path.move_to(x, y)
        .line_to(x + size, y)
        .line_to(x + size, y + size)
        .line_to(x, y + size)
        .close();
    path
}

fn circle(cx: f32, cy: f32, r: f32) -> Path2D {
    let mut path = Path2D::new();
    path.arc(cx, cy, r, 0.0, std::f32::consts::TAU).close();
    path
}

fn crosses(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let side = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    side(a, b, c) * side(a, b, d) < -1e-6 && side(c, d, a) * side(c, d, b) < -1e-6
}

fn self_intersects(path: &Path2D) -> bool {
    let (points, closed) = path.contours_closed().next().unwrap();
    // A flattened arc ends a rounding error away from where it started: that
    // sliver is the seam, not a crossing.
    let mut pts: Vec<[f32; 2]> = Vec::new();
    for p in points {
        if pts
            .last()
            .is_none_or(|q: &[f32; 2]| (q[0] - p.0).hypot(q[1] - p.1) > 1e-3)
        {
            pts.push([p.0, p.1]);
        }
    }
    if (pts[0][0] - pts[pts.len() - 1][0]).hypot(pts[0][1] - pts[pts.len() - 1][1]) <= 1e-3 {
        pts.pop();
    }
    if closed {
        pts.push(pts[0]);
    }
    let n = pts.len() - 1;
    (0..n).any(|i| {
        ((i + 2)..n)
            .any(|j| !(i == 0 && j == n - 1) && crosses(pts[i], pts[i + 1], pts[j], pts[j + 1]))
    })
}

#[test]
fn the_point_at_half_sits_in_the_middle_of_the_length() {
    let mut l = Path2D::new();
    l.move_to(0.0, 0.0)
        .line_to(100.0, 0.0)
        .line_to(100.0, 300.0);
    let measure = PathMeasure::new(&l);
    assert!((measure.length() - 400.0).abs() < 1e-3);
    let mid = measure.point_at(0.5);
    assert!(
        (mid[0] - 100.0).abs() < 1e-3 && (mid[1] - 100.0).abs() < 1e-3,
        "{mid:?}"
    );

    // On a curve too: half of the length, measured from both ends.
    let mut curve = Path2D::new();
    curve
        .move_to(0.0, 0.0)
        .cubic_to(0.0, 200.0, 300.0, 200.0, 300.0, 0.0);
    let measure = PathMeasure::new(&curve);
    let mid = measure.point_at(0.5);
    let first = PathTrim::new(0.0, 0.5).apply_to(&curve);
    let last = PathTrim::new(0.5, 1.0).apply_to(&curve);
    let (a, b) = (
        PathMeasure::new(&first).length(),
        PathMeasure::new(&last).length(),
    );
    assert!((a - b).abs() < 0.01, "{a} / {b}");
    assert!((a - measure.length() * 0.5).abs() < 0.01);
    assert!((mid[0] - 150.0).abs() < 0.5, "{mid:?}");
}

#[test]
fn tangent_follows_the_direction_of_travel() {
    let mut l = Path2D::new();
    l.move_to(0.0, 0.0)
        .line_to(100.0, 0.0)
        .line_to(100.0, 100.0);
    let measure = PathMeasure::new(&l);
    let a = measure.tangent_at(0.2);
    let b = measure.tangent_at(0.8);
    assert!((a[0] - 1.0).abs() < 1e-3 && a[1].abs() < 1e-3, "{a:?}");
    assert!(b[0].abs() < 1e-3 && (b[1] - 1.0).abs() < 1e-3, "{b:?}");
    assert!((measure.angle_at(0.8) - std::f32::consts::FRAC_PI_2).abs() < 1e-3);
}

#[test]
fn trim_cuts_the_stroke_and_wraps_around_a_closed_contour() {
    let mut line = Path2D::new();
    line.move_to(0.0, 0.0).line_to(100.0, 0.0);
    let cut = PathTrim::new(0.25, 0.75).apply_to(&line);
    assert_eq!(cut.points(), &[(25.0, 0.0), (75.0, 0.0)]);
    assert!(PathTrim::new(0.4, 0.4).apply_to(&line).is_empty());

    // Crossing the seam of a closed square stays one continuous contour.
    let cut = PathTrim::new(0.0, 0.25)
        .with_offset(-0.125)
        .apply_to(&square(0.0, 0.0, 100.0));
    assert_eq!(cut.contours_closed().count(), 1);
    assert!((PathMeasure::new(&cut).length() - 100.0).abs() < 1e-3);
    assert_eq!(cut.points()[0], (0.0, 50.0));
    assert_eq!(*cut.points().last().unwrap(), (50.0, 0.0));
    assert!(cut.points().contains(&(0.0, 0.0)));

    let half = PathTrim::new(0.0, 0.0).interpolate(&PathTrim::new(0.0, 1.0), 0.5);
    assert!((half.end - 0.5).abs() < 1e-6);
}

#[test]
fn following_a_path_moves_and_turns_the_widget() {
    let mut l = Path2D::new();
    l.move_to(10.0, 20.0)
        .line_to(110.0, 20.0)
        .line_to(110.0, 120.0);
    let props = MotionProps::new();
    let path = MotionPath::new(&l).with_auto_rotate(true);
    let mut tween = props
        .follow_path(&path)
        .with_duration(1.0)
        .with_ease(Ease::linear());
    tween.tick(0.75);
    assert!((props.x.get() - 110.0).abs() < 1e-2, "{}", props.x.get());
    assert!((props.y.get() - 70.0).abs() < 1e-2, "{}", props.y.get());
    assert!((props.rotation.get() - std::f32::consts::FRAC_PI_2).abs() < 1e-2);
    while tween.tick(0.1) {}
    assert!((props.y.get() - 120.0).abs() < 1e-3);
    tween.revert();
    assert_eq!(
        (props.x.get(), props.y.get(), props.rotation.get()),
        (0.0, 0.0, 0.0)
    );
}

#[test]
fn square_to_circle_never_crosses_itself_and_keeps_the_corners() {
    let from = square(0.0, 0.0, 100.0);
    let to = circle(50.0, 50.0, 60.0);
    let morph = PathMorph::new(&from, &to);
    for step in 0..=40 {
        let t = step as f32 / 40.0;
        let shape = morph.at(t);
        assert!(!self_intersects(&shape), "crossed at t = {t}");
    }
    assert_eq!(morph.at(0.0), from);
    assert_eq!(morph.at(1.0), to);
    // Just after the start, the corners are still there.
    let near = morph.at(0.001);
    assert!(near
        .points()
        .iter()
        .any(|p| (p.0 - 100.0).abs() < 0.2 && (p.1 - 100.0).abs() < 0.2));
}

#[test]
fn opposite_winding_and_a_rotated_start_are_matched() {
    // The circle starts elsewhere and winds the other way.
    let from = circle(0.0, 0.0, 50.0);
    let mut to = Path2D::new();
    to.arc(0.0, 0.0, 50.0, 2.0, 2.0 - std::f32::consts::TAU)
        .close();
    let morph = PathMorph::new(&from, &to);
    let shape = morph.at(0.5);
    // Matched point to point, the middle is still the same circle.
    for p in shape.points() {
        let r = p.0.hypot(p.1);
        assert!((r - 50.0).abs() < 1.5, "r = {r}");
    }
    assert!(!self_intersects(&shape));
}

#[test]
fn an_extra_contour_grows_from_a_point() {
    let from = square(0.0, 0.0, 100.0);
    let mut to = square(0.0, 0.0, 100.0);
    to.move_to(200.0, 200.0)
        .line_to(220.0, 200.0)
        .line_to(220.0, 220.0)
        .line_to(200.0, 220.0)
        .close();
    let morph = PathMorph::new(&from, &to);
    let shape = morph.at(0.25);
    assert_eq!(shape.contours_closed().count(), 2);
    let (grown, _) = shape.contours_closed().nth(1).unwrap();
    let width = grown.iter().map(|p| p.0).fold(f32::MIN, f32::max)
        - grown.iter().map(|p| p.0).fold(f32::MAX, f32::min);
    assert!((width - 5.0).abs() < 0.5, "{width}");
}

#[test]
fn degenerate_paths_are_harmless() {
    let empty = Path2D::new();
    let measure = PathMeasure::new(&empty);
    assert_eq!(measure.length(), 0.0);
    assert_eq!(measure.point_at(0.5), [0.0, 0.0]);
    assert!(PathTrim::new(0.0, 1.0).apply_to(&empty).is_empty());
    let morph = PathMorph::new(&empty, &square(0.0, 0.0, 10.0));
    assert!(morph.at(f32::NAN).is_empty());
    assert_eq!(morph.at(1.0), square(0.0, 0.0, 10.0));
}

#[test]
fn following_a_path_with_reduced_motion_lands_at_the_end_without_travelling() {
    let mut l = Path2D::new();
    l.move_to(0.0, 0.0).line_to(100.0, 0.0);
    let props = MotionProps::new();
    let mut view = Md3Animated::new(props.clone(), Md3Text::new("x"));
    view.set_reduced_motion(true);
    let mut tween = props.follow_path(&MotionPath::new(&l)).with_duration(1.0);
    tween.tick(0.01);
    assert_eq!(props.x.get(), 100.0, "no intermediate position");
    tween.revert();
    assert_eq!(props.x.get(), 0.0);
}
