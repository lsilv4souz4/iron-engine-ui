//! Widget implementation of `Md3TimePicker`.

use super::*;
use iron_controls::widget_kit::expressive_support::baseline_offset;
use iron_engine_core::core::dirty::Dirty;
use iron_engine_core::core::keyboard::vk;

impl Md3TimePicker {
    /// Everything the height measure reads besides the style and the metrics.
    fn layout_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(
            self.hours,
            self.minutes,
            self.is_pm,
            self.mode == DialMode::Hours,
            self.h24,
        ))
    }

    /// The public fields that are drawn (they change with no mark):
    /// the layout key's and the focus.
    fn paint_key(&self) -> u64 {
        iron_engine_core::layout::layout_key(&(self.layout_key(), self.is_focused))
    }
}

impl Widget for Md3TimePicker {
    fn is_focusable(&self) -> bool {
        true
    }
    fn focus_ring(
        &self,
        rect: LayoutRect,
        theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        // The painted container is the 16 dp card of the whole picker.
        iron_engine_core::core::widget::FocusRing::slot_with(
            theme,
            rect,
            md3_design::app_style::StyleSlot::TimePicker,
            &md3_design::app_style::StyleOverride::NONE,
        )
    }
    fn accessibility_node(
        &self,
        r: LayoutRect,
    ) -> Option<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        let value = if self.h24 {
            format!("{:02}:{:02}", self.hours_24(), self.minutes)
        } else {
            format!(
                "{:02}:{:02} {}",
                self.hours,
                self.minutes,
                if self.is_pm { "PM" } else { "AM" }
            )
        };
        Some(
            AccessibleNode::new(self.id, AccessibilityRole::Group, r)
                .with_label(self.strings.time_label)
                .with_value(value)
                .with_focusable(!self.disabled)
                .with_focused(self.is_focused)
                .with_disabled(self.disabled),
        )
    }
    fn virtual_accessibility_nodes(
        &self,
        rect: LayoutRect,
    ) -> Vec<iron_engine_core::core::accessibility::AccessibleNode> {
        use iron_engine_core::core::accessibility::{AccessibilityRole, AccessibleNode};
        let (hour_r, min_r) = self.digit_bounds(rect);
        let hour = if self.h24 {
            self.hours_24()
        } else {
            self.hours
        };
        let mut nodes = vec![
            AccessibleNode::new(self.part_ids[0], AccessibilityRole::SpinButton, hour_r)
                .with_label(self.strings.time_picker_hour)
                .with_value(format!("{hour:02}"))
                .with_selected(self.mode == DialMode::Hours)
                .with_disabled(self.disabled),
            AccessibleNode::new(self.part_ids[1], AccessibilityRole::SpinButton, min_r)
                .with_label(self.strings.time_picker_minute)
                .with_value(format!("{:02}", self.minutes))
                .with_selected(self.mode == DialMode::Minutes)
                .with_disabled(self.disabled),
        ];
        if let Some(period) = self.period_bounds(rect) {
            nodes.push(
                AccessibleNode::new(self.part_ids[2], AccessibilityRole::Button, period)
                    .with_label(self.strings.time_picker_period)
                    .with_value(if self.is_pm { "PM" } else { "AM" })
                    .with_disabled(self.disabled),
            );
        }
        nodes
    }
    fn id(&self) -> WidgetId {
        self.id
    }

    fn dirty_flags(&self) -> Option<&iron_engine_core::core::dirty::DirtyFlags> {
        Some(self.retained.flags())
    }

    fn retained_layout(&self) -> bool {
        true
    }

    /// The time and the dial mode are public fields: the key is checked too.
    fn layout_clean(&self) -> bool {
        self.retained.is_clean() && self.painted.matches(self.paint_key())
    }

    /// Only the disabled source can start work on its own: while it has a change
    /// waiting, `tick` applies it.
    fn tick_idle(&self) -> bool {
        !self.retained.flags().needs_tick()
            && self.disabled_bind.as_ref().is_none_or(|b| !b.has_pending())
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.metrics = ctx.ui_metrics;
        // A public field written since the last layout is a repaint
        // (the paint is retained; it was painted again on every frame).
        if self.painted.note(self.paint_key()) {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        self.strings = ctx.strings();
        // Only the text data goes to the measurement; the widget is not cloned.
        let text = self.text();
        let mut style = FlexDivStyle::col().with_width(CssValue::Percent(100.0));
        self.max_width.apply(&mut style);
        style.flex_shrink = 0.0;
        let key = self.layout_key();
        self.keyed.set(key);
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_height_measured_node(&style, ctx, move |width| {
                (text.dial_center_y(width) + 100.0).max(300.0)
            })
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    fn render(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        instances: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let s = theme.scheme();
        let look = theme.slot(md3_design::app_style::StyleSlot::TimePicker, rect.height);
        instances.push(iron_controls::widget_kit::style::paint_surface(
            theme, &look, rect, clip, 1.0,
        ));

        // Dial face circle (center at cx, cy, radius 80)
        let cx = rect.x + (rect.width * 0.5);
        let cy = rect.y + self.dial_center_y(rect.width);
        let dial_radius = Self::dial_radius(rect.width);
        let dial = theme.slot(
            md3_design::app_style::StyleSlot::TimePickerDial,
            dial_radius * 2.0,
        );

        instances.push(GpuPrimitiveInstance {
            bounds: [
                cx - dial_radius,
                cy - dial_radius,
                dial_radius * 2.0,
                dial_radius * 2.0,
            ],
            clip_bounds: clip.to_array(),
            corner_radii: [dial_radius, dial_radius, dial_radius, dial_radius],
            bg_color: dial.fill.to_linear_f32_rgba(),
            state_color: [0.0; 4],
            border_color: dial
                .border
                .map_or(md3_design::color::Argb::TRANSPARENT, |(color, _)| color)
                .to_linear_f32_rgba(),
            ripple_data: [0.0; 4],
            shadow_data: [0.0; 4],
            shadow_key: [0.0; 4],
            notch_data: [0.0; 4],
        });

        // Pointer hand knob
        let angle_rad = (self.hand_angle() - 90.0).to_radians();
        let mut knob_r = dial_radius - 16.0;
        if self.on_inner_ring() {
            knob_r = Self::inner_ring(knob_r);
        }
        let kx = cx + angle_rad.cos() * knob_r;
        let ky = cy + angle_rad.sin() * knob_r;

        instances.push(GpuPrimitiveInstance {
            bounds: [kx - 14.0, ky - 14.0, 28.0, 28.0],
            clip_bounds: clip.to_array(),
            corner_radii: iron_controls::widget_kit::style::corners(
                theme,
                md3_design::tokens::CornerRole::Medium,
                0.0,
            ),
            bg_color: s.primary.to_linear_f32_rgba(),
            state_color: [0.0; 4],
            border_color: [0.0; 4],
            ripple_data: [0.0; 4],
            shadow_data: [1.0, 2.0, 0.0, 0.15],
            shadow_key: [0.0; 4],
            notch_data: [0.0; 4],
        });

        // Center pivot
        instances.push(GpuPrimitiveInstance {
            bounds: [cx - 4.0, cy - 4.0, 8.0, 8.0],
            clip_bounds: clip.to_array(),
            corner_radii: iron_controls::widget_kit::style::corners(
                theme,
                md3_design::tokens::CornerRole::ExtraSmall,
                0.0,
            ),
            bg_color: s.primary.to_linear_f32_rgba(),
            state_color: [0.0; 4],
            border_color: [0.0; 4],
            ripple_data: [0.0; 4],
            shadow_data: [0.0; 4],
            shadow_key: [0.0; 4],
            notch_data: [0.0; 4],
        });
    }

    fn render_text(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        text_commands: &mut Vec<TextDrawCommand>,
    ) {
        let s = theme.scheme();
        let mut top = rect.y + 8.0;
        for (section, (lines, style, line_height)) in
            self.text_sections(rect.width).into_iter().enumerate()
        {
            for line in lines {
                text_commands.push(TextDrawCommand::styled(
                    line,
                    rect.x + 20.0,
                    top + line_height * 0.5 + baseline_offset(style.size),
                    &style,
                    if section == 1 {
                        s.primary
                    } else {
                        s.on_surface
                    }
                    .to_linear_f32_rgba(),
                    clip.intersect(rect).to_array(),
                ));
                top += line_height;
            }
        }
        if !self.dial_numbers {
            return;
        }
        // Dial numbers (optional): hours, or minutes in steps of 5.
        let cx = rect.x + (rect.width * 0.5);
        let cy = rect.y + self.dial_center_y(rect.width);
        let knob_r = Self::dial_radius(rect.width) - 16.0;
        let outer = self.metrics.type_style(TypeRole::BodyLarge);
        let inner = self.metrics.type_style(TypeRole::BodySmall);
        let color = s.on_surface.to_linear_f32_rgba();
        let clip = clip.intersect(rect).to_array();
        let mut put = |label: String, slot: u32, radius: f32, style: &TypeStyle| {
            let a = (slot as f32 * 30.0 - 90.0).to_radians();
            let w = TextLayout::shape_styled(&label, style).width;
            text_commands.push(TextDrawCommand::styled(
                label,
                cx + a.cos() * radius - w * 0.5,
                cy + a.sin() * radius + baseline_offset(style.size),
                style,
                color,
                clip,
            ));
        };
        for slot in 0..12u32 {
            match self.mode {
                DialMode::Minutes => put(format!("{:02}", slot * 5), slot, knob_r, &outer),
                DialMode::Hours if self.h24 => {
                    put(format!("{slot:02}"), slot, knob_r, &outer);
                    put(
                        format!("{}", slot + 12),
                        slot,
                        Self::inner_ring(knob_r),
                        &inner,
                    );
                }
                DialMode::Hours => put(
                    format!("{}", if slot == 0 { 12 } else { slot }),
                    slot,
                    knob_r,
                    &outer,
                ),
            }
        }
    }

    fn set_wakeup_notifier(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        Bind::wake(self.disabled_bind.as_ref(), &wake);
    }

    fn tick(&mut self, _dt: f32) -> bool {
        let changed = Bind::sync(self.disabled_bind.as_ref(), &mut self.disabled);
        if changed {
            self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        }
        changed
    }

    fn handle_event(&mut self, event: &DomEvent, rect: LayoutRect) -> EventResponse {
        if self.disabled {
            return EventResponse::Ignored;
        }
        // Focus, mode, drag and the time itself are all painted.
        self.retained.mark(Dirty::PAINT | Dirty::TEXT);
        match event.kind {
            DomEventKind::Focus => {
                self.is_focused = true;
                return EventResponse::Handled;
            }
            DomEventKind::Blur => {
                self.is_focused = false;
                return EventResponse::Handled;
            }
            DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                alt: false,
                ..
            } => {
                match key_code {
                    vk::ArrowLeft | vk::ArrowRight => {
                        self.mode = if self.mode == DialMode::Hours {
                            DialMode::Minutes
                        } else {
                            DialMode::Hours
                        }
                    }
                    vk::ArrowUp | vk::ArrowDown => {
                        let step = if key_code == vk::ArrowUp { 1 } else { -1 };
                        match self.mode {
                            DialMode::Hours if self.h24 => {
                                let h = (self.hours_24() as i32 + step).rem_euclid(24) as u32;
                                self.set_hours_24(h);
                            }
                            DialMode::Hours => {
                                self.hours = ((self.hours.clamp(1, 12) as i32 - 1 + step)
                                    .rem_euclid(12)
                                    + 1) as u32
                            }
                            // One minute step at a time, on the grid of the
                            // hour that the limits, the wheel and `clamp` share.
                            DialMode::Minutes => {
                                self.minutes = self.limits.step_minutes(self.minutes, step > 0);
                            }
                        }
                        self.notify_selected();
                    }
                    // The 24 h clock has no AM/PM to swap.
                    vk::Space if !self.h24 => {
                        self.is_pm = !self.is_pm;
                        self.notify_selected();
                    }
                    _ => return EventResponse::Ignored,
                }
                return EventResponse::Consumed;
            }
            DomEventKind::PointerDown { x, y, .. } => {
                self.swallow_click = false;
                self.dragged = false;
                let cx = rect.x + (rect.width * 0.5);
                let cy = rect.y + self.dial_center_y(rect.width);
                let (dx, dy) = (x - cx, y - cy);
                let dist = (dx * dx + dy * dy).sqrt();
                self.pressed = dist <= Self::dial_radius(rect.width) + 5.0;
                return if self.pressed {
                    EventResponse::Consumed
                } else {
                    EventResponse::Ignored
                };
            }
            DomEventKind::PointerMove { x, y } if self.pressed => {
                if self.pick_dial(rect, x, y, false) {
                    self.dragged = true;
                }
                return EventResponse::Consumed;
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel if self.pressed => {
                self.pressed = false;
                if self.dragged {
                    self.dragged = false;
                    self.swallow_click = true;
                    if self.mode == DialMode::Hours {
                        self.mode = DialMode::Minutes;
                    }
                    self.notify_selected();
                }
                return EventResponse::Consumed;
            }
            _ => {}
        }
        if let DomEventKind::Click = event.kind {
            if std::mem::take(&mut self.swallow_click) {
                return EventResponse::Consumed;
            }
            let (x, y) = (event.client_x, event.client_y);
            if rect.contains_point(x, y) {
                if self
                    .period_bounds(rect)
                    .is_some_and(|r| r.contains_point(x, y))
                {
                    self.is_pm = !self.is_pm;
                    self.notify_selected();
                    return EventResponse::Consumed;
                }
                // Only the digits switch the mode: hour → hours, minutes → minutes.
                let (hour_r, min_r) = self.digit_bounds(rect);
                if hour_r.contains_point(x, y) {
                    self.mode = DialMode::Hours;
                    return EventResponse::Consumed;
                }
                if min_r.contains_point(x, y) {
                    self.mode = DialMode::Minutes;
                    return EventResponse::Consumed;
                }

                if self.pick_dial(rect, x, y, true) {
                    if self.mode == DialMode::Hours {
                        self.mode = DialMode::Minutes; // auto-advance to minutes
                    }
                    self.notify_selected();
                    return EventResponse::Consumed;
                }
            }
        }
        EventResponse::Ignored
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn space() -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: 32,
            shift: false,
            ctrl: false,
            alt: false,
        })
    }

    /// In 24 h mode there is no AM/PM, so Space does nothing: 09:00
    /// stays 09:00 and no change is reported. In 12 h it still swaps the period.
    #[test]
    fn space_only_swaps_the_period_on_a_12_hour_clock() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let mut picker = Md3TimePicker::new(9, 0, false)
            .with_24h(true)
            .with_on_time_selected(move |h, m, pm| log.borrow_mut().push((h, m, pm)));
        let rect = LayoutRect::new(0.0, 0.0, 328.0, 520.0);
        let response = picker.handle_event(&space(), rect);
        assert_eq!(response, EventResponse::Ignored);
        assert_eq!(picker.hours_24(), 9, "09:00 stays 09:00");
        assert!(
            seen.borrow().is_empty(),
            "nothing changed, nothing is reported"
        );

        let mut twelve = Md3TimePicker::new(9, 0, false);
        twelve.handle_event(&space(), rect);
        assert_eq!(twelve.hours_24(), 21);
    }

    fn arrow(up: bool) -> DomEvent {
        DomEvent::new(DomEventKind::KeyDown {
            key_code: if up { 38 } else { 40 },
            shift: false,
            ctrl: false,
            alt: false,
        })
    }

    /// The dial keeps the time between the earliest and latest times and
    /// on the minute step, by keyboard and by builder, with the same rule
    /// as `Md3TimeWheel`.
    #[test]
    fn time_limits_keep_the_dial_inside() {
        let rect = LayoutRect::new(0.0, 0.0, 328.0, 520.0);
        let mut picker = Md3TimePicker::new(7, 10, false)
            .with_24h(true)
            .with_min_time((8, 30))
            .with_max_time((17, 0))
            .with_minute_step(15);
        assert_eq!(
            (picker.hours_24(), picker.minutes),
            (8, 30),
            "moved up to the earliest"
        );
        assert_eq!(picker.time_limits().minute_step, 15);
        picker.set_mode(DialMode::Minutes);
        picker.handle_event(&arrow(true), rect);
        assert_eq!(picker.minutes, 45, "one step of 15");
        picker.handle_event(&arrow(false), rect);
        picker.handle_event(&arrow(false), rect);
        assert_eq!(
            (picker.hours_24(), picker.minutes),
            (8, 30),
            "not before the earliest time"
        );
        picker.set_mode(DialMode::Hours);
        for _ in 0..12 {
            picker.handle_event(&arrow(true), rect);
        }
        assert_eq!(
            (picker.hours_24(), picker.minutes),
            (17, 0),
            "not after the latest time"
        );
    }

    /// The dial walks the same grid of the hour as the limits and the
    /// wheel, also for steps that do not divide 60, and its time is one
    /// the limits allow (step 25 from 8:30: 8:50, not 8:45).
    #[test]
    fn dial_uses_the_step_grid_of_the_limits() {
        let rect = LayoutRect::new(0.0, 0.0, 328.0, 520.0);
        let office = Md3TimePicker::new(7, 10, false)
            .with_24h(true)
            .with_min_time((8, 30))
            .with_minute_step(25);
        assert_eq!((office.hours_24(), office.minutes), (8, 50));
        assert!(office.time_limits().allows(8, 50));
        assert_eq!(office.min_time(), Some((8, 30)));
        assert_eq!(office.max_time(), None);
        assert_eq!(office.minute_step(), 25);
        for step in [7, 25, 45] {
            let mut picker = Md3TimePicker::new(3, 0, false)
                .with_24h(true)
                .with_minute_step(step);
            picker.set_mode(DialMode::Minutes);
            let grid: Vec<u32> = picker.time_limits().minutes_of_hour(3).collect();
            let mut seen = vec![picker.minutes];
            for _ in 1..grid.len() {
                picker.handle_event(&arrow(true), rect);
                seen.push(picker.minutes);
            }
            assert_eq!(seen, grid, "step {step}");
            picker.handle_event(&arrow(true), rect);
            assert_eq!(
                (picker.hours_24(), picker.minutes),
                (3, 0),
                "wraps in the hour"
            );
            picker.handle_event(&arrow(false), rect);
            assert_eq!(picker.minutes, grid.last().copied().unwrap_or(0));
        }
    }
}
