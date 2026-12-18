//! `Md3DiffView` lifecycle: the list and toolbar children, commands, the
//! comparison job and the context sync.
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;

impl Md3DiffView {
    pub(super) fn list(&self) -> Option<&VirtualList> {
        self.children
            .iter()
            .find_map(|c| c.as_any().downcast_ref::<VirtualList>())
    }

    pub(super) fn list_mut(&mut self) -> Option<&mut VirtualList> {
        self.children
            .iter_mut()
            .find_map(|c| c.as_any_mut().downcast_mut::<VirtualList>())
    }

    /// The diff line under the focused row (kept across mode switches).
    pub(super) fn focused_line(&self) -> Option<usize> {
        let focus = self.focused_row();
        let model = self.model.try_borrow().ok()?;
        match model.rows.get(focus)? {
            Row::Line(i) => Some(*i),
            Row::Pair(old, new) => old.or(*new),
            Row::Fold { start, .. } => Some(*start),
            Row::Header(_) => None,
        }
    }

    /// Row showing diff line `line` now.
    fn row_of_line(&self, line: usize) -> Option<usize> {
        let model = self.model.try_borrow().ok()?;
        model.rows.iter().position(|r| match r {
            Row::Line(i) => *i == line,
            Row::Pair(old, new) => *old == Some(line) || *new == Some(line),
            Row::Fold { start, len } => (*start..start + len).contains(&line),
            Row::Header(_) => false,
        })
    }

    /// The rows changed: the list remounts its window and keeps the focus.
    pub(super) fn refresh_list(&mut self, focus_line: Option<usize>) {
        let row = focus_line.and_then(|line| self.row_of_line(line));
        if let Some(list) = self.list_mut() {
            list.invalidate();
            if let Some(row) = row {
                list.focus_item(row);
            }
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    pub(super) fn jump(&mut self, forward: bool) -> Option<usize> {
        let focus = self.focused_row();
        let target = {
            let model = self.model.try_borrow().ok()?;
            let changes = &model.changes;
            if forward {
                changes
                    .iter()
                    .copied()
                    .find(|r| *r > focus)
                    .or_else(|| changes.first().copied())
            } else {
                changes
                    .iter()
                    .rev()
                    .copied()
                    .find(|r| *r < focus)
                    .or_else(|| changes.last().copied())
            }
        }?;
        if let Some(list) = self.list_mut() {
            list.focus_item(target);
        }
        self.retained.mark(Dirty::PAINT);
        Some(target)
    }

    fn activate(&mut self, index: usize) {
        let fold = self
            .model
            .try_borrow()
            .ok()
            .and_then(|m| m.rows.get(index).copied());
        let Some(Row::Fold { start, .. }) = fold else {
            return;
        };
        if let Ok(mut model) = self.model.try_borrow_mut() {
            model.expanded.insert(start);
            model.rebuild();
        }
        self.refresh_list(Some(start));
    }

    pub(super) fn apply_commands(&mut self) {
        let commands: Vec<Command> = match self.commands.try_borrow_mut() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => return,
        };
        for command in commands {
            match command {
                Command::Activate(index) => self.activate(index),
                Command::Next => {
                    self.jump(true);
                }
                Command::Previous => {
                    self.jump(false);
                }
                Command::Mode(mode) => self.set_mode(mode),
            }
        }
    }

    fn toolbar_buttons(&self, strings: &UiStrings) -> Vec<Box<dyn Widget>> {
        let mode = self.mode();
        let send = |command: Command| {
            let queue = self.commands.clone();
            move || {
                if let Ok(mut queue) = queue.try_borrow_mut() {
                    queue.push(command);
                }
            }
        };
        let [previous, next, inline, side] = self.toolbar_ids;
        vec![
            Box::new(
                Md3IconButton::new("keyboard_arrow_up", strings.diff_previous_change)
                    .with_id(previous)
                    .with_symbol("keyboard_arrow_up")
                    .with_tooltip_shortcut(strings.diff_previous_change, "Shift+F7")
                    .with_on_click(send(Command::Previous)),
            ),
            Box::new(
                Md3IconButton::new("keyboard_arrow_down", strings.diff_next_change)
                    .with_id(next)
                    .with_symbol("keyboard_arrow_down")
                    .with_tooltip_shortcut(strings.diff_next_change, "F7")
                    .with_on_click(send(Command::Next)),
            ),
            Box::new(
                Md3IconButton::new("view_agenda", strings.diff_inline)
                    .with_id(inline)
                    .with_symbol("view_agenda")
                    .with_tooltip(strings.diff_inline)
                    .toggleable(None)
                    .with_selected(mode == DiffMode::Inline)
                    .with_on_click(send(Command::Mode(DiffMode::Inline))),
            ),
            Box::new(
                Md3IconButton::new("vertical_split", strings.diff_side_by_side)
                    .with_id(side)
                    .with_symbol("vertical_split")
                    .with_tooltip(strings.diff_side_by_side)
                    .toggleable(None)
                    .with_selected(mode == DiffMode::SideBySide)
                    .with_on_click(send(Command::Mode(DiffMode::SideBySide))),
            ),
        ]
    }

    fn toolbar_mut(&mut self) -> Option<&mut FlexContainer> {
        if !self.toolbar {
            return None;
        }
        self.children
            .first_mut()?
            .as_any_mut()
            .downcast_mut::<FlexContainer>()
    }

    /// The mode buttons show the current mode.
    pub(super) fn sync_toolbar(&mut self) {
        let mode = self.mode();
        let [_, _, inline, side] = self.toolbar_ids;
        if let Some(bar) = self.toolbar_mut() {
            for child in bar.children.iter_mut() {
                if let Some(button) = child.as_any_mut().downcast_mut::<Md3IconButton>() {
                    if button.id == inline {
                        button.set_selected(mode == DiffMode::Inline);
                    } else if button.id == side {
                        button.set_selected(mode == DiffMode::SideBySide);
                    }
                }
            }
        }
    }

    /// Mounts the toolbar and the list once, at the first layout.
    pub(super) fn assemble(&mut self, strings: &'static UiStrings) {
        if self.assembled {
            return;
        }
        self.assembled = true;
        if let Some(carry) = carry::take(self.id) {
            if self.mode_bind.is_none() {
                if let Ok(mut model) = self.model.try_borrow_mut() {
                    model.mode = carry.mode;
                }
            }
            self.pending_view = Some((carry.focus, carry.scroll));
            self.pending_x = Some(carry.scroll_x);
            self.carried = Some(carry);
        }
        if let Ok(mut model) = self.model.try_borrow_mut() {
            model.strings = strings;
        }
        if self.toolbar {
            let mut bar = FlexContainer::row();
            bar.style = FlexDivStyle::row()
                .with_width(CssValue::Percent(100.0))
                .with_gap(4.0)
                .with_padding_all(4.0)
                .with_align_items(iron_engine_core::layout::AlignItems::Center);
            bar.style.flex_shrink = 0.0;
            for button in self.toolbar_buttons(strings) {
                bar.add_child_box(button);
            }
            self.children.push(Box::new(bar));
        }
        let row_height = self.model.try_borrow().map_or(ROW_DP, |m| m.row_height());
        let commands = self.commands.clone();
        let mut list = VirtualList::new(
            RowProvider {
                model: self.model.clone(),
            },
            ItemExtent::Fixed(row_height),
        )
        .with_id(self.list_id)
        .with_label(strings.diff_label)
        .with_roles(AccessibilityRole::List, AccessibilityRole::ListItem)
        .with_on_activate(move |index| {
            if let Ok(mut queue) = commands.try_borrow_mut() {
                queue.push(Command::Activate(index));
            }
        });
        list.style.height = CssValue::Auto;
        list.style.flex_grow = 1.0;
        self.children.push(Box::new(list));
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Takes new input values from the bound signals.
    pub(super) fn take_inputs(&mut self) {
        let mut values: Vec<Option<String>> = self.binds.iter().map(Bind::take).collect();
        if values.iter().all(Option::is_none) {
            return;
        }
        match (&self.source, &mut self.input) {
            (Source::Texts(old, new), Input::Texts(a, b)) => {
                // Binds were made in order (old, new) for the dynamic props only.
                let mut next = values.drain(..);
                if old.is_dynamic() {
                    if let Some(Some(v)) = next.next() {
                        *a = v;
                    }
                }
                if new.is_dynamic() {
                    if let Some(Some(v)) = next.next() {
                        *b = v;
                    }
                }
            }
            (Source::Patch(_), Input::Patch(p)) => {
                if let Some(Some(v)) = values.into_iter().next() {
                    *p = v;
                }
            }
            _ => {}
        }
        self.stale = true;
    }

    /// Starts the comparison of a changed input: on the worker when large
    /// and hosted, inline otherwise.
    pub(super) fn start_compute(&mut self) {
        if !self.stale {
            return;
        }
        self.stale = false;
        let input = self.input.clone();
        let language = self.language.clone();
        let endings = self.endings;
        if input.len() >= self.threshold {
            if let Some(wake) = self.wake.clone() {
                self.scope.renew();
                let spawned = self.scope.spawn(
                    iron_engine_runtime::conductor::Traits::compute(),
                    move |token| compute_until(input, language, endings, || token.is_cancelled()),
                    move || wake(),
                );
                if let Ok(reply) = spawned {
                    self.job = Some(Job { reply });
                    return;
                }
            }
        }
        let doc = compute(self.input.clone(), self.language.clone(), self.endings);
        self.job = None;
        self.apply_doc(doc);
    }

    /// Takes the worker's result when it is ready.
    pub(super) fn poll_job(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let answer = job.reply.try_take();
        match answer {
            None => {}
            Some(Ok(Some(doc))) => {
                self.job = None;
                self.apply_doc(doc);
            }
            // Cancelled for a newer input, whose own job follows.
            Some(Ok(None)) => self.job = None,
            // The job failed: compare inline rather than show nothing.
            Some(Err(_)) => {
                self.job = None;
                let doc = compute(self.input.clone(), self.language.clone(), self.endings);
                self.apply_doc(doc);
            }
        }
    }

    fn apply_doc(&mut self, doc: DiffDoc) {
        let carried = self.carried.take();
        if let Ok(mut model) = self.model.try_borrow_mut() {
            let same = model.doc.fingerprint == doc.fingerprint && self.computes > 0;
            if !same {
                model.expanded.clear();
            }
            if let Some(carry) = &carried {
                if carry.fingerprint == doc.fingerprint {
                    model.expanded = carry.expanded.clone();
                }
            }
            model.doc = doc;
            model.measure();
            model.rebuild();
        }
        self.computes += 1;
        if let Some(list) = self.list_mut() {
            list.invalidate();
        }
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
    }

    /// Strings, metrics and direction of this layout.
    pub(super) fn sync_context(&mut self, ctx: &CssContext) {
        let strings = ctx.strings();
        let (changed_strings, changed_metrics, row_height) = match self.model.try_borrow_mut() {
            Ok(mut model) => {
                let changed_strings = !std::ptr::eq(model.strings, strings);
                let changed_metrics = model.metrics != ctx.ui_metrics;
                model.strings = strings;
                model.rtl = ctx.is_rtl();
                if changed_metrics {
                    model.metrics = ctx.ui_metrics;
                    model.measure();
                }
                (changed_strings, changed_metrics, model.row_height())
            }
            Err(_) => return,
        };
        if changed_metrics {
            if let Some(list) = self.list_mut() {
                list.set_fixed_extent(row_height);
            }
        }
        if changed_strings {
            if let Some(list) = self.list_mut() {
                list.set_label(strings.diff_label);
                // Folded rows and spoken texts change language.
                list.invalidate();
            }
            let buttons = self.toolbar_buttons(strings);
            if let Some(bar) = self.toolbar_mut() {
                bar.children = buttons;
                bar.mark_dirty(Dirty::LAYOUT | Dirty::PAINT);
            }
        }
    }

    pub(super) fn style(&self) -> FlexDivStyle {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(self.height.clone());
        style.min_height = CssValue::Dp(0.0);
        style
    }
}
