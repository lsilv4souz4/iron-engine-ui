//! The graphics backend contract (`iron_engine_core::scene::backend_contract`)
//! checked for this backend against the reference (wgpu): every kind of
//! paint command is drawn as the reference draws it, only what
//! [`CAPABILITIES`] declares is refused, a refusal leaves the rest of the
//! frame as it would be without the command, and a frame of any size is
//! drawn off the screen and read back.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Test code: an out-of-range index fails the test.
#![allow(clippy::indexing_slicing)]

use std::sync::Arc;

use iron_engine_core::layout::LayoutRect;
use iron_engine_core::scene::backend_contract::{PaintKind, Refusal};
use iron_engine_core::scene::box_style::{BoxFilter, GroupEffects};
use iron_engine_core::scene::material::MaterialStyle;
use iron_engine_core::scene::paint::{PaintCommand, TextureFilter};
use iron_engine_core::scene::texture::TextureHandle;
use iron_engine_core::scene::transform::{Affine2, TransformClip};
use iron_engine_core::scene::vector::{
    LayerEffects, VectorDraw, VectorItem, VectorPaint, VectorScene,
};
use iron_engine_core::scene::{BlendMode, CanvasColor, Path2D};

use iron_gpu_d3d11::{Content, Frame, CAPABILITIES};

mod support;
use support::scenes::*;
use support::{difference, Direct, Reference};

/// A disc with a solid fill, and with `layered` inside a layer of its own.
fn vector(layered: bool) -> PaintCommand {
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
fn image(texture: TextureHandle) -> PaintCommand {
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
fn checkerboard() -> TextureHandle {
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
fn sample(kind: PaintKind) -> PaintCommand {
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
fn refused(refusal: Refusal) -> PaintCommand {
    match refusal {
        Refusal::VectorLayers => vector(true),
        Refusal::GpuTexture => image(TextureHandle::create_gpu_backed(32, 24).unwrap()),
    }
}

#[test]
fn every_kind_of_command_is_drawn_as_the_reference_draws_it() {
    for kind in PaintKind::ALL {
        let command = sample(kind);
        assert_eq!(PaintKind::of(&command), kind);
        assert!(
            CAPABILITIES.must_draw(&command),
            "{}: the sample of a kind must be drawable",
            kind.as_str()
        );
        // `same` checks scales 1 and 1.5, that the picture changed and
        // that nothing was skipped.
        let stats = same(kind.as_str(), vec![command]);
        println!("{}: {stats:?}", kind.as_str());
    }
}

#[test]
fn only_what_is_declared_is_refused_and_the_rest_of_the_frame_stays() {
    let declared: Vec<Refusal> = CAPABILITIES.refusals().collect();
    for refusal in Refusal::ALL {
        let command = refused(refusal);
        assert_eq!(Refusal::of(&command), Some(refusal));
        let with = vec![backdrop(), command, card()];
        let without = vec![backdrop(), card()];
        let frame = |commands: &[PaintCommand]| {
            Direct::new(SIZE).draw(&Frame {
                content: Content::Commands(commands),
                clear: CLEAR,
                scale: 1.0,
                composed: true,
            })
        };
        let (pixels, stats) = frame(&with);
        let (expected, _) = frame(&without);
        let (largest, off) = difference(&expected, &pixels);
        if declared.contains(&refusal) {
            // Refused: counted, nothing in its place, the rest drawn.
            assert_eq!(stats.skipped, 1, "{}", refusal.as_str());
            assert_eq!(
                (largest, off),
                (0, 0),
                "{}: the refusal changed the rest of the frame",
                refusal.as_str()
            );
        } else {
            // Declared drawn: it shows and nothing was skipped.
            assert_eq!(stats.skipped, 0, "{}", refusal.as_str());
            assert!(off > 1500, "{}: not drawn", refusal.as_str());
        }
    }
    // The declaration is what this backend refuses, no more: every refusal
    // above that it declares was really refused.
    assert_eq!(declared, [Refusal::VectorLayers, Refusal::GpuTexture]);
}

#[test]
fn the_reference_draws_what_this_backend_refuses() {
    // A layered vector scene; a texture on the GPU needs a wgpu device of
    // the app, which the reference renderer here does not have.
    let nothing = vec![backdrop()];
    let with = vec![backdrop(), refused(Refusal::VectorLayers)];
    let mut reference = Reference::new(SIZE);
    let (_, changed) = difference(
        &reference.draw(&nothing, CLEAR, 1.0),
        &reference.draw(&with, CLEAR, 1.0),
    );
    assert!(changed > 1500, "only {changed} pixels changed");
}

#[test]
fn frames_of_any_size_are_drawn_off_the_screen_and_read_back() {
    let scene = [backdrop(), card()];
    for size in [[1, 1], [3, 7], [1023, 17], [17, 1023], [2560, 1440]] {
        let (pixels, _) = Direct::new(size).draw(&Frame {
            content: Content::Commands(&scene),
            clear: CLEAR,
            scale: 1.0,
            composed: true,
        });
        assert_eq!(
            pixels.len(),
            (size[0] * size[1] * 4) as usize,
            "{size:?}: the copy has the frame's size"
        );
        assert!(pixels.chunks(4).all(|p| p[3] == 255), "{size:?}: opaque");
    }
}
