//! Command registry (`CommandRegistry`): registration, execution, recents and shortcuts.

use super::*;

pub(super) struct Entry {
    pub(super) command: Command,
    pub(super) title: PreparedText,
    pub(super) keywords: Vec<PreparedText>,
}

pub(super) struct RegistryInner {
    pub(super) entries: Vec<Entry>,
    pub(super) index: HashMap<String, usize>,
    pub(super) shortcuts: ShortcutRegistry<String>,
    pub(super) recents: VecDeque<String>,
    pub(super) recent_capacity: usize,
    pub(super) scratch: FuzzyScratch,
    pub(super) query: Vec<char>,
    pub(super) last_run: Option<String>,
}

/// Shared table of commands (cloning shares it). See the module.
///
/// ```
/// use iron_components::widgets::command_palette::{Command, CommandRegistry};
/// let registry = CommandRegistry::new();
/// registry.register(Command::new("file.open", "Abrir arquivo")).ok();
/// assert!(registry.run("file.open"));
/// assert_eq!(registry.recents(), vec!["file.open".to_string()]);
/// ```
#[derive(Clone)]
pub struct CommandRegistry {
    pub(super) inner: Rc<RefCell<RegistryInner>>,
}

impl Default for CommandRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for CommandRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.inner.borrow();
        f.debug_struct("CommandRegistry")
            .field("commands", &inner.entries.len())
            .field("recents", &inner.recents)
            .finish_non_exhaustive()
    }
}

impl CommandRegistry {
    /// Creates an empty command registry.
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(RegistryInner {
                entries: Vec::new(),
                index: HashMap::new(),
                shortcuts: ShortcutRegistry::new(),
                recents: VecDeque::new(),
                recent_capacity: DEFAULT_RECENT_CAPACITY,
                scratch: FuzzyScratch::default(),
                query: Vec::new(),
                last_run: None,
            })),
        }
    }

    /// Recents kept (most recent first); older ones fall off.
    pub fn with_recent_capacity(self, capacity: usize) -> Self {
        self.set_recent_capacity(capacity);
        self
    }

    /// Sets the maximum number of recent commands.
    pub fn set_recent_capacity(&self, capacity: usize) {
        let mut inner = self.inner.borrow_mut();
        inner.recent_capacity = capacity;
        inner.recents.truncate(capacity);
    }

    /// Adds a command; its shortcut becomes a global shortcut.
    pub fn register(&self, command: Command) -> Result<(), CommandError> {
        let mut inner = self.inner.borrow_mut();
        if inner.index.contains_key(&command.id) {
            return Err(CommandError::DuplicateId(command.id));
        }
        if let Some(chord) = command.shortcut {
            if let Err(conflict) =
                inner
                    .shortcuts
                    .register(chord, ShortcutScope::Global, command.id.clone())
            {
                return Err(CommandError::ShortcutConflict {
                    chord,
                    existing: conflict.existing,
                });
            }
        }
        let entry = Entry {
            title: PreparedText::new(&command.title),
            keywords: command
                .keywords
                .iter()
                .map(|k| PreparedText::new(k))
                .collect(),
            command,
        };
        let at = inner.entries.len();
        inner.index.insert(entry.command.id.clone(), at);
        inner.entries.push(entry);
        Ok(())
    }

    /// Removes a command (and its shortcut and recent entry).
    pub fn unregister(&self, id: &str) -> Option<Command> {
        let mut inner = self.inner.borrow_mut();
        let at = inner.index.remove(id)?;
        let entry = inner.entries.remove(at);
        let ids: Vec<(String, usize)> = inner
            .entries
            .iter()
            .enumerate()
            .skip(at)
            .map(|(i, e)| (e.command.id.clone(), i))
            .collect();
        for (key, i) in ids {
            inner.index.insert(key, i);
        }
        if let Some(chord) = entry.command.shortcut {
            inner.shortcuts.unregister(chord, ShortcutScope::Global);
        }
        inner.recents.retain(|r| r != id);
        Some(entry.command)
    }

    /// Number of registered commands.
    pub fn len(&self) -> usize {
        self.inner.borrow().entries.len()
    }

    /// Indicates whether there are no registered commands.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Indicates whether a command with the given id exists.
    pub fn contains(&self, id: &str) -> bool {
        self.inner.borrow().index.contains_key(id)
    }

    /// Copy of the command `id`.
    pub fn get(&self, id: &str) -> Option<Command> {
        let inner = self.inner.borrow();
        inner
            .index
            .get(id)
            .and_then(|i| inner.entries.get(*i))
            .map(|entry| entry.command.clone())
    }

    /// Indicates whether the command is enabled.
    pub fn is_enabled(&self, id: &str) -> bool {
        self.get(id).is_some_and(|c| c.is_enabled())
    }

    /// Runs `id` when it exists and is enabled; it becomes the most recent.
    pub fn run(&self, id: &str) -> bool {
        let action = {
            let mut inner = self.inner.borrow_mut();
            let Some(at) = inner.index.get(id).copied() else {
                return false;
            };
            let Some(entry) = inner.entries.get(at) else {
                return false;
            };
            let command = &entry.command;
            if !command.is_enabled() {
                return false;
            }
            let action = command.action.clone();
            inner.recents.retain(|r| r != id);
            inner.recents.push_front(id.to_owned());
            let cap = inner.recent_capacity;
            inner.recents.truncate(cap);
            inner.last_run = Some(id.to_owned());
            action
        };
        if let Some(action) = action {
            action();
        }
        true
    }

    /// Ids of the recently run commands, most recent first.
    pub fn recents(&self) -> Vec<String> {
        self.inner.borrow().recents.iter().cloned().collect()
    }

    /// Clears the list of recent commands.
    pub fn clear_recents(&self) {
        self.inner.borrow_mut().recents.clear();
    }

    /// Id of the last command run.
    pub fn last_run(&self) -> Option<String> {
        self.inner.borrow().last_run.clone()
    }

    /// Command bound to the chord of `event`, if any.
    pub fn resolve_shortcut(&self, event: &DomEvent) -> Option<String> {
        self.inner.borrow().shortcuts.resolve(event, &[]).cloned()
    }

    /// Runs the command bound to `event`'s chord. `true` when one ran.
    pub fn handle_shortcut(&self, event: &DomEvent) -> bool {
        self.resolve_shortcut(event).is_some_and(|id| self.run(&id))
    }

    /// Copy of the shortcut table (command id per chord).
    pub fn shortcuts(&self) -> ShortcutRegistry<String> {
        self.inner.borrow().shortcuts.clone()
    }

    pub(super) fn item(entry: &Entry, order: usize, platform: KeyPlatform) -> PaletteItem {
        let c = &entry.command;
        PaletteItem {
            id: c.id.clone(),
            title: c.title.clone(),
            section: c.section.clone(),
            shortcut: c.shortcut.map(|s| s.display(platform)),
            icon: c.icon,
            enabled: c.is_enabled(),
            score: 0,
            positions: Vec::new(),
            order,
            source: 0,
        }
    }
}
