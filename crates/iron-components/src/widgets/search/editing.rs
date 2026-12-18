//! Text editing, caret and ticks of `Md3SearchBar`.

use super::*;
use iron_engine_core::core::keyboard::vk;

impl Md3SearchBar {
    /// The caret blinks: focus in the open field (outside the list).
    pub(super) fn caret_shown(&self) -> bool {
        self.focused && self.expanded && !self.in_list && !self.disabled
    }

    /// Idle: no pending dirty mark, caret without timer, reveal at rest.
    pub(super) fn tick_idle_state(&self) -> bool {
        !self.value_bind.as_ref().is_some_and(Bind::has_pending)
            && !self.marks.flags().needs_tick()
            && !self.blink.armed()
            && !self.reveal.is_active()
            && self.expanded == self.was_expanded
            && self.fade.is_idle(|| self.interaction_state())
    }

    /// The interaction state the style follows: hovered with the pointer on
    /// any part of the bar, pressed on the bar itself, focused while it has
    /// the focus.
    pub(super) fn interaction_state(&self) -> InteractionState {
        if self.disabled {
            return InteractionState::REST.disabled(true);
        }
        InteractionState::REST
            .hovered(self.hovered.is_some())
            .pressed(self.pressed == Some(Part::Bar))
            .focused(self.focused)
    }

    /// What the container paints for a header `height` dp tall: its own
    /// `fill`, `radius` and `content`, with the theme's `SearchBar` slot, the
    /// instance style and the state style on top.
    pub(super) fn look(
        &self,
        theme: &ThemeManager,
        height: f32,
        fill: Argb,
        radius: f32,
        content: Argb,
    ) -> (OwnLook, StateMix) {
        let slot = StyleSlot::SearchBar;
        let mix = self.fade.mix(theme, slot, &self.style, height, || {
            self.interaction_state()
        });
        let own = OwnLook {
            fill,
            border: None,
            elevation: md3_design::tokens::Elevation::Level0,
            radii: [radius; 4],
            content,
        };
        let mode = VariantMode::of(self.disabled, false);
        (
            own.styled(theme, slot, &self.style, mode, height, &mix),
            mix,
        )
    }

    /// What the bar shows beyond its layout, to mark a repaint when
    /// an event changed it (a hover, a press, a key; some answer `Ignored`).
    pub(super) fn paint_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.query(),
            self.edit.cursor(),
            self.edit.anchor(),
            self.edit.preedit(),
            (self.expanded, self.focused, self.disabled, self.in_list),
            (self.hovered, self.pressed),
            (
                self.list.focus_index(),
                self.suggestions,
                self.scroll.to_bits(),
            ),
            self.blink.visible(),
        ))
    }

    /// Left idle: marks [`Dirty::TICK`] for the scheduler.
    pub(super) fn note_tick_state(&self) {
        if self.blink.armed() || self.reveal.is_active() || self.expanded != self.was_expanded {
            self.marks.flags().mark(Dirty::TICK);
        }
    }

    /// An editing command; re-lights the caret when something changed.
    pub(super) fn run(&mut self, command: EditCommand) -> EditOutcome {
        let layout = self.line_layout();
        let outcome = self.edit.apply(command, &layout);
        if matches!(outcome, EditOutcome::Edited | EditOutcome::Moved) && self.focused {
            self.blink.restart(self.wake.as_ref());
        }
        outcome
    }

    /// Final command of the key, after running the preparatory movements
    /// (Ctrl+K and Cmd+Backspace on macOS become more than one command).
    pub(super) fn prepared_command(&mut self, event: &DomEvent) -> Option<EditCommand> {
        let mut commands = key_commands(event, false, 1);
        let last = commands.pop();
        for prep in commands {
            self.run(prep);
        }
        last
    }

    /// Inserts `text` as its own undo step (paste).
    pub(super) fn insert_whole(&mut self, text: String) -> bool {
        self.edit.clear_coalescing();
        let edited = self.run(EditCommand::Insert(text)).text_changed();
        self.edit.clear_coalescing();
        edited
    }

    /// Ctrl+C / Ctrl+X / Ctrl+V through the widget clipboard, as in the
    /// text field.
    pub(super) fn clipboard_shortcut(&mut self, key_code: u32) -> EventResponse {
        let clipboard = crate::services::widget_clipboard();
        match key_code {
            vk::C => match self.edit.selected_text() {
                Some(text) => {
                    let _ = clipboard.set_text(&text);
                    EventResponse::Consumed
                }
                None => EventResponse::Ignored,
            },
            vk::X => match self.edit.selected_text() {
                // Deletes only after the text is on the clipboard.
                Some(text) if clipboard.set_text(&text).is_ok() => {
                    self.edit(|s| s.run(EditCommand::Cut).text_changed())
                }
                Some(_) => EventResponse::Consumed,
                None => EventResponse::Ignored,
            },
            vk::V => match clipboard.get_text() {
                Ok(text) => {
                    let text: String = text.chars().filter(|c| !c.is_control()).collect();
                    if text.is_empty() && !self.edit.has_selection() {
                        return EventResponse::Ignored;
                    }
                    self.edit.set_preedit(None);
                    self.edit(move |s| s.insert_whole(text))
                }
                Err(_) => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }

    /// Text offset so that the cursor stays visible.
    pub(super) fn text_shift(&self, text: LayoutRect) -> f32 {
        (self.caret_offset() + CARET_WIDTH - text.width).max(0.0)
    }

    /// Cursor rectangle in window coordinates (open field).
    pub fn caret_rect(&self, anchor: LayoutRect, viewport: LayoutRect) -> LayoutRect {
        let header = self.header_rect(self.view_rect(anchor, viewport));
        let text = self.text_rect(header, true);
        let h = self.metrics.type_style(TypeRole::BodyLarge).line_height;
        LayoutRect::new(
            text.x + self.caret_offset() - self.text_shift(text),
            header.y + (header.height - h) * 0.5,
            CARET_WIDTH,
            h,
        )
    }

    pub(super) fn cursor_at(&self, text: LayoutRect, x: f32) -> usize {
        let target = x - text.x + self.text_shift(text);
        self.line_layout().hit_test(self.edit.line(0), target).index
    }

    pub(super) fn place_cursor(&mut self, col: usize, extend: bool) {
        self.edit.set_cursor(TextPos::new(0, col), extend);
        if self.focused {
            self.blink.restart(self.wake.as_ref());
        }
    }

    pub(super) fn part_at(
        &self,
        header: LayoutRect,
        expanded: bool,
        x: f32,
        y: f32,
    ) -> Option<Part> {
        if !header.contains_point(x, y) {
            return None;
        }
        if expanded {
            let lead = self.leading_rect(header);
            if self.variant == SearchViewVariant::FullScreen && lead.contains_point(x, y) {
                return Some(Part::Leading);
            }
        }
        for (p, r) in self.trailing(header, expanded) {
            if r.contains_point(x, y) {
                return Some(p);
            }
        }
        Some(Part::Bar)
    }

    pub(super) fn report_query(&self) {
        if let Some(cb) = &self.on_query_change {
            cb(self.edit.line(0));
        }
    }
}
