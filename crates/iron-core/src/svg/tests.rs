#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::values::{self, AspectRatio, ColorValue};
use super::*;
use crate::layout::LayoutRect;
use crate::scene::{Canvas2D, LineCap, LineJoin, Path2D, VectorItem, VectorPaint};

fn parse(s: &str) -> SvgDocument {
    match parse_svg(s, &SvgLimits::default()) {
        Ok(d) => d,
        Err(e) => panic!("parse failed: {e}\n{s}"),
    }
}

fn svg(body: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">{body}</svg>"#)
}

fn items(scene: &VectorScene) -> Vec<&VectorItem> {
    scene.draws().iter().map(|d| &d.item).collect()
}

fn bounds(p: &Path2D) -> [f32; 4] {
    p.points().iter().fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |b, &(x, y)| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
    )
}

fn near(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

fn assert_bounds(p: &Path2D, want: [f32; 4]) {
    let b = bounds(p);
    for k in 0..4 {
        assert!(near(b[k], want[k], 0.25), "bounds {b:?} want {want:?}");
    }
}

fn fills(scene: &VectorScene) -> Vec<(&Path2D, &VectorPaint)> {
    scene
        .draws()
        .iter()
        .filter_map(|d| match &d.item {
            VectorItem::Fill { path, paint } | VectorItem::FillEvenOdd { path, paint } => {
                Some((path, paint))
            }
            _ => None,
        })
        .collect()
}

fn solid(p: &VectorPaint) -> CanvasColor {
    match p {
        VectorPaint::Solid(c) => *c,
        other => panic!("not solid: {other:?}"),
    }
}

const RED: CanvasColor = CanvasColor::rgba(255, 0, 0, 255);

#[test]
fn transform_lists_compose_right_to_left() {
    let m = values::transform("translate(10,0) scale(2)").unwrap();
    assert_eq!(m.point(1.0, 1.0), [12.0, 2.0]);
    let r = values::transform("rotate(90 10 10)").unwrap();
    let p = r.point(20.0, 10.0);
    assert!(near(p[0], 10.0, 1e-4) && near(p[1], 20.0, 1e-4), "{p:?}");
    let s = values::transform("skewX(45)").unwrap();
    let p = s.point(0.0, 1.0);
    assert!(near(p[0], 1.0, 1e-5) && near(p[1], 1.0, 1e-5));
    let s = values::transform("skewY(45)").unwrap();
    let p = s.point(1.0, 0.0);
    assert!(near(p[0], 1.0, 1e-5) && near(p[1], 1.0, 1e-5));
    let m = values::transform("matrix(1 2 3 4 5 6)").unwrap();
    assert_eq!(m.point(1.0, 1.0), [9.0, 12.0]);
    let m = values::transform(" scale(2,3),translate(1)  rotate(0)").unwrap();
    assert_eq!(m.point(0.0, 0.0), [2.0, 0.0]);
    assert!(values::transform("translate(1,").is_none());
    assert!(values::transform("spin(3)").is_none());
    assert!(values::transform("scale(1e39)").is_none());
}

#[test]
fn view_box_meet_slice_none_and_alignment() {
    let vb = SvgViewBox {
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 20.0,
    };
    let par = |s: &str| values::aspect_ratio(s).unwrap();
    let vp = (0.0, 0.0, 100.0, 100.0);
    let m = values::view_box_transform(vb, AspectRatio::default(), vp);
    assert_eq!(m.0, [5.0, 0.0, 0.0, 5.0, 25.0, 0.0]);
    let m = values::view_box_transform(vb, par("xMinYMin meet"), vp);
    assert_eq!(m.0, [5.0, 0.0, 0.0, 5.0, 0.0, 0.0]);
    let m = values::view_box_transform(vb, par("xMaxYMax"), vp);
    assert_eq!(m.0, [5.0, 0.0, 0.0, 5.0, 50.0, 0.0]);
    let m = values::view_box_transform(vb, par("xMidYMid slice"), vp);
    assert_eq!(m.0, [10.0, 0.0, 0.0, 10.0, 0.0, -50.0]);
    let m = values::view_box_transform(vb, par("xMinYMax slice"), vp);
    assert_eq!(m.0, [10.0, 0.0, 0.0, 10.0, 0.0, -100.0]);
    let m = values::view_box_transform(vb, par("none"), vp);
    assert_eq!(m.0, [10.0, 0.0, 0.0, 5.0, 0.0, 0.0]);
    let shifted = SvgViewBox { x: 5.0, ..vb };
    let m = values::view_box_transform(shifted, par("xMinYMin"), (10.0, 0.0, 100.0, 100.0));
    assert_eq!(m.point(5.0, 0.0), [10.0, 0.0]);
    for a in ["Min", "Mid", "Max"] {
        for b in ["Min", "Mid", "Max"] {
            assert!(values::aspect_ratio(&format!("x{a}Y{b}")).is_some());
            assert!(values::aspect_ratio(&format!("defer x{a}Y{b} slice")).is_some());
        }
    }
    assert!(values::aspect_ratio("xMidYmid").is_none());
    assert!(values::aspect_ratio("xMidYMid cover").is_none());
    assert!(values::view_box("0 0 -1 5").is_none());
    assert!(values::view_box("0,0,10").is_none());
}

#[test]
fn colors_parse() {
    let c = |s: &str| match values::color(s) {
        Some(ColorValue::Rgba(c)) => Some(c),
        _ => None,
    };
    assert_eq!(c("red"), Some(RED));
    assert_eq!(
        c("ReBeccaPurple"),
        Some(CanvasColor::rgba(0x66, 0x33, 0x99, 255))
    );
    assert_eq!(c("#f00"), Some(RED));
    assert_eq!(c("#f008"), Some(CanvasColor::rgba(255, 0, 0, 0x88)));
    assert_eq!(c("#00ff0080"), Some(CanvasColor::rgba(0, 255, 0, 0x80)));
    assert_eq!(c("rgb(255, 0, 0)"), Some(RED));
    assert_eq!(c("rgb(100%,0%,0%)"), Some(RED));
    assert_eq!(
        c("rgba(255,0,0,0.5)"),
        Some(CanvasColor::rgba(255, 0, 0, 128))
    );
    assert_eq!(
        c("rgb(255 0 0 / 50%)"),
        Some(CanvasColor::rgba(255, 0, 0, 128))
    );
    assert_eq!(
        c("hsl(120, 100%, 50%)"),
        Some(CanvasColor::rgba(0, 255, 0, 255))
    );
    assert_eq!(
        c("hsla(240deg 100% 50% / 0.5)"),
        Some(CanvasColor::rgba(0, 0, 255, 128))
    );
    assert_eq!(c("transparent"), Some(CanvasColor::TRANSPARENT));
    assert_eq!(
        values::color("currentColor"),
        Some(ColorValue::CurrentColor)
    );
    for bad in [
        "#ff",
        "#ggg",
        "rgb(1,2)",
        "notacolor",
        "rgb(1,2,3",
        "url(#a)",
        "",
    ] {
        assert!(values::color(bad).is_none(), "{bad}");
    }
}

#[test]
fn lengths_and_units() {
    let l = |s: &str| values::length(s).map(|l| l.resolve(200.0));
    assert_eq!(l("12"), Some(12.0));
    assert_eq!(l("12px"), Some(12.0));
    assert_eq!(l("1in"), Some(96.0));
    assert_eq!(l("3pt"), Some(4.0));
    assert_eq!(l("50%"), Some(100.0));
    assert_eq!(l(" -1.5e1 "), Some(-15.0));
    assert!(l("12 px").is_none());
    assert!(l("12furlongs").is_none());
    assert!(l("abc").is_none());
}

#[test]
fn intrinsic_size_from_attributes_and_view_box() {
    let d = parse(r#"<svg width="64" height="32"/>"#);
    assert_eq!((d.width(), d.height(), d.view_box()), (64.0, 32.0, None));
    let d = parse(r#"<svg viewBox="0 0 24 12"/>"#);
    assert_eq!((d.width(), d.height()), (24.0, 12.0));
    let d = parse(r#"<svg width="48" viewBox="0 0 24 12"/>"#);
    assert_eq!((d.width(), d.height()), (48.0, 24.0));
    let d = parse(r#"<svg width="100%" height="1in"/>"#);
    assert_eq!((d.width(), d.height()), (300.0, 96.0));
    let d = parse("<svg/>");
    assert_eq!((d.width(), d.height()), (300.0, 150.0));
}

#[test]
fn presentation_attributes_inherit_and_style_wins() {
    let d = parse(&svg(
        r#"<g fill="red" stroke="blue" stroke-width="2" stroke-linecap="round"
              stroke-linejoin="bevel" stroke-miterlimit="7">
             <rect width="10" height="10"/>
             <rect width="10" height="10" fill="lime" style="fill: #00f; stroke:none !important"/>
           </g>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let it = items(&scene);
    assert_eq!(it.len(), 3, "{it:?}");
    match (it[0], it[1], it[2]) {
        (
            VectorItem::Fill { paint: f, .. },
            VectorItem::Stroke {
                style, paint: s, ..
            },
            VectorItem::Fill { paint: f2, .. },
        ) => {
            assert_eq!(solid(f), RED);
            assert_eq!(solid(s), CanvasColor::rgba(0, 0, 255, 255));
            assert_eq!(style.width, 2.0);
            assert_eq!(style.cap, LineCap::Round);
            assert_eq!(style.join, LineJoin::Bevel);
            assert_eq!(style.miter_limit, 7.0);
            assert_eq!(solid(f2), CanvasColor::rgba(0, 0, 255, 255));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn current_color_and_opacity_fold() {
    let d = parse(&svg(
        r#"<g color="lime"><rect width="5" height="5" fill="currentColor" fill-opacity="0.5"/></g>
           <rect width="5" height="5" fill="currentColor" opacity="0.5"/>"#,
    ));
    let opts = SvgRenderOptions { current_color: RED };
    let scene = d.to_scene_with(100.0, 100.0, &opts);
    let f = fills(&scene);
    assert_eq!(f.len(), 2);
    assert_eq!(solid(f[0].1), CanvasColor::rgba(0, 255, 0, 128));
    // A single-paint shape folds its opacity into the paint: no layer.
    assert_eq!(solid(f[1].1), CanvasColor::rgba(255, 0, 0, 128));
    assert!(!scene.has_effects());
}

#[test]
fn group_opacity_opens_a_layer() {
    let d = parse(&svg(
        r#"<g opacity="0.5"><rect width="5" height="5"/><rect x="2" width="5" height="5"/></g>
           <rect width="5" height="5" fill="red" stroke="blue" opacity="25%"/>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let it = items(&scene);
    let layers: Vec<f32> = it
        .iter()
        .filter_map(|i| match i {
            VectorItem::PushLayer(fx) => Some(fx.opacity),
            _ => None,
        })
        .collect();
    assert_eq!(layers, vec![0.5, 0.25]);
    let pops = it
        .iter()
        .filter(|i| matches!(i, VectorItem::PopLayer))
        .count();
    assert_eq!(pops, 2);
}

#[test]
fn display_none_and_visibility() {
    let d = parse(&svg(r#"<g display="none"><rect width="5" height="5"/></g>
           <g visibility="hidden"><rect width="5" height="5"/>
             <rect width="5" height="5" visibility="visible" fill="red"/></g>
           <rect width="5" height="5" style="display:none"/>"#));
    let scene = d.to_scene(100.0, 100.0);
    let f = fills(&scene);
    assert_eq!(f.len(), 1);
    assert_eq!(solid(f[0].1), RED);
}

#[test]
fn stroke_width_and_dashes_scale_with_the_transform() {
    let d = parse(&svg(
        r#"<g transform="scale(3)"><line x1="0" y1="1" x2="10" y2="1" stroke="black"
              stroke-width="2" stroke-dasharray="1 2 3" stroke-dashoffset="1"/></g>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let it = items(&scene);
    assert_eq!(it.len(), 1, "a line has no fill");
    let VectorItem::Stroke { style, path, .. } = it[0] else {
        panic!("{it:?}");
    };
    assert_eq!(style.width, 6.0);
    assert_eq!(style.dash, vec![3.0, 6.0, 9.0, 3.0, 6.0, 9.0]);
    assert_eq!(style.dash_offset, 3.0);
    assert_bounds(path, [0.0, 3.0, 30.0, 3.0]);
}

#[test]
fn root_view_box_fits_the_box() {
    let d = parse(r#"<svg viewBox="0 0 10 10"><rect width="10" height="10"/></svg>"#);
    let scene = d.to_scene(100.0, 50.0);
    let f = fills(&scene);
    assert_eq!(f.len(), 1);
    assert_bounds(f[0].0, [25.0, 0.0, 75.0, 50.0]);
    // Slice: scaled to cover and clipped by the box.
    let d = parse(
        r#"<svg viewBox="0 0 10 10" preserveAspectRatio="xMidYMid slice"><rect width="10" height="10"/></svg>"#,
    );
    let scene = d.to_scene(100.0, 50.0);
    let draw = &scene.draws()[0];
    let VectorItem::Fill { path, .. } = &draw.item else {
        panic!();
    };
    assert_bounds(path, [0.0, -25.0, 100.0, 75.0]);
    assert_eq!(draw.clip, Some(LayoutRect::new(0.0, 0.0, 100.0, 50.0)));
    // Absolute width/height without viewBox act as one.
    let d = parse(r#"<svg width="10" height="10"><rect width="10" height="10"/></svg>"#);
    let f_scene = d.to_scene(20.0, 20.0);
    assert_bounds(fills(&f_scene)[0].0, [0.0, 0.0, 20.0, 20.0]);
    // Percentages resolve against the viewport.
    let d = parse(r#"<svg><rect width="50%" height="25%"/></svg>"#);
    let p_scene = d.to_scene(200.0, 80.0);
    assert_bounds(fills(&p_scene)[0].0, [0.0, 0.0, 100.0, 20.0]);
}

#[test]
fn render_into_applies_the_transform() {
    let d = parse(r#"<svg viewBox="0 0 10 10"><rect width="10" height="10"/></svg>"#);
    let mut scene = VectorScene::new(100.0, 100.0);
    d.render_into(
        &mut scene,
        crate::scene::Affine2::translation(5.0, 6.0),
        10.0,
        10.0,
        &SvgRenderOptions::default(),
    );
    assert_bounds(fills(&scene)[0].0, [5.0, 6.0, 15.0, 16.0]);
}

#[test]
fn nested_svg_establishes_a_clipped_viewport() {
    let d = parse(&svg(
        r#"<svg x="10" y="10" width="20" height="20" viewBox="0 0 2 2">
             <rect width="4" height="1"/></svg>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let draw = &scene.draws()[0];
    let VectorItem::Fill { path, .. } = &draw.item else {
        panic!();
    };
    assert_bounds(path, [10.0, 10.0, 50.0, 20.0]);
    assert_eq!(draw.clip, Some(LayoutRect::new(10.0, 10.0, 20.0, 20.0)));
    // A rotated viewport clips with a path.
    let d = parse(&svg(
        r#"<g transform="rotate(30)"><svg width="20" height="20"><rect width="40" height="5"/></svg></g>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let it = items(&scene);
    assert!(matches!(it[0], VectorItem::PushClip { .. }), "{it:?}");
    assert!(matches!(it[it.len() - 1], VectorItem::PopClip));
}

#[test]
fn basic_shapes_geometry() {
    let d = parse(&svg(r#"<rect x="1" y="2" width="10" height="20" rx="3"/>
           <circle cx="50" cy="50" r="10"/>
           <ellipse cx="20" cy="30" rx="5" ry="8"/>
           <polygon points="0,0 10,0 10,10"/>
           <polyline points="0 0 5 5 10 0 7" fill="none" stroke="red"/>
           <path d="M10 10 Q 20 0 30 10 Z"/>
           <rect width="0" height="5"/><circle r="-1"/>"#));
    let scene = d.to_scene(100.0, 100.0);
    let f = fills(&scene);
    assert_eq!(f.len(), 5);
    assert_bounds(f[0].0, [1.0, 2.0, 11.0, 22.0]);
    assert_bounds(f[1].0, [40.0, 40.0, 60.0, 60.0]);
    assert_bounds(f[2].0, [15.0, 22.0, 25.0, 38.0]);
    assert_bounds(f[3].0, [0.0, 0.0, 10.0, 10.0]);
    assert_bounds(f[4].0, [10.0, 5.0, 30.0, 10.0]);
    let strokes = scene
        .draws()
        .iter()
        .filter(|d| matches!(d.item, VectorItem::Stroke { .. }))
        .count();
    assert_eq!(strokes, 1);
}

fn linear(p: &VectorPaint) -> ((f32, f32), (f32, f32), usize) {
    match p {
        VectorPaint::Linear { from, to, stops } => (*from, *to, stops.len()),
        other => panic!("not linear: {other:?}"),
    }
}

#[test]
fn linear_gradient_object_bounding_box() {
    let d = parse(&svg(
        r#"<defs><linearGradient id="g"><stop offset="0" stop-color="red"/>
             <stop offset="100%" stop-color="blue"/></linearGradient></defs>
           <rect x="10" y="20" width="100" height="50" fill="url(#g)"/>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let (from, to, n) = linear(fills(&scene)[0].1);
    assert_eq!((from, to, n), ((10.0, 20.0), (110.0, 20.0), 2));
}

#[test]
fn linear_gradient_under_skew_and_non_uniform_scale_is_exact() {
    for (units, gt, geo) in [
        (
            "objectBoundingBox",
            "rotate(30) translate(0.1 0)",
            r#"x="10" y="20" width="100" height="50""#,
        ),
        (
            "userSpaceOnUse",
            "skewX(30) scale(1 2)",
            r#"x="0" y="0" width="80" height="40" transform="scale(2 0.5) skewY(10)""#,
        ),
    ] {
        let d = parse(&svg(&format!(
            r#"<linearGradient id="g" gradientUnits="{units}" gradientTransform="{gt}"
                 x1="0.1" y1="0.2" x2="0.7" y2="0.4">
                 <stop offset="0" stop-color="red"/><stop offset="1" stop-color="blue"/>
               </linearGradient>
               <rect {geo} fill="url(#g)"/>"#
        )));
        let scene = d.to_scene(100.0, 100.0);
        let paint = fills(&scene)[0].1;
        // Independent reference: t = (M⁻¹p − p1)·d / |d|².
        let gt = values::transform(gt).unwrap();
        let unit = if units == "objectBoundingBox" {
            crate::scene::Affine2([100.0, 0.0, 0.0, 50.0, 10.0, 20.0])
        } else {
            crate::scene::Affine2::IDENTITY
        };
        let ctm = if units == "objectBoundingBox" {
            crate::scene::Affine2::IDENTITY
        } else {
            values::transform("scale(2 0.5) skewY(10)").unwrap()
        };
        let m = gt.then(unit).then(ctm);
        let inv = m.inverse().unwrap();
        let (p1, p2) = ((0.1f32, 0.2f32), (0.7f32, 0.4f32));
        let (dx, dy) = (p2.0 - p1.0, p2.1 - p1.1);
        for (x, y) in [(15.0, 25.0), (60.0, 40.0), (100.0, 65.0), (33.0, 21.0)] {
            let q = inv.point(x, y);
            let want = ((q[0] - p1.0) * dx + (q[1] - p1.1) * dy) / (dx * dx + dy * dy);
            let got = paint.gradient_t(x, y);
            assert!(
                near(got, want, 1e-3),
                "{units}: t({x},{y}) = {got}, want {want}"
            );
        }
    }
}

#[test]
fn user_space_gradient_percentages_and_radial() {
    let d = parse(&svg(
        r#"<linearGradient id="l" gradientUnits="userSpaceOnUse" x1="0" x2="50%">
             <stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient>
           <radialGradient id="r" cx="0.5" cy="0.5" r="0.5" fx="0.2">
             <stop stop-color="red"/><stop offset="1" stop-color="blue"/></radialGradient>
           <rect width="10" height="10" fill="url(#l)"/>
           <rect x="20" y="20" width="40" height="40" fill="url(#r)" transform="translate(5 0)"/>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let f = fills(&scene);
    let (from, to, _) = linear(f[0].1);
    assert_eq!((from, to), ((0.0, 0.0), (50.0, 0.0)));
    match f[1].1 {
        VectorPaint::Radial { center, radius, .. } => {
            assert!(
                near(center.0, 45.0, 1e-3) && near(center.1, 40.0, 1e-3),
                "{center:?}"
            );
            assert!(near(*radius, 20.0, 1e-3), "{radius}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn gradient_href_inheritance_and_stops() {
    let d = parse(&svg(
        r##"<linearGradient id="base" gradientUnits="userSpaceOnUse" x2="10">
             <stop offset="-1" stop-color="red"/>
             <stop offset="50%" style="stop-color: blue; stop-opacity: 0.5"/>
             <stop offset="0.2" stop-color="lime"/>
           </linearGradient>
           <linearGradient id="child" xlink:href="#base" y2="10"/>
           <rect width="10" height="10" fill="url(#child)"/>
           <rect width="10" height="10" fill="url(#missing) green"/>
           <rect width="10" height="10" fill="url(#missing)"/>"##,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let f = fills(&scene);
    assert_eq!(f.len(), 2, "url(#missing) without fallback paints nothing");
    let VectorPaint::Linear { from, to, stops } = f[0].1 else {
        panic!();
    };
    assert!(
        near(from.0, 0.0, 1e-4) && near(from.1, 0.0, 1e-4),
        "{from:?}"
    );
    assert!(near(to.0, 10.0, 1e-4) && near(to.1, 10.0, 1e-4), "{to:?}");
    let offsets: Vec<f32> = stops.iter().map(|s| s.offset).collect();
    assert_eq!(offsets, vec![0.0, 0.5, 0.5]);
    assert_eq!(stops[1].color, CanvasColor::rgba(0, 0, 255, 128));
    assert_eq!(solid(f[1].1), CanvasColor::rgba(0, 128, 0, 255));
}

#[test]
fn spread_repeat_and_reflect_are_emulated() {
    for (method, expect_same) in [("repeat", true), ("reflect", false)] {
        let d = parse(&svg(&format!(
            r#"<linearGradient id="g" x2="0.25" spreadMethod="{method}">
                 <stop stop-color="black"/><stop offset="1" stop-color="white"/></linearGradient>
               <rect width="100" height="10" fill="url(#g)"/>"#
        )));
        let scene = d.to_scene(100.0, 100.0);
        let paint = fills(&scene)[0].1;
        let a = paint.color_at(5.0, 5.0)[0];
        let b = paint.color_at(30.0, 5.0)[0];
        let c = paint.color_at(45.0, 5.0)[0];
        assert!(a < 70.0, "{method}: {a}");
        if expect_same {
            assert!(near(a, b, 3.0), "{method}: {a} vs {b}");
        } else {
            // Reflected period: 30 mirrors 20.
            assert!(
                near(b, paint.color_at(20.0, 5.0)[0], 3.0) && b > 150.0,
                "{b}"
            );
        }
        assert!(c > 150.0 || !expect_same, "{method}: {c}");
    }
    // Too many periods for MAX_STOPS: falls back to pad.
    let d = parse(&svg(
        r#"<linearGradient id="g" x2="0.01" spreadMethod="repeat">
             <stop stop-color="black"/><stop offset="1" stop-color="white"/></linearGradient>
           <rect width="100" height="10" fill="url(#g)"/>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    assert_eq!(linear(fills(&scene)[0].1).2, 2);
}

#[test]
fn many_stops_are_resampled() {
    let stops: String = (0..20)
        .map(|i| format!(r#"<stop offset="{}" stop-color="red"/>"#, i as f32 / 19.0))
        .collect();
    let d = parse(&svg(&format!(
        r#"<linearGradient id="g">{stops}</linearGradient><rect width="9" height="9" fill="url(#g)"/>"#
    )));
    let scene = d.to_scene(100.0, 100.0);
    let VectorPaint::Linear { stops, .. } = fills(&scene)[0].1 else {
        panic!();
    };
    assert_eq!(stops.len(), crate::scene::vector::MAX_STOPS);
    assert_eq!(stops[0].offset, 0.0);
    assert_eq!(stops[stops.len() - 1].offset, 1.0);
}

#[test]
fn use_and_symbol_instantiate_with_inheritance() {
    let d = parse(&svg(r##"<defs><rect id="r" width="10" height="10"/>
             <symbol id="s" viewBox="0 0 1 1"><rect width="1" height="1" fill="blue"/></symbol></defs>
           <use href="#r" x="5" y="7" fill="lime"/>
           <use xlink:href="#s" x="10" y="10" width="20" height="20"/>
           <use href="other.svg#r"/><use href="http://example.com/a.svg#r"/>"##));
    let scene = d.to_scene(100.0, 100.0);
    let f = fills(&scene);
    assert_eq!(
        f.len(),
        2,
        "defs and symbol are not drawn directly; external href ignored"
    );
    assert_bounds(f[0].0, [5.0, 7.0, 15.0, 17.0]);
    assert_eq!(solid(f[0].1), CanvasColor::rgba(0, 255, 0, 255));
    assert_bounds(f[1].0, [10.0, 10.0, 30.0, 30.0]);
    assert_eq!(
        scene.draws()[1].clip,
        Some(LayoutRect::new(10.0, 10.0, 20.0, 20.0))
    );
}

#[test]
fn clip_path_user_space_and_bounding_box() {
    let d = parse(&svg(
        r##"<clipPath id="c" clip-rule="evenodd"><rect width="5" height="5"/></clipPath>
           <clipPath id="b" clipPathUnits="objectBoundingBox"><rect width="0.5" height="1"/></clipPath>
           <clipPath id="u"><use href="#shape" x="1"/><circle r="2" clip-rule="nonzero"/></clipPath>
           <rect id="shape" width="10" height="10" clip-path="url(#c)"/>
           <g clip-path="url(#b)"><rect x="20" width="40" height="10"/></g>
           <rect width="3" height="3" clip-path="url(#u)"/>
           <rect width="3" height="3" clip-path="url(#nothing)"/>
           <clipPath id="empty"/><rect width="3" height="3" clip-path="url(#empty)"/>"##,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let it = items(&scene);
    let clips: Vec<(&Path2D, bool)> = it
        .iter()
        .filter_map(|i| match i {
            VectorItem::PushClip { path, even_odd } => Some((path, *even_odd)),
            _ => None,
        })
        .collect();
    assert_eq!(clips.len(), 3, "{it:?}");
    assert!(clips[0].1, "single evenodd child keeps evenodd");
    assert_bounds(clips[0].0, [0.0, 0.0, 5.0, 5.0]);
    assert_bounds(clips[1].0, [20.0, 0.0, 40.0, 10.0]);
    assert!(!clips[2].1);
    assert_bounds(clips[2].0, [-2.0, -2.0, 11.0, 10.0]);
    let pops = it
        .iter()
        .filter(|i| matches!(i, VectorItem::PopClip))
        .count();
    assert_eq!(pops, 3);
    // The invalid reference draws unclipped, the empty clip draws nothing.
    assert_eq!(fills(&scene).len(), 4);
}

#[test]
fn unsupported_content_is_ignored() {
    let d = parse(&svg(
        r#"<script>alert(1)</script><foreignObject><div xmlns="x"><rect width="9" height="9"/></div></foreignObject>
           <image href="http://example.com/x.png" width="9" height="9"/>
           <text x="1" y="1">hi</text><mask id="m"><rect width="9" height="9"/></mask>
           <pattern id="p"><rect width="9" height="9"/></pattern>
           <style>rect { fill: red }</style>
           <rect width="9" height="9" onclick="evil()" mask="url(#m)" filter="url(#f)" fill="url(#p) blue"/>
           <unknown><rect width="9" height="9"/></unknown>
           <svg:rect width="9" height="9" fill="red"/><a href="https://x"><rect width="1" height="1"/></a>"#,
    ));
    let scene = d.to_scene(100.0, 100.0);
    let f = fills(&scene);
    assert_eq!(f.len(), 3, "{:?}", items(&scene));
    assert_eq!(solid(f[0].1), CanvasColor::rgba(0, 0, 255, 255));
    assert_eq!(solid(f[1].1), RED);
}

#[test]
fn xml_features_and_errors() {
    let d = parse(
        "\u{feff}<?xml version=\"1.0\"?><!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\">\
         <!-- c --><svg><![CDATA[ <rect/> ]]><rect width='1' height=\"1\" fill=\"&#x72;e&#100;\" id=\"a&amp;b\"/></svg>",
    );
    assert_eq!(fills(&d.to_scene(10.0, 10.0)).len(), 1);
    assert!(d.ids.contains_key("a&b"));
    let err = |s: &str| parse_svg(s, &SvgLimits::default()).err();
    assert_eq!(
        err(r#"<!DOCTYPE svg [<!ENTITY lol "lol">]><svg/>"#),
        Some(SvgError::EntityDeclaration)
    );
    assert_eq!(err("<html/>"), Some(SvgError::NotSvg));
    assert_eq!(err(""), Some(SvgError::NotSvg));
    for bad in [
        "<svg>",
        "<svg></g>",
        "<svg><g></svg>",
        "<svg a=1/>",
        "<svg a='1/>",
        r#"<svg fill="&lol;"/>"#,
        r#"<svg fill="&#0;"/>"#,
        "<svg/><svg/>",
        "<svg><!-- x </svg>",
        r#"<svg a="1"b="2"/>"#,
        "<svg></svg >x</svg>",
    ] {
        assert!(
            matches!(err(bad), Some(SvgError::Xml { .. })),
            "{bad}: {:?}",
            err(bad)
        );
    }
    let bytes = parse_svg_bytes(b"\xef\xbb\xbf<svg/>", &SvgLimits::default());
    assert!(bytes.is_ok());
    assert_eq!(
        parse_svg_bytes(b"<svg>\xff</svg>", &SvgLimits::default()).err(),
        Some(SvgError::InvalidUtf8 { valid_up_to: 5 })
    );
    assert!(SvgError::NotSvg.to_string().contains("svg"));
}

#[test]
fn limits_are_enforced() {
    let small = SvgLimits {
        max_input_bytes: 10,
        ..SvgLimits::default()
    };
    assert!(matches!(
        parse_svg("<svg>      </svg>", &small),
        Err(SvgError::InputTooLarge { len: 17, max: 10 })
    ));
    assert!(matches!(
        parse_svg_bytes(b"<svg>      </svg>", &small),
        Err(SvgError::InputTooLarge { .. })
    ));
    let few = SvgLimits {
        max_elements: 3,
        ..SvgLimits::default()
    };
    assert_eq!(
        parse_svg("<svg><g/><g/><x/></svg>", &few).err(),
        Some(SvgError::TooManyElements { max: 3 })
    );
    let deep = "<svg>".to_owned() + &"<g>".repeat(70) + &"</g>".repeat(70) + "</svg>";
    assert_eq!(
        parse_svg(&deep, &SvgLimits::default()).err(),
        Some(SvgError::TooDeep { max: 64 })
    );
    let segs = SvgLimits {
        max_path_segments: 10,
        ..SvgLimits::default()
    };
    assert_eq!(
        parse_svg(
            &svg(&format!(r#"<path d="M0 0{}"/>"#, " L1 1".repeat(20))),
            &segs
        )
        .err(),
        Some(SvgError::TooManyPathSegments { max: 10 })
    );
    // Through `use`: 3 paths of 5 segments become 15.
    let doc = svg(r##"<path id="p" d="M0 0 1 1 2 2 3 3 4 4"/><use href="#p"/><use href="#p"/>"##);
    assert_eq!(
        parse_svg(&doc, &segs).err(),
        Some(SvgError::TooManyPathSegments { max: 10 })
    );
}

#[test]
fn billion_laughs_with_nested_use_is_rejected() {
    let mut body = String::from(r#"<rect id="l0" width="1" height="1"/>"#);
    for i in 1..=9 {
        body.push_str(&format!(r#"<g id="l{i}">"#));
        for _ in 0..10 {
            body.push_str(&format!(r##"<use href="#l{}"/>"##, i - 1));
        }
        body.push_str("</g>");
    }
    let generous = SvgLimits {
        max_use_depth: 100,
        ..SvgLimits::default()
    };
    assert_eq!(
        parse_svg(&svg(&body), &generous).err(),
        Some(SvgError::TooManyExpandedElements { max: 200_000 })
    );
    assert!(matches!(
        parse_svg(&svg(&body), &SvgLimits::default()),
        Err(SvgError::UseTooDeep { .. } | SvgError::TooManyExpandedElements { .. })
    ));
    // A long chain of uses deeper than the limit.
    let mut chain = String::from(r#"<rect id="u0" width="1" height="1"/>"#);
    for i in 1..=20 {
        chain.push_str(&format!(r##"<use id="u{i}" href="#u{}"/>"##, i - 1));
    }
    assert_eq!(
        parse_svg(&svg(&chain), &SvgLimits::default()).err(),
        Some(SvgError::UseTooDeep { max: 8 })
    );
}

#[test]
fn reference_cycles_are_rejected() {
    let cycle = |s: &str| {
        matches!(
            parse_svg(&svg(s), &SvgLimits::default()),
            Err(SvgError::ReferenceCycle { .. })
        )
    };
    assert!(cycle(r##"<use id="a" href="#a"/>"##));
    assert!(cycle(r##"<g id="g"><use href="#g"/></g>"##));
    assert!(cycle(r##"<use id="a" href="#b"/><use id="b" href="#a"/>"##));
    assert!(cycle(
        r##"<linearGradient id="a" href="#b"/><linearGradient id="b" href="#c"/>
            <radialGradient id="c" href="#a"/>"##
    ));
    assert!(cycle(r##"<linearGradient id="a" href="#a"/>"##));
    // Acyclic sharing is fine.
    assert!(!cycle(
        r##"<rect id="r" width="1" height="1"/><g id="g"><use href="#r"/><use href="#r"/></g>
            <use href="#g"/><linearGradient id="a"/><linearGradient id="b" href="#a"/>
            <linearGradient id="c" href="#a"/>"##
    ));
}

#[test]
fn render_budget_truncates_without_panicking() {
    let tiny = SvgLimits {
        max_render_points: 20,
        ..SvgLimits::default()
    };
    let doc = parse_svg(
        &svg(r#"<rect width="5" height="5"/><circle cx="50" cy="50" r="40"/>"#),
        &tiny,
    )
    .unwrap();
    let scene = doc.to_scene(1.0e6, 1.0e6);
    assert_eq!(
        fills(&scene).len(),
        1,
        "the circle exceeds the point budget"
    );
    for (w, h) in [
        (0.0, 10.0),
        (f32::NAN, 1.0),
        (f32::INFINITY, 5.0),
        (-3.0, 4.0),
    ] {
        assert!(doc.to_scene(w, h).is_empty());
    }
}

#[test]
fn deep_nesting_with_use_renders_without_overflow() {
    let mut body = String::from(r#"<g id="d0">"#);
    body.push_str(&"<g>".repeat(50));
    body.push_str(r#"<rect width="1" height="1"/>"#);
    body.push_str(&"</g>".repeat(50));
    body.push_str("</g>");
    for i in 1..=8 {
        body.push_str(&format!(
            r##"<g id="d{i}">{}<use href="#d{}"/>{}</g>"##,
            "<g>".repeat(5),
            i - 1,
            "</g>".repeat(5)
        ));
    }
    let doc = parse(&svg(&body));
    let scene = doc.to_scene(100.0, 100.0);
    assert!(!fills(&scene).is_empty());
}

/// Tiny deterministic generator for the robustness test.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

#[test]
fn malformed_input_never_panics() {
    let sample = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" preserveAspectRatio="xMaxYMin slice">
  <defs><linearGradient id="g" x1="0" x2="1" spreadMethod="reflect" gradientTransform="rotate(20)">
    <stop offset="0" stop-color="#f00"/><stop offset=".5" stop-color="rgb(0,0,255)"/></linearGradient>
  <radialGradient id="r" href="#g" r="40%"/><clipPath id="c"><circle cx="10" cy="10" r="8"/></clipPath>
  <symbol id="s" viewBox="0 0 2 2"><path d="M0 0h2v2z"/></symbol></defs>
  <g opacity=".5" clip-path="url(#c)" transform="skewX(10) translate(1 1)">
    <rect x="1" y="1" width="10" height="5" rx="2" fill="url(#g)" stroke="url(#r)" stroke-dasharray="1,2"/>
    <use href="#s" x="2" width="4" height="4"/><polygon points="0 0 5 5 0 5"/>
    <path d="M1 1 A5 3 30 1 1 9 9 C 1 2 3 4 5 6 S 7 8 9 9 T 2 2 Q 3 3 4 4 z m 2 2 l 1 1"/>
  </g>
</svg>"##;
    let limits = SvgLimits::default();
    let render = |s: &str| {
        if let Ok(d) = parse_svg(s, &limits) {
            let _ = d.to_scene(64.0, 48.0);
        }
    };
    render(sample);
    assert!(!parse(sample).to_scene(64.0, 48.0).is_empty());
    // Every truncation.
    for end in 0..sample.len() {
        if let Some(prefix) = sample.get(..end) {
            render(prefix);
        }
    }
    // Byte mutations and random token soup.
    let bytes = sample.as_bytes();
    let alphabet: &[&str] = &[
        "<",
        ">",
        "/",
        "=",
        "\"",
        "'",
        "&",
        ";",
        "#",
        "svg",
        "g",
        "use",
        "href",
        "#a",
        "id",
        "a",
        "rect",
        "width",
        "1",
        "-1e39",
        "NaN",
        "%",
        "url(",
        ")",
        " ",
        "<!--",
        "-->",
        "<![CDATA[",
        "]]>",
        "<!DOCTYPE",
        "[",
        "]",
        "clipPath",
        "clip-path",
        "linearGradient",
        "stop",
        "transform",
        "rotate(",
        "matrix(",
        "viewBox",
        "0 0 0 0",
        "1e30",
        "&#x110000;",
        "&amp;",
        "\u{e9}",
        "path",
        "d",
        "M",
        "A",
        "z",
    ];
    let mut rng = Lcg(0x5eed);
    for _ in 0..3000 {
        let mut m = bytes.to_vec();
        for _ in 0..1 + rng.next() % 6 {
            let at = (rng.next() as usize) % m.len();
            let b = alphabet[(rng.next() as usize) % alphabet.len()];
            if let Some(slot) = m.get_mut(at) {
                *slot = b.as_bytes()[0];
            }
        }
        if let Ok(s) = std::str::from_utf8(&m) {
            render(s);
        }
        let _ = parse_svg_bytes(&m, &limits).map(|d| d.to_scene(10.0, 10.0));
        let n = 1 + rng.next() % 60;
        let soup: String = (0..n)
            .map(|_| alphabet[(rng.next() as usize) % alphabet.len()])
            .collect();
        render(&soup);
        render(&format!("<svg>{soup}</svg>"));
        render(&format!(
            r#"<svg><rect width="5" height="5" {soup}/></svg>"#
        ));
    }
}

#[test]
fn cpu_replay_draws_the_expected_pixels() {
    let d = parse(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">
          <defs>
            <linearGradient id="g" x1="0" x2="1">
              <stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#fff"/>
            </linearGradient>
            <clipPath id="c"><rect x="20" y="20" width="10" height="20"/></clipPath>
          </defs>
          <rect x="0" y="0" width="20" height="20" fill="red"/>
          <circle cx="30" cy="10" r="8" fill="blue"/>
          <rect x="0" y="20" width="20" height="20" fill="url(#g)"/>
          <rect x="20" y="20" width="20" height="20" fill="lime" clip-path="url(#c)"/>
        </svg>"##,
    );
    let scene = d.to_scene(40.0, 40.0);
    let mut canvas = Canvas2D::new(40.0, 40.0, 1.0);
    canvas.replay(&scene);
    let px = |x, y| canvas.pixel(x, y).unwrap();
    assert_eq!(px(10, 10), [255, 0, 0, 255]);
    assert_eq!(px(30, 10), [0, 0, 255, 255]);
    assert_eq!(px(39, 0)[3], 0, "outside the circle");
    let dark = px(1, 30);
    let light = px(18, 30);
    assert!(dark[0] < 40 && light[0] > 210, "{dark:?} {light:?}");
    assert_eq!(px(25, 30), [0, 255, 0, 255]);
    assert_eq!(px(35, 30)[3], 0, "clipped away");
}

/// One shape over the point budget is skipped alone;
/// the small shapes after it still render.
#[test]
fn a_shape_over_the_point_budget_does_not_blank_the_rest() {
    let tiny = SvgLimits {
        max_render_points: 20,
        ..SvgLimits::default()
    };
    let doc = parse_svg(
        &svg(r#"<circle cx="50" cy="50" r="40"/><rect width="5" height="5"/>"#),
        &tiny,
    )
    .unwrap();
    assert_eq!(
        fills(&doc.to_scene(1.0e6, 1.0e6)).len(),
        1,
        "the rect after it"
    );
}

/// Every clipped element rebuilt its clip, so N
/// elements sharing a clip of M shapes cost N × M (46 s for 20 000 × 20 000
/// in release). The clip work is charged to the element budget now: the
/// render stops early instead of hanging, and drops what is over budget.
#[test]
fn many_elements_sharing_a_big_clip_do_not_hang() {
    let shapes = 8_000;
    let mut body = String::from(r#"<clipPath id="c">"#);
    for i in 0..shapes {
        body.push_str(&format!(r#"<rect x="{i}" width="1" height="1"/>"#));
    }
    body.push_str("</clipPath>");
    for _ in 0..shapes {
        body.push_str(r#"<rect clip-path="url(#c)" width="10" height="10"/>"#);
    }
    let doc = parse_svg(&svg(&body), &SvgLimits::default()).unwrap();
    let started = crate::time::Instant::now();
    let scene = doc.to_scene(100.0, 100.0);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
    assert!(
        fills(&scene).len() < shapes,
        "clips over budget are dropped"
    );
}
