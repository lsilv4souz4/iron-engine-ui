//! The contrast rules of the audit over frames painted by real
//! components (the unit tests of `scene_audit` use hand-made primitives).
//! The gallery pass flagged the outlined field's label: it was painted
//! in the outline color (`outline`, meant for 3:1 marks), 4.26:1 on the
//! surface, where Material 3 asks for `on-surface-variant`.

use iron_engine_core::inspector::{check_contrast, SceneSamples};
use iron_engine_ui::{
    core::{interaction::WidgetHitBox, widget::RenderOutput},
    layout::LayoutEngine,
    prelude::*,
    widgets::{DrawerEntry, Md3NavigationBar, Md3NavigationDrawer, Md3TextField, NavDestination},
};
use std::collections::HashMap;

/// The samples of one frame of `root` in the default theme, 800×600.
fn samples(mut root: Box<dyn Widget>) -> SceneSamples {
    let (mut p, mut t, mut op, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut hits: Vec<WidgetHitBox> = Vec::new();
    let mut boxes = HashMap::new();
    let theme = ThemeManager::default();
    render_widget_tree(
        &mut root,
        &mut LayoutEngine::default(),
        &CssContext::new(800.0, 600.0),
        &theme,
        800.0,
        600.0,
        &mut RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes),
    );
    let base = theme.scheme().surface.to_linear_f32_rgba();
    SceneSamples::from_scene([&p, &op], [&t, &ot], [base[0], base[1], base[2]])
}

fn low_contrast(name: &str, root: Box<dyn Widget>) {
    let s = samples(root);
    assert!(!s.texts.is_empty(), "{name}: the frame painted text");
    let issues = check_contrast(&s.texts, &s.painted, s.base);
    assert!(issues.is_empty(), "{name}: {issues:?}");
}

#[test]
fn text_field_labels_pass_the_text_contrast_rule() {
    low_contrast("outlined", Box::new(Md3TextField::outlined("Full name")));
    low_contrast("filled", Box::new(Md3TextField::filled("Full name")));
    let typed = Md3TextField::outlined("Full name").with_value("Ana".to_string());
    low_contrast("outlined with text", Box::new(typed));
}

#[test]
fn navigation_badges_pass_the_text_contrast_rule() {
    let bar = Md3NavigationBar::new(
        "Navigation",
        vec![
            NavDestination::new("Home", "home"),
            NavDestination::new("Favorites", "fav").with_badge(BadgeContent::Dot),
            NavDestination::new("Alerts", "bell").with_badge(BadgeContent::Count(12)),
        ],
    );
    low_contrast("bar", Box::new(bar));
    let drawer = Md3NavigationDrawer::standard(
        "Drawer",
        vec![
            DrawerEntry::Header("Boxes".into()),
            DrawerEntry::Destination(
                NavDestination::new("Favorites", "fav").with_badge(BadgeContent::Count(3)),
            ),
        ],
    );
    low_contrast("drawer", Box::new(drawer));
}
