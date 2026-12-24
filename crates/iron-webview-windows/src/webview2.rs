//! WebView2 backend (Windows). The only module of the WebView crates with `unsafe`.
//!
//! Threading: everything runs on the UI thread. WebView2 delivers its
//! completions and events through the window message loop that winit already
//! pumps, so no thread or timer is added (zero idle work).
//!
//! Window layout: the page lives in a host window of our own class
//! (`IronWebViewHost`). Embedded, it is a `WS_CHILD` of the app window placed
//! at the visible (clipped) part of the widget, and the WebView2 controller is
//! offset inside it, which clips the page to scroll containers. In own-window
//! mode the host window is top-level and the controller fills its client area.
//!
//! Safety conventions for every `unsafe` block below:
//! * COM interfaces come from WebView2 and are reference counted by the
//!   `windows` crate wrappers; we only call them on the UI thread (STA).
//! * Out-pointers (`PWSTR`, `BOOL`, enums) are initialized locals that live
//!   for the duration of the synchronous call; `PWSTR` results are freed by
//!   `take_pwstr` (CoTaskMemFree).
//! * Strings passed in are `CoTaskMemPWSTR`/`HSTRING`-backed and outlive the call.
//! * HWNDs are either created here (and destroyed here once) or borrowed
//!   from the host for the lifetime of the app window.

use iron_webview_core::{
    Backend, BlockReason, NavigationDecision, PermissionKind, Placement, Sink, SinkTarget,
    WebViewError, WebViewEvent, WebViewPolicy,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DocumentTitleChangedEventHandler,
    DownloadStartingEventHandler, HistoryChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, SourceChangedEventHandler, WebMessageReceivedEventHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IsWindow, LoadCursorW,
    RegisterClassW, SetWindowPos, ShowWindow, CW_USEDEFAULT, HWND_TOP, IDC_ARROW, SWP_NOACTIVATE,
    SW_HIDE, SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_SIZE, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_NOPARENTNOTIFY, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

const CLASS_NAME: &str = "IronWebViewHost";

/// Where the host window goes.
pub(crate) enum Host {
    /// Child of the app window (HWND as a number).
    Child(isize),
    /// Own top-level window.
    TopLevel {
        title: String,
        width: u32,
        height: u32,
    },
}

#[derive(Debug, Clone)]
enum Cmd {
    Navigate(String),
    Html(String),
    Back,
    Forward,
    Reload,
    Stop,
    Post(String),
}

#[derive(Default)]
struct Engine {
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
    pending: Vec<Cmd>,
    page: RECT,
    visible: bool,
}

/// The only way from this backend to the app. It knows whether the view is
/// closed, and from then on lets no event through: WebView2 answers its
/// creation requests late, also for a window that no longer exists.
struct Gate {
    app: Sink,
    closed: Cell<bool>,
}

impl Gate {
    fn new(app: Sink) -> Rc<Self> {
        Rc::new(Self {
            app,
            closed: Cell::new(false),
        })
    }

    fn is_closed(&self) -> bool {
        self.closed.get()
    }

    /// Closes the view for good. With `report`, the app gets `Closed` as the
    /// last event; a second call does nothing.
    fn close(&self, report: bool) {
        if !self.closed.replace(true) && report {
            self.app.emit(WebViewEvent::Closed);
        }
    }
}

impl SinkTarget for Gate {
    fn emit(&self, event: WebViewEvent) {
        if !self.is_closed() {
            self.app.emit(event);
        }
    }

    fn decide(&self, url: &str) -> NavigationDecision {
        self.app.decide(url)
    }

    fn visit_policy(&self, f: &mut dyn FnMut(&WebViewPolicy)) -> bool {
        self.app.with_policy(|policy| f(policy)).is_some()
    }
}

/// Per host window: who to tell about size and destruction.
struct HostEntry {
    engine: Weak<RefCell<Engine>>,
    gate: Rc<Gate>,
    top_level: bool,
}

iron_thread_store::thread_store! {
    static HOSTS: RefCell<HashMap<isize, HostEntry>> = RefCell::new(HashMap::new());
    static CLASS_READY: Cell<bool> = const { Cell::new(false) };
}

pub(crate) struct WebView2Backend {
    hwnd: HWND,
    engine: Rc<RefCell<Engine>>,
    /// The next `data:` navigation is the app's own HTML.
    expect_html: Rc<Cell<bool>>,
    top_level: bool,
    /// Whether the view is closed; every event goes through it.
    gate: Rc<Gate>,
}

fn os_error(context: &str, error: windows::core::Error) -> WebViewError {
    WebViewError::Os(format!("{context}: {error}"))
}

/// Fails with [`WebViewError::RuntimeMissing`] when no Evergreen/fixed runtime is installed.
fn check_runtime() -> Result<String, WebViewError> {
    let mut version = PWSTR::null();
    // SAFETY: `version` is a valid out-pointer for the synchronous call; the
    // string it receives is freed by `take_pwstr`.
    let result =
        unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) };
    let text = take_pwstr(version);
    match result {
        Ok(()) if !text.is_empty() => Ok(text),
        Ok(()) => Err(WebViewError::RuntimeMissing("no version".to_owned())),
        Err(error) => Err(WebViewError::RuntimeMissing(error.message())),
    }
}

/// Registers the host window class once per thread (the class is process
/// wide; a second registration fails harmlessly).
fn ensure_class() -> Result<windows::Win32::Foundation::HINSTANCE, WebViewError> {
    // SAFETY: null module name returns the handle of the current executable.
    let module =
        unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(|e| os_error("GetModuleHandleW", e))?;
    let instance = windows::Win32::Foundation::HINSTANCE(module.0);
    if !CLASS_READY.with(Cell::get) {
        let name = HSTRING::from(CLASS_NAME);
        let class = WNDCLASSW {
            lpfnWndProc: Some(host_proc),
            hInstance: instance,
            lpszClassName: PCWSTR(name.as_ptr()),
            // SAFETY: loading a stock system cursor, no module needed.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            ..Default::default()
        };
        // SAFETY: `class` and the class name (`name`) outlive the call; the
        // window procedure is a valid `extern "system"` function.
        unsafe { RegisterClassW(&class) };
        CLASS_READY.with(|c| c.set(true));
    }
    Ok(instance)
}

/// Window procedure of the host windows: resizes the page of top-level
/// windows and reports their destruction.
extern "system" fn host_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let key = hwnd.0 as isize;
    match msg {
        WM_SIZE => {
            let engine = HOSTS.with(|h| {
                h.borrow()
                    .get(&key)
                    .filter(|e| e.top_level)
                    .and_then(|e| e.engine.upgrade())
            });
            if let Some(engine) = engine {
                if let Ok(mut engine) = engine.try_borrow_mut() {
                    let mut rect = RECT::default();
                    // SAFETY: `hwnd` is the live window receiving this message.
                    if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                        engine.page = rect;
                        if let Some(controller) = &engine.controller {
                            // SAFETY: controller of this window, UI thread.
                            let _ = unsafe { controller.SetBounds(rect) };
                        }
                    }
                }
            }
        }
        WM_CLOSE => {
            // SAFETY: destroying the window this procedure belongs to.
            let _ = unsafe { DestroyWindow(hwnd) };
            return LRESULT(0);
        }
        WM_DESTROY => {
            let entry = HOSTS.with(|h| h.borrow_mut().remove(&key));
            if let Some(entry) = entry {
                if let Some(engine) = entry.engine.upgrade() {
                    if let Ok(mut engine) = engine.try_borrow_mut() {
                        if let Some(controller) = engine.controller.take() {
                            // SAFETY: closing the controller of the window being destroyed.
                            let _ = unsafe { controller.Close() };
                        }
                        engine.webview = None;
                    }
                }
                entry.gate.close(entry.top_level);
            }
        }
        _ => {}
    }
    // SAFETY: default handling with the arguments we received.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Folder of the WebView2 user data (cookies, cache) of this executable:
/// `%LOCALAPPDATA%\IronEngineUI\WebView2\<exe>`. Profiles are subfolders
/// managed by WebView2.
/// Without `LOCALAPPDATA` (or the executable name) there is no safe place for
/// the data, so the view fails with a clear error instead of falling back to
/// the WebView2 default folder next to the executable.
fn user_data_folder() -> Result<String, WebViewError> {
    let exe = std::env::current_exe().map_err(|e| WebViewError::Os(format!("current_exe: {e}")))?;
    let name = exe.file_stem().map(|s| s.to_string_lossy().into_owned());
    user_data_folder_from(std::env::var_os("LOCALAPPDATA"), name)
}

/// Pure decision of [`user_data_folder`]: takes the value of `LOCALAPPDATA`
/// and the executable name as the caller read them.
fn user_data_folder_from(
    base: Option<std::ffi::OsString>,
    exe_stem: Option<String>,
) -> Result<String, WebViewError> {
    let Some(base) = base else {
        return Err(WebViewError::Os(
            "LOCALAPPDATA is not set: cannot choose the WebView2 user data folder".to_owned(),
        ));
    };
    let Some(name) = exe_stem else {
        return Err(WebViewError::Os(
            "the executable has no name: cannot choose the WebView2 user data folder".to_owned(),
        ));
    };
    let mut path = std::path::PathBuf::from(base);
    path.push("IronEngineUI");
    path.push("WebView2");
    path.push(name);
    Ok(path.to_string_lossy().into_owned())
}

/// Pure decision of the permission answer: `true` only when the origin
/// could be read and the policy grants it. An origin that cannot be read is
/// denied, so the engine's default prompt never appears.
fn permission_granted(
    uri: windows::core::Result<String>,
    grant: impl FnOnce(&str) -> bool,
) -> bool {
    match uri {
        Ok(uri) => grant(&uri),
        Err(_) => false,
    }
}

/// Profile names reach the file system: keep `[A-Za-z0-9_-]`, at most 64.
fn profile_name(policy: &WebViewPolicy) -> String {
    let name: String = policy
        .storage_profile
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect();
    if name.is_empty() {
        "default".to_owned()
    } else {
        name
    }
}

impl WebView2Backend {
    pub(crate) fn create(
        sink: Sink,
        policy: &WebViewPolicy,
        host: Host,
    ) -> Result<Self, WebViewError> {
        // SAFETY: initializes COM for this (UI) thread as STA. winit already
        // did it (OleInitialize), in which case this returns S_FALSE or
        // RPC_E_CHANGED_MODE; both are fine and the call is never unbalanced
        // in a harmful way (COM stays initialized for the thread's lifetime).
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        check_runtime()?;
        let instance = ensure_class()?;
        let class = HSTRING::from(CLASS_NAME);
        let (hwnd, top_level) = match host {
            Host::Child(parent) => {
                let parent = HWND(parent as *mut core::ffi::c_void);
                // SAFETY: `parent` is the live app window (borrowed from the
                // host); the class is registered; strings outlive the call.
                let hwnd = unsafe {
                    CreateWindowExW(
                        WS_EX_NOPARENTNOTIFY,
                        &class,
                        &HSTRING::new(),
                        WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                        0,
                        0,
                        1,
                        1,
                        Some(parent),
                        None,
                        Some(instance),
                        None,
                    )
                }
                .map_err(|e| os_error("CreateWindowExW (child)", e))?;
                (hwnd, false)
            }
            Host::TopLevel {
                title,
                width,
                height,
            } => {
                let w = i32::try_from(width.clamp(200, 16_000)).unwrap_or(800);
                let h = i32::try_from(height.clamp(150, 16_000)).unwrap_or(600);
                // SAFETY: top-level window of our class; strings outlive the call.
                let hwnd = unsafe {
                    CreateWindowExW(
                        Default::default(),
                        &class,
                        &HSTRING::from(title.as_str()),
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
                        CW_USEDEFAULT,
                        CW_USEDEFAULT,
                        w,
                        h,
                        None,
                        None,
                        Some(instance),
                        None,
                    )
                }
                .map_err(|e| os_error("CreateWindowExW (top-level)", e))?;
                (hwnd, true)
            }
        };
        let gate = Gate::new(sink);
        let engine = Rc::new(RefCell::new(Engine {
            visible: top_level,
            ..Engine::default()
        }));
        if top_level {
            let mut rect = RECT::default();
            // SAFETY: window created above.
            if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                engine.borrow_mut().page = rect;
            }
        }
        HOSTS.with(|h| {
            h.borrow_mut().insert(
                hwnd.0 as isize,
                HostEntry {
                    engine: Rc::downgrade(&engine),
                    gate: gate.clone(),
                    top_level,
                },
            )
        });
        let backend = Self {
            hwnd,
            engine,
            expect_html: Rc::new(Cell::new(false)),
            top_level,
            gate,
        };
        backend.start_environment(policy.clone())?;
        Ok(backend)
    }

    /// Asynchronous start: environment, then controller, then settings and
    /// event handlers. Commands issued meanwhile wait in `pending`.
    fn start_environment(&self, policy: WebViewPolicy) -> Result<(), WebViewError> {
        let engine = Rc::downgrade(&self.engine);
        let hwnd = self.hwnd;
        let expect_html = self.expect_html.clone();
        let gate = self.gate.clone();
        let sink = Sink::new(gate.clone());
        let error_sink = sink.clone();
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |result, environment| {
                let environment = match (result, environment) {
                    (Ok(()), Some(environment)) => environment,
                    (Err(error), _) => {
                        sink.emit(WebViewEvent::Error(os_error("environment", error)));
                        return Ok(());
                    }
                    (Ok(()), None) => {
                        sink.emit(WebViewEvent::Error(WebViewError::Os(
                            "environment: none".to_owned(),
                        )));
                        return Ok(());
                    }
                };
                if !gate.is_closed() {
                    create_controller(environment, hwnd, engine, gate, policy, expect_html);
                }
                Ok(())
            },
        ));
        let path = user_data_folder().inspect_err(|error| {
            error_sink.emit(WebViewEvent::Error(error.clone()));
        })?;
        let folder = CoTaskMemPWSTR::from(path.as_str());
        let folder_ptr = *folder.as_ref().as_pcwstr();
        // SAFETY: `folder` outlives the call; the handler is a live COM object
        // that WebView2 keeps until it calls it on this thread.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                folder_ptr,
                None::<&ICoreWebView2EnvironmentOptions>,
                &handler,
            )
        }
        .map_err(|e| {
            let error = os_error("CreateCoreWebView2EnvironmentWithOptions", e);
            error_sink.emit(WebViewEvent::Error(error.clone()));
            error
        })
    }

    fn with_engine(&self, cmd: Cmd) {
        if self.gate.is_closed() {
            return;
        }
        let Ok(mut engine) = self.engine.try_borrow_mut() else {
            return;
        };
        match engine.webview.clone() {
            Some(webview) => {
                drop(engine);
                run(
                    &webview,
                    &self.expect_html,
                    &Sink::new(self.gate.clone()),
                    cmd,
                );
            }
            None => engine.pending.push(cmd),
        }
    }
}

fn create_controller(
    environment: ICoreWebView2Environment,
    hwnd: HWND,
    engine: Weak<RefCell<Engine>>,
    gate: Rc<Gate>,
    policy: WebViewPolicy,
    expect_html: Rc<Cell<bool>>,
) {
    let sink = Sink::new(gate.clone());
    let handler_sink = sink.clone();
    let handler_policy = policy.clone();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |result, controller| {
            let controller = match (result, controller) {
                (Ok(()), Some(controller)) => controller,
                (Err(error), _) => {
                    handler_sink.emit(WebViewEvent::Error(os_error("controller", error)));
                    return Ok(());
                }
                (Ok(()), None) => return Ok(()),
            };
            let Some(engine) = engine.upgrade().filter(|_| !gate.is_closed()) else {
                // The view was closed or dropped while starting.
                // SAFETY: closing the controller nobody owns any more.
                let _ = unsafe { controller.Close() };
                return Ok(());
            };
            if let Err(error) = configure(
                &controller,
                &handler_sink,
                &handler_policy,
                &expect_html,
                &engine,
            ) {
                handler_sink.emit(WebViewEvent::Error(error));
            }
            Ok(())
        },
    ));
    // Storage per profile and private mode need Environment10 (SDK 1.0.1185+).
    // `plan_controller` decides the way and never lets an ephemeral request
    // fall into a plain (disk-backed) controller.
    let env10 = environment.cast::<ICoreWebView2Environment10>().ok();
    let options = env10.as_ref().and_then(|env10| {
        // SAFETY: creating an options object on a live environment.
        unsafe { env10.CreateCoreWebView2ControllerOptions() }.ok()
    });
    let private_set = options.as_ref().is_some_and(|options| {
        let name = CoTaskMemPWSTR::from(profile_name(&policy).as_str());
        // SAFETY: `name` outlives the call; options is live.
        let named = unsafe { options.SetProfileName(*name.as_ref().as_pcwstr()) }.is_ok();
        // SAFETY: options is live.
        let private = unsafe { options.SetIsInPrivateModeEnabled(policy.ephemeral) }.is_ok();
        // A refused profile name is tolerated for a persistent view (default
        // profile); a refused private flag never is for an ephemeral one.
        private && (named || !policy.ephemeral)
    });
    let plan = plan_controller(
        policy.ephemeral,
        env10.is_some(),
        options.is_some(),
        private_set,
    );
    let result = match (plan, env10, options) {
        (ControllerPlan::Refuse(reason), _, _) => {
            // No controller is created: the view stays unusable, loudly.
            sink.emit(WebViewEvent::Error(WebViewError::Os(reason.to_owned())));
            return;
        }
        (ControllerPlan::WithOptions, Some(env10), Some(options)) => {
            // SAFETY: `hwnd` is our host window; handler kept alive by WebView2.
            unsafe { env10.CreateCoreWebView2ControllerWithOptions(hwnd, &options, &handler) }
        }
        // SAFETY: `hwnd` is our host window; the handler is a live COM object.
        _ => unsafe { environment.CreateCoreWebView2Controller(hwnd, &handler) },
    };
    if let Err(error) = result {
        sink.emit(WebViewEvent::Error(os_error(
            "CreateCoreWebView2Controller",
            error,
        )));
    }
}

/// Decision for a subframe navigation: the main-frame policy, plus
/// `about:srcdoc` (an inline frame whose content its already-allowed parent
/// wrote; it carries no URL to judge).
fn frame_decision(uri: &str, decide: impl Fn(&str) -> NavigationDecision) -> NavigationDecision {
    if uri.eq_ignore_ascii_case("about:srcdoc") {
        NavigationDecision::Allow
    } else {
        decide(uri)
    }
}

/// How the controller is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControllerPlan {
    /// With a profile and the private-mode flag (Environment10).
    WithOptions,
    /// The plain controller (default profile, writes to disk).
    Plain,
    /// Nothing is created; the text says why.
    Refuse(&'static str),
}

/// Decides how to create the controller from what the runtime gave us.
fn plan_controller(
    ephemeral: bool,
    has_env10: bool,
    options_created: bool,
    private_set: bool,
) -> ControllerPlan {
    if has_env10 && options_created && private_set {
        ControllerPlan::WithOptions
    } else if ephemeral {
        ControllerPlan::Refuse(if has_env10 {
            "ephemeral mode: the private-mode options could not be set"
        } else {
            "ephemeral mode needs a newer WebView2 Runtime"
        })
    } else {
        ControllerPlan::Plain
    }
}

/// Settings and event handlers from the policy, then the pending commands.
fn configure(
    controller: &ICoreWebView2Controller,
    sink: &Sink,
    policy: &WebViewPolicy,
    expect_html: &Rc<Cell<bool>>,
    engine: &Rc<RefCell<Engine>>,
) -> Result<(), WebViewError> {
    // SAFETY: all calls below are on live COM objects on the UI thread, with
    // initialized out-parameters (see the module notes).
    unsafe {
        let webview = controller
            .CoreWebView2()
            .map_err(|e| os_error("CoreWebView2", e))?;
        let settings = webview.Settings().map_err(|e| os_error("Settings", e))?;
        let _ = settings.SetAreDevToolsEnabled(policy.devtools);
        let _ = settings.SetAreDefaultContextMenusEnabled(policy.devtools);
        let _ = settings.SetIsWebMessageEnabled(!policy.bridge_origins.is_empty());
        let _ = settings.SetAreHostObjectsAllowed(false);
        let _ = settings.SetIsStatusBarEnabled(false);
        if let Some(script) = policy.csp_script() {
            let script = CoTaskMemPWSTR::from(script.as_str());
            let _ = webview.AddScriptToExecuteOnDocumentCreated(*script.as_ref().as_pcwstr(), None);
        }
        let mut token = 0i64;

        let s = sink.clone();
        let html = expect_html.clone();
        let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut uri = PWSTR::null();
            args.Uri(&mut uri)?;
            let uri = take_pwstr(uri);
            let decision = if uri.starts_with("data:") && html.replace(false) {
                NavigationDecision::Allow
            } else {
                s.decide(&uri)
            };
            match decision {
                NavigationDecision::Allow => s.emit(WebViewEvent::NavigationStarted { url: uri }),
                NavigationDecision::Block(reason) => {
                    args.SetCancel(true)?;
                    s.emit(WebViewEvent::NavigationBlocked { url: uri, reason });
                }
                NavigationDecision::OpenExternal => {
                    args.SetCancel(true)?;
                    s.emit(WebViewEvent::ExternalLinkRequested { url: uri });
                }
            }
            Ok(())
        }));
        let _ = webview.add_NavigationStarting(&handler, &mut token);

        // Subframes (iframes) get the same policy as the main frame. The
        // event carries the same args type as `NavigationStarting`. A frame
        // whose URI cannot be read is cancelled (fail closed).
        let s = sink.clone();
        let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut uri = PWSTR::null();
            let read = args.Uri(&mut uri);
            let uri = take_pwstr(uri);
            let decision = if read.is_ok() {
                frame_decision(&uri, |u| s.decide(u))
            } else {
                NavigationDecision::Block(BlockReason::NotAllowed)
            };
            match decision {
                NavigationDecision::Allow => {}
                NavigationDecision::Block(reason) => {
                    args.SetCancel(true)?;
                    s.emit(WebViewEvent::NavigationBlocked { url: uri, reason });
                }
                NavigationDecision::OpenExternal => {
                    // A frame never leaves the page for the system browser.
                    args.SetCancel(true)?;
                    s.emit(WebViewEvent::NavigationBlocked {
                        url: uri,
                        reason: BlockReason::NotAllowed,
                    });
                }
            }
            Ok(())
        }));
        let _ = webview.add_FrameNavigationStarting(&handler, &mut token);

        let s = sink.clone();
        let handler = NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
            let mut ok = BOOL(0);
            if let Some(args) = args {
                args.IsSuccess(&mut ok)?;
            }
            let url = sender.map(|w| source_of(&w)).unwrap_or_default();
            s.emit(WebViewEvent::Loaded {
                url,
                success: ok.as_bool(),
            });
            Ok(())
        }));
        let _ = webview.add_NavigationCompleted(&handler, &mut token);

        let s = sink.clone();
        let handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(webview) = sender {
                let mut title = PWSTR::null();
                webview.DocumentTitle(&mut title)?;
                s.emit(WebViewEvent::TitleChanged(take_pwstr(title)));
            }
            Ok(())
        }));
        let _ = webview.add_DocumentTitleChanged(&handler, &mut token);

        let s = sink.clone();
        let handler = SourceChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(webview) = sender {
                s.emit(WebViewEvent::UrlChanged(source_of(&webview)));
            }
            Ok(())
        }));
        let _ = webview.add_SourceChanged(&handler, &mut token);

        let s = sink.clone();
        let handler = HistoryChangedEventHandler::create(Box::new(move |sender, _| {
            if let Some(webview) = sender {
                let (mut back, mut forward) = (BOOL(0), BOOL(0));
                webview.CanGoBack(&mut back)?;
                webview.CanGoForward(&mut forward)?;
                s.emit(WebViewEvent::HistoryChanged {
                    can_go_back: back.as_bool(),
                    can_go_forward: forward.as_bool(),
                });
            }
            Ok(())
        }));
        let _ = webview.add_HistoryChanged(&handler, &mut token);

        let s = sink.clone();
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut source = PWSTR::null();
            args.Source(&mut source)?;
            let source = take_pwstr(source);
            let mut body = PWSTR::null();
            args.WebMessageAsJson(&mut body)?;
            let body = take_pwstr(body);
            let origin = iron_webview_core::url::Origin::parse(&source)
                .map(|o| o.to_string())
                .unwrap_or_else(|| "null".to_owned());
            match s.with_policy(|p| p.validate_message(&source, &body)) {
                Some(Ok(())) => s.emit(WebViewEvent::Message { origin, body }),
                Some(Err(reason)) => s.emit(WebViewEvent::MessageBlocked { origin, reason }),
                None => {}
            }
            Ok(())
        }));
        let _ = webview.add_WebMessageReceived(&handler, &mut token);

        let s = sink.clone();
        let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut uri = PWSTR::null();
            let read = args.Uri(&mut uri);
            let uri = take_pwstr(uri);
            let mut raw = COREWEBVIEW2_PERMISSION_KIND::default();
            args.PermissionKind(&mut raw)?;
            let kind = permission_kind(raw);
            let granted = permission_granted(read.map(|()| uri.clone()), |u| {
                s.with_policy(|p| p.permission(u, kind)).unwrap_or(false)
            });
            args.SetState(if granted {
                COREWEBVIEW2_PERMISSION_STATE_ALLOW
            } else {
                COREWEBVIEW2_PERMISSION_STATE_DENY
            })?;
            let origin = iron_webview_core::url::Origin::parse(&uri)
                .map(|o| o.to_string())
                .unwrap_or_else(|| "null".to_owned());
            s.emit(WebViewEvent::PermissionDecided {
                origin,
                kind,
                granted,
            });
            Ok(())
        }));
        let _ = webview.add_PermissionRequested(&handler, &mut token);

        let s = sink.clone();
        let handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut uri = PWSTR::null();
            args.Uri(&mut uri)?;
            let uri = take_pwstr(uri);
            // A pop-up window of WebView2 would be born without
            // `NavigationStarting`, frame, permission and download guards. Until
            // a child window gets the same policy (`args.NewWindow`), every
            // pop-up is handled here and never opens, even with `popups = true`
            // and an allowed URL. `popups = true` only changes the event: a
            // forbidden URL is reported as a blocked navigation.
            args.SetHandled(true)?;
            let popups = s.with_policy(|p| p.popups).unwrap_or(false);
            if popups && s.decide(&uri) != NavigationDecision::Allow {
                s.emit(WebViewEvent::NavigationBlocked {
                    url: uri,
                    reason: BlockReason::NotAllowed,
                });
            } else {
                s.emit(WebViewEvent::PopupBlocked { url: uri });
            }
            Ok(())
        }));
        let _ = webview.add_NewWindowRequested(&handler, &mut token);

        if let Ok(webview4) = webview.cast::<ICoreWebView2_4>() {
            let s = sink.clone();
            let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let downloads = s.with_policy(|p| p.downloads).unwrap_or(false);
                if !downloads {
                    let mut uri = PWSTR::null();
                    if let Ok(op) = args.DownloadOperation() {
                        let _ = op.Uri(&mut uri);
                    }
                    args.SetCancel(true)?;
                    s.emit(WebViewEvent::DownloadBlocked {
                        url: take_pwstr(uri),
                    });
                }
                Ok(())
            }));
            let _ = webview4.add_DownloadStarting(&handler, &mut token);
        }

        // This runs inside a COM completion handler; a busy engine
        // (re-entered from a handler that holds it) is skipped, not a panic.
        let Some((pending, page, visible)) =
            iron_engine_runtime::reentrancy::with_mut(engine, "webview.configure", |e| {
                e.controller = Some(controller.clone());
                e.webview = Some(webview.clone());
                (std::mem::take(&mut e.pending), e.page, e.visible)
            })
        else {
            return Ok(());
        };
        let _ = controller.SetBounds(page);
        let _ = controller.SetIsVisible(visible);
        sink.emit(WebViewEvent::Ready);
        for cmd in pending {
            run(&webview, expect_html, sink, cmd);
        }
    }
    Ok(())
}

fn source_of(webview: &ICoreWebView2) -> String {
    let mut uri = PWSTR::null();
    // SAFETY: live webview, initialized out-pointer freed by `take_pwstr`.
    let _ = unsafe { webview.Source(&mut uri) };
    take_pwstr(uri)
}

fn permission_kind(raw: COREWEBVIEW2_PERMISSION_KIND) -> PermissionKind {
    match raw {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => PermissionKind::Camera,
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => PermissionKind::Microphone,
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => PermissionKind::Geolocation,
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => PermissionKind::Notifications,
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => PermissionKind::ClipboardRead,
        _ => PermissionKind::Other,
    }
}

/// Runs one command. A refused `Navigate` or `NavigateToString` (for example
/// HTML above 2 MB) is reported to the app as an error event. A refused
/// HTML load also clears `expect_html`, so the flag cannot leak to the next
/// `data:` navigation.
fn run(webview: &ICoreWebView2, expect_html: &Cell<bool>, sink: &Sink, cmd: Cmd) {
    // SAFETY: live webview on the UI thread; the strings outlive each call.
    unsafe {
        match cmd {
            Cmd::Navigate(url) => {
                let url = CoTaskMemPWSTR::from(url.as_str());
                report(
                    sink,
                    "Navigate",
                    webview.Navigate(*url.as_ref().as_pcwstr()),
                );
            }
            Cmd::Html(html) => {
                expect_html.set(true);
                let html = CoTaskMemPWSTR::from(html.as_str());
                let result = webview.NavigateToString(*html.as_ref().as_pcwstr());
                if result.is_err() {
                    expect_html.set(false);
                }
                report(sink, "NavigateToString", result);
            }
            Cmd::Back => {
                let _ = webview.GoBack();
            }
            Cmd::Forward => {
                let _ = webview.GoForward();
            }
            Cmd::Reload => {
                let _ = webview.Reload();
            }
            Cmd::Stop => {
                let _ = webview.Stop();
            }
            Cmd::Post(json) => {
                let json = CoTaskMemPWSTR::from(json.as_str());
                let _ = webview.PostWebMessageAsJson(*json.as_ref().as_pcwstr());
            }
        }
    }
}

/// Reports a failed engine call to the app; success is silent.
fn report(sink: &Sink, context: &str, result: windows::core::Result<()>) {
    if let Err(error) = result {
        sink.emit(WebViewEvent::Error(os_error(context, error)));
    }
}

impl Backend for WebView2Backend {
    fn navigate(&mut self, url: &str) {
        self.with_engine(Cmd::Navigate(url.to_owned()));
    }
    fn navigate_to_string(&mut self, html: &str) {
        self.with_engine(Cmd::Html(html.to_owned()));
    }
    fn go_back(&mut self) {
        self.with_engine(Cmd::Back);
    }
    fn go_forward(&mut self) {
        self.with_engine(Cmd::Forward);
    }
    fn reload(&mut self) {
        self.with_engine(Cmd::Reload);
    }
    fn stop(&mut self) {
        self.with_engine(Cmd::Stop);
    }
    fn post_message(&mut self, json: &str) {
        self.with_engine(Cmd::Post(json.to_owned()));
    }

    fn place(&mut self, placement: Placement) {
        if self.top_level {
            return;
        }
        let c = placement.clip;
        let p = placement.page;
        let page = RECT {
            left: p.x,
            top: p.y,
            right: p.x + p.width,
            bottom: p.y + p.height,
        };
        // SAFETY: our own child window; position in parent client pixels.
        let _ = unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOP),
                c.x,
                c.y,
                c.width,
                c.height,
                SWP_NOACTIVATE,
            )
        };
        if let Ok(mut engine) = self.engine.try_borrow_mut() {
            engine.page = page;
            if let Some(controller) = &engine.controller {
                // SAFETY: live controller on the UI thread.
                unsafe {
                    let _ = controller.SetBounds(page);
                    let _ = controller.NotifyParentWindowPositionChanged();
                }
            }
        }
    }

    fn set_visible(&mut self, visible: bool) {
        if self.top_level {
            return;
        }
        // SAFETY: our own child window.
        let _ = unsafe { ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        if let Ok(mut engine) = self.engine.try_borrow_mut() {
            engine.visible = visible;
            if let Some(controller) = &engine.controller {
                // SAFETY: live controller on the UI thread.
                let _ = unsafe { controller.SetIsVisible(visible) };
            }
        }
    }

    fn apply_policy(&mut self, policy: &WebViewPolicy) {
        let Ok(engine) = self.engine.try_borrow() else {
            return;
        };
        if let Some(webview) = &engine.webview {
            // SAFETY: live webview; settings that can change at run time.
            unsafe {
                if let Ok(settings) = webview.Settings() {
                    let _ = settings.SetAreDevToolsEnabled(policy.devtools);
                    let _ = settings.SetAreDefaultContextMenusEnabled(policy.devtools);
                    let _ = settings.SetIsWebMessageEnabled(!policy.bridge_origins.is_empty());
                }
            }
        }
    }

    fn close(&mut self) {
        // The app asked for it: there is nothing to report.
        self.gate.close(false);
        if let Ok(mut engine) = self.engine.try_borrow_mut() {
            engine.webview = None;
            if let Some(controller) = engine.controller.take() {
                // SAFETY: live controller, closed once.
                let _ = unsafe { controller.Close() };
            }
        }
        // SAFETY: `IsWindow` guards against a window the user already closed.
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                HOSTS.with(|h| h.borrow_mut().remove(&(self.hwnd.0 as isize)));
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

impl Drop for WebView2Backend {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ephemeral_never_becomes_a_plain_controller() {
        // Environment10 missing, options not created, private flag refused.
        assert!(matches!(
            plan_controller(true, false, false, false),
            ControllerPlan::Refuse(_)
        ));
        assert!(matches!(
            plan_controller(true, true, false, false),
            ControllerPlan::Refuse(_)
        ));
        assert!(matches!(
            plan_controller(true, true, true, false),
            ControllerPlan::Refuse(_)
        ));
        assert_eq!(
            plan_controller(true, true, true, true),
            ControllerPlan::WithOptions
        );
    }

    #[test]
    fn a_persistent_view_may_use_the_plain_controller() {
        assert_eq!(
            plan_controller(false, false, false, false),
            ControllerPlan::Plain
        );
        assert_eq!(
            plan_controller(false, true, false, false),
            ControllerPlan::Plain
        );
        assert_eq!(
            plan_controller(false, true, true, true),
            ControllerPlan::WithOptions
        );
        // Options created but the profile could not be set: not usable.
        assert_eq!(
            plan_controller(false, true, true, false),
            ControllerPlan::Plain
        );
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    #[test]
    fn frames_follow_the_main_policy_and_srcdoc_is_allowed() {
        let policy = WebViewPolicy::allow_only(["http://127.0.0.1:5000"]);
        let decide = |u: &str| policy.decide_navigation(u);
        assert_eq!(
            frame_decision("http://127.0.0.1:5000/a", decide),
            NavigationDecision::Allow
        );
        assert!(matches!(
            frame_decision("http://127.0.0.1:5001/a", decide),
            NavigationDecision::Block(_)
        ));
        assert!(matches!(
            frame_decision("data:text/html,x", decide),
            NavigationDecision::Block(_)
        ));
        assert_eq!(
            frame_decision("about:srcdoc", decide),
            NavigationDecision::Allow
        );
    }
}

#[cfg(test)]
mod robustness_tests {
    use super::*;

    #[test]
    fn a_missing_localappdata_is_an_error_not_the_default_folder() {
        let base = std::ffi::OsString::from("C:\\Users\\someone\\AppData\\Local");
        let result = user_data_folder_from(None, Some("iron".to_owned()));
        assert!(
            matches!(&result, Err(WebViewError::Os(m)) if m.contains("LOCALAPPDATA")),
            "without LOCALAPPDATA the folder must be a clear error, got {result:?}"
        );
        assert!(user_data_folder_from(Some(base), Some("iron".to_owned())).is_ok());
    }

    #[test]
    fn an_unreadable_permission_origin_is_denied() {
        let unreadable =
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, "Uri() failed");
        assert!(!permission_granted(Err(unreadable), |_| true));
    }

    #[test]
    fn a_readable_permission_origin_follows_the_policy() {
        assert!(permission_granted(
            Ok("http://127.0.0.1:5000".to_owned()),
            |u| u.starts_with("http://127.0.0.1:5000")
        ));
        assert!(!permission_granted(
            Ok("http://127.0.0.1:5000".to_owned()),
            |_| false
        ));
    }
}

#[cfg(test)]
mod gate_tests {
    use super::*;

    #[derive(Default)]
    struct App {
        events: RefCell<Vec<WebViewEvent>>,
        policy: WebViewPolicy,
    }

    impl SinkTarget for App {
        fn emit(&self, event: WebViewEvent) {
            self.events.borrow_mut().push(event);
        }
        fn decide(&self, url: &str) -> NavigationDecision {
            self.policy.decide_navigation(url)
        }
        fn visit_policy(&self, f: &mut dyn FnMut(&WebViewPolicy)) -> bool {
            f(&self.policy);
            true
        }
    }

    fn late_error() -> WebViewEvent {
        WebViewEvent::Error(WebViewError::Os("late".to_owned()))
    }

    #[test]
    fn nothing_passes_after_closed() {
        let app = Rc::new(App::default());
        let gate = Gate::new(Sink::new(app.clone()));
        let sink = Sink::new(gate.clone());
        sink.emit(WebViewEvent::Ready);
        gate.close(true);
        sink.emit(late_error());
        sink.emit(WebViewEvent::Ready);
        gate.close(true);
        assert!(gate.is_closed());
        assert_eq!(
            *app.events.borrow(),
            [WebViewEvent::Ready, WebViewEvent::Closed]
        );
    }

    #[test]
    fn a_view_the_app_closed_reports_nothing_more() {
        let app = Rc::new(App::default());
        let gate = Gate::new(Sink::new(app.clone()));
        gate.close(false);
        Sink::new(gate.clone()).emit(late_error());
        // The window of the closed view is destroyed afterwards.
        gate.close(true);
        assert!(app.events.borrow().is_empty());
    }

    #[test]
    fn the_policy_of_the_app_is_read_through_the_gate() {
        let app = Rc::new(App {
            policy: WebViewPolicy::allow_only(["https://example.com"]),
            ..App::default()
        });
        let sink = Sink::new(Gate::new(Sink::new(app)));
        assert_eq!(
            sink.decide("https://example.com/"),
            NavigationDecision::Allow
        );
        assert_eq!(
            sink.with_policy(|p| p.permission("https://example.com", PermissionKind::Camera)),
            Some(false)
        );
    }
}

/// What the backend asks of the system for its windows and its profile. No
/// page is loaded and no window reaches the screen.
#[cfg(test)]
mod window_tests {
    use super::*;
    use iron_webview_core::PhysicalRect;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, SetWindowsHookExW, UnhookWindowsHookEx, CBT_CREATEWNDW, HCBT_CREATEWND,
        WH_CBT, WINDOW_STYLE,
    };

    const TITLE: &str = "window that is only asked for";

    iron_thread_store::thread_store! {
        static ASKED: Cell<Option<u32>> = const { Cell::new(None) };
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    /// Notes the style asked for the window called [`TITLE`] and refuses it
    /// before it exists. Every other window is left alone.
    unsafe extern "system" fn refuse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if u32::try_from(code) == Ok(HCBT_CREATEWND) {
            // SAFETY: for this code the system passes a CBT_CREATEWNDW whose
            // CREATESTRUCTW and title are alive during the call.
            let (style, title) = unsafe {
                let asked = &*(*(lparam.0 as *const CBT_CREATEWNDW)).lpcs;
                let title = (!asked.lpszName.is_null()).then(|| asked.lpszName.to_string());
                (asked.style, title)
            };
            if title.is_some_and(|t| t.is_ok_and(|t| t == TITLE)) {
                ASKED.with(|a| a.set(Some(style.cast_unsigned())));
                return LRESULT(1);
            }
        }
        // SAFETY: the arguments this hook received, handed on as they came.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    struct Nobody;

    impl SinkTarget for Nobody {
        fn emit(&self, _: WebViewEvent) {}
        fn decide(&self, _: &str) -> NavigationDecision {
            NavigationDecision::Allow
        }
        fn visit_policy(&self, _: &mut dyn FnMut(&WebViewPolicy)) -> bool {
            false
        }
    }

    /// A page in its own window opens as a normal window of the system: with
    /// title bar and frame, visible at once, and not painting over the page.
    #[test]
    fn an_own_window_is_a_normal_visible_window() -> Result<(), String> {
        // SAFETY: `refuse` is a valid hook procedure; the hook is of this
        // thread only and is removed below.
        let hook = unsafe { SetWindowsHookExW(WH_CBT, Some(refuse), None, GetCurrentThreadId()) }
            .map_err(|e| e.to_string())?;
        let created = WebView2Backend::create(
            Sink::new(Rc::new(Nobody)),
            &WebViewPolicy::default(),
            Host::TopLevel {
                title: TITLE.to_owned(),
                width: 500,
                height: 400,
            },
        );
        // SAFETY: the hook set above, removed once.
        unsafe { UnhookWindowsHookEx(hook) }.map_err(|e| e.to_string())?;
        let style = match (ASKED.with(Cell::get), created) {
            (Some(style), Err(WebViewError::Os(_))) => WINDOW_STYLE(style),
            (asked, created) => {
                return Err(format!(
                    "asked for {asked:?}, created: {:?}",
                    created.map(drop)
                ))
            }
        };
        for part in [WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_CLIPCHILDREN] {
            assert!(style.contains(part), "{style:?} without {part:?}");
        }
        Ok(())
    }

    /// The page keeps its whole size inside the visible part, also when it is
    /// scrolled out to the left and above.
    #[test]
    fn the_page_keeps_its_size_wherever_it_is_placed() {
        let engine = Rc::new(RefCell::new(Engine::default()));
        let mut backend = WebView2Backend {
            // No window: only the rectangle of the page is looked at.
            hwnd: HWND::default(),
            engine: engine.clone(),
            expect_html: Rc::new(Cell::new(false)),
            top_level: false,
            gate: Gate::new(Sink::new(Rc::new(Nobody))),
        };
        let at = |x, y, width, height| PhysicalRect {
            x,
            y,
            width,
            height,
        };
        backend.place(Placement {
            clip: at(10, 20, 200, 100),
            page: at(-5, -30, 300, 400),
        });
        assert_eq!(
            engine.borrow().page,
            RECT {
                left: -5,
                top: -30,
                right: 295,
                bottom: 370,
            }
        );
    }

    /// A profile name becomes a folder: letters, digits, `_` and `-` stay, the
    /// rest goes, and at most 64 characters are kept.
    #[test]
    fn a_profile_name_keeps_only_what_a_folder_name_may_have() {
        let name = |profile: &str| {
            profile_name(&WebViewPolicy {
                storage_profile: profile.to_owned(),
                ..WebViewPolicy::default()
            })
        };
        assert_eq!(name("Work_2-b"), "Work_2-b");
        assert_eq!(name("..\\a/b:c d"), "abcd");
        assert_eq!(name("../"), "default");
        assert_eq!(name(&"x".repeat(70)), "x".repeat(64));
    }
}
