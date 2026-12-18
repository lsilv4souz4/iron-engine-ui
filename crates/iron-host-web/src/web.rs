//! The wasm32 implementation of the browser host glue.
use iron_engine_core::core::diagnostics::UiDiagnostics;
use iron_engine_core::time::{set_clock_source, set_wall_clock, ClockSource, Duration};
use iron_host_winit::log::{set_log_sink, LogLevel};
use iron_host_winit::WinitApp;
use std::cell::RefCell;
use std::sync::{Arc, Once};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// `performance.now()`: milliseconds since the page's time origin.
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn performance_now() -> f64;
}

/// Fixed-origin monotonic clock over `performance.now()`.
struct PageClock;
impl ClockSource for PageClock {
    fn now(&self) -> Duration {
        Duration::from_secs_f64((performance_now() / 1000.0).max(0.0))
    }
}

fn wall_clock() -> Duration {
    Duration::from_secs_f64((js_sys::Date::now() / 1000.0).max(0.0))
}

fn console_sink(level: LogLevel, message: &str) {
    let text = JsValue::from_str(message);
    match level {
        LogLevel::Info => web_sys::console::log_1(&text),
        LogLevel::Warn => web_sys::console::warn_1(&text),
    }
}

/// A warning through the host log (the console, and the telemetry of an app
/// that records it).
pub(crate) fn warn(message: &str) {
    iron_host_winit::log::emit(LogLevel::Warn, format_args!("{message}"));
}

/// Console warning for a one-time installer that was turned down.
fn refused(what: &str, was_refused: bool, consequence: &str) {
    if was_refused {
        console_sink(
            LogLevel::Warn,
            &format!("[iron] {what} was already installed or in use: {consequence}"),
        );
    }
}

static INIT: Once = Once::new();

/// Installs everything the page must provide, once. Idempotent; call it before
/// building the app (text measured before the font is registered would use no
/// face at all).
pub fn init() {
    INIT.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&JsValue::from_str(&format!("[iron] panic: {info}")));
            crate::notice::on_panic(&info.to_string());
        }));
        // Panics and the page's uncaught errors are kept as faults
        // (the MCP `read_logs` shows them), the console still gets them.
        iron_engine_runtime::observe::capture_panics();
        install_error_listeners();
        // Each installer takes effect once. A refusal means
        // someone installed (or used) it first, so the page works with what
        // is there; it says so on the console instead of failing silently.
        refused(
            "the page clock",
            set_clock_source(Arc::new(PageClock)).is_err(),
            "time was read before `init()` (build the app after it): timers and animations run on a clock stuck at zero",
        );
        refused(
            "the wall clock",
            set_wall_clock(wall_clock).is_err(),
            "`unix_time()` keeps the earlier source",
        );
        refused(
            "the task spawner",
            iron_engine_core::core::conductor::set_local_spawner(|task| {
                wasm_bindgen_futures::spawn_local(task)
            })
            .is_err(),
            "async work uses the earlier spawner",
        );
        // Compute jobs run in slices between the page's own tasks.
        let yield_refused = iron_engine_core::core::conductor::set_yield_scheduler(|job| {
            let callback = Closure::once(job);
            let armed = web_sys::window().is_some_and(|window| {
                window
                    .set_timeout_with_callback_and_timeout_and_arguments_0(
                        callback.as_ref().unchecked_ref(),
                        0,
                    )
                    .is_ok()
            });
            if armed {
                callback.forget();
            }
        })
        .is_err();
        refused(
            "the yield scheduler",
            yield_refused,
            "compute jobs use the earlier scheduler",
        );
        refused(
            "the console log sink",
            set_log_sink(console_sink).is_err(),
            "host messages go to the sink installed earlier",
        );
        // Text fonts: Geist and Roboto come from the engine's
        // `font-geist`/`font-roboto` features, enabled by this crate.
        // Emoji and scripts those faces lack (CJK, ...) are drawn by
        // the browser's own Canvas 2D text, with the system emoji font.
        refused(
            "the emoji and script rasterizer",
            iron_engine_core::text::install_cluster_rasterizer(Arc::new(
                iron_platform_web::CanvasClusterRasterizer,
            ))
            .is_err(),
            "emoji and scripts the fonts lack use the earlier rasterizer",
        );
        if let Err(error) = iron_platform_web::install_paste_listener() {
            console_sink(LogLevel::Warn, &format!("[iron] paste listener: {error}"));
        }
    });
}

iron_thread_store::thread_store! {
    static PROBE: RefCell<Option<UiDiagnostics>> = const { RefCell::new(None) };
    /// Set by the first start: a page runs one app, for its whole life.
    static STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Times the page's UI timeout fired and woke the app.
    static TIMER_WAKEUPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Initializes the host, attaches the frame probe and hands the app to the
/// browser's event loop. Returns at once: winit's `spawn_app` keeps the app
/// alive on the page's event loop.
///
/// A page runs one app: a second call is refused before anything is
/// installed (no listener, no accessibility button) and the probe keeps
/// reading the first app.
pub fn run(app: WinitApp) -> Result<(), Box<dyn std::error::Error>> {
    try_run(app).map_err(Into::into)
}

/// Like [`run`], with the typed host error.
pub fn try_run(app: WinitApp) -> Result<(), iron_host_winit::HostError> {
    // Refuse before installing anything. The event loop cannot be
    // created twice on a page, so a second start would only have left a
    // second set of listeners and a second activation button behind.
    if STARTED.with(|started| started.replace(true)) {
        return Err(iron_host_winit::HostError::AlreadyRunning);
    }
    init();
    crate::notice::check_webgpu();
    let diagnostics = UiDiagnostics::new(256);
    // The hidden text input follows the engine's text
    // focus; the accessibility mirror is built on demand (see `a11y`).
    let handle = app.main_handle();
    let ime = crate::ime_bridge::observer(handle.clone());
    let timers = timer_arm(handle.clone());
    crate::file_drop::install(handle.clone());
    crate::pointer_position::install();
    install_saved_state_listeners();
    let (switch, semantics) = crate::a11y::install(handle);
    let mut app = app;
    // Frame captures for test drivers where the surface cannot be
    // copied (WebGL): the canvas is read right after the frame is presented.
    app.set_presented_frame_reader(Box::new(read_canvas));
    let result = app
        .with_diagnostics(diagnostics.clone())
        .with_ime_observer(ime)
        .with_semantics_observer(switch, semantics)
        .with_timer_arm(timers)
        .with_gpu_failure_observer(crate::notice::gpu_failure_observer())
        .try_run();
    // The probe reads this app only once it runs.
    if result.is_ok() {
        PROBE.with(|slot| *slot.borrow_mut() = Some(diagnostics));
    }
    result
}

/// UI timers (`MainHandle::run_after`, `interval`) on the page: one
/// `setTimeout` for the earliest deadline, re-armed only when it changes.
/// The callback is a single JS closure created here, once; it only wakes the
/// `MainHandle`, and the drain runs the due timers. No timer, no timeout.
fn timer_arm(
    handle: iron_engine_core::core::conductor::MainHandle,
) -> Box<dyn FnMut(Option<Duration>)> {
    use std::cell::Cell;
    use std::rc::Rc;
    // (timeout id, target in page milliseconds) of the armed timeout.
    let armed: Rc<Cell<Option<(i32, f64)>>> = Rc::new(Cell::new(None));
    let fired = armed.clone();
    let callback = Closure::<dyn FnMut()>::new(move || {
        fired.set(None);
        TIMER_WAKEUPS.with(|count| count.set(count.get().wrapping_add(1)));
        handle.wake();
    });
    Box::new(move |delay| {
        let Some(window) = web_sys::window() else {
            return;
        };
        // Rounded up: a timeout that fires early would find nothing due.
        let wait_ms = delay.map(|d| (d.as_secs_f64() * 1000.0).ceil());
        let target = wait_ms.map(|ms| performance_now() + ms);
        if let (Some((_, at)), Some(target)) = (armed.get(), target) {
            if (at - target).abs() < 1.0 {
                return; // same deadline: keep the armed timeout
            }
        }
        if let Some((id, _)) = armed.take() {
            window.clear_timeout_with_handle(id);
        }
        if let (Some(ms), Some(target)) = (wait_ms, target) {
            let ms = if ms >= f64::from(i32::MAX) {
                i32::MAX
            } else {
                ms as i32
            };
            if let Ok(id) = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                ms,
            ) {
                armed.set(Some((id, target)));
            }
        }
    })
}

/// Engine counters as JSON: `{"running":true,"redraw_requests":..,"frames":..,
/// "submits":..,"layout_calls":..,"layout_solves":..,"active_ticks":..,
/// "text_bytes_emitted":..,"timer_wakeups":..}`. All counters only grow; two
/// reads with no change in between mean the page did no engine work (a timer
/// that wakes the app shows in `timer_wakeups`). Before an app runs the
/// answer is `{"running":false}`: that is not rest, there is nothing to
/// read. Exported to JS as `iron_probe_json`.
#[wasm_bindgen]
pub fn iron_probe_json() -> String {
    PROBE.with(|slot| match &*slot.borrow() {
        Some(d) => {
            let c = d.frame_counters();
            format!(
                "{{\"running\":true,\"redraw_requests\":{},\"frames\":{},\"submits\":{},\"layout_calls\":{},\"layout_solves\":{},\"active_ticks\":{},\"text_bytes_emitted\":{},\"timer_wakeups\":{}}}",
                c.redraw_requests,
                c.frames,
                c.submits,
                c.work.layout_calls,
                c.work.layout_solves,
                c.work.active_ticks,
                c.work.text_bytes_emitted,
                TIMER_WAKEUPS.with(std::cell::Cell::get)
            )
        }
        None => "{\"running\":false}".to_owned(),
    })
}

type ErrorListener = Closure<dyn FnMut(web_sys::Event)>;

iron_thread_store::thread_store! {
    static ERROR_LISTENERS: RefCell<Vec<ErrorListener>> = const { RefCell::new(Vec::new()) };
}

/// The page's uncaught exceptions (`error`, such as wasm-bindgen's
/// "closure invoked recursively or after being dropped") and unhandled
/// promise rejections become `js_error` / `js_rejection` faults.
fn install_error_listeners() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let on_error: ErrorListener = Closure::new(|event: web_sys::Event| {
        let message = match event.dyn_ref::<web_sys::ErrorEvent>() {
            Some(e) => format!("{} at {}:{}", e.message(), e.filename(), e.lineno()),
            None => event.type_(),
        };
        iron_engine_runtime::observe::record_fault("js_error", message);
    });
    let on_rejection: ErrorListener = Closure::new(|event: web_sys::Event| {
        let reason = event
            .dyn_ref::<web_sys::PromiseRejectionEvent>()
            .map(|e| e.reason())
            .map(|r| {
                r.as_string()
                    .or_else(|| {
                        js_sys::Reflect::get(&r, &"message".into())
                            .ok()?
                            .as_string()
                    })
                    .unwrap_or_else(|| format!("{r:?}"))
            })
            .unwrap_or_default();
        iron_engine_runtime::observe::record_fault("js_rejection", reason);
    });
    for (name, listener) in [("error", on_error), ("unhandledrejection", on_rejection)] {
        if window
            .add_event_listener_with_callback(name, listener.as_ref().unchecked_ref())
            .is_ok()
        {
            ERROR_LISTENERS.with(|l| l.borrow_mut().push(listener));
        }
    }
}

/// The page may be discarded or closed without another event once
/// it is hidden, so the app's saved state (`WinitApp::with_saved_state`) is
/// written when the page stops being visible (`visibilitychange` to hidden)
/// and on `pagehide` (the usual page lifecycle advice for the web).
/// `localStorage` is synchronous: the write ends before the handler returns.
/// Unchanged state is not written again. Two closures, created once.
fn install_saved_state_listeners() {
    use iron_engine_core::core::saved_state::{save, SaveMode};
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let hidden_document = document.clone();
    let on_visibility: ErrorListener = Closure::new(move |_: web_sys::Event| {
        if hidden_document.hidden() {
            let _ = save(SaveMode::Blocking);
        }
    });
    let on_pagehide: ErrorListener = Closure::new(|_: web_sys::Event| {
        let _ = save(SaveMode::Blocking);
    });
    let target_document: &web_sys::EventTarget = document.as_ref();
    let target_window: &web_sys::EventTarget = window.as_ref();
    for (target, name, listener) in [
        (target_document, "visibilitychange", on_visibility),
        (target_window, "pagehide", on_pagehide),
    ] {
        if target
            .add_event_listener_with_callback(name, listener.as_ref().unchecked_ref())
            .is_ok()
        {
            SAVED_STATE_LISTENERS.with(|l| l.borrow_mut().push(listener));
        }
    }
}

iron_thread_store::thread_store! {
    static SAVED_STATE_LISTENERS: RefCell<Vec<ErrorListener>> = const { RefCell::new(Vec::new()) };
}

/// The engine canvas as `(width, height, RGBA8)`, drawn into a 2D canvas
/// right after the frame was presented (the drawing buffer is still there).
fn read_canvas() -> Result<(u32, u32, Vec<u8>), iron_host_winit::PresentedFrameReadError> {
    use iron_host_winit::PresentedFrameReadError as ReadError;
    let scratch = |message: &str| ReadError::Scratch(message.to_owned());
    let canvas: web_sys::HtmlCanvasElement = iron_platform_web::find_canvas()
        .ok_or(ReadError::SurfaceMissing)?
        .dyn_into()
        .map_err(|_| ReadError::SurfaceMissing)?;
    let (width, height) = (canvas.width(), canvas.height());
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or(ReadError::SurfaceMissing)?;
    let copy: web_sys::HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(|e| ReadError::Scratch(format!("{e:?}")))?
        .dyn_into()
        .map_err(|_| scratch("no canvas element"))?;
    copy.set_width(width);
    copy.set_height(height);
    let context: web_sys::CanvasRenderingContext2d = copy
        .get_context("2d")
        .map_err(|e| ReadError::Scratch(format!("{e:?}")))?
        .ok_or_else(|| scratch("no 2d context"))?
        .dyn_into()
        .map_err(|_| scratch("not a 2d context"))?;
    context
        .draw_image_with_html_canvas_element(&canvas, 0.0, 0.0)
        .map_err(|e| ReadError::Read(format!("{e:?}")))?;
    let data = context
        .get_image_data(0.0, 0.0, f64::from(width), f64::from(height))
        .map_err(|e| ReadError::Read(format!("{e:?}")))?;
    Ok((width, height, data.data().0))
}
