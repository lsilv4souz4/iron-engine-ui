//! Pointer, wheel and event routing of the mega menu.

use super::model::MegaGeometry;
use super::*;

impl Md3MegaMenu {
    pub(super) fn geometry(&self, bar: LayoutRect, viewport: LayoutRect) -> Option<MegaGeometry> {
        let open = self.open?;
        let category = self.categories.get(open)?;
        let title = self.title_rects(bar).get(open).copied()?;
        let mm = self.mm();
        let heading = self.metrics.type_style(TypeRole::TitleSmall);
        let head_h = heading.line_height + 16.0;
        let sizes: Vec<(f32, f32)> = category
            .columns
            .iter()
            .map(|c| {
                let (w, h) = level_size(&c.items, &mm);
                (w.max(styled_text_width(&c.title, &heading) + 24.0), h)
            })
            .collect();
        let width = sizes.iter().map(|s| s.0).sum::<f32>()
            + self.metrics.components().menu_bar.column_gap
                * (sizes.len().saturating_sub(1)) as f32
            + self.metrics.components().menu_bar.column_gap * 2.0;
        let height = head_h
            + sizes.iter().map(|s| s.1).fold(0.0, f32::max)
            + self.metrics.components().menu_bar.column_gap;
        let panel = Anchored::MENU
            .resolve(title, (width, height), viewport, self.rtl)
            .rect;
        // A panel taller than the viewport scrolls its columns.
        let top = panel.y - self.scroll.clamp(0.0, (height - panel.height).max(0.0));
        let mut x = panel.x + self.metrics.components().menu_bar.column_gap;
        let columns = sizes
            .iter()
            .map(|(w, h)| {
                let head = LayoutRect::new(
                    x,
                    top + self.metrics.components().menu_bar.column_gap * 0.5,
                    *w,
                    head_h,
                );
                let list = LayoutRect::new(x, top + head_h, *w, *h);
                x += w + self.metrics.components().menu_bar.column_gap;
                (head, list)
            })
            .collect();
        Some(MegaGeometry {
            panel,
            columns,
            height,
        })
    }

    pub(super) fn open_at(&mut self, index: usize, highlight: Highlight) {
        if !self.enabled(index) {
            return;
        }
        self.focus = index;
        if self.open != Some(index) {
            self.scroll = 0.0;
        }
        self.open = Some(index);
        self.typeahead.clear();
        self.cursor = match highlight {
            Highlight::None => None,
            Highlight::First => (0..self.columns()).find_map(|c| {
                self.column_items(c)
                    .iter()
                    .position(focusable)
                    .map(|i| (c, i))
            }),
            Highlight::Last => (0..self.columns()).find_map(|c| {
                self.column_items(c)
                    .iter()
                    .rposition(focusable)
                    .map(|i| (c, i))
            }),
        };
    }

    pub(super) fn close(&mut self) {
        self.open = None;
        self.cursor = None;
        self.scroll = 0.0;
    }

    /// Natural height of the open panel's content minus the visible one.
    pub(super) fn max_scroll(&self, g: &MegaGeometry) -> f32 {
        (g.height - g.panel.height).max(0.0)
    }

    /// Wheel over the panel scrolls it; `true` when the offset changed.
    pub(super) fn wheel(&mut self, bar: LayoutRect, x: f32, y: f32, delta_y: f32) -> Option<bool> {
        let g = self.geometry(bar, self.viewport.get())?;
        if !g.panel.contains_point(x, y) || !delta_y.is_finite() {
            return None;
        }
        let max = self.max_scroll(&g);
        let next = (self.scroll - delta_y).clamp(0.0, max);
        let changed = next != self.scroll;
        self.scroll = next;
        Some(changed)
    }

    /// Scrolls the panel so the keyboard cursor is visible.
    pub(super) fn reveal_cursor(&mut self, bar: LayoutRect) -> bool {
        let (Some((c, i)), Some(g)) = (self.cursor, self.geometry(bar, self.viewport.get())) else {
            return false;
        };
        let mm = self.mm();
        let Some(r) = g
            .columns
            .get(c)
            .and_then(|(_, list)| item_rects(self.column_items(c), *list, &mm).get(i).copied())
        else {
            return false;
        };
        let max = self.max_scroll(&g);
        let mut next = self.scroll.clamp(0.0, max);
        if r.y < g.panel.y {
            next -= g.panel.y - r.y;
        } else if r.y + r.height > g.panel.y + g.panel.height {
            next += r.y + r.height - (g.panel.y + g.panel.height);
        }
        let next = next.clamp(0.0, max);
        let changed = next != self.scroll;
        self.scroll = next;
        changed
    }

    pub(super) fn activate(&mut self, column: usize, index: usize) -> EventResponse {
        let Some(open) = self.open else {
            return EventResponse::Ignored;
        };
        let Some(items) = self
            .categories
            .get_mut(open)
            .and_then(|c| c.columns.get_mut(column))
            .map(|c| &mut c.items)
        else {
            return EventResponse::Ignored;
        };
        if !items.get(index).is_some_and(focusable) {
            return EventResponse::Consumed;
        }
        let Some(id) = toggle(items, index) else {
            return EventResponse::Ignored;
        };
        self.close();
        self.last_action = Some(id.clone());
        if let Some(cb) = &self.on_action {
            cb(&id);
        }
        EventResponse::Consumed
    }

    pub(super) fn hit_item(
        &self,
        geometry: &MegaGeometry,
        x: f32,
        y: f32,
    ) -> Option<(usize, usize)> {
        let mm = self.mm();
        geometry
            .columns
            .iter()
            .enumerate()
            .find(|(_, (_, list))| list.contains_point(x, y) && geometry.panel.contains_point(x, y))
            .and_then(|(c, (_, list))| {
                let items = self.column_items(c);
                item_rects(items, *list, &mm)
                    .iter()
                    .position(|r| r.contains_point(x, y))
                    .filter(|&i| items.get(i).is_some_and(|it| !it.is_separator()))
                    .map(|i| (c, i))
            })
    }

    pub(super) fn pointer(&mut self, event: &DomEvent, bar: LayoutRect) -> EventResponse {
        let (x, y) = (event.client_x, event.client_y);
        let title = self
            .title_rects(bar)
            .iter()
            .position(|r| r.contains_point(x, y));
        let geometry = self.geometry(bar, self.viewport.get());
        let in_panel = geometry
            .as_ref()
            .is_some_and(|g| g.panel.contains_point(x, y));
        match event.kind {
            DomEventKind::PointerMove { .. } => {
                let mut changed = std::mem::replace(&mut self.hovered_title, title) != title;
                if let (Some(t), Some(open)) = (title, self.open) {
                    if t != open && self.enabled(t) {
                        self.open_at(t, Highlight::None);
                        changed = true;
                    }
                } else if let Some(g) = &geometry {
                    let hit = self
                        .hit_item(g, x, y)
                        .filter(|&(c, i)| self.column_items(c).get(i).is_some_and(focusable));
                    if hit.is_some() && hit != self.cursor {
                        self.cursor = hit;
                        changed = true;
                    }
                }
                if changed {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered_title.take().is_some() {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } => {
                let inside = title.is_some() || in_panel;
                if !inside && self.open.is_some() {
                    self.close();
                }
                if inside || bar.contains_point(x, y) {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::Click => {
                if let Some(t) = title {
                    if self.open == Some(t) {
                        self.close();
                    } else {
                        self.open_at(t, Highlight::None);
                    }
                    return EventResponse::Consumed;
                }
                if self.open.is_none() {
                    return EventResponse::Ignored;
                }
                match geometry.as_ref().and_then(|g| self.hit_item(g, x, y)) {
                    Some((c, i)) => {
                        self.cursor = Some((c, i));
                        self.activate(c, i)
                    }
                    None if in_panel => EventResponse::Consumed,
                    None => {
                        self.close();
                        EventResponse::Consumed
                    }
                }
            }
            _ => EventResponse::Ignored,
        }
    }

    pub(super) fn route(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        let bar = if self.open.is_some() && self.bar_rect.get().width > 0.0 {
            self.bar_rect.get()
        } else {
            self.bar_rect.set(rect);
            rect
        };
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.close();
                EventResponse::Handled
            }
            DomEventKind::PointerCancel => {
                self.close();
                EventResponse::Handled
            }
            DomEventKind::AccessibilityItem { target, activate } => {
                if let Some(t) = self.title_ids.iter().position(|id| *id == target) {
                    self.focus = t;
                    if activate {
                        self.open_at(t, Highlight::First);
                    }
                    return EventResponse::Consumed;
                }
                let Some(key) = self.ids.key_of(target) else {
                    return EventResponse::Ignored;
                };
                let [category, column, index] = key.as_slice() else {
                    return EventResponse::Ignored;
                };
                if !self.enabled(*category) {
                    return EventResponse::Ignored;
                }
                self.focus = *category;
                self.open = Some(*category);
                self.cursor = Some((*column, *index));
                if activate {
                    self.activate(*column, *index)
                } else {
                    EventResponse::Consumed
                }
            }
            DomEventKind::KeyDown {
                key_code,
                ctrl,
                alt,
                ..
            } => {
                if ctrl {
                    return EventResponse::Ignored;
                }
                let Some(key) = KeyCode::from_vk(key_code) else {
                    return EventResponse::Ignored;
                };
                if self.open.is_some() {
                    self.panel_key(key)
                } else {
                    self.bar_key(key, alt)
                }
            }
            _ => self.pointer(event, bar),
        }
    }
}
