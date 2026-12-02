//! Re-querying the results and synchronizing the state of `Md3CommandPalette`.

use super::*;

impl Md3CommandPalette {
    pub(super) fn requery(&mut self) {
        let query = self.state.borrow().query.clone();
        let mut items = Vec::new();
        for (index, source) in self.sources.iter().enumerate() {
            let start = items.len();
            if index == 0 {
                self.registry.query_with(&query, self.platform, &mut items);
            } else {
                source.query(&query, &mut items);
            }
            for item in items.iter_mut().skip(start) {
                item.source = index;
            }
        }
        let mut rows = Vec::new();
        let count;
        if query.trim().is_empty() {
            count = items.len();
            let recents = self.registry.recents();
            let recent_items: Vec<PaletteItem> = recents
                .iter()
                .filter_map(|id| items.iter().find(|i| i.source == 0 && &i.id == id).cloned())
                .collect();
            if !recent_items.is_empty() {
                rows.push(PaletteRow::Header(self.strings.recents_section.to_owned()));
                rows.extend(recent_items.into_iter().map(PaletteRow::Item));
            }
            let mut sections: Vec<(String, Vec<PaletteItem>)> = Vec::new();
            let mut index: HashMap<String, usize> = HashMap::new();
            for item in items {
                let section = if item.section.is_empty() {
                    self.strings.default_section.to_owned()
                } else {
                    item.section.clone()
                };
                let at = *index.entry(section.clone()).or_insert_with(|| {
                    sections.push((section, Vec::new()));
                    sections.len() - 1
                });
                if let Some(sec) = sections.get_mut(at) {
                    sec.1.push(item);
                }
            }
            for (section, list) in sections {
                rows.push(PaletteRow::Header(section));
                rows.extend(list.into_iter().map(PaletteRow::Item));
            }
        } else {
            rank_items(&mut items);
            count = items.len();
            rows.extend(items.into_iter().map(PaletteRow::Item));
        }
        // An empty result says so on screen too, not only to the
        // screen reader. A header row is never active.
        if rows.is_empty() {
            rows.push(PaletteRow::Header(self.strings.palette_empty.to_owned()));
        }
        let mut state = self.state.borrow_mut();
        state.platform = self.platform;
        // Recents repeat items: the salt separates their keys.
        let mut seen: HashMap<u64, u64> = HashMap::new();
        state.keys = rows
            .iter()
            .map(|row| {
                let base = row.key(0);
                let n = seen.entry(base).or_insert(0);
                *n += 1;
                if *n == 1 {
                    base
                } else {
                    row.key(*n)
                }
            })
            .collect();
        state.rows = rows;
        state.items = count;
        state.requery = false;
        state.list_stale = true;
        state.active = None;
        let first = state.first();
        state.set_active(first);
        drop(state);
        if self.announced != Some(count) {
            self.announced = Some(count);
            let text = match count {
                0 => self.strings.palette_empty.to_owned(),
                1 => self.strings.palette_count_one.to_owned(),
                n => fill(self.strings.palette_count_other, &[&n.to_string()]),
            };
            announce(text, AccessibleLive::Polite);
        }
    }

    /// Applies what events changed: open/close, query, list, activation.
    pub(super) fn sync(&mut self) -> bool {
        let mut changed = false;
        let open = self.controller.is_open();
        if open != self.was_open {
            self.was_open = open;
            changed = true;
            if open {
                let input = self.input_id;
                with_widget(&mut self.modal, input, &mut |w| {
                    if let Some(input) = w.as_any_mut().downcast_mut::<PaletteInput>() {
                        input.field.set_value(String::new());
                        input.field.set_cursor_pos(0);
                        input.field.set_selection_anchor(None);
                    }
                });
                {
                    let mut state = self.state.borrow_mut();
                    state.query.clear();
                    state.requery = true;
                }
                self.announced = None;
                request_focus_after_layout(self.input_id);
            } else {
                let mut state = self.state.borrow_mut();
                state.activate = None;
            }
        }
        if !open {
            return changed;
        }
        if self.state.borrow().requery {
            self.requery();
            changed = true;
        }
        let (list_stale, active_stale) = {
            let state = self.state.borrow();
            (state.list_stale, state.active_stale)
        };
        if list_stale || active_stale {
            let state = self.state.clone();
            let list = self.list_id;
            with_widget(&mut self.modal, list, &mut |w| {
                if let Some(list) = w.as_any_mut().downcast_mut::<VirtualList>() {
                    let (stale, active, key) = {
                        let s = state.borrow();
                        let key = s.active.and_then(|i| s.keys.get(i).copied());
                        (s.list_stale, s.active, key)
                    };
                    if stale {
                        list.invalidate();
                        list.scroll_to(0.0);
                    }
                    if let Some(active) = active {
                        list.focus_item(active);
                    }
                    state.borrow_mut().active_virtual = key.and_then(|k| list.virtual_id(k));
                }
            });
            let mut s = self.state.borrow_mut();
            s.list_stale = false;
            s.active_stale = false;
            drop(s);
            self.modal.mark_dirty(Dirty::LAYOUT);
            changed = true;
        }
        let activate = self.state.borrow_mut().activate.take();
        if let Some(index) = activate {
            let item = match self.state.borrow().rows.get(index) {
                Some(PaletteRow::Item(item)) if item.enabled => Some(item.clone()),
                _ => None,
            };
            if let Some(item) = item {
                self.controller.close();
                self.was_open = false;
                let ran = match self.sources.get(item.source) {
                    Some(source) => source.run(&item),
                    None => false,
                };
                if ran {
                    if let Some(cb) = &self.on_run {
                        cb(&item);
                    }
                }
                changed = true;
            }
        }
        changed
    }

    pub(super) fn opens(&self, event: &DomEvent) -> bool {
        self.open_chords.iter().any(|c| c.matches(event))
    }
}
