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

use iron_engine_core::scene::backend_contract::{PaintKind, Refusal};
use iron_engine_core::scene::paint::PaintCommand;

use iron_gpu_d3d11::{Content, Frame, CAPABILITIES};

mod support;
use support::scenes::*;
use support::{difference, Direct, Reference};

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
