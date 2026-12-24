//! Implementation of `Md3InternalWindow`: construction, state and layout.

use super::*;
use iron_engine_core::layout::engine::LayoutBoxes;

impl Md3InternalWindow {
    /// Standard-density default; the theme's value is
    /// `ComponentMetrics::window.titlebar_height`.
    pub const TITLEBAR_HEIGHT: f32 = md3_design::ComponentMetrics::MATERIAL3
        .window
        .titlebar_height;

    /// Creates a window with a title and rectangle.
    #[cfg_attr(feature = "inspector", track_caller)]
    pub fn new(title: impl Into<String>, x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            metrics: UiMetrics::default(),
            touch: false,
            content_layout: Default::default(),
            bounds: std::cell::Cell::new(LayoutRect::default()),
            id: WidgetId::next(),
            floating_id: None,
            content_panel_id: None,
            title: title.into(),
            x,
            y,
            width,
            height,
            is_minimized: false,
            is_maximized: false,
            is_dragging: false,
            close_requested: false,
            drag_offset: None,
            is_resizing: false,
            resize_corner: None,
            resize_start_bounds: None,
            resize_start_pointer: None,
            min_width: 160.0,
            min_height: 100.0,
            restore_bounds: None,
            child: None,
            on_close: None,
            on_minimize: None,
            on_maximize: None,
            control_ids: [WidgetId::next(), WidgetId::next(), WidgetId::next()],
            pressed_control: None,
            hovered_control: None,
            style: iron_controls::widget_kit::style::StyleOverride::NONE,
            fade: Default::default(),
            controls_fade: Default::default(),
            retained: RetainedContainer::new(),
            strings: UiStrings::of(Locale::default()),
        }
    }

    with_id_builder!();
    iron_controls::style_override_builders!();

    /// The interaction state the frame's style follows: dragged while the
    /// window is moved by its title bar.
    pub(super) fn interaction_state(&self) -> md3_design::app_style::InteractionState {
        md3_design::app_style::InteractionState::REST.dragged(self.is_dragging)
    }

    /// The interaction state of a title bar button.
    pub(super) fn control_state(
        &self,
        control: WindowControl,
    ) -> md3_design::app_style::InteractionState {
        md3_design::app_style::InteractionState::REST
            .hovered(self.hovered_control == Some(control))
            .pressed(self.pressed_control == Some(control))
    }

    /// The title bar button under the pointer or pressed, with its state.
    pub(super) fn hot_control(
        &self,
    ) -> Option<(WindowControl, md3_design::app_style::InteractionState)> {
        let control = self.pressed_control.or(self.hovered_control)?;
        Some((control, self.control_state(control)))
    }

    /// The state style of a title bar button `height` dp tall.
    pub(super) fn control_mix(
        &self,
        theme: &ThemeManager,
        control: WindowControl,
        height: f32,
    ) -> iron_controls::widget_kit::state_fade::StateMix {
        self.controls_fade.mix(
            theme,
            md3_design::app_style::StyleSlot::ToolbarItem,
            &iron_controls::widget_kit::style::StyleOverride::NONE,
            height,
            control,
            || self.control_state(control),
        )
    }

    /// Stable id of the accessible node of a title bar button.
    pub fn control_id(&self, control: WindowControl) -> WidgetId {
        let [close, maximize, minimize] = self.control_ids;
        match control {
            WindowControl::Close => close,
            WindowControl::Maximize => maximize,
            WindowControl::Minimize => minimize,
        }
    }

    /// Area of the button in the title bar (the drawn 26 dp circle). In
    /// a touch window it sits in the middle of its 48 dp cell.
    pub fn control_rect(&self, control: WindowControl, titlebar: LayoutRect) -> LayoutRect {
        if self.touch {
            let cell = self.control_target(control, titlebar);
            return LayoutRect::new(
                cell.x + (cell.width - 26.0) * 0.5,
                cell.y + (cell.height - 26.0) * 0.5,
                26.0,
                26.0,
            );
        }
        match control {
            WindowControl::Close => self.close_btn_rect(titlebar),
            WindowControl::Maximize => self.maximize_btn_rect(titlebar),
            WindowControl::Minimize => self.minimize_btn_rect(titlebar),
        }
    }

    /// What a press on the button takes. With a pointer, the drawn
    /// circle (26 dp, above the 24 dp minimum); in a touch window, a 48 dp
    /// cell, the three cells side by side from the bar's end.
    pub fn control_target(&self, control: WindowControl, titlebar: LayoutRect) -> LayoutRect {
        if !self.touch {
            return self.control_rect(control, titlebar);
        }
        let side = self.metrics.components().touch_target.min(titlebar.height);
        let slot = match control {
            WindowControl::Close => 1.0,
            WindowControl::Maximize => 2.0,
            WindowControl::Minimize => 3.0,
        };
        LayoutRect::new(
            titlebar.x + titlebar.width - 4.0 - side * slot,
            titlebar.y + (titlebar.height - side) * 0.5,
            side,
            side,
        )
    }

    /// Accessible name; maximize/minimize become "Restaurar" when active.
    pub fn control_label(&self, control: WindowControl) -> &'static str {
        self.control_label_in(control, self.strings)
    }

    pub(super) fn control_label_in(
        &self,
        control: WindowControl,
        s: &'static UiStrings,
    ) -> &'static str {
        match control {
            WindowControl::Close => s.close,
            WindowControl::Maximize if self.is_maximized => s.restore,
            WindowControl::Maximize => s.maximize,
            WindowControl::Minimize if self.is_minimized => s.restore,
            WindowControl::Minimize => s.minimize,
        }
    }

    pub(super) fn control_at(&self, titlebar: LayoutRect, x: f32, y: f32) -> Option<WindowControl> {
        WindowControl::ALL
            .into_iter()
            .find(|c| self.press_target(*c, titlebar).contains_point(x, y))
    }

    /// What a press of the current pointer takes. A finger outside a touch
    /// window gets the bar's height and, sideways, the touch area around the
    /// circle up to halfway to the next button: 34 dp to the end of the bar
    /// for the last one, 30 dp (the pitch) for the middle one and 39 dp into
    /// the title for the first. The rest is
    /// [`control_target`](Self::control_target).
    pub(super) fn press_target(&self, control: WindowControl, titlebar: LayoutRect) -> LayoutRect {
        if iron_engine_core::js::events::pointer_is_touch() {
            self.finger_target(control, titlebar)
        } else {
            self.control_target(control, titlebar)
        }
    }

    /// [`press_target`](Self::press_target) for a finger.
    pub(super) fn finger_target(&self, control: WindowControl, titlebar: LayoutRect) -> LayoutRect {
        let target = self.control_target(control, titlebar);
        if self.touch {
            return target;
        }
        let area = iron_engine_core::core::interaction::touch_area(target);
        let halfway = |other: WindowControl| {
            let other = self.control_target(other, titlebar);
            (target.x + target.width * 0.5 + other.x + other.width * 0.5) * 0.5
        };
        let end = titlebar.x + titlebar.width;
        let (left, right) = match control {
            WindowControl::Close => (halfway(WindowControl::Maximize), end),
            WindowControl::Maximize => (
                halfway(WindowControl::Minimize),
                halfway(WindowControl::Close),
            ),
            WindowControl::Minimize => (area.x, halfway(WindowControl::Maximize)),
        };
        LayoutRect::new(left, titlebar.y, (right - left).max(0.0), titlebar.height)
    }

    /// Runs the button: same effect for pointer, keyboard and screen reader.
    pub fn activate_control(&mut self, control: WindowControl) {
        self.retained.mark(Dirty::ALL);
        match control {
            WindowControl::Close => {
                self.close_requested = true;
                if let Some(on_close) = &self.on_close {
                    on_close();
                }
            }
            WindowControl::Maximize => {
                self.is_maximized = !self.is_maximized;
                if let Some(on_max) = &self.on_maximize {
                    on_max();
                }
            }
            WindowControl::Minimize => {
                self.is_minimized = !self.is_minimized;
                self.is_dragging = false;
                self.is_resizing = false;
                if let Some(on_min) = &self.on_minimize {
                    on_min();
                }
            }
        }
    }

    /// Material Symbols icon when the font is embedded; otherwise the SVG.
    pub(super) fn control_icon(
        &self,
        control: WindowControl,
        x: f32,
        y: f32,
        color: [f32; 4],
        clip: [f32; 4],
    ) -> iron_engine_core::core::widget::TextDrawCommand {
        let (symbol, path) = match control {
            WindowControl::Close => ("close", md3_icons::Md3IconPaths::CLOSE),
            WindowControl::Maximize if self.is_maximized => {
                ("filter_none", md3_icons::Md3IconPaths::FILTER_NONE)
            }
            WindowControl::Maximize => ("crop_square", md3_icons::Md3IconPaths::CROP_SQUARE),
            WindowControl::Minimize => ("minimize", md3_icons::Md3IconPaths::MINIMIZE),
        };
        let style = md3_icons::MaterialSymbolStyle::Outlined;
        match md3_icons::find_symbol(symbol).filter(|_| style.is_available()) {
            Some(symbol) => iron_engine_core::core::widget::TextDrawCommand::symbol(
                symbol.codepoint,
                style,
                x,
                y,
                18,
                color,
                clip,
            ),
            None => {
                iron_engine_core::core::widget::TextDrawCommand::icon(path, x, y, 18, color, clip)
            }
        }
    }

    /// Sets the window content.
    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.child = Some(Box::new(child));
        self.retained.mark(Dirty::ALL);
        self
    }

    /// Associates the window with a floating node of the model.
    pub fn with_floating_id(mut self, id: iron_engine_core::docking::NodeIndex) -> Self {
        self.floating_id = Some(id);
        self.retained.mark(Dirty::PAINT);
        self
    }
    /// Associates the window with a panel.
    pub fn with_panel_id(mut self, id: iron_engine_core::docking::PanelId) -> Self {
        self.content_panel_id = Some(id);
        self
    }

    /// Sets the content, already boxed.
    pub fn with_child_box(mut self, child: Box<dyn Widget>) -> Self {
        self.child = Some(child);
        self.retained.mark(Dirty::ALL);
        self
    }

    /// Sets the close callback.
    pub fn with_on_close<F>(mut self, callback: F) -> Self
    where
        F: Fn() + 'static,
    {
        self.on_close = Some(std::rc::Rc::new(callback));
        self
    }

    /// Sets the minimize callback.
    pub fn with_on_minimize<F>(mut self, callback: F) -> Self
    where
        F: Fn() + 'static,
    {
        self.on_minimize = Some(std::rc::Rc::new(callback));
        self
    }

    /// Sets the maximize callback.
    pub fn with_on_maximize<F>(mut self, callback: F) -> Self
    where
        F: Fn() + 'static,
    {
        self.on_maximize = Some(std::rc::Rc::new(callback));
        self
    }

    /// Resolved chrome height; TITLEBAR_HEIGHT remains the standard-density default.
    pub fn titlebar_height(&self) -> f32 {
        let floor = if self.touch {
            self.metrics.components().touch_target
        } else {
            0.0
        };
        self.metrics
            .row_height(self.metrics.components().window.titlebar_height, 20.0, 10.0)
            .max(floor)
    }
    /// Title bar rectangle.
    pub fn titlebar_rect(&self, rect: LayoutRect) -> LayoutRect {
        LayoutRect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: self.titlebar_height(),
        }
    }

    /// Rectangle of the close button.
    pub fn close_btn_rect(&self, titlebar: LayoutRect) -> LayoutRect {
        LayoutRect {
            x: titlebar.x + titlebar.width - 32.0,
            y: titlebar.y + (titlebar.height - 26.0) * 0.5,
            width: 26.0,
            height: 26.0,
        }
    }

    /// Rectangle of the maximize button.
    pub fn maximize_btn_rect(&self, titlebar: LayoutRect) -> LayoutRect {
        LayoutRect {
            x: titlebar.x + titlebar.width - 62.0,
            y: titlebar.y + (titlebar.height - 26.0) * 0.5,
            width: 26.0,
            height: 26.0,
        }
    }

    /// Rectangle of the minimize button.
    pub fn minimize_btn_rect(&self, titlebar: LayoutRect) -> LayoutRect {
        LayoutRect {
            x: titlebar.x + titlebar.width - 92.0,
            y: titlebar.y + (titlebar.height - 26.0) * 0.5,
            width: 26.0,
            height: 26.0,
        }
    }

    /// Flex style of the title bar.
    pub fn titlebar_flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::space_between()
            .with_height(iron_engine_core::css::values::CssValue::Dp(
                self.titlebar_height(),
            ))
            .with_padding(0.0, 12.0, 0.0, 16.0)
    }

    /// Flex style of the content.
    pub fn content_flex_style(&self) -> FlexDivStyle {
        FlexDivStyle::col()
            .with_flex_grow(1.0)
            .with_padding_all(16.0)
    }
    pub(crate) fn content_rect(&self, r: LayoutRect) -> LayoutRect {
        LayoutRect::new(
            r.x,
            r.y + self.titlebar_height(),
            r.width,
            (r.height - self.titlebar_height()).max(0.0),
        )
    }
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn collect_content_boxes(
        &self,
        r: LayoutRect,
        c: LayoutRect,
        hits: &mut Vec<iron_engine_core::core::interaction::WidgetHitBox>,
        boxes: &mut LayoutBoxes,
    ) {
        if self.is_minimized {
            return;
        }
        if let Some(child) = &self.child {
            self.content_layout
                .collect(child.as_ref(), self.content_rect(r), c, hits, boxes);
        }
        if !self.is_maximized {
            for edge in [
                LayoutRect::new(
                    r.x + (r.width - 10.0).max(0.0),
                    r.y,
                    10.0f32.min(r.width),
                    r.height,
                ),
                LayoutRect::new(
                    r.x,
                    r.y + (r.height - 10.0).max(0.0),
                    r.width,
                    10.0f32.min(r.height),
                ),
            ] {
                hits.push(iron_engine_core::core::interaction::WidgetHitBox {
                    geometry: None,
                    id: self.id,
                    rect: edge,
                    clip: c.intersect(r),
                    z_layer: 99,
                    is_focusable: false,
                });
            }
        }
    }
    // Shared with iron-components.
    #[doc(hidden)]
    pub fn update_content_geometry(&mut self, r: LayoutRect) {
        let mut boxes = LayoutBoxes::default();
        self.collect_content_boxes(r, r, &mut Vec::new(), &mut boxes);
        if let Some(child) = &mut self.child {
            child.update_layout_boxes(&boxes);
        }
    }
}
