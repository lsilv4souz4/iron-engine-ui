//! `Md3SideSheet`: the modal or standard side sheet anchored to the right.
//! Split out of `sheet.rs`; every public item keeps its
//! `iron_components::widgets::sheet` path.

use super::*;

/// Side sheet (modal or standard) anchored to the right.
#[derive(Debug)]
pub struct Md3SideSheet {
    core: SheetCore,
}

impl Md3SideSheet {
    /// Creates a modal sheet.
    pub fn modal(
        base: impl Widget + 'static,
        content: impl Widget + 'static,
        controller: SheetController,
    ) -> Self {
        Self {
            core: SheetCore::new(Kind::Side, base, content, controller, true),
        }
    }

    /// Creates a standard, non-modal sheet.
    pub fn standard(
        base: impl Widget + 'static,
        content: impl Widget + 'static,
        controller: SheetController,
    ) -> Self {
        Self {
            core: SheetCore::new(Kind::Side, base, content, controller, false),
        }
    }

    /// Stable id of the sheet (the panel, its handle and close button derive
    /// theirs from it), so a sheet the app remounts (rotation, keyboard,
    /// another structure) keeps the focus trapped in it.
    pub fn with_id(mut self, id: WidgetId) -> Self {
        self.core.set_id(id);
        self
    }

    /// How the sheet comes in and leaves (builder): its own way, in place or out
    /// of an element of the page (see [`PanelEntrance`]).
    #[must_use]
    pub fn with_entrance(mut self, entrance: PanelEntrance) -> Self {
        self.core.entrance = entrance;
        self
    }

    /// Explicit changes over the theme's slot of the panel (fill, and the
    /// styles of its interaction states).
    pub fn style(&self) -> &iron_controls::widget_kit::style::StyleOverride {
        self.core.style()
    }

    /// Per-instance style: what it sets replaces the theme's value for
    /// this sheet only; the rest follows the theme. At rest it sets the
    /// panel's fill, border and elevation (the corners follow the side
    /// the sheet is docked to). Its state patches go
    /// to the panel (`dragged`) and to the close button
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

    /// Header title and accessible name of the panel.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.core.title = Some(title.into());
        self
    }

    /// Width in dp, from 256 dp up to the maximum width (400 dp unless
    /// [`with_max_width`](Self::with_max_width) changes it) and the window.
    pub fn with_width(mut self, width: f32) -> Self {
        if width.is_finite() {
            self.core.side_width = Some(width);
        }
        self
    }

    /// The widest the sheet gets, in dp. The default is the one of the
    /// theme's metrics (400 dp). A wider sheet also needs [`with_width`](Self::with_width); `None` leaves only the limit of the window.
    pub fn with_max_width(mut self, max: impl Into<iron_engine_core::css::MaxWidth>) -> Self {
        self.core.max_width = Some(max.into());
        self
    }

    /// The widest the sheet gets, in dp; `None` when it has no limit.
    pub fn max_width(&self) -> Option<f32> {
        self.core.max_width_limit().get()
    }

    /// Close button in the header (default: yes).
    pub fn with_close_button(mut self, enabled: bool) -> Self {
        self.core.close_button = enabled;
        self
    }

    /// Called once when the user closes the panel.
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

    /// Required decision: the user cannot close the sheet (no X, no click
    /// outside, drag, Escape or Back); only the controller hides it. Use it
    /// when a choice in the content must be made before going on.
    pub fn with_required_decision(mut self, required: bool) -> Self {
        self.core.required = required;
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

    /// Id of the close button.
    pub fn close_button_id(&self) -> WidgetId {
        self.core.close_id
    }

    /// Opening progress (0 to 1).
    pub fn reveal_progress(&self) -> f32 {
        self.core.progress.value()
    }

    /// Rectangle of the sheet panel, computed from `viewport`.
    pub fn panel_rect(&self, viewport: LayoutRect) -> LayoutRect {
        self.core.geo(viewport).panel
    }

    /// Rectangle of the close button, computed from `viewport`.
    pub fn close_button_rect(&self, viewport: LayoutRect) -> LayoutRect {
        self.core.geo(viewport).close
    }
}

delegate_sheet_widget!(Md3SideSheet);
