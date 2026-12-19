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
use iron_engine_core::scene::material::{GlassOptics, MaterialStyle};
use iron_engine_core::scene::paint::{PaintCommand, TextureFilter};
use iron_engine_core::scene::texture::TextureHandle;
use iron_engine_core::scene::transform::{Affine2, TransformClip};
use iron_engine_core::scene::vector::{
    GradientStop, LineCap, LineJoin, PointInstance, PointShape, RectInstance, SegmentInstance,
    StrokeStyle, VectorDraw, VectorItem, VectorPaint, VectorScene,
};
use iron_engine_core::scene::{BlendMode, CanvasColor, Path2D};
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
