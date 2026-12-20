//! Focus order, keyboard focus reconciliation and focus indicator.

use super::focus_request::{FOCUS_CLEAR, FOCUS_HINT, FOCUS_NOW, FOCUS_PATH_REQUEST};
use super::*;

iron_thread_store::thread_store! {
    /// What [`focus_visible`] reports: the last manager's decision.
    static FOCUS_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// *focus-visible* for widgets that paint their own focus ring
/// ([`Widget::focus_ring`] returning `Own`) or a focus state layer.
///
/// The focused widget shows its ring only when this is `true`: the last input
/// came from the keyboard (any key, text included), the focus came back from
/// an overlay that was opened by the keyboard, or nothing was pressed yet. A
/// pointer press (mouse, pen or finger) turns it off until the next key; the
/// focus itself stays, so a clicked field keeps its caret and takes keys.
/// [`InteractionManager`] publishes it before dispatching and painting; a
/// widget reads it in `render` alongside its own focused flag. Text fields,
/// which show an active indicator rather than a ring, do not read it.
pub fn focus_visible() -> bool {
    FOCUS_VISIBLE.with(std::cell::Cell::get)
}

impl InteractionManager {
    /// Whether the focused widget shows its focus ring now (see
    /// [`focus_visible`]). The central indicator ([`Self::paint_focus_indicator`])
    /// and the widgets' own rings follow this.
    pub fn focus_visible(&self) -> bool {
        self.focus_visible
    }

    /// Sets *focus-visible* (hosts with their own input path, tests;
    /// the manager does it from the pointer and keyboard events it dispatches).
    pub fn set_focus_visible(&mut self, visible: bool) {
        self.focus_visible = visible;
        FOCUS_VISIBLE.with(|v| v.set(visible));
    }

    /// Publishes this manager's focus-visible to [`focus_visible`].
    /// The thread-wide value is the last manager's decision, and a manager
    /// changed it only when its own flag changed: a new manager (another
    /// window, a rebuilt one) whose flag matched kept a stale value from the
    /// previous one, and its focused widget painted no ring. So every
    /// dispatch and the indicator's paint publish it first.
    pub(super) fn publish_focus_visible(&self) {
        FOCUS_VISIBLE.with(|v| v.set(self.focus_visible));
    }

    /// The ring comes back if it was showing when the focus left (an overlay
    /// opened by the keyboard closed by a click) or the last input was a key.
    pub(super) fn restore_focus_visible(&mut self, was_visible: bool) {
        if was_visible && !self.focus_visible {
            self.set_focus_visible(true);
        }
    }

    /// Focus-visible changed with no event reaching `id` (a key it ignores,
    /// a press elsewhere): a widget that paints its own ring or focus layer
    /// is marked for repaint, so retained paint does not keep the old one.
    pub(super) fn repaint_focus(root: &dyn Widget, id: Option<WidgetId>) {
        if let Some(flags) = id
            .and_then(|id| crate::core::widget::find_widget(root, id))
            .and_then(|widget| widget.dirty_flags())
        {
            flags.mark(crate::core::dirty::Dirty::PAINT);
        }
    }
}

impl InteractionManager {
    /// Keyboard traversal uses the same clipped targets as pointer input. Fully
    /// covered targets are excluded; partially exposed targets remain reachable.
    pub fn focus_order(boxes: &[WidgetHitBox]) -> Vec<WidgetId> {
        Self::focus_order_for(boxes, None)
    }

    fn focus_order_for(boxes: &[WidgetHitBox], target: Option<WidgetId>) -> Vec<WidgetId> {
        Self::visible_order(boxes, target, true)
    }

    /// Unoccluded targets in paint order, focusable or not. Semantic
    /// items owned by non-focusable chrome (MDI title buttons) validate here.
    pub fn visible_targets(boxes: &[WidgetHitBox]) -> Vec<WidgetId> {
        Self::visible_order(boxes, None, false)
    }

    fn visible_order(
        boxes: &[WidgetHitBox],
        target: Option<WidgetId>,
        focusable_only: bool,
    ) -> Vec<WidgetId> {
        if boxes.iter().all(|h| h.geometry.is_none()) {
            return Self::visible_order_rects(boxes, target, focusable_only, true);
        }
        // Compute each convex clip once instead of rebuilding it for every
        // candidate/occluder pair in a transformed form.
        let polygons: Vec<_> = boxes.iter().map(WidgetHitBox::visible_polygon).collect();
        let mut order = Vec::new();
        let mut pushed = std::collections::HashSet::new();
        for (index, hit) in boxes.iter().enumerate().filter(|(_, h)| {
            (h.is_focusable || !focusable_only) && target.is_none_or(|id| id == h.id)
        }) {
            if pushed.contains(&hit.id) {
                continue;
            }
            let Some(own) = polygons.get(index) else {
                continue;
            };
            let mut visible = vec![own.clone()];
            for (cover_index, _) in boxes
                .iter()
                .enumerate()
                .filter(|(i, c)| (c.z_layer, *i) > (hit.z_layer, index) && c.id != hit.id)
            {
                let Some(cover) = polygons.get(cover_index) else {
                    continue;
                };
                if cover.is_empty() {
                    continue;
                }
                visible = visible
                    .into_iter()
                    .flat_map(|p| crate::scene::transform::subtract_polygon(&p, cover))
                    .collect();
                if visible.is_empty() {
                    break;
                }
            }
            if visible.iter().any(|r| !r.is_empty()) {
                pushed.insert(hit.id);
                order.push(hit.id);
            }
        }
        order
    }

    /// [`visible_order`](Self::visible_order) for boxes without a transform.
    ///
    /// Each candidate is cut by every box above it that overlaps it. The plain
    /// scan compares it with every other box, so a form of N focusable
    /// controls costs N squared comparisons (6 ms at 3,000, 28 ms at 6,000 per
    /// Tab key). With `grid`, the covers are indexed by the cells of a uniform
    /// grid and a candidate only meets the covers that share a cell with it, in
    /// the same ascending order as the plain scan, so the cuts, and the result,
    /// are the same. Small sets, and a single `target`, use the plain scan.
    fn visible_order_rects(
        boxes: &[WidgetHitBox],
        target: Option<WidgetId>,
        focusable_only: bool,
        grid: bool,
    ) -> Vec<WidgetId> {
        let covers: Vec<LayoutRect> = boxes.iter().map(|b| b.rect.intersect(b.clip)).collect();
        let wanted = |h: &WidgetHitBox| {
            (h.is_focusable || !focusable_only) && target.is_none_or(|id| id == h.id)
        };
        let index = (grid
            && target.is_none()
            && boxes.len() >= COVER_GRID_MIN_BOXES
            && boxes.iter().filter(|h| wanted(h)).count() >= COVER_GRID_MIN_BOXES / 3)
            .then(|| CoverGrid::new(&covers))
            .flatten();
        let mut order = Vec::new();
        let mut pushed = std::collections::HashSet::new();
        let mut near = Vec::new();
        let mut full: Vec<u32> = Vec::new();
        for (index_of_hit, hit) in boxes.iter().enumerate().filter(|(_, h)| wanted(h)) {
            if pushed.contains(&hit.id) {
                continue;
            }
            let Some(&own) = covers.get(index_of_hit) else {
                continue;
            };
            let mut visible = vec![own];
            let use_near = index.as_ref().is_some_and(|g| g.near(hit.rect, &mut near));
            if !use_near && full.len() != boxes.len() {
                full = (0..boxes.len() as u32).collect();
            }
            let candidates: &[u32] = if use_near { &near } else { &full };
            for &i in candidates {
                let i = i as usize;
                let (Some(c), Some(&cover)) = (boxes.get(i), covers.get(i)) else {
                    continue;
                };
                if (c.z_layer, i) <= (hit.z_layer, index_of_hit) || c.id == hit.id {
                    continue;
                }
                if cover.is_empty() || hit.rect.intersect(cover).is_empty() {
                    continue;
                }
                visible = visible
                    .into_iter()
                    .flat_map(|r| r.subtract(cover))
                    .collect();
                if visible.is_empty() {
                    break;
                }
            }
            if visible.iter().any(|r| !r.is_empty()) {
                pushed.insert(hit.id);
                order.push(hit.id);
            }
        }
        order
    }

    /// Widgets Tab / Shift+Tab visit, in order (scroll containers included,
    /// restricted to the active focus scope).
    pub(super) fn tab_order(
        root: &dyn Widget,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
        scope: Option<&KeyboardFocusScope>,
    ) -> Vec<WidgetId> {
        let mut scroll = Vec::new();
        root.collect_scroll_focus_candidates(boxes, box_map, &mut scroll);
        // Set membership instead of linear `contains` per hit.
        let eligible: std::collections::HashSet<WidgetId> =
            Self::focus_order(boxes).into_iter().chain(scroll).collect();
        let mut seen = std::collections::HashSet::new();
        let mut order = Vec::new();
        for hit in boxes
            .iter()
            .filter(|hit| hit.is_focusable && eligible.contains(&hit.id))
        {
            if seen.insert(hit.id) {
                order.push(hit.id);
            }
        }
        if let Some(scope) = scope {
            order.retain(|id| scope.members.contains(id));
        }
        order
    }

    /// Whether Tab (`.0`) and Shift+Tab (`.1`) would move keyboard focus to a
    /// widget other than `focused`. A host that owns a hidden text input uses
    /// it to let the key leave the page when the engine has nowhere to go
    /// (WCAG 2.1.2, no keyboard trap).
    pub fn tab_targets(
        root: &dyn Widget,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
        focused: Option<WidgetId>,
    ) -> (bool, bool) {
        let scope = root.keyboard_focus_scope();
        let order = Self::tab_order(root, boxes, box_map, scope.as_ref());
        let other = order.iter().any(|id| Some(*id) != focused);
        // Traversal wraps around, so a target exists in both directions
        // exactly when another focusable widget does.
        (other, other)
    }

    /// Applies the [`request_focus`] made while handling the key.
    pub(super) fn apply_focus_request(
        &mut self,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) {
        if FOCUS_CLEAR.with(|c| c.replace(false)) {
            self.set_keyboard_focus(None, root, box_map);
            return;
        }
        let Some(target) = take_focus_request() else {
            return;
        };
        if Self::focus_order_for(boxes, Some(target)).is_empty()
            || root
                .keyboard_focus_scope()
                .is_some_and(|scope| !scope.members.contains(&target))
        {
            return;
        }
        self.set_keyboard_focus(Some(target), root, box_map);
        if root.request_keyboard_reveal(target) {
            self.pending_reveal = Some(target);
        }
    }

    /// Blur a control that became minimized, disabled, unmounted or fully covered.
    pub fn reconcile_keyboard_focus(
        &mut self,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        let before = self.focused_widget;
        let mut changed = self.reconcile_focus(root, boxes, box_map, true);
        self.note_focus_lost_on_rebuild(before, root.as_ref(), box_map);
        self.note_focused_subtree_rebuilt(before, root.as_ref(), box_map);
        if let Some(index) = FOCUS_PATH_REQUEST.with(|r| r.take()) {
            let order = Self::focus_order(boxes);
            if let Some(&target) = order.get(index) {
                self.set_keyboard_focus(Some(target), root, box_map);
                changed = true;
            } else if order.is_empty() {
                // Nothing laid out yet: keep the request for the next layout.
                FOCUS_PATH_REQUEST.with(|r| r.set(Some(index)));
            }
        }
        changed |= self.reconcile_deferred_focus(root, boxes, box_map);
        changed |= self.apply_text_commit(root, boxes, box_map);
        FOCUS_HINT.with(|f| f.set(self.focused_widget));
        changed
    }

    /// Types the pending [`request_text_commit`] into its target:
    /// focus first (the target, or its first focusable descendant, such as
    /// the input inside a field), then a `TextInput` event, the same event an
    /// input method commit delivers. Returns whether focus moved.
    ///
    /// [`request_text_commit`]: super::request_text_commit
    fn apply_text_commit(
        &mut self,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        let Some(super::focus_request::TextCommit {
            target,
            mut text,
            separate,
            group,
        }) = super::focus_request::take_text_commit()
        else {
            return false;
        };
        let order = Self::focus_order(boxes);
        let editor = if order.contains(&target) {
            Some(target)
        } else {
            crate::core::widget::find_widget(root.as_ref(), target)
                .and_then(|widget| first_focusable_in(widget, &order))
        };
        let Some(editor) = editor else {
            return false;
        };
        if root
            .keyboard_focus_scope()
            .is_some_and(|scope| !scope.members.contains(&editor))
        {
            return false;
        }
        let moved = self.focused_widget != Some(editor);
        if moved {
            self.set_keyboard_focus(Some(editor), root, box_map);
        }
        let rect = box_map.get(&editor).copied().unwrap_or_default();
        if separate
            && !text.starts_with(char::is_whitespace)
            && crate::core::widget::find_widget(root.as_ref(), editor)
                .and_then(|widget| widget.accessibility_node(rect))
                .and_then(|node| node.text)
                .is_some_and(|value| word_before_caret(&value))
        {
            text.insert(0, ' ');
        }
        let event = DomEvent::new(crate::js::events::DomEventKind::TextInput(text));
        // The editor's edit joins the commit's undo group.
        let previous = crate::text::edit::set_input_undo_group(group);
        let _ = Self::dispatch_to_widget(root, editor, &event, rect);
        crate::text::edit::set_input_undo_group(previous);
        moved
    }

    /// Position of the focused widget in [`focus_order`](Self::focus_order)
    /// (hot reload's stable focus path: widget ids change across a restart,
    /// the position in the focus order of the same screen does not).
    pub fn focus_path(&self, boxes: &[WidgetHitBox]) -> Option<usize> {
        let focused = self.focused_widget?;
        Self::focus_order(boxes)
            .iter()
            .position(|id| *id == focused)
    }

    fn reconcile_deferred_focus(
        &mut self,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) -> bool {
        let changed = false;
        // A focus request waiting for this layout.
        // Only this window's request: another window's layout (the main
        // window animating) neither takes nor counts it.
        let Some(target) =
            super::focus_request::take_deferred_focus_request_for(root.id(), |target| {
                box_map.contains_key(&target)
            })
        else {
            return changed;
        };
        if self.focused_widget == Some(target) {
            // The request came back to the widget the focus left by
            // request and a press already put the focus there (a popover's
            // dismiss area carries its anchor's id): the ring it had returns.
            if let Some(origin) = self.program_focus_origin.take_if(|o| o.from == target) {
                self.restore_focus_visible(origin.visible);
                Self::repaint_focus(root.as_ref(), Some(target));
                return true;
            }
            return changed;
        }
        // A target not focusable yet (the content of a sheet still opening)
        // keeps the request for the next layouts instead of losing it; one
        // that left the tree (its sheet closed) loses it after a few.
        if Self::focus_order_for(boxes, Some(target)).is_empty()
            || root
                .keyboard_focus_scope()
                .is_some_and(|scope| !scope.members.contains(&target))
        {
            super::focus_request::keep_deferred_focus_request(
                target,
                box_map.contains_key(&target),
            );
            return changed;
        }
        // Focus going back to the widget it left by request (the
        // trigger of an overlay that closed) brings back the ring it had; focus
        // leaving a widget by request (into the overlay) remembers it.
        match self.program_focus_origin.take_if(|o| o.from == target) {
            Some(origin) => self.restore_focus_visible(origin.visible),
            None => {
                if let Some(previous) = self.focused_widget.filter(|id| *id != target) {
                    self.program_focus_origin = Some(super::FocusOrigin {
                        from: previous,
                        now: target,
                        visible: self.focus_visible,
                    });
                }
            }
        }
        self.set_keyboard_focus(Some(target), root, box_map);
        true
    }

    fn reconcile_focus(
        &mut self,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
        after_layout: bool,
    ) -> bool {
        let scope = root.keyboard_focus_scope();
        self.reconcile_focus_in(root, boxes, box_map, after_layout, scope.as_ref())
    }

    /// `reconcile_focus` with the root's focus scope already computed: the
    /// scope walk visits the whole tree.
    pub(super) fn reconcile_focus_in(
        &mut self,
        root: &mut Box<dyn Widget>,
        boxes: &[WidgetHitBox],
        box_map: &HashMap<WidgetId, LayoutRect>,
        after_layout: bool,
        scope: Option<&KeyboardFocusScope>,
    ) -> bool {
        let revealing = self.pending_reveal;
        if after_layout {
            self.pending_reveal = None;
        }
        if scope.as_ref().map(|s| s.owner) != self.focus_scopes.last().map(|(id, _, _)| *id) {
            // A scope closing gives back the focus indication the
            // widget had when the scope opened (opened by the keyboard, the
            // ring comes back even when a click closed it).
            let (candidate, was_visible) = if let Some(scope) = &scope {
                if let Some(pos) = self
                    .focus_scopes
                    .iter()
                    .position(|(id, _, _)| *id == scope.owner)
                {
                    let (candidate, visible) = self
                        .focus_scopes
                        .last()
                        .map_or((None, false), |(_, prior, visible)| (*prior, *visible));
                    self.focus_scopes.truncate(pos + 1);
                    (candidate, visible)
                } else {
                    self.focus_scopes
                        .push((scope.owner, self.focused_widget, self.focus_visible));
                    (None, false)
                }
            } else {
                let (prior, visible) = self
                    .focus_scopes
                    .first()
                    .map_or((None, false), |(_, prior, visible)| (*prior, *visible));
                self.focus_scopes.clear();
                (prior, visible)
            };
            if candidate.is_some() {
                self.restore_focus_visible(was_visible);
            }
            let mut eligible = Self::focus_order(boxes);
            if let Some(scope) = &scope {
                eligible.retain(|id| scope.members.contains(id));
            }
            let next = candidate
                .filter(|id| eligible.contains(id))
                .or_else(|| scope.as_ref().and_then(|_| eligible.first().copied()));
            if candidate.is_some() && next.is_none() {
                self.pending_focus_restore = candidate;
                self.pending_restore_visible = was_visible;
            }
            self.set_keyboard_focus(next, root, box_map);
            return true;
        }
        if self.focused_widget.is_none() {
            if let Some(id) = self.pending_focus_restore {
                if !Self::focus_order_for(boxes, Some(id)).is_empty()
                    && scope
                        .as_ref()
                        .is_none_or(|scope| scope.members.contains(&id))
                {
                    let was_visible = self.pending_restore_visible;
                    self.restore_focus_visible(was_visible);
                    self.set_keyboard_focus(Some(id), root, box_map);
                    return true;
                }
                // Still covered (the scrim of a modal that is closing fades
                // out over several layouts): keep waiting. Any focus the user
                // or the app gives meanwhile drops it (`set_keyboard_focus`,
                // pointer press); an unmounted target drops it too.
                if !box_map.contains_key(&id) {
                    self.pending_focus_restore = None;
                }
            }
        }
        if self.focused_widget.is_some_and(|id| {
            Self::focus_order_for(boxes, Some(id)).is_empty()
                || scope
                    .as_ref()
                    .is_some_and(|scope| !scope.members.contains(&id))
        }) {
            if !after_layout && revealing.is_some() && self.focused_widget == revealing {
                return false;
            }
            self.set_keyboard_focus(None, root, box_map);
            true
        } else {
            false
        }
    }

    /// Moves keyboard focus to `next`, dispatching Blur to the old widget and Focus to the new one.
    pub fn set_keyboard_focus(
        &mut self,
        next: Option<WidgetId>,
        root: &mut Box<dyn Widget>,
        boxes: &HashMap<WidgetId, LayoutRect>,
    ) {
        if next.is_some() {
            // A widget takes focus: a restore still waiting is superseded.
            self.pending_focus_restore = None;
        }
        if self.focused_widget == next {
            return;
        }
        // The focus walking inside the overlay (Tab) keeps the way
        // back to its origin.
        if let (Some(origin), Some(next)) = (self.program_focus_origin.as_mut(), next) {
            if Some(origin.now) == self.focused_widget {
                origin.now = next;
            }
        }
        if let Some(old) = self.focused_widget.take() {
            Self::dispatch_to_widget(
                root,
                old,
                &DomEvent::new(crate::js::events::DomEventKind::Blur),
                boxes.get(&old).copied().unwrap_or_default(),
            );
        }
        self.focused_widget = next;
        FOCUS_NOW.with(|f| f.set(next));
        if let Some(id) = next {
            Self::dispatch_to_widget(
                root,
                id,
                &DomEvent::new(crate::js::events::DomEventKind::Focus),
                boxes.get(&id).copied().unwrap_or_default(),
            );
        }
    }

    /// Common focus indicator for controls without a custom ring. Uses the same
    /// measured bounds and clipping as input; no geometry is invented by apps.
    pub fn paint_focus_indicator(
        &self,
        root: &dyn Widget,
        hits: &[WidgetHitBox],
        boxes: &HashMap<WidgetId, LayoutRect>,
        theme: &crate::core::theme::ThemeManager,
        out: &mut Vec<crate::scene::instance::GpuPrimitiveInstance>,
    ) {
        self.publish_focus_visible();
        let last_ring = self.ring_glide.take();
        // Focus-visible. After a pointer press the focus exists but
        // its ring does not, until the next key.
        if !self.focus_visible {
            return;
        }
        let Some(id) = self.focused_widget else {
            return;
        };
        let Some(r) = boxes.get(&id).copied() else {
            return;
        };
        let Some((index, hit)) = hits
            .iter()
            .enumerate()
            // One painted under a transform gets its ring there
            // (`paint_transformed_focus_indicator`).
            .find(|(_, h)| h.id == id && h.rect == r && h.is_focusable && h.geometry.is_none())
        else {
            return;
        };
        if r.intersect(hit.clip).is_empty() {
            return;
        }
        // The ring takes the corners and colors of the theme scope around the widget.
        let Some((ring, radii, scoped)) = Self::focus_ring_shape(root, id, r, hit.clip, theme)
        else {
            return;
        };
        let theme = scoped.as_deref().unwrap_or(theme);
        // The ring is clipped by the widget's clip and by what covers it, not
        // by the widget box: a ring outside the shape (FocusRing::outside)
        // must not be cut at the shape's edge.
        let mut regions = vec![ring.intersect(Self::ring_clip(hit.clip, r, ring))];
        for (_, cover) in hits
            .iter()
            .enumerate()
            .filter(|(i, c)| c.id != id && (c.z_layer, *i) > (hit.z_layer, index))
        {
            let clip = cover.rect.intersect(cover.clip);
            regions = regions.into_iter().flat_map(|r| r.subtract(clip)).collect();
        }
        let start = out.len();
        for clip in regions {
            out.push(crate::scene::instance::GpuPrimitiveInstance {
                bounds: ring.to_array(),
                clip_bounds: clip.to_array(),
                corner_radii: radii,
                border_color: theme.focus_ring_color().to_linear_f32_rgba(),
                notch_data: [0.0, 0.0, theme.focus_indicator().width, 0.0],
                ..Default::default()
            });
        }
        self.glide_ring(last_ring, id, r, theme, out, start);
    }

    /// The painted shape the ring must follow: the widget's own
    /// [`Widget::focus_ring`], or the measured box with 4dp corners when the
    /// widget is not reachable from `root`. `None` when the widget draws its own.
    /// The third element is the theme scope the ring belongs to (the one around
    /// the widget, or around the widget that paints `id`), `None` when it is
    /// the window's theme; the corners were resolved with it and the host
    /// paints the stroke with it.
    ///
    /// A modal overlay (scrim, dialog, full-screen view) whose ring would
    /// cover its whole hit `clip` gets no central ring: its box is the window
    /// it dims, not the surface it paints, and a ring there outlines the app
    /// window (IMM-V5). Such a widget names its painted surface in
    /// [`Widget::focus_ring`] (the dialog card, with its slot's corners).
    fn focus_ring_shape(
        root: &dyn Widget,
        id: WidgetId,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &crate::core::theme::ThemeManager,
    ) -> Option<(
        LayoutRect,
        [f32; 4],
        Option<std::rc::Rc<crate::core::theme::ThemeManager>>,
    )> {
        let widget = crate::core::widget::find_widget(root, id);
        let (ring, scoped) = match widget {
            Some(w) => {
                let scoped = crate::core::widget::scoped_theme_of(root, id, theme);
                let ring = w.focus_ring(rect, scoped.as_deref().unwrap_or(theme));
                (ring, scoped)
            }
            None => crate::core::widget::find_focus_ring_scoped(root, id, rect, theme)
                .unwrap_or_else(|| {
                    (
                        crate::core::widget::FocusRing::themed_default(theme, rect),
                        None,
                    )
                }),
        };
        let shape = Self::focus_ring_geometry(ring)?;
        let window_ring = widget.is_some_and(|w| w.overlay_is_modal())
            && !clip.is_empty()
            && clip.subtract(shape.0).is_empty();
        (!window_ring).then_some((shape.0, shape.1, scoped))
    }

    /// The clip a focus ring is drawn in. A side of `clip` that lies on the
    /// widget's box (a parent that clips its children and hugs the widget:
    /// a bar slot, a row in a fading or sliding transition) moves out to the
    /// ring, so a ring outside the shape stays whole. A side that cuts into
    /// the box (a row scrolled half out of its list) or lies away from it
    /// keeps cutting where it does.
    fn ring_clip(clip: LayoutRect, rect: LayoutRect, ring: LayoutRect) -> LayoutRect {
        const ON_EDGE: f32 = 0.5;
        let (mut left, mut top) = (clip.x, clip.y);
        let (mut right, mut bottom) = (clip.x + clip.width, clip.y + clip.height);
        if (left - rect.x).abs() <= ON_EDGE {
            left = left.min(ring.x);
        }
        if (top - rect.y).abs() <= ON_EDGE {
            top = top.min(ring.y);
        }
        if (right - (rect.x + rect.width)).abs() <= ON_EDGE {
            right = right.max(ring.x + ring.width);
        }
        if (bottom - (rect.y + rect.height)).abs() <= ON_EDGE {
            bottom = bottom.max(ring.y + ring.height);
        }
        LayoutRect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
    }

    /// The rectangle and radii of a [`FocusRing`](crate::core::widget::FocusRing);
    /// `None` for [`Own`](crate::core::widget::FocusRing::Own).
    fn focus_ring_geometry(ring: crate::core::widget::FocusRing) -> Option<(LayoutRect, [f32; 4])> {
        match ring {
            crate::core::widget::FocusRing::Shape { rect, radii } => Some((rect, radii)),
            crate::core::widget::FocusRing::Own => None,
        }
    }

    /// Focus ring for a widget painted under a transform, in its local space.
    pub fn paint_transformed_focus_indicator(
        &self,
        root: &dyn Widget,
        hits: &[WidgetHitBox],
        theme: &crate::core::theme::ThemeManager,
        out: &mut Vec<crate::scene::PaintCommand>,
    ) {
        if !self.focus_visible {
            return;
        }
        let Some((index, hit)) = hits.iter().enumerate().find(|(_, h)| {
            Some(h.id) == self.focused_widget && h.is_focusable && h.geometry.is_some()
        }) else {
            return;
        };
        let mut visible = vec![hit.visible_polygon()];
        for (_, cover) in hits
            .iter()
            .enumerate()
            .filter(|(i, c)| c.id != hit.id && (c.z_layer, *i) > (hit.z_layer, index))
        {
            let polygon = cover.visible_polygon();
            visible = visible
                .into_iter()
                .flat_map(|p| crate::scene::transform::subtract_polygon(&p, &polygon))
                .collect();
        }
        let Some(geometry) = hit.geometry.as_ref() else {
            return;
        };
        let Some((ring, radii, scoped)) =
            Self::focus_ring_shape(root, hit.id, hit.rect, hit.clip, theme)
        else {
            return;
        };
        let theme = scoped.as_deref().unwrap_or(theme);
        let outline = crate::scene::GpuPrimitiveInstance {
            bounds: ring.to_array(),
            clip_bounds: hit.clip.to_array(),
            corner_radii: radii,
            border_color: theme.focus_ring_color().to_linear_f32_rgba(),
            notch_data: [0.0, 0.0, theme.focus_indicator().width, 0.0],
            ..Default::default()
        };
        let Some(matrix) = geometry.matrix.affine() else {
            // Seen in perspective: the ring is drawn flat, cut to what is
            // visible, and turned with the same projection.
            let Some(back) = geometry.matrix.inverse() else {
                return;
            };
            for polygon in visible.iter().filter(|p| !p.is_empty()) {
                let flat: Option<Vec<[f32; 2]>> = polygon
                    .iter()
                    .map(|[x, y]| {
                        let [x, y] = back.point(*x, *y)?;
                        Some([x - hit.rect.x, y - hit.rect.y])
                    })
                    .collect();
                out.extend(flat.map(|flat| crate::scene::PaintCommand::Effects {
                    rect: hit.rect,
                    effects: std::sync::Arc::new(crate::scene::GroupEffects {
                        mask: Some(crate::scene::BoxMask::Path(flat.into())),
                        projection: Some(geometry.matrix),
                        ..Default::default()
                    }),
                    commands: vec![crate::scene::PaintCommand::Paint {
                        primitives: vec![outline],
                        text: Vec::new(),
                    }],
                }));
            }
            return;
        };
        for polygon in visible.iter().filter(|p| !p.is_empty()) {
            let clips = crate::scene::transform::polygon_clips(polygon);
            if clips.len() > 32 {
                continue;
            }
            out.push(crate::scene::PaintCommand::ScopedPaint {
                matrix,
                clips,
                text: Vec::new(),
                primitives: vec![outline],
            });
        }
    }
}

impl InteractionManager {
    /// The focused widget vanished and a widget of the same role sits in
    /// its place: the app recreated it under another id, and the focus (the
    /// text being typed) was lost. Kept as a `focus_lost_on_rebuild` fault.
    fn note_focus_lost_on_rebuild(
        &mut self,
        before: Option<WidgetId>,
        root: &dyn Widget,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) {
        let role_at = |id: WidgetId| {
            let rect = box_map.get(&id).copied()?;
            crate::core::widget::find_widget(root, id)?
                .accessibility_node(rect)
                .map(|n| (n.role, rect))
        };
        if let (Some(old), Some((role, rect))) = (before, self.focused_shape) {
            // A widget covered by a newer modal (the base of a dialog opened
            // on top) leaves the semantic tree but stays mounted: it was not
            // recreated, the focus moved to the dialog on purpose.
            let vanished = crate::core::widget::find_widget(root, old).is_none()
                && crate::core::widget::find_mounted_widget(root, old).is_none();
            if vanished {
                let twin = box_map
                    .iter()
                    .filter(|(id, r)| **id != old && **r == rect)
                    .find(|(id, _)| role_at(**id).is_some_and(|(r, _)| r == role));
                if let Some((twin, _)) = twin {
                    iron_engine_runtime::observe::record_fault(
                        "focus_lost_on_rebuild",
                        format!(
                            "focused widget {} ({}) was recreated as {} with another id: give it a stable id (with_id) so the focus survives",
                            old.0, role.short(), twin.0
                        ),
                    );
                }
            }
        }
        self.focused_shape = self.focused_widget.and_then(role_at);
    }

    /// The focused widget kept its id but is another instance: a piece of
    /// the tree around it was rebuilt. The new instance takes the focus and
    /// the caret back, but the app should update that piece through signals.
    /// The report names the outermost rebuilt widget and, when a container
    /// noted it ([`note_rebuild_cause`](super::note_rebuild_cause)), why.
    fn note_focused_subtree_rebuilt(
        &mut self,
        before: Option<WidgetId>,
        root: &dyn Widget,
        box_map: &HashMap<WidgetId, LayoutRect>,
    ) {
        let causes =
            super::focus_request::REBUILD_CAUSES.with(|c| std::mem::take(&mut *c.borrow_mut()));
        let path = match self.focused_widget {
            Some(id) => instance_path(root, id),
            None => Vec::new(),
        };
        let old = std::mem::replace(&mut self.focused_path, path);
        let new = &self.focused_path;
        // Only a widget that is really new says so: one moved in the tree
        // (kept by the app, boxed again) is another address with its state.
        let adopted = super::focus_request::FOCUS_ADOPTED.with(std::cell::Cell::take);
        let Some(id) = self.focused_widget else {
            return;
        };
        if before != Some(id) || adopted != Some(id) {
            return;
        }
        // The outermost piece that is new: another id (rebuilt containers
        // get new ids), else another instance.
        let changed = |same: fn(&(WidgetId, usize), &(WidgetId, usize)) -> bool| {
            new.iter()
                .zip(&old)
                .find(|(n, o)| !same(n, o))
                .map(|(n, _)| n.0)
        };
        let piece = changed(|n, o| n.0 == o.0)
            .or_else(|| changed(|n, o| n == o))
            .unwrap_or(id);
        let now_ms = iron_engine_runtime::observe::now_ms();
        if let Some((at, skipped)) = &mut self.rebuild_report {
            if now_ms - *at < 1000.0 {
                *skipped += 1;
                return;
            }
        }
        let skipped = self.rebuild_report.map_or(0, |(_, s)| s);
        self.rebuild_report = Some((now_ms, 0));
        let describe = |id: WidgetId| {
            let node = crate::core::widget::find_widget(root, id)
                .and_then(|w| w.accessibility_node(box_map.get(&id).copied().unwrap_or_default()));
            match node {
                Some(n) => match n.label {
                    Some(label) if !label.is_empty() => {
                        format!("{} ({} {label:?})", id.0, n.role.short())
                    }
                    _ => format!("{} ({})", id.0, n.role.short()),
                },
                None => format!("{}", id.0),
            }
        };
        let cause = causes
            .iter()
            .rev()
            .find(|(container, _)| new.iter().any(|(id, _)| id == container))
            .map_or_else(
                || "by the app (no container said why)".to_owned(),
                |(_, cause)| cause.clone(),
            );
        let often = if skipped > 0 {
            format!("; {} more time(s) in the last second", skipped)
        } else {
            String::new()
        };
        let message = format!(
            "focused widget {} was rebuilt with the piece {}, {cause}{often}: \
             the new instance takes the focus back, but rebuilding around it loses \
             scroll, animations and work in progress; update that piece through \
             signals instead of rebuilding it",
            describe(id),
            describe(piece),
        );
        if cfg!(debug_assertions) {
            eprintln!("[iron] focused_subtree_rebuilt: {message}");
        }
        iron_engine_runtime::observe::record_fault("focused_subtree_rebuilt", message);
    }
}

/// Ids and instance addresses from `root` down to `target` (empty when
/// `target` is not in the tree).
fn instance_path(root: &dyn Widget, target: WidgetId) -> Vec<(WidgetId, usize)> {
    fn walk(widget: &dyn Widget, target: WidgetId, path: &mut Vec<(WidgetId, usize)>) -> bool {
        path.push((widget.id(), super::instance_address(widget)));
        if widget.id() == target {
            return true;
        }
        let mut found = false;
        widget.visit_semantic_children(&mut |child| {
            found = walk(child, target, path);
            if found {
                std::ops::ControlFlow::Break(())
            } else {
                std::ops::ControlFlow::Continue(())
            }
        });
        if !found {
            path.pop();
        }
        found
    }
    let mut path = Vec::new();
    walk(root, target, &mut path);
    path
}

/// The first widget of `widget`'s subtree (itself included) that is
/// in the focus `order`, depth first.
fn first_focusable_in(widget: &dyn Widget, order: &[WidgetId]) -> Option<WidgetId> {
    if order.contains(&widget.id()) {
        return Some(widget.id());
    }
    widget
        .children()
        .iter()
        .find_map(|child| first_focusable_in(child.as_ref(), order))
}

/// The caret (no selection) follows a character that is not a space.
fn word_before_caret(text: &crate::core::accessibility::AccessibleText) -> bool {
    use unicode_segmentation::UnicodeSegmentation;
    if text.anchor != text.focus || text.focus == 0 {
        return false;
    }
    text.value
        .graphemes(true)
        .nth(text.focus - 1)
        .is_some_and(|g| !g.chars().all(char::is_whitespace))
}

/// Fewer boxes than this are scanned plainly: building the grid costs more.
const COVER_GRID_MIN_BOXES: usize = 192;
/// Side of a grid cell, in logical pixels.
const COVER_GRID_CELL: f32 = 128.0;
/// A box that spans more cells than this is kept apart and compared with every
/// candidate (a scroll content box can be tens of thousands of pixels tall).
const COVER_GRID_BIG: usize = 48;

/// Uniform grid over the non-empty covers of a set of boxes.
struct CoverGrid {
    x0: f32,
    y0: f32,
    cols: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
    /// Covers too large for the grid: compared with every candidate.
    big: Vec<u32>,
}

impl CoverGrid {
    fn new(covers: &[LayoutRect]) -> Option<Self> {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in covers.iter().filter(|c| !c.is_empty()) {
            x0 = x0.min(c.x);
            y0 = y0.min(c.y);
            x1 = x1.max(c.x + c.width);
            y1 = y1.max(c.y + c.height);
        }
        if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) || x0 > x1 {
            return None;
        }
        let cols = (((x1 - x0) / COVER_GRID_CELL) as usize).saturating_add(1);
        let rows = (((y1 - y0) / COVER_GRID_CELL) as usize).saturating_add(1);
        if cols.checked_mul(rows).is_none_or(|n| n > 1 << 18) {
            return None;
        }
        let mut grid = Self {
            x0,
            y0,
            cols,
            rows,
            cells: vec![Vec::new(); cols * rows],
            big: Vec::new(),
        };
        for (i, c) in covers.iter().enumerate().filter(|(_, c)| !c.is_empty()) {
            match grid.span(*c) {
                Some((c0, r0, c1, r1)) if (c1 - c0 + 1) * (r1 - r0 + 1) <= COVER_GRID_BIG => {
                    for r in r0..=r1 {
                        for col in c0..=c1 {
                            if let Some(cell) = grid.cells.get_mut(r * cols + col) {
                                cell.push(i as u32);
                            }
                        }
                    }
                }
                _ => grid.big.push(i as u32),
            }
        }
        Some(grid)
    }

    /// The cells `rect` touches, clamped to the grid (`None` for a non-finite rect).
    fn span(&self, rect: LayoutRect) -> Option<(usize, usize, usize, usize)> {
        let cell = |v: f32, origin: f32, n: usize| -> Option<usize> {
            let c = ((v - origin) / COVER_GRID_CELL).floor();
            c.is_finite().then(|| (c.max(0.0) as usize).min(n - 1))
        };
        Some((
            cell(rect.x, self.x0, self.cols)?,
            cell(rect.y, self.y0, self.rows)?,
            cell(rect.x + rect.width, self.x0, self.cols)?,
            cell(rect.y + rect.height, self.y0, self.rows)?,
        ))
    }

    /// Indices (ascending, without repeats) of every cover that may overlap
    /// `rect`, written to `out`. `false` when `rect` is too large or not
    /// finite for the grid: the caller then scans every box.
    fn near(&self, rect: LayoutRect, out: &mut Vec<u32>) -> bool {
        out.clear();
        let Some((c0, r0, c1, r1)) = self.span(rect) else {
            return false;
        };
        if (c1 - c0 + 1) * (r1 - r0 + 1) > COVER_GRID_BIG {
            return false;
        }
        out.extend_from_slice(&self.big);
        for r in r0..=r1 {
            for col in c0..=c1 {
                if let Some(cell) = self.cells.get(r * self.cols + col) {
                    out.extend_from_slice(cell);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        true
    }
}

/// The grid index of the focus order gives the plain scan's result.
#[cfg(test)]
mod grid_order_tests {
    use super::*;

    fn lcg(state: &mut u64) -> f32 {
        *state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((*state >> 40) as f32) / ((1u64 << 24) as f32)
    }

    /// Boxes of every shape: small controls, wide bars, a tall scroll content
    /// box, overlapping panels, boxes with a smaller clip, several layers and
    /// repeated ids.
    fn layout(seed: u64, n: usize) -> Vec<WidgetHitBox> {
        let mut s = seed;
        (0..n)
            .map(|i| {
                let kind = lcg(&mut s);
                let (x, y) = (lcg(&mut s) * 1400.0 - 50.0, lcg(&mut s) * 3000.0 - 50.0);
                let (w, h) = if kind < 0.6 {
                    (20.0 + lcg(&mut s) * 120.0, 16.0 + lcg(&mut s) * 40.0)
                } else if kind < 0.75 {
                    (600.0 + lcg(&mut s) * 800.0, 20.0 + lcg(&mut s) * 30.0)
                } else if kind < 0.85 {
                    (80.0 + lcg(&mut s) * 300.0, 800.0 + lcg(&mut s) * 60_000.0)
                } else if kind < 0.95 {
                    (200.0 + lcg(&mut s) * 600.0, 150.0 + lcg(&mut s) * 500.0)
                } else {
                    (0.0, 30.0)
                };
                let rect = LayoutRect::new(x, y, w, h);
                let clip = if lcg(&mut s) < 0.3 {
                    LayoutRect::new(x + 5.0, y + 3.0, (w - 10.0).max(0.0), (h - 6.0).max(0.0))
                } else {
                    LayoutRect::new(-100.0, -100.0, 1600.0, 4000.0)
                };
                WidgetHitBox {
                    geometry: None,
                    id: WidgetId(if lcg(&mut s) < 0.05 {
                        (i / 2) as u64
                    } else {
                        i as u64
                    }),
                    rect,
                    clip,
                    z_layer: (lcg(&mut s) * 3.0) as u32,
                    is_focusable: lcg(&mut s) < 0.7,
                }
            })
            .collect()
    }

    #[test]
    fn the_grid_gives_the_same_focus_order_as_the_plain_scan() {
        let mut compared = 0;
        for seed in 1..=40u64 {
            let boxes = layout(seed, 200 + (seed as usize * 17) % 500);
            for focusable_only in [true, false] {
                let plain =
                    InteractionManager::visible_order_rects(&boxes, None, focusable_only, false);
                let grid =
                    InteractionManager::visible_order_rects(&boxes, None, focusable_only, true);
                assert_eq!(grid, plain, "seed {seed}, focusable_only {focusable_only}");
                compared += plain.len();
            }
        }
        assert!(compared > 4000, "the comparison is not vacuous: {compared}");
    }

    #[test]
    fn a_form_of_stacked_rows_keeps_every_row_and_drops_a_covered_one() {
        let mut boxes: Vec<WidgetHitBox> = (0..400)
            .map(|i| WidgetHitBox {
                geometry: None,
                id: WidgetId(i),
                rect: LayoutRect::new(10.0, i as f32 * 24.0, 300.0, 22.0),
                clip: LayoutRect::new(0.0, 0.0, 400.0, 20_000.0),
                z_layer: 0,
                is_focusable: true,
            })
            .collect();
        // A modal layer above rows 100..=104 hides them.
        boxes.push(WidgetHitBox {
            geometry: None,
            id: WidgetId(9000),
            rect: LayoutRect::new(0.0, 100.0 * 24.0 - 1.0, 400.0, 5.0 * 24.0 + 2.0),
            clip: LayoutRect::new(0.0, 0.0, 400.0, 20_000.0),
            z_layer: 1,
            is_focusable: false,
        });
        let order = InteractionManager::focus_order(&boxes);
        assert_eq!(order.len(), 395);
        assert!(!order.contains(&WidgetId(102)));
        assert!(order.contains(&WidgetId(99)) && order.contains(&WidgetId(105)));
    }
}
