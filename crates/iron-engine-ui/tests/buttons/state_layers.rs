//! Central state-layer opacities. The theme's `state_layers` is the
//! single source; widgets read it unless they declare a local override.

use crate::support;
use support::*;

use iron_engine_ui::design::tokens::StateLayerOpacity;
use iron_engine_ui::js::events::DomEvent;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3Button, Md3IconButton};

const W: f32 = 400.0;
const H: f32 = 200.0;

/// Draws `root`, hovers its center, settles the springs and draws again;
/// returns the largest state-layer alpha painted.
fn hover_alpha(mut root: Box<dyn Widget>, theme: &ThemeManager) -> Result<f32, String> {
    let first = Frame::draw_with(&mut root, W, H, theme);
    let rect = *first
        .boxes
        .get(&root.id())
        .ok_or_else(|| "root box missing".to_string())?;
    let (x, y) = center(rect);
    root.handle_event(&DomEvent::pointer_move(x, y), rect);
    settle(root.as_mut()).ok_or_else(|| "did not settle".to_string())?;
    let frame = Frame::draw_with(&mut root, W, H, theme);
    Ok(frame
        .instances
        .iter()
        .map(|p| p.state_color[3])
        .fold(0.0, f32::max))
}

fn custom_theme(hover: f32) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_state_layers(StateLayerOpacity {
        hover,
        ..StateLayerOpacity::DEFAULT
    });
    theme
}

#[test]
fn default_theme_paints_the_material3_hover_alpha() -> Result<(), String> {
    let theme = ThemeManager::default();
    assert_eq!(theme.state_layers(), StateLayerOpacity::DEFAULT);
    let button = hover_alpha(
        Box::new(Md3Button::new("OK", ButtonVariant::Filled)),
        &theme,
    )?;
    let icon = hover_alpha(Box::new(Md3IconButton::new("add", "Add")), &theme)?;
    assert!(
        (button - StateLayerOpacity::HOVER).abs() < 1e-3,
        "button {button}"
    );
    assert!(
        (icon - StateLayerOpacity::HOVER).abs() < 1e-3,
        "icon {icon}"
    );
    Ok(())
}

#[test]
fn central_hover_opacity_changes_the_painted_layer() -> Result<(), String> {
    let theme = custom_theme(0.30);
    let button = hover_alpha(
        Box::new(Md3Button::new("OK", ButtonVariant::Filled)),
        &theme,
    )?;
    let icon = hover_alpha(Box::new(Md3IconButton::new("add", "Add")), &theme)?;
    assert!((button - 0.30).abs() < 1e-3, "button {button}");
    assert!((icon - 0.30).abs() < 1e-3, "icon {icon}");
    Ok(())
}

#[test]
fn changing_the_central_value_bumps_the_theme_revision() {
    let mut theme = ThemeManager::default();
    let before = theme.revision();
    theme.set_state_layers(StateLayerOpacity::DEFAULT);
    assert_eq!(theme.revision(), before, "same value, no new revision");
    theme.set_state_layers(StateLayerOpacity {
        press: 0.2,
        ..StateLayerOpacity::DEFAULT
    });
    assert_ne!(theme.revision(), before);
    assert!((theme.tokens().state.press - 0.2).abs() < f32::EPSILON);
    let config = DesignConfig::default().with_state_layers(StateLayerOpacity {
        focus: 0.5,
        ..StateLayerOpacity::DEFAULT
    });
    let from_config = ThemeManager::from_config(config);
    assert!(from_config.is_ok_and(|t| (t.state_layers().focus - 0.5).abs() < f32::EPSILON));
}
