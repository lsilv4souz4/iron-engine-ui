//! Keyboard and clipboard of `Md3DocumentEditor`.

use super::*;
use iron_engine_core::core::keyboard::vk;
use iron_engine_core::js::events::{DomEvent, DomEventKind};
use iron_engine_core::text::edit::{key_commands, EditCommand, Motion};

impl Md3DocumentEditor {
    // ------------------------------------------------------------ keyboard

    /// Runs the key through `key_commands`, the one map the code editor
    /// reads, so both editors agree on which key is which command. `None` when
    /// the key is not a shared command: Enter, PageUp/PageDown and the
    /// document's own keys (Tab, Escape, F3, Ctrl+B/I/U, find bar) stay below.
    fn shared_key(&mut self, key: u32, shift: bool, ctrl: bool) -> Option<EventResponse> {
        let event = DomEvent::new(DomEventKind::KeyDown {
            key_code: key,
            shift,
            ctrl,
            alt: false,
        });
        let commands = key_commands(&event, true, 1);
        match commands.first()? {
            EditCommand::InsertNewline | EditCommand::Submit => return None,
            EditCommand::Move {
                motion: Motion::PageUp(_) | Motion::PageDown(_),
                ..
            } => return None,
            EditCommand::Copy | EditCommand::Cut | EditCommand::Paste => {
                return Some(self.clipboard(key));
            }
            _ => {}
        }
        for command in commands {
            self.shared_command(command);
        }
        Some(EventResponse::Consumed)
    }

    fn shared_command(&mut self, command: EditCommand) {
        match command {
            EditCommand::Move { motion, extend } => self.shared_motion(motion, extend),
            EditCommand::Backspace => self.backspace(false, false),
            EditCommand::Delete => self.backspace(true, false),
            EditCommand::DeleteWordBack => self.backspace(false, true),
            EditCommand::DeleteWordForward => self.backspace(true, true),
            EditCommand::SelectAll => {
                self.select_all();
            }
            EditCommand::Undo => {
                self.undo();
            }
            EditCommand::Redo => {
                self.redo();
            }
            _ => {}
        }
    }

    /// Caret motion of the shared map. The document keeps its own rules:
    /// right-to-left lines, collapsing a selection, the sticky column and
    /// the word rule of `step`.
    fn shared_motion(&mut self, motion: Motion, extend: bool) {
        let caret = self.caret;
        match motion {
            Motion::Left | Motion::Right | Motion::WordLeft | Motion::WordRight => {
                let word = matches!(motion, Motion::WordLeft | Motion::WordRight);
                let rtl = self.block_is_rtl(caret.block);
                let forward = matches!(motion, Motion::Right | Motion::WordRight) != rtl;
                let (a, b) = self.selection();
                if !extend && a != b {
                    self.move_to(if forward { b } else { a }, false, false);
                } else {
                    let p = self.step(caret, forward, word);
                    self.move_to(p, extend, false);
                }
            }
            Motion::Up | Motion::Down => {
                let p = self.vertical(caret, matches!(motion, Motion::Down));
                self.move_to(p, extend, true);
            }
            Motion::LineStart | Motion::LineEnd => {
                let p = self.line_edge(caret, matches!(motion, Motion::LineEnd));
                self.move_to(p, extend, false);
            }
            Motion::DocStart => self.move_to(RichPos::default(), extend, false),
            Motion::DocEnd => {
                let p = self.model.end();
                self.move_to(p, extend, false);
            }
            // Page motions use the visible height, which only `handle_key` knows.
            Motion::PageUp(_) | Motion::PageDown(_) => {}
        }
    }

    pub(super) fn clipboard(&mut self, key: u32) -> EventResponse {
        let clip = iron_controls::widget_kit::services::widget_clipboard();
        let (a, b) = self.selection();
        match key {
            vk::C | vk::X => {
                if a == b {
                    return EventResponse::Ignored;
                }
                let text = self.model.text_between(a, b);
                let html = self.model.slice(a, b).to_html();
                let ok = clip.set_text_and_html(&text, &html).is_ok();
                if key == 88 && ok && !self.readonly {
                    self.delete_selection();
                }
                EventResponse::Consumed
            }
            vk::V if !self.readonly => match clip.get_text() {
                Ok(text) if !text.is_empty() => {
                    self.insert(&text, false);
                    EventResponse::Consumed
                }
                _ => EventResponse::Ignored,
            },
            _ => EventResponse::Ignored,
        }
    }

    pub(super) fn backspace(&mut self, forward: bool, word: bool) {
        if self.readonly {
            return;
        }
        let (a, b) = self.selection();
        if a != b {
            self.model.break_coalescing();
            self.delete_selection();
            return;
        }
        if self.is_raw_block(a.block) {
            // Inside a raw block, nothing is deleted.
            return;
        }
        if self.is_cell(a.block) && self.step(a, forward, word).block != a.block {
            // At the ends of a cell, nothing (cells do not merge).
            return;
        }
        if self.code_block_of(a, a).is_some() {
            // Inside code it deletes inside the block; at the ends, nothing (the
            // block never becomes a paragraph or merges with a neighbor).
            let other = self.step(a, forward, word);
            if other.block == a.block && other != a {
                self.code_replace(a, other, "", false);
            }
            return;
        }
        // Backspace at the start of an item/heading/quote: becomes a paragraph.
        if !forward && a.offset == 0 {
            if let Some(kind) = self.model.block(a.block).map(|bl| bl.kind) {
                if kind != BlockKind::Paragraph {
                    self.model.set_kind(a.block, a.block, BlockKind::Paragraph);
                    self.after_edit();
                    return;
                }
            }
        }
        let other = self.step(a, forward, word);
        if other == a || self.raw_join(a, other, forward) {
            return;
        }
        self.model.break_coalescing();
        let c = self.model.delete(a, other);
        self.anchor = c;
        self.caret = c;
        self.after_edit();
    }

    /// Backspace/Delete from `a` to `other` that would merge a block with a
    /// neighboring raw (or code) block. With the block of `a` empty, it leaves; with text, nothing
    /// happens (the text does not enter the raw block). Returns whether it handled the key.
    fn raw_join(&mut self, a: RichPos, other: RichPos, forward: bool) -> bool {
        if other.block == a.block || !self.is_protected_block(other.block) {
            return false;
        }
        if self.model.block(a.block).is_some_and(Block::is_empty) {
            self.model.break_coalescing();
            self.model.replace_blocks(a.block, 1, Vec::new());
            let caret = if forward {
                RichPos::new(a.block, 0)
            } else {
                RichPos::new(
                    other.block,
                    self.model.block(other.block).map_or(0, Block::len),
                )
            };
            self.anchor = caret;
            self.caret = caret;
            self.after_edit();
        }
        true
    }

    /// Enter in a raw block opens an empty paragraph after it (before it,
    /// with the caret at the start of the block) and moves the caret there.
    fn raw_enter(&mut self, at: RichPos) {
        let index = if at.offset == 0 {
            at.block
        } else {
            at.block + 1
        };
        self.model.break_coalescing();
        self.model
            .replace_blocks(index, 0, vec![Block::paragraph(std::iter::empty::<&str>())]);
        let caret = RichPos::new(index, 0);
        self.anchor = caret;
        self.caret = caret;
        self.after_edit();
    }

    pub(super) fn enter(&mut self) {
        if self.readonly {
            return;
        }
        let (a, b) = self.selection();
        if a == b && self.is_raw_block(a.block) {
            self.raw_enter(a);
            return;
        }
        if self.code_block_of(a, b).is_some() {
            self.code_enter(a, b);
            return;
        }
        if a.block == b.block && self.is_cell(a.block) && self.table_enter(a) {
            return;
        }
        if a == b {
            if let Some(bl) = self.model.block(a.block) {
                let list = matches!(
                    bl.kind,
                    BlockKind::ListItem { .. } | BlockKind::TaskItem { .. } | BlockKind::Quote
                );
                if list && bl.is_empty() {
                    self.model.set_kind(a.block, a.block, BlockKind::Paragraph);
                    self.after_edit();
                    return;
                }
            }
        }
        self.insert("\n", false);
    }

    /// Tab and Shift+Tab: indent inside code (until Esc releases
    /// Tab); outside it, focus moves (`Ignored`).
    pub(super) fn tab_key(&mut self, shift: bool) -> EventResponse {
        let (a, b) = self.selection();
        if !self.readonly && self.code_block_of(a, b).is_none() {
            // Next / previous cell; from the last one, the focus leaves.
            if let Some(moved) = self.table_tab(shift) {
                return if moved {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                };
            }
        }
        if self.readonly || self.tab_released || self.code_block_of(a, b).is_none() {
            self.tab_released = false;
            return EventResponse::Ignored;
        }
        self.code_tab(a, b, shift);
        EventResponse::Consumed
    }

    /// Ctrl combinations while the find bar has the focus. They act on the
    /// bar's field and never reach the document; unknown ones are swallowed.
    fn find_ctrl_key(&mut self, key: u32, shift: bool) -> EventResponse {
        let clip = iron_controls::widget_kit::services::widget_clipboard();
        let action = match key {
            vk::C => {
                if let Some(text) = self.find.selected_text() {
                    let _ = clip.set_text(&text);
                }
                FindAction::None
            }
            vk::X => match self.find.selected_text() {
                Some(text) if clip.set_text(&text).is_ok() => self.find.delete_selection(),
                _ => FindAction::None,
            },
            vk::V => match clip.get_text() {
                Ok(text) => self.find.insert(&text),
                Err(_) => FindAction::None,
            },
            vk::A => {
                self.find.select_all();
                FindAction::None
            }
            vk::Z if shift => self.find.redo(),
            vk::Z => self.find.undo(),
            vk::Y => self.find.redo(),
            _ => FindAction::None,
        };
        self.find_action(action);
        EventResponse::Consumed
    }

    pub(super) fn handle_key(&mut self, key: u32, shift: bool, ctrl: bool) -> EventResponse {
        if self.find.open && self.find.focus != FindField::None {
            if let Some(action) = self.find.key(key, shift, ctrl) {
                self.find_action(action);
                return EventResponse::Consumed;
            }
            // With the bar focused the document's shortcuts do not apply.
            // Ctrl+F and Ctrl+H still reach the document's map: they open the bar.
            if ctrl && !matches!(key, vk::F | vk::H) {
                return self.find_ctrl_key(key, shift);
            }
            if !ctrl && !matches!(key, 114) {
                return EventResponse::Consumed;
            }
        }
        let view = self.text_view(self.view.get());
        self.ensure_cache(self.layout_width(view));
        let caret = self.caret;
        // Esc and then Tab release the Tab of the code; another key holds it.
        if !matches!(key, 9 | 27 | 16 | 17 | 18) {
            self.tab_released = false;
        }
        // The shared map first; what it leaves out falls through to the match.
        if let Some(response) = self.shared_key(key, shift, ctrl) {
            return response;
        }
        match key {
            vk::Tab if !ctrl => return self.tab_key(shift),
            vk::Enter if ctrl && !shift => {
                let (a, b) = self.selection();
                match self.code_block_of(a, b) {
                    Some(index) if !self.readonly => self.code_exit(index),
                    _ => return EventResponse::Ignored,
                }
            }
            vk::PageUp | vk::PageDown => {
                let vh = f64::from(view.height);
                let (x, y, _) = self.caret_geom(caret).unwrap_or((0.0, 0.0, 0.0));
                let target = if key == 34 { y + vh } else { y - vh };
                let p = self.hit_doc(self.sticky_x.unwrap_or(x), target.max(0.0));
                self.sticky_x = Some(self.sticky_x.unwrap_or(x));
                let delta = if key == 34 { vh } else { -vh };
                let max = (self.content_height() - vh).max(0.0);
                self.scroll_y = (self.scroll_y + delta).clamp(0.0, max);
                self.move_to(p, shift, true);
            }
            vk::Enter if !ctrl => self.enter(),
            vk::Escape => {
                if self.find.open {
                    self.close_find();
                } else if self.selection().0 != self.selection().1 {
                    let c = self.caret;
                    self.move_to(c, false, false);
                } else if self.code_block_of(caret, caret).is_some() && !self.tab_released {
                    // The next Tab leaves the editor.
                    self.tab_released = true;
                } else {
                    return EventResponse::Ignored;
                }
            }
            vk::F3 => {
                if shift {
                    self.find_previous();
                } else {
                    self.find_next();
                }
            }
            vk::B if ctrl => self.toggle_bold(),
            vk::I if ctrl => self.toggle_italic(),
            vk::U if ctrl => self.toggle_underline(),
            vk::F if ctrl => self.open_find(false),
            vk::H if ctrl => self.open_find(true),
            _ => return EventResponse::Ignored,
        }
        EventResponse::Consumed
    }
}
