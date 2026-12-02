//! Registrable command (`Command`) of the palette.

use super::*;

pub(super) type Action = Rc<dyn Fn()>;

/// One command of the [`CommandRegistry`].
#[derive(Clone)]
pub struct Command {
    /// Command identifier.
    pub id: String,
    /// Displayed title of the command.
    pub title: String,
    /// Section the command belongs to.
    pub section: String,
    /// Keywords used in the search.
    pub keywords: Vec<String>,
    /// Keyboard shortcut, if any.
    pub shortcut: Option<KeyChord>,
    /// Optional icon of the command.
    pub icon: Option<&'static str>,
    /// Whether the command is enabled (reactive).
    pub enabled: Prop<bool>,
    pub(super) action: Option<Action>,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Command")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("section", &self.section)
            .field("keywords", &self.keywords)
            .field("shortcut", &self.shortcut)
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

impl Command {
    /// Enabled command in the default section, without an action.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            section: DEFAULT_SECTION.to_owned(),
            keywords: Vec::new(),
            shortcut: None,
            icon: None,
            enabled: Prop::Fixed(true),
            action: None,
        }
    }
    /// Sets the command's section.
    pub fn with_section(mut self, section: impl Into<String>) -> Self {
        self.section = section.into();
        self
    }
    /// Sets the search keywords.
    pub fn with_keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }
    /// Sets the keyboard shortcut.
    pub fn with_shortcut(mut self, chord: KeyChord) -> Self {
        self.shortcut = Some(chord);
        self
    }
    /// Sets the command's icon.
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Sets whether the command is enabled.
    pub fn with_enabled(mut self, enabled: impl Into<Prop<bool>>) -> Self {
        self.enabled = enabled.into();
        self
    }
    /// What `run` does.
    pub fn with_on_run(mut self, action: impl Fn() + 'static) -> Self {
        self.action = Some(Rc::new(action));
        self
    }
    /// Current value of `enabled`.
    pub fn is_enabled(&self) -> bool {
        self.enabled.try_get().unwrap_or(false)
    }
}
