//! Frames a spring asks for until it rests, printed.
//! `cargo test -p md3-design --test motion_frames_r49 -- --ignored --nocapture`
#![cfg(not(target_arch = "wasm32"))]

use md3_design::motion::{SpringPreset, SpringSolver};

fn frames(mut solver: SpringSolver) -> u32 {
    let mut n = 0;
    while solver.step(1.0 / 60.0) && n < 100_000 {
        n += 1;
    }
    n + 1
}

#[test]
#[ignore = "informational, prints the frame counts"]
fn frames_until_rest() {
    for preset in [
        SpringPreset::FastSpatial,
        SpringPreset::DefaultSpatial,
        SpringPreset::SlowSpatial,
        SpringPreset::FastEffects,
        SpringPreset::DefaultEffects,
        SpringPreset::SlowEffects,
    ] {
        let mut s = SpringSolver::new(0.0, preset);
        s.set_target(1.0);
        println!("{preset:?} 0->1 (default threshold): {} frames", frames(s));
    }
    let mut s = SpringSolver::new(60.0, SpringPreset::DefaultSpatial).with_rest_threshold(0.1);
    s.stiffness = 180.0;
    s.damping_ratio = 1.0;
    s.set_target(0.0);
    println!(
        "scroll spring 60 dp, k=180, critical, threshold 0.1: {} frames",
        frames(s)
    );
}
