//! `DomSemantics`: the engine's accessibility tree mirrored into a
//! visually hidden DOM overlay on top of the canvas, so screen readers and
//! other assistive technology see real elements with real ARIA.
//!
//! The engine stays the single source of truth. The overlay is rebuilt from
//! its tree, never edited by hand; every action the DOM receives (focus,
//! click, arrows on a range, keys) is handed back to the engine through the
//! sink given at construction (the web host posts it to the main conductor
//! queue). What to create, update or remove is decided by the pure planner in
//! [`crate::semantics_plan`]; this file only executes it.
//!
//! Costs: an unchanged tree costs one comparison; a changed one touches only
//! the elements whose description changed. All event listeners are registered
//! once on the overlay root (event delegation), so nothing is allocated per
//! element or per frame.
use crate::dom_input::{forward_keyboard_event, OWNED_ATTRIBUTE};
use crate::semantics_plan::{
    announcements, click_action, dom_id, overlay_keydown, plan, Op, OverlayKey, OverlayKeyInfo,
    Snapshot,
};
use iron_semantics::accessibility::{AccessibilityTree, SemanticAction};
use iron_semantics::id::WidgetId;
use js_sys::Function;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Document, Element, Event, FocusOptions, HtmlElement, KeyboardEvent, MouseEvent, Text,
};

const BASE_STYLE: &str = "position:absolute;margin:0;padding:0;border:0;box-sizing:border-box;\
    overflow:visible;outline:none;background:transparent;color:transparent;font:inherit";

/// Counters of what the mirror did, for probes and tests. All monotonic except
/// `elements`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SemanticsStats {
    /// `apply` calls.
    pub applies: u64,
    /// Calls whose tree equalled the previous one (nothing touched).
    pub identical: u64,
    /// Elements created.
    pub created: u64,
    /// Elements updated.
    pub updated: u64,
    /// Elements removed.
    pub removed: u64,
    /// Child-order reconciliations.
    pub reordered: u64,
    /// Live-region messages written.
    pub announced: u64,
    /// Elements in the overlay now.
    pub elements: u64,
    /// Nodes in the engine tree of the last `apply` (compare with `elements`).
    pub engine_nodes: u64,
}

type Sink = Rc<dyn Fn(SemanticAction)>;
type Listener = Closure<dyn FnMut(Event)>;

/// The DOM mirror. Create it once; call [`apply`](Self::apply) with each new
/// tree. It lives in the page for the rest of the session.
pub struct DomSemantics {
    document: Document,
    canvas: HtmlElement,
    root: HtmlElement,
    polite: HtmlElement,
    assertive: HtmlElement,
    elements: HashMap<WidgetId, Element>,
    texts: HashMap<WidgetId, Text>,
    current: Rc<RefCell<Rc<Snapshot>>>,
    last_tree: Option<AccessibilityTree>,
    last_focus: Option<WidgetId>,
    stats: SemanticsStats,
    listeners: Vec<(&'static str, Listener)>,
    resize: Option<Closure<dyn FnMut()>>,
}

impl std::fmt::Debug for DomSemantics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DomSemantics")
            .field("elements", &self.elements.len())
            .finish()
    }
}

fn target_id(event: &Event) -> Option<WidgetId> {
    let element = event.target()?.dyn_into::<Element>().ok()?;
    let owner = element.closest("[data-iron-id]").ok()??;
    owner
        .get_attribute("data-iron-id")?
        .parse::<u64>()
        .ok()
        .map(WidgetId)
}

fn live_region(document: &Document, role: &str, live: &str) -> Result<HtmlElement, JsValue> {
    let el = document.create_element("div")?.dyn_into::<HtmlElement>()?;
    el.set_attribute("role", role)?;
    el.set_attribute("aria-live", live)?;
    el.set_attribute("aria-atomic", "true")?;
    el.style().set_css_text(BASE_STYLE);
    el.style().set_property("width", "1px")?;
    el.style().set_property("height", "1px")?;
    Ok(el)
}

impl DomSemantics {
    /// Creates the overlay next to `canvas` and wires its events to `sink`.
    pub fn new(canvas: HtmlElement, sink: Sink) -> Result<Self, JsValue> {
        let document = canvas
            .owner_document()
            .ok_or_else(|| JsValue::from_str("canvas has no document"))?;
        let root = document.create_element("div")?.dyn_into::<HtmlElement>()?;
        root.set_attribute(OWNED_ATTRIBUTE, "semantics")?;
        root.set_attribute("data-iron-overlay", "")?;
        // Hidden to the eye, present for assistive technology: `opacity:0` keeps
        // the elements in the accessibility tree (unlike `display:none`) and
        // `pointer-events:none` lets the mouse reach the canvas.
        root.style().set_css_text(
            "position:fixed;left:0;top:0;width:0;height:0;margin:0;padding:0;border:0;\
             overflow:hidden;opacity:0;pointer-events:none;z-index:0",
        );
        let polite = live_region(&document, "status", "polite")?;
        let assertive = live_region(&document, "alert", "assertive")?;
        root.append_child(&polite)?;
        root.append_child(&assertive)?;
        let parent = canvas
            .parent_node()
            .or_else(|| document.body().map(Into::into))
            .ok_or_else(|| JsValue::from_str("no place for the overlay"))?;
        parent.insert_before(&root, canvas.next_sibling().as_ref())?;
        // Keyboard users now tab through the overlay, not the canvas; a pointer
        // click still focuses the canvas.
        canvas.set_attribute("tabindex", "-1")?;

        let current: Rc<RefCell<Rc<Snapshot>>> =
            Rc::new(RefCell::new(Rc::new(Snapshot::default())));
        let mut this = DomSemantics {
            document,
            canvas,
            root,
            polite,
            assertive,
            elements: HashMap::new(),
            texts: HashMap::new(),
            current,
            last_tree: None,
            last_focus: None,
            stats: SemanticsStats::default(),
            listeners: Vec::new(),
            resize: None,
        };
        this.install_listeners(sink)?;
        this.place_root();
        Ok(this)
    }

    fn install_listeners(&mut self, sink: Sink) -> Result<(), JsValue> {
        let mut add = |name: &'static str, f: Box<dyn FnMut(Event)>| -> Result<(), JsValue> {
            let closure: Listener = Closure::new(f);
            self.root
                .add_event_listener_with_callback(name, closure.as_ref().unchecked_ref())?;
            self.listeners.push((name, closure));
            Ok(())
        };
        // A screen reader's "activate" arrives as a click on the element.
        {
            let sink = sink.clone();
            let current = self.current.clone();
            add(
                "click",
                Box::new(move |event: Event| {
                    // A real link. With a modifier it is the browser's
                    // (new tab, new window); a plain activation stays in the
                    // app instead of loading the address.
                    let on_link = event
                        .target()
                        .and_then(|t| t.dyn_into::<Element>().ok())
                        .and_then(|e| e.closest("a[href]").ok().flatten())
                        .is_some();
                    if on_link {
                        let modified = event.dyn_ref::<MouseEvent>().is_some_and(|m| {
                            m.ctrl_key() || m.meta_key() || m.shift_key() || m.button() != 0
                        });
                        if modified {
                            return;
                        }
                        event.prevent_default();
                    }
                    if let Some(id) = target_id(&event) {
                        let snap = current.borrow().clone();
                        sink(click_action(&snap, id));
                    }
                }),
            )?;
        }
        // Focus that moves in the DOM (Tab, screen-reader focus mode) moves the
        // engine's focus. Focus the engine moved itself comes back here as a
        // no-op: the engine ignores a request for the widget it already holds.
        {
            let sink = sink.clone();
            let current = self.current.clone();
            add(
                "focusin",
                Box::new(move |event: Event| {
                    if let Some(id) = target_id(&event) {
                        let snap = current.borrow().clone();
                        if snap.specs.get(&id).is_some_and(|s| s.focusable)
                            && snap.focused != Some(id)
                        {
                            sink(SemanticAction::Focus(id));
                        }
                    }
                }),
            )?;
        }
        for kind in ["keydown", "keyup"] {
            let sink = sink.clone();
            let current = self.current.clone();
            let canvas = self.canvas.clone();
            add(
                kind,
                Box::new(move |event: Event| {
                    let Ok(key) = event.dyn_into::<KeyboardEvent>() else {
                        return;
                    };
                    let Some(id) = target_id(&key) else { return };
                    let snap = current.borrow().clone();
                    let name = key.key();
                    let info = OverlayKeyInfo {
                        key: &name,
                        shift: key.shift_key(),
                        command: key.ctrl_key() || key.meta_key(),
                        alt: key.alt_key(),
                    };
                    let is_down = key.type_() == "keydown";
                    match overlay_keydown(&snap, id, &info) {
                        OverlayKey::Default => {}
                        OverlayKey::Forward { prevent } => {
                            if prevent {
                                key.prevent_default();
                            }
                            let _ = forward_keyboard_event(&canvas, &key);
                        }
                        OverlayKey::Action(action) => {
                            key.prevent_default();
                            if is_down {
                                sink(action);
                            }
                        }
                    }
                }),
            )?;
        }
        // The overlay follows the canvas when the window changes size.
        if let Some(window) = web_sys::window() {
            let root = self.root.clone();
            let canvas = self.canvas.clone();
            let resize: Closure<dyn FnMut()> = Closure::new(move || place(&root, &canvas));
            window.add_event_listener_with_callback("resize", resize.as_ref().unchecked_ref())?;
            self.resize = Some(resize);
        }
        Ok(())
    }

    fn place_root(&self) {
        place(&self.root, &self.canvas);
    }

    /// The overlay element (for probes and tests).
    pub fn root(&self) -> &HtmlElement {
        &self.root
    }

    /// What the mirror has done so far.
    pub fn stats(&self) -> SemanticsStats {
        SemanticsStats {
            elements: self.elements.len() as u64,
            ..self.stats
        }
    }

    /// Brings the overlay to `tree`. Cheap when nothing changed.
    pub fn apply(&mut self, tree: &AccessibilityTree) {
        self.stats.applies += 1;
        self.stats.engine_nodes = tree.node_count() as u64;
        if self.last_tree.as_ref() == Some(tree) {
            self.stats.identical += 1;
            return;
        }
        let old = self.current.borrow().clone();
        let new = Rc::new(Snapshot::from_tree(tree));
        self.last_tree = Some(tree.clone());
        if old == new {
            // Same overlay, different engine data (e.g. text geometry).
            self.stats.identical += 1;
            self.sync_focus(&new);
            return;
        }
        let ops = plan(&old, &new);
        let messages = announcements(&old, &new);
        // Handlers read the snapshot while we move DOM focus below: publish it
        // first and never hold the borrow across a DOM call.
        *self.current.borrow_mut() = new.clone();
        if !ops.is_empty() {
            self.place_root();
        }
        for op in &ops {
            if let Err(error) = self.run(op, &old, &new) {
                web_sys::console::warn_1(&error);
            }
        }
        for message in messages {
            let region = if message.assertive {
                &self.assertive
            } else {
                &self.polite
            };
            region.set_text_content(None);
            region.set_text_content(Some(&message.text));
            self.stats.announced += 1;
        }
        self.sync_focus(&new);
    }

    fn run(&mut self, op: &Op, old: &Snapshot, new: &Snapshot) -> Result<(), JsValue> {
        match op {
            Op::Remove(id) => {
                if let Some(el) = self.elements.remove(id) {
                    el.remove();
                }
                self.texts.remove(id);
                self.stats.removed += 1;
            }
            Op::Create(id, parent) => {
                // A link with an address is a real `<a href>`.
                let tag = if new.specs.get(id).is_some_and(|s| s.href.is_some()) {
                    "a"
                } else {
                    "div"
                };
                let el = self.document.create_element(tag)?;
                el.set_attribute("id", &dom_id(*id))?;
                el.set_attribute("data-iron-id", &id.0.to_string())?;
                el.set_attribute("style", BASE_STYLE)?;
                let host: Element = match parent.and_then(|p| self.elements.get(&p)) {
                    Some(p) => p.clone(),
                    None => self.root.clone().into(),
                };
                host.append_child(&el)?;
                self.elements.insert(*id, el);
                self.apply_spec(*id, None, new)?;
                self.stats.created += 1;
            }
            Op::Update(id) => {
                self.apply_spec(*id, old.specs.get(id), new)?;
                self.stats.updated += 1;
            }
            Op::SetChildren(parent) => {
                let host: Element = match parent.and_then(|p| self.elements.get(&p)) {
                    Some(p) => p.clone(),
                    None => self.root.clone().into(),
                };
                let kids = new.children.get(parent).map(Vec::as_slice).unwrap_or(&[]);
                // The announcers stay first under the root.
                let mut cursor = if parent.is_none() {
                    self.assertive.next_element_sibling()
                } else {
                    host.first_element_child()
                };
                for kid in kids {
                    let Some(el) = self.elements.get(kid) else {
                        continue;
                    };
                    if cursor.as_ref() == Some(el) {
                        cursor = el.next_element_sibling();
                    } else {
                        host.insert_before(el, cursor.as_ref().map(|c| c.as_ref()))?;
                    }
                }
                self.stats.reordered += 1;
            }
        }
        Ok(())
    }

    fn apply_spec(
        &mut self,
        id: WidgetId,
        old: Option<&crate::semantics_plan::ElementSpec>,
        new: &Snapshot,
    ) -> Result<(), JsValue> {
        let (Some(el), Some(spec)) = (self.elements.get(&id), new.specs.get(&id)) else {
            return Ok(());
        };
        if old.map(|o| o.role) != Some(spec.role) {
            match spec.role {
                Some(role) => el.set_attribute("role", role)?,
                None => el.remove_attribute("role")?,
            }
        }
        if let Some(old) = old {
            for (name, _) in &old.attrs {
                if !spec.attrs.iter().any(|(n, _)| n == name) {
                    el.remove_attribute(name)?;
                }
            }
        }
        for (name, value) in &spec.attrs {
            let unchanged = old
                .and_then(|o| o.attrs.iter().find(|(n, _)| n == name))
                .is_some_and(|(_, v)| v == value);
            if !unchanged {
                el.set_attribute(name, value)?;
            }
        }
        if old.map(|o| o.rect) != Some(spec.rect) {
            if let Some(html) = el.dyn_ref::<HtmlElement>() {
                let style = html.style();
                let [x, y, w, h] = spec.rect;
                style.set_property("left", &format!("{x}px"))?;
                style.set_property("top", &format!("{y}px"))?;
                style.set_property("width", &format!("{w}px"))?;
                style.set_property("height", &format!("{h}px"))?;
            }
        }
        if old.map(|o| &o.text) != Some(&spec.text) {
            match &spec.text {
                Some(text) => {
                    if let Some(node) = self.texts.get(&id) {
                        node.set_data(text);
                    } else {
                        let node = self.document.create_text_node(text);
                        el.insert_before(&node, el.first_child().as_ref())?;
                        self.texts.insert(id, node);
                    }
                }
                None => {
                    if let Some(node) = self.texts.remove(&id) {
                        node.remove();
                    }
                }
            }
        }
        Ok(())
    }

    /// Moves DOM focus to the element the engine focused, once per change and
    /// only if the DOM focus is not somewhere else the user chose (another page
    /// element, the text input bridge).
    fn sync_focus(&mut self, snap: &Snapshot) {
        let Some(id) = snap.focused else {
            self.last_focus = None;
            return;
        };
        if self.last_focus == Some(id) {
            return;
        }
        self.last_focus = Some(id);
        let Some(el) = self.elements.get(&id) else {
            return;
        };
        let active = self.document.active_element();
        if active.as_ref() == Some(el) {
            return;
        }
        let ours = |e: &Element| e.closest("[data-iron-owned]").ok().flatten().is_some();
        let canvas_or_body = |e: &Element| {
            e == self.canvas.unchecked_ref::<Element>()
                || e.tag_name().eq_ignore_ascii_case("body")
                || e.tag_name().eq_ignore_ascii_case("html")
        };
        let may_move = match &active {
            None => true,
            Some(a) => {
                canvas_or_body(a)
                    || (ours(a)
                        && a.get_attribute(OWNED_ATTRIBUTE).as_deref() != Some("text-input"))
            }
        };
        if may_move {
            if let Some(html) = el.dyn_ref::<HtmlElement>() {
                let options = FocusOptions::new();
                options.set_prevent_scroll(true);
                let _ = html.focus_with_options(&options);
            }
        }
    }
}

fn place(root: &HtmlElement, canvas: &HtmlElement) {
    let rect = canvas.get_bounding_client_rect();
    let style = root.style();
    let _ = style.set_property("left", &format!("{}px", rect.left()));
    let _ = style.set_property("top", &format!("{}px", rect.top()));
    let _ = style.set_property("width", &format!("{}px", rect.width()));
    let _ = style.set_property("height", &format!("{}px", rect.height()));
}

impl Drop for DomSemantics {
    fn drop(&mut self) {
        for (name, closure) in &self.listeners {
            let _ = self
                .root
                .remove_event_listener_with_callback(name, closure.as_ref().unchecked_ref());
        }
        if let (Some(window), Some(resize)) = (web_sys::window(), &self.resize) {
            let function: &Function = resize.as_ref().unchecked_ref();
            let _ = window.remove_event_listener_with_callback("resize", function);
        }
        self.root.remove();
        let _ = self.canvas.set_attribute("tabindex", "0");
    }
}
