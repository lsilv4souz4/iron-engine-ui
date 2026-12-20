//! `Md3BottomSheet`: the modal or standard bottom sheet with a drag handle
//! and detents.
//! Split out of `sheet.rs`; every public item keeps its
//! `iron_components::widgets::sheet` path.

use super::*;

/// Bottom sheet (modal or standard) with a drag handle and detents.
#[derive(Debug)]
pub struct Md3BottomSheet {
    core: SheetCore,
}

impl Md3BottomSheet {
    /// Modal bottom sheet: scrim, trapped focus and Escape close the panel.
    pub fn modal(
        base: impl Widget + 'static,
        content: impl Widget + 'static,
        controller: SheetController,
    ) -> Self {
        Self {
            core: SheetCore::new(Kind::Bottom, base, content, controller, true),
        }
    }

    /// Standard bottom sheet: the screen underneath stays interactive.
    pub fn standard(
        base: impl Widget + 'static,
        content: impl Widget + 'static,
        controller: SheetController,
    ) -> Self {
        Self {
            core: SheetCore::new(Kind::Bottom, base, content, controller, false),
        }
    }

    /// Stable id of the sheet (the panel, its handle and close button derive
    /// theirs from it), so a sheet the app remounts (rotation, keyboard,
    /// another structure) keeps the focus trapped in it.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.core.set_id(id);
        self
    }

    /// The widest the sheet gets, in dp. The default is the one of the
    /// theme's metrics; `None` leaves only the limit of the window.
    pub fn with_max_width(mut self, max: impl Into<iron_engine_core::css::MaxWidth>) -> Self {
        self.core.max_width = Some(max.into());
        self
    }

    /// The widest the sheet gets, in dp; `None` when it has no limit.
    pub fn max_width(&self) -> Option<f32> {
        self.core.max_width_limit().get()
    }

    /// Explicit changes over the theme's slot of the panel (fill, and the
    /// styles of its interaction states).
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        self.core.style()
    }

    /// Per-instance style: what it sets replaces the theme's value for
    /// this sheet only; the rest follows the theme. At rest it sets the
    /// panel's fill, border, elevation and corners. Its state patches go
    /// to the panel (`dragged`) and to the drag handle and the close button
    /// (`hovered`, `pressed`, `focused`).
    #[must_use]
    pub fn with_style(mut self, style: iron_controls::widget_kit::style::StyleOverride) -> Self {
        self.core.set_style(style);
        self
    }

    /// Changes the per-instance style and repaints, only if it changed.
    pub fn set_style(&mut self, style: iron_controls::widget_kit::style::StyleOverride) {
        self.core.set_style(style);
    }

    /// How the sheet comes in and leaves (builder): its own way, in place or out
    /// of an element of the page (see [`PanelEntrance`]).
    #[must_use]
    pub fn with_entrance(mut self, entrance: PanelEntrance) -> Self {
        self.core.entrance = entrance;
        self
    }

    /// Accessible name of the panel.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.core.title = Some(title.into());
        self
    }

    /// Height of the partial detent in dp (default: half of the window).
    pub fn with_partial_height(mut self, height: f32) -> Self {
        if height.is_finite() && height > 0.0 {
            self.core.partial_height = Some(height);
        }
        self
    }

    /// Called once per detent change made by the user.
    pub fn with_on_state_change(mut self, callback: impl Fn(SheetState) + 'static) -> Self {
        self.core.on_state_change = Some(Rc::new(callback));
        self
    }

    /// Asked before a state change made by the user (drag, scrim, Escape,
    /// system back); returning `false` keeps the sheet where it is, as
    /// Compose `confirmValueChange` does (a form with unsaved changes).
    /// Changes through the [`SheetController`] are not asked.
    pub fn with_confirm_state_change(
        mut self,
        confirm: impl Fn(SheetState) -> bool + 'static,
    ) -> Self {
        self.core.confirm = Some(Rc::new(confirm));
        self
    }

    /// Close button (X) in the corner of the handle of the modal sheet (default: yes).
    pub fn with_close_button(mut self, enabled: bool) -> Self {
        self.core.close_button = enabled;
        self
    }

    /// Required decision: the user cannot close the sheet (no X, no click
    /// outside, drag, Escape or Back); only the controller hides it. Use it
    /// when a choice in the content must be made before going on.
    pub fn with_required_decision(mut self, required: bool) -> Self {
        self.core.required = required;
        self
    }

    /// Whether a drag that starts over content that took the press (a list
    /// item, a button) still moves the sheet, as Compose's nested scroll
    /// does: pulling up grows it, and at the top of the content pulling
    /// down lowers it; a sideways gesture and a tap stay with the content.
    /// On by default. Off, only the handle and an empty part of the body
    /// drag the sheet.
    pub fn with_body_drag(mut self, enabled: bool) -> Self {
        self.core.body_drag = enabled;
        self
    }

    /// Controller bound to this sheet.
    pub fn controller(&self) -> &SheetController {
        &self.core.controller
    }

    /// Indicates whether the sheet is modal.
    pub fn is_modal(&self) -> bool {
        self.core.modal
    }

    /// Id of the drag handle widget.
    pub fn handle_id(&self) -> WidgetId {
        self.core.handle_id
    }

    /// Current height of the panel (dp), animated or dragged.
    pub fn current_height(&self) -> f32 {
        self.core.progress.value()
    }

    /// Height of a detent in the `viewport` window.
    pub fn detent_height(&self, state: SheetState, viewport: LayoutRect) -> f32 {
        self.core.height_of(state, viewport)
    }

    /// Panel and handle for the `viewport` window.
    pub fn panel_rect(&self, viewport: LayoutRect) -> LayoutRect {
        self.core.geo(viewport).panel
    }

    /// Rectangle of the drag handle, computed from `viewport`.
    pub fn handle_rect(&self, viewport: LayoutRect) -> LayoutRect {
        self.core.handle_target(self.core.geo(viewport).header)
    }

    /// Indicates whether the user is dragging the sheet.
    pub fn is_dragging(&self) -> bool {
        self.core.drag.is_some()
    }
}

delegate_sheet_widget!(Md3BottomSheet);
