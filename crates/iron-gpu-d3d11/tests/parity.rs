//! The same paint commands drawn by the wgpu ordered renderer and
//! by this one, compared pixel by pixel.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Test code: an out-of-range index fails the test.
#![allow(clippy::indexing_slicing)]

use std::sync::Arc;

use iron_engine_core::core::widget::{TextDrawCommand, TextEffects};
use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::box_style::{BoxFilter, BoxMask, GroupEffects};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::material::{
    GlassOptics, MaterialEdge, MaterialRamp, MaterialShape, MaterialStyle, MaterialUnion,
};
use iron_engine_core::scene::paint::{PaintCommand, TextureFilter};
use iron_engine_core::scene::texture::TextureHandle;
use iron_engine_core::scene::transform::{Affine2, Tilt, TransformClip};
use iron_engine_core::scene::vector::{
    GradientStop, LineCap, LineJoin, PointInstance, PointShape, RectInstance, SegmentInstance,
    StrokeStyle, VectorDraw, VectorItem, VectorPaint, VectorScene,
};
use iron_engine_core::scene::{
    BlendMode, BoxShadow, BoxStyle, CanvasColor, EffectShader, MeshGradient, Path2D, ShaderEffect,
};
use md3_design::color::Argb;
use md3_design::tokens::CornerRadius4;

use iron_gpu_d3d11::{Content, Frame, Gpu, Layer, Stats};

mod support;
use support::{difference, Direct, Reference};

const SIZE: [u32; 2] = [480, 360];
const CLEAR: [f32; 4] = [0.9, 0.88, 0.95, 1.0];

fn d3d11_pixels(commands: &[PaintCommand], scale: f32, composed: bool) -> (Vec<u8>, Stats) {
    Direct::new(SIZE).draw(&Frame {
        content: Content::Commands(commands),
        clear: CLEAR,
        scale,
        composed,
    })
}

/// Both renderers draw `commands` over `backdrop()` alike, at scales 1 and
/// 1.5, and the commands really change the picture. The counts are those of
/// scale 1, where everything is on the screen.
fn same(name: &str, commands: Vec<PaintCommand>) -> Stats {
    let nothing = vec![backdrop()];
    let mut scene = nothing.clone();
    scene.extend(commands);
    let [at_one, _] = [1.0, 1.5].map(|scale| {
        let expected = Reference::new(SIZE).draw(&scene, CLEAR, scale);
        let (pixels, stats) = d3d11_pixels(&scene, scale, true);
        let (largest, off) = difference(&expected, &pixels);
        let (_, changed) = difference(&pixels, &d3d11_pixels(&nothing, scale, true).0);
        println!("{name} @{scale}: largest {largest}, off {off}, changed {changed}, {stats:?}");
        assert!(changed > 1500, "{name}: only {changed} pixels changed");
        assert!(
            largest <= 2,
            "{name} @{scale}: {off} pixels differ, up to {largest}"
        );
        assert_eq!(stats.skipped, 0);
        stats
    });
    at_one
}

fn quad(rect: [f32; 4], color: [f32; 4], radius: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: rect,
        corner_radii: [radius; 4],
        bg_color: color,
        ..Default::default()
    }
}

fn label(text: &str, x: f32, y: f32, size: u32) -> TextDrawCommand {
    TextDrawCommand {
        text: text.into(),
        x,
        baseline_y: y,
        size_pt: size,
        color: [0.05, 0.05, 0.1, 1.0],
        clip_bounds: [-1e4, -1e4, 2e4, 2e4],
        icon_path: None,
        owned_icon_path: None,
        material_symbol: None,
        weight: 0,
        effects: TextEffects::NONE,
    }
}

/// Stripes and text, so that blurs, lenses and blends have detail to show.
fn backdrop() -> PaintCommand {
    let colors = [
        [0.9, 0.1, 0.1, 1.0],
        [0.1, 0.6, 0.2, 1.0],
        [0.1, 0.2, 0.9, 1.0],
        [0.95, 0.7, 0.05, 1.0],
    ];
    PaintCommand::Paint {
        primitives: (0..12)
            .map(|i| {
                let x = i as f32 * 40.0 + 4.0;
                quad([x, 10.0, 22.0, 340.0], colors[i % 4], 6.0)
            })
            .collect(),
        text: vec![label("Backdrop text 0123", 20.0, 120.0, 24)],
    }
}

/// A card with shadow, border and text.
fn card() -> PaintCommand {
    let mut shape = quad([60.0, 50.0, 180.0, 110.0], [0.95, 0.95, 1.0, 1.0], 18.0);
    shape.border_color = [0.1, 0.3, 0.7, 1.0];
    shape.notch_data = [0.0, 0.0, 3.0, 0.0];
    shape.shadow_data = [4.0, 10.0, 1.0, 0.4];
    PaintCommand::Paint {
        primitives: vec![shape],
        text: vec![
            label("Transformed", 78.0, 100.0, 22),
            label("ação, fi, 42", 78.0, 135.0, 14),
        ],
    }
}

const ALL: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 480.0,
    height: 360.0,
};

fn rotated(degrees: f32, scale: f32, x: f32, y: f32) -> Affine2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Affine2([cos * scale, sin * scale, -sin * scale, cos * scale, x, y])
}

fn transform(matrix: Affine2, opacity: f32, commands: Vec<PaintCommand>) -> PaintCommand {
    PaintCommand::Transform {
        matrix,
        clip: ALL,
        opacity,
        commands,
    }
}

#[test]
fn transforms_and_clips() {
    let PaintCommand::Paint { primitives, text } = card() else {
        panic!("a card is plain paint")
    };
    let inner = PaintCommand::ScopedPaint {
        matrix: rotated(-8.0, 0.8, 40.0, 150.0),
        clips: vec![TransformClip {
            rect: LayoutRect::new(70.0, 160.0, 150.0, 100.0),
            transform: rotated(5.0, 1.0, 0.0, 0.0),
        }],
        primitives,
        text,
    };
    let stats = same(
        "transforms",
        vec![
            transform(rotated(17.0, 1.2, 90.0, -10.0), 1.0, vec![card()]),
            inner,
        ],
    );
    assert!(stats.glyphs > 30);
}

#[test]
fn outlined_and_gradient_text() {
    use iron_engine_core::scene::box_style::Gradient;
    use iron_engine_core::text::effects::{TextInk, TextStroke};
    use md3_design::color::Argb;
    let stops = [
        (0.0, Argb::from_rgb(255, 80, 0)),
        (0.5, Argb::from_rgb(200, 0, 160)),
        (1.0, Argb::from_rgb(0, 90, 255)),
    ];
    let line = |y: f32, gradient: Gradient| {
        label("Iron 2026", 12.0, y, 32).with_ink(TextInk {
            stroke: Some(TextStroke::new(2.0, [1.0, 1.0, 1.0, 1.0])),
            gradient: Some(gradient.into()),
            area: [0.0, -32.0, 150.0, 40.0],
        })
    };
    let text = vec![
        line(40.0, Gradient::linear(90.0, stops)),
        line(84.0, Gradient::linear(180.0, stops)),
        line(128.0, Gradient::linear(30.0, stops)),
        line(172.0, Gradient::conic(0.0, stops)),
    ];
    same(
        "text ink",
        vec![
            backdrop(),
            PaintCommand::Paint {
                primitives: Vec::new(),
                text,
            },
        ],
    );
}

#[test]
fn nested_opacity() {
    let inner = transform(rotated(20.0, 0.7, 120.0, 60.0), 0.5, vec![card()]);
    let stats = same(
        "opacity",
        vec![
            transform(Affine2::IDENTITY, 0.6, vec![card(), inner]),
            transform(rotated(0.0, 1.0, 200.0, 170.0), 0.3, vec![card()]),
        ],
    );
    assert_eq!(stats.groups, 3);
}

fn color(r: u8, g: u8, b: u8, a: u8) -> CanvasColor {
    CanvasColor::rgba(r, g, b, a)
}

fn stops() -> Vec<GradientStop> {
    vec![
        GradientStop::new(0.0, color(255, 40, 40, 255)),
        GradientStop::new(0.5, color(250, 230, 40, 200)),
        GradientStop::new(1.0, color(30, 60, 240, 255)),
    ]
}

fn star(cx: f32, cy: f32, r: f32) -> Path2D {
    let mut path = Path2D::new();
    for i in 0..5 {
        let (sin, cos) = (i as f32 * 144.0f32).to_radians().sin_cos();
        let (x, y) = (cx + r * sin, cy - r * cos);
        if i == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
    path.close();
    path
}

fn vectors() -> VectorScene {
    let mut scene = VectorScene::new(400.0, 300.0);
    let mut add = |item| scene.push(VectorDraw::new(item));
    add(VectorItem::Fill {
        path: star(60.0, 60.0, 50.0),
        paint: VectorPaint::Linear {
            from: (10.0, 10.0),
            to: (110.0, 110.0),
            stops: stops(),
        },
    });
    add(VectorItem::FillEvenOdd {
        path: star(170.0, 60.0, 50.0),
        paint: VectorPaint::Radial {
            center: (170.0, 60.0),
            radius: 50.0,
            stops: stops(),
        },
    });
    let mut disc = Path2D::new();
    disc.arc(280.0, 60.0, 45.0, 0.0, std::f32::consts::TAU);
    add(VectorItem::Fill {
        path: disc.clone(),
        paint: VectorPaint::Conic {
            center: (280.0, 60.0),
            angle: 0.6,
            stops: stops(),
        },
    });
    let mut wave = Path2D::new();
    wave.move_to(20.0, 150.0);
    wave.cubic_to(80.0, 90.0, 120.0, 230.0, 190.0, 150.0);
    wave.line_to(210.0, 200.0);
    wave.line_to(230.0, 140.0);
    let joins = [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel];
    let caps = [LineCap::Butt, LineCap::Round, LineCap::Square];
    for (i, (join, cap)) in joins.into_iter().zip(caps).enumerate() {
        let mut style = StrokeStyle::new(3.0 + 3.0 * i as f32)
            .with_join(join)
            .with_cap(cap);
        if i == 1 {
            style = style.with_dash(vec![14.0, 9.0, 3.0, 9.0], 4.0);
        }
        let mut path = Path2D::new();
        for (n, (x, y)) in wave.points().iter().enumerate() {
            let y = y + 28.0 * i as f32;
            if n == 0 {
                path.move_to(*x, y);
            } else {
                path.line_to(*x, y);
            }
        }
        add(VectorItem::Stroke {
            path,
            style,
            paint: color(20, 30, 60 + 60 * i as u8, 230).into(),
        });
    }
    for (i, shape) in [PointShape::Circle, PointShape::Square, PointShape::Diamond]
        .into_iter()
        .enumerate()
    {
        add(VectorItem::Points {
            shape,
            points: (0..8)
                .map(|n| PointInstance {
                    x: 250.0 + 17.0 * n as f32,
                    y: 130.0 + 18.0 * i as f32,
                    radius: 3.0 + 0.5 * n as f32,
                    color: color(200, 20 * n as u8, 90, 255),
                })
                .collect(),
        });
    }
    add(VectorItem::Rects {
        rects: (0..9)
            .map(|n| RectInstance {
                rect: LayoutRect::new(245.0 + 15.0 * n as f32, 280.0 - 8.0 * n as f32, 11.0, 70.0),
                color: color(40, 150, 25 * n as u8, 220),
                radius: n as f32 * 0.6,
            })
            .collect(),
    });
    add(VectorItem::Segments {
        width: 1.5,
        cap: LineCap::Round,
        segments: (0..10)
            .map(|n| SegmentInstance {
                a: (10.0, 240.0 + 5.0 * n as f32),
                b: (230.0, 235.0 + 6.5 * n as f32),
                color: color(90, 20, 120, 200),
            })
            .collect(),
    });
    let mut clipped = VectorDraw::new(VectorItem::Rects {
        rects: vec![RectInstance {
            rect: LayoutRect::new(300.0, 0.0, 100.0, 120.0),
            color: color(0, 120, 130, 255),
            radius: 0.0,
        }],
    });
    clipped.clip = Some(LayoutRect::new(310.0, 10.0, 80.0, 90.0));
    clipped.clip_path = Some(Arc::new(star(350.0, 55.0, 48.0)));
    scene.push(clipped);
    scene
}

#[test]
fn vector_scenes() {
    let scene = vectors().into_handle();
    let rect = LayoutRect::new(20.0, 15.0, 430.0, 320.0);
    let zoomed = scene
        .paint_command_uv(
            LayoutRect::new(300.0, 190.0, 150.0, 140.0),
            ALL,
            [0.1, 0.05, 0.35, 0.4],
            0.7,
        )
        .unwrap();
    let stats = same(
        "vectors",
        vec![
            scene.paint_command(rect, ALL).unwrap(),
            transform(rotated(12.0, 0.5, 60.0, 120.0), 1.0, vec![zoomed]),
        ],
    );
    assert_eq!(stats.vectors, 2);
}

#[test]
fn app_textures() {
    let pixels = (0..32u32 * 24)
        .flat_map(|i| {
            let (x, y) = (i % 32, i / 32);
            let a = if (x / 4 + y / 4) % 2 == 0 { 255 } else { 120 };
            let on = |v: u32| (v * a / 255) as u8;
            [on(x * 8), on(y * 10), on(200), a as u8]
        })
        .collect();
    let texture = TextureHandle::create(32, 24, pixels).unwrap();
    let draw = |rect: LayoutRect, uv, radius, opacity, filter| PaintCommand::ExternalTexture {
        texture,
        generation: texture.generation().unwrap(),
        rect,
        uv,
        shape: rect,
        radii: [radius, radius * 0.5, radius, 0.0],
        clip: ALL,
        opacity,
        filter,
    };
    let whole = [0.0, 0.0, 1.0, 1.0];
    let part = [0.2, 0.1, 0.5, 0.6];
    let tilted = draw(
        LayoutRect::new(60.0, 200.0, 160.0, 120.0),
        whole,
        20.0,
        0.8,
        TextureFilter::Linear,
    );
    let stats = same(
        "textures",
        vec![
            draw(
                LayoutRect::new(20.0, 20.0, 190.0, 140.0),
                whole,
                24.0,
                1.0,
                TextureFilter::Linear,
            ),
            draw(
                LayoutRect::new(240.0, 20.0, 190.0, 140.0),
                part,
                0.0,
                1.0,
                TextureFilter::Nearest,
            ),
            transform(rotated(-10.0, 1.0, 40.0, 30.0), 1.0, vec![tilted]),
        ],
    );
    assert_eq!(stats.textures, 3);
    texture.release();
}

fn frosted(radius: f32) -> MaterialStyle {
    MaterialStyle {
        radius,
        corner_radius: 22.0,
        tint: [1.0, 1.0, 1.0, 0.35],
        saturation: 1.4,
        ..Default::default()
    }
}

fn material(rect: LayoutRect, style: MaterialStyle) -> PaintCommand {
    PaintCommand::Material {
        rect,
        clip: ALL,
        style,
        union: None,
    }
}

#[test]
fn materials() {
    let glass = MaterialStyle {
        refraction: 2.0,
        border_width: 1.5,
        border_color: [1.0, 1.0, 1.0, 0.5],
        glass: GlassOptics {
            lens: 14.0,
            specular: 0.8,
            adaptive: 0.6,
            luminance_range: [0.3, 0.8],
            dim: 0.1,
            glow: 0.7,
            glow_center: [40.0, 30.0],
            ..Default::default()
        },
        ..frosted(6.0)
    };
    let reduced = MaterialStyle {
        reduced_transparency: true,
        fallback: [0.2, 0.5, 0.4],
        ..frosted(20.0)
    };
    let tilted = material(LayoutRect::new(20.0, 10.0, 150.0, 90.0), frosted(12.0));
    let stats = same(
        "materials",
        vec![
            material(LayoutRect::new(20.0, 20.0, 180.0, 120.0), frosted(24.0)),
            material(LayoutRect::new(150.0, 90.0, 170.0, 110.0), glass),
            material(LayoutRect::new(340.0, 20.0, 110.0, 80.0), frosted(0.0)),
            material(LayoutRect::new(340.0, 120.0, 110.0, 80.0), reduced),
            transform(rotated(14.0, 1.1, 60.0, 190.0), 1.0, vec![tilted]),
            card(),
        ],
    );
    assert_eq!(stats.materials, 5);
}

fn joined(shapes: &[([f32; 4], f32)], reach: f32, style: MaterialStyle) -> PaintCommand {
    let shape = |&([x, y, w, h], radius): &([f32; 4], f32)| MaterialShape {
        rect: LayoutRect::new(x, y, w, h),
        radius,
    };
    let union = MaterialUnion::new(shapes.iter().map(shape), reach).unwrap();
    PaintCommand::Material {
        rect: union.bounds(),
        clip: ALL,
        style: MaterialStyle {
            corner_radius: union.corner_radius(),
            ..style
        },
        union: Some(Arc::new(union)),
    }
}

/// Pixels of the 480-wide picture that differ from the backdrop alone.
fn touched(commands: Vec<PaintCommand>) -> impl Fn(usize, usize) -> bool {
    let nothing = d3d11_pixels(&[backdrop()], 1.0, true).0;
    let mut scene = vec![backdrop()];
    scene.extend(commands);
    let drawn = d3d11_pixels(&scene, 1.0, true).0;
    move |x, y| {
        let at = (y * SIZE[0] as usize + x) * 4;
        nothing[at..at + 3]
            .iter()
            .zip(&drawn[at..at + 3])
            .any(|(a, b)| a.abs_diff(*b) > 3)
    }
}

/// An opaque surface, so the outline is all there is to see.
fn solid() -> MaterialStyle {
    MaterialStyle {
        tint: [0.0, 0.4, 0.1, 1.0],
        geometry: md3_design::shape::CornerGeometry::Circular,
        ..frosted(0.0)
    }
}

#[test]
fn close_shapes_join_and_far_ones_do_not() {
    let pair = |gap: f32| {
        let shapes = [
            ([60.0, 100.0, 80.0, 60.0], 30.0),
            ([140.0 + gap, 100.0, 80.0, 60.0], 30.0),
        ];
        touched(vec![joined(&shapes, 24.0, solid())])
    };
    // Touching, near and far: the middle of the gap is glass only when the
    // shapes are closer than the reach.
    for (gap, bridged) in [(2.0, true), (16.0, true), (40.0, false)] {
        let hit = pair(gap);
        let middle = 140 + gap as usize / 2;
        assert_eq!(hit(middle, 130), bridged, "gap {gap}");
        assert!(hit(100, 130) && hit(180 + gap as usize, 130), "gap {gap}");
        // Almost touching they are one pill; further apart the neck is
        // thinner than the shapes. Nothing ever leaves the bounds.
        assert!(gap < 8.0 || !hit(middle, 104), "gap {gap}");
        assert!(!hit(middle, 98) && !hit(middle, 162), "gap {gap}");
    }
    // Two shapes in the same place are that shape, not a swollen one.
    let same_place = [([60.0, 100.0, 80.0, 60.0], 30.0); 2];
    let hit = touched(vec![joined(&same_place, 24.0, solid())]);
    assert!(hit(100, 102) && !hit(100, 98) && !hit(58, 130) && !hit(62, 103));
}

#[test]
fn progressive_grainy_mirrored_and_joined_materials() {
    let ramp = |edge| Some(MaterialRamp::from_edge(edge));
    let fading = MaterialStyle {
        ramp: ramp(MaterialEdge::Top),
        ..frosted(24.0)
    };
    let shapes = [
        ([240.0, 20.0, 90.0, 60.0], 30.0),
        ([340.0, 30.0, 50.0, 50.0], 25.0),
        ([300.0, 90.0, 60.0, 44.0], 22.0),
    ];
    let glass = MaterialStyle {
        glass: GlassOptics {
            lens: 10.0,
            specular: 0.8,
            ..Default::default()
        },
        ..frosted(16.0)
    };
    let mirror = MaterialStyle {
        mirror: Some(MaterialEdge::Right),
        corner_radius: 0.0,
        ..frosted(8.0)
    };
    same(
        "details",
        vec![
            material(LayoutRect::new(20.0, 20.0, 200.0, 120.0), fading),
            joined(&shapes, 20.0, glass),
            material(LayoutRect::new(0.0, 180.0, 120.0, 150.0), mirror),
            material(
                LayoutRect::new(240.0, 180.0, 160.0, 120.0),
                MaterialStyle {
                    grain: 1.0,
                    ..frosted(20.0)
                },
            ),
        ],
    );
}

/// The steepest step between neighbouring pixels of row `y`.
fn contrast(pixels: &[u8], y: usize, from: usize, to: usize) -> u8 {
    let at = |x: usize| pixels[(y * SIZE[0] as usize + x) * 4];
    (from..to).map(|x| at(x).abs_diff(at(x + 1))).max().unwrap()
}

#[test]
fn a_ramp_is_blurred_at_one_side_and_sharp_at_the_other() {
    let stripes = (0..30).map(|i| {
        quad(
            [i as f32 * 16.0, 0.0, 8.0, 360.0],
            [0.0, 0.0, 0.0, 1.0],
            0.0,
        )
    });
    let background = PaintCommand::Paint {
        primitives: stripes.collect(),
        text: Vec::new(),
    };
    let fading = MaterialStyle {
        ramp: Some(MaterialRamp::from_edge(MaterialEdge::Top)),
        corner_radius: 0.0,
        ..frosted(24.0)
    };
    let panel = material(LayoutRect::new(0.0, 0.0, 480.0, 200.0), fading);
    let pixels = d3d11_pixels(&[background, panel], 1.0, true).0;
    let rows = [4, 60, 120, 196].map(|y| contrast(&pixels, y, 100, 380));
    assert!(rows.is_sorted(), "{rows:?}");
    assert!(rows[0] < 12 && rows[3] > 150, "{rows:?}");
}

#[test]
fn grain_breaks_a_flat_surface_and_keeps_its_color() {
    let spread = |grain| {
        let style = MaterialStyle {
            grain,
            tint: [0.2, 0.2, 0.2, 1.0],
            corner_radius: 0.0,
            ..frosted(0.0)
        };
        let panel = material(LayoutRect::new(0.0, 0.0, 200.0, 200.0), style);
        let pixels = d3d11_pixels(&[panel], 1.0, true).0;
        let red: Vec<f32> = (0..150 * 150)
            .map(|i| f32::from(pixels[((i / 150 + 20) * 480 + i % 150 + 20) * 4]))
            .collect();
        let mean = red.iter().sum::<f32>() / red.len() as f32;
        let off = red.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / red.len() as f32;
        (mean, off.sqrt())
    };
    let ((flat, none), (grainy, some)) = (spread(0.0), spread(0.5));
    assert!(none < 0.01 && some > 1.0, "{none} {some}");
    assert!((flat - grainy).abs() < 1.5, "{flat} {grainy}");
}

#[test]
fn a_mirrored_material_shows_the_picture_beside_it() {
    let picture = PaintCommand::Paint {
        primitives: vec![
            quad([100.0, 0.0, 40.0, 360.0], [1.0, 0.0, 0.0, 1.0], 0.0),
            quad([140.0, 0.0, 340.0, 360.0], [0.0, 0.0, 1.0, 1.0], 0.0),
        ],
        text: Vec::new(),
    };
    let mirror = MaterialStyle {
        mirror: Some(MaterialEdge::Right),
        corner_radius: 0.0,
        tint: [0.0; 4],
        saturation: 1.0,
        ..frosted(0.0)
    };
    let panel = material(LayoutRect::new(0.0, 0.0, 100.0, 360.0), mirror);
    let pixels = d3d11_pixels(&[picture, panel], 1.0, true).0;
    let at = |x: usize| &pixels[(100 * 480 + x) * 4..][..3];
    assert_eq!((at(80), at(30)), (at(120), at(170)));
    assert_ne!(at(80), at(30));
}

fn group(rect: LayoutRect, effects: GroupEffects, commands: Vec<PaintCommand>) -> PaintCommand {
    PaintCommand::Effects {
        rect,
        effects: Arc::new(effects),
        commands,
    }
}

#[test]
fn effect_groups() {
    let area = LayoutRect::new(60.0, 50.0, 180.0, 110.0);
    let blurred = GroupEffects {
        filters: vec![
            BoxFilter::Blur(3.0),
            BoxFilter::Sepia(0.7),
            BoxFilter::HueRotate(60.0),
        ],
        opacity: 0.9,
        ..Default::default()
    };
    let masked = |mask, blend| GroupEffects {
        mask: Some(mask),
        blend,
        ..Default::default()
    };
    let moved = |x, y, degrees, effects| {
        let inside = vec![group(area, effects, vec![card()])];
        transform(rotated(degrees, 0.9, x, y), 1.0, inside)
    };
    let stats = same(
        "groups",
        vec![
            group(area, blurred, vec![card()]),
            moved(
                200.0,
                0.0,
                6.0,
                masked(BoxMask::Ellipse, BlendMode::Multiply),
            ),
            moved(
                -20.0,
                170.0,
                0.0,
                masked(BoxMask::path(&star(90.0, 55.0, 55.0)), BlendMode::SrcOver),
            ),
            moved(
                220.0,
                160.0,
                -5.0,
                masked(
                    BoxMask::RoundedRect(CornerRadius4 {
                        top_left: 40.0,
                        top_right: 8.0,
                        bottom_right: 40.0,
                        bottom_left: 0.0,
                    }),
                    BlendMode::Screen,
                ),
            ),
        ],
    );
    assert_eq!(stats.groups, 4);
}

/// `card` turned around its middle.
fn tilted(tilt: Tilt, effects: GroupEffects, card: PaintCommand) -> PaintCommand {
    let area = LayoutRect::new(60.0, 50.0, 180.0, 110.0);
    let effects = GroupEffects {
        projection: tilt.projection(area, [0.5, 0.5]),
        ..effects
    };
    group(area, effects, vec![card])
}

#[test]
fn groups_in_perspective() {
    let faded = GroupEffects {
        opacity: 0.8,
        mask: Some(BoxMask::RoundedRect(CornerRadius4::all(18.0))),
        ..Default::default()
    };
    let stats = same(
        "perspective",
        vec![
            tilted(Tilt::new(0.0, 0.8), GroupEffects::default(), card()),
            transform(
                rotated(5.0, 0.9, 210.0, 150.0),
                0.9,
                vec![tilted(
                    Tilt::new(-0.6, 0.3).with_distance(400.0),
                    faded,
                    card(),
                )],
            ),
        ],
    );
    assert_eq!(stats.groups, 3, "the fade of the transform is one too");
}

/// A card at 0, 45 and 90 degrees: whole, narrower with the far side
/// shorter, and gone.
#[test]
fn a_card_turned_in_space() {
    let draw = |angle: f32| {
        let red = PaintCommand::Paint {
            primitives: vec![quad([60.0, 50.0, 180.0, 110.0], [0.8, 0.0, 0.0, 1.0], 0.0)],
            text: vec![],
        };
        let tilt = Tilt::new(0.0, angle.to_radians());
        let card = tilted(tilt, GroupEffects::default(), red);
        d3d11_pixels(&[card], 1.0, true).0
    };
    let nothing = d3d11_pixels(&[], 1.0, true).0;
    let painted = |pixels: &[u8], x: usize, y: usize| {
        let at = (y * SIZE[0] as usize + x) * 4;
        pixels[at..at + 3]
            .iter()
            .zip(&nothing[at..at + 3])
            .any(|(a, b)| a.abs_diff(*b) > 12)
    };
    let column = |pixels: &[u8], x: usize| (0..360).filter(|y| painted(pixels, x, *y)).count();
    let [flat, half, edge] = [0.0, 45.0, 90.0].map(draw);
    // The card spans 60..240: half its width goes from 90 to 64 or less.
    assert!(column(&flat, 62) > 60 && column(&flat, 237) > 60);
    assert!(column(&half, 62) == 0 && column(&half, 237) == 0);
    let [near, far] = [92, 205].map(|x| column(&half, x));
    assert!(near > far + 8 && far > 60, "near {near}, far {far}");
    assert_eq!(difference(&edge, &nothing).1, 0, "seen edge-on");
}

/// Corners in four colors and a white middle, pulled to a side.
fn mesh(middle: [f32; 2]) -> MeshGradient {
    let [red, green, blue, gold, white] = [
        (220, 30, 40),
        (20, 160, 60),
        (30, 60, 220),
        (250, 190, 20),
        (255, 255, 255),
    ]
    .map(|(r, g, b)| Argb::from_rgb(r, g, b));
    let colors = vec![red, red, green, red, white, green, blue, gold, gold];
    MeshGradient::new(3, colors).with_point(1, 1, middle[0], middle[1])
}

#[test]
fn mesh_gradients() {
    let area = LayoutRect::new(20.0, 20.0, 300.0, 200.0);
    let draw = |mesh: MeshGradient, rect: LayoutRect| {
        let scene = mesh.scene(rect.width, rect.height, None).into_handle();
        scene.paint_command(rect, ALL).expect("in sight")
    };
    let other = LayoutRect::new(0.0, 0.0, 160.0, 90.0);
    let stats = same(
        "mesh gradient",
        vec![
            draw(mesh([0.5, 0.5]), area),
            transform(
                rotated(12.0, 1.0, 300.0, 230.0),
                0.8,
                vec![draw(mesh([0.8, 0.3]), other)],
            ),
        ],
    );
    assert_eq!(stats.vectors, 2);

    let pixels = d3d11_pixels(&[draw(mesh([0.5, 0.5]), area)], 1.0, true).0;
    let at = |x: usize, y: usize| {
        let i = (y * SIZE[0] as usize + x) * 4;
        [pixels[i + 2], pixels[i + 1], pixels[i]]
    };
    let near = |got: [u8; 3], want: [u8; 3]| got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 8);
    for (x, y, want) in [
        (21, 21, [220, 30, 40]),
        (318, 21, [20, 160, 60]),
        (21, 218, [30, 60, 220]),
        (318, 218, [250, 190, 20]),
        (170, 120, [255, 255, 255]),
    ] {
        assert!(near(at(x, y), want), "({x}, {y}): {:?}", at(x, y));
    }
}

/// A glow adds its color around the box, the same on both renderers, where a
/// shadow of that color covers what is there.
#[test]
fn glows_add_light() {
    let shell = quad([160.0, 120.0, 120.0, 80.0], [0.0; 4], 20.0);
    let dark = quad([0.0, 0.0, 480.0, 360.0], [0.02, 0.02, 0.05, 1.0], 0.0);
    let boxed = |shadow: BoxShadow| {
        let mut primitives = vec![dark];
        let style = BoxStyle::new()
            .background(Argb::from_rgb(40, 40, 60))
            .shadow(shadow);
        style.paint(shell, &mut primitives);
        PaintCommand::Paint {
            primitives,
            text: vec![],
        }
    };
    let light = Argb::from_rgb(0, 60, 255);
    same("glow", vec![boxed(BoxShadow::glow(30.0, light))]);
    let beside = |shadow| {
        let pixels = d3d11_pixels(&[boxed(shadow)], 1.0, true).0;
        let i = (160 * SIZE[0] as usize + 154) * 4;
        [pixels[i + 2], pixels[i + 1], pixels[i]]
    };
    let none = beside(BoxShadow::new(0.0, 0.0, 0.0, Argb::TRANSPARENT));
    let glow = beside(BoxShadow::glow(30.0, light));
    let shadow = beside(BoxShadow::new(0.0, 0.0, 30.0, light));
    assert!(glow[2] > none[2] + 60, "{none:?} {glow:?}");
    assert!(
        glow[0] == none[0] && shadow[0] < none[0],
        "{shadow:?} {glow:?}"
    );
}

/// The app's own effect runs on the wgpu renderer. Elsewhere, and with an error
/// in the source, the component is drawn plain and the reason is kept.
#[test]
fn shaders_of_the_app() {
    let rect = LayoutRect::new(100.0, 80.0, 200.0, 120.0);
    let draw = |shader: &EffectShader, values: &[f32], reach: f32| {
        let effects = GroupEffects {
            shader: Some(
                ShaderEffect::new(shader)
                    .with_values(values)
                    .with_reach(reach),
            ),
            ..Default::default()
        };
        let white = quad([100.0, 80.0, 200.0, 120.0], [1.0; 4], 0.0);
        let commands = vec![PaintCommand::Paint {
            primitives: vec![white],
            text: vec![],
        }];
        group(rect, effects, commands)
    };
    let mut reference = Reference::new(SIZE);
    let mut pixels = |command: PaintCommand| reference.draw(&[command], [0.0, 0.0, 0.0, 1.0], 1.0);
    let at = |pixels: &[u8], x: usize, y: usize| {
        let i = (y * SIZE[0] as usize + x) * 4;
        [pixels[i + 2], pixels[i + 1], pixels[i]]
    };

    // Color: red from the left to the right of the box.
    let ramp = EffectShader::new(
        "fn effect(at: vec2<f32>) -> vec4<f32> {
            return layer(at) * vec4<f32>(at.x / box_size().x, value(1), 0.0, 1.0);
        }",
    );
    let drawn = pixels(draw(&ramp, &[0.0, 1.0], 0.0));
    assert_eq!(ramp.error(), None);
    let ([left, green, blue], [right, ..]) = (at(&drawn, 104, 140), at(&drawn, 296, 140));
    assert!(left < 50 && right > 245 && green == 255 && blue == 0);
    assert_eq!(at(&drawn, 98, 140), [0; 3], "nothing beside the box");

    // Distortion: 12 dp down, past the box as far as it reaches.
    let shift = EffectShader::new(
        "fn effect(at: vec2<f32>) -> vec4<f32> {
            return layer(at - vec2<f32>(0.0, value(0)));
        }",
    );
    let drawn = pixels(draw(&shift, &[12.0], 12.0));
    assert_eq!(
        (at(&drawn, 200, 90), at(&drawn, 200, 94)),
        ([0; 3], [255; 3])
    );
    assert_eq!(
        (at(&drawn, 200, 210), at(&drawn, 200, 214)),
        ([255; 3], [0; 3])
    );

    // An error in the source, named at the line of the app.
    let wrong = EffectShader::new("\nfn effect(at: vec2<f32>) -> vec4<f32> { return nothing; }");
    let drawn = pixels(draw(&wrong, &[], 0.0));
    assert_eq!(at(&drawn, 200, 140), [255; 3]);
    let error = wrong.error().expect("the reason");
    assert!(
        error.contains("nothing") && error.contains(":2:"),
        "{error}"
    );

    let elsewhere = shift.clone();
    let (plain, _) = d3d11_pixels(&[draw(&elsewhere, &[12.0], 12.0)], 1.0, true);
    assert_eq!(at(&plain, 200, 90), [255; 3]);
    assert!(elsewhere
        .error()
        .is_some_and(|e| e.contains("GraphicsApi::Wgpu")));
}

#[test]
fn vibrant_ink_reads_over_glass_on_light_dark_and_photo() {
    let vibrant = GroupEffects {
        blend: BlendMode::Vibrant,
        ..Default::default()
    };
    let area = LayoutRect::new(0.0, 100.0, 480.0, 160.0);
    let glass = MaterialStyle {
        corner_radius: 0.0,
        ..frosted(12.0)
    };
    let ink = |color| PaintCommand::Paint {
        primitives: vec![quad([40.0, 140.0, 400.0, 80.0], color, 0.0)],
        text: Vec::new(),
    };
    let flat = |v: f32| PaintCommand::Paint {
        primitives: vec![quad([0.0, 0.0, 480.0, 360.0], [v, v, v, 1.0], 0.0)],
        text: Vec::new(),
    };
    // The pixels are BGRA.
    let luminance = |p: &[u8]| {
        let [r, g, b] = [p[2], p[1], p[0]].map(|v| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    for (name, below) in [
        ("light", flat(0.95)),
        ("dark", flat(0.02)),
        ("photo", backdrop()),
    ] {
        for color in [
            [0.01, 0.01, 0.015, 1.0],
            [0.8, 0.8, 0.85, 1.0],
            [0.2, 0.18, 0.22, 1.0],
        ] {
            let bare = vec![below.clone(), material(area, glass)];
            let mut scene = bare.clone();
            scene.push(group(area, vibrant.clone(), vec![ink(color)]));
            let under = d3d11_pixels(&bare, 1.0, true).0;
            let over = d3d11_pixels(&scene, 1.0, true).0;
            let reference = Reference::new(SIZE).draw(&scene, CLEAR, 1.0);
            let (largest, off) = difference(&reference, &over);
            assert!(largest <= 2, "{name}: {off} pixels differ, up to {largest}");
            for x in 50..430 {
                let at = (180 * SIZE[0] as usize + x) * 4;
                let (a, b) = (luminance(&under[at..at + 3]), luminance(&over[at..at + 3]));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(
                    ratio >= 4.5,
                    "{name} {color:?} at {x}: {ratio} {:?} {:?}",
                    &under[at..at + 4],
                    &over[at..at + 4]
                );
            }
        }
    }
    same(
        "vibrant",
        vec![material(area, glass), group(area, vibrant, vec![card()])],
    );
}

/// With nothing to compose, the scene goes straight to an 8-bit target: it
/// may round each blend, and nothing more.
#[test]
fn a_flat_scene_needs_no_scene_texture() {
    let scene = [backdrop(), card()];
    let (direct, _) = d3d11_pixels(&scene, 1.0, false);
    let (largest, off) = difference(&direct, &Reference::new(SIZE).draw(&scene, CLEAR, 1.0));
    println!("flat: largest {largest}, off {off}");
    assert!(largest <= 2, "{off} pixels differ, up to {largest}");
}

/// Many short segments, joined: the stroke of a sampled curve.
#[test]
fn a_sampled_curve() {
    let mut wave = Path2D::new();
    wave.move_to(0.0, 60.0);
    for x in 1..100u8 {
        let x = f32::from(x);
        wave.line_to(x * 2.0, 60.0 + 45.0 * (x * 0.2).sin());
    }
    let mut scene = VectorScene::new(200.0, 120.0);
    scene.push(iron_engine_core::scene::vector::VectorDraw::new(
        VectorItem::Stroke {
            path: wave,
            style: StrokeStyle::new(3.0),
            paint: CanvasColor::rgba(90, 40, 160, 255).into(),
        },
    ));
    let area = LayoutRect::new(20.0, 20.0, 200.0, 120.0);
    let command = scene.into_handle().paint_command(area, ALL).unwrap();
    assert_eq!(same("curve", vec![command]).vectors, 1);
}

/// Thousands of segments shorter than a pixel: no hole and no pixel painted
/// twice inside the stroke.
#[test]
fn a_dense_curve_is_solid() {
    let (center, radius, width) = (70.0f32, 45.0f32, 14.0f32);
    for (n, join) in [700u16, 2000, 5000]
        .into_iter()
        .flat_map(|n| [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel].map(|join| (n, join)))
    {
        let mut ring = Path2D::new();
        ring.move_to(center + radius, center);
        for i in 1..n {
            let a = f32::from(i) / f32::from(n) * std::f32::consts::TAU;
            ring.line_to(center + radius * a.cos(), center + radius * a.sin());
        }
        ring.close();
        let mut scene = VectorScene::new(140.0, 140.0);
        scene.push(iron_engine_core::scene::vector::VectorDraw::new(
            VectorItem::Stroke {
                path: ring,
                style: StrokeStyle::new(width).with_join(join),
                paint: CanvasColor::rgba(255, 255, 255, 128).into(),
            },
        ));
        let area = LayoutRect::new(0.0, 0.0, 140.0, 140.0);
        let command = scene.into_handle().paint_command(area, ALL).unwrap();
        let (pixels, _) = d3d11_pixels(&[command], 1.0, false);
        let (mut low, mut high) = (u8::MAX, 0);
        for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % SIZE[0], i as u32 / SIZE[0]);
            let r = (x as f32 + 0.5 - center).hypot(y as f32 + 0.5 - center);
            if (r - radius).abs() < width * 0.5 - 1.0 {
                (low, high) = (low.min(pixel[0]), high.max(pixel[0]));
            }
        }
        assert!(high - low <= 3, "{n} segments, {join:?}: {low}..{high}");
    }
}

/// A scene without effects arrives as layers, not commands, and draws the
/// same. A window keeps no composition texture for it.
#[test]
fn plain_layers_draw_as_the_same_commands_do() {
    let PaintCommand::Paint { primitives, text } = backdrop() else {
        panic!("the backdrop is plain paint");
    };
    let mut gpu = Gpu::new().unwrap();
    let mut target = gpu.offscreen(SIZE).unwrap();
    let half = primitives.len() / 2;
    let layers = [
        Layer {
            primitives: &primitives[..half],
            text: &[],
        },
        Layer {
            primitives: &primitives[half..],
            text: &text,
        },
    ];
    let mut draw = |content| {
        let frame = Frame {
            content,
            clear: CLEAR,
            scale: 1.0,
            composed: false,
        };
        let stats = gpu.draw(&mut target, &frame).unwrap();
        (gpu.read_pixels(&target).unwrap(), stats)
    };
    let (layered, stats) = draw(Content::Layers(layers));
    assert!(stats.primitives > 0);
    assert!(layered == draw(Content::Commands(&[backdrop()])).0);
    assert_eq!(target.surface_bytes(), 0);
}

/// A window does not draw a frame whose hash is the one it shows. So whatever
/// leaves the hash alone must leave every pixel alone: shapes, shadows and
/// texts on both sides of each edge of the window and of their own clip.
#[test]
fn scenes_with_the_same_hash_have_the_same_pixels() {
    use iron_engine_core::scene::digest::FlatScene;
    let mut gpu = Gpu::new().unwrap();
    let mut target = gpu.offscreen(SIZE).unwrap();
    let mut draw = |shapes: &[GpuPrimitiveInstance], text: &[TextDrawCommand], scale| {
        let digest = FlatScene {
            layers: [(shapes, text), (&[], &[])],
            background: CLEAR,
            size: SIZE,
            scale,
        }
        .digest();
        let frame = Frame {
            content: Content::Layers([
                Layer {
                    primitives: shapes,
                    text,
                },
                Layer {
                    primitives: &[],
                    text: &[],
                },
            ]),
            clear: CLEAR,
            scale,
            composed: false,
        };
        gpu.draw(&mut target, &frame).unwrap();
        (digest, gpu.read_pixels(&target).unwrap())
    };
    let (mut alike, mut different) = (0, 0);
    for scale in [1.0, 1.5] {
        let empty = draw(&[], &[], scale);
        let [width, height] = SIZE.map(|v| v as f32 / scale);
        let whole = [-1e4, -1e4, 2e4, 2e4];
        let middle = [width * 0.25, height * 0.25, width * 0.5, height * 0.5];
        for (clip, [left, top, right, bottom]) in [
            (whole, [0.0, 0.0, width, height]),
            (
                middle,
                [width * 0.25, height * 0.25, width * 0.75, height * 0.75],
            ),
        ] {
            for gap in [-3.0, -0.4, 0.0, 0.4, 1.0, 1.6, 4.0, 30.0] {
                for [x, y] in [
                    [left - 20.0 - gap, height * 0.5],
                    [right + gap, height * 0.5],
                    [width * 0.5, top - 20.0 - gap],
                    [width * 0.5, bottom + gap],
                ] {
                    for shadow in [[0.0; 4], [2.0, 12.0, 1.0, 0.8]] {
                        let mut shape = quad([x, y, 20.0, 20.0], [0.8, 0.1, 0.1, 1.0], 4.0);
                        shape.clip_bounds = clip;
                        shape.shadow_data = shadow;
                        let seen = draw(&[shape], &[], scale);
                        if seen.0 == empty.0 {
                            assert!(seen.1 == empty.1, "{x} {y} {shadow:?} @{scale}");
                            alike += 1;
                        } else {
                            different += 1;
                        }
                    }
                    let mut text = label("Wgj", x, y + 14.0, 14);
                    text.clip_bounds = [x, y, 20.0, 20.0];
                    let seen = draw(&[], &[text], scale);
                    assert!(
                        seen.0 != empty.0 || seen.1 == empty.1,
                        "text at {x} {y} @{scale}"
                    );
                }
            }
        }
    }
    println!("{alike} alike, {different} different");
    assert!(alike > 60 && different > 60);
}

/// A see-through window: the background keeps its alpha, premultiplied in
/// sRGB as the system blends it, whether the frame is composed or not; what is
/// opaque stays so, and glass lets as much of the desktop through as the
/// window around it.
#[test]
fn see_through_windows() {
    let clear = [0.8, 0.7, 0.9, 0.5];
    let plain = vec![PaintCommand::Paint {
        primitives: vec![quad([20.0, 20.0, 60.0, 40.0], [0.1, 0.4, 0.2, 1.0], 0.0)],
        text: Vec::new(),
    }];
    let at = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
        let start = (y * SIZE[0] as usize + x) * 4;
        pixels[start..start + 4].try_into().unwrap()
    };
    let srgb = |v: f32| (1.055 * v.powf(1.0 / 2.4) - 0.055) * 255.0;
    let frames = [false, true].map(|composed| {
        Direct::new(SIZE)
            .draw(&Frame {
                content: Content::Commands(&plain),
                clear,
                scale: 1.0,
                composed,
            })
            .0
    });
    let wgpu = Reference::new(SIZE).draw(&plain, clear, 1.0);
    for pixels in frames.iter().chain([&wgpu]) {
        let [b, g, r, a] = at(pixels, 5, 5);
        assert!(a.abs_diff(128) <= 1, "{a}");
        for (got, linear) in [(r, clear[0]), (g, clear[1]), (b, clear[2])] {
            assert!((f32::from(got) - srgb(linear) * 0.5).abs() <= 1.5, "{got}");
        }
        assert_eq!(at(pixels, 50, 40)[3], 255, "the quad is opaque");
    }

    let mut scene = plain;
    scene.push(material(
        LayoutRect::new(100.0, 20.0, 60.0, 60.0),
        MaterialStyle {
            tint: [0.0; 4],
            radius: 8.0,
            ..Default::default()
        },
    ));
    let expected = Reference::new(SIZE).draw(&scene, clear, 1.0);
    let (pixels, _) = Direct::new(SIZE).draw(&Frame {
        content: Content::Commands(&scene),
        clear,
        scale: 1.0,
        composed: true,
    });
    assert!(difference(&expected, &pixels).0 <= 2);
    let alpha = at(&pixels, 150, 50)[3];
    assert!(alpha.abs_diff(128) <= 2, "clear glass: {alpha}");
}
