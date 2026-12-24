//! `Md3DiffView` pointer, wheel, long-press and keyboard handling
//! (horizontal scroll, selection and caret).
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;
use iron_engine_core::core::interaction::TOUCH_TARGET_DP;

impl Md3DiffView {
    /// The horizontal offset or the selection changed: the mounted rows and
    /// the scrollbar paint again (no layout).
    pub(super) fn repaint_rows(&mut self) {
        if let Some(content) = self.list().and_then(|l| l.children().first()) {
            for row in content.children() {
                if let Some(flags) = row.dirty_flags() {
                    flags.mark(Dirty::PAINT);
                }
            }
        }
        self.retained.mark(Dirty::PAINT);
    }

    /// Moves the code by `delta` dp of offset. `true` if it moved.
    fn scroll_x_by(&mut self, delta: f32) -> bool {
        let moved = self
            .model
            .try_borrow_mut()
            .is_ok_and(|mut m| delta != 0.0 && m.hscroll.scroll_by(delta, 0.0));
        if moved {
            self.repaint_rows();
        }
        moved
    }

    /// `1` in LTR, `-1` in RTL: turns a physical rightward movement into an
    /// offset change (the hidden part of the lines is on the left in RTL).
    fn direction(&self) -> f32 {
        if self.model.try_borrow().is_ok_and(|m| m.rtl) {
            -1.0
        } else {
            1.0
        }
    }

    /// The horizontal scrollbar thumb of `column` on screen (mirrored in RTL).
    pub(super) fn h_thumb(model: &Model, column: LayoutRect) -> Option<LayoutRect> {
        let area = model.text_area(column, model.mode);
        let thumb = model.hscroll.thumb(ScrollAxis::Horizontal, area)?;
        Some(if model.rtl {
            LayoutRect::new(
                area.x + area.width - (thumb.x - area.x) - thumb.width,
                thumb.y,
                thumb.width,
                thumb.height,
            )
        } else {
            thumb
        })
    }

    /// Row under `y` (clamped to the rows) and whether `y` is past the last.
    pub(super) fn row_at(&self, y: f32) -> Option<(usize, bool)> {
        let list = self.list()?;
        let len = list.len();
        let last = len.checked_sub(1)?;
        let vp = list.viewport();
        // In `f64`: past 2^24 dp an `f32` sum picks the next row.
        let content_y = list.scroll_offset() + f64::from(y - vp.y);
        if content_y < 0.0 {
            return Some((0, false));
        }
        let past = content_y >= list.total_height_precise();
        Some((list.index_at_precise(content_y).min(last), past))
    }

    /// The folded run a finger at (`x`, `y`) means when it lands on the row
    /// next to it: the rows are lower than a touch target, so a fold takes
    /// the presses up to half a target from its center. `None` on the fold
    /// itself, whose click the list handles, on the horizontal scrollbar, and
    /// for a fold that does not show.
    fn fold_near(&self, x: f32, y: f32) -> Option<usize> {
        let list = self.list()?;
        let view = list.viewport();
        if !view.contains_point(x, y) {
            return None;
        }
        let (row, past) = self.row_at(y)?;
        let model = self.model.try_borrow().ok()?;
        let on_bar =
            model.hscroll.max_offset().0 > 0.0 && y >= view.y + view.height - model.diff().hscroll;
        if on_bar {
            return None;
        }
        let is_fold = |i: usize| matches!(model.rows.get(i), Some(Row::Fold { .. }));
        if past || is_fold(row) {
            return None;
        }
        [row.checked_sub(1), row.checked_add(1)]
            .into_iter()
            .flatten()
            .filter(|i| is_fold(*i) && !list.item_rect(*i).intersect(view).is_empty())
            .map(|i| {
                let r = list.item_rect(i);
                (i, (y - (r.y + r.height * 0.5)).abs())
            })
            .filter(|(_, distance)| *distance <= TOUCH_TARGET_DP * 0.5)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Byte of the line in `pane` of row `index` under `x`.
    pub(super) fn byte_at(
        model: &Model,
        index: usize,
        pane: Pane,
        column: LayoutRect,
        x: f32,
    ) -> usize {
        let Some(line) = model.line_of(index, pane).and_then(|i| model.line(i)) else {
            return 0;
        };
        let layout = TextLayout::shape(&line.text, model.font_size());
        let code_x = model.code_x(column, model.mode, layout.width);
        let caret = layout.hit_test_caret(x - code_x);
        layout
            .grapheme_boundaries()
            .get(caret.index)
            .copied()
            .unwrap_or(line.text.len())
    }

    /// Pointer down on the list: selection, pan or scrollbar.
    fn pointer_down(&mut self, x: f32, y: f32, shift: bool) -> Option<EventResponse> {
        let vp = self.list()?.viewport();
        if !vp.contains_point(x, y) {
            return None;
        }
        let row = self.row_at(y);
        let mut model = self.model.try_borrow_mut().ok()?;
        let max_x = model.hscroll.max_offset().0;
        let panes = model.panes(vp);
        let mode = model.mode;
        let (pane, column) = panes
            .iter()
            .copied()
            .find(|(_, c)| x >= c.x && x < c.x + c.width)?;
        let area = model.text_area(column, mode);
        let in_text = x >= area.x && x < area.x + area.width;
        if max_x > 0.0 && in_text && y >= vp.y + vp.height - model.diff().hscroll {
            self.drag = Some(Drag::Thumb {
                start_x: x,
                start_scroll: model.hscroll.offset_x(),
            });
            return Some(EventResponse::Consumed);
        }
        if !in_text {
            if max_x <= 0.0 {
                return None;
            }
            self.drag = Some(Drag::Pan { last_x: x });
            return Some(EventResponse::Consumed);
        }
        let had = model.selection.is_some();
        let touch = iron_engine_core::js::events::pointer_is_touch();
        let target = row
            .filter(|(index, past)| !past && model.line_of(*index, pane).is_some())
            .map(|(index, _)| TextPos {
                row: index,
                byte: Self::byte_at(&model, index, pane, column, x),
            });
        let Some(at) = target else {
            // Folded runs and titles keep their click (expand); a press there
            // drops the selection.
            model.selection = None;
            drop(model);
            if had {
                self.repaint_rows();
            }
            return None;
        };
        if touch {
            // A finger: a pan, the host's vertical scroll or, held still, a
            // long press that selects (see `tick`).
            drop(model);
            self.drag = Some(Drag::TouchPending { pane, x, y });
            self.arm_long_press();
            return Some(EventResponse::Consumed);
        }
        let anchor = match model.selection {
            Some(s) if shift && s.pane == pane => s.anchor,
            _ => at,
        };
        model.selection = Some(Selection {
            pane,
            anchor,
            focus: at,
        });
        drop(model);
        self.drag = Some(Drag::Select(pane));
        self.repaint_rows();
        Some(EventResponse::Consumed)
    }

    /// Starts the long-press delay on the shared hold timer: a conductor
    /// timer wakes the view at the deadline, the host sleeps meanwhile.
    fn arm_long_press(&mut self) {
        self.retained.mark(Dirty::TICK);
        self.long_press.arm(HOLD.long_press, self.wake.as_ref());
    }

    /// The long press is due: the word under the finger is selected and the
    /// finger now drags the selection. `true` while still waiting unarmed.
    pub(super) fn poll_long_press(&mut self) -> bool {
        match self.long_press.poll() {
            HoldPoll::Idle => return false,
            HoldPoll::Waiting { needs_tick } => return needs_tick,
            HoldPoll::Due => {}
        }
        let Some(Drag::TouchPending { pane, x, y }) = self.drag else {
            return false;
        };
        let Some(vp) = self.list().map(VirtualList::viewport) else {
            return false;
        };
        let Some((index, _)) = self.row_at(y) else {
            return false;
        };
        let selected = match self.model.try_borrow_mut() {
            Ok(mut model) => {
                let column = model
                    .panes(vp)
                    .into_iter()
                    .find(|(p, _)| *p == pane)
                    .map(|(_, c)| c);
                let line = model
                    .line_of(index, pane)
                    .and_then(|i| model.line(i))
                    .map(|l| l.text.clone());
                match (column, line) {
                    (Some(column), Some(text)) => {
                        let at = Self::byte_at(&model, index, pane, column, x);
                        let word = word_at(&text, at);
                        model.selection = Some(Selection {
                            pane,
                            anchor: TextPos {
                                row: index,
                                byte: word.start,
                            },
                            focus: TextPos {
                                row: index,
                                byte: word.end,
                            },
                        });
                        true
                    }
                    _ => false,
                }
            }
            Err(_) => false,
        };
        if selected {
            self.drag = Some(Drag::Select(pane));
            self.touch_menu = true;
            self.repaint_rows();
        }
        false
    }

    /// Pointer move during a drag started on the list.
    fn pointer_move(&mut self, x: f32, y: f32) -> Option<EventResponse> {
        let drag = self.drag?;
        let dir = self.direction();
        match drag {
            Drag::TouchPending {
                x: start_x,
                y: start_y,
                ..
            } => {
                let (dx, dy) = (x - start_x, y - start_y);
                if dx.hypot(dy) <= HOLD.touch_slop {
                    return Some(EventResponse::Consumed);
                }
                self.long_press.cancel();
                if dx.abs() > dy.abs() {
                    // A sideways swipe on the code scrolls it.
                    self.drag = Some(Drag::Pan { last_x: x });
                    self.scroll_x_by(-dx * dir);
                } else {
                    // Up or down: the host scrolls the list.
                    self.drag = None;
                    return Some(EventResponse::Ignored);
                }
            }
            Drag::Pan { last_x } => {
                self.drag = Some(Drag::Pan { last_x: x });
                self.scroll_x_by(-(x - last_x) * dir);
            }
            Drag::Thumb {
                start_x,
                start_scroll,
            } => {
                let ratio = {
                    let model = self.model.try_borrow().ok()?;
                    let (view, _) = model.hscroll.viewport();
                    let max = model.hscroll.max_offset().0;
                    if view > 0.0 {
                        (view + max) / view
                    } else {
                        1.0
                    }
                };
                self.set_scroll_x(start_scroll + (x - start_x) * ratio * dir);
            }
            Drag::Select(pane) => {
                let vp = self.list()?.viewport();
                // Past an edge, the view follows the pointer.
                let column = {
                    let model = self.model.try_borrow().ok()?;
                    model
                        .panes(vp)
                        .into_iter()
                        .find(|(p, _)| *p == pane)
                        .map(|(_, c)| c)?
                };
                let area = self.model.try_borrow().ok()?.text_area(column, self.mode());
                if x < area.x {
                    self.scroll_x_by(-(area.x - x) * dir);
                } else if x > area.x + area.width {
                    self.scroll_x_by((x - area.x - area.width) * dir);
                }
                if let Some(list) = self.list_mut() {
                    if y < vp.y {
                        list.scroll_by(-(vp.y - y));
                    } else if y > vp.y + vp.height {
                        list.scroll_by(y - vp.y - vp.height);
                    }
                }
                let (index, past) = self.row_at(y)?;
                {
                    let mut model = self.model.try_borrow_mut().ok()?;
                    let byte = if past {
                        usize::MAX
                    } else {
                        Self::byte_at(&model, index, pane, column, x)
                    };
                    if let Some(selection) = &mut model.selection {
                        selection.focus = TextPos { row: index, byte };
                    }
                }
                self.repaint_rows();
            }
        }
        Some(EventResponse::Consumed)
    }

    /// Wheel over the list: the sideways part scrolls the code, the rest
    /// goes on to the list.
    fn wheel(&mut self, event: &DomEvent, delta_x: f32, delta_y: f32) -> Option<EventResponse> {
        if self.touch_menu && matches!(self.drag, Some(Drag::Select(_))) {
            // A finger dragging the selection of a long press: the host's
            // one-finger scroll must not take the gesture over.
            return Some(EventResponse::Ignored);
        }
        let vp = self.list()?.viewport();
        if !vp.contains_point(event.client_x, event.client_y) || self.max_scroll_x() <= 0.0 {
            return None;
        }
        let dx = if delta_x.is_finite() { delta_x } else { 0.0 };
        let dy = if delta_y.is_finite() { delta_y } else { 0.0 };
        let shift = event.modifiers.shift;
        if !shift && dx == 0.0 {
            return None;
        }
        // Shift+wheel moves forward along the lines; a horizontal delta is
        // physical (mirrored in RTL), as with a trackpad.
        let forward = if shift { -dy } else { 0.0 };
        let moved = self.scroll_x_by(forward - dx * self.direction());
        if !shift && dy != 0.0 {
            let mut rest = event.clone();
            rest.kind = DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: dy,
            };
            let list_id = self.list_id;
            let rect = vp;
            let response = self.list_mut().map_or(EventResponse::Ignored, |l| {
                l.dispatch_event_to_target(list_id, &rest, rect)
            });
            if response != EventResponse::Ignored {
                return Some(response);
            }
        }
        Some(if moved {
            EventResponse::Consumed
        } else {
            EventResponse::Ignored
        })
    }

    /// Shift+arrows, Home, End and the pages move the caret (the selection's
    /// focus) and extend the selection from its anchor. Without a selection
    /// the caret starts at the focused line. Code reads left to right, so
    /// Left and Right are logical (previous and next character) in RTL too.
    fn extend_by_key(&mut self, key: KeyCode) -> bool {
        let focused = self.focused_row();
        let (page, vp) = match self.list() {
            Some(list) => {
                let Ok(model) = self.model.try_borrow() else {
                    return false;
                };
                let row = model.row_height();
                (
                    (list.viewport().height / row.max(1.0)).max(1.0) as isize,
                    list.viewport(),
                )
            }
            None => return false,
        };
        let focus = {
            let Ok(mut model) = self.model.try_borrow_mut() else {
                return false;
            };
            let pane = match (model.mode, model.selection) {
                (DiffMode::Inline, _) => Pane::Inline,
                (DiffMode::SideBySide, Some(s)) if s.pane != Pane::Inline => s.pane,
                (DiffMode::SideBySide, _) => Pane::New,
            };
            let (anchor, mut pos) = match model.selection.filter(|s| s.pane == pane) {
                Some(s) => (s.anchor, s.focus),
                None => {
                    let Some(row) = model
                        .step_row(focused, 0, pane)
                        .or_else(|| model.step_row(focused, 1, pane))
                    else {
                        return false;
                    };
                    let at = TextPos { row, byte: 0 };
                    (at, at)
                }
            };
            let len_of = |m: &Model, row: usize| {
                m.line_of(row, pane)
                    .and_then(|i| m.line(i))
                    .map_or(0, |l| l.text.len())
            };
            if model.line_of(pos.row, pane).is_none() {
                // The caret sat on a fold or a title (Ctrl+A): onto a line.
                pos.row = model.step_row(pos.row, 0, pane).unwrap_or(pos.row);
            }
            pos.byte = pos.byte.min(len_of(&model, pos.row));
            let text = model
                .line_of(pos.row, pane)
                .and_then(|i| model.line(i))
                .map(|l| l.text.clone())
                .unwrap_or_default();
            match key {
                KeyCode::ArrowLeft => match text.get(..pos.byte).and_then(|head| {
                    iron_engine_core::text::grapheme_clusters(head)
                        .last()
                        .map(|g| pos.byte - g.len())
                }) {
                    Some(byte) => pos.byte = byte,
                    None => {
                        if let Some(row) = model.step_row(pos.row, -1, pane) {
                            pos = TextPos {
                                row,
                                byte: len_of(&model, row),
                            };
                        }
                    }
                },
                KeyCode::ArrowRight => match text.get(pos.byte..).and_then(|tail| {
                    iron_engine_core::text::grapheme_clusters(tail)
                        .first()
                        .map(|g| pos.byte + g.len())
                }) {
                    Some(byte) => pos.byte = byte,
                    None => {
                        if let Some(row) = model.step_row(pos.row, 1, pane) {
                            pos = TextPos { row, byte: 0 };
                        }
                    }
                },
                KeyCode::Home => pos.byte = 0,
                KeyCode::End => pos.byte = text.len(),
                _ => {
                    let delta = match key {
                        KeyCode::ArrowUp => -1,
                        KeyCode::ArrowDown => 1,
                        KeyCode::PageUp => -page,
                        _ => page,
                    };
                    if let Some(row) = model.step_row(pos.row, delta, pane) {
                        pos = TextPos {
                            row,
                            byte: pos.byte.min(len_of(&model, row)),
                        };
                    }
                }
            }
            model.selection = Some(Selection {
                pane,
                anchor,
                focus: pos,
            });
            (pane, pos)
        };
        if let Some(list) = self.list_mut() {
            list.focus_item(focus.1.row);
        }
        self.reveal_caret(focus.0, focus.1, vp);
        self.repaint_rows();
        true
    }

    /// Scrolls the code sideways so the caret at `pos` is in view.
    fn reveal_caret(&mut self, pane: Pane, pos: TextPos, vp: LayoutRect) {
        let (x, area, margin) = {
            let Ok(model) = self.model.try_borrow() else {
                return;
            };
            let Some(line) = model.line_of(pos.row, pane).and_then(|i| model.line(i)) else {
                return;
            };
            let Some(column) = model
                .panes(vp)
                .into_iter()
                .find(|(p, _)| *p == pane)
                .map(|(_, c)| c)
            else {
                return;
            };
            let layout = TextLayout::shape(&line.text, model.font_size());
            let index = layout
                .grapheme_boundaries()
                .partition_point(|b| *b < pos.byte);
            let caret = layout.caret(index, CaretAffinity::default()).x;
            (
                model.code_x(column, model.mode, layout.width) + caret,
                model.text_area(column, model.mode),
                model.diff().padding,
            )
        };
        let dir = self.direction();
        if x < area.x + margin {
            self.scroll_x_by(-(area.x + margin - x) * dir);
        } else if x > area.x + area.width - margin {
            self.scroll_x_by((x - area.x - area.width + margin) * dir);
        }
    }

    /// Keys of the focused list handled by the view itself.
    fn own_key(&mut self, key: KeyCode, ctrl: bool, shift: bool) -> Option<EventResponse> {
        match key {
            KeyCode::F7 => {
                self.jump(!shift);
                Some(EventResponse::Consumed)
            }
            KeyCode::C if ctrl => self.copy_selection().then_some(EventResponse::Consumed),
            KeyCode::A if ctrl => {
                self.select_all();
                Some(EventResponse::Consumed)
            }
            KeyCode::Escape if self.selected_text().is_some() => {
                self.clear_selection();
                Some(EventResponse::Consumed)
            }
            KeyCode::ArrowLeft
            | KeyCode::ArrowRight
            | KeyCode::ArrowUp
            | KeyCode::ArrowDown
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::PageUp
            | KeyCode::PageDown
                if shift && !ctrl =>
            {
                Some(if self.extend_by_key(key) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                })
            }
            KeyCode::ArrowLeft | KeyCode::ArrowRight if !ctrl && self.max_scroll_x() > 0.0 => {
                // Physical arrows: mirrored in RTL.
                let right = (key == KeyCode::ArrowRight) == (self.direction() > 0.0);
                let moved = self.model.try_borrow_mut().is_ok_and(|mut m| {
                    m.hscroll.handle_key(if right {
                        KeyCode::ArrowRight
                    } else {
                        KeyCode::ArrowLeft
                    })
                });
                if moved {
                    self.repaint_rows();
                }
                Some(if moved {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                })
            }
            _ => None,
        }
    }

    /// Events of the view and its list that the view handles before the list.
    pub(super) fn own_event(&mut self, event: &DomEvent) -> Option<EventResponse> {
        match event.kind {
            DomEventKind::KeyDown {
                key_code, shift, ..
            } if key_code == VK_APPS
                || (shift && KeyCode::from_vk(key_code) == Some(KeyCode::F10)) =>
            {
                self.context_key()
            }
            DomEventKind::PointerDown { button: 2, .. } => {
                self.context_click(event.client_x, event.client_y)
            }
            DomEventKind::KeyDown {
                key_code,
                shift,
                ctrl,
                ..
            } => self.own_key(KeyCode::from_vk(key_code)?, ctrl, shift),
            DomEventKind::Wheel { delta_x, delta_y } => self.wheel(event, delta_x, delta_y),
            DomEventKind::PointerDown { button: 0, .. } => {
                self.pointer_down(event.client_x, event.client_y, event.modifiers.shift)
            }
            DomEventKind::PointerMove { .. } => self.pointer_move(event.client_x, event.client_y),
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel => {
                let up = matches!(event.kind, DomEventKind::PointerUp { .. });
                self.long_press.cancel();
                let menu = std::mem::take(&mut self.touch_menu);
                let was = self.drag.take()?;
                Some(match was {
                    Drag::TouchPending { .. } => {
                        // A tap: the caret goes there (the click follows).
                        self.clear_selection();
                        EventResponse::Handled
                    }
                    Drag::Select(_) if menu && up => {
                        // The end of a long press: the menu for the selection.
                        self.open_menu_at(event.client_x, event.client_y, false);
                        self.menu_click_guard = true;
                        EventResponse::Consumed
                    }
                    Drag::Select(_) => EventResponse::Handled,
                    _ => EventResponse::Consumed,
                })
            }
            DomEventKind::Click if iron_engine_core::js::events::pointer_is_touch() => {
                let index = self.fold_near(event.client_x, event.client_y)?;
                self.commands
                    .try_borrow_mut()
                    .ok()?
                    .push(Command::Activate(index));
                Some(EventResponse::Consumed)
            }
            _ => None,
        }
    }
}
