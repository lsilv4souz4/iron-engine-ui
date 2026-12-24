//! Scenes and checks shared by the batteries: a backdrop, a card, a command of
//! every kind, the comparison of the two renderers on one scene.
#![allow(dead_code)] // Each test crate uses its part.

use std::sync::Arc;

use iron_engine_core::core::widget::{TextDrawCommand, TextEffects};
use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::backend_contract::{PaintKind, Refusal};
use iron_engine_core::scene::box_style::{BoxFilter, GroupEffects};
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::scene::material::MaterialStyle;
use iron_engine_core::scene::paint::{PaintCommand, TextureFilter};
use iron_engine_core::scene::texture::TextureHandle;
use iron_engine_core::scene::transform::{Affine2, TransformClip};
use iron_engine_core::scene::vector::{
    LayerEffects, VectorDraw, VectorItem, VectorPaint, VectorScene,
};
use iron_engine_core::scene::{BlendMode, CanvasColor, Path2D};
use iron_gpu_d3d11::{Content, Frame, Stats};

use super::{difference, Direct, Reference};

pub const SIZE: [u32; 2] = [480, 360];
pub const CLEAR: [f32; 4] = [0.9, 0.88, 0.95, 1.0];

pub fn d3d11_pixels(commands: &[PaintCommand], scale: f32, composed: bool) -> (Vec<u8>, Stats) {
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
pub fn same(name: &str, commands: Vec<PaintCommand>) -> Stats {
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

pub fn quad(rect: [f32; 4], color: [f32; 4], radius: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        bounds: rect,
        corner_radii: [radius; 4],
        bg_color: color,
        ..Default::default()
    }
}

pub fn label(text: &str, x: f32, y: f32, size: u32) -> TextDrawCommand {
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
pub fn backdrop() -> PaintCommand {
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
pub fn card() -> PaintCommand {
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

pub const ALL: LayoutRect = LayoutRect {
    x: 0.0,
    y: 0.0,
    width: 480.0,
    height: 360.0,
};

pub fn rotated(degrees: f32, scale: f32, x: f32, y: f32) -> Affine2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Affine2([cos * scale, sin * scale, -sin * scale, cos * scale, x, y])
}

pub fn transform(matrix: Affine2, opacity: f32, commands: Vec<PaintCommand>) -> PaintCommand {
    PaintCommand::Transform {
        matrix,
        clip: ALL,
        opacity,
        commands,
    }
}

/// A disc with a solid fill, and with `layered` inside a layer of its own.
pub fn vector(layered: bool) -> PaintCommand {
    let mut scene = VectorScene::new(400.0, 300.0);
    let mut disc = Path2D::new();
    disc.arc(200.0, 150.0, 110.0, 0.0, std::f32::consts::TAU);
    if layered {
        scene.push(VectorDraw::new(VectorItem::PushLayer(Box::new(
            LayerEffects::group(0.8, BlendMode::default(), Vec::new()),
        ))));
    }
    scene.push(VectorDraw::new(VectorItem::Fill {
        path: disc,
        paint: VectorPaint::Solid(CanvasColor {
            r: 30,
            g: 120,
            b: 200,
            a: 255,
        }),
    }));
    if layered {
        scene.push(VectorDraw::new(VectorItem::PopLayer));
    }
    PaintCommand::Vector {
        scene: scene.into_handle(),
        transform: Affine2([1.0, 0.0, 0.0, 1.0, 30.0, 20.0]),
        clip: ALL,
        opacity: 1.0,
    }
}

/// An app image of `texture` over a large part of the frame.
pub fn image(texture: TextureHandle) -> PaintCommand {
    let rect = LayoutRect::new(40.0, 40.0, 220.0, 160.0);
    PaintCommand::ExternalTexture {
        texture,
        generation: texture.generation().unwrap_or(1),
        rect,
        uv: [0.0, 0.0, 1.0, 1.0],
        shape: rect,
        radii: [20.0; 4],
        clip: ALL,
        opacity: 1.0,
        filter: TextureFilter::Linear,
    }
}

/// A checkerboard in memory.
pub fn checkerboard() -> TextureHandle {
    let pixels = (0..32u32 * 24)
        .flat_map(|i| {
            let (x, y) = (i % 32, i / 32);
            let on = (x / 4 + y / 4) % 2 == 0;
            if on {
                [230, 60, 40, 255]
            } else {
                [20, 40, 90, 255]
            }
        })
        .collect();
    TextureHandle::create(32, 24, pixels).unwrap()
}

/// One command of `kind` this backend must draw. The match has no
/// wildcard: a new kind of command does not build until it has a case here.
pub fn sample(kind: PaintKind) -> PaintCommand {
    match kind {
        PaintKind::Paint => card(),
        PaintKind::ScopedPaint => {
            let PaintCommand::Paint { primitives, text } = card() else {
                panic!("a card is plain paint")
            };
            PaintCommand::ScopedPaint {
                matrix: rotated(-8.0, 0.9, 40.0, 150.0),
                clips: vec![TransformClip {
                    rect: LayoutRect::new(60.0, 40.0, 200.0, 150.0),
                    transform: rotated(5.0, 1.0, 0.0, 0.0),
                }],
                primitives,
                text,
            }
        }
        PaintKind::Transform => transform(rotated(17.0, 1.2, 90.0, -10.0), 0.8, vec![card()]),
        PaintKind::Effects => PaintCommand::Effects {
            rect: LayoutRect::new(60.0, 50.0, 180.0, 110.0),
            effects: Arc::new(GroupEffects {
                filters: vec![BoxFilter::Blur(3.0), BoxFilter::Sepia(0.7)],
                opacity: 0.9,
                ..Default::default()
            }),
            commands: vec![card()],
        },
        PaintKind::Material => PaintCommand::Material {
            rect: LayoutRect::new(100.0, 80.0, 260.0, 180.0),
            clip: ALL,
            style: MaterialStyle {
                radius: 12.0,
                corner_radius: 22.0,
                tint: [1.0, 1.0, 1.0, 0.35],
                saturation: 1.4,
                ..Default::default()
            },
            union: None,
        },
        PaintKind::ExternalTexture => image(checkerboard()),
        PaintKind::Vector => vector(false),
    }
}

/// A command of what `refusal` names.
pub fn refused(refusal: Refusal) -> PaintCommand {
    match refusal {
        Refusal::VectorLayers => vector(true),
        Refusal::GpuTexture => image(TextureHandle::create_gpu_backed(32, 24).unwrap()),
    }
}
