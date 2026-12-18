//! One rule for resolving a Material Symbol name typed by an app.
//!
//! Every widget that takes a symbol name (toolbar, FAB menu, icon button)
//! resolves it through [`symbol_codepoint`], so a wrong name gives the same
//! answer everywhere: nothing is drawn for it, and in debug builds one
//! warning per name and process is printed to stderr and kept as an
//! `icon_missing` fault (`read_faults` of the MCP, the observer).
//!
//! The rule lives in the widget kit, not in `md3-icons`: the catalog crate
//! knows no widget (see `docs/referencia/arquitetura.md`, "Where new code
//! goes", item 5). `iron-controls` and `iron-components` both reach it, the
//! latter through `iron-controls`.

use std::cell::RefCell;
use std::collections::HashSet;

iron_thread_store::thread_store! {
    static WARNED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// Prints `[iron] <owner>: icon "<name>" <why>` and keeps it as an
/// `icon_missing` fault, once per name (debug builds only), and returns
/// whether this call was the first for that name.
///
/// The name is the key: the same wrong name used by two widgets warns once.
/// Release builds print nothing and return `false`.
pub fn warn_icon_once(owner: &str, name: &str, why: &str) -> bool {
    if !cfg!(debug_assertions) {
        return false;
    }
    let first = WARNED.with(|w| match w.try_borrow_mut() {
        Ok(mut set) => set.insert(name.to_owned()),
        Err(_) => false,
    });
    if first {
        let message = format!("{owner}: icon {name:?} {why}");
        eprintln!("[iron] {message}");
        // A GUI app has no stderr to read: the fault reaches `read_faults`
        // and the observer (IMM-V3).
        iron_engine_runtime::observe::record_fault("icon_missing", message);
    }
    first
}

/// Names that already produced a warning on this thread, sorted. Debug
/// builds only; empty in release. Meant for tests.
pub fn warned_icon_names() -> Vec<String> {
    let mut names: Vec<String> = WARNED.with(|w| match w.try_borrow() {
        Ok(set) => set.iter().cloned().collect(),
        Err(_) => Vec::new(),
    });
    names.sort();
    names
}

/// Resolves a Material Symbol name to its code point. An unknown name gives
/// `None` and one debug warning (see [`warn_icon_once`]); `owner` is the
/// widget name shown in the message.
pub fn symbol_codepoint(owner: &str, name: &str) -> Option<char> {
    symbol_codepoint_or(owner, name, "the symbol is not drawn")
}

/// [`symbol_codepoint`] for a widget that does something else with an
/// unknown name (the toolbar paints a marker): `consequence` ends the
/// warning, after "is not a Material Symbol name; ". The lookup and the
/// once-per-name rule are the same.
pub fn symbol_codepoint_or(owner: &str, name: &str, consequence: &str) -> Option<char> {
    let found = md3_icons::find_symbol(name).map(|s| s.codepoint);
    if found.is_none() {
        warn_icon_once(
            owner,
            name,
            &format!("is not a Material Symbol name; {consequence}"),
        );
    }
    found
}

/// What an icon string names: the one rule for every widget that takes an
/// icon as `&'static str` (toolbar items, button icons): SVG path data
/// (`Md3IconPaths::*`) or the name of a Material Symbol (`"undo"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconSource {
    /// SVG path data (viewBox 24), drawn from the icon atlas.
    Path(&'static str),
    /// Material Symbol code point and the style it is drawn in: Outlined
    /// when that font is there, else the first style the app ships
    /// ([`symbol_style`]).
    Symbol(char, md3_icons::MaterialSymbolStyle),
    /// Nothing drawable: neither a path nor a known name, or a name while
    /// no symbol font is available.
    Missing,
}

impl IconSource {
    /// The draw command of the icon, a `size_dp` square at (`x`, `y`);
    /// `None` for [`IconSource::Missing`].
    pub fn command(
        self,
        x: f32,
        y: f32,
        size_dp: u32,
        color: [f32; 4],
        clip: [f32; 4],
    ) -> Option<iron_engine_core::core::widget::TextDrawCommand> {
        use iron_engine_core::core::widget::TextDrawCommand;
        match self {
            Self::Path(path) => Some(TextDrawCommand::icon(path, x, y, size_dp, color, clip)),
            Self::Symbol(codepoint, style) => Some(TextDrawCommand::symbol(
                codepoint, style, x, y, size_dp, color, clip,
            )),
            Self::Missing => None,
        }
    }
}

/// Resolves an icon string: SVG path first, then the Material Symbols
/// catalog by name. A string that is neither, or a name while no symbol
/// font is available, gives [`IconSource::Missing`] and one debug warning;
/// `consequence` ends the warning of an unknown name.
pub fn resolve_icon(owner: &str, icon: &'static str, consequence: &str) -> IconSource {
    if looks_like_svg_path(icon) {
        return IconSource::Path(icon);
    }
    let Some(codepoint) =
        symbol_codepoint_or(owner, icon, &format!("nor an SVG path, so {consequence}"))
    else {
        return IconSource::Missing;
    };
    if let Some(style) = symbol_style() {
        return IconSource::Symbol(codepoint, style);
    }
    warn_icon_once(
        owner,
        icon,
        "is a Material Symbol but no symbol font is available; register one (`iron icons`), enable a `symbols-*` feature of md3-icons or pass an SVG path (Md3IconPaths::*)",
    );
    IconSource::Missing
}

/// The style an icon given by name is drawn in: Outlined, the default of
/// the library, when its font is there; else the first style with a font
/// (an app that ships only its Rounded subset gets Rounded icons, where
/// they were drawn in Outlined and showed nothing, IMM-V3). `None` with no
/// symbol font at all.
pub fn symbol_style() -> Option<md3_icons::MaterialSymbolStyle> {
    md3_icons::MaterialSymbolStyle::ALL
        .into_iter()
        .find(|style| style.is_available())
}

/// SVG path data starts with a move-to (`M`/`m`) followed by a coordinate.
pub fn looks_like_svg_path(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some('M' | 'm'))
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '.' | ' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_name_resolves_and_does_not_warn() {
        assert!(symbol_codepoint("Test", "undo").is_some());
        assert!(!warned_icon_names().contains(&"undo".to_owned()));
    }

    #[test]
    fn unknown_name_warns_once() {
        assert_eq!(symbol_codepoint("Test", "lookup_wrong_name_a"), None);
        assert_eq!(symbol_codepoint("Other", "lookup_wrong_name_a"), None);
        let n = warned_icon_names()
            .iter()
            .filter(|n| n.as_str() == "lookup_wrong_name_a")
            .count();
        assert_eq!(n, usize::from(cfg!(debug_assertions)));
    }
}
