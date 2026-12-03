//! Shared menu navigation state machine.
//!
//! `Md3ContextMenu` and the cascade (`MenuCascade`, used by `Md3MenuBar`,
//! `Md3TieredMenu` and the like) repeated the same keyboard logic: lit
//! item, skipping disabled items and separators, Up/Down with wraparound, Home/End,
//! type-ahead search, mnemonic, activation and the keys that open and close
//! submenus (mirrored in RTL). This module keeps a single copy; what each
//! menu does with "next menu", "close" or "activate" stays with it.
//!
//! Nothing here runs per frame: it only reacts to keys.

use iron_engine_core::core::keyboard::{KeyCode, TypeAhead};
use iron_engine_core::js::events::{DomEvent, DomEventKind};

use super::menu::Md3MenuItem;
use super::menu_cascade::parse_mnemonic;

/// Item that receives the keyboard highlight.
pub(crate) fn focusable(item: &Md3MenuItem) -> bool {
    !item.is_disabled && !item.is_separator()
}

/// Type-ahead search over labels with a mnemonic (`&`), starting from `current`.
pub(crate) fn search_labels<'a>(
    typeahead: &mut TypeAhead,
    labels: impl Iterator<Item = &'a str>,
    current: usize,
    c: char,
    enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    let labels: Vec<String> = labels.map(|l| parse_mnemonic(l).text).collect();
    typeahead.push(c, iron_engine_core::time::Instant::now());
    typeahead.find_map(labels.len(), current, |i| {
        enabled(i).then(|| labels.get(i)).flatten()
    })
}

/// Intent of a key within a menu level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuKey {
    /// Up (`false`) or Down (`true`).
    Step(bool),
    /// Home (`true`) or End (`false`).
    Edge(bool),
    /// The arrow pointing away from the start of the text (Right in LTR).
    Open,
    /// The arrow pointing toward the start of the text (Left in LTR).
    Close,
    Escape,
    /// Enter or Space.
    Activate,
    /// The automatic repeat of a held Enter or Space; taken, and
    /// does nothing, so a held key activates once.
    HeldActivate,
    Tab,
    /// Letter or digit without Ctrl/Alt.
    Letter(char),
}

/// Reads the key of `event` (`KeyDown` only), mirroring the side arrows in RTL.
pub(crate) fn menu_key(event: &DomEvent, rtl: bool) -> Option<MenuKey> {
    let DomEventKind::KeyDown {
        key_code,
        ctrl,
        alt,
        ..
    } = event.kind
    else {
        return None;
    };
    let key = KeyCode::from_vk(key_code)?;
    Some(match key {
        KeyCode::ArrowDown => MenuKey::Step(true),
        KeyCode::ArrowUp => MenuKey::Step(false),
        KeyCode::Home => MenuKey::Edge(true),
        KeyCode::End => MenuKey::Edge(false),
        KeyCode::ArrowRight if rtl => MenuKey::Close,
        KeyCode::ArrowRight => MenuKey::Open,
        KeyCode::ArrowLeft if rtl => MenuKey::Open,
        KeyCode::ArrowLeft => MenuKey::Close,
        KeyCode::Escape => MenuKey::Escape,
        KeyCode::Enter | KeyCode::Space => {
            match crate::widget_kit::expressive_support::activation_code(key_code) {
                crate::widget_kit::expressive_support::ActivationKey::Repeat => {
                    MenuKey::HeldActivate
                }
                _ => MenuKey::Activate,
            }
        }
        KeyCode::Tab => MenuKey::Tab,
        _ if !ctrl && !alt => MenuKey::Letter(key.printable()?),
        _ => return None,
    })
}

/// First (`first`) or last focusable item.
pub(crate) fn edge(items: &[Md3MenuItem], first: bool) -> Option<usize> {
    if first {
        items.iter().position(focusable)
    } else {
        items.iter().rposition(focusable)
    }
}

/// Next focusable item from `hovered`, wrapping around; with no lit item,
/// Down goes to the first and Up to the last. With no focusable item, keeps `hovered`.
pub(crate) fn step(items: &[Md3MenuItem], hovered: Option<usize>, down: bool) -> Option<usize> {
    let count = items.len();
    if count == 0 {
        return hovered;
    }
    let next = match hovered {
        Some(h) => (1..=count)
            .map(|k| {
                if down {
                    (h + k) % count
                } else {
                    (h + count * 2 - k) % count
                }
            })
            .find(|&i| items.get(i).is_some_and(focusable)),
        None => edge(items, down),
    };
    next.or(hovered)
}

/// Result of a letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LetterHit {
    /// A single item has this mnemonic: light it and activate.
    Mnemonic(usize),
    /// Type-ahead search: light the item (or nothing found).
    Search(Option<usize>),
}

/// Type-ahead search of a menu. Transient state: it does not take part in
/// the comparison or in the meaningful cloning of the widget.
#[derive(Debug, Clone, Default)]
pub(crate) struct MenuTypeAhead(TypeAhead);

impl PartialEq for MenuTypeAhead {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl MenuTypeAhead {
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Letter: a unique mnemonic wins; otherwise, type-ahead search starting from
    /// `hovered` (the labels are read without the `&`).
    pub(crate) fn letter(
        &mut self,
        items: &[Md3MenuItem],
        hovered: Option<usize>,
        c: char,
    ) -> LetterHit {
        let mut matches = items
            .iter()
            .enumerate()
            .filter(|(_, i)| focusable(i) && parse_mnemonic(&i.label).key == Some(c))
            .map(|(i, _)| i);
        if let (Some(only), None) = (matches.next(), matches.next()) {
            return LetterHit::Mnemonic(only);
        }
        let current = hovered.unwrap_or(items.len().saturating_sub(1));
        LetterHit::Search(search_labels(
            &mut self.0,
            items.iter().map(|i| i.label.as_str()),
            current,
            c,
            |i| items.get(i).is_some_and(focusable),
        ))
    }
}
