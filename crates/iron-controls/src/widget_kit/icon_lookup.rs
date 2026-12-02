//! One rule for resolving a Material Symbol name typed by an app.
//!
//! Every widget that takes a symbol name (toolbar, FAB menu, icon button)
//! resolves it through [`symbol_codepoint`], so a wrong name gives the same
//! answer everywhere: nothing is drawn for it, and in debug builds one
//! warning per name and process is printed to stderr.
//!
//! The rule lives in the widget kit, not in `md3-icons`: the catalog crate
//! knows no widget (see `docs/referencia/arquitetura.md`, "Where new code
//! goes", item 5). `iron-controls` and `iron-components` both reach it, the
//! latter through `iron-controls`.

use std::cell::RefCell;
use std::collections::HashSet;

thread_local! {
    static WARNED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// Prints `[iron] <owner>: icon "<name>" <why>` once per name (debug builds
/// only) and returns whether this call was the first for that name.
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
        eprintln!("[iron] {owner}: icon {name:?} {why}");
    }
    first
}

/// Names that already produced a warning on this thread, sorted. Debug
/// builds only; empty in release. Meant for tests.
#[doc(hidden)]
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
