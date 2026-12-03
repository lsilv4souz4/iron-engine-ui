//! JavaScript mounts an Iron Engine UI interface on a page.
//!
//! **Depends on:** `iron-engine-ui` (the UI facade), `iron-host-web` (the
//! browser host, wasm32 only), `iron-js` (declarative JS exports, optional:
//! feature `declarative`, wasm32 only), `iron-engine-winit` (winit as this
//! project builds it, wasm32 only).
//!
//! `mountScreen(canvas, json, onEvent)` loads a declarative screen, draws it
//! on the page's `<canvas>` through the browser host and reports every
//! event to `onEvent` as a JSON text; the returned session exposes the
//! declared state (`setText`, `setBool`, `setNumber`, the getters),
//! navigation, `replaceScreen` and `unmount`. On other targets only
//! [`ScreenSession`] exists, so the logic is tested on the desktop.
#![deny(missing_docs)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` of the crate
// runs as a `#[wasm_bindgen_test]`. Test builds only.
#[cfg(all(test, target_arch = "wasm32"))]
#[macro_use]
extern crate iron_wasm_test;

use iron_engine_ui::declarative::{load_str, Event, EventKind, Format, ReloadReport, Session};

/// A loaded screen and its state, without the window: what the browser
/// session wraps.
#[derive(Debug, Clone)]
pub struct ScreenSession {
    session: Session,
}

impl ScreenSession {
    /// Loads a JSON screen. The error text comes from the validator.
    pub fn load_json(json: &str) -> Result<Self, String> {
        let screen = load_str(json, Format::Json).map_err(|e| e.to_string())?;
        Ok(Self {
            session: Session::new(screen),
        })
    }

    /// The inner session (to build the host).
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Writes a text state key.
    pub fn set_text(&self, key: &str, value: &str) -> Result<(), String> {
        self.session
            .set_text(key, value)
            .map_err(|e| format!("{e:?}"))
    }
    /// Writes a bool state key.
    pub fn set_bool(&self, key: &str, value: bool) -> Result<(), String> {
        self.session
            .set_bool(key, value)
            .map_err(|e| format!("{e:?}"))
    }
    /// Writes a number state key.
    pub fn set_number(&self, key: &str, value: f64) -> Result<(), String> {
        self.session
            .set_number(key, value)
            .map_err(|e| format!("{e:?}"))
    }
    /// Reads a text state key.
    pub fn get_text(&self, key: &str) -> Result<String, String> {
        self.session.get_text(key).map_err(|e| format!("{e:?}"))
    }
    /// Reads a bool state key.
    pub fn get_bool(&self, key: &str) -> Result<bool, String> {
        self.session.get_bool(key).map_err(|e| format!("{e:?}"))
    }
    /// Reads a number state key.
    pub fn get_number(&self, key: &str) -> Result<f64, String> {
        self.session.get_number(key).map_err(|e| format!("{e:?}"))
    }
    /// Shows page `id`.
    pub fn navigate(&self, id: &str) -> Result<(), String> {
        self.session.navigate(id).map_err(|e| format!("{e:?}"))
    }
    /// Activates node `id` as a click would.
    pub fn activate(&self, id: &str) -> Result<(), String> {
        self.session.activate(id).map_err(|e| format!("{e:?}"))
    }
    /// The page shown now.
    pub fn current_page(&self) -> String {
        self.session.current_page()
    }
    /// Replaces the screen description; the state that still exists is
    /// kept. Returns the reload report as JSON.
    pub fn replace_screen_json(&self, json: &str) -> Result<String, String> {
        let screen = load_str(json, Format::Json).map_err(|e| e.to_string())?;
        Ok(report_json(&self.session.replace_screen(screen)))
    }
    /// Installs the event handler.
    pub fn set_handler(&self, handler: impl FnMut(&Event) + 'static) {
        self.session.set_handler(handler);
    }
    /// Removes the event handler.
    pub fn clear_handler(&self) {
        self.session.clear_handler();
    }
}

fn json_str(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = std::fmt::Write::write_fmt(&mut out, format_args!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The kind name a page sees: `click`, `change`, `navigate`, …
pub fn kind_name(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Click => "click",
        EventKind::Change => "change",
        EventKind::Submit => "submit",
        EventKind::Navigate => "navigate",
    }
}

/// An event as the page receives it:
/// `{"kind":"click","source":"botao","action":"salvar","value":""}`.
pub fn event_json(event: &Event) -> String {
    format!(
        "{{\"kind\":{},\"source\":{},\"action\":{},\"value\":{}}}",
        json_str(kind_name(event.kind)),
        json_str(&event.source),
        json_str(&event.action),
        json_str(&event.value)
    )
}

/// A reload report as JSON: `{"lost":[...],"page_reset":bool}`-like, built
/// from the report's `Debug` fields the page may care about.
pub fn report_json(report: &ReloadReport) -> String {
    format!(
        "{{\"has_losses\":{},\"report\":{}}}",
        report.has_losses(),
        json_str(&format!("{report:?}"))
    )
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::{event_json, ScreenSession};
    use iron_engine_ui::core::conductor::MainHandle;
    use wasm_bindgen::prelude::*;

    /// A mounted screen: the handle JavaScript keeps.
    #[wasm_bindgen]
    pub struct MountedScreen {
        inner: ScreenSession,
        handle: Option<MainHandle>,
    }

    impl std::fmt::Debug for MountedScreen {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("MountedScreen")
                .field("page", &self.inner.current_page())
                .field("mounted", &self.handle.is_some())
                .finish()
        }
    }

    impl MountedScreen {
        /// Writes and navigation refuse a screen that was unmounted.
        fn ensure_mounted(&self) -> Result<(), JsValue> {
            if self.handle.is_some() {
                Ok(())
            } else {
                Err(js("the screen was unmounted".to_owned()))
            }
        }
    }

    #[wasm_bindgen]
    impl MountedScreen {
        /// Writes a text state key.
        #[wasm_bindgen(js_name = setText)]
        pub fn set_text(&self, key: &str, value: &str) -> Result<(), JsValue> {
            self.ensure_mounted()?;
            self.inner.set_text(key, value).map_err(js)
        }
        /// Writes a bool state key.
        #[wasm_bindgen(js_name = setBool)]
        pub fn set_bool(&self, key: &str, value: bool) -> Result<(), JsValue> {
            self.ensure_mounted()?;
            self.inner.set_bool(key, value).map_err(js)
        }
        /// Writes a number state key.
        #[wasm_bindgen(js_name = setNumber)]
        pub fn set_number(&self, key: &str, value: f64) -> Result<(), JsValue> {
            self.ensure_mounted()?;
            self.inner.set_number(key, value).map_err(js)
        }
        /// Reads a text state key.
        #[wasm_bindgen(js_name = getText)]
        pub fn get_text(&self, key: &str) -> Result<String, JsValue> {
            self.inner.get_text(key).map_err(js)
        }
        /// Reads a bool state key.
        #[wasm_bindgen(js_name = getBool)]
        pub fn get_bool(&self, key: &str) -> Result<bool, JsValue> {
            self.inner.get_bool(key).map_err(js)
        }
        /// Reads a number state key.
        #[wasm_bindgen(js_name = getNumber)]
        pub fn get_number(&self, key: &str) -> Result<f64, JsValue> {
            self.inner.get_number(key).map_err(js)
        }
        /// Shows page `id`.
        pub fn navigate(&self, id: &str) -> Result<(), JsValue> {
            self.ensure_mounted()?;
            self.inner.navigate(id).map_err(js)
        }
        /// Activates node `id` as a click would.
        pub fn activate(&self, id: &str) -> Result<(), JsValue> {
            self.ensure_mounted()?;
            self.inner.activate(id).map_err(js)
        }
        /// The page shown now.
        #[wasm_bindgen(js_name = currentPage)]
        pub fn current_page(&self) -> String {
            self.inner.current_page()
        }
        /// Replaces the screen description, keeping the state that still
        /// exists; returns the reload report as JSON.
        #[wasm_bindgen(js_name = replaceScreen)]
        pub fn replace_screen(&self, json: &str) -> Result<String, JsValue> {
            self.ensure_mounted()?;
            self.inner.replace_screen_json(json).map_err(js)
        }
        /// Stops the event handler and asks the host to exit. The page keeps
        /// its canvas; a new `mountScreen` needs a new page load. Afterwards
        /// `setText`, `setBool`, `setNumber`, `navigate`, `activate` and
        /// `replaceScreen` return an error; the getters still read the last
        /// state.
        ///
        /// What stays: the page-level listeners the host installed (file
        /// drop, pointer position, saved state, accessibility activation,
        /// error reporting) are never removed; they live as long as the
        /// page, which runs one app for its whole life.
        pub fn unmount(&mut self) {
            self.inner.clear_handler();
            if let Some(handle) = self.handle.take() {
                let _ = handle.post(|cx| cx.request_exit());
            }
        }
    }

    /// An exception thrown by the page's `onEvent` is not the
    /// engine's to swallow. It goes to the console and is kept as a fault
    /// (`js_error`, what the MCP `read_logs` lists), and the engine goes on.
    fn report_handler_error(error: &JsValue) {
        web_sys::console::error_2(&JsValue::from_str("[iron-web] onEvent threw:"), error);
        let message = error
            .as_string()
            .or_else(|| {
                js_sys::Reflect::get(error, &"message".into())
                    .ok()?
                    .as_string()
            })
            .unwrap_or_else(|| format!("{error:?}"));
        iron_engine_ui::observe::record_fault("js_error", format!("onEvent threw: {message}"));
    }

    fn js(message: String) -> JsValue {
        JsValue::from_str(&message)
    }

    /// Loads `json`, draws it on `canvas` and reports events to `on_event`
    /// (one JSON text argument). Errors of the screen come back as a JS
    /// string.
    #[wasm_bindgen(js_name = mountScreen)]
    pub fn mount_screen(
        canvas: web_sys::HtmlCanvasElement,
        json: &str,
        on_event: js_sys::Function,
    ) -> Result<MountedScreen, JsValue> {
        // Fonts and the page clock before any text is measured.
        iron_host_web::init();
        let inner = ScreenSession::load_json(json).map_err(js)?;
        inner.set_handler(move |event| {
            let text = JsValue::from_str(&event_json(event));
            if let Err(error) = on_event.call1(&JsValue::NULL, &text) {
                report_handler_error(&error);
            }
        });
        let (width, height) = (canvas.width().max(1), canvas.height().max(1));
        let app = inner
            .session()
            .app(width, height)
            .with_window_attributes(Box::new(move |attributes| {
                use winit::platform::web::WindowAttributesExtWebSys;
                // The page's canvas, already in the DOM: nothing is appended.
                attributes.with_canvas(Some(canvas)).with_append(false)
            }));
        let handle = app.main_handle();
        iron_host_web::try_run(app).map_err(|e| js(e.to_string()))?;
        Ok(MountedScreen {
            inner,
            handle: Some(handle),
        })
    }
}

#[cfg(target_arch = "wasm32")]
pub use browser::*;

#[cfg(all(target_arch = "wasm32", feature = "declarative"))]
pub mod declarative;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const SCREEN: &str = r#"{"version":1,"title":"Olá","state":{"nome":"Ana","ok":false,"n":2},
        "pages":[{"id":"home","root":{"type":"text","text":"Olá, {nome}!"}},
                 {"id":"outra","root":{"type":"text","text":"x"}}]}"#;

    #[test]
    fn a_screen_loads_and_its_state_reads_and_writes() {
        let s = ScreenSession::load_json(SCREEN).unwrap();
        assert_eq!(s.get_text("nome").unwrap(), "Ana");
        s.set_text("nome", "Bia").unwrap();
        assert_eq!(s.get_text("nome").unwrap(), "Bia");
        s.set_bool("ok", true).unwrap();
        assert!(s.get_bool("ok").unwrap());
        s.set_number("n", 4.5).unwrap();
        assert_eq!(s.get_number("n").unwrap(), 4.5);
        assert!(s.set_text("nao", "x").is_err(), "unknown key");
        assert!(s.set_bool("nome", true).is_err(), "wrong type");
        assert_eq!(s.current_page(), "home");
        s.navigate("outra").unwrap();
        assert_eq!(s.current_page(), "outra");
        assert!(s.navigate("nada").is_err());
    }

    #[test]
    fn a_broken_screen_is_an_error_text() {
        let error = ScreenSession::load_json("{\"version\": 1,").unwrap_err();
        assert!(!error.is_empty());
    }

    #[test]
    fn events_become_json_the_page_can_parse() {
        let s = ScreenSession::load_json(SCREEN).unwrap();
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = seen.clone();
        s.set_handler(move |e| sink.borrow_mut().push(event_json(e)));
        s.navigate("outra").unwrap();
        let events = seen.borrow().clone();
        assert!(
            events
                .iter()
                .any(|e| e.contains("\"kind\":\"navigate\"") && e.contains("\"source\":\"outra\"")),
            "{events:?}"
        );
        assert_eq!(json_str("a\"b\n"), "\"a\\\"b\\n\"");
    }

    #[test]
    fn replacing_the_screen_keeps_the_state_and_reports() {
        let s = ScreenSession::load_json(SCREEN).unwrap();
        s.set_text("nome", "Bia").unwrap();
        let report = s
            .replace_screen_json(
                r#"{"version":1,"state":{"nome":""},"pages":[{"id":"home","root":{"type":"text","text":"{nome}"}}]}"#,
            )
            .unwrap();
        assert!(report.starts_with("{\"has_losses\":"), "{report}");
        assert_eq!(
            s.get_text("nome").unwrap(),
            "Bia",
            "the surviving key keeps its value"
        );
    }
}
