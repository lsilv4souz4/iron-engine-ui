//! GTK-thread side of the WebKitGTK backend: the WebKit views, their windows
//! and every engine signal. Nothing here runs on the UI thread; events leave
//! through [`Outbox`].
//!
//! Decisions mirror the WebView2 backend (`iron-webview-windows`):
//! navigations, pop-ups, downloads, permissions and bridge messages are
//! decided by the policy copy kept here, synchronously, and reported with the
//! same [`WebViewEvent`]s.

use super::bridge;
use super::x11::Embed;
use super::{Cmd, Outbox, Spec};
use iron_webview_core::url::Origin;
use iron_webview_core::{
    BlockReason, NavigationDecision, PermissionKind, Placement, WebViewError, WebViewEvent,
    WebViewPolicy,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use webkit6::prelude::*;
use webkit6::{gdk, gio, glib, gtk};
use webkit6::{
    ClipboardPermissionRequest, GeolocationPermissionRequest, LoadEvent, NavigationPolicyDecision,
    NetworkSession, NotificationPermissionRequest, PermissionRequest, PolicyDecision,
    PolicyDecisionType, ResponsePolicyDecision, Settings, UserContentInjectedFrames,
    UserContentManager, UserMediaPermissionRequest, UserScript, UserScriptInjectionTime, WebView,
};

/// How the page is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Inside the app's X11 window.
    Embedded,
    /// Embedded requested without X11 (Wayland): own window that follows
    /// `place` (size) and `set_visible`.
    Floating,
    /// Own window (`create_window`).
    Window,
}

struct View {
    window: gtk::Window,
    webview: WebView,
    policy: Rc<RefCell<WebViewPolicy>>,
    kind: Kind,
    embed: Option<Embed>,
    /// Last page size in physical pixels (floating mode resizes on change).
    size: Cell<(i32, i32)>,
    download: Option<(NetworkSession, glib::SignalHandlerId)>,
}

iron_thread_store::thread_store! {
    static VIEWS: RefCell<HashMap<u64, View>> = RefCell::new(HashMap::new());
    /// Persistent network sessions per storage profile.
    static SESSIONS: RefCell<HashMap<String, NetworkSession>> = RefCell::new(HashMap::new());
}

/// Body of the `iron-webkit` thread: GTK init, then the main loop forever.
pub(crate) fn run_gtk_thread(x11: bool, ready: Sender<Result<(), String>>) {
    if x11 {
        // Embedding needs an X11 window; GDK would prefer Wayland otherwise.
        gdk::set_allowed_backends("x11");
    }
    match gtk::init() {
        Ok(()) => {
            let _ = ready.send(Ok(()));
            // Blocks in poll(2) while idle: no timers, no polling.
            glib::MainLoop::new(None, false).run();
        }
        Err(error) => {
            let _ = ready.send(Err(error.to_string()));
        }
    }
}

fn origin_of(url: &str) -> String {
    Origin::parse(url)
        .map(|o| o.to_string())
        .unwrap_or_else(|| "null".to_owned())
}

fn uri_of(webview: &WebView) -> String {
    webview.uri().map(String::from).unwrap_or_default()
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

/// `<base>/IronEngineUI/WebKit/<exe>/<profile>`.
fn profile_dir(base: std::path::PathBuf, profile: &str) -> String {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "app".to_owned());
    base.join("IronEngineUI")
        .join("WebKit")
        .join(exe)
        .join(profile)
        .to_string_lossy()
        .into_owned()
}

/// Cookies, storage and cache: one persistent session per profile, or a
/// fresh ephemeral one (nothing written to disk).
fn session_for(policy: &WebViewPolicy) -> NetworkSession {
    if policy.ephemeral {
        return NetworkSession::new_ephemeral();
    }
    let profile = profile_name(policy);
    SESSIONS.with(|sessions| {
        sessions
            .borrow_mut()
            .entry(profile.clone())
            .or_insert_with(|| {
                let data = profile_dir(glib::user_data_dir(), &profile);
                let cache = profile_dir(glib::user_cache_dir(), &profile);
                NetworkSession::new(Some(&data), Some(&cache))
            })
            .clone()
    })
}

fn settings_for(policy: &WebViewPolicy) -> Settings {
    let settings = Settings::new();
    settings.set_enable_developer_extras(policy.devtools);
    settings.set_javascript_can_open_windows_automatically(false);
    // getUserMedia exists (as on WebView2) and goes through `permission-request`.
    settings.set_enable_media_stream(true);
    settings
}

/// CSP in every frame; the bridge (shim + isolated forwarder) in the top frame.
fn content_manager(policy: &WebViewPolicy, bridge: bool) -> UserContentManager {
    let manager = UserContentManager::new();
    if let Some(csp) = policy.csp_script() {
        manager.add_script(&UserScript::new(
            &csp,
            UserContentInjectedFrames::AllFrames,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
    }
    if bridge {
        manager.add_script(&UserScript::new(
            bridge::PAGE_SHIM,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        manager.add_script(&UserScript::for_world(
            bridge::FORWARDER,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            bridge::WORLD,
            &[],
            &[],
        ));
        manager.register_script_message_handler(bridge::HANDLER, Some(bridge::WORLD));
    }
    manager
}

/// Navigation, pop-up, permission and context-menu rules (main view and
/// pop-ups alike).
fn connect_guards(webview: &WebView, policy: &Rc<RefCell<WebViewPolicy>>, out: &Outbox) {
    let (p, o) = (policy.clone(), out.clone());
    webview.connect_decide_policy(move |_, decision, kind| decide(&p, &o, decision, kind));

    let (p, o) = (policy.clone(), out.clone());
    webview.connect_create(move |view, action| {
        let url = action
            .clone()
            .request()
            .and_then(|r| r.uri())
            .map(String::from)
            .unwrap_or_default();
        let (popups, decision) = {
            let policy = p.borrow();
            (policy.popups, policy.decide_navigation(&url))
        };
        if !popups {
            o.emit(WebViewEvent::PopupBlocked { url });
            return None;
        }
        if !url.is_empty() && decision != NavigationDecision::Allow {
            o.emit(WebViewEvent::NavigationBlocked {
                url,
                reason: BlockReason::NotAllowed,
            });
            return None;
        }
        Some(open_popup(view, &p, &o).upcast())
    });

    let (p, o) = (policy.clone(), out.clone());
    webview.connect_permission_request(move |view, request| {
        let url = uri_of(view);
        let kinds = permission_kinds(request);
        let granted = {
            let policy = p.borrow();
            kinds.iter().all(|kind| policy.permission(&url, *kind))
        };
        if granted {
            request.allow();
        } else {
            request.deny();
        }
        let origin = origin_of(&url);
        for kind in kinds {
            o.emit(WebViewEvent::PermissionDecided {
                origin: origin.clone(),
                kind,
                granted,
            });
        }
        true
    });

    // Like WebView2's default context menus: only with DevTools.
    let p = policy.clone();
    webview.connect_context_menu(move |_, _, _| !p.borrow().devtools);
}

/// `decide-policy`: navigations (main frame, sub-frames and redirects),
/// new-window requests and responses that would become downloads.
fn decide(
    policy: &Rc<RefCell<WebViewPolicy>>,
    out: &Outbox,
    decision: &PolicyDecision,
    kind: PolicyDecisionType,
) -> bool {
    match kind {
        PolicyDecisionType::NavigationAction | PolicyDecisionType::NewWindowAction => {
            let url = decision
                .downcast_ref::<NavigationPolicyDecision>()
                .and_then(|d| d.navigation_action())
                .and_then(|a| a.request())
                .and_then(|r| r.uri())
                .map(String::from)
                .unwrap_or_default();
            let (popups, verdict) = {
                let policy = policy.borrow();
                // `about:srcdoc` frames inherit their parent's origin.
                let verdict = if url == "about:srcdoc" {
                    NavigationDecision::Allow
                } else {
                    policy.decide_navigation(&url)
                };
                (policy.popups, verdict)
            };
            if kind == PolicyDecisionType::NewWindowAction && !popups {
                decision.ignore();
                out.emit(WebViewEvent::PopupBlocked { url });
                return true;
            }
            match verdict {
                NavigationDecision::Allow => decision.use_(),
                NavigationDecision::Block(reason) => {
                    decision.ignore();
                    out.emit(WebViewEvent::NavigationBlocked { url, reason });
                }
                NavigationDecision::OpenExternal => {
                    decision.ignore();
                    out.emit(WebViewEvent::ExternalLinkRequested { url });
                }
            }
            true
        }
        PolicyDecisionType::Response => {
            let Some(response) = decision.downcast_ref::<ResponsePolicyDecision>() else {
                return false;
            };
            if response.is_mime_type_supported() || policy.borrow().downloads {
                return false;
            }
            let url = response
                .request()
                .and_then(|r| r.uri())
                .map(String::from)
                .unwrap_or_default();
            decision.ignore();
            out.emit(WebViewEvent::DownloadBlocked { url });
            true
        }
        _ => false,
    }
}

fn permission_kinds(request: &PermissionRequest) -> Vec<PermissionKind> {
    if request.is::<GeolocationPermissionRequest>() {
        vec![PermissionKind::Geolocation]
    } else if request.is::<NotificationPermissionRequest>() {
        vec![PermissionKind::Notifications]
    } else if request.is::<ClipboardPermissionRequest>() {
        vec![PermissionKind::ClipboardRead]
    } else if let Some(media) = request.downcast_ref::<UserMediaPermissionRequest>() {
        let mut kinds = Vec::new();
        if media.is_for_video_device() {
            kinds.push(PermissionKind::Camera);
        }
        if media.is_for_audio_device() {
            kinds.push(PermissionKind::Microphone);
        }
        if kinds.is_empty() {
            kinds.push(PermissionKind::Other);
        }
        kinds
    } else {
        vec![PermissionKind::Other]
    }
}

/// An allowed pop-up: a related view (same session) in its own window, with
/// the same guards but no bridge.
fn open_popup(parent: &WebView, policy: &Rc<RefCell<WebViewPolicy>>, out: &Outbox) -> WebView {
    let manager = content_manager(&policy.borrow(), false);
    let mut builder = WebView::builder()
        .related_view(parent)
        .user_content_manager(&manager);
    if let Some(settings) = WebViewExt::settings(parent) {
        builder = builder.settings(&settings);
    }
    let popup = builder.build();
    connect_guards(&popup, policy, out);
    let window = gtk::Window::new();
    window.set_default_size(800, 600);
    window.set_child(Some(&popup));
    let shown = window.clone();
    popup.connect_ready_to_show(move |_| shown.present());
    popup.connect_close(move |_| window.destroy());
    popup
}

/// Load, title, URL and history events of the main view.
fn connect_state(webview: &WebView, out: &Outbox) {
    let failed = Rc::new(Cell::new(false));

    let (f, o) = (failed.clone(), out.clone());
    webview.connect_load_changed(move |view, event| match event {
        LoadEvent::Started => {
            f.set(false);
            o.emit(WebViewEvent::NavigationStarted { url: uri_of(view) });
        }
        LoadEvent::Finished => o.emit(WebViewEvent::Loaded {
            url: uri_of(view),
            success: !f.get(),
        }),
        _ => {}
    });
    let f = failed.clone();
    webview.connect_load_failed(move |_, _, _, _| {
        f.set(true);
        false
    });
    let f = failed;
    webview.connect_load_failed_with_tls_errors(move |_, _, _, _| {
        f.set(true);
        false
    });

    let o = out.clone();
    webview.connect_title_notify(move |view| {
        let title = view.title().map(String::from).unwrap_or_default();
        o.emit(WebViewEvent::TitleChanged(title));
    });
    let o = out.clone();
    webview.connect_uri_notify(move |view| o.emit(WebViewEvent::UrlChanged(uri_of(view))));

    if let Some(list) = webview.back_forward_list() {
        let (weak, o) = (webview.downgrade(), out.clone());
        list.connect_local("changed", false, move |_| {
            if let Some(view) = weak.upgrade() {
                o.emit(WebViewEvent::HistoryChanged {
                    can_go_back: view.can_go_back(),
                    can_go_forward: view.can_go_forward(),
                });
            }
            None
        });
    }
}

/// Bridge messages: only from the top document, checked by the policy.
fn connect_bridge(
    manager: &UserContentManager,
    webview: &WebView,
    policy: &Rc<RefCell<WebViewPolicy>>,
    out: &Outbox,
) {
    let (weak, p, o) = (webview.downgrade(), policy.clone(), out.clone());
    manager.connect_script_message_received(Some(bridge::HANDLER), move |_, value| {
        let Some(view) = weak.upgrade() else {
            return;
        };
        if !value.is_string() {
            return;
        }
        let body = value.to_str().to_string();
        let source = uri_of(&view);
        let verdict = {
            let policy = p.borrow();
            // Bridge off (no origins): dropped silently, like WebView2 with
            // web messages disabled.
            if policy.bridge_origins.is_empty() {
                return;
            }
            policy.validate_message(&source, &body)
        };
        let origin = origin_of(&source);
        match verdict {
            Ok(()) => o.emit(WebViewEvent::Message { origin, body }),
            Err(reason) => o.emit(WebViewEvent::MessageBlocked { origin, reason }),
        }
    });
}

/// Downloads that do not go through a response decision (`<a download>`).
fn connect_downloads(
    session: &NetworkSession,
    webview: &WebView,
    policy: &Rc<RefCell<WebViewPolicy>>,
    out: &Outbox,
) -> glib::SignalHandlerId {
    let (page, p, o) = (webview.page_id(), policy.clone(), out.clone());
    session.connect_download_started(move |_, download| {
        if download.web_view().map(|v| v.page_id()) != Some(page) || p.borrow().downloads {
            return;
        }
        let url = download
            .request()
            .and_then(|r| r.uri())
            .map(String::from)
            .unwrap_or_default();
        download.cancel();
        o.emit(WebViewEvent::DownloadBlocked { url });
    })
}

/// Undecorated window reparented into the X11 `parent` (see `x11.rs`).
fn embed_x11(window: &gtk::Window, parent: isize) -> Result<Embed, String> {
    let parent = u32::try_from(parent).map_err(|_| format!("bad X11 window id {parent}"))?;
    let display = WidgetExt::display(window);
    if !display.is::<gdk4_x11::X11Display>() {
        return Err("GTK is not running on X11".to_owned());
    }
    window.set_decorated(false);
    window.set_default_size(1, 1);
    WidgetExt::realize(window);
    let surface = window
        .surface()
        .ok_or_else(|| "the GTK window has no surface".to_owned())?;
    let xid = surface
        .downcast_ref::<gdk4_x11::X11Surface>()
        .map(|s| s.xid())
        .ok_or_else(|| "the GTK surface is not X11".to_owned())?;
    let xid = u32::try_from(xid).map_err(|_| format!("bad X11 window id {xid}"))?;
    // The window must exist on the server before another connection moves it.
    display.sync();
    let embed = Embed::new(parent, xid)?;
    window.present();
    Ok(embed)
}

/// Keyboard focus for the embedded page: a click gives it the X focus (no
/// window manager does it for a child window); leaving the page returns it
/// to the app window, so the page never keeps the keyboard by accident.
fn connect_focus(window: &gtk::Window, id: u64) {
    let taken = Rc::new(Cell::new(false));
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let t = taken.clone();
    click.connect_pressed(move |_, _, _, _| {
        with_view(id, |view| {
            if let Some(embed) = &view.embed {
                embed.focus(true);
                t.set(true);
            }
        });
    });
    window.add_controller(click);
    let motion = gtk::EventControllerMotion::new();
    motion.connect_leave(move |_| {
        if taken.replace(false) {
            with_view(id, |view| {
                if let Some(embed) = &view.embed {
                    embed.focus(false);
                }
            });
        }
    });
    window.add_controller(motion);
}

fn with_view(id: u64, f: impl FnOnce(&View)) {
    VIEWS.with(|views| {
        if let Some(view) = views.borrow().get(&id) {
            f(view);
        }
    });
}

fn app_title() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "WebView".to_owned())
}

/// Creates view `id` (runs on the GTK thread).
pub(crate) fn create(id: u64, spec: Spec, policy: WebViewPolicy, out: Outbox) {
    let session = session_for(&policy);
    let manager = content_manager(&policy, true);
    let settings = settings_for(&policy);
    let policy = Rc::new(RefCell::new(policy));
    let webview = WebView::builder()
        .network_session(&session)
        .user_content_manager(&manager)
        .settings(&settings)
        .build();
    connect_guards(&webview, &policy, &out);
    connect_state(&webview, &out);
    connect_bridge(&manager, &webview, &policy, &out);
    let download = connect_downloads(&session, &webview, &policy, &out);

    let window = gtk::Window::new();
    window.set_child(Some(&webview));
    let mut embed = None;
    let kind = match spec {
        Spec::Embedded {
            parent: Some(parent),
        } => match embed_x11(&window, parent) {
            Ok(done) => {
                embed = Some(done);
                connect_focus(&window, id);
                Kind::Embedded
            }
            Err(error) => {
                out.emit(WebViewEvent::Error(WebViewError::Os(format!(
                    "embedding failed, using an own window: {error}"
                ))));
                Kind::Floating
            }
        },
        Spec::Embedded { parent: None } => Kind::Floating,
        Spec::Window {
            title,
            width,
            height,
        } => {
            let w = i32::try_from(width.clamp(200, 16_000)).unwrap_or(800);
            let h = i32::try_from(height.clamp(150, 16_000)).unwrap_or(600);
            window.set_title(Some(&title));
            window.set_default_size(w, h);
            window.present();
            Kind::Window
        }
    };
    if kind == Kind::Floating {
        window.set_title(Some(&app_title()));
        window.set_default_size(800, 600);
    }

    let o = out.clone();
    window.connect_close_request(move |window| match kind {
        Kind::Window => {
            if let Some(mut view) = VIEWS.with(|views| views.borrow_mut().remove(&id)) {
                view.disconnect();
            }
            o.emit(WebViewEvent::Closed);
            glib::Propagation::Proceed
        }
        // Closing the floating window only hides it: the widget still owns it.
        Kind::Floating => {
            window.set_visible(false);
            glib::Propagation::Stop
        }
        Kind::Embedded => glib::Propagation::Stop,
    });

    VIEWS.with(|views| {
        views.borrow_mut().insert(
            id,
            View {
                window,
                webview,
                policy,
                kind,
                embed,
                size: Cell::new((0, 0)),
                download: Some((session, download)),
            },
        )
    });
    out.emit(WebViewEvent::Ready);
}

impl View {
    /// Drops the session-wide download handler of this view.
    fn disconnect(&mut self) {
        if let Some((session, handler)) = self.download.take() {
            session.disconnect(handler);
        }
    }

    fn place(&self, placement: Placement) {
        let p = placement.page;
        match self.kind {
            Kind::Embedded => {
                if let Some(embed) = &self.embed {
                    embed.place(placement);
                }
            }
            Kind::Floating => {
                if self.size.replace((p.width, p.height)) != (p.width, p.height) {
                    let scale = self.window.scale_factor().max(1);
                    self.window
                        .set_default_size((p.width / scale).max(1), (p.height / scale).max(1));
                }
            }
            Kind::Window => {}
        }
    }

    fn set_visible(&self, visible: bool) {
        match self.kind {
            Kind::Embedded => {
                if let Some(embed) = &self.embed {
                    embed.set_visible(visible);
                }
            }
            Kind::Floating => {
                if visible {
                    self.window.present();
                } else {
                    self.window.set_visible(false);
                }
            }
            Kind::Window => {}
        }
    }

    fn post(&self, json: &str) {
        if !self.policy.borrow().bridge_allowed(&uri_of(&self.webview)) {
            return;
        }
        self.webview.evaluate_javascript(
            &bridge::deliver_script(json),
            None,
            None,
            None::<&gio::Cancellable>,
            |_| {},
        );
    }

    fn destroy(mut self) {
        self.disconnect();
        self.webview.stop_loading();
        self.window.destroy();
        if let Some(embed) = &self.embed {
            // GTK destroys its X window on its own connection first.
            WidgetExt::display(&self.window).sync();
            embed.destroy();
        }
    }
}

/// Runs a command for view `id` (GTK thread).
pub(crate) fn command(id: u64, cmd: Cmd) {
    if let Cmd::Close = cmd {
        if let Some(view) = VIEWS.with(|views| views.borrow_mut().remove(&id)) {
            view.destroy();
        }
        return;
    }
    with_view(id, |view| match cmd {
        Cmd::Navigate(url) => view.webview.load_uri(&url),
        Cmd::Html(html) => view.webview.load_html(&html, None),
        Cmd::Back => view.webview.go_back(),
        Cmd::Forward => view.webview.go_forward(),
        Cmd::Reload => view.webview.reload(),
        Cmd::Stop => view.webview.stop_loading(),
        Cmd::Post(json) => view.post(&json),
        Cmd::Place(placement) => view.place(placement),
        Cmd::Visible(visible) => view.set_visible(visible),
        Cmd::Policy(policy) => {
            if let Some(settings) = WebViewExt::settings(&view.webview) {
                settings.set_enable_developer_extras(policy.devtools);
            }
            *view.policy.borrow_mut() = *policy;
        }
        #[cfg(test)]
        Cmd::Eval(script) => {
            view.webview
                .evaluate_javascript(&script, None, None, None::<&gio::Cancellable>, |_| {})
        }
        Cmd::Close => {}
    });
}
