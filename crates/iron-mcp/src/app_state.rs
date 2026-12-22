//! The app's state through `lifecycle`: `list_state`, `save_state`,
//! `restore_state` and `diff_state`.
//!
//! The state is what the app gave a name: every [`Signal::named`] signal and
//! every dev slot (`@scroll/...` and the like, in debug builds), as text
//! encoded by [`StateCodec`]. A signal marked secret
//! ([`Signal::mark_secret`]; a password field marks the one it writes to)
//! never leaves the app: it is left out and named under `kept_out`.
//! With the app's [`NavigationState`] hook, the navigation is part of the
//! state too, under [`NAVIGATION_STATE`].
//!
//! [`Signal::named`]: iron_engine_core::core::graph::Signal::named
//! [`Signal::mark_secret`]: iron_engine_core::core::graph::Signal::mark_secret
//! [`StateCodec`]: iron_engine_core::core::graph::StateCodec

use super::{NavigationState, NAVIGATION_STATE};
use crate::json::Json;
use iron_engine_core::core::graph::StateSnapshot;
use iron_engine_core::core::hot_state::{capture_public_state, restore_state};
use std::collections::BTreeMap;

/// Most captures kept by name; the oldest goes first.
const MAX_SAVED: usize = 16;

/// The public state plus the navigation, when the app gave its hook.
fn capture_public(navigation: Option<&NavigationState>) -> (StateSnapshot, Vec<String>) {
    let (mut state, kept_out) = capture_public_state();
    if let Some(text) = navigation.and_then(|n| (n.capture)()) {
        state.insert(NAVIGATION_STATE.to_owned(), text);
    }
    (state, kept_out)
}

/// The app's public state now, for a script that may have to put it back.
pub(super) fn capture(navigation: Option<&NavigationState>) -> StateSnapshot {
    capture_public(navigation).0
}

/// Writes `snapshot` back to the app; the answer is the one of
/// `restore_state`.
pub(super) fn write_back(snapshot: &StateSnapshot, navigation: Option<&NavigationState>) -> Json {
    // The navigation goes first, and only when it is another one: going
    // back to it builds its screens again.
    let mut rest = StateSnapshot::default();
    let mut went_back = None;
    for (name, text) in snapshot.entries() {
        match navigation {
            Some(hook) if name == NAVIGATION_STATE => {
                if (hook.capture)().as_deref() != Some(text.as_str()) {
                    went_back = Some((hook.restore)(text));
                }
            }
            _ => rest.insert(name.clone(), text.clone()),
        }
    }
    let mut report = restore_state(&rest);
    if went_back == Some(true) {
        // The screens about to be built are new, with new signals: each
        // starts from the captured value, also where a signal of the
        // screen that goes away took it just now.
        let mut signals = StateSnapshot::default();
        for (name, text) in rest.entries().filter(|(name, _)| !name.starts_with('@')) {
            signals.insert(name.clone(), text.clone());
        }
        iron_engine_core::core::graph::restore_named_on_rebuild(&signals);
    }
    match went_back {
        Some(true) => report.restored += 1,
        Some(false) => {
            report.mismatched.push(NAVIGATION_STATE.to_owned());
            report.mismatched.sort();
        }
        None => {}
    }
    Json::object([
        ("restored", Json::Number(report.restored as f64)),
        ("pending", Json::Number(report.pending as f64)),
        (
            "mismatched",
            Json::Array(report.mismatched.into_iter().map(Json::String).collect()),
        ),
        (
            "note",
            Json::str(
                "pending: no signal of that name exists yet; the next one created takes the value. mismatched: the value no longer decodes as the signal's type",
            ),
        ),
    ])
}

/// The captures `save_state` kept, by name, oldest first.
#[derive(Default)]
pub(super) struct SavedStates {
    kept: Vec<(String, StateSnapshot)>,
}

fn as_json(snapshot: &StateSnapshot) -> Json {
    Json::object(
        snapshot
            .entries()
            .map(|(name, text)| (name.clone(), Json::str(text.as_str()))),
    )
}

/// A state written by the agent: an object of name → value. Strings are
/// taken as they are; numbers and booleans as their JSON text.
fn from_json(state: &Json) -> Result<StateSnapshot, String> {
    let Json::Object(map) = state else {
        return Err("state is an object of name to value, as list_state gives it".to_owned());
    };
    let mut snapshot = StateSnapshot::default();
    for (name, value) in map {
        let text = match value {
            Json::String(text) => text.clone(),
            Json::Number(_) | Json::Bool(_) => value.to_text(),
            _ => {
                return Err(format!(
                    "the value of {name} is a string, a number or a boolean"
                ))
            }
        };
        snapshot.insert(name.clone(), text);
    }
    Ok(snapshot)
}

fn name_arg(args: &Json, key: &str) -> Option<String> {
    args.get(key)
        .and_then(Json::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

impl SavedStates {
    fn get(&self, name: &str) -> Result<&StateSnapshot, String> {
        self.kept
            .iter()
            .find(|(kept, _)| kept == name)
            .map(|(_, snapshot)| snapshot)
            .ok_or_else(|| {
                let names: Vec<&str> = self.kept.iter().map(|(n, _)| n.as_str()).collect();
                format!("no state saved as {name} (saved: {names:?})")
            })
    }

    /// Runs one of the four actions; `None` for any other action.
    pub(super) fn handle(
        &mut self,
        action: &str,
        args: &Json,
        navigation: Option<&NavigationState>,
    ) -> Option<Result<String, String>> {
        Some(match action {
            "list_state" => Ok(self.list(navigation)),
            "save_state" => Ok(self.save(args, navigation)),
            "restore_state" => self.restore(args, navigation),
            "diff_state" => self.diff(args, navigation),
            _ => return None,
        })
    }

    fn list(&self, navigation: Option<&NavigationState>) -> String {
        let (now, kept_out) = capture_public(navigation);
        Json::object([
            ("count", Json::Number(now.len() as f64)),
            ("state", as_json(&now)),
            (
                "kept_out",
                Json::Array(kept_out.into_iter().map(Json::String).collect()),
            ),
            (
                "saved",
                Json::Array(
                    self.kept
                        .iter()
                        .map(|(n, _)| Json::str(n.as_str()))
                        .collect(),
                ),
            ),
        ])
        .to_text()
    }

    fn save(&mut self, args: &Json, navigation: Option<&NavigationState>) -> String {
        let name = name_arg(args, "name").unwrap_or_else(|| "last".to_owned());
        let (now, kept_out) = capture_public(navigation);
        let answer = Json::object([
            ("saved", Json::str(name.as_str())),
            ("count", Json::Number(now.len() as f64)),
            ("state", as_json(&now)),
            (
                "kept_out",
                Json::Array(kept_out.into_iter().map(Json::String).collect()),
            ),
        ]);
        self.kept.retain(|(kept, _)| *kept != name);
        if self.kept.len() >= MAX_SAVED {
            self.kept.remove(0);
        }
        self.kept.push((name, now));
        answer.to_text()
    }

    fn restore(
        &mut self,
        args: &Json,
        navigation: Option<&NavigationState>,
    ) -> Result<String, String> {
        let snapshot = match (args.get("state"), name_arg(args, "name")) {
            (Some(state), _) => from_json(state)?,
            (None, name) => self.get(name.as_deref().unwrap_or("last"))?.clone(),
        };
        Ok(write_back(&snapshot, navigation).to_text())
    }

    fn diff(&self, args: &Json, navigation: Option<&NavigationState>) -> Result<String, String> {
        let from_name = name_arg(args, "from").unwrap_or_else(|| "last".to_owned());
        let from = self.get(&from_name)?;
        let (to, to_label) = match name_arg(args, "to") {
            Some(name) => (self.get(&name)?.clone(), name),
            None => (capture_public(navigation).0, "now".to_owned()),
        };
        let before: BTreeMap<&str, &str> = from
            .entries()
            .map(|(n, t)| (n.as_str(), t.as_str()))
            .collect();
        let after: BTreeMap<&str, &str> = to
            .entries()
            .map(|(n, t)| (n.as_str(), t.as_str()))
            .collect();
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for (name, old) in &before {
            match after.get(name) {
                Some(new) if new != old => changed.push(Json::object([
                    ("name", Json::str(*name)),
                    ("from", Json::str(*old)),
                    ("to", Json::str(*new)),
                ])),
                Some(_) => {}
                None => removed.push(Json::object([
                    ("name", Json::str(*name)),
                    ("was", Json::str(*old)),
                ])),
            }
        }
        let added: Vec<Json> = after
            .iter()
            .filter(|(name, _)| !before.contains_key(*name))
            .map(|(name, value)| {
                Json::object([("name", Json::str(*name)), ("value", Json::str(*value))])
            })
            .collect();
        let same = changed.is_empty() && added.is_empty() && removed.is_empty();
        Ok(Json::object([
            ("from", Json::String(from_name)),
            ("to", Json::String(to_label)),
            ("same", Json::Bool(same)),
            ("changed", Json::Array(changed)),
            ("added", Json::Array(added)),
            ("removed", Json::Array(removed)),
        ])
        .to_text())
    }
}
