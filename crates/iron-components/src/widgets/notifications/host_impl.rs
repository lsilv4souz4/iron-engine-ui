//! Implementation of `Md3ToastHost`: construction, layers and toast layout.

use super::*;

impl Md3ToastHost {
    /// Creates the toast host for `controller`, with `content` underneath.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(controller: NotificationController, content: impl Widget + 'static) -> Self {
        let mut host = Self {
            max_width: None,
            motion_seen: Default::default(),
            id: WidgetId::next(),
            controller,
            content: vec![Box::new(content)],
            metrics: UiMetrics::default(),
            views: Vec::new(),
            seen_revision: u64::MAX,
            wake_slot: Arc::new(Mutex::new(None)),
            waker_token: next_key(),
            registered: false,
            hovered: None,
            pressed: None,
            focused: None,
            reduced: false,
            motion: md3_design::MotionTokens::default(),
            last_rect: Cell::new(LayoutRect::default()),
            strings: UiStrings::of(Locale::default()),
            rtl: false,
            retained: iron_engine_core::core::dirty::RetainedContainer::new(),
            style: StyleOverride::NONE,
            toast_fade: ItemFade::default(),
            parts_fade: ItemFade::default(),
        };
        host.sync(false);
        host.register_waker();
        host
    }

    /// The controller's waker: wakes the host bound later (if any). A
    /// change of the controller marks nothing in the tree, so the waker
    /// drops the idle records of the UI thread ([`OutsideMarks`]): a page
    /// resting above the host asks it again. Registered at construction,
    /// not at `set_wakeup_notifier`, so a tree with no host (tests, a
    /// headless run) sees the change too.
    ///
    /// [`OutsideMarks`]: iron_engine_core::core::dirty::OutsideMarks
    fn register_waker(&mut self) {
        if std::mem::replace(&mut self.registered, true) {
            return;
        }
        let slot = self.wake_slot.clone();
        let outside = iron_engine_core::core::dirty::OutsideMarks::of_this_thread();
        self.controller.add_waker(
            self.waker_token,
            Arc::new(move || {
                outside.mark();
                let w = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
                if let Some(w) = w {
                    w();
                }
            }),
        );
    }

    /// Notification controller of the host.
    pub fn controller(&self) -> &NotificationController {
        &self.controller
    }

    /// Semantic ids (toast, action, close) of each drawn toast, from oldest
    /// to newest, without those that are leaving.
    pub fn toast_ids(&self) -> Vec<(NotificationId, WidgetId, WidgetId, WidgetId)> {
        self.views
            .iter()
            .filter(|v| !v.leaving)
            .map(|v| (v.data.id, v.toast_id, v.action_id, v.close_id))
            .collect()
    }

    /// Rectangle of each drawn toast (including leaving ones) in `rect`.
    pub fn toast_rects(&self, rect: LayoutRect) -> Vec<(NotificationId, LayoutRect)> {
        self.views
            .iter()
            .map(|v| (v.data.id, self.toast_rect(rect, v)))
            .collect()
    }

    /// Toasts being drawn (including those that are leaving).
    pub fn painted(&self) -> usize {
        self.views.len()
    }

    pub(super) fn toast_width(&self, rect: LayoutRect) -> f32 {
        self.effective_max_width()
            .limit((rect.width - self.sizes().margin * 2.0).max(1.0))
    }

    pub(super) fn trailing_width(&self, n: &Notification) -> f32 {
        let label = self.metrics.type_style(TypeRole::LabelLarge);
        let action = n
            .action
            .as_ref()
            .map_or(0.0, |a| styled_text_width(&a.label, &label) + 24.0 + 8.0);
        let close = if n.dismissible {
            self.metrics.components().touch_target
        } else {
            0.0
        };
        (action + close).max(PAD)
    }

    pub(super) fn text_width(&self, width: f32, n: &Notification) -> f32 {
        (width - PAD - ICON as f32 - 12.0 - self.trailing_width(n)).max(1.0)
    }

    pub(super) fn message_lines(&self, width: f32, n: &Notification) -> Vec<String> {
        let body = self.metrics.type_style(TypeRole::BodyMedium);
        iron_engine_core::text::layout::wrap_lines_weighted(
            &n.message,
            body.size,
            body.weight,
            self.text_width(width, n),
        )
    }

    /// [`message_lines`](Self::message_lines) of a toast, kept per
    /// text width in the view.
    pub(super) fn view_lines(&self, width: f32, v: &ToastView) -> std::rc::Rc<[String]> {
        let n = &v.data.notification;
        let key = self.text_width(width, n).to_bits();
        if let Ok(memo) = v.lines_memo.try_borrow() {
            if let Some((bits, lines)) = memo.as_ref() {
                if *bits == key {
                    return lines.clone();
                }
            }
        }
        let lines: std::rc::Rc<[String]> = self.message_lines(width, n).into();
        if let Ok(mut memo) = v.lines_memo.try_borrow_mut() {
            *memo = Some((key, lines.clone()));
        }
        lines
    }

    pub(super) fn toast_height(&self, width: f32, v: &ToastView) -> f32 {
        let body = self.metrics.type_style(TypeRole::BodyMedium);
        let title = self.metrics.type_style(TypeRole::TitleSmall);
        let n = &v.data.notification;
        let lines = self.view_lines(width, v).len().max(1) as f32;
        let title_h = if n.title.is_some() || v.data.count > 1 {
            title.line_height
        } else {
            0.0
        };
        (24.0 + title_h + lines * body.line_height).max(self.metrics.components().touch_target)
    }

    pub(super) fn toast_rect(&self, rect: LayoutRect, v: &ToastView) -> LayoutRect {
        let position = self.controller.position();
        let w = self.toast_width(rect);
        let h = self.toast_height(w, v);
        let margin = self.sizes().margin;
        let left = rect.x + margin;
        let right = rect.x + rect.width - margin - w;
        // Start and end are the text direction's (swapped in RTL).
        let x = match position {
            ToastPosition::TopStart | ToastPosition::BottomStart => {
                if self.rtl {
                    right
                } else {
                    left
                }
            }
            ToastPosition::TopCenter | ToastPosition::BottomCenter => {
                rect.x + (rect.width - w) * 0.5
            }
            ToastPosition::TopEnd | ToastPosition::BottomEnd => {
                if self.rtl {
                    left
                } else {
                    right
                }
            }
        };
        let slide = (1.0 - v.enter.value().clamp(0.0, 1.0)) * 16.0;
        let y = if position.is_top() {
            rect.y + margin + v.offset.value() - slide
        } else {
            rect.y + rect.height - margin - v.offset.value() - h + slide
        };
        LayoutRect::new(x, y, w, h)
    }

    /// `r`, laid out from the left of toast `t`, reflected inside `t`
    /// in RTL (unchanged in LTR).
    pub(super) fn mirror_in(&self, t: LayoutRect, r: LayoutRect) -> LayoutRect {
        if self.rtl {
            LayoutRect::new(
                t.x + t.width - (r.x - t.x) - r.width,
                r.y,
                r.width,
                r.height,
            )
        } else {
            r
        }
    }

    /// The close button at the end of the toast, left to right.
    fn close_rect_ltr(&self, t: LayoutRect, n: &Notification) -> Option<LayoutRect> {
        let size = self.metrics.components().touch_target;
        n.dismissible.then(|| {
            LayoutRect::new(
                t.x + t.width - size - 4.0,
                t.y + (t.height - size) * 0.5,
                size,
                size,
            )
        })
    }

    /// The close button: at the end of the toast (the left in RTL).
    pub(super) fn close_rect(&self, t: LayoutRect, n: &Notification) -> Option<LayoutRect> {
        self.close_rect_ltr(t, n).map(|r| self.mirror_in(t, r))
    }

    /// The action button, before the close button (mirrored in RTL).
    pub(super) fn action_rect(&self, t: LayoutRect, n: &Notification) -> Option<LayoutRect> {
        let action = n.action.as_ref()?;
        let style = self.metrics.type_style(TypeRole::LabelLarge);
        let width = styled_text_width(&action.label, &style) + 24.0;
        let height = 40.0_f32.max(style.line_height + 8.0);
        let right = self
            .close_rect_ltr(t, n)
            .map_or(t.x + t.width - 8.0, |c| c.x);
        Some(self.mirror_in(
            t,
            LayoutRect::new(
                right - width,
                t.y + (t.height - height) * 0.5,
                width,
                height,
            ),
        ))
    }

    pub(super) fn part_at(&self, t: LayoutRect, n: &Notification, x: f32, y: f32) -> Option<Part> {
        if self
            .action_rect(t, n)
            .is_some_and(|r| r.contains_point(x, y))
        {
            Some(Part::Action)
        } else if self
            .close_rect(t, n)
            .is_some_and(|r| r.contains_point(x, y))
        {
            Some(Part::Close)
        } else {
            None
        }
    }

    pub(super) fn new_spring(&self, initial: f32, preset: SpringPreset) -> ExpressiveSpring {
        let mut s = ExpressiveSpring::new(initial, preset, 0.01);
        s.set_motion(&self.motion);
        s.set_reduced_motion(self.reduced);
        s
    }

    /// Reads the controller: creates new views (announcing), updates counters and
    /// marks those that left. `announce_new` is false at construction.
    pub(super) fn sync(&mut self, announce_new: bool) -> bool {
        let revision = self.controller.revision();
        if revision == self.seen_revision {
            return false;
        }
        self.seen_revision = revision;
        let visible = self.controller.visible();
        for v in &mut self.views {
            if !visible.iter().any(|a| a.id == v.data.id) && !v.leaving {
                v.leaving = true;
                v.enter.set_target(0.0);
            }
        }
        for active in visible {
            if let Some(v) = self.views.iter_mut().find(|v| v.data.id == active.id) {
                if active.count != v.announced_count {
                    v.announced_count = active.count;
                    if announce_new {
                        announce(announcement(&active), active.notification.severity.live());
                        iron_controls::widget_kit::feedback::status(
                            active.notification.severity.tone(),
                        );
                    }
                }
                if v.data.notification.message != active.notification.message {
                    v.lines_memo.replace(None);
                }
                v.data = active;
            } else {
                if announce_new {
                    announce(announcement(&active), active.notification.severity.live());
                    iron_controls::widget_kit::feedback::status(
                        active.notification.severity.tone(),
                    );
                }
                let mut enter = self.new_spring(0.0, SpringPreset::DefaultSpatial);
                enter.set_target(1.0);
                self.views.push(ToastView {
                    announced_count: active.count,
                    data: active,
                    toast_id: WidgetId::next(),
                    action_id: WidgetId::next(),
                    close_id: WidgetId::next(),
                    enter,
                    offset: self.new_spring(0.0, SpringPreset::DefaultSpatial),
                    leaving: false,
                    lines_memo: Default::default(),
                });
            }
        }
        // Focus/hover on a toast that left does not keep the stack paused.
        if self
            .focused
            .is_some_and(|id| !self.views.iter().any(|v| v.data.id == id && !v.leaving))
        {
            self.focused = None;
        }
        if self
            .hovered
            .is_some_and(|(id, _)| !self.views.iter().any(|v| v.data.id == id && !v.leaving))
        {
            self.hovered = None;
        }
        self.update_pause();
        self.layout_stack(true);
        true
    }

    /// Targets of the position springs: the newest one next to the edge.
    pub(super) fn layout_stack(&mut self, snap_new: bool) {
        let width = self.toast_width(self.last_rect.get());
        let gap = self.sizes().gap;
        let mut acc = 0.0;
        let heights: Vec<f32> = self
            .views
            .iter()
            .map(|v| self.toast_height(width, v))
            .collect();
        for (i, v) in self.views.iter_mut().enumerate().rev() {
            if v.leaving {
                continue;
            }
            if snap_new && v.enter.value() < 0.01 {
                v.offset.snap_to(acc);
            } else {
                v.offset.set_target(acc);
            }
            acc += heights.get(i).copied().unwrap_or(0.0) + gap;
        }
    }

    pub(super) fn update_pause(&self) {
        let paused = self.hovered.is_some() || self.focused.is_some();
        if self.controller.is_paused() != paused {
            self.controller.set_paused(paused);
        }
    }

    pub(super) fn view_index(&self, target: WidgetId) -> Option<usize> {
        self.views
            .iter()
            .position(|v| !v.leaving && v.toast_id == target)
    }

    pub(super) fn trigger(&mut self, nid: NotificationId, part: Part) -> EventResponse {
        self.pressed = None;
        let done = match part {
            Part::Action => self.controller.perform_action(nid),
            Part::Close => self.controller.dismiss(nid),
        };
        if done {
            EventResponse::Consumed
        } else {
            EventResponse::Ignored
        }
    }

    iron_controls::style_override_builders!();

    /// The interaction state of the toast `nid`: hovered, or focused while
    /// the focus shows.
    pub(super) fn toast_state(&self, nid: NotificationId) -> InteractionState {
        InteractionState::REST
            .hovered(self.hovered.is_some_and(|(id, _)| id == nid))
            .focused(
                self.focused == Some(nid) && iron_engine_core::core::interaction::focus_visible(),
            )
    }

    /// The toast under the pointer, else the one with the focus, with its
    /// state.
    pub(super) fn hot_toast(&self) -> Option<(NotificationId, InteractionState)> {
        let nid = self.hovered.map(|(id, _)| id).or(self.focused)?;
        let state = self.toast_state(nid);
        (!state.is_rest()).then_some((nid, state))
    }

    /// The interaction state of the action or of the close button of the
    /// toast `nid`.
    pub(super) fn part_state(&self, nid: NotificationId, part: Part) -> InteractionState {
        InteractionState::REST
            .hovered(self.hovered == Some((nid, Some(part))))
            .pressed(self.pressed == Some((nid, part)))
    }

    /// The part under the pointer or pressed, with its state.
    pub(super) fn hot_part(&self) -> Option<((NotificationId, Part), InteractionState)> {
        let key = self.pressed.or(match self.hovered {
            Some((nid, Some(part))) => Some((nid, part)),
            _ => None,
        })?;
        Some((key, self.part_state(key.0, key.1)))
    }

    /// The state style of a part `height` dp tall.
    pub(super) fn part_mix(
        &self,
        theme: &ThemeManager,
        nid: NotificationId,
        part: Part,
        height: f32,
    ) -> StateMix {
        self.parts_fade.mix(
            theme,
            StyleSlot::ToolbarItem,
            &self.style,
            height,
            (nid, part),
            || self.part_state(nid, part),
        )
    }

    /// The color of the text or icon of a part: `base` (already faded by
    /// the enter animation), or the content color of its state style.
    pub(super) fn part_content(
        &self,
        theme: &ThemeManager,
        v: &ToastView,
        part: Part,
        height: f32,
        base: Argb,
    ) -> Argb {
        let mix = self.part_mix(theme, v.data.id, part, height);
        if mix.is_empty() {
            return base;
        }
        let styled = mix.content(base.with_alpha(255));
        if styled == base.with_alpha(255) {
            base
        } else {
            with_opacity(styled, v.enter.value().clamp(0.0, 1.0))
        }
    }

    /// Routes an event to the toast at `index` and, under a state style,
    /// marks the host for what the event changed (the style fades in `tick`).
    pub(super) fn handle_toast_event(
        &mut self,
        index: usize,
        event: &DomEvent,
        t: LayoutRect,
    ) -> EventResponse {
        let response = self.toast_event(index, event, t);
        if response != EventResponse::Ignored
            && (self.toast_fade.is_styled() || self.parts_fade.is_styled())
        {
            self.retained
                .mark(iron_engine_core::core::dirty::Dirty::PAINT);
        }
        response
    }

    fn toast_event(&mut self, index: usize, event: &DomEvent, t: LayoutRect) -> EventResponse {
        let Some(view) = self.views.get(index) else {
            return EventResponse::Ignored;
        };
        let nid = view.data.id;
        // The rectangle from the host is the toast's; recompute from the last layout
        // if it comes empty.
        let t = if t.width > 0.0 {
            t
        } else {
            self.toast_rect(self.last_rect.get(), view)
        };
        // Read from the view, not from a clone of the notification
        // made for every event.
        let n = &view.data.notification;
        let part = self.part_at(t, n, event.client_x, event.client_y);
        let has_action = n.action.is_some();
        match event.kind {
            DomEventKind::Focus => {
                self.focused = Some(nid);
                self.update_pause();
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                if self.focused == Some(nid) {
                    self.focused = None;
                }
                self.pressed = None;
                self.update_pause();
                EventResponse::Handled
            }
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = self.hovered.replace((nid, part));
                self.update_pause();
                if previous != Some((nid, part)) {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if self.hovered.is_some_and(|(id, _)| id == nid) {
                    self.hovered = None;
                    self.update_pause();
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } => match part {
                Some(p) => {
                    self.pressed = Some((nid, p));
                    EventResponse::Consumed
                }
                None => EventResponse::Consumed,
            },
            DomEventKind::PointerUp { .. } => EventResponse::Consumed,
            DomEventKind::PointerCancel => {
                self.pressed = None;
                EventResponse::Handled
            }
            DomEventKind::Click => match part {
                Some(p) => self.trigger(nid, p),
                None => EventResponse::Consumed,
            },
            _ if key_code(event) == Some(KEY_ESCAPE) => self.trigger(nid, Part::Close),
            _ if key_code(event) == Some(TOAST_FOCUS_KEY) => {
                // F6 inside the stack: next toast (from newest to oldest).
                let ids: Vec<WidgetId> = self
                    .views
                    .iter()
                    .rev()
                    .filter(|v| !v.leaving)
                    .map(|v| v.toast_id)
                    .collect();
                let current = ids
                    .iter()
                    .position(|id| Some(*id) == self.views.get(index).map(|v| v.toast_id));
                if let Some(next) = current.and_then(|i| ids.get((i + 1) % ids.len())) {
                    request_focus(*next);
                }
                EventResponse::Consumed
            }
            _ if is_activation_key(event) => {
                if has_action {
                    self.trigger(nid, Part::Action)
                } else {
                    self.trigger(nid, Part::Close)
                }
            }
            _ => EventResponse::Ignored,
        }
    }

    /// Direct keyboard/pointer input to toast `nid` (tests and hosts
    /// that route by notification id).
    pub fn dispatch_to_toast(
        &mut self,
        nid: NotificationId,
        event: &DomEvent,
        rect: LayoutRect,
    ) -> EventResponse {
        let Some(index) = self
            .views
            .iter()
            .position(|v| v.data.id == nid && !v.leaving)
        else {
            return EventResponse::Ignored;
        };
        let t = self
            .views
            .get(index)
            .map(|v| self.toast_rect(rect, v))
            .unwrap_or_default();
        self.handle_toast_event(index, event, t)
    }

    /// What the toast paints: the slot of the theme (the severity picks the
    /// fill and content while the slot stays untouched) with the style of
    /// the toast's interaction state on top, the content color and the
    /// action color, both faded by the enter animation.
    pub(super) fn look(
        &self,
        v: &ToastView,
        theme: &ThemeManager,
        height: f32,
    ) -> (md3_design::app_style::ResolvedSlot, Argb, Argb) {
        use iron_controls::widget_kit::style::{resolve, with_variant, VariantMode};
        let a = v.enter.value().clamp(0.0, 1.0);
        let (c, on, act) = toast_colors(v.data.notification.severity, theme.scheme());
        let slot = resolve(theme, StyleSlot::Toast, &self.style, height);
        let (mut look, moved) = with_variant(
            theme,
            StyleSlot::Toast,
            &slot,
            VariantMode::Resting,
            c,
            None,
            None,
        );
        let (on, act) = if moved.fill {
            (look.on_fill, look.on_fill)
        } else {
            (on, act)
        };
        let nid = v.data.id;
        let mix = self
            .toast_fade
            .mix(theme, StyleSlot::Toast, &self.style, height, nid, || {
                self.toast_state(nid)
            });
        mix.apply(&mut look);
        let (on, act) = (mix.content(on), mix.content(act));
        (look, with_opacity(on, a), with_opacity(act, a))
    }
}

impl Md3ToastHost {
    with_max_width_builder!(
        /// The widest a toast gets, in dp. Without it the theme's `toast`
        /// group decides (360 by default); `None` lets it take the width of
        /// the host less the margins.
        themed field max_width, default |this| this.sizes().max_width
    );

    /// The theme's sizes of the toast stack.
    pub(super) fn sizes(&self) -> md3_design::ToastMetrics {
        self.metrics.components().toast
    }
}
