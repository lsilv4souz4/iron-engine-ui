//! `SheetCore` behavior: geometry, detents, drag and fling, wheel nesting,
//! focus and the paint of the scrim, panel and handle.
//! Split out of `sheet.rs`; every public item keeps its
//! `iron_components::widgets::sheet` path.

use super::*;
use crate::widgets::rtl_support::mirror_rect;
use iron_controls::widget_kit::style::{OwnLook, VariantMode};
use iron_engine_core::layout::engine::LayoutBoxes;

impl SheetCore {
    /// The sheet's own overlay paint (scrim, panel, handle): with glass on, a
    /// bottom sheet panel becomes regular glass.
    pub(super) fn paint_own(
        &self,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        clip: LayoutRect,
        theme: &ThemeManager,
    ) {
        self.paint_panel(out, usize::from(self.modal), primitives, text, clip, theme);
    }

    /// [`Self::paint_own`] of primitives whose panel is number `panel`.
    pub(super) fn paint_panel(
        &self,
        out: &mut Vec<iron_engine_core::scene::paint::PaintCommand>,
        panel: usize,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        clip: LayoutRect,
        theme: &ThemeManager,
    ) {
        if self.glass && self.kind == Kind::Bottom {
            crate::widgets::glass_chrome::paint_glass_chrome(
                &[panel],
                clip,
                theme,
                primitives,
                text,
                out,
            );
        } else {
            iron_engine_core::scene::paint::append_paint(out, primitives, text);
        }
    }

    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn new(
        kind: Kind,
        base: impl Widget + 'static,
        content: impl Widget + 'static,
        controller: SheetController,
        modal: bool,
    ) -> Self {
        let open = controller.is_open();
        let mut progress = ExpressiveSpring::new(0.0, SpringPreset::DefaultSpatial, 0.01);
        if kind == Kind::Side {
            progress = ExpressiveSpring::new(
                if open { 1.0 } else { 0.0 },
                SpringPreset::DefaultSpatial,
                0.001,
            );
        }
        let retained = Retained::new();
        let state = controller.0;
        let follow = Watch::new(move || {
            let _ = state.get();
        })
        .marking(retained.handle(), Dirty::LAYOUT | Dirty::PAINT);
        Self {
            retained,
            laid_out_open: Cell::new(None),
            follow,
            reduced: None,
            style: StyleOverride::NONE,
            surface_fade: StateFade::default(),
            parts_fade: ItemFade::default(),
            kind,
            id: WidgetId::next(),
            base: Box::new(base),
            panel: SheetPanel {
                id: WidgetId::next(),
                node: RefCell::default(),
                controls: SheetControls {
                    id: Cell::new(WidgetId::next()),
                    nodes: RefCell::default(),
                },
                content: Box::new(Md3ScrollView::new(content)),
            },
            layout: SubtreeLayout::default(),
            controller,
            modal,
            title: None,
            glass: false,
            strings: UiStrings::of(Locale::default()),
            metrics: UiMetrics::default(),
            viewport: Cell::new(LayoutRect::default()),
            wake_binding: WidgetWakeBinding::default(),
            progress,
            entrance: PanelEntrance::Own,
            emerge: InteractiveTransition::new(0.0, SpringPreset::DefaultEffects),
            measured: false,
            partial_height: None,
            side_width: None,
            max_width: None,
            rtl: false,
            close_button: true,
            drag: None,
            content_press: None,
            body_drag: true,
            wheel_drag: None,
            insets: Cell::new([0.0; 4]),
            keyboard_lift: Cell::new(0.0),
            natural: Cell::new(None),
            suppress_click: false,
            focused: false,
            handle: InteractionFlags::default(),
            handle_id: WidgetId::next(),
            close_flags: InteractionFlags::default(),
            required: false,
            close_id: WidgetId::next(),
            on_state_change: None,
            confirm: None,
            stamp: iron_engine_core::core::modal_order::ModalStamp::new(),
            back: 0.0,
        }
    }

    /// The per-instance style of the panel.
    pub(super) fn style(&self) -> &StyleOverride {
        &self.style
    }

    /// Changes the per-instance style of the panel and repaints, only if
    /// it changed.
    pub(super) fn set_style(&mut self, style: StyleOverride) {
        if self.style != style {
            self.style = style;
            self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        }
    }

    /// The style slot of the panel.
    pub(super) fn surface_slot(&self) -> StyleSlot {
        if self.kind == Kind::Side && !self.modal {
            StyleSlot::SheetDocked
        } else {
            StyleSlot::Sheet
        }
    }

    /// The interaction state the panel's style follows: dragged while a
    /// drag or a wheel drag moves the sheet.
    pub(super) fn surface_state(&self) -> InteractionState {
        InteractionState::REST
            .dragged(self.drag.is_some_and(|d| d.moved) || self.wheel_drag.is_some())
    }

    /// The pointer and focus flags of a part. The focus of the sheet shows
    /// on the handle of a bottom sheet and on the close button of a side
    /// sheet.
    fn part_flags(&self, part: SheetPart) -> InteractionFlags {
        match (part, self.kind) {
            (SheetPart::Handle, _) => InteractionFlags {
                focused: self.focused,
                ..self.handle
            },
            (SheetPart::Close, Kind::Side) => InteractionFlags {
                focused: self.focused && self.shows_close(),
                ..self.close_flags
            },
            (SheetPart::Close, Kind::Bottom) => self.close_flags,
        }
    }

    /// The interaction state of the drag handle or of the close button.
    pub(super) fn part_state(&self, part: SheetPart) -> InteractionState {
        self.part_flags(part)
            .interaction(false, InteractionState::REST)
    }

    /// The part that is hovered, pressed or focused, with its state.
    pub(super) fn hot_part(&self) -> Option<(SheetPart, InteractionState)> {
        let parts: &[SheetPart] = match self.kind {
            Kind::Bottom => &[SheetPart::Close, SheetPart::Handle],
            Kind::Side => &[SheetPart::Close],
        };
        parts.iter().find_map(|part| {
            let state = self.part_state(*part);
            (!state.is_rest()).then_some((*part, state))
        })
    }

    /// The state style of a part `height` dp tall.
    pub(super) fn part_mix(&self, theme: &ThemeManager, part: SheetPart, height: f32) -> StateMix {
        self.parts_fade.mix(
            theme,
            StyleSlot::ToolbarItem,
            &self.style,
            height,
            part,
            || self.part_state(part),
        )
    }

    /// The panel: its own `fill` and `radii`, with what the instance style
    /// sets at rest (border, elevation and, on a bottom sheet, corners; the
    /// fill already comes in `fill`) and the style of its interaction state
    /// on top. A side sheet keeps its own corners at rest: which of them are
    /// round follows the side it is docked to.
    pub(super) fn panel_shape(
        &self,
        theme: &ThemeManager,
        panel: LayoutRect,
        clip: LayoutRect,
        radii: [f32; 4],
        fill: Argb,
    ) -> GpuPrimitiveInstance {
        let slot = self.surface_slot();
        let mix = self
            .surface_fade
            .mix(theme, slot, &self.style, panel.height, || {
                self.surface_state()
            });
        if mix.is_empty() && self.style.rest_is_empty() {
            return shape(panel, clip, radii, fill, Argb::TRANSPARENT, 0.0);
        }
        let local = match self.kind {
            Kind::Bottom => self.style,
            Kind::Side => StyleOverride {
                corner: None,
                radii: None,
                ..self.style
            },
        };
        let look = OwnLook::flat(fill, radii, Argb::TRANSPARENT).styled(
            theme,
            slot,
            &local,
            VariantMode::Resting,
            panel.height,
            &mix,
        );
        look.shape(panel, clip)
    }

    pub(super) fn set_id(&mut self, id: WidgetId) {
        self.id = id;
        self.handle_id = WidgetId::from_key((id.0, "sheet-handle"));
        self.close_id = WidgetId::from_key((id.0, "sheet-close"));
    }

    pub(super) fn sizes(&self) -> &md3_design::SheetMetrics {
        &self.metrics.components().sheet
    }

    pub(super) fn visible(&self) -> bool {
        self.controller.is_open() || self.visible_panel()
    }

    /// Smallest visible value: 0.5 dp of height or 0.5 % of progress.
    pub(super) fn epsilon(&self) -> f32 {
        match self.kind {
            Kind::Bottom => 1.0,
            Kind::Side => 0.01,
        }
    }

    fn expanded_height(&self, v: LayoutRect) -> f32 {
        let s = self.sizes();
        let [top, _, bottom, _] = self.insets.get();
        let full = v.height - s.expanded_top_inset - top;
        // The sheet wraps a short content (Compose ModalBottomSheet).
        let wrapped = self
            .natural
            .get()
            .map_or(full, |n| full.min(s.drag_handle_area + n + bottom));
        wrapped.max(s.drag_handle_area)
    }

    fn partial_height_in(&self, v: LayoutRect) -> f32 {
        let peek = self.sizes().peek_height;
        let partial = self
            .partial_height
            .unwrap_or(v.height * self.sizes().partial_fraction);
        (partial + self.keyboard_lift.get()).clamp(peek, self.expanded_height(v).max(peek))
    }

    pub(super) fn height_of(&self, state: SheetState, v: LayoutRect) -> f32 {
        match state {
            SheetState::Hidden => 0.0,
            SheetState::Peek => self.sizes().peek_height,
            SheetState::Partial => self.partial_height_in(v),
            SheetState::Expanded => self.expanded_height(v),
        }
    }

    /// States the user reaches by dragging, from lowest to highest.
    fn reachable(&self) -> Vec<SheetState> {
        if self.modal {
            vec![
                SheetState::Hidden,
                SheetState::Partial,
                SheetState::Expanded,
            ]
        } else {
            vec![SheetState::Peek, SheetState::Partial, SheetState::Expanded]
        }
    }

    /// The limit in force: the one of the app, or the theme's for the
    /// kind of sheet.
    pub(super) fn max_width_limit(&self) -> iron_engine_core::css::MaxWidth {
        let s = self.sizes();
        self.max_width
            .unwrap_or(iron_engine_core::css::MaxWidth::dp(match self.kind {
                Kind::Bottom => s.bottom_max_width,
                Kind::Side => s.side_max_width,
            }))
    }

    pub(super) fn side_panel_width(&self, v: LayoutRect) -> f32 {
        let s = self.sizes();
        let max = self.max_width_limit().or(f32::INFINITY);
        self.side_width
            .unwrap_or(s.side_max_width)
            .max(s.side_min_width)
            .min(max)
            .min(if self.modal {
                (v.width - SIDE_SCRIM_GUTTER).max(0.0)
            } else {
                v.width.max(0.0)
            })
    }

    /// Reads the natural height of the content (the box inside the scroll
    /// view). A settled sheet follows a new height at once; one that is moving
    /// gets the new target on its next tick.
    /// A modal opened after this one, in the page it wraps, is on top: Escape,
    /// Back and the focus trap go to it.
    /// Predictive Back: the panel shrinks toward the edge it came from, by up
    /// to 48 dp across and 24 dp along (Compose `ModalBottomSheet`).
    pub(super) fn back_matrix(&self, panel: LayoutRect) -> Affine2 {
        let p = self.back.clamp(0.0, 1.0);
        if p <= 0.0 || panel.width <= 1.0 || panel.height <= 1.0 {
            return Affine2::IDENTITY;
        }
        match self.kind {
            Kind::Bottom => {
                Affine2::scale(1.0 - 48.0 * p / panel.width, 1.0 - 24.0 * p / panel.height)
                    .around(panel.x + panel.width * 0.5, panel.y + panel.height)
            }
            Kind::Side => {
                // Toward the edge the panel came from.
                let edge = if self.rtl {
                    panel.x
                } else {
                    panel.x + panel.width
                };
                Affine2::scale(1.0 - 48.0 * p / panel.width, 1.0 - 24.0 * p / panel.height)
                    .around(edge, panel.y + panel.height * 0.5)
            }
        }
    }

    /// Where the panel is and how opaque: its entrance and the predictive Back.
    pub(super) fn pose(&self, panel: LayoutRect) -> (Affine2, f32) {
        let back = self.back_matrix(panel);
        if self.entrance.is_own() {
            return (back, 1.0);
        }
        let reduced = self.reduced == Some(true);
        let (pose, opacity) = self.entrance.pose(panel, self.emerge.value(), reduced);
        (back.then(pose), opacity)
    }

    /// Moves the panel `dt` seconds ahead; `true` while it moves.
    pub(super) fn advance_panel(&mut self, dt: f32) -> bool {
        let held = self.drag.is_some() || self.wheel_drag.is_some();
        let open = self.controller.is_open();
        if self.entrance.is_own() {
            if held {
                return false;
            }
            self.progress.set_target(self.target_progress());
            return self.progress.tick(dt);
        }
        // In place: the full size at once, and it keeps it while it leaves.
        self.emerge.set_target(if open { 1.0 } else { 0.0 });
        if open && !self.visible_panel() {
            self.progress.snap_to(self.target_progress());
        }
        let emerging = self.emerge.tick(dt);
        let sizing = open && !held && {
            self.progress.set_target(self.target_progress());
            self.progress.tick(dt)
        };
        if !open && !emerging && !held {
            self.progress.snap_to(0.0);
        }
        emerging || sizing
    }

    /// The panel has a size, whether it is to open or to leave.
    fn visible_panel(&self) -> bool {
        self.progress.value() > 0.5 * self.epsilon()
    }

    pub(super) fn base_on_top(&self) -> bool {
        self.base.top_modal_stamp() > self.modal_stamp()
    }

    pub(super) fn measure_content(&mut self, boxes: &LayoutBoxes, v: LayoutRect) {
        if self.kind != Kind::Bottom {
            return;
        }
        let Some(inner) = self.panel.content.children().first().map(|c| c.id()) else {
            return;
        };
        let Some(height) = boxes.get(&inner).map(|r| r.height) else {
            return;
        };
        if self.natural.get().is_some_and(|n| (n - height).abs() < 0.5) {
            return;
        }
        let before = self.height_of(self.controller.state(), v);
        let settled = self.drag.is_none()
            && self.wheel_drag.is_none()
            && (self.progress.value() - before).abs() < 0.5;
        self.natural.set(Some(height));
        // The expanded height and the content box follow it.
        self.retained.mark(Dirty::LAYOUT | Dirty::PAINT);
        if settled && self.measured {
            self.progress.snap_to(self.target_progress());
        }
    }

    /// What an event or a gesture can change in the sheet's own
    /// paint (position, predictive Back, focus, handle and close states,
    /// the drag).
    pub(super) fn paint_key(&self) -> SheetPaintKey {
        (
            self.progress.value().to_bits() ^ self.emerge.value().to_bits().rotate_left(16),
            self.back.to_bits(),
            self.focused,
            self.handle,
            self.close_flags,
            self.drag.map(|d| d.moved),
            self.wheel_drag.is_some(),
        )
    }

    /// Scroll offset of the content (the sheet wraps it in a scroll view).
    fn content_offset(&self) -> f32 {
        self.panel
            .content
            .as_any()
            .downcast_ref::<Md3ScrollView>()
            .map_or(0.0, Md3ScrollView::scroll_offset)
    }

    /// Nested scroll (Compose `ModalBottomSheet`): a scroll over the content
    /// first grows the sheet up to expanded, and, with the content at its top,
    /// a scroll back lowers the sheet; only the rest scrolls the content.
    pub(super) fn nested_wheel(&mut self, delta_y: f32) -> Option<EventResponse> {
        if self.kind != Kind::Bottom || !delta_y.is_finite() {
            return None;
        }
        // A touch pan over the content wins over a body drag that started on
        // the same press (the host turns the contact into scrolling).
        self.drag = None;
        let v = self.viewport.get();
        let height = self.progress.value();
        let max = self.expanded_height(v);
        let min = if self.modal {
            0.0
        } else {
            self.height_of(SheetState::Peek, v)
        };
        let next = if delta_y < 0.0 && height < max - 0.5 {
            (height - delta_y).min(max)
        } else if delta_y > 0.0 && self.content_offset() <= 0.5 && height > min + 0.5 {
            (height - delta_y).max(min)
        } else {
            return None;
        };
        self.progress.snap_to(next);
        let mut wheel = self.wheel_drag.unwrap_or(WheelDrag {
            velocity: Velocity::default(),
            idle: 0.0,
        });
        wheel.velocity.sample(-delta_y);
        wheel.idle = 0.0;
        self.wheel_drag = Some(wheel);
        Some(EventResponse::Consumed)
    }

    pub(super) fn start_body_drag(&mut self, x: f32, y: f32) {
        self.drag = Some(Drag {
            start_y: y,
            start_height: self.progress.value(),
            last_y: y,
            start_x: x,
            last_x: x,
            ..Drag::default()
        });
    }

    /// A press the content took (`target`) also becomes a drag
    /// candidate of the bottom sheet, unless the content holds the pointer
    /// itself (its own drag) or body drags are off.
    pub(super) fn note_content_press(&mut self, target: WidgetId, x: f32, y: f32) {
        if self.kind != Kind::Bottom
            || !self.body_drag
            || !self.visible()
            || self.drag.is_some()
            || self.panel.content.active_capture_widget().is_some()
        {
            return;
        }
        self.content_press = Some(target);
        self.start_body_drag(x, y);
    }

    /// Sends `event` to the content widget that took the press.
    pub(super) fn forward_to_content_press(&mut self, event: &DomEvent) -> EventResponse {
        let Some(target) = self.content_press else {
            return EventResponse::Ignored;
        };
        let g = self.geo(self.viewport.get());
        let response = self
            .panel
            .content
            .dispatch_event_to_target(target, event, g.content);
        if response != EventResponse::Ignored {
            self.layout.invalidate();
        }
        response
    }

    /// The sheet took the gesture: the pressed content widget lets go.
    pub(super) fn cancel_content_press(&mut self) {
        if self.content_press.is_some() {
            self.forward_to_content_press(&DomEvent::new(DomEventKind::PointerCancel));
            self.content_press = None;
        }
    }

    pub(super) fn geo(&self, v: LayoutRect) -> Geo {
        let s = *self.sizes();
        match self.kind {
            Kind::Bottom => {
                let w = self.max_width_limit().limit(v.width);
                let h = self.progress.value().max(0.0);
                let panel = LayoutRect::new(v.x + (v.width - w) * 0.5, v.y + v.height - h, w, h);
                let header = LayoutRect::new(panel.x, panel.y, w, s.drag_handle_area);
                // The content stays above the gesture bar; the panel does not.
                let full = self.expanded_height(v) - s.drag_handle_area - self.insets.get()[2];
                let touch = self.metrics.components().touch_target;
                // X at the end of the handle row, clear of the centered
                // handle (on the left in RTL).
                let close = mirror_rect(
                    LayoutRect::new(
                        panel.x + w - touch - 8.0,
                        header.y + (s.drag_handle_area - touch) * 0.5,
                        touch,
                        touch,
                    ),
                    panel,
                    self.rtl,
                );
                Geo {
                    panel,
                    header,
                    close,
                    content: LayoutRect::new(panel.x, header.y + header.height, w, full.max(0.0)),
                }
            }
            Kind::Side => {
                let w = self.side_panel_width(v);
                let r = self.progress.value().clamp(0.0, 1.0);
                let [top, _, bottom, _] = self.insets.get();
                // Anchored to the end edge: the right in LTR, the left in RTL.
                let panel = mirror_rect(
                    LayoutRect::new(v.x + v.width - w * r, v.y, w, v.height),
                    v,
                    self.rtl,
                );
                let header = LayoutRect::new(panel.x, panel.y + top, w, s.side_header_height);
                let touch = self.metrics.components().touch_target;
                let close = mirror_rect(
                    LayoutRect::new(
                        panel.x + w - touch - (s.side_header_height - touch) * 0.5,
                        header.y + (s.side_header_height - touch) * 0.5,
                        touch,
                        touch,
                    ),
                    panel,
                    self.rtl,
                );
                Geo {
                    panel,
                    header,
                    close,
                    content: LayoutRect::new(
                        panel.x,
                        header.y + header.height,
                        w,
                        (v.height - top - s.side_header_height - bottom).max(0.0),
                    ),
                }
            }
        }
    }

    /// The close button (X) is drawn: side sheets, and modal bottom sheets.
    pub(super) fn shows_close(&self) -> bool {
        self.close_button && !self.required && (self.kind == Kind::Side || self.modal)
    }

    pub(super) fn handle_visual(&self, header: LayoutRect) -> LayoutRect {
        let s = self.sizes();
        centered(header, s.drag_handle_width, s.drag_handle_height)
    }

    /// Sensitive area of the handle (48 dp touch target).
    pub(super) fn handle_target(&self, header: LayoutRect) -> LayoutRect {
        let touch = self.metrics.components().touch_target;
        centered(
            header,
            touch.max(self.sizes().drag_handle_width),
            header.height,
        )
    }

    pub(super) fn set_by_user(&mut self, state: SheetState) -> EventResponse {
        if self.required && state == SheetState::Hidden {
            return EventResponse::Consumed;
        }
        if self.controller.state() != state {
            if self.confirm.as_ref().is_some_and(|confirm| !confirm(state)) {
                // Refused: the sheet goes back to where it was.
                return EventResponse::Consumed;
            }
            self.controller.set_state(state);
            if let Some(cb) = &self.on_state_change {
                cb(state);
            }
        }
        EventResponse::Consumed
    }

    fn cycle(&mut self) -> EventResponse {
        let next = match self.controller.state() {
            SheetState::Expanded => SheetState::Partial,
            _ => SheetState::Expanded,
        };
        self.set_by_user(next)
    }

    /// Opens a bottom sheet to its highest state when `target`, in its content,
    /// lies below the window: scrolling the content alone would leave it there.
    /// Whether it did.
    pub(super) fn raise_for(&mut self, target: WidgetId) -> bool {
        if self.kind != Kind::Bottom {
            return false;
        }
        let v = self.viewport.get();
        let mut boxes = LayoutBoxes::default();
        self.layout.collect(
            self.panel.content.as_ref(),
            self.geo(v).content,
            v,
            &mut Vec::new(),
            &mut boxes,
        );
        let below = boxes
            .get(&target)
            .is_some_and(|r| r.y + r.height > v.y + v.height);
        let highest = self.reachable().last().copied();
        match highest.filter(|state| below && *state != self.controller.state()) {
            Some(state) => {
                self.set_by_user(state);
                self.controller.state() == state
            }
            None => false,
        }
    }

    pub(super) fn step(&mut self, up: bool) -> EventResponse {
        let order = self.reachable();
        let current = self.controller.state();
        let Some(i) = order.iter().position(|s| *s == current) else {
            return EventResponse::Ignored;
        };
        let j = if up {
            (i + 1).min(order.len() - 1)
        } else {
            i.saturating_sub(1)
        };
        if j == i {
            return EventResponse::Consumed;
        }
        let Some(&target) = order.get(j) else {
            return EventResponse::Ignored;
        };
        self.set_by_user(target)
    }

    pub(super) fn release_drag(&mut self, velocity: f32) -> EventResponse {
        let v = self.viewport.get();
        let height = self.progress.value();
        let states: Vec<SheetState> = self.reachable().into_iter().collect();
        let heights: Vec<f32> = states.iter().map(|s| self.height_of(*s, v)).collect();
        // A fling goes on to the next height in its direction; otherwise the
        // nearest one wins, and on a tie (a short content makes partial and
        // expanded the same height) the taller state, so partial is skipped.
        let best = Inertia::pick_detent(&heights, height, velocity, FLING_VELOCITY)
            .and_then(|index| states.get(index).copied())
            .unwrap_or(SheetState::Partial);
        self.set_by_user(best)
    }

    pub(super) fn owns(widget: &dyn Widget, id: WidgetId) -> bool {
        iron_engine_core::core::widget::find_widget(widget, id).is_some()
    }

    pub(super) fn handle_bottom(&mut self, event: &DomEvent) -> EventResponse {
        let v = self.viewport.get();
        let g = self.geo(v);
        let target = self.handle_target(g.header);
        let inside = g.panel.contains_point(event.client_x, event.client_y);
        let on_handle = self.visible() && target.contains_point(event.client_x, event.client_y);
        let on_close = self.shows_close()
            && self.visible()
            && g.close.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::PointerDown { .. } if on_close && self.drag.is_none() => {
                self.close_flags.pressed = true;
                return EventResponse::Consumed;
            }
            DomEventKind::PointerUp { .. } if self.close_flags.pressed => {
                self.close_flags.pressed = false;
                return EventResponse::Consumed;
            }
            DomEventKind::Click if on_close && !self.suppress_click => {
                return self.set_by_user(SheetState::Hidden);
            }
            DomEventKind::AccessibilityItem {
                target,
                activate: true,
            } if target == self.close_id => {
                return self.set_by_user(SheetState::Hidden);
            }
            _ => {}
        }
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                return EventResponse::Handled;
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.handle = InteractionFlags::default();
                return EventResponse::Handled;
            }
            _ => {}
        }
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                if let Some(mut drag) = self.drag {
                    let delta = event.client_y - drag.last_y;
                    drag.last_y = event.client_y;
                    drag.velocity.sample(-delta);
                    let height = (drag.start_height + (drag.start_y - event.client_y))
                        .clamp(0.0, self.expanded_height(v));
                    // Over content that took the press, a sideways
                    // movement is the content's (a swipe on an item): the
                    // pointer goes back to it. The handle and an empty body
                    // only look at the vertical travel.
                    let dx = if self.content_press.is_some() {
                        event.client_x - drag.start_x
                    } else {
                        0.0
                    };
                    match DragGate::along(DragAxis::Y, DRAG_SLOP)
                        .classify(dx, drag.start_y - event.client_y)
                    {
                        DragGateState::Dragging if !drag.moved => {
                            drag.moved = true;
                            self.cancel_content_press();
                        }
                        DragGateState::Rejected if self.content_press.is_some() => {
                            self.drag = None;
                            return self.forward_to_content_press(event);
                        }
                        _ => {}
                    }
                    self.drag = Some(drag);
                    if drag.moved {
                        self.progress.snap_to(height);
                    }
                    return EventResponse::Consumed;
                }
                let previous = std::mem::replace(&mut self.handle.hovered, on_handle);
                if previous != on_handle {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if std::mem::replace(&mut self.handle.hovered, false) {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if on_handle => {
                self.handle.pressed = true;
                self.drag = Some(Drag {
                    start_y: event.client_y,
                    start_height: self.progress.value(),
                    last_y: event.client_y,
                    ..Drag::default()
                });
                EventResponse::Consumed
            }
            DomEventKind::PointerDown { .. } if inside && self.visible() && self.drag.is_none() => {
                // The panel body drags the sheet too, not only the handle.
                self.start_body_drag(event.client_x, event.client_y);
                EventResponse::Consumed
            }
            DomEventKind::PointerDown { .. } | DomEventKind::PointerUp { .. }
                if (self.modal || inside) && self.visible() && self.drag.is_none() =>
            {
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } => {
                self.handle.pressed = false;
                match self.drag.take() {
                    Some(drag) if drag.moved => {
                        self.suppress_click = true;
                        self.release_drag(drag.velocity.at_release())
                    }
                    // A press that never moved: the content widget that took
                    // it gets the release (and the host's click after it).
                    Some(_) if self.content_press.is_some() => {
                        let response = self.forward_to_content_press(event);
                        self.content_press = None;
                        response.merge(EventResponse::Consumed)
                    }
                    Some(_) => EventResponse::Consumed,
                    None => EventResponse::Ignored,
                }
            }
            DomEventKind::PointerCancel => {
                self.handle = InteractionFlags::default();
                self.drag = None;
                self.cancel_content_press();
                EventResponse::Handled
            }
            DomEventKind::Click if std::mem::take(&mut self.suppress_click) => {
                EventResponse::Consumed
            }
            DomEventKind::Click if on_handle => self.cycle(),
            DomEventKind::Click if self.modal && self.visible() && !inside => {
                self.set_by_user(SheetState::Hidden)
            }
            DomEventKind::Click if self.modal && self.visible() => EventResponse::Consumed,
            DomEventKind::AccessibilityItem { target, activate } if target == self.handle_id => {
                if activate {
                    self.cycle()
                } else {
                    self.focused = true;
                    EventResponse::Handled
                }
            }
            DomEventKind::KeyDown { .. } if !self.visible() => EventResponse::Ignored,
            _ if is_activation_key(event) => self.cycle(),
            _ => match key_code(event) {
                Some(KEY_ESCAPE) if self.modal => self.set_by_user(SheetState::Hidden),
                Some(KEY_UP) => self.step(true),
                Some(KEY_DOWN) => self.step(false),
                // The scroll action of assistive technology on the panel.
                Some(vk::PageDown) if self.modal => self.step(true),
                _ => EventResponse::Ignored,
            },
        }
    }

    pub(super) fn handle_side(&mut self, event: &DomEvent) -> EventResponse {
        let v = self.viewport.get();
        let g = self.geo(v);
        let over_close = self.shows_close()
            && self.visible()
            && g.close.contains_point(event.client_x, event.client_y);
        let inside = g.panel.contains_point(event.client_x, event.client_y);
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                return EventResponse::Handled;
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.close_flags = InteractionFlags::default();
                return EventResponse::Handled;
            }
            _ => {}
        }
        // Swipe to dismiss: the panel follows a horizontal drag toward its
        // edge; released past half its width or flung, it closes.
        if let Some(mut drag) = self.drag {
            match event.kind {
                DomEventKind::PointerMove { .. } => {
                    let w = self.side_panel_width(v).max(1.0);
                    // The panel is dismissed toward its edge, the
                    // right in LTR and the left in RTL.
                    let toward_edge = if self.rtl { -1.0 } else { 1.0 };
                    let delta = (event.client_x - drag.last_x) * toward_edge;
                    drag.last_x = event.client_x;
                    drag.velocity.sample(-delta);
                    let dx = (event.client_x - drag.start_x) * toward_edge;
                    if DragGate::along(DragAxis::X, DRAG_SLOP).classify(dx, 0.0)
                        == DragGateState::Dragging
                    {
                        drag.moved = true;
                    }
                    self.drag = Some(drag);
                    if drag.moved {
                        self.progress
                            .snap_to((drag.start_height - dx / w).clamp(0.0, 1.0));
                    }
                    return EventResponse::Consumed;
                }
                DomEventKind::PointerUp { .. } => {
                    self.drag = None;
                    self.close_flags.pressed = false;
                    if !drag.moved {
                        return EventResponse::Consumed;
                    }
                    self.suppress_click = true;
                    let fling = drag.velocity.at_release();
                    let closes = fling < -FLING_VELOCITY
                        || (fling <= FLING_VELOCITY && self.progress.value() < 0.5);
                    return if closes {
                        self.set_by_user(SheetState::Hidden)
                    } else {
                        EventResponse::Consumed
                    };
                }
                DomEventKind::PointerCancel => {
                    self.drag = None;
                    return EventResponse::Handled;
                }
                _ => {}
            }
        }
        match event.kind {
            DomEventKind::Click if std::mem::take(&mut self.suppress_click) => {
                return EventResponse::Consumed;
            }
            DomEventKind::PointerDown { .. }
                if inside && self.visible() && self.controller.is_open() =>
            {
                if over_close {
                    self.close_flags.pressed = true;
                }
                self.start_body_drag(event.client_x, event.client_y);
                return EventResponse::Consumed;
            }
            _ => {}
        }
        match event.kind {
            DomEventKind::PointerEnter | DomEventKind::PointerMove { .. } => {
                let previous = std::mem::replace(&mut self.close_flags.hovered, over_close);
                if previous != over_close {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerLeave => {
                if std::mem::replace(&mut self.close_flags.hovered, false) {
                    EventResponse::Handled
                } else {
                    EventResponse::Ignored
                }
            }
            DomEventKind::PointerDown { .. } if over_close => {
                self.close_flags.pressed = true;
                EventResponse::Consumed
            }
            DomEventKind::PointerUp { .. } if self.close_flags.pressed => {
                self.close_flags.pressed = false;
                EventResponse::Consumed
            }
            DomEventKind::PointerCancel => {
                self.close_flags = InteractionFlags::default();
                EventResponse::Handled
            }
            DomEventKind::PointerDown { .. } | DomEventKind::PointerUp { .. }
                if self.visible() && (self.modal || inside) =>
            {
                EventResponse::Consumed
            }
            DomEventKind::Click if over_close => self.set_by_user(SheetState::Hidden),
            DomEventKind::Click if self.modal && self.visible() && !inside => {
                self.set_by_user(SheetState::Hidden)
            }
            DomEventKind::Click if self.modal && self.visible() => EventResponse::Consumed,
            DomEventKind::AccessibilityItem { target, activate } if target == self.close_id => {
                if activate {
                    self.set_by_user(SheetState::Hidden)
                } else {
                    self.focused = true;
                    EventResponse::Handled
                }
            }
            DomEventKind::KeyDown { .. } if !self.visible() => EventResponse::Ignored,
            _ if is_activation_key(event) && self.shows_close() => {
                self.set_by_user(SheetState::Hidden)
            }
            _ => match key_code(event) {
                Some(KEY_ESCAPE) => self.set_by_user(SheetState::Hidden),
                _ => EventResponse::Ignored,
            },
        }
    }

    pub(super) fn target_progress(&self) -> f32 {
        let v = self.viewport.get();
        match self.kind {
            Kind::Bottom => self.height_of(self.controller.state(), v),
            Kind::Side => {
                if self.controller.is_open() {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    pub(super) fn scrim_alpha(&self, v: LayoutRect) -> f32 {
        let full = match self.kind {
            Kind::Bottom => self.partial_height_in(v).max(1.0),
            Kind::Side => 1.0,
        };
        let r = (self.progress.value() / full).clamp(0.0, 1.0);
        let emerged = match self.entrance.is_own() {
            true => 1.0,
            false => self.emerge.value(),
        };
        self.sizes().scrim_opacity * r * emerged
    }
}
