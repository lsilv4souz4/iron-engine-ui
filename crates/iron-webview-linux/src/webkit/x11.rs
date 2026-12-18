//! X11 embedding (GTK thread only), with its own `x11rb` connection.
//!
//! Layout, like the WebView2 host window: a plain X window of ours (`host`)
//! is a child of the app window at the visible (clipped) part of the widget;
//! the GTK window with the page is reparented inside it and offset by
//! `Placement::page`, so the X server clips it to scroll containers.

use iron_webview_core::Placement;
use std::cell::RefCell;
use std::rc::Rc;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ConfigureWindowAux, ConnectionExt, CreateWindowAux, InputFocus, WindowClass,
};
use x11rb::rust_connection::RustConnection;

iron_thread_store::thread_store! {
    static CONNECTION: RefCell<Option<Rc<RustConnection>>> = const { RefCell::new(None) };
}

fn connection() -> Result<Rc<RustConnection>, String> {
    if let Some(conn) = CONNECTION.with(|c| c.borrow().clone()) {
        return Ok(conn);
    }
    let (conn, _) = x11rb::connect(None).map_err(|e| format!("X11 connect: {e}"))?;
    let conn = Rc::new(conn);
    CONNECTION.with(|c| *c.borrow_mut() = Some(conn.clone()));
    Ok(conn)
}

fn error(context: &str, e: impl std::fmt::Display) -> String {
    format!("X11 {context}: {e}")
}

/// The host X window and the GTK window inside it.
pub(crate) struct Embed {
    conn: Rc<RustConnection>,
    host: u32,
    child: u32,
    parent: u32,
}

impl Embed {
    /// Creates the (unmapped) host in `parent` and moves `child` into it.
    /// `child` must already exist on the server (realized and synced).
    pub(crate) fn new(parent: u32, child: u32) -> Result<Self, String> {
        let conn = connection()?;
        let host = conn.generate_id().map_err(|e| error("generate_id", e))?;
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            host,
            parent,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            x11rb::COPY_FROM_PARENT,
            &CreateWindowAux::new().background_pixmap(x11rb::NONE),
        )
        .map_err(|e| error("create_window", e))?;
        conn.reparent_window(child, host, 0, 0)
            .map_err(|e| error("reparent_window", e))?;
        // Round trip: the reparent is done before GTK maps its window on its
        // own connection (otherwise the window manager would frame it).
        conn.get_input_focus()
            .map_err(|e| error("get_input_focus", e))?
            .reply()
            .map_err(|e| error("reparent", e))?;
        Ok(Self {
            conn,
            host,
            child,
            parent,
        })
    }

    /// Host at the visible part, page offset inside it (physical pixels).
    pub(crate) fn place(&self, placement: Placement) {
        let c = placement.clip;
        let p = placement.page;
        let size = |v: i32| u32::try_from(v.max(1)).unwrap_or(1);
        let _ = self.conn.configure_window(
            self.host,
            &ConfigureWindowAux::new()
                .x(c.x)
                .y(c.y)
                .width(size(c.width))
                .height(size(c.height)),
        );
        let _ = self.conn.configure_window(
            self.child,
            &ConfigureWindowAux::new()
                .x(p.x)
                .y(p.y)
                .width(size(p.width))
                .height(size(p.height)),
        );
        let _ = self.conn.flush();
    }

    /// Maps or unmaps the host (and so the page).
    pub(crate) fn set_visible(&self, visible: bool) {
        let _ = if visible {
            self.conn.map_window(self.host)
        } else {
            self.conn.unmap_window(self.host)
        };
        let _ = self.conn.flush();
    }

    /// Keyboard focus to the page (`true`) or back to the app window.
    pub(crate) fn focus(&self, page: bool) {
        let target = if page { self.child } else { self.parent };
        let _ = self
            .conn
            .set_input_focus(InputFocus::PARENT, target, x11rb::CURRENT_TIME);
        let _ = self.conn.flush();
    }

    /// Destroys the host. Call after the GTK window is gone (and synced).
    pub(crate) fn destroy(&self) {
        let _ = self.conn.destroy_window(self.host);
        let _ = self.conn.flush();
    }
}
