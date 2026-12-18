//! Find and replace in `Md3DocumentEditor`.

use super::*;

#[cfg(test)]
iron_thread_store::thread_store! {
    /// Paragraphs searched by the find bar (test counter: work done, not time).
    static SEARCHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn searched_reset() {
    SEARCHED.with(|c| c.set(0));
}

#[cfg(test)]
pub(super) fn searched() -> usize {
    SEARCHED.with(std::cell::Cell::get)
}

impl Md3DocumentEditor {
    /// Opens the find bar (with the replace row if `replace`).
    /// A single-line selection becomes the query.
    pub fn open_find(&mut self, replace: bool) {
        if let Some(sel) = self.selected_text().filter(|t| !t.contains('\n')) {
            self.find.query = sel;
        }
        self.find.open(replace && !self.readonly);
        self.refresh_matches();
        self.flags.mark(Dirty::PAINT);
    }
    /// Closes the find bar.
    pub fn close_find(&mut self) {
        self.find.close();
        self.matches.clear();
        self.flags.mark(Dirty::PAINT);
    }
    /// Tells whether the find bar is open.
    pub fn is_find_open(&self) -> bool {
        self.find.open
    }
    /// Changes the query and selects the first occurrence from the caret.
    pub fn set_find_query(&mut self, query: &str) {
        self.find.query = query.to_owned();
        self.refresh_matches();
        self.select_match_from(self.selection().0, true);
    }
    /// Sets the search options.
    pub fn set_find_options(&mut self, options: FindOptions) {
        self.find.options = options;
        self.refresh_matches();
    }
    /// Current search options.
    pub fn find_options(&self) -> FindOptions {
        self.find.options
    }
    /// Current occurrences.
    pub fn find_matches(&self) -> &[(RichPos, RichPos)] {
        &self.matches
    }
    /// Index of the selected occurrence.
    pub fn current_match(&self) -> Option<usize> {
        self.find.current
    }
    /// Goes to the next occurrence; returns `true` if found.
    pub fn find_next(&mut self) -> bool {
        let from = self.selection().1;
        self.select_match_from(from, true)
    }
    /// Goes to the previous occurrence; returns `true` if found.
    pub fn find_previous(&mut self) -> bool {
        let from = self.selection().0;
        self.select_match_from(from, false)
    }
    /// Replaces the selected occurrence and goes to the next one.
    pub fn replace_current(&mut self, with: &str) -> bool {
        let sel = self.selection();
        // An occurrence in a raw block is found, but not replaced.
        if self.readonly || !self.matches.contains(&sel) || self.is_raw_block(sel.0.block) {
            return self.find_next();
        }
        self.model.break_coalescing();
        let st = self
            .model
            .block(sel.0.block)
            .map(|b| model::style_at(b, sel.0.offset + 1))
            .unwrap_or_default();
        let c = self.model.replace(sel.0, sel.1, with, &st);
        self.anchor = c;
        self.caret = c;
        self.after_edit();
        // With the bar open, `after_edit` already updated the occurrences.
        if !self.find.open {
            self.refresh_matches();
        }
        self.find_next();
        true
    }
    /// Replaces all occurrences (one undo step).
    pub fn replace_all(&mut self, query: &str, with: &str, options: FindOptions) -> usize {
        if self.readonly {
            return 0;
        }
        let n = self.model.replace_all(query, with, options);
        if n > 0 {
            self.anchor = self.model.clamp(self.anchor);
            self.caret = self.model.clamp(self.caret);
            self.after_edit();
        }
        self.refresh_matches();
        n
    }

    pub(super) fn refresh_matches(&mut self) {
        #[cfg(test)]
        SEARCHED.with(|c| c.set(c.get() + self.model.len()));
        self.matches = if self.find.open || !self.find.query.is_empty() {
            self.model.find_all(&self.find.query, self.find.options)
        } else {
            Vec::new()
        };
        self.find.count = self.matches.len();
        let sel = self.selection();
        self.find.current = self.matches.iter().position(|m| *m == sel);
        self.flags.mark(Dirty::PAINT);
    }

    /// Brings the occurrences up to date after one model change: the
    /// paragraphs `start..start + old` were replaced by `start..start + new`.
    /// Only those paragraphs are searched again; the others keep their
    /// occurrences. The occurrences must be those of the document
    /// as it was before the change.
    pub(super) fn update_matches_after_edit(&mut self, start: usize, old: usize, new: usize) {
        if self.find.query.is_empty() {
            self.refresh_matches();
            return;
        }
        let end_old = start + old;
        let first = self.matches.partition_point(|(s, _)| s.block < start);
        let last = self.matches.partition_point(|(s, _)| s.block < end_old);
        for (s, e) in self.matches.iter_mut().skip(last) {
            s.block = s.block - old + new;
            e.block = e.block - old + new;
        }
        let fresh: Vec<(RichPos, RichPos)> = (start..(start + new).min(self.model.len()))
            .flat_map(|b| self.search_paragraph(b))
            .collect();
        self.matches.splice(first..last, fresh);
        self.find.count = self.matches.len();
        let sel = self.selection();
        self.find.current = self.matches.iter().position(|m| *m == sel);
        self.flags.mark(Dirty::PAINT);
    }

    /// Occurrences inside paragraph `b` only. The model searches a document
    /// of one paragraph, so a change never searches the others.
    fn search_paragraph(&self, b: usize) -> Vec<(RichPos, RichPos)> {
        #[cfg(test)]
        SEARCHED.with(|c| c.set(c.get() + 1));
        let Some(block) = self.model.block(b) else {
            return Vec::new();
        };
        let one = model::DocumentModel::from_rich_text(RichText::from_blocks([block.clone()]));
        one.find_all(&self.find.query, self.find.options)
            .into_iter()
            .map(|(s, e)| (RichPos::new(b, s.offset), RichPos::new(b, e.offset)))
            .collect()
    }

    pub(super) fn select_match_from(&mut self, from: RichPos, forward: bool) -> bool {
        if self.matches.is_empty() {
            self.find.current = None;
            return false;
        }
        let n = self.matches.len();
        let index = if forward {
            self.matches
                .iter()
                .position(|(s, _)| *s >= from)
                .unwrap_or(0)
        } else {
            self.matches
                .iter()
                .rposition(|(_, e)| *e <= from)
                .unwrap_or(n - 1)
        };
        let (s, e) = self.matches.get(index).copied().unwrap_or_default();
        self.anchor = s;
        self.caret = e;
        self.find.current = Some(index);
        self.reveal_caret();
        self.flags.mark(Dirty::PAINT);
        true
    }

    pub(super) fn find_action(&mut self, action: FindAction) {
        match action {
            FindAction::QueryChanged | FindAction::OptionsChanged => {
                self.refresh_matches();
                let from = self.selection().0;
                self.select_match_from(from, true);
            }
            FindAction::Next => {
                self.find_next();
            }
            FindAction::Previous => {
                self.find_previous();
            }
            FindAction::ReplaceOne => {
                let with = self.find.replacement.clone();
                self.replace_current(&with);
            }
            FindAction::ReplaceAll => {
                let (q, w, o) = (
                    self.find.query.clone(),
                    self.find.replacement.clone(),
                    self.find.options,
                );
                self.replace_all(&q, &w, o);
            }
            FindAction::Close => self.close_find(),
            FindAction::None => {}
        }
        self.flags.mark(Dirty::PAINT);
    }
}
