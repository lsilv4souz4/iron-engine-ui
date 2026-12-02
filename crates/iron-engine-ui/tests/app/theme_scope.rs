//! A theme per subtree. A `ThemeScope` gives its child a theme of its
//! own (dark panel in a light app, brand banner, denser toolbar); widgets
//! outside keep the window theme.

use crate::support;
use support::*;

use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::paint_cache::PaintCache;
use iron_engine_ui::core::widget::{find_widget, RenderOutput};
use iron_engine_ui::design::color::Argb;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Md3MenuButton;

const W: f32 = 600.0;
const H: f32 = 400.0;

fn rgba(color: Argb) -> [f32; 4] {
    color.to_linear_f32_rgba()
}

/// The container color painted exactly over the box of `id`.
fn fill_of(frame: &Frame, id: WidgetId) -> Result<[f32; 4], String> {
    let rect = frame
        .boxes
        .get(&id)
        .ok_or_else(|| format!("no box for {id:?}"))?;
    frame
        .instances
        .iter()
        .find(|p| p.bounds == rect.to_array() && p.bg_color[3] > 0.0)
        .map(|p| p.bg_color)
        .ok_or_else(|| format!("nothing painted over {id:?}"))
}

#[test]
fn a_button_inside_a_dark_scope_paints_the_dark_primary() -> Result<(), String> {
    let light = ThemeManager::default();
    let dark = light.derive(&ThemeOverride::dark());
    assert_ne!(light.scheme().primary, dark.scheme().primary);

    let outside = Md3Button::new("Outside", ButtonVariant::Filled);
    let inside = Md3Button::new("Inside", ButtonVariant::Filled);
    let (outside_id, inside_id) = (outside.id, inside.id);
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(outside)
            .with_child(ThemeScope::new(ThemeOverride::dark(), inside)),
    );
    let frame = Frame::draw_with(&mut root, W, H, &light);

    assert_eq!(fill_of(&frame, outside_id)?, rgba(light.scheme().primary));
    assert_eq!(fill_of(&frame, inside_id)?, rgba(dark.scheme().primary));
    // Text follows: the label inside takes the dark on-primary.
    let on_primary = rgba(dark.scheme().on_primary);
    assert!(
        frame
            .text
            .iter()
            .any(|t| t.text.as_str() == "Inside" && t.color == on_primary),
        "the label inside uses the scope's on-primary"
    );
    assert!(frame
        .text
        .iter()
        .any(|t| t.text.as_str() == "Outside" && t.color == rgba(light.scheme().on_primary)));
    Ok(())
}

#[test]
fn seed_density_and_text_scale_reach_the_subtree_only() -> Result<(), String> {
    let light = ThemeManager::default();
    let brand = ThemeOverride::default()
        .with_seed(Argb::from_rgb(0x00, 0x6A, 0x60))
        .with_density(UiDensity::Compact)
        .with_text_scale(1.5);
    let scoped = light.derive(&brand);

    let outside = Md3Button::new(
        "Long label, well above the minimum width",
        ButtonVariant::Filled,
    );
    let inside = Md3Button::new(
        "Long label, well above the minimum width",
        ButtonVariant::Filled,
    );
    let (outside_id, inside_id) = (outside.id, inside.id);
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(outside)
            .with_child(ThemeScope::new(brand, inside)),
    );
    let frame = Frame::draw_with(&mut root, W, H, &light);
    assert_eq!(fill_of(&frame, inside_id)?, rgba(scoped.scheme().primary));
    assert_eq!(fill_of(&frame, outside_id)?, rgba(light.scheme().primary));
    let size = |id: WidgetId| frame.boxes.get(&id).map(|r| r.width).unwrap_or_default();
    assert!(
        size(inside_id) > size(outside_id),
        "the same label at 150 % lays out wider ({} vs {})",
        size(inside_id),
        size(outside_id)
    );
    Ok(())
}

#[test]
fn a_menu_opened_inside_the_scope_uses_the_scope_colors() {
    let light = ThemeManager::default();
    let dark = light.derive(&ThemeOverride::dark());
    let open_menu = || {
        let mut menu = Md3MenuButton::new("Actions", vec![Md3MenuItem::new("a", "Open")]);
        let mut click = DomEvent::new(DomEventKind::Click);
        click.client_x = 10.0;
        click.client_y = 10.0;
        menu.handle_event(&click, LayoutRect::new(0.0, 0.0, 120.0, 40.0));
        menu
    };
    let menu_surfaces = |root: Box<dyn Widget>| {
        let mut root = root;
        let mut frame = Frame::default();
        for _ in 0..3 {
            frame = Frame::draw_with(&mut root, W, H, &light);
        }
        let count = |color: Argb| {
            frame
                .overlay_instances
                .iter()
                .filter(|p| p.bg_color == rgba(color) && p.shadow_data[3] > 0.0)
                .count()
        };
        (
            count(light.scheme().surface_container),
            count(dark.scheme().surface_container),
        )
    };
    let inside = menu_surfaces(Box::new(
        FlexContainer::col().with_child(ThemeScope::new(ThemeOverride::dark(), open_menu())),
    ));
    assert_eq!(inside, (0, 1), "the popup takes the scope's surface");
    let outside = menu_surfaces(Box::new(FlexContainer::col().with_child(open_menu())));
    assert_eq!(outside, (1, 0), "outside a scope the popup keeps the app's");
}

#[test]
fn the_focus_ring_uses_the_scope_colors() {
    let light = ThemeManager::default();
    let dark = light.derive(&ThemeOverride::dark());
    let inside = Md3Button::new("Inside", ButtonVariant::Filled);
    let id = inside.id;
    let mut root: Box<dyn Widget> =
        Box::new(FlexContainer::col().with_child(ThemeScope::new(ThemeOverride::dark(), inside)));
    let frame = Frame::draw_with(&mut root, W, H, &light);
    let mut manager = InteractionManager::new();
    manager.focused_widget = Some(id);
    let mut ring = Vec::new();
    manager.paint_focus_indicator(root.as_ref(), &frame.hits, &frame.boxes, &light, &mut ring);
    assert!(!ring.is_empty(), "a ring is painted");
    assert!(ring
        .iter()
        .all(|r| r.border_color == rgba(dark.scheme().primary)));
}

#[test]
fn the_scope_adds_no_semantic_node_and_no_hit_box() {
    let inside = Md3Button::new("Inside", ButtonVariant::Filled);
    let scope = ThemeScope::new(ThemeOverride::dark(), inside);
    let scope_id = scope.id();
    let mut root: Box<dyn Widget> = Box::new(FlexContainer::col().with_child(scope));
    let frame = Frame::draw(&mut root, W, H);
    assert!(frame.hits.iter().all(|h| h.id != scope_id));
    let query = A11yQuery::of_frame(root.as_ref(), &frame);
    assert!(query.by_label("Inside").is_some());
    assert!(query.assert_tree_valid().is_ok());
}

/// A host-like loop: one engine and one paint cache across frames.
struct Host {
    engine: LayoutEngine,
    cache: PaintCache,
    frame: Frame,
}

impl Host {
    fn new() -> Self {
        Self {
            engine: LayoutEngine::new(),
            cache: PaintCache::new(),
            frame: Frame::default(),
        }
    }
    fn draw(&mut self, root: &mut Box<dyn Widget>, theme: &ThemeManager) {
        let f = &mut self.frame;
        let mut output = RenderOutput::new(
            &mut f.instances,
            &mut f.text,
            &mut f.overlay_instances,
            &mut f.overlay_text,
            &mut f.hits,
            &mut f.boxes,
        );
        output.paint_cache = Some(&mut self.cache);
        output.ordered_effects_only = true;
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(W, H),
            theme,
            W,
            H,
            &mut output,
        );
    }
}

#[test]
fn toggling_the_signal_repaints_only_the_subtree() -> Result<(), String> {
    let light = ThemeManager::default();
    let dark_theme = light.derive(&ThemeOverride::dark());
    let dark = Signal::new(false);
    let outside = Md3Button::new("Outside", ButtonVariant::Filled);
    let inside = Md3Button::new("Inside", ButtonVariant::Filled);
    let (outside_id, inside_id) = (outside.id, inside.id);
    let scope = ThemeScope::new(
        Prop::derived(move || ThemeOverride::default().with_dark(dark.get())),
        inside,
    );
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::col()
            .with_child(outside)
            .with_child(FlexContainer::row().with_child(scope)),
    );
    let mut host = Host::new();
    for _ in 0..3 {
        host.draw(&mut root, &light);
    }
    assert_eq!(
        fill_of(&host.frame, inside_id)?,
        rgba(light.scheme().primary)
    );
    assert!(
        host.cache.regenerated_last_frame().is_empty(),
        "at rest {:?} in={inside_id:?} out={outside_id:?}",
        host.cache.regenerated_last_frame()
    );

    dark.set(true);
    let outside_flags = find_widget(root.as_ref(), outside_id)
        .and_then(|w| w.dirty_flags())
        .map(|f| f.get())
        .ok_or("outside button has no marks")?;
    assert!(
        !outside_flags.intersects(Dirty::LAYOUT | Dirty::PAINT | Dirty::TEXT),
        "nothing outside the scope is marked: {outside_flags:?}"
    );
    host.draw(&mut root, &light);
    let regenerated = host.cache.regenerated_last_frame();
    assert!(
        regenerated.contains(&inside_id),
        "the subtree is painted again"
    );
    assert!(
        !regenerated.contains(&outside_id),
        "the button outside is copied from the last frame"
    );
    assert_eq!(
        fill_of(&host.frame, inside_id)?,
        rgba(dark_theme.scheme().primary)
    );
    assert_eq!(
        fill_of(&host.frame, outside_id)?,
        rgba(light.scheme().primary)
    );

    // Back at rest: nothing is generated again.
    host.draw(&mut root, &light);
    host.draw(&mut root, &light);
    assert!(host.cache.regenerated_last_frame().is_empty());
    Ok(())
}

#[test]
fn the_derived_theme_is_cached_until_the_parent_changes() {
    let mut app = ThemeManager::default();
    let scope = ThemeScope::new(ThemeOverride::dark(), FlexContainer::col());
    let first = scope.scoped_theme(&app);
    let again = scope.scoped_theme(&app);
    assert!(
        matches!((&first, &again), (Some(a), Some(b)) if std::rc::Rc::ptr_eq(a, b)),
        "same parent, same derived theme"
    );
    app.set_seed_color(Argb::from_rgb(0xB0, 0x20, 0x30));
    let changed = scope.scoped_theme(&app);
    assert!(
        matches!((&first, &changed), (Some(a), Some(b)) if !std::rc::Rc::ptr_eq(a, b)),
        "a new parent revision derives again"
    );
    assert!(changed.is_some_and(|t| t.is_dark() && t.seed_color() == app.seed_color()));
    // An empty override inherits as is.
    let plain = ThemeScope::new(ThemeOverride::new(), FlexContainer::col());
    assert!(plain.scoped_theme(&app).is_none());
}

#[test]
fn nested_scopes_compose() -> Result<(), String> {
    let light = ThemeManager::default();
    let seed = Argb::from_rgb(0x00, 0x6A, 0x60);
    let expected = light
        .derive(&ThemeOverride::dark())
        .derive(&ThemeOverride::default().with_seed(seed));
    let inside = Md3Button::new("Inside", ButtonVariant::Filled);
    let id = inside.id;
    let mut root: Box<dyn Widget> = Box::new(ThemeScope::new(
        ThemeOverride::dark(),
        ThemeScope::new(ThemeOverride::default().with_seed(seed), inside),
    ));
    let frame = Frame::draw_with(&mut root, W, H, &light);
    assert_eq!(fill_of(&frame, id)?, rgba(expected.scheme().primary));
    assert!(expected.is_dark());
    Ok(())
}
