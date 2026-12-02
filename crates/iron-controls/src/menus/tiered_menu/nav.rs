//! Keyboard navigation of the mega menu and closing of the levels.

use super::*;
use crate::widget_kit::expressive_support::{activation_code, ActivationKey};

/// `key` is the automatic repeat of a held Enter or Space.
fn is_repeat(key: KeyCode) -> bool {
    activation_code(key.vk()) == ActivationKey::Repeat
}

impl Md3MegaMenu {
    pub(super) fn step_category(&mut self, delta: isize) {
        let roving = RovingFocus::horizontal(self.categories.len())
            .with_wrap(true)
            .with_index(self.focus);
        if let Some(next) = roving.step(delta, |i| !self.enabled(i)) {
            self.open_at(next, Highlight::First);
        }
    }

    /// Focusable item of column `column` closest to row `row`.
    pub(super) fn nearest(&self, column: usize, row: usize) -> Option<usize> {
        let items = self.column_items(column);
        (0..items.len())
            .filter(|&i| items.get(i).is_some_and(focusable))
            .min_by_key(|&i| i.abs_diff(row))
    }

    pub(super) fn bar_key(&mut self, key: KeyCode, alt: bool) -> EventResponse {
        let key = mirror_horizontal(key, self.rtl);
        match key {
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::Home | KeyCode::End => {
                let mut roving = RovingFocus::horizontal(self.categories.len())
                    .with_wrap(true)
                    .with_index(self.focus);
                if let Some(next) = roving.handle_key(key, |i| !self.enabled(i)) {
                    self.focus = next;
                }
                EventResponse::Consumed
            }
            // A held Enter or Space opens the menu once.
            KeyCode::Enter | KeyCode::Space if is_repeat(key) => EventResponse::Consumed,
            KeyCode::ArrowDown | KeyCode::Enter | KeyCode::Space => {
                self.open_at(self.focus, Highlight::First);
                EventResponse::Consumed
            }
            KeyCode::ArrowUp => {
                self.open_at(self.focus, Highlight::Last);
                EventResponse::Consumed
            }
            _ => match key.printable() {
                Some(c) => {
                    if let Some(i) = (0..self.categories.len()).find(|&i| {
                        self.enabled(i)
                            && self
                                .categories
                                .get(i)
                                .is_some_and(|cat| parse_mnemonic(&cat.label).key == Some(c))
                    }) {
                        self.open_at(i, Highlight::First);
                        return EventResponse::Consumed;
                    }
                    if alt {
                        return EventResponse::Ignored;
                    }
                    let enabled: Vec<bool> = (0..self.categories.len())
                        .map(|i| self.enabled(i))
                        .collect();
                    if let Some(i) = search_labels(
                        &mut self.typeahead,
                        self.categories.iter().map(|c| c.label.as_str()),
                        self.focus,
                        c,
                        |i| enabled.get(i).copied().unwrap_or(false),
                    ) {
                        self.focus = i;
                    }
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
        }
    }

    pub(super) fn panel_key(&mut self, key: KeyCode) -> EventResponse {
        let columns = self.columns();
        let (col, row) = match self.cursor {
            Some(c) => c,
            None => {
                self.open_at(self.focus, Highlight::First);
                return EventResponse::Consumed;
            }
        };
        match key {
            KeyCode::ArrowDown | KeyCode::ArrowUp => {
                let items = self.column_items(col);
                let n = items.len();
                let down = key == KeyCode::ArrowDown;
                let next = (1..=n)
                    .map(|k| {
                        if down {
                            (row + k) % n
                        } else {
                            (row + n * 2 - k) % n
                        }
                    })
                    .find(|&i| items.get(i).is_some_and(focusable));
                if let Some(next) = next {
                    self.cursor = Some((col, next));
                }
                EventResponse::Consumed
            }
            KeyCode::Home | KeyCode::End => {
                let items = self.column_items(col);
                let next = if key == KeyCode::Home {
                    items.iter().position(focusable)
                } else {
                    items.iter().rposition(focusable)
                };
                if let Some(next) = next {
                    self.cursor = Some((col, next));
                }
                EventResponse::Consumed
            }
            KeyCode::ArrowRight | KeyCode::ArrowLeft => {
                let right = key == KeyCode::ArrowRight;
                let target = if right {
                    (col + 1..columns).find(|&c| self.nearest(c, row).is_some())
                } else {
                    (0..col).rev().find(|&c| self.nearest(c, row).is_some())
                };
                match target {
                    Some(c) => self.cursor = self.nearest(c, row).map(|r| (c, r)),
                    None => self.step_category(if right { 1 } else { -1 }),
                }
                EventResponse::Consumed
            }
            KeyCode::Escape => {
                self.close();
                EventResponse::Consumed
            }
            KeyCode::Enter | KeyCode::Space if is_repeat(key) => EventResponse::Consumed,
            KeyCode::Enter | KeyCode::Space => self.activate(col, row),
            KeyCode::Tab => {
                self.close();
                EventResponse::Ignored
            }
            _ => match key.printable() {
                Some(c) => {
                    // Mnemonic unique in the panel activates; otherwise type-ahead
                    // in reading order (column by column).
                    let flat: Vec<(usize, usize, String, bool, Option<char>)> = (0..columns)
                        .flat_map(|c| {
                            self.column_items(c)
                                .iter()
                                .enumerate()
                                .map(move |(i, item)| (c, i, item))
                        })
                        .map(|(c, i, item)| {
                            let m = parse_mnemonic(&item.label);
                            (c, i, m.text, focusable(item), m.key)
                        })
                        .collect();
                    let hits: Vec<&(usize, usize, String, bool, Option<char>)> =
                        flat.iter().filter(|e| e.3 && e.4 == Some(c)).collect();
                    if let [only] = hits.as_slice() {
                        let (oc, oi) = (only.0, only.1);
                        self.cursor = Some((oc, oi));
                        return self.activate(oc, oi);
                    }
                    let current = flat
                        .iter()
                        .position(|e| (e.0, e.1) == (col, row))
                        .unwrap_or(0);
                    let raw: Vec<String> = flat
                        .iter()
                        .map(|e| {
                            self.column_items(e.0)
                                .get(e.1)
                                .map_or_else(String::new, |it| it.label.clone())
                        })
                        .collect();
                    if let Some(k) = search_labels(
                        &mut self.typeahead,
                        raw.iter().map(String::as_str),
                        current,
                        c,
                        |k| flat.get(k).is_some_and(|e| e.3),
                    ) {
                        self.cursor = flat.get(k).map(|e| (e.0, e.1));
                    }
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
        }
    }
}

pub(super) fn mirror_horizontal(key: KeyCode, rtl: bool) -> KeyCode {
    match (key, rtl) {
        (KeyCode::ArrowLeft, true) => KeyCode::ArrowRight,
        (KeyCode::ArrowRight, true) => KeyCode::ArrowLeft,
        _ => key,
    }
}
