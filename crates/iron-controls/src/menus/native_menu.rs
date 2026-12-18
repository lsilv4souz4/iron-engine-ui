//! Bridge between the [`Md3MenuBar`](super::menubar::Md3MenuBar) and the
//! system menu bar.
//!
//! With [`Md3MenuBar::with_native_menu`](super::menubar::Md3MenuBar::with_native_menu)
//! and a platform that has a system bar (macOS only), the bar stops being
//! drawn in the window and publishes the menu description here. The host reads
//! the publication ([`take_native_menu_update`]), installs the menus through
//! `iron_platform::NativeMenuBar` and returns the activations:
//!
//! - item with a shortcut: the host replays the shortcut through the normal
//!   keyboard path ([`native_menu_chord`]), so a focused text field receives
//!   Cmd+C before the menu does, like on the other platforms;
//! - item without a shortcut: [`queue_native_menu_action`] hands the id to the
//!   bar, which fires it on the next `tick` as a click (toggles checkbox and
//!   radio and calls `with_on_action`).
//!
//! Everything lives on the UI thread; nothing runs at rest (the bar only
//! publishes on layout and when an item's state changes).

use std::cell::{Cell, RefCell};

use iron_engine_core::core::dirty::{Dirty, DirtyFlags};
use iron_engine_core::core::keyboard::KeyChord;
use iron_platform::{NativeMenu, NativeShortcut};

#[derive(Default)]
struct Published {
    generation: u64,
    menus: Vec<NativeMenu>,
    chords: Vec<(String, KeyChord)>,
    owner: Option<DirtyFlags>,
}

iron_thread_store::thread_store! {
    static SUPPORTED: Cell<bool> = const { Cell::new(false) };
    static PUBLISHED: RefCell<Published> = RefCell::new(Published::default());
    static PENDING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The host reports whether the platform has a system menu bar
/// (`NativeMenuBar::is_supported`). Defaults to `false`.
pub fn set_native_menu_supported(supported: bool) {
    SUPPORTED.with(|s| s.set(supported));
}

/// Value set by [`set_native_menu_supported`] on this thread.
pub fn native_menu_supported() -> bool {
    SUPPORTED.with(Cell::get)
}

/// Menus published since generation `seen`: `Some((generation, menus))` when
/// they changed. An empty list asks the host to remove the installed menus.
pub fn take_native_menu_update(seen: u64) -> Option<(u64, Vec<NativeMenu>)> {
    PUBLISHED.with(|p| {
        let p = p.borrow();
        (p.generation != seen).then(|| (p.generation, p.menus.clone()))
    })
}

/// Shortcut of the published item `id`, if it has one.
pub fn native_menu_chord(id: &str) -> Option<KeyChord> {
    PUBLISHED.with(|p| {
        p.borrow()
            .chords
            .iter()
            .find(|(item, _)| item == id)
            .map(|(_, chord)| *chord)
    })
}

/// Hands the activation of an item without a shortcut to the bar that published the menus.
/// The host then requests a frame; the bar fires the item on `tick`.
pub fn queue_native_menu_action(id: &str) {
    PENDING.with(|p| p.borrow_mut().push(id.to_owned()));
    PUBLISHED.with(|p| {
        if let Some(owner) = &p.borrow().owner {
            owner.mark(Dirty::PAINT);
        }
    });
}

pub(crate) fn take_pending() -> Vec<String> {
    PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()))
}

pub(crate) fn has_pending() -> bool {
    PENDING.with(|p| !p.borrow().is_empty())
}

/// Publishes the menus of a bar; the generation only changes when something changed.
pub(crate) fn publish(menus: Vec<NativeMenu>, chords: Vec<(String, KeyChord)>, owner: DirtyFlags) {
    PUBLISHED.with(|p| {
        let mut p = p.borrow_mut();
        p.owner = Some(owner);
        if p.menus != menus || p.chords != chords {
            p.menus = menus;
            p.chords = chords;
            p.generation += 1;
        }
    });
}

/// Withdraws the menus published by a bar (turned off or destroyed).
pub(crate) fn withdraw() {
    PUBLISHED.with(|p| {
        let mut p = p.borrow_mut();
        p.owner = None;
        p.chords.clear();
        if !p.menus.is_empty() {
            p.menus.clear();
            p.generation += 1;
        }
    });
    PENDING.with(|p| p.borrow_mut().clear());
}

/// Engine shortcut in terms of the platform contract.
pub(crate) fn shortcut_of(chord: KeyChord) -> NativeShortcut {
    let name = chord.key.name();
    let key = if name.chars().count() == 1 {
        name.to_lowercase()
    } else {
        name.to_owned()
    };
    NativeShortcut {
        key,
        primary: chord.ctrl,
        shift: chord.shift,
        alt: chord.alt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_core::core::keyboard::KeyCode;

    #[test]
    fn shortcuts_use_lowercase_characters_and_named_keys() {
        let chord = KeyChord {
            key: KeyCode::from_vk(u32::from(b'S')).unwrap_or(KeyCode::Space),
            ctrl: true,
            shift: true,
            alt: false,
        };
        let s = shortcut_of(chord);
        assert_eq!(s.key, "s");
        assert!(s.primary && s.shift && !s.alt);
        assert_eq!(shortcut_of(KeyChord::new(KeyCode::ArrowLeft)).key, "Left");
    }

    #[test]
    fn publishing_the_same_menus_keeps_the_generation() -> Result<(), String> {
        withdraw();
        let flags = DirtyFlags::new();
        let (start, _) = take_native_menu_update(u64::MAX).ok_or("there is always a generation")?;
        let menus = vec![NativeMenu {
            label: "File".into(),
            enabled: true,
            items: Vec::new(),
        }];
        publish(menus.clone(), Vec::new(), flags.clone());
        let (first, got) =
            take_native_menu_update(start).ok_or("the first publication changes the generation")?;
        assert_eq!(got, menus);
        publish(menus, Vec::new(), flags);
        assert!(take_native_menu_update(first).is_none());
        withdraw();
        assert!(take_native_menu_update(first).is_some_and(|(_, m)| m.is_empty()));
        Ok(())
    }
}
