//! The error screen of an unrecoverable GPU, through the host's
//! own event path with a mock platform in place of the window.
use super::*;
use iron_engine_core::core::widget::FlexContainer;
use winit::event::{DeviceId, TouchPhase};

fn exhausted_app() -> Result<WinitApp, &'static str> {
    let mut app = WinitApp::new("Failure", 400, 300).with_root(FlexContainer::col());
    app.main_window_id = Some(WindowId::from(1));
    app.scale_factor = 2.0;
    app.width = 800;
    app.height = 600;
    let generation = app
        .gpu_recovery
        .begin_attempt(iron_engine_core::time::Instant::now())
        .ok_or("startup")?;
    assert!(app
        .gpu_recovery
        .mark_ready(generation, iron_engine_core::time::Instant::now()));
    assert!(app.simulate_gpu_exhausted());
    assert_eq!(
        app.gpu_recovery_snapshot().attempts,
        crate::GpuRecoveryPolicy::default().max_attempts,
        "exhausted through the policy's attempts"
    );
    app.service_gpu_recovery();
    assert_eq!(
        app.gpu_recovery_snapshot().status,
        crate::GpuRecoveryStatus::Exhausted
    );
    Ok(app)
}

fn pixel(frame: &iron_platform::mock::PresentedPixels, x: f32, y: f32) -> Option<[u8; 4]> {
    let (x, y) = (x as usize, y as usize);
    let i = (y * frame.width as usize + x) * 4;
    frame
        .rgba
        .get(i..i + 4)
        .and_then(|p| <[u8; 4]>::try_from(p).ok())
}

#[test]
fn an_exhausted_gpu_shows_the_error_screen_and_its_button_retries() -> Result<(), &'static str> {
    let (services, mock) = iron_platform::mock::MockPlatform::services();
    let mut app = exhausted_app()?;
    assert!(app.failure_screen_showing());
    // Nothing is drawn until the window asks for it.
    app.watch_failure_screen(services.window.as_ref());
    assert_eq!(mock.present_count(), 0);
    assert!(app.failure_screen_event(&WindowEvent::RedrawRequested, services.window.as_ref()));
    let frame = mock.presented_pixels().ok_or("a frame")?;
    assert_eq!((frame.width, frame.height), (800, 600));
    assert_eq!(frame.rgba.len(), 800 * 600 * 4);
    let colors = failure_screen::FailureColors::of(&app.theme_manager);
    let rgb = |c: iron_engine_core::scene::canvas::CanvasColor| [c.r, c.g, c.b, 255];
    assert_eq!(pixel(&frame, 2.0, 2.0), Some(rgb(colors.surface)));
    let button = app
        .failure_screen
        .layout
        .as_ref()
        .map(|l| l.button)
        .ok_or("layout")?;
    // Left end of the pill, clear of the label: the primary color.
    let scale = app.scale_factor;
    let (bx, by) = (
        (button.x + 12.0) * scale,
        (button.y + button.height / 2.0) * scale,
    );
    assert_eq!(pixel(&frame, bx, by), Some(rgb(colors.primary)));
    // Some text was drawn above the button.
    let title_y = app
        .failure_screen
        .layout
        .as_ref()
        .and_then(|l| l.title.first())
        .map(|l| l.rect)
        .ok_or("title")?;
    let row = (title_y.y + title_y.height / 2.0) * scale;
    // wasm32 tests run without system fonts: the title is laid out but has
    // no glyphs to draw (the screen is never shown in a browser, where
    // `present_pixels` is unsupported).
    if cfg!(not(target_arch = "wasm32")) {
        assert!(
            (0..800).any(|x| pixel(&frame, x as f32, row) != Some(rgb(colors.surface))),
            "the title has ink"
        );
    }
    // At rest the screen is not drawn again.
    app.watch_failure_screen(services.window.as_ref());
    assert_eq!(mock.present_count(), 1);
    // Input outside the button stops at the screen and retries nothing.
    let device_id = DeviceId::dummy();
    let moved = |x: f64, y: f64| WindowEvent::CursorMoved {
        device_id,
        position: winit::dpi::PhysicalPosition::new(x, y),
    };
    let press = WindowEvent::MouseInput {
        device_id,
        state: ElementState::Pressed,
        button: MouseButton::Left,
    };
    assert!(app.failure_screen_event(&moved(2.0, 2.0), services.window.as_ref()));
    assert!(app.failure_screen_event(&press, services.window.as_ref()));
    assert_eq!(
        app.gpu_recovery_snapshot().status,
        crate::GpuRecoveryStatus::Exhausted
    );
    // A press on the button starts a new attempt.
    assert!(app.failure_screen_event(
        &moved(f64::from(bx), f64::from(by)),
        services.window.as_ref()
    ));
    assert!(app.failure_screen_event(&press, services.window.as_ref()));
    assert_ne!(
        app.gpu_recovery_snapshot().status,
        crate::GpuRecoveryStatus::Exhausted
    );
    assert!(!app.failure_screen_showing());
    assert_eq!(mock.present_end_count(), 1, "the pixels leave the window");
    assert!(
        !app.failure_screen_event(&press, services.window.as_ref()),
        "input goes back to the widgets"
    );
    Ok(())
}

#[test]
fn a_touch_on_the_button_retries_and_a_new_fault_brings_the_screen_back() -> Result<(), &'static str>
{
    let (services, mock) = iron_platform::mock::MockPlatform::services();
    let mut app = exhausted_app()?;
    app.failure_screen_event(&WindowEvent::RedrawRequested, services.window.as_ref());
    let button = app
        .failure_screen
        .layout
        .as_ref()
        .map(|l| l.button)
        .ok_or("layout")?;
    let touch = WindowEvent::Touch(winit::event::Touch {
        device_id: DeviceId::dummy(),
        phase: TouchPhase::Started,
        location: winit::dpi::PhysicalPosition::new(
            f64::from((button.x + button.width / 2.0) * 2.0),
            f64::from((button.y + button.height / 2.0) * 2.0),
        ),
        force: None,
        id: 1,
    });
    assert!(app.failure_screen_event(&touch, services.window.as_ref()));
    assert_eq!(
        app.gpu_recovery_snapshot().status,
        crate::GpuRecoveryStatus::Faulted
    );
    // The retry fails again on every generation: the screen comes back and
    // is drawn again.
    assert!(fault_until_exhausted(&app, crate::GpuFault::Validation, "again") > 0);
    assert!(app.failure_screen_showing());
    app.failure_screen_event(&WindowEvent::RedrawRequested, services.window.as_ref());
    assert_eq!(mock.present_count(), 2);
    Ok(())
}

/// A platform without the capability answers `Unsupported`: the screen is
/// counted as drawn, so the loop does not ask for it again and again.
#[test]
fn a_platform_that_cannot_present_does_not_loop() -> Result<(), &'static str> {
    let stubs = iron_platform::stubs::stub_services(iron_platform::OsFamily::Linux);
    let mut app = exhausted_app()?;
    assert!(app.failure_screen_event(&WindowEvent::RedrawRequested, stubs.window.as_ref()));
    assert!(app.failure_screen.drawn.is_some());
    Ok(())
}

/// Reports `fault` with `message` on each new generation until recovery
/// gives up, as a fault that comes back on every generation does.
fn fault_until_exhausted(app: &WinitApp, fault: crate::GpuFault, message: &str) -> usize {
    let now = iron_engine_core::time::Instant::now();
    let mut generations = 0;
    while app.gpu_recovery.snapshot().status != crate::GpuRecoveryStatus::Exhausted {
        let Some(generation) = app.gpu_recovery.begin_attempt(now) else {
            break;
        };
        generations += 1;
        assert!(app.gpu_recovery.mark_ready(generation, now));
        assert!(app
            .gpu_recovery
            .report_fault_with_detail(generation, fault, message, now));
    }
    generations
}

/// The wgpu message reaches the log line, the telemetry issue and the
/// failure observer: `last fault Some(Validation)` alone could not tell a
/// surface reconfigure from an app texture.
#[test]
fn the_error_screen_reports_the_gpu_message() -> Result<(), &'static str> {
    let (services, _mock) = iron_platform::mock::MockPlatform::services();
    let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = told.clone();
    let mut app = WinitApp::new("Failure", 400, 300)
        .with_root(FlexContainer::col())
        .with_gpu_failure_observer(Box::new(move |detail| {
            sink.borrow_mut().push(detail.into())
        }));
    app.main_window_id = Some(WindowId::from(1));
    let message = "Validation Error\n\nCaused by:\n  In a set_scissor_rect command";
    let max = crate::GpuRecoveryPolicy::default().max_attempts as usize;
    assert_eq!(
        fault_until_exhausted(&app, crate::GpuFault::Validation, message),
        max + 1,
        "startup and one generation per attempt"
    );
    assert!(app.failure_screen_showing());
    app.watch_failure_screen(services.window.as_ref());
    app.watch_failure_screen(services.window.as_ref());
    let told = told.borrow();
    assert_eq!(told.len(), 1, "once per showing");
    let detail = told.first().ok_or("told")?;
    assert!(detail.contains("last fault Some(Validation)"), "{detail}");
    assert!(detail.ends_with(&format!(": {message}")), "{detail}");
    Ok(())
}

/// A single validation fault (a passing one) does not show the error
/// screen: the host discards the generation and recovery starts a new one.
#[test]
fn one_validation_fault_recovers_without_the_error_screen() -> Result<(), &'static str> {
    let mut app = WinitApp::new("Failure", 400, 300).with_root(FlexContainer::col());
    app.main_window_id = Some(WindowId::from(1));
    let now = iron_engine_core::time::Instant::now();
    let generation = app.gpu_recovery.begin_attempt(now).ok_or("startup")?;
    assert!(app.gpu_recovery.mark_ready(generation, now));
    assert!(app.gpu_recovery.report_fault_with_detail(
        generation,
        crate::GpuFault::Validation,
        "Surface::configure: Failed to wait for GPU to come idle",
        now
    ));
    assert_eq!(
        app.gpu_recovery_snapshot().status,
        crate::GpuRecoveryStatus::Faulted
    );
    assert!(!app.failure_screen_showing());
    assert!(
        app.gpu_recovery.begin_attempt(now).is_some(),
        "a new generation"
    );
    Ok(())
}
