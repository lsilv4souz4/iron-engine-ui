//! Query and expansion changes of `Md3SearchBar`.

use super::*;

impl Md3SearchBar {
    /// Replaces the text without calling callbacks.
    pub fn set_query(&mut self, query: impl Into<String>) {
        let query: String = query.into();
        self.edit.replace_text(&query);
        self.edit.set_cursor(self.edit.end(), false);
        self.edit.clear_history();
        self.marks.mark(Dirty::PAINT);
    }

    /// Opens or closes without calling callbacks.
    pub fn set_expanded(&mut self, expanded: bool) {
        self.set_expanded_inner(expanded);
    }

    /// Replaces the suggestions without calling callbacks.
    pub fn set_suggestions(&mut self, items: Vec<ListItem>) {
        self.suggestions = items.len();
        self.list = Self::build_list(items, &self.picked, self.strings.suggestions_list);
        self.in_list = false;
        self.scroll = 0.0;
        // The list is laid out by the bar.
        self.marks.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    pub(super) fn sizes(&self) -> &md3_design::SearchMetrics {
        &self.metrics.components().search
    }

    pub(super) fn set_expanded_inner(&mut self, expanded: bool) {
        if self.expanded != expanded {
            self.expanded = expanded;
            self.marks.mark(Dirty::PAINT);
            if expanded && self.focused {
                self.blink.restart(self.wake.as_ref());
            }
            self.signal.set_if_changed(expanded);
            if !expanded {
                self.leave_list();
                self.scroll = 0.0;
            }
        }
    }

    pub(super) fn expand_by_user(&mut self) {
        if !self.expanded {
            self.set_expanded_inner(true);
            if let Some(cb) = &self.on_expanded_change {
                cb(true);
            }
        }
    }

    pub(super) fn collapse_by_user(&mut self) {
        if self.expanded {
            self.set_expanded_inner(false);
            if let Some(cb) = &self.on_expanded_change {
                cb(false);
            }
        }
    }

    pub(super) fn leave_list(&mut self) {
        if self.in_list {
            self.in_list = false;
            self.list
                .handle_event(&DomEvent::new(DomEventKind::Blur), LayoutRect::default());
        }
    }
}
