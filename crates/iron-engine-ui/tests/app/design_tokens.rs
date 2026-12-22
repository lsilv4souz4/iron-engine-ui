//! IronDesign. Changing a token in `DesignConfig` changes all the
//! components that read it; the default configuration reproduces the old
//! constants (the pixels of the widget matrix and the gallery dump stay identical);
//! the CSS registry is generated from the `DesignTokens`.

use iron_engine_ui::layout::engine::LayoutBoxes;

use iron_engine_core::docking::{NodeIndex, PanelId};
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::css::CssVarRegistry;
use iron_engine_ui::design::ComponentMetrics;
use iron_engine_ui::docking::DockTabGroup;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3IconButton, Md3RadioButton, Md3ToggleButton, ToggleButtonVariant, MIN_TOUCH_TARGET_DP,
};

const W: f32 = 800.0;
const H: f32 = 600.0;

struct Drawn {
    boxes: LayoutBoxes,
    instances: Vec<GpuPrimitiveInstance>,
}

/// Lays out and paints `root` with `theme`, the way the host does.
fn draw(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Drawn {
    let (mut instances, mut text, mut overlay, mut overlay_text) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
    let mut engine = LayoutEngine::new();
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(W, H),
        theme,
        W,
        H,
        &mut RenderOutput::new(
            &mut instances,
            &mut text,
            &mut overlay,
            &mut overlay_text,
            &mut hits,
            &mut boxes,
        ),
    );
    instances.extend(overlay);
    Drawn { boxes, instances }
}

fn theme(config: DesignConfig) -> Result<ThemeManager, String> {
    ThemeManager::from_config(config).map_err(|e| e.to_string())
}

fn rect_of(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Result<LayoutRect, String> {
    let id = root.id();
    draw(root, theme)
        .boxes
        .get(&id)
        .copied()
        .ok_or_else(|| "widget without layout box".to_string())
}

/// Geometry of the components that read `ComponentMetrics`, under `theme`.
#[derive(Debug, PartialEq)]
struct Geometry {
    icon_button: LayoutRect,
    radio: LayoutRect,
    toggle: LayoutRect,
    menu_item: f32,
    titlebar: f32,
    dock_tab_bar: f32,
}

fn geometry(theme: &ThemeManager) -> Result<Geometry, String> {
    let mut icon: Box<dyn Widget> = Box::new(Md3IconButton::new("add", "Add"));
    let mut radio: Box<dyn Widget> = Box::new(Md3RadioButton::new(""));
    let mut toggle: Box<dyn Widget> =
        Box::new(Md3ToggleButton::new("Bold", ToggleButtonVariant::Filled));

    let mut menu: Box<dyn Widget> = Box::new(Md3ContextMenu::new(vec![
        Md3MenuItem::new("a", "Open"),
        Md3MenuItem::new("b", "Close"),
    ]));
    if let Some(m) = menu.downcast_mut::<Md3ContextMenu>() {
        m.show(10.0, 10.0);
    }
    draw(&mut menu, theme);
    let menu_item = menu
        .downcast_ref::<Md3ContextMenu>()
        .map(|m| m.item_rect(0).height)
        .ok_or("menu")?;

    let mut window: Box<dyn Widget> =
        Box::new(Md3InternalWindow::new("Window", 0.0, 0.0, 300.0, 200.0));
    draw(&mut window, theme);
    let titlebar = window
        .downcast_ref::<Md3InternalWindow>()
        .map(Md3InternalWindow::titlebar_height)
        .ok_or("window")?;

    let mut dock: Box<dyn Widget> = Box::new(DockTabGroup::new(
        NodeIndex(1),
        vec![PanelId::new("a"), PanelId::new("b")],
    ));
    draw(&mut dock, theme);
    let dock_tab_bar = dock
        .downcast_ref::<DockTabGroup>()
        .map(DockTabGroup::tab_bar_height)
        .ok_or("dock")?;

    Ok(Geometry {
        icon_button: rect_of(&mut icon, theme)?,
        radio: rect_of(&mut radio, theme)?,
        toggle: rect_of(&mut toggle, theme)?,
        menu_item,
        titlebar,
        dock_tab_bar,
    })
}

#[test]
fn default_design_reproduces_the_previous_constants() -> Result<(), String> {
    let default = ThemeManager::default();
    assert_eq!(theme(DesignConfig::default())?, default);
    assert_eq!(*default.component_metrics(), ComponentMetrics::MATERIAL3);
    assert_eq!(MIN_TOUCH_TARGET_DP, 48.0);
    assert_eq!(iron_engine_ui::widgets::menu::MENU_ITEM_HEIGHT_DP, 48.0);
    assert_eq!(Md3InternalWindow::TITLEBAR_HEIGHT, 40.0);
    let g = geometry(&default)?;
    assert_eq!((g.icon_button.width, g.icon_button.height), (48.0, 48.0));
    assert_eq!(g.radio.height, 48.0);
    assert_eq!(g.menu_item, 48.0);
    assert_eq!(g.titlebar, 40.0);
    assert_eq!(g.dock_tab_bar, 36.0);
    Ok(())
}

#[test]
fn component_tokens_in_design_config_change_every_component() -> Result<(), String> {
    let mut components = ComponentMetrics::MATERIAL3;
    components.touch_target = 56.0;
    components.menu.item_height = 44.0;
    components.window.titlebar_height = 48.0;
    components.dock.tab_bar_height = 44.0;
    let big = theme(DesignConfig::default().with_components(components))?;
    let before = geometry(&ThemeManager::default())?;
    let after = geometry(&big)?;

    assert_eq!(
        (after.icon_button.width, after.icon_button.height),
        (56.0, 56.0)
    );
    assert_eq!(after.radio.height, 56.0);
    assert!(after.radio.width > before.radio.width);
    assert!(after.toggle.height >= 56.0 && after.toggle.height > before.toggle.height);
    assert_eq!(after.menu_item, 44.0);
    assert_eq!(after.titlebar, 48.0);
    assert_eq!(after.dock_tab_bar, 44.0);

    // Runtime change through the theme reaches the same components.
    let mut runtime = ThemeManager::default();
    runtime.set_component_metrics(components);
    assert_eq!(geometry(&runtime)?, after);
    Ok(())
}

#[test]
fn density_in_design_config_changes_every_component() -> Result<(), String> {
    let compact = theme(DesignConfig::default().with_density(UiDensity::Compact))?;
    let comfortable = theme(DesignConfig::default().with_density(UiDensity::Comfortable))?;
    let (c, s, l) = (
        geometry(&compact)?,
        geometry(&ThemeManager::default())?,
        geometry(&comfortable)?,
    );
    for (name, small, standard, large) in [
        ("menu", c.menu_item, s.menu_item, l.menu_item),
        ("titlebar", c.titlebar, s.titlebar, l.titlebar),
        ("dock", c.dock_tab_bar, s.dock_tab_bar, l.dock_tab_bar),
    ] {
        assert!(
            small < standard && standard < large,
            "{name}: {small} {standard} {large}"
        );
    }
    Ok(())
}

#[test]
fn shape_family_in_design_config_reaches_every_surface() -> Result<(), String> {
    fn tree() -> Box<dyn Widget> {
        Box::new(
            FlexContainer::col()
                .with_child(Md3Button::new("Save", ButtonVariant::Filled))
                .with_child(Md3Button::new("Cancel", ButtonVariant::Outlined))
                .with_child(Md3IconButton::new("add", "Add"))
                .with_child(Md3ToggleButton::new("Bold", ToggleButtonVariant::Tonal))
                .with_child(Md3Chip::new("Filter")),
        )
    }
    // Whether each instance is a pill (both ends fully round), and its flag.
    let flags = |theme: &ThemeManager| -> Vec<(bool, f32)> {
        draw(&mut tree(), theme)
            .instances
            .iter()
            .map(|i| {
                let full = i.bounds[2].min(i.bounds[3]) * 0.49;
                let pill = i.corner_radii.iter().all(|r| *r >= full);
                (pill, i.notch_data[3])
            })
            .collect()
    };
    let circular = flags(&ThemeManager::default());
    let continuous = flags(&theme(
        DesignConfig::default().with_shape_family(CornerGeometry::Continuous),
    )?);
    assert_eq!(circular.len(), continuous.len());
    let shaped = circular.iter().filter(|(_, flag)| *flag == -1.0).count();
    assert!(shaped >= 5, "{shaped} theme-shaped instances");
    for ((pill, before), (_, after)) in circular.iter().zip(&continuous) {
        if *before == -1.0 {
            // A pill keeps its round ends in every family.
            assert_eq!(*after, if *pill { -1.0 } else { 1.0 });
        }
    }
    assert!(continuous.iter().any(|(_, flag)| *flag == 1.0));
    Ok(())
}

#[test]
fn css_registry_is_generated_from_design_tokens() -> Result<(), String> {
    let mut components = ComponentMetrics::MATERIAL3;
    components.menu.item_height = 44.0;
    let theme = theme(
        DesignConfig::default()
            .with_dark(true)
            .with_components(components),
    )?;
    let registry = CssVarRegistry::from_design_tokens(theme.tokens());
    assert_eq!(registry.get("--iron-comp-menu-item-height"), Some("44dp"));
    assert_eq!(
        registry.get("--md-sys-color-primary"),
        Some(theme.scheme().primary.to_hex().as_str())
    );

    // The legacy scheme sync writes the same color values.
    let mut legacy = CssVarRegistry::from_design_tokens(theme.tokens());
    legacy.sync_md3_scheme(theme.scheme());
    assert_eq!(legacy, registry);

    // Default registry = Material 3 baseline tokens.
    let default = CssVarRegistry::default();
    assert_eq!(
        default.get("--md-sys-color-primary"),
        Some(ThemeManager::default().scheme().primary.to_hex().as_str())
    );
    assert_eq!(default.get("--md-sys-shape-corner-medium"), Some("12dp"));
    assert_eq!(
        default.get("--iron-comp-window-titlebar-height"),
        Some("40dp")
    );
    Ok(())
}

#[test]
fn button_group_and_split_button_follow_the_touch_target_token() -> Result<(), String> {
    let mut components = ComponentMetrics::MATERIAL3;
    components.touch_target = 56.0;
    let big = theme(DesignConfig::default().with_components(components))?;
    let heights = |theme: &ThemeManager| -> Result<(f32, f32), String> {
        let mut split: Box<dyn Widget> = Box::new(Md3SplitButton::new("Save", "More options"));
        let mut group: Box<dyn Widget> = Box::new(Md3ButtonGroup::new(
            "Period",
            vec![ButtonGroupItem::text("Day"), ButtonGroupItem::text("Week")],
            ButtonGroupVariant::Standard,
        ));
        Ok((
            rect_of(&mut split, theme)?.height,
            rect_of(&mut group, theme)?.height,
        ))
    };
    assert_eq!(heights(&ThemeManager::default())?, (48.0, 48.0));
    assert_eq!(heights(&big)?, (56.0, 56.0));
    Ok(())
}
