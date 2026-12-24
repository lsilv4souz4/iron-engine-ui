//! Geometry and pointer handling of the `Md3TreeView`.

use super::*;

impl Md3TreeView {
    /// The tree hit-tests against the box `update_layout_boxes`
    /// delivers. A container written by an app may hand its child the events
    /// without forwarding that call; the tree then had no box and ignored
    /// every click. With no box delivered, the rect of the event (the
    /// tree's own, by the contract of `handle_event`) stands in for it, and
    /// the wrapper is reported once as a fault.
    pub(super) fn adopt_event_rect(&mut self, rect: LayoutRect) {
        let delivered = self.bounds.width > 0.0 && self.bounds.height > 0.0;
        if (delivered && !self.boxes_missing) || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        if !self.boxes_missing {
            self.boxes_missing = true;
            iron_engine_runtime::observe::record_fault(
                "layout_boxes_not_delivered",
                format!(
                    "Md3TreeView {:?} got an event but never its layout box: its container \
                     does not forward `update_layout_boxes` (expose the child through \
                     `children_mut`, or forward the call). The rect of the event is used.",
                    self.id
                ),
            );
        }
        self.bounds = rect;
    }

    /// Rectangle of visible row `index` on screen (from the last layout;
    /// rows above or below the viewport get rectangles outside it).
    pub fn row_rect(&self, index: usize) -> LayoutRect {
        // The distance to the view is taken in `f64`.
        let from_top = self.list().map_or(0.0, |l| {
            (l.offset_of_precise(index) - l.scroll_offset()) as f32
        });
        LayoutRect::new(
            self.bounds.x,
            self.bounds.y + from_top,
            self.bounds.width,
            self.row_height,
        )
    }

    pub(super) fn hit(&self, x: f32, y: f32) -> Option<(usize, RowPart)> {
        if !self.bounds.contains_point(x, y) {
            return None;
        }
        let list = self.list()?;
        let index = list.index_at_precise(list.scroll_offset() + f64::from(y - self.bounds.y));
        let s = self.shared.borrow();
        let row = s.rows.get(index)?;
        let local = x - self.bounds.x - s.content_x(&row);
        let part = if row.branch && (0.0..s.glyph() + 4.0).contains(&local) {
            RowPart::Chevron
        } else if s.checkboxes && (s.glyph() + 4.0..2.0 * s.glyph() + 12.0).contains(&local) {
            RowPart::Checkbox
        } else {
            RowPart::Body
        };
        Some((index, part))
    }

    pub(super) fn click(&mut self, x: f32, y: f32) -> EventResponse {
        let Some((index, part)) = self.hit(x, y) else {
            return EventResponse::Ignored;
        };
        let Some(node) = self.visible_node(index) else {
            return EventResponse::Ignored;
        };
        if self.shared.borrow().provider.is_disabled(node) {
            return EventResponse::Consumed;
        }
        self.focus_row(index);
        match part {
            RowPart::Chevron => {
                let open = !self.is_expanded(node);
                self.expand(index, open);
            }
            RowPart::Checkbox => {
                self.toggle(index);
            }
            RowPart::Body => {
                let (checkboxes, selection) = {
                    let s = self.shared.borrow();
                    (s.checkboxes, s.selection)
                };
                if selection != TreeSelection::None {
                    self.select(index, selection);
                } else if checkboxes {
                    self.toggle(index);
                }
                if let Some(cb) = self.on_activate.clone() {
                    cb(node);
                }
            }
        }
        EventResponse::Consumed
    }

    // -------------------------------------------------- drag and drop

    /// Visible row under `y` and how far down it the pointer is (0..1).
    fn row_hit(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        if !self.bounds.contains_point(x, y) {
            return None;
        }
        let list = self.list()?;
        let index = list.index_at_precise(list.scroll_offset() + f64::from(y - self.bounds.y));
        if index >= self.visible_len() {
            return None;
        }
        let rect = self.row_rect(index);
        Some((index, ((y - rect.y) / rect.height.max(1.0)).clamp(0.0, 1.0)))
    }

    pub(super) fn drag_pointer(&mut self, event: &DomEvent) -> EventResponse {
        match event.kind {
            DomEventKind::PointerDown { x, y, button: 0 } if self.drop.is_some() => {
                let Some((index, RowPart::Body)) = self.hit(x, y) else {
                    return EventResponse::Ignored;
                };
                let Some(node) = self.visible_node(index) else {
                    return EventResponse::Ignored;
                };
                if self.shared.borrow().provider.is_disabled(node) {
                    return EventResponse::Ignored;
                }
                self.drag = Some(TreeDragState::new(node, x, y));
                EventResponse::Handled
            }
            DomEventKind::PointerMove { x, y } => {
                let Some(mut drag) = self.drag else {
                    return EventResponse::Ignored;
                };
                let active = drag.moved(self.id, &self.shared.borrow(), x, y, |x, y| {
                    self.row_hit(x, y)
                });
                self.drag = Some(drag);
                if active {
                    self.retained.mark(Dirty::PAINT);
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerUp { button: 0, .. } => {
                let Some(drag) = self.drag.take() else {
                    return EventResponse::Ignored;
                };
                if !drag.active {
                    return EventResponse::Ignored;
                }
                self.suppress_click = true;
                self.retained.mark(Dirty::PAINT);
                let drop = drag.drop(self.id);
                drag.released(self.id);
                if let Some(drop) = drop {
                    self.finish_drop(drop);
                }
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel if self.drag.is_some() => {
                self.abandon_drag();
                EventResponse::Handled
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
                if takes {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            // The move itself happens at the release, which follows.
            DomEventKind::DragEnter | DomEventKind::DragLeave | DomEventKind::Drop
                if self.drag.is_some_and(|d| d.active) =>
            {
                EventResponse::Handled
            }
            // The session ended (dropped elsewhere, or cancelled).
            DomEventKind::DragEnd { .. } if self.drag.is_some() => {
                self.drag = None;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            _ => EventResponse::Ignored,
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
        let (accepted, text) = {
            let mut s = self.shared.borrow_mut();
            let accepted = s.apply_drop(drop, reduced);
            (accepted, s.moved_text(drop, self.strings))
        };
        if accepted {
            self.after_structure_change();
            if let Some(index) = self.row_of(drop.node) {
                self.focus_row(index);
            }
            iron_engine_core::core::accessibility::announce(
                text,
                iron_engine_core::core::accessibility::AccessibleLive::Polite,
            );
        }
        if let Some(cb) = self.drop.clone() {
            cb(drop);
        }
    }

    /// Ctrl+arrow: moves the focused node among its siblings or levels.
    pub(super) fn keyboard_move(&mut self, key: KeyCode) -> EventResponse {
        let drop = {
            let s = self.shared.borrow();
            s.keyboard_drop(s.focus, key)
        };
        match drop {
            Some(drop) => {
                self.finish_drop(drop);
                EventResponse::Consumed
            }
            None if matches!(
                key,
                KeyCode::ArrowUp | KeyCode::ArrowDown | KeyCode::ArrowLeft | KeyCode::ArrowRight
            ) =>
            {
                EventResponse::Consumed
            }
            None => self.handle_key(key),
        }
    }

    /// One frame of an active drag: edge auto-scroll and auto-expand.
    pub(super) fn drag_tick(&mut self, dt: f32) -> bool {
        let Some(mut drag) = self.drag.filter(|d| d.active) else {
            return false;
        };
        let viewport = self.bounds;
        let mut delta = 0.0;
        let expand = drag.tick(&self.shared.borrow(), dt, viewport, |d| delta = d);
        if delta != 0.0 {
            if let Some(list) = self.list_mut() {
                list.scroll_by(delta);
            }
            let (x, y) = drag.pointer;
            drag.moved(self.id, &self.shared.borrow(), x, y, |x, y| {
                self.row_hit(x, y)
            });
        }
        self.drag = Some(drag);
        if let Some(node) = expand {
            if self.set_node_expanded(node, true) {
                self.after_nodes_changed(&[node]);
                self.notify_expand(&[(node, true)]);
            }
        }
        self.retained.mark(Dirty::PAINT);
        true
    }

    /// The dragged row's label, following the pointer.
    pub(super) fn paint_ghost_label(
        &self,
        rect: LayoutRect,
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
        let source = self.row_rect(index);
        let ghost = drag.ghost_rect(source);
        let style = s.metrics.type_style(TypeRole::BodyLarge);
        let x = ghost.x
            + s.content_x(s.rows.get(index).as_ref().unwrap_or(&FlatRow {
                id: drag.node,
                level: 1,
                pos: 1,
                size: 1,
                branch: false,
                loading: false,
            }));
        out.push(
            iron_controls::widget_kit::expressive_support::styled_label_command(
                &s.provider.label(drag.node),
                x,
                ghost,
                &style,
                theme.scheme().on_secondary_container,
                clip.intersect(rect),
            ),
        );
    }

    pub(super) fn sync_bind(&mut self) -> bool {
        match self.expanded_bind.as_ref().and_then(Bind::take) {
            Some(nodes) => {
                self.apply_expanded(&nodes);
                true
            }
            None => false,
        }
    }

    pub(super) fn owns(&self, target: WidgetId) -> bool {
        fn walk(w: &dyn Widget, target: WidgetId) -> bool {
            w.id() == target || w.children().iter().any(|c| walk(c.as_ref(), target))
        }
        target == self.id || self.list.iter().any(|c| walk(c.as_ref(), target))
    }
}
