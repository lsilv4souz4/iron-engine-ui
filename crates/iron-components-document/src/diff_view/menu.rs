//! `Md3DiffView` context menu: items, placement, routing and the right click
//! or Menu key that opens it.
//! Split out of `diff_view.rs`; every public item keeps its
//! `iron_components::widgets::diff_view` path.

use super::*;

impl Md3DiffView {
    fn menu_items(&self) -> Vec<Md3MenuItem> {
        let strings = self
            .model
            .try_borrow()
            .map_or(<&UiStrings>::default(), |m| m.strings);
        let copy =
            Md3MenuItem::new(MENU_COPY, strings.copy_action).with_leading_icon("content_copy");
        let copy = if self.selected_text().is_some() {
            copy
        } else {
            copy.disabled()
        };
        let select_all = Md3MenuItem::new(MENU_SELECT_ALL, strings.select_all_action)
            .with_leading_icon("select_all");
        vec![copy, select_all]
    }

    pub(super) fn open_menu_at(&mut self, x: f32, y: f32, keyboard: bool) {
        let (metrics, rtl) = self
            .model
            .try_borrow()
            .map_or((UiMetrics::default(), false), |m| (m.metrics, m.rtl));
        let items = self.menu_items();
        let menu = &mut self.menu;
        menu.set_items(items);
        menu.set_ui_metrics(metrics);
        menu.set_rtl(rtl);
        menu.show(x, y);
        if let Some(label) = self.model.try_borrow().ok().map(|m| m.strings.diff_label) {
            menu.set_label(Some(label.to_owned()));
        }
        self.menu_anchor = LayoutRect::new(x, y, 0.0, 0.0);
        let viewport = self.menu_viewport.get();
        if viewport.width > 0.0 && viewport.height > 0.0 {
            self.menu.place_in(self.menu_anchor, viewport);
        }
        if keyboard {
            self.menu.set_hovered_index(Some(0));
        }
        self.retained.mark(Dirty::PAINT);
    }

    fn run_menu_item(&mut self, id: &str) {
        self.menu.dismiss();
        if id == MENU_SELECT_ALL {
            self.select_all();
        }
        if id == MENU_COPY && self.copy_selection() {
            if let Ok(model) = self.model.try_borrow() {
                announce(model.strings.copied_notice, AccessibleLive::Polite);
            }
        }
        self.retained.mark(Dirty::PAINT);
    }

    /// While the menu is open it sees the view's events first.
    pub(super) fn route_menu(
        &mut self,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> Option<EventResponse> {
        if !self.menu.is_open() {
            return None;
        }
        if let DomEventKind::AccessibilityItem { target, activate } = event.kind {
            let index = *self.menu_ids.key_of(target)?.first()?;
            let id = self.menu.items().get(index)?.id.clone();
            if activate {
                self.run_menu_item(&id);
            } else {
                self.menu.set_hovered_index(Some(index));
            }
            return Some(EventResponse::Consumed);
        }
        match event.kind {
            // The release of the long press that opened the menu.
            DomEventKind::Click if std::mem::take(&mut self.menu_click_guard) => {
                return Some(EventResponse::Consumed);
            }
            // A new press: its click is a real choice.
            DomEventKind::PointerDown { .. } => self.menu_click_guard = false,
            _ => {}
        }
        let viewport = self.menu_viewport.get();
        if viewport.width > 0.0 && viewport.height > 0.0 {
            self.menu.place_in(self.menu_anchor, viewport);
        }
        let blur = matches!(event.kind, DomEventKind::Blur);
        let response = self.menu.handle_event(event, rect);
        if let Some(id) = self.menu.take_selected() {
            self.run_menu_item(&id);
            return Some(EventResponse::Consumed);
        }
        self.retained.mark(Dirty::PAINT);
        if blur {
            // The list loses its focus too.
            return None;
        }
        match event.kind {
            DomEventKind::KeyDown { .. } if response == EventResponse::Ignored => None,
            _ => Some(response),
        }
    }

    /// The menu placed for the last viewport seen (paint, hit test, nodes).
    pub(super) fn placed_menu(&self, viewport: LayoutRect) -> Md3ContextMenu {
        let mut menu = self.menu.clone();
        if viewport.width > 0.0 && viewport.height > 0.0 {
            menu.place_in(self.menu_anchor, viewport);
        }
        menu
    }

    /// The point is inside the current selection.
    fn in_selection(&self, x: f32, y: f32) -> bool {
        let Some(vp) = self.list().map(VirtualList::viewport) else {
            return false;
        };
        let Some((index, _)) = self.row_at(y) else {
            return false;
        };
        let Ok(model) = self.model.try_borrow() else {
            return false;
        };
        let Some(selection) = model.selection.filter(|s| !s.is_empty()) else {
            return false;
        };
        let Some(column) = model
            .panes(vp)
            .into_iter()
            .find(|(p, c)| *p == selection.pane && x >= c.x && x < c.x + c.width)
            .map(|(_, c)| c)
        else {
            return false;
        };
        let at = TextPos {
            row: index,
            byte: Self::byte_at(&model, index, selection.pane, column, x),
        };
        let (start, end) = selection.ordered();
        start <= at && at <= end
    }

    /// A right click on the list: the caret moves there unless the click is
    /// on the selection, then the menu opens.
    pub(super) fn context_click(&mut self, x: f32, y: f32) -> Option<EventResponse> {
        let vp = self.list()?.viewport();
        if !vp.contains_point(x, y) {
            return None;
        }
        if !self.in_selection(x, y) {
            self.clear_selection();
        }
        self.open_menu_at(x, y, false);
        Some(EventResponse::Consumed)
    }

    /// The Menu key or Shift+F10: the menu opens under the focused row.
    pub(super) fn context_key(&mut self) -> Option<EventResponse> {
        let list = self.list()?;
        let row = list
            .item_rect(list.focus_index())
            .intersect(list.viewport());
        let vp = list.viewport();
        let rtl = self.model.try_borrow().is_ok_and(|m| m.rtl);
        let x = if rtl { vp.x + vp.width } else { vp.x };
        let y = if row.height > 0.0 {
            row.y + row.height
        } else {
            vp.y
        };
        self.open_menu_at(x, y, true);
        Some(EventResponse::Consumed)
    }
}
