//! Declarative description of a settings page: sections and items, each item
//! bound to a signal of the app.

use std::ops::RangeInclusive;
use std::rc::Rc;

use iron_engine_core::core::graph::Signal;
use iron_engine_core::core::widget::Widget;

/// Builds the widget of a [`SettingKind::Custom`] item (called once, when the
/// page mounts).
pub type CustomSettingBuilder = Box<dyn Fn() -> Box<dyn Widget>>;

/// A value a setting can hold; used for defaults and for "restore default".
#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    /// On/off ([`SettingKind::Toggle`]).
    Bool(bool),
    /// Selected option ([`SettingKind::Choice`]).
    Index(usize),
    /// Number ([`SettingKind::Slider`]).
    Number(f32),
    /// Text ([`SettingKind::Text`]).
    Text(String),
}

impl From<bool> for SettingValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}
impl From<usize> for SettingValue {
    fn from(value: usize) -> Self {
        Self::Index(value)
    }
}
impl From<f32> for SettingValue {
    fn from(value: f32) -> Self {
        Self::Number(value)
    }
}
impl From<String> for SettingValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}
impl From<&str> for SettingValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

/// What an item edits, and the signal it is bound to.
pub enum SettingKind {
    /// On/off, shown as an `Md3Switch`.
    Toggle(Signal<bool>),
    /// One of `options`, shown as an `Md3Select`.
    Choice {
        /// Option labels.
        options: Vec<String>,
        /// Index of the selected option.
        selected: Signal<usize>,
    },
    /// A number in `range`, shown as an `Md3Slider`.
    Slider {
        /// Smallest and largest value.
        range: RangeInclusive<f32>,
        /// Distance between stops; 0 (or less) is continuous.
        step: f32,
        /// Current value.
        value: Signal<f32>,
    },
    /// Free text, shown as an `Md3TextField`.
    Text(Signal<String>),
    /// A row that opens `page` as a subpage (pushed like a navigation).
    Link {
        /// The subpage.
        page: Box<SettingsSection>,
        /// Called when the row is activated, before the subpage opens.
        on_click: Option<Rc<dyn Fn()>>,
    },
    /// Any widget, built once when the page mounts.
    Custom(CustomSettingBuilder),
}

impl std::fmt::Debug for SettingKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Toggle(_) => f.write_str("Toggle"),
            Self::Choice { options, .. } => f
                .debug_struct("Choice")
                .field("options", options)
                .finish_non_exhaustive(),
            Self::Slider { range, step, .. } => f
                .debug_struct("Slider")
                .field("range", range)
                .field("step", step)
                .finish_non_exhaustive(),
            Self::Text(_) => f.write_str("Text"),
            Self::Link { page, .. } => f
                .debug_struct("Link")
                .field("page", &page.id)
                .finish_non_exhaustive(),
            Self::Custom(_) => f.write_str("Custom"),
        }
    }
}

/// One setting: a title, an optional description, search keywords, an
/// optional default and what it edits.
///
/// ```
/// use iron_components::widgets::settings::SettingItem;
/// use iron_engine_core::core::graph::Signal;
///
/// let wifi = Signal::new(true);
/// let item = SettingItem::toggle("wifi", "Wi-Fi", wifi)
///     .with_description("Connect to known networks")
///     .with_keywords(["wireless", "network"])
///     .with_default(true);
/// assert!(item.is_default());
/// ```
#[derive(Debug)]
pub struct SettingItem {
    /// Stable id (unique in the schema).
    pub id: String,
    /// Title, also the accessible name of the control.
    pub title: String,
    /// Supporting text, also the accessible description of the control.
    pub description: Option<String>,
    /// Value restored by "restore default"; `None` for no default.
    pub default: Option<SettingValue>,
    /// Extra words the search matches.
    pub keywords: Vec<String>,
    /// What the item edits.
    pub kind: SettingKind,
}

impl SettingItem {
    /// An item of any kind.
    pub fn new(id: impl Into<String>, title: impl Into<String>, kind: SettingKind) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            default: None,
            keywords: Vec::new(),
            kind,
        }
    }

    /// On/off item bound to `value`.
    pub fn toggle(id: impl Into<String>, title: impl Into<String>, value: Signal<bool>) -> Self {
        Self::new(id, title, SettingKind::Toggle(value))
    }

    /// One-of-`options` item bound to the selected index.
    pub fn choice(
        id: impl Into<String>,
        title: impl Into<String>,
        options: impl IntoIterator<Item = impl Into<String>>,
        selected: Signal<usize>,
    ) -> Self {
        let options = options.into_iter().map(Into::into).collect();
        Self::new(id, title, SettingKind::Choice { options, selected })
    }

    /// Number item over `range` (`step` 0 is continuous).
    pub fn slider(
        id: impl Into<String>,
        title: impl Into<String>,
        range: RangeInclusive<f32>,
        step: f32,
        value: Signal<f32>,
    ) -> Self {
        Self::new(id, title, SettingKind::Slider { range, step, value })
    }

    /// Text item bound to `value`.
    pub fn text(id: impl Into<String>, title: impl Into<String>, value: Signal<String>) -> Self {
        Self::new(id, title, SettingKind::Text(value))
    }

    /// Row that opens `page` as a subpage.
    pub fn link(id: impl Into<String>, title: impl Into<String>, page: SettingsSection) -> Self {
        Self::new(
            id,
            title,
            SettingKind::Link {
                page: Box::new(page),
                on_click: None,
            },
        )
    }

    /// Item that shows any widget, built once when the page mounts.
    pub fn custom(
        id: impl Into<String>,
        title: impl Into<String>,
        build: impl Fn() -> Box<dyn Widget> + 'static,
    ) -> Self {
        Self::new(id, title, SettingKind::Custom(Box::new(build)))
    }

    /// Supporting text (and accessible description).
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Value restored by "restore default". Ignored by links and custom items.
    pub fn with_default(mut self, default: impl Into<SettingValue>) -> Self {
        self.default = Some(default.into());
        self
    }

    /// Extra words the search matches (synonyms, technical names).
    pub fn with_keywords(mut self, keywords: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// For a link: called when the row is activated, before the subpage opens.
    pub fn with_on_click(mut self, callback: impl Fn() + 'static) -> Self {
        if let SettingKind::Link { on_click, .. } = &mut self.kind {
            *on_click = Some(Rc::new(callback));
        }
        self
    }

    /// The current value of the bound signal (untracked); `None` for links
    /// and custom items.
    pub fn value(&self) -> Option<SettingValue> {
        self.kind.value()
    }

    /// True when the item has no default or its value equals the default.
    pub fn is_default(&self) -> bool {
        match (&self.default, self.value()) {
            (Some(default), Some(value)) => *default == value,
            _ => true,
        }
    }

    /// Writes the default into the bound signal; false when there is none
    /// (or its type does not match the item).
    pub fn reset(&self) -> bool {
        self.default
            .as_ref()
            .is_some_and(|default| self.kind.write(default))
    }

    /// True when the (lowercase) `query` is found in the title, the
    /// description or a keyword, ignoring case.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty() || self.haystack().contains(&query)
    }

    /// Lowercase text searched for this item.
    pub(crate) fn haystack(&self) -> String {
        let mut text = self.title.to_lowercase();
        if let Some(description) = &self.description {
            text.push('\n');
            text.push_str(&description.to_lowercase());
        }
        for keyword in &self.keywords {
            text.push('\n');
            text.push_str(&keyword.to_lowercase());
        }
        text
    }
}

/// The signal an item is bound to, without the rest of the item (cheap to
/// copy into closures).
#[derive(Debug, Clone, Copy)]
pub(crate) enum ValueRef {
    Bool(Signal<bool>),
    Index(Signal<usize>),
    Number(Signal<f32>),
    Text(Signal<String>),
}

impl ValueRef {
    /// Current value; `track` records the dependency in the running scope.
    pub(crate) fn read(self, track: bool) -> SettingValue {
        match self {
            Self::Bool(s) => SettingValue::Bool(if track { s.get() } else { s.get_untracked() }),
            Self::Index(s) => SettingValue::Index(if track { s.get() } else { s.get_untracked() }),
            Self::Number(s) => {
                SettingValue::Number(if track { s.get() } else { s.get_untracked() })
            }
            Self::Text(s) => SettingValue::Text(if track { s.get() } else { s.get_untracked() }),
        }
    }

    /// Stores `value` when the types match; false otherwise.
    pub(crate) fn write(self, value: &SettingValue) -> bool {
        match (self, value) {
            (Self::Bool(s), SettingValue::Bool(v)) => {
                s.set_if_changed(*v);
            }
            (Self::Index(s), SettingValue::Index(v)) => {
                s.set_if_changed(*v);
            }
            (Self::Number(s), SettingValue::Number(v)) => {
                s.set_if_changed(*v);
            }
            (Self::Text(s), SettingValue::Text(v)) => {
                s.set_if_changed(v.clone());
            }
            _ => return false,
        }
        true
    }
}

impl SettingKind {
    /// The bound signal; `None` for links and custom items.
    pub(crate) fn value_ref(&self) -> Option<ValueRef> {
        Some(match self {
            Self::Toggle(s) => ValueRef::Bool(*s),
            Self::Choice { selected, .. } => ValueRef::Index(*selected),
            Self::Slider { value, .. } => ValueRef::Number(*value),
            Self::Text(s) => ValueRef::Text(*s),
            Self::Link { .. } | Self::Custom(_) => return None,
        })
    }

    fn value(&self) -> Option<SettingValue> {
        self.value_ref().map(|r| r.read(false))
    }

    fn write(&self, value: &SettingValue) -> bool {
        self.value_ref().is_some_and(|r| r.write(value))
    }

    /// The subpage of a link.
    pub(crate) fn subpage(&self) -> Option<&SettingsSection> {
        match self {
            Self::Link { page, .. } => Some(page),
            _ => None,
        }
    }
}

/// A headed group of items. A section reached through a
/// [`SettingItem::link`] is a subpage.
#[derive(Debug)]
pub struct SettingsSection {
    /// Stable id (unique in the schema).
    pub id: String,
    /// Heading, also the accessible name of the group.
    pub title: String,
    /// Text under the heading.
    pub description: Option<String>,
    /// The items, in order.
    pub items: Vec<SettingItem>,
}

impl SettingsSection {
    /// An empty section.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            items: Vec::new(),
        }
    }

    /// Text under the heading.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Appends an item.
    pub fn with_item(mut self, item: SettingItem) -> Self {
        self.items.push(item);
        self
    }

    /// Appends several items.
    pub fn with_items(mut self, items: impl IntoIterator<Item = SettingItem>) -> Self {
        self.items.extend(items);
        self
    }

    /// Every item of this section and of its subpages, depth first.
    pub fn all_items(&self) -> Vec<&SettingItem> {
        let mut out = Vec::new();
        self.collect_items(&mut out);
        out
    }

    fn collect_items<'a>(&'a self, out: &mut Vec<&'a SettingItem>) {
        for item in &self.items {
            out.push(item);
            if let Some(page) = item.kind.subpage() {
                page.collect_items(out);
            }
        }
    }
}

/// The whole settings page: top-level sections (subpages hang from links).
#[derive(Debug, Default)]
pub struct SettingsSchema {
    /// Top-level sections, in order.
    pub sections: Vec<SettingsSection>,
}

impl SettingsSchema {
    /// An empty schema.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a top-level section.
    pub fn with_section(mut self, section: SettingsSection) -> Self {
        self.sections.push(section);
        self
    }

    /// Every item, subpages included, depth first.
    pub fn all_items(&self) -> Vec<&SettingItem> {
        self.sections
            .iter()
            .flat_map(SettingsSection::all_items)
            .collect()
    }

    /// Finds an item by id, subpages included.
    pub fn item(&self, id: &str) -> Option<&SettingItem> {
        self.all_items().into_iter().find(|item| item.id == id)
    }

    /// Restores every item that has a default; returns how many were reset.
    pub fn reset_all(&self) -> usize {
        self.all_items()
            .into_iter()
            .filter(|item| item.reset())
            .count()
    }

    /// Items (subpages included) whose title, description or keywords
    /// contain `query`, ignoring case.
    pub fn search(&self, query: &str) -> Vec<&SettingItem> {
        self.all_items()
            .into_iter()
            .filter(|item| item.matches(query))
            .collect()
    }
}

#[cfg(feature = "security")]
impl SettingsSection {
    /// The security settings page (`Md3SecuritySettings`) as a ready
    /// section, titled with `security_settings_title` of `locale`. The page
    /// keeps its own controls and policy; its labels feed the search.
    pub fn security(
        id: impl Into<String>,
        policy: crate::security::SharedSecurityPolicy,
        locale: iron_engine_core::locale::Locale,
    ) -> Self {
        let s = iron_engine_core::locale::UiStrings::of(locale);
        let keywords = [
            s.security_profile_label,
            s.security_attempts_label,
            s.security_max_attempts,
            s.security_idle_lock_label,
            s.security_idle_minutes,
            s.security_capture_protection,
            s.security_audit_label,
            s.security_mcp_allowed,
            s.security_copy_blocked,
        ];
        let item = SettingItem::custom("security", s.security_settings_title, move || {
            Box::new(crate::security::Md3SecuritySettings::with_locale(
                policy.clone(),
                locale,
            ))
        })
        .with_keywords(keywords);
        Self::new(id, s.security_settings_title).with_item(item)
    }
}
