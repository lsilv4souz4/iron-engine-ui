//! An indeterminate `Md3ProgressIndicator`
//! asks for frames while on screen and stops (`tick` returns `false`, without
//! advancing the animation) when it was painted outside the clip. The gate lives only in the
//! progress indicator bound to `ProgressController`; the types
//! `Md3LinearProgress` and `Md3CircularProgress` keep the API (they are `Copy`).

use iron_engine_ui::core::theme::ThemeManager;
use iron_engine_ui::core::widget::Widget;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;

type R = Result<(), String>;

fn check(cond: bool, msg: impl Into<String>) -> R {
    if cond {
        Ok(())
    } else {
        Err(msg.into())
    }
}

/// Widget rectangle on screen.
fn bounds() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 120.0, 40.0)
}

/// Clip that covers the widget (visible).
fn clip_visible() -> LayoutRect {
    LayoutRect::new(0.0, 0.0, 800.0, 600.0)
}

/// Clip far from the widget (scrolled out of the viewport).
fn clip_offscreen() -> LayoutRect {
    LayoutRect::new(900.0, 900.0, 10.0, 10.0)
}

fn paint<W: Widget>(w: &W, clip: LayoutRect) {
    let theme = ThemeManager::default();
    let mut out: Vec<GpuPrimitiveInstance> = Vec::new();
    w.render(bounds(), clip, &theme, &mut out);
}

/// Controller in indeterminate mode and running, before creating the indicator
/// (so the first `tick` sees no state change).
fn running_controller() -> ProgressController {
    let c = ProgressController::default();
    c.set_indeterminate(true);
    c.set_running(true);
    c
}

#[test]
fn linear_progress_offscreen_does_not_tick() -> R {
    let mut w = Md3ProgressIndicator::linear(running_controller());
    paint(&w, clip_offscreen());
    check(
        !w.tick(0.016),
        "off-screen linear indicator must not advance",
    )?;
    check(!w.tick(0.016), "second off-screen tick must also stay idle")
}

#[test]
fn circular_progress_offscreen_does_not_tick() -> R {
    let mut w = Md3ProgressIndicator::circular(running_controller());
    paint(&w, clip_offscreen());
    check(
        !w.tick(0.016),
        "off-screen circular indicator must not advance",
    )
}

#[test]
fn linear_progress_visible_keeps_animating() -> R {
    let mut w = Md3ProgressIndicator::linear(running_controller());
    paint(&w, clip_visible());
    check(w.tick(0.016), "visible linear indicator must animate")
}

#[test]
fn circular_progress_visible_keeps_animating() -> R {
    let mut w = Md3ProgressIndicator::circular(running_controller());
    paint(&w, clip_visible());
    check(w.tick(0.016), "visible circular indicator must animate")
}

#[test]
fn linear_progress_resumes_when_visible_again() -> R {
    let mut w = Md3ProgressIndicator::linear(running_controller());
    paint(&w, clip_offscreen());
    check(!w.tick(0.016), "off-screen: idle")?;
    paint(&w, clip_visible());
    check(w.tick(0.016), "back on screen: must resume the animation")
}
