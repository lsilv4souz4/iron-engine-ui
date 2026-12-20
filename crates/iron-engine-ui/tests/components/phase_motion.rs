//! `Md3PhaseMotion`: the phases in order, what starts a run and the end.
use iron_engine_ui::core::widget::tick_child;
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;

fn phases() -> [Phase; 3] {
    let linear = |phase: Phase| phase.with_ease(Ease::linear()).with_duration(0.2);
    [
        linear(Phase::new()),
        linear(Phase::new().with_scale(1.5).with_offset(0.0, -20.0)),
        linear(Phase::new().with_opacity(0.5)),
    ]
}

/// Vertical offset and opacity on screen, for a 100 x 40 box.
fn seen(motion: &Md3PhaseMotion) -> (f32, f32, f32) {
    let m = motion.paint_transform(LayoutRect::new(0.0, 0.0, 100.0, 40.0));
    let center = m.point(50.0, 20.0);
    (m.0[0], center[1] - 20.0, motion.paint_opacity())
}

fn near(a: (f32, f32, f32), b: (f32, f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.1 && (a.2 - b.2).abs() < 0.01
}

fn play(motion: &mut Md3PhaseMotion, seconds: f32) {
    for _ in 0..(seconds * 100.0).round() as u32 {
        tick_child(motion, 0.01);
    }
}

fn ready(mut motion: Md3PhaseMotion, theme: &ThemeManager) -> Md3PhaseMotion {
    let mut ctx = CssContext::new(400.0, 300.0);
    ctx.motion = theme.motion();
    motion.layout(&mut LayoutEngine::new(), &ctx);
    motion
}

#[test]
fn a_change_visits_every_phase_in_order_and_rests() {
    let sent = Signal::new(0);
    let mut motion = ready(
        Md3PhaseMotion::new(Md3Text::new("Sent"), phases()).on_change(move || sent.get()),
        &ThemeManager::default(),
    );
    play(&mut motion, 0.1);
    assert!(near(seen(&motion), (1.0, 0.0, 1.0)) && !motion.is_running());
    sent.set(1);
    assert!(!motion.tick_idle(), "the change wakes it");
    play(&mut motion, 0.1);
    assert!(
        near(seen(&motion), (1.25, -10.0, 1.0)),
        "{:?}",
        seen(&motion)
    );
    assert_eq!(motion.phase(), 1);
    play(&mut motion, 0.1);
    assert!(
        near(seen(&motion), (1.5, -20.0, 1.0)),
        "{:?}",
        seen(&motion)
    );
    play(&mut motion, 0.2);
    assert!(near(seen(&motion), (1.0, 0.0, 0.5)), "{:?}", seen(&motion));
    play(&mut motion, 0.3);
    assert!(near(seen(&motion), (1.0, 0.0, 1.0)), "{:?}", seen(&motion));
    assert!(!motion.is_running() && motion.phase() == 0);
    play(&mut motion, 0.05);
    assert!(motion.tick_idle(), "and costs nothing at rest");
}

#[test]
fn a_condition_repeats_and_the_last_run_finishes() {
    let on = Signal::new(true);
    let mut motion = ready(
        Md3PhaseMotion::new(Md3Text::new("Live"), phases()).while_active(move || on.get()),
        &ThemeManager::default(),
    );
    play(&mut motion, 1.5);
    assert!(motion.is_running());
    on.set(false);
    play(&mut motion, 0.7);
    assert!(!motion.is_running() && near(seen(&motion), (1.0, 0.0, 1.0)));
}

#[test]
fn reduced_motion_keeps_the_place_and_changes_only_the_opacity() {
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    let mut motion = ready(Md3PhaseMotion::new(Md3Text::new("Sent"), phases()), &theme);
    motion.run();
    let mut least = 1.0f32;
    for _ in 0..200 {
        tick_child(&mut motion, 0.01);
        let (scale, y, opacity) = seen(&motion);
        assert!(near((scale, y, 1.0), (1.0, 0.0, 1.0)));
        least = least.min(opacity);
    }
    assert!(least < 0.8 && !motion.is_running(), "{least}");
}
