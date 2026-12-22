//! Drag and drop of rows in the treegrid (the state machine lives
//! in `tree_view::drag`; here is the geometry and the wiring).

use super::*;

impl Md3TreeGrid {
    /// Lets the user drag a row onto another (before, inside or
    /// after it, by where it is dropped) or move the focused row with
    /// Ctrl+arrows. The provider's [`TreeProvider::move_node`] is asked
    /// first; when it accepts, the rows reload. `callback` runs after every
    /// drop, accepted or not.
    pub fn with_drag_drop(mut self, callback: impl Fn(TreeDrop) + 'static) -> Self {
        self.drop = Some(Rc::new(callback));
        self
    }

    /// Visible row under (`x`, `y`) and how far down it the pointer is.
    fn row_hit(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        let row = self.view_row_at(x, y)?;
        let rect = self.row_rect(row)?;
        Some((row, ((y - rect.y) / rect.height.max(1.0)).clamp(0.0, 1.0)))
    }

    /// Pointer events of a drag; `None` when the event is not one.
    pub(super) fn drag_pointer(&mut self, event: &DomEvent) -> Option<EventResponse> {
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } if self.drop.is_some() => {
                let row = self.view_row_at(x, y)?;
                let col = self.col_at(x)?;
                let node = {
                    let s = self.shared.borrow();
                    let flat = s.rows.get(row)?;
                    if s.provider.is_disabled(flat.id) {
                        return None;
                    }
                    // The chevron and the checkbox keep their own press.
                    let cell_x = self.col_rects.get(col).map_or(0.0, |r| r.x);
                    let local = x - cell_x - s.content_x(&flat);
                    let tree = col == self.tree_col();
                    let glyphs = tree
                        && ((flat.branch && (0.0..s.glyph() + 4.0).contains(&local))
                            || (s.checkboxes
                                && (s.glyph() + 4.0..2.0 * s.glyph() + 12.0).contains(&local)));
                    if glyphs {
                        return None;
                    }
                    flat.id
                };
                self.drag = Some(TreeDragState::new(node, x, y));
                Some(EventResponse::Handled)
            }
            DomEventKind::PointerMove { x, y } => {
                let mut drag = self.drag?;
                let active = drag.moved(self.id, &self.shared.borrow(), x, y, |x, y| {
                    self.row_hit(x, y)
                });
                self.drag = Some(drag);
                if active {
                    self.retained.mark(Dirty::PAINT);
                    Some(EventResponse::Consumed)
                } else {
                    None
                }
            }
            DomEventKind::PointerUp { button: 0, .. } => {
                let drag = self.drag.take()?;
                if !drag.active {
                    return None;
                }
                self.suppress_click = true;
                self.retained.mark(Dirty::PAINT);
                let drop = drag.drop(self.id);
                drag.released(self.id);
                if let Some(drop) = drop {
                    self.finish_drop(drop);
                }
                Some(EventResponse::Consumed)
            }
            DomEventKind::PointerCancel if self.drag.is_some() => {
                self.abandon_drag();
                Some(EventResponse::Handled)
            }
            // The session asks whether the node can land here.
            DomEventKind::DragOver => {
                let takes = self.drag.is_some_and(|drag| {
                    drag.asked(
                        self.id,
                        &self.shared.borrow(),
                        event.client_x,
                        event.client_y,
                        |x, y| self.row_hit(x, y),
                    )
                });
                Some(if takes {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                })
            }
            // The move itself happens at the release, which follows.
            DomEventKind::DragEnter | DomEventKind::DragLeave | DomEventKind::Drop
                if self.drag.is_some_and(|d| d.active) =>
            {
                Some(EventResponse::Handled)
            }
            // The session ended (dropped elsewhere, or cancelled).
            DomEventKind::DragEnd { .. } if self.drag.is_some() => {
                self.drag = None;
                self.retained.mark(Dirty::PAINT);
                Some(EventResponse::Handled)
            }
            _ => None,
        }
    }

    /// Gives up the press or the drag in progress.
    pub(super) fn abandon_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            drag.released(self.id);
            self.retained.mark(Dirty::PAINT);
        }
    }

    /// Applies `drop` (provider first, then the callback) and announces it.
    pub(super) fn finish_drop(&mut self, drop: TreeDrop) {
        let reduced = self.reduced;
        let strings = UiStrings::of(self.cols.borrow().locale);
        let (accepted, text) = {
            let mut s = self.shared.borrow_mut();
            let accepted = s.apply_drop(drop, reduced);
            (accepted, s.moved_text(drop, strings))
        };
        if accepted {
            self.after_structure_change();
            if let Some(index) = self.row_of(drop.node) {
                let col = self.focus_col;
                self.focus_at(Some(index), col);
            }
            announce(text, AccessibleLive::Polite);
        }
        if let Some(cb) = self.drop.clone() {
            cb(drop);
        }
    }

    /// Ctrl+arrow on a row: moves the focused node.
    pub(super) fn keyboard_move(&mut self, key: KeyCode) -> EventResponse {
        let drop = {
            let s = self.shared.borrow();
            s.keyboard_drop(s.focus, key)
        };
        if let Some(drop) = drop {
            self.finish_drop(drop);
        }
        EventResponse::Consumed
    }

    /// One frame of an active drag: edge auto-scroll and auto-expand.
    pub(super) fn drag_tick(&mut self, dt: f32) -> bool {
        let Some(mut drag) = self.drag.filter(|d| d.active) else {
            return false;
        };
        let Some(viewport) = self.body().map(VirtualList::viewport) else {
            return false;
        };
        let mut delta = 0.0;
        let expand = drag.tick(&self.shared.borrow(), dt, viewport, |d| delta = d);
        if delta != 0.0 {
            if let Some(list) = self.body_mut() {
                list.scroll_by(delta);
            }
            let (x, y) = drag.pointer;
            drag.moved(self.id, &self.shared.borrow(), x, y, |x, y| {
                self.row_hit(x, y)
            });
        }
        self.drag = Some(drag);
        if let Some(node) = expand {
            if let Some(index) = self.row_of(node) {
                self.expand(index, true);
            }
        }
        self.retained.mark(Dirty::PAINT);
        true
    }

    /// Overlay feedback of the drag (marks and ghost).
    pub(super) fn paint_drag(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let Some(drag) = &self.drag else {
            return;
        };
        let s = self.shared.borrow();
        let tree_x = self
            .col_rects
            .get(self.tree_col())
            .map_or(0.0, |r| r.x - self.header_rect.x);
        drag.paint(
            &s,
            |i| self.row_rect(i),
            |row| tree_x + s.content_x(row),
            clip,
            theme,
            out,
        );
    }

    /// The dragged row's label, following the pointer.
    pub(super) fn paint_ghost_label(
        &self,
        clip: LayoutRect,
        theme: &ThemeManager,
        out: &mut Vec<TextDrawCommand>,
    ) {
        let Some(drag) = self.drag.filter(|d| d.active) else {
            return;
        };
        let s = self.shared.borrow();
        let Some(index) = s.rows.position(drag.node) else {
            return;
        };
        let Some(source) = self.row_rect(index) else {
            return;
        };
        let ghost = drag.ghost_rect(source);
        let style = self.metrics.type_style(TypeRole::BodyLarge);
        let tree_x = self
            .col_rects
            .get(self.tree_col())
            .map_or(0.0, |r| r.x - self.header_rect.x);
        let x = ghost.x + tree_x + s.rows.get(index).map_or(0.0, |r| s.content_x(&r));
        out.push(styled_label_command(
            &s.provider.label(drag.node),
            x,
            ghost,
            &style,
            theme.scheme().on_secondary_container,
            clip,
        ));
    }
}
