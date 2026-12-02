#![allow(dead_code)]

use iron_engine_ui::locale::Locale;
use iron_engine_ui::services::{install_widget_clipboard, ClipboardService};

use super::*;

pub fn focus(w: &mut dyn Widget, r: LayoutRect) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), r);
}

pub fn center(rect: LayoutRect) -> LogicalPoint {
    LogicalPoint::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

pub fn hit_at(frame: &Frame, x: f32, y: f32) -> Option<WidgetId> {
    frame
        .hits
        .iter()
        .filter(|h| h.rect.contains_point(x, y) && h.clip.contains_point(x, y))
        .max_by_key(|h| h.z_layer)
        .map(|h| h.id)
}

pub fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

pub fn key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: false,
        alt: false,
    })
}

pub fn english() -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("en-US");
    theme
}

pub fn layout_in(w: &mut dyn Widget, theme: &ThemeManager) -> Result<LayoutRect, String> {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(480.0, 800.0).with_locale(Locale::of_theme(theme));
    let node = w.layout(&mut engine, &ctx);
    engine
        .compute_layout(node, 480.0, 800.0)
        .map_err(|e| e.to_string())?;
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .ok_or_else(|| "missing layout".to_string())
}

pub fn shift_key(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: true,
        ctrl: false,
        alt: false,
    })
}

pub fn ctrl(key_code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code,
        shift: false,
        ctrl: true,
        alt: false,
    })
}

pub fn isolated_clipboard() -> ClipboardService {
    let clipboard = ClipboardService::new_isolated();
    install_widget_clipboard(clipboard.clone());
    clipboard
}
