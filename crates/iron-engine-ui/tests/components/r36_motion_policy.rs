#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Reduced motion is a short fade by default, a jump only on request,
//! and the application's motion policy can override the system's request.

use iron_engine_ui::core::animation::{reduced_motion_policy, set_reduced_motion_policy};
use iron_engine_ui::design::motion::REDUCED_MOTION_FADE;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

/// Runs `body` with the host-published policy set to `policy`, restoring the
/// previous one afterwards (the policy is per thread, like the host's tick).
fn with_policy(policy: ReducedMotion, body: impl FnOnce()) {
    let before = reduced_motion_policy();
    set_reduced_motion_policy(policy);
    body();
    set_reduced_motion_policy(before);
}

/// A spring player under reduced motion moves over several frames (a linear
/// fade of at most `REDUCED_MOTION_FADE`), then settles and asks for no more.
#[test]
fn motion_player_fades_instead_of_jumping_by_default() {
    with_policy(ReducedMotion::ShortFade, || {
        let c = MotionController::default();
        c.set_target(1.0);
        let mut p = MotionPlayer::new(MotionKind::Spring, c.clone());
        p.tick(0.0);
        assert_eq!(p.value(), 0.0, "nothing moved before the host ticked");
        c.set_reduced_motion(true);
        assert!(p.tick(0.0), "the first look under reduced motion changes");
        assert!(p.value() < 1.0, "a tick of zero time does not jump");
        let mut frames = 0;
        let mut values = vec![p.value()];
        while p.tick(1.0 / 60.0) && frames < 60 {
            frames += 1;
            values.push(p.value());
        }
        assert_eq!(p.value(), 1.0);
        assert!(
            (3..=12).contains(&frames),
            "a {REDUCED_MOTION_FADE}s fade takes a few frames at 60 Hz, not {frames}"
        );
        values.dedup();
        assert!(
            values.len() >= 4,
            "the frames show different values: {values:?}"
        );
        assert!(!p.tick(1.0 / 60.0), "settled: no more frames");
    });
}

/// `JumpToEnd` keeps the former behavior: the value lands on the next tick.
#[test]
fn motion_player_jumps_when_the_policy_says_so() {
    with_policy(ReducedMotion::JumpToEnd, || {
        let c = MotionController::default();
        c.set_target(1.0);
        c.set_reduced_motion(true);
        let mut p = MotionPlayer::new(MotionKind::Curve, c.clone());
        assert!(p.tick(0.0));
        assert_eq!(p.value(), 1.0);
        assert!(!p.tick(0.1));
    });
}

/// A controller can pin its own policy, whatever the host published.
#[test]
fn motion_controller_policy_wins_over_the_host() {
    with_policy(ReducedMotion::ShortFade, || {
        let c = MotionController::default();
        c.set_reduced_motion_policy(ReducedMotion::JumpToEnd);
        c.set_target(1.0);
        c.set_reduced_motion(true);
        let mut p = MotionPlayer::new(MotionKind::Spring, c.clone());
        p.tick(0.0);
        assert_eq!(p.value(), 1.0);
    });
}

/// `InteractiveTransition` (state layers, drawers, FAB menus) fades too.
#[test]
fn interactive_transition_fades_under_reduced_motion() {
    with_policy(ReducedMotion::ShortFade, || {
        let mut t = InteractiveTransition::default();
        t.set_reduced_motion(true);
        t.set_target(1.0);
        assert!(t.is_active(), "a fade is in progress");
        assert!(t.value() < 1.0);
        let mut frames = 0;
        while t.tick(1.0 / 60.0) && frames < 60 {
            frames += 1;
        }
        assert_eq!(t.value(), 1.0);
        assert!((3..=12).contains(&frames), "{frames} frames");
        assert!(!t.tick(1.0 / 60.0));
    });
    with_policy(ReducedMotion::JumpToEnd, || {
        let mut t = InteractiveTransition::default();
        t.set_reduced_motion(true);
        t.set_target(1.0);
        assert!(!t.is_active());
        assert_eq!(t.value(), 1.0);
    });
}

/// The host publishes the theme's policy; `ShortFade` is what it starts with.
#[test]
fn the_published_policy_defaults_to_a_short_fade() {
    assert_eq!(ReducedMotion::default(), ReducedMotion::ShortFade);
    let theme = ThemeManager::default();
    assert_eq!(theme.reduced_motion_policy(), ReducedMotion::ShortFade);
    assert_eq!(
        theme.motion_policy(),
        iron_engine_ui::design::MotionPolicy::FollowSystem
    );
}
