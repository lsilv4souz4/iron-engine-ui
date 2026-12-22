//! common appearance of editor tabs, used by the docking tab bar
//! (`DockTabGroup`) and by the closable tabs of `Md3Tabs`: the close
//! button (X), the unsaved-changes dot and the small indicator.
//! Measurements from `ComponentMetrics::dock` and `ComponentMetrics::tab_chrome`
//! (the small indicator and the unsaved-changes dot); colors only from theme
//! roles.

use iron_engine_core::core::widget::TextDrawCommand;
use iron_engine_core::layout::engine::LayoutRect;
use md3_design::color::{Argb, DynamicScheme};

/// Size of the X icon, in dp.
pub(crate) const CLOSE_ICON: u32 = 14;

/// Background of the X under the pointer.
pub fn close_hover_fill(s: &DynamicScheme) -> Argb {
    s.error_container.with_alpha(120)
}

/// Color of the X: `error` under the pointer, `on_surface_variant` otherwise.
pub(crate) fn close_icon_color(s: &DynamicScheme, hovered: bool) -> Argb {
    if hovered {
        s.error
    } else {
        s.on_surface_variant
    }
}

/// Color that marks a tab with unsaved changes.
pub fn dirty_color(s: &DynamicScheme) -> Argb {
    s.tertiary
}

/// X icon centered in `close`.
pub fn close_icon(
    close: LayoutRect,
    hovered: bool,
    s: &DynamicScheme,
    clip: [f32; 4],
) -> TextDrawCommand {
    let size = CLOSE_ICON as f32;
    TextDrawCommand::icon(
        md3_icons::Md3IconPaths::CLOSE,
        close.x + (close.width - size) * 0.5,
        close.y + (close.height - size) * 0.5,
        CLOSE_ICON,
        close_icon_color(s, hovered).to_linear_f32_rgba(),
        clip,
    )
}
