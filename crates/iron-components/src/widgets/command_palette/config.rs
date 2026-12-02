//! Configuration (`with_*`) of `Md3CommandPalette`.

use super::*;

impl Md3CommandPalette {
    /// Chords that open the palette (default Ctrl+K and Ctrl+Shift+P).
    pub fn with_open_shortcuts(mut self, chords: Vec<KeyChord>) -> Self {
        self.open_chords = chords;
        self
    }

    /// Adds a source after the registry.
    pub fn with_source(mut self, source: Rc<dyn PaletteSource>) -> Self {
        self.sources.push(source);
        self
    }

    /// Shortcut text style (`Ctrl+K` or `⌘K`).
    pub fn with_platform(mut self, platform: KeyPlatform) -> Self {
        self.platform = platform;
        self
    }

    /// How the rows show shortcuts: text (the default) or keycaps
    /// ([`ShortcutStyle::Kbd`], drawn by [`Md3Kbd`](crate::widgets::Md3Kbd)).
    /// Configure it before the palette opens.
    pub fn with_shortcut_style(self, style: ShortcutStyle) -> Self {
        self.state.borrow_mut().shortcut_style = style;
        self
    }

    /// How the rows show shortcuts.
    pub fn shortcut_style(&self) -> ShortcutStyle {
        self.state.borrow().shortcut_style
    }

    /// Called after an item ran from the palette.
    pub fn with_on_run(mut self, callback: impl Fn(&PaletteItem) + 'static) -> Self {
        self.on_run = Some(Rc::new(callback));
        self
    }
}
