//! `Control`: the three drag areas (saturation/brightness square, hue bar,
//! opacity bar) with their gradient scenes, pointer and keyboard.
//! Split out of `spectrum_picker.rs`; every public item keeps its
//! `crate::widgets::spectrum_picker` path.

use super::*;
use iron_engine_core::core::keyboard::vk;

debug_part!(Control);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Part {
    Square,
    Hue,
    Alpha,
}

type SceneKey = ([u32; 5], u64);

/// One of the three drag areas (square, hue, opacity).
pub(super) struct Control {
    pub(super) id: WidgetId,
    pub(super) part: Part,
    shared: Shared,
    pub(super) retained: Retained,
    focused: bool,
    dragging: bool,
    changed_since_focus: bool,
    /// Virtual nodes of the square: saturation and brightness.
    part_ids: [WidgetId; 2],
    scene: RefCell<Option<(SceneKey, VectorHandle)>>,
    /// Sizes of the theme, synced in layout.
    metrics: UiMetrics,
}

impl Control {
    #[cfg_attr(feature = "inspector", track_caller)]
    pub(super) fn new(part: Part, shared: Shared) -> Self {
        let fixed = shared.borrow().fixed;
        let id = |key: &str| fixed.map_or_else(WidgetId::next, |p| WidgetId::from_key((p.0, key)));
        let name = match part {
            Part::Square => "square",
            Part::Hue => "hue",
            Part::Alpha => "alpha",
        };
        Self {
            id: id(name),
            part,
            shared,
            retained: Retained::new(),
            focused: false,
            dragging: false,
            changed_since_focus: false,
            part_ids: [id(&format!("{name}-x")), id(&format!("{name}-y"))],
            scene: RefCell::new(None),
            metrics: UiMetrics::default(),
        }
    }

    /// Records (or clears) this part as the one being dragged, for the
    /// instance a rebuild of a picker with a fixed id puts in its place.
    fn carry_drag(&self, dragging: bool) {
        let (fixed, color, hsv) = {
            let core = self.shared.borrow();
            (core.fixed, core.argb(), core.hsv)
        };
        let Some(picker) = fixed else {
            return;
        };
        let id = self.id;
        update_carry(picker, color, hsv, |carry| {
            if dragging {
                carry.dragging = Some(id);
            } else if carry.dragging == Some(id) {
                carry.dragging = None;
            }
        });
    }

    /// The previous instance of this part was being dragged.
    fn carried_drag(&self) -> bool {
        let Some(picker) = self.shared.borrow().fixed else {
            return false;
        };
        carry_of(picker).is_some_and(|c| c.dragging == Some(self.id))
    }

    /// Track of the bars: inset so the marker fits at the ends.
    fn track(&self, r: LayoutRect) -> LayoutRect {
        let sizes = self.metrics.components().spectrum;
        match self.part {
            Part::Square => r,
            _ => LayoutRect::new(
                r.x + sizes.thumb_radius + 1.0,
                r.y + (r.height - sizes.track_height) * 0.5,
                (r.width - 2.0 * (sizes.thumb_radius + 1.0)).max(1.0),
                sizes.track_height,
            ),
        }
    }

    fn set(&mut self, hsv: Hsv, alpha: f64) -> EventResponse {
        if self.shared.borrow_mut().user_set(hsv, alpha) {
            self.changed_since_focus = true;
        }
        self.retained.mark(Dirty::PAINT);
        EventResponse::Consumed
    }

    fn pick(&mut self, r: LayoutRect, x: f32, y: f32) -> EventResponse {
        let (hsv, alpha) = {
            let core = self.shared.borrow();
            (core.hsv, core.alpha)
        };
        let track = self.track(r);
        let tx = ((x - track.x) / track.width.max(1.0)).clamp(0.0, 1.0) as f64;
        match self.part {
            Part::Square => {
                let ty = ((y - track.y) / track.height.max(1.0)).clamp(0.0, 1.0) as f64;
                self.set(
                    Hsv {
                        s: tx,
                        v: 1.0 - ty,
                        ..hsv
                    },
                    alpha,
                )
            }
            Part::Hue => self.set(
                Hsv {
                    h: tx * 360.0,
                    ..hsv
                },
                alpha,
            ),
            Part::Alpha => self.set(hsv, tx),
        }
    }

    fn key(&mut self, key: u32, shift: bool) -> EventResponse {
        let (hsv, alpha) = {
            let core = self.shared.borrow();
            (core.hsv, core.alpha)
        };
        let unit = if shift { 0.1 } else { 0.01 };
        let degrees = if shift { 10.0 } else { 1.0 };
        let sign = match key {
            vk::ArrowLeft | vk::ArrowDown | vk::PageDown => -1.0,
            vk::ArrowUp | vk::ArrowRight | vk::PageUp => 1.0,
            vk::Home | vk::End => 0.0,
            _ => return EventResponse::Ignored,
        };
        match self.part {
            Part::Square => match key {
                vk::ArrowLeft | vk::ArrowRight => self.set(
                    Hsv {
                        s: hsv.s + sign * unit,
                        ..hsv
                    },
                    alpha,
                ),
                vk::ArrowUp | vk::ArrowDown => self.set(
                    Hsv {
                        v: hsv.v + sign * unit,
                        ..hsv
                    },
                    alpha,
                ),
                _ => EventResponse::Ignored,
            },
            Part::Hue => {
                let h = match key {
                    vk::Home => 0.0,
                    vk::End => 360.0,
                    _ => hsv.h + sign * degrees,
                };
                self.set(Hsv { h, ..hsv }, alpha)
            }
            Part::Alpha => {
                let a = match key {
                    vk::Home => 0.0,
                    vk::End => 1.0,
                    _ => alpha + sign * unit,
                };
                self.set(hsv, a)
            }
        }
    }

    fn scene_key(&self, r: LayoutRect, theme: &ThemeManager) -> SceneKey {
        let core = self.shared.borrow();
        let param = match self.part {
            Part::Square => (core.hsv.h as f32).to_bits(),
            Part::Hue => 0,
            Part::Alpha => core.argb().0 | 0xFF00_0000,
        };
        (
            [
                self.part as u32,
                r.width.to_bits(),
                r.height.to_bits(),
                param,
                0,
            ],
            theme.revision(),
        )
    }

    /// Gradients in local coordinates.
    fn record(&self, r: LayoutRect, theme: &ThemeManager) -> VectorHandle {
        let local = LayoutRect::new(0.0, 0.0, r.width, r.height);
        let track = self.track(local);
        let core = self.shared.borrow();
        let mut c = Canvas2D::recording(r.width, r.height, frame_scale_factor());
        let mut path = Path2D::new();
        match self.part {
            Part::Square => {
                path.round_rect(track, 8.0);
                c.fill_path_paint(&path, &VectorPaint::Solid(canvas_color(core.hue_color())));
                let (w, h) = (track.width, track.height);
                c.fill_path_paint(
                    &path,
                    &VectorPaint::Linear {
                        from: (0.0, 0.0),
                        to: (w, 0.0),
                        stops: vec![
                            GradientStop::new(0.0, CanvasColor::rgba(255, 255, 255, 255)),
                            GradientStop::new(1.0, CanvasColor::rgba(255, 255, 255, 0)),
                        ],
                    },
                );
                c.fill_path_paint(
                    &path,
                    &VectorPaint::Linear {
                        from: (0.0, 0.0),
                        to: (0.0, h),
                        stops: vec![
                            GradientStop::new(0.0, CanvasColor::rgba(0, 0, 0, 0)),
                            GradientStop::new(1.0, CanvasColor::rgba(0, 0, 0, 255)),
                        ],
                    },
                );
            }
            Part::Hue => {
                path.round_rect(track, self.metrics.components().spectrum.track_height * 0.5);
                let stops = (0..=6)
                    .map(|i| {
                        let (r, g, b) = hsv_to_rgb(Hsv {
                            h: i as f64 * 60.0,
                            s: 1.0,
                            v: 1.0,
                        });
                        GradientStop::new(i as f32 / 6.0, CanvasColor::rgba(r, g, b, 255))
                    })
                    .collect();
                c.fill_path_paint(
                    &path,
                    &VectorPaint::Linear {
                        from: (track.x, 0.0),
                        to: (track.x + track.width, 0.0),
                        stops,
                    },
                );
            }
            Part::Alpha => {
                let s = theme.scheme();
                path.round_rect(track, self.metrics.components().spectrum.track_height * 0.5);
                c.save();
                c.clip_path(&path);
                c.fill_rect(track, canvas_color(s.surface));
                let mut squares = Path2D::new();
                let cols = (track.width / CHECKER).ceil() as usize;
                let rows = (track.height / CHECKER).ceil() as usize;
                for row in 0..rows {
                    for col in (row % 2..cols).step_by(2) {
                        squares.rect(LayoutRect::new(
                            track.x + col as f32 * CHECKER,
                            track.y + row as f32 * CHECKER,
                            CHECKER,
                            CHECKER,
                        ));
                    }
                }
                c.fill_path_paint(
                    &squares,
                    &VectorPaint::Solid(canvas_color(s.outline_variant)),
                );
                c.restore();
                let (r, g, b) = core.rgb();
                c.fill_path_paint(
                    &path,
                    &VectorPaint::Linear {
                        from: (track.x, 0.0),
                        to: (track.x + track.width, 0.0),
                        stops: vec![
                            GradientStop::new(0.0, CanvasColor::rgba(r, g, b, 0)),
                            GradientStop::new(1.0, CanvasColor::rgba(r, g, b, 255)),
                        ],
                    },
                );
            }
        }
        c.finish_recording()
            .unwrap_or_else(|| VectorScene::new(r.width, r.height))
            .into_handle()
    }

    fn label(&self) -> String {
        let core = self.shared.borrow();
        let strings = core.strings;
        match self.part {
            Part::Square => format!(
                "{}, {}",
                strings.color_picker_saturation, strings.color_picker_brightness
            ),
            Part::Hue => strings.color_picker_hue.to_owned(),
            Part::Alpha => strings.color_picker_opacity.to_owned(),
        }
    }

    fn value_text(&self) -> String {
        let core = self.shared.borrow();
        let strings = core.strings;
        match self.part {
            Part::Square => format!(
                "{} {:.0} %, {} {:.0} %",
                strings.color_picker_saturation,
                core.hsv.s * 100.0,
                strings.color_picker_brightness,
                core.hsv.v * 100.0
            ),
            Part::Hue => format!("{} {:.0}°", strings.color_picker_hue, core.hsv.h),
            Part::Alpha => format!(
                "{} {:.0} %",
                strings.color_picker_opacity,
                core.alpha * 100.0
            ),
        }
    }
}

impl Widget for Control {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn is_focusable(&self) -> bool {
        true
    }
    iron_engine_core::retained_leaf!(retained);

    /// The state lives in the shared core: painting is not cached.
    fn retains_paint(&self) -> bool {
        false
    }

    fn focus_ring(
        &self,
        rect: LayoutRect,
        _theme: &iron_engine_core::core::theme::ThemeManager,
    ) -> iron_engine_core::core::widget::FocusRing {
        let radius = if self.part == Part::Square {
            8.0
        } else {
            self.metrics.components().spectrum.track_height * 0.5
        };
        iron_engine_core::core::widget::FocusRing::Shape {
            rect: self.track(rect),
            radii: [radius; 4],
        }
    }

    fn layout(&mut self, engine: &mut LayoutEngine, ctx: &CssContext) -> NodeId {
        self.shared.borrow_mut().strings = ctx.strings();
        self.metrics = ctx.ui_metrics;
        let sizes = self.metrics.components().spectrum;
        let height = if self.part == Part::Square {
            sizes.square_height
        } else {
            sizes.bar_height
        };
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(height));
        style.flex_shrink = 0.0;
        let key = iron_engine_core::layout::engine::layout_key(&self.part);
        if let Some(node) = self.retained.recall(engine, ctx, &style, key) {
            return node;
        }
        let start = engine.slot_cursor();
        let node = engine
            .create_flex_node(&style, ctx)
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        self.retained.record(engine, start, node, ctx, &style, key)
    }

    /// The marker; the gradients go in [`Widget::ordered_paint`].
    fn render(
        &self,
        r: LayoutRect,
        clip: LayoutRect,
        _theme: &ThemeManager,
        out: &mut Vec<GpuPrimitiveInstance>,
    ) {
        let core = self.shared.borrow();
        let track = self.track(r);
        let (r8, g8, b8) = core.rgb();
        let (cx, cy, fill) = match self.part {
            Part::Square => (
                track.x + track.width * core.hsv.s as f32,
                track.y + track.height * (1.0 - core.hsv.v as f32),
                Argb::from_rgb(r8, g8, b8),
            ),
            Part::Hue => (
                track.x + track.width * (core.hsv.h / 360.0) as f32,
                track.y + track.height * 0.5,
                core.hue_color(),
            ),
            Part::Alpha => (
                track.x + track.width * core.alpha as f32,
                track.y + track.height * 0.5,
                core.argb(),
            ),
        };
        thumb(
            out,
            cx,
            cy,
            self.metrics.components().spectrum.thumb_radius,
            fill,
            clip,
        );
    }

    fn requires_ordered_paint(&self) -> bool {
        true
    }

    fn ordered_paint(
        &self,
        rect: LayoutRect,
        clip: LayoutRect,
        theme: &ThemeManager,
        primitives: &[GpuPrimitiveInstance],
        text: &[TextDrawCommand],
        overlay: bool,
        out: &mut Vec<PaintCommand>,
    ) {
        if !overlay {
            let key = self.scene_key(rect, theme);
            let mut cached = self.scene.borrow_mut();
            if !matches!(cached.as_ref(), Some((k, _)) if *k == key) {
                *cached = Some((key, self.record(rect, theme)));
            }
            if let Some(cmd) = cached
                .as_ref()
                .and_then(|(_, h)| h.paint_command(rect, clip))
            {
                out.push(cmd);
            }
        }
        iron_engine_core::scene::paint::append_paint(out, primitives, text);
    }

    fn handle_event(&mut self, event: &DomEvent, r: LayoutRect) -> EventResponse {
        if let Some((key, shift)) = key_step(event) {
            return if self.focused {
                self.key(key, shift)
            } else {
                EventResponse::Ignored
            };
        }
        match event.kind {
            DomEventKind::Focus => {
                self.focused = true;
                self.changed_since_focus = false;
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            DomEventKind::Blur => {
                self.focused = false;
                self.dragging = false;
                self.carry_drag(false);
                if std::mem::take(&mut self.changed_since_focus) {
                    self.shared.borrow_mut().confirm = true;
                }
                self.retained.mark(Dirty::PAINT);
                EventResponse::Handled
            }
            DomEventKind::PointerDown { x, y, .. } if r.contains_point(x, y) => {
                self.dragging = true;
                self.carry_drag(true);
                self.pick(r, x, y)
            }
            // A hover reaches only a part no gesture holds: a drag recorded
            // for it ended without any instance seeing the release.
            DomEventKind::PointerEnter if !self.dragging => {
                self.carry_drag(false);
                EventResponse::Ignored
            }
            // Rebuilt mid-drag, the new instance keeps the gesture.
            DomEventKind::PointerMove { x, y } if self.dragging || self.carried_drag() => {
                self.dragging = true;
                self.pick(r, x, y)
            }
            DomEventKind::PointerUp { .. } | DomEventKind::PointerCancel
                if self.dragging || self.carried_drag() =>
            {
                self.dragging = false;
                self.carry_drag(false);
                self.changed_since_focus = false;
                self.shared.borrow_mut().confirm = true;
                EventResponse::Consumed
            }
            DomEventKind::AccessibilitySetValue(ref text) if self.part != Part::Square => {
                let Ok(value) = text.trim().trim_end_matches(['%', '°', ' ']).parse::<f64>()
                else {
                    return EventResponse::Ignored;
                };
                let (hsv, alpha) = {
                    let core = self.shared.borrow();
                    (core.hsv, core.alpha)
                };
                let response = if self.part == Part::Hue {
                    self.set(Hsv { h: value, ..hsv }, alpha)
                } else {
                    self.set(hsv, value / 100.0)
                };
                self.shared.borrow_mut().confirm = true;
                response
            }
            _ => EventResponse::Ignored,
        }
    }

    fn accessibility_node(&self, r: LayoutRect) -> Option<AccessibleNode> {
        let core = self.shared.borrow();
        let (role, range) = match self.part {
            Part::Square => (AccessibilityRole::Group, None),
            Part::Hue => (
                AccessibilityRole::Slider,
                Some(AccessibleRange::new(core.hsv.h, 0.0, 360.0)),
            ),
            Part::Alpha => (
                AccessibilityRole::Slider,
                Some(AccessibleRange::new(core.alpha * 100.0, 0.0, 100.0)),
            ),
        };
        drop(core);
        let mut node = AccessibleNode::new(self.id, role, r)
            .with_label(self.label())
            .with_value(self.value_text())
            .with_focusable(true)
            .with_focused(self.focused);
        if let Some(range) = range {
            node = node.with_range(range);
        }
        Some(node)
    }

    fn virtual_accessibility_nodes(&self, r: LayoutRect) -> Vec<AccessibleNode> {
        if self.part != Part::Square {
            return Vec::new();
        }
        let core = self.shared.borrow();
        let values = [
            (core.strings.color_picker_saturation, core.hsv.s),
            (core.strings.color_picker_brightness, core.hsv.v),
        ];
        values
            .into_iter()
            .zip(self.part_ids)
            .map(|((label, value), id)| {
                let percent = value * 100.0;
                AccessibleNode::new(id, AccessibilityRole::Slider, r)
                    .with_label(label)
                    .with_value(format!("{percent:.0} %"))
                    .with_range(AccessibleRange::new(percent, 0.0, 100.0))
            })
            .collect()
    }
}
