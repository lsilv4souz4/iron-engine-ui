//! Minimal text codec for named signals.
//!
//! [`StateCodec`] turns a value into text and back without serde. It is
//! implemented for `bool`, `char`, the integer and float primitives,
//! `String`, and `Option<T>`/`Vec<T>` of codec types. A [`StateSnapshot`] is
//! the set of `name → text` pairs taken by
//! [`snapshot_named`](crate::core::graph::snapshot_named); `to_text` /
//! `from_text` give a stable, length-prefixed file format for iron-dev to keep
//! across a process restart.
//!
//! ```
//! use iron_engine_core::core::graph::{StateCodec, StateSnapshot};
//!
//! let text = vec![Some(1_u8), None].encode();
//! assert_eq!(Vec::<Option<u8>>::decode(&text), Some(vec![Some(1), None]));
//! let mut snap = StateSnapshot::default();
//! snap.insert("a".into(), "x:y".into());
//! assert_eq!(StateSnapshot::from_text(&snap.to_text()), Some(snap));
//! ```

/// Text encoding of a signal value for snapshot/restore. `decode` returns
/// `None` when the text is not a valid value of this type (for example after
/// the type of a named signal changed between two builds).
pub trait StateCodec: Sized {
    /// Encodes the value.
    fn encode(&self) -> String;
    /// Decodes a value written by [`encode`](Self::encode).
    fn decode(text: &str) -> Option<Self>;
}

macro_rules! display_codec {
    ($($t:ty),*) => {$(
        impl StateCodec for $t {
            fn encode(&self) -> String {
                self.to_string()
            }
            fn decode(text: &str) -> Option<Self> {
                text.parse().ok()
            }
        }
    )*};
}
// Rust's float Display is the shortest text that round-trips exactly.
display_codec!(
    bool, char, i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);

impl StateCodec for String {
    fn encode(&self) -> String {
        self.clone()
    }
    fn decode(text: &str) -> Option<Self> {
        Some(text.to_owned())
    }
}

impl<T: StateCodec> StateCodec for Option<T> {
    fn encode(&self) -> String {
        match self {
            None => "-".to_owned(),
            Some(v) => format!("+{}", v.encode()),
        }
    }
    fn decode(text: &str) -> Option<Self> {
        if text == "-" {
            return Some(None);
        }
        text.strip_prefix('+').map(T::decode)?.map(Some)
    }
}

impl<T: StateCodec> StateCodec for Vec<T> {
    fn encode(&self) -> String {
        let mut out = String::new();
        for item in self {
            push_field(&mut out, &item.encode());
        }
        out
    }
    fn decode(mut text: &str) -> Option<Self> {
        let mut items = Vec::new();
        while !text.is_empty() {
            let (field, rest) = take_field(text)?;
            items.push(T::decode(field)?);
            text = rest;
        }
        Some(items)
    }
}

/// Appends `<byte length>:<text>`.
fn push_field(out: &mut String, text: &str) {
    out.push_str(&text.len().to_string());
    out.push(':');
    out.push_str(text);
}

/// Splits one `<byte length>:<text>` field off the front of `text`.
fn take_field(text: &str) -> Option<(&str, &str)> {
    let (len, rest) = text.split_once(':')?;
    let len: usize = len.parse().ok()?;
    Some((rest.get(..len)?, rest.get(len..)?))
}

/// Encoded values of named signals, sorted by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateSnapshot {
    entries: Vec<(String, String)>,
}

impl StateSnapshot {
    /// Sets `name` to `text` (replacing an earlier entry).
    pub fn insert(&mut self, name: String, text: String) {
        match self
            .entries
            .binary_search_by(|(n, _)| n.as_str().cmp(&name))
        {
            Ok(at) => {
                if let Some(entry) = self.entries.get_mut(at) {
                    entry.1 = text;
                }
            }
            Err(at) => self.entries.insert(at, (name, text)),
        }
    }
    /// Encoded value saved for `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .binary_search_by(|(n, _)| n.as_str().cmp(name))
            .ok()
            .and_then(|at| self.entries.get(at))
            .map(|(_, t)| t.as_str())
    }
    /// Decoded value saved for `name`.
    pub fn value<T: StateCodec>(&self, name: &str) -> Option<T> {
        self.get(name).and_then(T::decode)
    }
    /// All `(name, text)` entries, sorted by name.
    pub fn entries(&self) -> impl Iterator<Item = &(String, String)> {
        self.entries.iter()
    }
    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    /// Whether the snapshot is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// Stable text form: one `<len>:<name><len>:<value>` record per line.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (name, text) in &self.entries {
            push_field(&mut out, name);
            push_field(&mut out, text);
            out.push('\n');
        }
        out
    }
    /// Parses [`to_text`](Self::to_text); `None` on malformed input.
    pub fn from_text(mut text: &str) -> Option<Self> {
        let mut snapshot = Self::default();
        while !text.is_empty() {
            let (name, rest) = take_field(text)?;
            let (value, rest) = take_field(rest)?;
            snapshot.insert(name.to_owned(), value.to_owned());
            text = rest.strip_prefix('\n')?;
        }
        Some(snapshot)
    }
}

// ---------------------------------------------------------------------------
// Dev slots: state that is not a signal (scroll offsets, selection held in
// widget cells).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

type CaptureFn = dyn Fn() -> Option<String>;
type ApplyFn = dyn Fn(&str) -> bool;

struct DevSlot {
    capture: Box<CaptureFn>,
    apply: Box<ApplyFn>,
}

iron_thread_store::thread_store! {
    static SLOTS: RefCell<BTreeMap<String, Rc<DevSlot>>> = const { RefCell::new(BTreeMap::new()) };
    static PENDING_SLOTS: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// Whether dev slots are recorded in this build: with `debug_assertions`, or
/// with the opt-in `dev-state` feature (an optimized build made for
/// tests, which rebuilds a page with its session state). In a release build
/// without the feature [`register_slot`] drops its closures at once, so none
/// of the dev state machinery runs or is kept.
pub const SLOTS_ENABLED: bool = cfg!(debug_assertions) || cfg!(feature = "dev-state");

/// Registers a piece of non-signal state under `name` (by convention
/// `@kind/name`, for example `@scroll/inputs`; the leading `@` is required)
/// for the dev snapshot: `capture` returns its text, or `None` once the owner
/// is gone (hold a `Weak`); `apply` writes a saved text back and returns
/// `false` when it no longer parses (reported as a type change). A later
/// registration with the same name replaces the earlier one. When a restore
/// is pending for `name` (the snapshot arrived before the owner was built),
/// `apply` runs now.
///
/// A no-op in release builds ([`SLOTS_ENABLED`]).
pub fn register_slot(
    name: impl Into<String>,
    capture: impl Fn() -> Option<String> + 'static,
    apply: impl Fn(&str) -> bool + 'static,
) {
    if !SLOTS_ENABLED {
        return;
    }
    let name = name.into();
    if !name.starts_with('@') {
        return;
    }
    let slot = Rc::new(DevSlot {
        capture: Box::new(capture),
        apply: Box::new(apply),
    });
    let pending = PENDING_SLOTS.with(|p| p.borrow_mut().remove(&name));
    SLOTS.with(|s| s.borrow_mut().insert(name, Rc::clone(&slot)));
    if let Some(text) = pending {
        (slot.apply)(&text);
    }
}

/// Number of live dev slots (diagnostics and tests).
pub fn slot_count() -> usize {
    SLOTS.with(|s| s.borrow().len())
}

/// Everything the dev snapshot keeps: every named signal
/// ([`snapshot_named`](crate::core::graph::snapshot_named)) plus every dev
/// slot whose owner is alive. Slots whose owner is gone are dropped.
pub fn capture_state() -> StateSnapshot {
    let mut snapshot = crate::core::graph::snapshot_named();
    let slots: Vec<(String, Rc<DevSlot>)> = SLOTS.with(|s| {
        s.borrow()
            .iter()
            .map(|(n, slot)| (n.clone(), Rc::clone(slot)))
            .collect()
    });
    let mut dead = Vec::new();
    for (name, slot) in slots {
        match (slot.capture)() {
            Some(text) => snapshot.insert(name, text),
            None => dead.push(name),
        }
    }
    if !dead.is_empty() {
        SLOTS.with(|s| {
            let mut s = s.borrow_mut();
            for name in dead {
                s.remove(&name);
            }
        });
    }
    snapshot
}

/// [`capture_state`] without the signals marked secret
/// ([`Signal::mark_secret`](crate::core::graph::Signal::mark_secret)), and
/// the names left out: what a capture may show to a tool or an agent.
pub fn capture_public_state() -> (StateSnapshot, Vec<String>) {
    let all = capture_state();
    let mut public = StateSnapshot::default();
    let mut kept_out = Vec::new();
    for (name, text) in all.entries() {
        if crate::core::graph::is_secret_named(name) {
            kept_out.push(name.clone());
        } else {
            public.insert(name.clone(), text.clone());
        }
    }
    (public, kept_out)
}

/// Restores [`capture_state`]: names starting with `@` go to dev slots (or
/// stay pending until [`register_slot`] with that name), the others to the
/// named signals ([`restore_named`](crate::core::graph::restore_named)).
/// Entries whose type changed are skipped and listed in the report.
pub fn restore_state(snapshot: &StateSnapshot) -> crate::core::graph::RestoreReport {
    let mut signals = StateSnapshot::default();
    let mut report = crate::core::graph::RestoreReport::default();
    for (name, text) in snapshot.entries() {
        if !name.starts_with('@') {
            signals.insert(name.clone(), text.clone());
            continue;
        }
        let mut slot = SLOTS.with(|s| s.borrow().get(name).cloned());
        // An owner that is gone (not pruned yet) waits like a missing slot.
        if slot.as_ref().is_some_and(|s| (s.capture)().is_none()) {
            SLOTS.with(|s| s.borrow_mut().remove(name));
            slot = None;
        }
        match slot {
            Some(slot) => {
                if (slot.apply)(text) {
                    report.restored += 1;
                } else {
                    report.mismatched.push(name.clone());
                }
            }
            None if SLOTS_ENABLED => {
                PENDING_SLOTS.with(|p| p.borrow_mut().insert(name.clone(), text.clone()));
                report.pending += 1;
            }
            None => {}
        }
    }
    let named = crate::core::graph::restore_named(&signals);
    report.restored += named.restored;
    report.pending += named.pending;
    report.mismatched.extend(named.mismatched);
    report.mismatched.sort();
    report
}

/// Drops every dev slot and pending slot restore of this thread (tests).
pub fn clear_slots() {
    SLOTS.with(|s| s.borrow_mut().clear());
    PENDING_SLOTS.with(|p| p.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitives_strings_options_and_vectors_round_trip() {
        assert_eq!(f32::decode(&0.1_f32.encode()), Some(0.1));
        assert_eq!(i64::decode(&(-7_i64).encode()), Some(-7));
        assert_eq!(bool::decode(&true.encode()), Some(true));
        let s = String::from("a:b\n3:c");
        assert_eq!(String::decode(&s.encode()), Some(s));
        let v = vec![String::from("x"), String::new(), String::from("1:2")];
        assert_eq!(Vec::<String>::decode(&v.encode()), Some(v));
        assert_eq!(Option::<u8>::decode("-"), Some(None));
        assert_eq!(Option::<u8>::decode("+3"), Some(Some(3)));
        assert_eq!(u8::decode("x"), None, "type change is detected");
        assert_eq!(Vec::<u8>::decode("5:1"), None, "truncated field");
    }

    #[test]
    fn snapshot_text_round_trips_with_multibyte_and_newlines() {
        let mut snap = StateSnapshot::default();
        snap.insert("b".into(), "olá\nmundo".into());
        snap.insert("a".into(), String::new());
        snap.insert("b".into(), "ção".into());
        assert_eq!(snap.len(), 2);
        let text = snap.to_text();
        assert_eq!(StateSnapshot::from_text(&text), Some(snap.clone()));
        assert_eq!(snap.get("b"), Some("ção"));
        assert_eq!(StateSnapshot::from_text("3:ab"), None);
    }

    #[test]
    #[cfg_attr(
        not(debug_assertions),
        ignore = "the hot-reload state slots exist only with debug assertions (`SLOTS_ENABLED`)"
    )]
    fn slots_capture_restore_pending_and_mismatch() {
        use std::cell::Cell;
        clear_slots();
        let cell = Rc::new(Cell::new(3_i32));
        let (c, a) = (Rc::downgrade(&cell), Rc::downgrade(&cell));
        register_slot(
            "@test/n",
            move || c.upgrade().map(|v| v.get().encode()),
            move |t| match (a.upgrade(), i32::decode(t)) {
                (Some(v), Some(n)) => {
                    v.set(n);
                    true
                }
                _ => false,
            },
        );
        let snap = capture_state();
        assert_eq!(snap.get("@test/n"), Some("3"));
        cell.set(9);
        let report = restore_state(&snap);
        assert_eq!(cell.get(), 3);
        assert_eq!(report.restored, 1);

        let mut bad = StateSnapshot::default();
        bad.insert("@test/n".into(), "x".into());
        bad.insert("@test/later".into(), "7".into());
        let report = restore_state(&bad);
        assert_eq!(report.mismatched, vec!["@test/n".to_owned()]);
        assert_eq!(report.pending, 1);
        let later = Rc::new(Cell::new(0_i32));
        let w = Rc::downgrade(&later);
        register_slot(
            "@test/later",
            || None,
            move |t| {
                w.upgrade()
                    .zip(i32::decode(t))
                    .map(|(v, n)| v.set(n))
                    .is_some()
            },
        );
        assert_eq!(later.get(), 7, "pending restore applied at registration");
        drop(cell);
        let _ = capture_state();
        assert_eq!(slot_count(), 0, "dead slots are pruned");
        clear_slots();
    }

    #[test]
    fn restore_skips_type_mismatch_on_live_named_signals() {
        use crate::core::graph::{Owner, Signal};
        clear_slots();
        let owner = Owner::new();
        let (x, y) = owner.run(|| (Signal::named("t/x", 5_i32), Signal::named("t/y", 0_i32)));
        let mut snap = StateSnapshot::default();
        snap.insert("t/x".into(), "abc".into());
        snap.insert("t/y".into(), "7".into());
        let report = restore_state(&snap);
        assert_eq!(report.mismatched, vec!["t/x".to_owned()]);
        assert_eq!(report.restored, 1);
        assert_eq!(report.pending, 0);
        assert_eq!(x.get(), 5, "mismatched value left unchanged");
        assert_eq!(y.get(), 7, "other entries still restored");
        drop(owner);
        assert!(
            capture_state().get("t/x").is_none(),
            "names leave with the node"
        );
        clear_slots();
    }

    /// Known bug (not fixed here, library code): a slot whose owner was
    /// dropped but that `capture_state` has not pruned yet is still in the
    /// table. `restore_state` calls its `apply`, which fails once the owner
    /// is gone, so the entry is reported as a type mismatch. It should wait
    /// as pending like any other value with no live owner.
    #[test]
    fn restore_over_a_dropped_owner_is_pending_not_mismatched() {
        use std::cell::Cell;
        clear_slots();
        let cell = Rc::new(Cell::new(1_i32));
        let w = Rc::downgrade(&cell);
        register_slot(
            "@test/dead",
            || None,
            move |t| {
                w.upgrade()
                    .zip(i32::decode(t))
                    .map(|(v, n)| v.set(n))
                    .is_some()
            },
        );
        drop(cell);
        let mut snap = StateSnapshot::default();
        snap.insert("@test/dead".into(), "4".into());
        let report = restore_state(&snap);
        assert!(report.mismatched.is_empty(), "{report:?}");
        clear_slots();
    }
}
