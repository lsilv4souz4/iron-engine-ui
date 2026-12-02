//! Declarative screen schema (version 1) and its validation.
//!
//! ```json
//! {
//!   "version": 1,
//!   "title": "Sign-up",
//!   "theme": { "seed": "#6750A4", "variant": "vibrant", "dark": false },
//!   "state": { "name": "", "agree": false, "volume": 40 },
//!   "start": "home",
//!   "pages": [
//!     { "id": "home", "title": "Home", "root": {
//!       "type": "column", "gap": 12, "children": [
//!         { "type": "text", "text": "Hello, {name}!" },
//!         { "type": "text_field", "id": "name", "label": "Name", "bind": "name", "on_submit": "save" },
//!         { "type": "switch", "label": "Agree", "bind": "agree", "on_change": "agree_changed" },
//!         { "type": "button", "id": "go", "label": "Save", "on_click": "save" },
//!         { "type": "button", "label": "Settings", "on_click": "navigate:settings" }
//!       ] } }
//!   ]
//! }
//! ```
//!
//! A screen without `pages` may give a single `root` (page id `main`).
//! Every error is collected with its path (`pages[0].root.children[2].bind`).

use super::json::Json;
use super::layout_spec::{LayoutSpec, SidesSpec};
use crate::css::CssValue;
use crate::design::color::{Argb, ContrastLevel, Variant};
use std::collections::{BTreeMap, BTreeSet};

/// Schema version understood by this loader.
pub const SCHEMA_VERSION: u32 = 1;

/// One validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    /// Path of the offending value, e.g. `pages[0].root.children[1].bind`.
    pub path: String,
    /// Problem description.
    pub message: String,
    /// Line (1-based) in the source text of the key or item at `path` (or of
    /// the closest enclosing one); `None` when the error comes from a value
    /// that was not read from text ([`Screen::from_value`]).
    pub line: Option<usize>,
    /// Column (1-based, in characters) matching `line`.
    pub column: Option<usize>,
}

impl std::fmt::Display for SchemaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)?;
        match (self.line, self.column) {
            (Some(line), Some(column)) => write!(f, " (line {line}, column {column})"),
            (Some(line), None) => write!(f, " (line {line})"),
            _ => Ok(()),
        }
    }
}

/// Type of a state value.
#[derive(Debug, Clone, PartialEq)]
pub enum StateValue {
    /// Boolean.
    Bool(bool),
    /// Number (`f64`).
    Number(f64),
    /// Text.
    Text(String),
}

impl StateValue {
    /// Type name: `bool`, `number` or `text`.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::Number(_) => "number",
            Self::Text(_) => "text",
        }
    }
}

/// Theme of a screen. Every field is optional; `preset` is applied first and
/// the other fields override it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ThemeSpec {
    /// Name of a theme preset (`ThemePreset::find`).
    pub preset: Option<String>,
    /// Seed color, as `#RRGGBB`.
    pub seed: Option<Argb>,
    /// Color scheme variant.
    pub variant: Option<Variant>,
    /// Dark (`true`) or light (`false`) theme.
    pub dark: Option<bool>,
    /// Contrast level.
    pub contrast: Option<ContrastLevel>,
}

impl ThemeSpec {
    /// Validates a theme object (`preset`, `seed`, `variant`, `dark`,
    /// `contrast`) at the top level of `doc`, the content of a theme file.
    /// Error paths are the keys themselves (`seed`), or `$` for the object.
    pub fn from_value(doc: &Json) -> Result<ThemeSpec, Vec<SchemaError>> {
        let mut v = Validator {
            errors: Vec::new(),
            single_root: false,
        };
        let spec = v.theme(doc, "");
        if v.errors.is_empty() {
            Ok(spec)
        } else {
            Err(v.errors)
        }
    }
}

/// Component kinds of schema version 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    /// Column: children stacked vertically.
    Column,
    /// Row: children side by side horizontally.
    Row,
    /// Scrollable area with exactly one child.
    Scroll,
    /// Card: surface with one child.
    Card,
    /// Body text (`text` or `bind`).
    Text,
    /// Heading (same fields as `Text`, with heading style).
    Heading,
    /// Button; fires `on_click`.
    Button,
    /// Editable text field, bound to `text` state.
    TextField,
    /// Switch, bound to `bool` state.
    Switch,
    /// Checkbox, bound to `bool` state.
    Checkbox,
    /// Slider, bound to `number` state.
    Slider,
    /// Divider line.
    Divider,
}

impl NodeKind {
    /// Every kind with its schema name.
    pub const ALL: [(&'static str, NodeKind); 12] = [
        ("column", NodeKind::Column),
        ("row", NodeKind::Row),
        ("scroll", NodeKind::Scroll),
        ("card", NodeKind::Card),
        ("text", NodeKind::Text),
        ("heading", NodeKind::Heading),
        ("button", NodeKind::Button),
        ("text_field", NodeKind::TextField),
        ("switch", NodeKind::Switch),
        ("checkbox", NodeKind::Checkbox),
        ("slider", NodeKind::Slider),
        ("divider", NodeKind::Divider),
    ];

    /// Kind by its schema name (`column`, `text_field`…), or `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(n, _)| *n == name).map(|(_, k)| *k)
    }

    /// Kind name in the schema.
    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(_, k)| *k == self)
            .map(|(n, _)| *n)
            .unwrap_or("?")
    }

    fn is_container(self) -> bool {
        matches!(self, Self::Column | Self::Row | Self::Scroll | Self::Card)
    }

    /// State type a `bind` of this kind needs (`None`: no `bind`).
    fn bind_kind(self) -> Option<&'static str> {
        match self {
            Self::Text | Self::Heading | Self::TextField => Some("text"),
            Self::Switch | Self::Checkbox => Some("bool"),
            Self::Slider => Some("number"),
            _ => None,
        }
    }

    fn allowed_keys(self) -> &'static [&'static str] {
        match self {
            Self::Column | Self::Row => &["gap", "padding", "children"],
            Self::Scroll => &["children"],
            Self::Card => &["variant", "children"],
            Self::Text | Self::Heading => &["text", "bind"],
            Self::Button => &["label", "variant", "on_click", "disabled"],
            Self::TextField => &["label", "bind", "on_change", "on_submit", "password"],
            Self::Switch | Self::Checkbox => &["label", "bind", "on_change"],
            Self::Slider => &["label", "bind", "min", "max", "steps", "on_change"],
            Self::Divider => &[],
        }
    }
}

/// One component of the tree.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    /// Component kind; `None` when the `type` is invalid (the error was already reported).
    pub kind: Option<NodeKind>,
    /// Stable id for events and [`super::Session::activate`].
    pub id: Option<String>,
    /// Fixed text (`text`), shown by `Text` and `Heading`.
    pub text: Option<String>,
    /// Visible label (buttons, fields, switches, sliders).
    pub label: Option<String>,
    /// Name of the state bound to the component (`bind`).
    pub bind: Option<String>,
    /// Visual variant (e.g. `filled` on `card`, `tonal` on `button`).
    pub variant: Option<String>,
    /// Spacing between children, in dp (`column` and `row`, default 8).
    pub gap: Option<f32>,
    /// Inner padding, in dp (`column` and `row`).
    pub padding: Option<f32>,
    /// Minimum value of the `slider` (default 0).
    pub min: Option<f32>,
    /// Maximum value of the `slider` (default 100).
    pub max: Option<f32>,
    /// Number of discrete steps of the `slider` (a whole number, 1 to 10,000).
    pub steps: Option<u32>,
    /// Hides the text of a `text_field`.
    pub password: bool,
    /// Disables a `button`.
    pub disabled: bool,
    /// Action on click: `navigate:<page>` or a free-form name.
    pub on_click: Option<String>,
    /// Action when the value changes.
    pub on_change: Option<String>,
    /// Action on confirm (Enter) in a `text_field`.
    pub on_submit: Option<String>,
    /// Layout fields (size, flex, alignment, sides, position).
    pub layout: super::layout_spec::LayoutSpec,
    /// Children of the component, in order.
    pub children: Vec<Node>,
}

impl Node {
    /// Component kind; `Column` when absent.
    pub fn kind(&self) -> NodeKind {
        self.kind.unwrap_or(NodeKind::Column)
    }

    /// This node and every descendant, depth first.
    pub fn walk<'a>(&'a self, f: &mut impl FnMut(&'a Node)) {
        f(self);
        for child in &self.children {
            child.walk(f);
        }
    }
}

/// A page (navigation destination).
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Page identifier, used by `navigate:`.
    pub id: String,
    /// Page title.
    pub title: String,
    /// Component tree of the page.
    pub root: Node,
}

/// A validated screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    /// Screen title.
    pub title: String,
    /// Screen theme.
    pub theme: ThemeSpec,
    /// Declared state, sorted by key.
    pub state: BTreeMap<String, StateValue>,
    /// Pages, in declared order.
    pub pages: Vec<Page>,
    /// Id of the first page shown.
    pub start: String,
}

impl Screen {
    /// Page with the given `id`, if it exists.
    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }

    /// Node with `id` in any page.
    pub fn find_node(&self, id: &str) -> Option<&Node> {
        let mut found = None;
        for page in &self.pages {
            page.root.walk(&mut |n| {
                if found.is_none() && n.id.as_deref() == Some(id) {
                    found = Some(n);
                }
            });
        }
        found
    }

    /// Validates a parsed document.
    pub fn from_value(doc: &Json) -> Result<Screen, Vec<SchemaError>> {
        let mut v = Validator {
            errors: Vec::new(),
            single_root: false,
        };
        let screen = v.screen(doc);
        if v.errors.is_empty() {
            Ok(screen)
        } else {
            Err(v.errors)
        }
    }
}

/// Parses a variant name (`tonal_spot`, `vibrant`…).
pub fn variant_from_name(name: &str) -> Option<Variant> {
    Some(match name {
        "tonal_spot" => Variant::TonalSpot,
        "neutral" => Variant::Neutral,
        "vibrant" => Variant::Vibrant,
        "expressive" => Variant::Expressive,
        "fidelity" => Variant::Fidelity,
        "content" => Variant::Content,
        "rainbow" => Variant::Rainbow,
        "fruit_salad" => Variant::FruitSalad,
        "monochrome" => Variant::Monochrome,
        _ => return None,
    })
}

/// Variant by its index in the C ABI / bindings (`0` = tonal spot … `8` = monochrome).
pub fn variant_from_index(index: u32) -> Option<Variant> {
    const ORDER: [Variant; 9] = [
        Variant::TonalSpot,
        Variant::Neutral,
        Variant::Vibrant,
        Variant::Expressive,
        Variant::Fidelity,
        Variant::Content,
        Variant::Rainbow,
        Variant::FruitSalad,
        Variant::Monochrome,
    ];
    ORDER.get(index as usize).copied()
}

/// Parses `#RRGGBB` / `RRGGBB`.
pub fn color_from_text(text: &str) -> Option<Argb> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16)
        .ok()
        .map(|rgb| Argb(0xFF00_0000 | rgb))
}

struct Validator {
    errors: Vec<SchemaError>,
    /// The page came from a top-level `root` (paths start at `root`).
    single_root: bool,
}

/// Names (state keys, page and node ids): ASCII letters, digits, `_` and `-`.
const NAME_RULE: &str = "ASCII letters, digits, `_` and a hyphen (`-`)";

/// Why a number is refused when it does not fit in an `f32`.
const F32_RANGE: &str = "out of range (a number must fit in 32 bits, about 3.4e38)";

impl Validator {
    fn err(&mut self, path: &str, message: impl Into<String>) {
        self.errors.push(SchemaError {
            path: if path.is_empty() {
                "$".to_owned()
            } else {
                path.to_owned()
            },
            message: message.into(),
            line: None,
            column: None,
        });
    }

    fn object<'a>(&mut self, value: &'a Json, path: &str) -> Option<&'a BTreeMap<String, Json>> {
        match value {
            Json::Object(map) => Some(map),
            _ => {
                self.err(path, "expected an object");
                None
            }
        }
    }

    fn check_keys(&mut self, map: &BTreeMap<String, Json>, allowed: &[&str], path: &str) {
        for key in map.keys() {
            if !allowed.contains(&key.as_str()) {
                self.err(&join(path, key), "unknown key");
            }
        }
    }

    fn string(&mut self, map: &BTreeMap<String, Json>, key: &str, path: &str) -> Option<String> {
        match map.get(key)? {
            Json::String(s) => Some(s.clone()),
            _ => {
                self.err(&join(path, key), "expected a string");
                None
            }
        }
    }

    fn number(&mut self, map: &BTreeMap<String, Json>, key: &str, path: &str) -> Option<f32> {
        match map.get(key)? {
            Json::Number(n) if n.is_finite() => self.fits_f32(*n, &join(path, key)),
            _ => {
                self.err(&join(path, key), "expected a number");
                None
            }
        }
    }

    /// `n` as `f32`, or an error when it overflows to infinity.
    fn fits_f32(&mut self, n: f64, path: &str) -> Option<f32> {
        let narrow = n as f32;
        if narrow.is_finite() {
            Some(narrow)
        } else {
            self.err(path, F32_RANGE);
            None
        }
    }

    /// A number that may not be negative (sizes, gaps).
    fn non_negative_number(
        &mut self,
        map: &BTreeMap<String, Json>,
        key: &str,
        path: &str,
    ) -> Option<f32> {
        match self.number(map, key, path) {
            Some(n) if n < 0.0 => {
                self.err(&join(path, key), "must not be negative");
                None
            }
            other => other,
        }
    }

    fn boolean(&mut self, map: &BTreeMap<String, Json>, key: &str, path: &str) -> Option<bool> {
        match map.get(key)? {
            Json::Bool(b) => Some(*b),
            _ => {
                self.err(&join(path, key), "expected true or false");
                None
            }
        }
    }

    fn screen(&mut self, doc: &Json) -> Screen {
        let empty = BTreeMap::new();
        let map = self.object(doc, "").unwrap_or(&empty);
        self.check_keys(
            map,
            &[
                "version", "title", "theme", "state", "pages", "root", "start",
            ],
            "",
        );
        match map.get("version") {
            None => {}
            Some(Json::Number(n)) if *n == f64::from(SCHEMA_VERSION) => {}
            Some(Json::Number(n)) if *n > f64::from(SCHEMA_VERSION) => self.err(
                "version",
                format!(
                    "this file is a newer version of the format; this library reads \
                     version {SCHEMA_VERSION} (update the library)"
                ),
            ),
            Some(_) => self.err(
                "version",
                format!("only version {SCHEMA_VERSION} is supported"),
            ),
        }
        let title = self.string(map, "title", "").unwrap_or_default();
        let theme = map
            .get("theme")
            .map(|t| self.theme(t, "theme"))
            .unwrap_or_default();
        let mut state = BTreeMap::new();
        if let Some(s) = map.get("state") {
            if let Some(entries) = self.object(s, "state") {
                for (key, value) in entries {
                    let path = join("state", key);
                    if !valid_name(key) {
                        self.err(&path, format!("state keys use {NAME_RULE}"));
                    }
                    match value {
                        Json::Bool(b) => drop(state.insert(key.clone(), StateValue::Bool(*b))),
                        Json::Number(n) if n.is_finite() => {
                            if (*n as f32).is_finite() {
                                drop(state.insert(key.clone(), StateValue::Number(*n)));
                            } else {
                                self.err(&path, F32_RANGE);
                            }
                        }
                        Json::String(t) => {
                            drop(state.insert(key.clone(), StateValue::Text(t.clone())))
                        }
                        _ => self.err(&path, "state values are bool, number or string"),
                    }
                }
            }
        }
        let mut pages = Vec::new();
        match (map.get("pages"), map.get("root")) {
            (Some(_), Some(_)) => self.err("root", "use either `pages` or `root`"),
            (None, None) => self.err("", "missing `pages` or `root`"),
            (None, Some(root)) => {
                self.single_root = true;
                pages.push(Page {
                    id: "main".to_owned(),
                    title: title.clone(),
                    root: self.node(root, "root"),
                })
            }
            (Some(Json::Array(items)), None) => {
                if items.is_empty() {
                    self.err("pages", "at least one page");
                }
                for (i, item) in items.iter().enumerate() {
                    let path = format!("pages[{i}]");
                    let Some(page) = self.object(item, &path) else {
                        continue;
                    };
                    self.check_keys(page, &["id", "title", "root"], &path);
                    let id = self.string(page, "id", &path).unwrap_or_default();
                    if !valid_name(&id) {
                        self.err(
                            &join(&path, "id"),
                            format!("page id required ({NAME_RULE})"),
                        );
                    }
                    let page_title = self.string(page, "title", &path).unwrap_or_default();
                    let root = match page.get("root") {
                        Some(r) => self.node(r, &join(&path, "root")),
                        None => {
                            self.err(&join(&path, "root"), "missing");
                            Node::default()
                        }
                    };
                    pages.push(Page {
                        id,
                        title: page_title,
                        root,
                    });
                }
            }
            (Some(_), None) => self.err("pages", "expected an array"),
        }
        let start = self
            .string(map, "start", "")
            .or_else(|| pages.first().map(|p| p.id.clone()))
            .unwrap_or_default();
        let screen = Screen {
            title,
            theme,
            state,
            pages,
            start,
        };
        self.cross_check(&screen);
        screen
    }

    fn theme(&mut self, value: &Json, path: &str) -> ThemeSpec {
        let mut spec = ThemeSpec::default();
        let Some(map) = self.object(value, path) else {
            return spec;
        };
        self.check_keys(
            map,
            &["preset", "seed", "variant", "dark", "contrast"],
            path,
        );
        if let Some(preset) = self.string(map, "preset", path) {
            if crate::design::ThemePreset::find(&preset).is_none() {
                self.err(&join(path, "preset"), format!("unknown preset `{preset}`"));
            }
            spec.preset = Some(preset);
        }
        if let Some(seed) = self.string(map, "seed", path) {
            spec.seed = color_from_text(&seed);
            if spec.seed.is_none() {
                self.err(&join(path, "seed"), "expected #RRGGBB");
            }
        }
        if let Some(variant) = self.string(map, "variant", path) {
            spec.variant = variant_from_name(&variant);
            if spec.variant.is_none() {
                self.err(
                    &join(path, "variant"),
                    format!("unknown variant `{variant}`"),
                );
            }
        }
        spec.dark = self.boolean(map, "dark", path);
        if let Some(contrast) = self.string(map, "contrast", path) {
            spec.contrast = match contrast.as_str() {
                "standard" => Some(ContrastLevel::Standard),
                "medium" => Some(ContrastLevel::Medium),
                "high" => Some(ContrastLevel::High),
                _ => {
                    self.err(&join(path, "contrast"), "standard, medium or high");
                    None
                }
            };
        }
        spec
    }

    fn node(&mut self, value: &Json, path: &str) -> Node {
        self.node_at(value, path, 0)
    }

    fn node_at(&mut self, value: &Json, path: &str, depth: usize) -> Node {
        let mut node = Node::default();
        if depth > 48 {
            self.err(path, "tree too deep");
            return node;
        }
        let Some(map) = self.object(value, path) else {
            return node;
        };
        let kind = match self.string(map, "type", path) {
            Some(name) => match NodeKind::from_name(&name) {
                Some(kind) => Some(kind),
                None => {
                    self.err(&join(path, "type"), format!("unknown component `{name}`"));
                    None
                }
            },
            None => {
                self.err(&join(path, "type"), "missing");
                None
            }
        };
        node.kind = kind;
        let Some(kind) = kind else { return node };
        let mut allowed = vec!["type", "id"];
        allowed.extend_from_slice(kind.allowed_keys());
        allowed.extend_from_slice(&super::layout_spec::LAYOUT_KEYS);
        self.check_keys(map, &allowed, path);
        node.id = self.string(map, "id", path);
        if let Some(id) = &node.id {
            if !valid_name(id) {
                self.err(&join(path, "id"), format!("ids use {NAME_RULE}"));
            }
        }
        node.text = self.string(map, "text", path);
        node.label = self.string(map, "label", path);
        node.bind = self.string(map, "bind", path);
        node.variant = self.string(map, "variant", path);
        node.gap = self.non_negative_number(map, "gap", path);
        node.layout = self.layout(map, path);
        // A number is also kept here (the column and row path); `layout`
        // already reported it when it is negative or out of range.
        if let Some(Json::Number(n)) = map.get("padding") {
            node.padding = Some(*n as f32).filter(|v| v.is_finite() && *v >= 0.0);
        }
        node.min = self.number(map, "min", path);
        node.max = self.number(map, "max", path);
        node.steps = self.steps(map, path);
        node.password = self.boolean(map, "password", path).unwrap_or(false);
        node.disabled = self.boolean(map, "disabled", path).unwrap_or(false);
        node.on_click = self.string(map, "on_click", path);
        node.on_change = self.string(map, "on_change", path);
        node.on_submit = self.string(map, "on_submit", path);
        if let Some(variant) = &node.variant {
            let ok = match kind {
                NodeKind::Button => {
                    ["filled", "elevated", "tonal", "outlined", "text"].contains(&variant.as_str())
                }
                NodeKind::Card => ["elevated", "filled", "outlined"].contains(&variant.as_str()),
                _ => true,
            };
            if !ok {
                self.err(
                    &join(path, "variant"),
                    format!("unknown variant `{variant}`"),
                );
            }
        }
        if matches!(kind, NodeKind::Text | NodeKind::Heading)
            && node.text.is_none() == node.bind.is_none()
        {
            self.err(path, "give exactly one of `text` or `bind`");
        }
        if kind == NodeKind::Button && node.label.is_none() {
            self.err(&join(path, "label"), "missing");
        }
        if kind == NodeKind::Slider {
            let (min, max) = (node.min.unwrap_or(0.0), node.max.unwrap_or(100.0));
            if min >= max {
                self.err(path, "`min` must be below `max`");
            }
        }
        if kind.bind_kind().is_some()
            && !matches!(kind, NodeKind::Text | NodeKind::Heading)
            && node.bind.is_none()
        {
            self.err(&join(path, "bind"), "missing");
        }
        if let Some(children) = map.get("children") {
            match children {
                Json::Array(items) => {
                    if kind == NodeKind::Scroll && items.len() != 1 {
                        self.err(&join(path, "children"), "scroll takes exactly one child");
                    }
                    for (i, item) in items.iter().enumerate() {
                        let child_path = format!("{}[{i}]", join(path, "children"));
                        node.children
                            .push(self.node_at(item, &child_path, depth + 1));
                    }
                }
                _ => self.err(&join(path, "children"), "expected an array"),
            }
        } else if kind == NodeKind::Scroll {
            self.err(&join(path, "children"), "scroll takes exactly one child");
        }
        debug_assert!(kind.is_container() || node.children.is_empty());
        node
    }

    /// A length: a number of dp, or a CSS length as text (`"50%"`,
    /// `"auto"`, `"12dp"`, `"calc(100% - 16dp)"`).
    fn length(&mut self, map: &BTreeMap<String, Json>, key: &str, path: &str) -> Option<CssValue> {
        self.length_in(map, key, path, false)
    }

    fn length_in(
        &mut self,
        map: &BTreeMap<String, Json>,
        key: &str,
        path: &str,
        signed: bool,
    ) -> Option<CssValue> {
        let value = map.get(key)?;
        self.length_value_signed(value, &join(path, key), signed)
    }

    /// `steps` of a slider: a whole number from 1 to 10,000.
    fn steps(&mut self, map: &BTreeMap<String, Json>, path: &str) -> Option<u32> {
        match map.get("steps")? {
            Json::Number(n) if n.fract() == 0.0 && (1.0..=10_000.0).contains(n) => Some(*n as u32),
            Json::Number(_) => {
                self.err(
                    &join(path, "steps"),
                    "steps must be a whole number from 1 to 10000",
                );
                None
            }
            _ => {
                self.err(&join(path, "steps"), "expected a number");
                None
            }
        }
    }

    /// A length; `signed` lets it be negative (margin, inset).
    fn length_value_signed(&mut self, value: &Json, path: &str, signed: bool) -> Option<CssValue> {
        match value {
            Json::Number(n) if n.is_finite() => {
                let dp = self.fits_f32(*n, path)?;
                if dp < 0.0 && !signed {
                    self.err(path, "must not be negative");
                    return None;
                }
                Some(CssValue::Dp(dp))
            }
            Json::String(text) => match CssValue::parse(text) {
                Ok(v) if !signed && is_negative_length(&v) => {
                    self.err(path, "must not be negative");
                    None
                }
                Ok(v) => Some(v),
                Err(e) => {
                    self.err(path, format!("not a length: {e}"));
                    None
                }
            },
            _ => {
                self.err(path, "expected a number (dp) or a length such as \"50%\"");
                None
            }
        }
    }

    /// A name from a fixed list, converted by `parse`.
    fn keyword<T>(
        &mut self,
        map: &BTreeMap<String, Json>,
        key: &str,
        path: &str,
        parse: fn(&str) -> Option<T>,
        expected: &str,
    ) -> Option<T> {
        let name = self.string(map, key, path)?;
        let value = parse(&name);
        if value.is_none() {
            self.err(
                &join(path, key),
                format!("unknown value `{name}` ({expected})"),
            );
        }
        value
    }

    /// Sides: one length for all of them, or an object with `top`, `right`,
    /// `bottom`, `left`, `start`, `end`, `horizontal`, `vertical` and `all`.
    /// `signed`: the sides may be negative (`margin`, `inset`); `padding` and
    /// `border` may not.
    fn sides(
        &mut self,
        map: &BTreeMap<String, Json>,
        key: &str,
        path: &str,
        signed: bool,
    ) -> Option<SidesSpec> {
        let value = map.get(key)?;
        let path = join(path, key);
        let Json::Object(sides) = value else {
            return self
                .length_value_signed(value, &path, signed)
                .map(SidesSpec::all);
        };
        self.check_keys(
            sides,
            &[
                "all",
                "horizontal",
                "vertical",
                "top",
                "right",
                "bottom",
                "left",
                "start",
                "end",
            ],
            &path,
        );
        let mut spec = SidesSpec::default();
        if let Some(all) = self.length_in(sides, "all", &path, signed) {
            spec = SidesSpec::all(all);
        }
        if let Some(h) = self.length_in(sides, "horizontal", &path, signed) {
            spec.left = Some(h.clone());
            spec.right = Some(h);
        }
        if let Some(v) = self.length_in(sides, "vertical", &path, signed) {
            spec.top = Some(v.clone());
            spec.bottom = Some(v);
        }
        for (side, slot) in [
            ("top", &mut spec.top),
            ("right", &mut spec.right),
            ("bottom", &mut spec.bottom),
            ("left", &mut spec.left),
            ("start", &mut spec.start),
            ("end", &mut spec.end),
        ] {
            if let Some(v) = self.length_in(sides, side, &path, signed) {
                *slot = Some(v);
            }
        }
        Some(spec)
    }

    /// The layout fields of a component.
    fn layout(&mut self, map: &BTreeMap<String, Json>, path: &str) -> LayoutSpec {
        use super::layout_spec as names;
        let non_negative = |v: &mut Self, key: &str, value: Option<f32>| -> Option<f32> {
            match value {
                Some(x) if x < 0.0 => {
                    v.err(&join(path, key), "must not be negative");
                    None
                }
                other => other,
            }
        };
        let grow = self.number(map, "grow", path);
        let shrink = self.number(map, "shrink", path);
        let ratio = self.number(map, "aspect_ratio", path);
        let aspect_ratio = match ratio {
            Some(r) if r <= 0.0 => {
                self.err(&join(path, "aspect_ratio"), "must be above zero");
                None
            }
            other => other,
        };
        // A number is also kept in `Node::padding` (the column and row path).
        let padding = self.sides(map, "padding", path, false);
        LayoutSpec {
            width: self.length(map, "width", path),
            height: self.length(map, "height", path),
            min_width: self.length(map, "min_width", path),
            min_height: self.length(map, "min_height", path),
            max_width: self.length(map, "max_width", path),
            max_height: self.length(map, "max_height", path),
            grow: non_negative(self, "grow", grow),
            shrink: non_negative(self, "shrink", shrink),
            basis: self.length(map, "basis", path),
            align_items: self.keyword(
                map,
                "align_items",
                path,
                names::align_items_from_name,
                "start, center, end, stretch or baseline",
            ),
            align_self: self.keyword(
                map,
                "align_self",
                path,
                names::align_self_from_name,
                "auto, start, center, end, stretch or baseline",
            ),
            justify_content: self.keyword(
                map,
                "justify_content",
                path,
                names::justify_from_name,
                "start, center, end, space_between, space_around or space_evenly",
            ),
            align_content: self.keyword(
                map,
                "align_content",
                path,
                names::align_content_from_name,
                "start, center, end, stretch, space_between, space_around or space_evenly",
            ),
            wrap: self.keyword(
                map,
                "wrap",
                path,
                names::wrap_from_name,
                "nowrap, wrap or wrap_reverse",
            ),
            margin: self.sides(map, "margin", path, true),
            padding,
            border: self.sides(map, "border", path, false),
            position: self.keyword(
                map,
                "position",
                path,
                names::position_from_name,
                "relative or absolute",
            ),
            inset: self.sides(map, "inset", path, true),
            aspect_ratio,
            display: self.keyword(
                map,
                "display",
                path,
                names::display_from_name,
                "flex or none",
            ),
            row_gap: self.length(map, "row_gap", path),
            column_gap: self.length(map, "column_gap", path),
            direction: self.keyword(
                map,
                "direction",
                path,
                names::direction_from_name,
                "ltr, rtl or inherit",
            ),
        }
    }

    /// Bindings, navigation targets and ids across the whole screen. Each
    /// problem is reported at the path of its node
    /// (`pages[0].root.children[2].bind`).
    fn cross_check(&mut self, screen: &Screen) {
        let page_ids: BTreeSet<&str> = screen.pages.iter().map(|p| p.id.as_str()).collect();
        if page_ids.len() != screen.pages.len() {
            self.err("pages", "duplicate page id");
        }
        if !screen.pages.is_empty() && !page_ids.contains(screen.start.as_str()) {
            self.err("start", format!("unknown page `{}`", screen.start));
        }
        let mut ids = BTreeSet::new();
        let mut problems = Vec::new();
        for (i, page) in screen.pages.iter().enumerate() {
            let root_path = if self.single_root {
                "root".to_owned()
            } else {
                format!("pages[{i}].root")
            };
            cross_check_node(
                &page.root,
                &root_path,
                screen,
                &page_ids,
                &mut ids,
                &mut problems,
            );
        }
        for (path, message) in problems {
            self.err(&path, message);
        }
    }
}

fn cross_check_node(
    n: &Node,
    path: &str,
    screen: &Screen,
    page_ids: &BTreeSet<&str>,
    ids: &mut BTreeSet<String>,
    problems: &mut Vec<(String, String)>,
) {
    if let Some(kind) = n.kind {
        if let Some(id) = &n.id {
            if !ids.insert(id.clone()) {
                problems.push((join(path, "id"), format!("duplicate id `{id}`")));
            }
        }
        if let (Some(bind), Some(need)) = (&n.bind, kind.bind_kind()) {
            let at = join(path, "bind");
            match screen.state.get(bind) {
                None => problems.push((at, format!("`bind` to undeclared state `{bind}`"))),
                Some(v) if kind_matches(v, need, kind) => {}
                Some(v) => problems.push((
                    at,
                    format!(
                        "`{bind}` is {} but {} needs {need}",
                        v.kind_name(),
                        kind.name()
                    ),
                )),
            }
        }
        for (key, action) in [
            ("on_click", &n.on_click),
            ("on_change", &n.on_change),
            ("on_submit", &n.on_submit),
        ] {
            let Some(action) = action else { continue };
            if let Some(target) = action.strip_prefix("navigate:") {
                if !page_ids.contains(target) {
                    problems.push((
                        join(path, key),
                        format!("navigate to unknown page `{target}`"),
                    ));
                }
            } else if action.is_empty() {
                problems.push((join(path, key), "empty action".to_owned()));
            }
        }
    }
    for (i, child) in n.children.iter().enumerate() {
        let child_path = format!("{}[{i}]", join(path, "children"));
        cross_check_node(child, &child_path, screen, page_ids, ids, problems);
    }
}

/// A plain negative length (`-4dp`, `-10%`); expressions are not inspected.
fn is_negative_length(value: &CssValue) -> bool {
    use CssValue as V;
    match value {
        V::Px(x)
        | V::Dp(x)
        | V::Rem(x)
        | V::Em(x)
        | V::Percent(x)
        | V::Vw(x)
        | V::Vh(x)
        | V::Vmin(x)
        | V::Vmax(x)
        | V::Svh(x)
        | V::Lvh(x)
        | V::Dvh(x)
        | V::Svw(x)
        | V::Lvw(x)
        | V::Dvw(x) => *x < 0.0,
        _ => false,
    }
}

/// Text and headings may show any state value; inputs need their exact type.
fn kind_matches(value: &StateValue, need: &str, kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Text | NodeKind::Heading) || value.kind_name() == need
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}
