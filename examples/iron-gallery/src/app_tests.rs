//! Tests of the gallery shell: navigation through real events (rail, drawer,
//! home tiles, palette, breadcrumb), telemetry, stable chrome identity, the
//! settings popover, the narrow layout and the geometry of every page.
use super::*;
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::{
    coords::LogicalPoint,
    interaction::{InteractionManager, WidgetHitBox},
    widget::{render_widget_tree, RenderOutput, TextDrawCommand},
};
use iron_engine_ui::js::events::DomEventKind;
use iron_engine_ui::layout::engine::LayoutBoxes;
use std::collections::HashMap;

const W: f32 = 1280.0;
const H: f32 = 800.0;

fn contains_id(widget: &dyn Widget, id: WidgetId) -> bool {
    widget.id() == id
        || widget
            .children()
            .iter()
            .any(|child| contains_id(child.as_ref(), id))
}

struct Frame {
    text: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}
fn frame(root: &mut Box<dyn Widget>, width: f32, height: f32) -> Frame {
    frame_with_theme(root, width, height, &ThemeManager::default())
}
fn frame_with_theme(
    root: &mut Box<dyn Widget>,
    width: f32,
    height: f32,
    theme: &ThemeManager,
) -> Frame {
    frame_with_engine(root, &mut LayoutEngine::new(), width, height, theme)
}
fn frame_with_engine(
    root: &mut Box<dyn Widget>,
    engine: &mut LayoutEngine,
    width: f32,
    height: f32,
    theme: &ThemeManager,
) -> Frame {
    // These read what the page builds, shown or not (texts below the
    // fold, a sheet still sliding in): every widget draws.
    iron_engine_ui::core::widget::set_paint_culling(false);
    let mut primitives = Vec::new();
    let mut text = Vec::new();
    let mut overlays = Vec::new();
    let mut overlay_text = Vec::new();
    let mut hits = Vec::new();
    let mut boxes = LayoutBoxes::default();
    render_widget_tree(
        root,
        engine,
        &CssContext::new(width, height),
        theme,
        width,
        height,
        &mut RenderOutput::new(
            &mut primitives,
            &mut text,
            &mut overlays,
            &mut overlay_text,
            &mut hits,
            &mut boxes,
        ),
    );
    root.update_layout_boxes(&boxes);
    text.extend(overlay_text);
    Frame { text, hits, boxes }
}
impl Frame {
    fn has_text(&self, text: &str) -> bool {
        self.text.iter().any(|t| t.text == text)
    }
    fn baseline(&self, text: &str) -> Option<f32> {
        self.text
            .iter()
            .find(|t| t.text == text)
            .map(|t| t.baseline_y)
    }
    fn finite(&self) -> bool {
        self.boxes.values().all(|r| {
            r.width.is_finite() && r.height.is_finite() && r.width >= 0.0 && r.height >= 0.0
        })
    }
}
/// Pointer down, up and click at `(x, y)`, through the hit test.
fn click_at(root: &mut Box<dyn Widget>, f: &Frame, x: f32, y: f32) -> Result<(), String> {
    let hit = InteractionManager::hit_test(&f.hits, LogicalPoint::new(x, y))
        .ok_or_else(|| format!("no hit at {x},{y}"))?;
    let (id, rect) = (hit.id, hit.rect);
    root.dispatch_event_to_target(id, &DomEvent::pointer_down(x, y, 0), rect);
    root.dispatch_event_to_target(id, &DomEvent::pointer_up(x, y, 0), rect);
    root.dispatch_event_to_target(id, &DomEvent::click(x, y), rect);
    Ok(())
}
/// Clicks the `nth` occurrence (top to bottom) of the drawn text `title`.
fn click_nth(root: &mut Box<dyn Widget>, f: &Frame, title: &str, nth: usize) -> Result<(), String> {
    let mut labels: Vec<&TextDrawCommand> = f.text.iter().filter(|c| c.text == title).collect();
    labels.sort_by(|a, b| a.baseline_y.total_cmp(&b.baseline_y));
    let label = labels
        .get(nth)
        .ok_or_else(|| format!("missing {title} #{nth}"))?;
    click_at(root, f, label.x + 4.0, label.baseline_y - 6.0)
}
fn click(root: &mut Box<dyn Widget>, f: &Frame, title: &str) -> Result<(), String> {
    click_nth(root, f, title, 0)
}
/// Clicks the center of the box of the widget with stable id `key`.
fn click_id(
    root: &mut Box<dyn Widget>,
    f: &Frame,
    ids: &HashMap<String, WidgetId>,
    key: &str,
) -> Result<(), String> {
    let id = ids.get(key).ok_or_else(|| format!("no id {key}"))?;
    let r = f.boxes.get(id).ok_or_else(|| format!("no box {key}"))?;
    click_at(root, f, r.x + r.width * 0.5, r.y + r.height * 0.5)
}
fn key_down(code: u32, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl,
        alt: false,
    })
}
type Ids = HashMap<String, WidgetId>;
fn app_at(page: &str) -> Result<(Nav, Ids, Box<dyn Widget>), String> {
    let app = GalleryApp::new().with_initial_page(page)?;
    let (nav, ids) = (app.nav, app.ids.clone());
    Ok((nav, ids, Box::new(app)))
}
/// The screen of the router entry shown (the first one in the tree).
fn shown_slot(widget: &dyn Widget) -> Option<&PageSlot> {
    if let Some(slot) = widget.downcast_ref::<PageSlot>() {
        return Some(slot);
    }
    widget
        .children()
        .iter()
        .find_map(|child| shown_slot(child.as_ref()))
}
/// The demo of the page shown: page id and widget id.
fn shown_demo(widget: &dyn Widget) -> Option<(&'static str, WidgetId)> {
    shown_slot(widget).and_then(|slot| slot.demo)
}
fn ids_of(root: &dyn Widget) -> Ids {
    root.downcast_ref::<GalleryApp>()
        .map(|app| app.ids.clone())
        .unwrap_or_default()
}

/// Navigating keeps the identity of the chrome so keyboard focus
/// and the drawer position survive the rebuild.
#[test]
fn navigation_keeps_chrome_identity() {
    let mut app = GalleryApp::new()
        .with_initial_page("buttons")
        .unwrap_or_default();
    let keys = [
        "rail",
        "appbar:search",
        "appbar:theme",
        "drawer",
        "drawer:filter",
        "list:Components:Actions",
        "viewport",
        "tabs",
        "action:reset",
    ];
    let before: Vec<WidgetId> = keys.iter().map(|k| app.ids[*k]).collect();
    app.nav.select("inputs");
    app.rebuild();
    for (key, id) in keys.iter().zip(&before) {
        assert_eq!(app.ids[*key], *id, "{key} changed identity");
        assert!(contains_id(&app.root, *id), "{key} missing after rebuild");
    }
}

fn drawer_headers(widget: &dyn Widget, out: &mut Vec<WidgetId>) {
    if let Some(accordion) = widget.downcast_ref::<Md3Accordion>() {
        out.extend_from_slice(accordion.header_ids());
    }
    for child in widget.children() {
        drawer_headers(child.as_ref(), out);
    }
}

/// The headers of the drawer's categories keep their ids when another
/// page opens (the MCP scripts found a focused header recreated with a new
/// id, so keyboard focus was lost on every navigation).
#[test]
fn drawer_headers_keep_their_ids_across_navigation() {
    let mut app = GalleryApp::new()
        .with_initial_page("buttons")
        .unwrap_or_default();
    let mut before = Vec::new();
    drawer_headers(&app.root, &mut before);
    assert!(!before.is_empty(), "the drawer has category headers");
    app.nav.select("inputs");
    app.rebuild();
    let mut after = Vec::new();
    drawer_headers(&app.root, &mut after);
    assert_eq!(before, after);
}

#[test]
fn rail_and_drawer_navigate_with_real_events_and_remember_pages() -> Result<(), String> {
    let (nav, _, mut root) = app_at("home")?;
    let f = frame(&mut root, W, H);
    assert!(!f.has_text("Filter pages"), "home has no drawer");
    click(&mut root, &f, "Animations")?;
    let f = frame(&mut root, W, H);
    assert_eq!(
        Some(nav.snapshot().location()),
        Some(RailTab::Section(GallerySection::Animations))
    );
    assert!(f.has_text("Filter pages"));
    click(&mut root, &f, "Curves")?;
    let f = frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("curves"));
    click(&mut root, &f, "Components")?;
    let f = frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("buttons"));
    assert!(f.has_text("Buttons and FAB"));
    // The drawer lists the page in its category; clicking it opens it.
    click(&mut root, &f, "Icon and toggle buttons")?;
    let f = frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("icon_buttons"));
    click(&mut root, &f, "Animations")?;
    frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("curves"));
    // The breadcrumb goes back home.
    let f = frame(&mut root, W, H);
    click(&mut root, &f, "Home")?;
    frame(&mut root, W, H);
    assert_eq!(Some(nav.snapshot().location()), Some(RailTab::Home));
    Ok(())
}

#[test]
fn home_tiles_and_news_navigate() -> Result<(), String> {
    // A tall window: the home page shows every section without scrolling.
    const TALL: f32 = 2800.0;
    let (nav, _, mut root) = app_at("home")?;
    let f = frame(&mut root, W, TALL);
    assert!(f.has_text("Start here") && f.has_text("Getting started"));
    click(&mut root, &f, "Modal dialog")?;
    frame(&mut root, W, TALL);
    assert_eq!(nav.snapshot().page(), Some("modal"));
    nav.go_home();
    let f = frame(&mut root, W, TALL);
    click(&mut root, &f, "Physics and curves")?;
    frame(&mut root, W, H);
    assert_eq!(
        Some(nav.snapshot().location()),
        Some(RailTab::Section(GallerySection::Animations))
    );
    nav.go_home();
    let f = frame(&mut root, W, TALL);
    click(&mut root, &f, "Flexible layout")?;
    frame(&mut root, W, TALL);
    assert_eq!(nav.snapshot().page(), Some("layout_flex"));
    nav.go_home();
    let f = frame(&mut root, W, TALL);
    click(&mut root, &f, "View components")?;
    frame(&mut root, W, TALL);
    assert_eq!(nav.snapshot().page(), Some("buttons"));
    Ok(())
}

#[test]
fn drawer_filter_narrows_the_pages_by_typing() -> Result<(), String> {
    let (nav, ids, mut root) = app_at("buttons")?;
    let mut manager = InteractionManager::new();
    let f = frame(&mut root, W, H);
    assert!(f.has_text("Color, date and time"));
    let field = ids["drawer:filter"];
    let r = f.boxes.get(&field).ok_or("no filter box")?;
    let point = LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5);
    manager.on_pointer_down(point, 0, &f.hits, &mut root, &f.boxes);
    manager.on_pointer_up(point, 0, &f.hits, &mut root, &f.boxes);
    let f = frame(&mut root, W, H);
    for ch in ["s", "l", "i", "d"] {
        manager.dispatch_key_event(
            &DomEvent::new(DomEventKind::TextInput(ch.into())),
            &mut root,
            &f.boxes,
        );
    }
    let f = frame(&mut root, W, H);
    assert_eq!(nav.filter.try_get().as_deref(), Some("slid"));
    assert!(f.has_text("Sliders"));
    assert!(!f.has_text("Color, date and time"), "filtered out");
    assert!(f.has_text("Buttons and FAB"), "the page shown stays");
    nav.filter.set("zzzz".into());
    let f = frame(&mut root, W, H);
    assert!(f.has_text("No page matches the filter."));
    Ok(())
}

#[test]
fn command_palette_opens_with_ctrl_k_and_lists_every_page() -> Result<(), String> {
    let (nav, _, mut root) = app_at("home")?;
    let mut manager = InteractionManager::new();
    let f = frame(&mut root, W, H);
    manager.dispatch_keyboard_event(&key_down(75, true), &mut root, &f.hits, &f.boxes);
    fn palette(root: &mut Box<dyn Widget>) -> Result<&mut Md3CommandPalette, String> {
        root.children_mut()
            .first_mut()
            .and_then(|p| p.downcast_mut::<Md3CommandPalette>())
            .ok_or_else(|| "palette missing".to_owned())
    }
    assert!(palette(&mut root)?.is_open());
    let catalog = get_catalog();
    assert!(palette(&mut root)?.registry().len() >= catalog.len() + 3);
    for item in &catalog {
        assert!(palette(&mut root)?
            .registry()
            .contains(&format!("page.{}", item.id)));
    }
    palette(&mut root)?.set_query("curves");
    assert!(palette(&mut root)?.run_active());
    frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("curves"));
    assert_eq!(
        Some(nav.snapshot().location()),
        Some(RailTab::Section(GallerySection::Animations))
    );
    // The search pill opens it too.
    let f = frame(&mut root, W, H);
    click(&mut root, &f, "Search pages · Ctrl+K")?;
    assert!(palette(&mut root)?.is_open());
    Ok(())
}

/// Every page the gallery shows reaches the run telemetry once.
#[test]
fn navigation_is_recorded_in_the_run_telemetry() -> Result<(), String> {
    use iron_engine_ui::core::telemetry::TelemetryRecorder;
    let telemetry = TelemetryRecorder::new("teste", "0");
    let mut root: Box<dyn Widget> = Box::new(GalleryApp::new().with_telemetry(telemetry.clone()));
    let f = frame(&mut root, W, H);
    click(&mut root, &f, "View components")?;
    let f = frame(&mut root, W, H);
    click(&mut root, &f, "Animations")?;
    let f = frame(&mut root, W, H);
    click(&mut root, &f, "Curves")?;
    frame(&mut root, W, H);
    frame(&mut root, W, H);
    let json = telemetry.to_json();
    let path: Vec<&str> = json
        .split("\"navigation\": [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .ok_or("no navigation")?
        .split("\"page\": \"")
        .skip(1)
        .filter_map(|p| p.split('"').next())
        .collect();
    // The router reports the path of each URL.
    assert_eq!(path, ["/", "/buttons", "/springs", "/curves"]);
    assert!(json.contains(&format!("\"pages_known\": {}", get_catalog().len() + 1)));
    assert!(json.contains("\"pages_visited\": 4"));
    Ok(())
}

/// Template: Playground drives the live widget, Related navigates, and
/// a page without a playground falls back to Example.
#[test]
fn template_playground_and_related_tabs() -> Result<(), String> {
    let (nav, _, mut root) = app_at("buttons")?;
    let f = frame(&mut root, W, H);
    assert!(f.text.iter().any(|t| t.text.contains("Desktop and web")));
    click(&mut root, &f, "Playground")?;
    let f = frame(&mut root, W, H);
    assert!(f.has_text("Properties") && f.has_text("Generated code"));
    let slot = shown_slot(root.as_ref()).ok_or("slot")?;
    assert!(slot.parked.is_some() && slot.playground_owner.is_some());
    click(&mut root, &f, "Related")?;
    let f = frame(&mut root, W, H);
    assert!(f.has_text("Other pages in Actions"));
    click(&mut root, &f, "Icon and toggle buttons")?;
    frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("icon_buttons"));
    assert_eq!(
        Some(nav.snapshot().tab()),
        Some(PageTab::Related),
        "the tab is kept"
    );
    nav.set_tab(PageTab::Playground);
    let f = frame(&mut root, W, H);
    assert!(f.has_text("Properties"), "icon_buttons has a playground");
    nav.select("interop");
    nav.set_tab(PageTab::Playground);
    let f = frame(&mut root, W, H);
    assert!(
        !f.has_text("Properties"),
        "interop has no playground and falls back to Exemplo"
    );
    Ok(())
}

fn find_typed<T: 'static>(widget: &dyn Widget, id: WidgetId) -> Option<&T> {
    if widget.id() == id {
        return widget.as_any().downcast_ref::<T>();
    }
    widget
        .children()
        .iter()
        .find_map(|child| find_typed::<T>(child.as_ref(), id))
}

/// Transitions animate: changing the page tab or the rail section keeps the
/// tabs and the rail of the previous tree, so their indicators slide (a
/// rebuilt widget would start snapped on the new selection, with no frame
/// of motion).
#[test]
fn tab_and_section_changes_keep_the_indicators_animating() -> Result<(), String> {
    let mut app = GalleryApp::new().with_initial_page("inputs")?;
    let (tabs_id, rail_id) = (app.ids["tabs"], app.ids["rail"]);
    let tabs_before = find_typed::<Md3Tabs>(&app.root, tabs_id).map(|t| t as *const Md3Tabs);
    app.nav.set_tab(PageTab::Code);
    app.rebuild();
    let tabs = find_typed::<Md3Tabs>(&app.root, tabs_id).ok_or("tabs")?;
    assert_eq!(Some(tabs as *const Md3Tabs), tabs_before, "same tabs");
    let code = template::tabs_for(
        &get_catalog()
            .into_iter()
            .find(|i| i.id == "inputs")
            .ok_or("inputs")?,
    )
    .iter()
    .position(|t| *t == PageTab::Code)
    .ok_or("code tab")?;
    assert_eq!(tabs.selected(), code);
    assert!(
        (tabs.indicator_position() - code as f32).abs() > 0.5,
        "the indicator starts where it was and slides"
    );
    // Let the rail settle on Componentes, then go home.
    for _ in 0..100 {
        iron_engine_ui::core::widget::tick_child(&mut app.root, 0.05);
    }
    app.nav.go_home();
    app.rebuild();
    let rail = find_typed::<Md3NavigationRail>(&app.root, rail_id).ok_or("rail")?;
    assert_eq!(rail.selected(), 0);
    assert!(
        rail.indicator_progress(0) < 0.5,
        "the rail indicator grows into Home instead of snapping"
    );
    Ok(())
}

#[test]
fn code_and_a11y_tabs_keep_the_demo_and_restore_replaces_it() -> Result<(), String> {
    let app = GalleryApp::new().with_initial_page("buttons")?;
    let before = shown_demo(&app);
    let mut root: Box<dyn Widget> = Box::new(app);
    let f = frame(&mut root, W, H);
    click(&mut root, &f, "Code")?;
    let f = frame(&mut root, W, H);
    let slot = shown_slot(root.as_ref()).ok_or("slot")?;
    assert_eq!(slot.demo, before, "the demo is parked, not rebuilt");
    assert!(slot.parked.is_some());
    assert!(f.has_text("How to build it"));
    click(&mut root, &f, "Accessibility")?;
    let f = frame(&mut root, W, H);
    assert!(f.has_text("Tab / Shift+Tab"));
    click(&mut root, &f, "Example")?;
    let f = frame(&mut root, W, H);
    let slot = shown_slot(root.as_ref()).ok_or("slot")?;
    assert_eq!(slot.demo, before);
    assert!(slot.parked.is_none());
    assert!(before.is_some_and(|(_, id)| f.boxes.contains_key(&id)));
    let scroll = root
        .as_any_mut()
        .downcast_mut::<GalleryApp>()
        .map(|app| app.page_scroll_state("buttons"))
        .ok_or("app")?;
    scroll.store(0.0, 120.0);
    click(&mut root, &f, "Restore demo")?;
    frame(&mut root, W, H);
    assert_ne!(shown_demo(root.as_ref()), before);
    assert_eq!(scroll.offset(), 0.0, "from zero, from the top");
    Ok(())
}

#[test]
fn settings_popover_applies_global_library_policy_and_keeps_the_mounted_demo() -> Result<(), String>
{
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::window::WinitApp;
    let mut host = WinitApp::new("gallery metrics", 1280, 800);
    let gallery = GalleryApp::new()
        .with_initial_page("buttons")?
        .with_metrics_controls(host.main_handle());
    gallery.nav.more_settings.set(vec![true]);
    let demo = shown_demo(&gallery);
    let nav = gallery.nav;
    let ids = gallery.ids.clone();
    let mut root: Box<dyn Widget> = Box::new(gallery);
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    click_id(&mut root, &f, &ids, "appbar:settings")?;
    let mut f = frame_with_theme(&mut root, W, H, host.theme_manager());
    for _ in 0..40 {
        root.tick(1.0 / 60.0);
        f = frame_with_theme(&mut root, W, H, host.theme_manager());
    }
    assert!(f.has_text("Text size (%)"), "popover open");
    click(&mut root, &f, "Compact")?;
    host.drain_pending_tasks();
    assert_eq!(
        host.theme_manager().ui_metrics().density(),
        UiDensity::Compact
    );
    click(&mut root, &f, "High")?;
    host.drain_pending_tasks();
    assert_eq!(
        host.theme_manager().contrast(),
        iron_engine_ui::design::color::ContrastLevel::High
    );
    // The panel is taller than the window: the lower groups are reached by
    // scrolling the popover (its scroll state is the gallery's `settings:scroll`).
    let scroll = settings_scroll(root.as_ref())?;
    scroll.request_scroll_to(0.0, 1000.0);
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    // The toggle starts at the system preference, so pass through both values.
    click(&mut root, &f, "Normal")?;
    host.drain_pending_tasks();
    assert!(!host.theme_manager().reduced_motion());
    click(&mut root, &f, "Reduced")?;
    host.drain_pending_tasks();
    assert!(host.theme_manager().reduced_motion());
    scroll.request_scroll_to(0.0, 0.0);
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    click(&mut root, &f, "Roboto")?;
    host.drain_pending_tasks();
    assert_eq!(
        host.theme_manager().font_settings().family,
        iron_engine_ui::core::theme::FontFamily::Roboto
    );
    // Text scale last: at 200% the segment labels no longer fit whole.
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    click(&mut root, &f, "200")?;
    host.drain_pending_tasks();
    assert_eq!(host.theme_manager().ui_metrics().text_scale(), 2.);
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    assert!(f.text.iter().any(|c| c.text == "Filled" && c.size_pt == 28));
    assert_eq!(nav.snapshot().page(), Some("buttons"));
    assert!(demo.is_some_and(|(_, id)| f.boxes.contains_key(&id)));
    // A pointer press outside the popover dismisses it (light dismiss); the
    // next click reaches the theme toggle in the app bar.
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    let hit = InteractionManager::hit_test(&f.hits, LogicalPoint::new(W * 0.5, H * 0.5))
        .ok_or("no dismiss layer")?;
    root.dispatch_event_to_target(
        hit.id,
        &DomEvent::pointer_down(W * 0.5, H * 0.5, 0),
        hit.rect,
    );
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    assert!(!f.has_text("Text size (%)"), "popover dismissed");
    click_id(&mut root, &f, &ids, "appbar:theme")?;
    host.drain_pending_tasks();
    assert!(host.theme_manager().is_dark());
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    assert!(demo.is_some_and(|(_, id)| f.boxes.contains_key(&id)));
    Ok(())
}

/// When the system asks for less motion (Windows animation effects
/// off) and the settings follow the system, an Animations page
/// says so and "Turn on animations" makes the gallery animate anyway; a page of
/// another section says nothing.
#[test]
fn animations_pages_tell_about_the_system_request_and_offer_to_turn_motion_on() -> Result<(), String>
{
    use iron_engine_ui::core::theme::SystemUiPreferences;
    use iron_engine_ui::design::MotionPolicy;
    use iron_engine_ui::window::WinitApp;
    const NOTICE: &str = "Turn on animations";
    let mut host = WinitApp::new("gallery motion", 1280, 800);
    host.force_system_preferences(SystemUiPreferences {
        animations: Some(false),
        ..Default::default()
    });
    assert!(
        host.theme_manager().reduced_motion(),
        "following the system"
    );
    let gallery = GalleryApp::new()
        .with_initial_page("springs")?
        .with_metrics_controls(host.main_handle());
    let nav = gallery.nav;
    let mut root: Box<dyn Widget> = Box::new(gallery);
    // What the host pushes into the tree every time the value changes.
    root.set_reduced_motion(host.theme_manager().reduced_motion());
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    assert!(f.has_text(NOTICE), "the Animations page shows the notice");
    // Another section: nothing.
    nav.select("buttons");
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    assert!(!f.has_text(NOTICE));
    nav.select("springs");
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    assert!(f.has_text(NOTICE));
    // "Turn on animations" = Normal: the theme stops reducing, the system's
    // request is still known, and the notice goes away.
    click(&mut root, &f, NOTICE)?;
    host.drain_pending_tasks();
    assert_eq!(host.theme_manager().motion_policy(), MotionPolicy::Full);
    assert!(!host.theme_manager().reduced_motion());
    assert!(host.theme_manager().system_requests_reduced_motion());
    assert_eq!(nav.prefs.motion.try_get(), Some(1));
    root.set_reduced_motion(host.theme_manager().reduced_motion());
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    assert!(!f.has_text(NOTICE));
    Ok(())
}

/// The settings popover's scroll state (the gallery keeps it across rebuilds).
fn settings_scroll(root: &dyn Widget) -> Result<ScrollState, String> {
    root.as_any()
        .downcast_ref::<GalleryApp>()
        .and_then(|app| app.scroll.get("settings:scroll").cloned())
        .ok_or_else(|| "settings scroll state".to_owned())
}

/// In a short window the settings popover scrolls, so the lower groups
/// ("Movimento") can still be reached instead of being clipped.
#[test]
fn settings_popover_scrolls_to_reach_the_lower_groups_in_a_short_window() -> Result<(), String> {
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::window::WinitApp;
    const SHORT_H: f32 = 540.0;
    let host = WinitApp::new("gallery short", 1280, 540);
    let gallery = GalleryApp::new()
        .with_initial_page("buttons")?
        .with_metrics_controls(host.main_handle());
    gallery.nav.more_settings.set(vec![true]);
    let ids = gallery.ids.clone();
    let mut root: Box<dyn Widget> = Box::new(gallery);
    let f = frame_with_theme(&mut root, W, SHORT_H, host.theme_manager());
    click_id(&mut root, &f, &ids, "appbar:settings")?;
    let mut f = frame_with_theme(&mut root, W, SHORT_H, host.theme_manager());
    for _ in 0..40 {
        root.tick(1.0 / 60.0);
        f = frame_with_theme(&mut root, W, SHORT_H, host.theme_manager());
    }
    assert!(f.has_text("Text size (%)"), "popover open");
    let scroll = settings_scroll(root.as_ref())?;
    scroll.request_scroll_to(0.0, 1000.0);
    let f = frame_with_theme(&mut root, W, SHORT_H, host.theme_manager());
    assert!(
        scroll.offset() > 0.0,
        "popover content overflows and scrolls"
    );
    click(&mut root, &f, "Reduced")?;
    Ok(())
}

/// A host that starts dark (system preference) shows the toggle as dark,
/// so the first click switches to light instead of doing nothing.
#[test]
fn theme_toggle_follows_a_host_that_starts_dark() -> Result<(), String> {
    use iron_engine_ui::window::WinitApp;
    let mut host = WinitApp::new("gallery dark host", 1280, 800);
    host.theme_manager_mut().set_dark_mode(true);
    let gallery = GalleryApp::new().with_metrics_controls(host.main_handle());
    let ids = gallery.ids.clone();
    let mut root: Box<dyn Widget> = Box::new(gallery);
    // First frame paints the dark theme; the second lays out the synced toggle.
    frame_with_theme(&mut root, W, H, host.theme_manager());
    let f = frame_with_theme(&mut root, W, H, host.theme_manager());
    let ids = root
        .as_any()
        .downcast_ref::<GalleryApp>()
        .map_or(ids, |g| g.ids.clone());
    click_id(&mut root, &f, &ids, "appbar:theme")?;
    host.drain_pending_tasks();
    assert!(
        !host.theme_manager().is_dark(),
        "the first click switches to the light theme"
    );
    Ok(())
}

#[test]
fn catalog_pages_inherit_global_text_metrics_and_density() -> Result<(), String> {
    let mut theme = ThemeManager::default();
    theme.set_text_scale(2.).map_err(|e| e.to_string())?;
    for density in [
        UiDensity::Compact,
        UiDensity::Standard,
        UiDensity::Comfortable,
    ] {
        theme.set_density(density);
        for item in get_catalog() {
            let (_, _, mut root) = app_at(item.id)?;
            let f = frame_with_theme(&mut root, W, 1000., &theme);
            assert!(f.finite(), "{}", item.id);
            assert!(
                f.text
                    .iter()
                    .any(|t| t.text == item.title && t.size_pt == 48),
                "{}: page heading at 2x",
                item.id
            );
        }
    }
    Ok(())
}

#[test]
fn all_pages_layout_and_tick_at_narrow_and_wide_widths() -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    let catalog = get_catalog();
    pages.extend(catalog.iter().map(|i| i.id));
    for page in pages {
        assert!(ids.insert(page));
        let (_, _, mut root) = app_at(page)?;
        for width in [700.0, 1280.0] {
            let f = frame(&mut root, width, 800.0);
            let title = catalog
                .iter()
                .find(|i| i.id == page)
                .map_or("Start here", |i| i.title);
            assert!(f.has_text(title), "{page} at {width}");
            assert!(f.finite(), "{page} at {width}");
            root.tick(1.0 / 60.0);
        }
    }
    Ok(())
}

#[test]
fn drawer_scroll_reaches_last_item_without_moving_the_app_bar() -> Result<(), String> {
    let (_, ids, mut root) = app_at("buttons")?;
    let f = frame(&mut root, W, 600.0);
    let header = f.baseline("Iron Gallery");
    let drawer = f.boxes.get(&ids["drawer"]).ok_or("drawer box")?;
    let (x, y) = (
        drawer.x + drawer.width * 0.5,
        drawer.y + drawer.height * 0.5,
    );
    let hit = InteractionManager::hit_test(&f.hits, LogicalPoint::new(x, y)).ok_or("hit")?;
    root.dispatch_event_to_target(
        hit.id,
        &DomEvent::with_coords(
            DomEventKind::Wheel {
                delta_x: 0.0,
                delta_y: -8000.0,
            },
            x,
            y,
        ),
        LayoutRect::new(0.0, 0.0, W, 600.0),
    );
    let after = frame(&mut root, W, 600.0);
    assert_eq!(header, after.baseline("Iron Gallery"));
    let catalog = get_catalog();
    let categories = ordered_categories(&catalog, GallerySection::Components);
    let last_category = categories.last().copied().ok_or("no categories")?;
    let last = catalog
        .iter()
        .rfind(|i| i.section == GallerySection::Components && i.category == last_category)
        .ok_or("no items")?;
    let drawer = after.boxes.get(&ids["drawer"]).ok_or("drawer box")?;
    let shown = after
        .text
        .iter()
        .filter(|t| t.text == last.title && t.x < drawer.x + drawer.width)
        .any(|t| t.baseline_y > drawer.y && t.baseline_y < drawer.y + drawer.height);
    assert!(shown, "{} reachable by scrolling", last.title);
    Ok(())
}

/// The app bar menu button toggles the drawer with a real click, wide and
/// narrow, and also works from the home page (where the gallery starts).
#[test]
fn appbar_menu_toggles_the_drawer_with_a_real_click() -> Result<(), String> {
    for (width, start_open) in [(W, true), (800.0, false)] {
        let (nav, ids, mut root) = app_at("buttons")?;
        let f = frame(&mut root, width, H);
        assert_eq!(f.has_text("Filter pages"), start_open, "initial at {width}");
        click_id(&mut root, &f, &ids, "appbar:menu")?;
        let f = frame(&mut root, width, H);
        assert_eq!(nav.drawer.get(), Some(!start_open));
        assert_eq!(
            f.has_text("Filter pages"),
            !start_open,
            "toggled at {width}"
        );
        click_id(&mut root, &f, &ids, "appbar:menu")?;
        let f = frame(&mut root, width, H);
        assert_eq!(f.has_text("Filter pages"), start_open, "back at {width}");
    }
    let (nav, ids, mut root) = app_at("home")?;
    let f = frame(&mut root, W, H);
    assert!(!f.has_text("Filter pages"));
    click_id(&mut root, &f, &ids, "appbar:menu")?;
    let f = frame(&mut root, W, H);
    assert!(
        f.has_text("Filter pages"),
        "the menu opens the drawer from home"
    );
    assert_ne!(Some(nav.snapshot().location()), Some(RailTab::Home));
    Ok(())
}

#[test]
fn narrow_viewport_collapses_the_drawer_and_the_menu_button_reopens_it() -> Result<(), String> {
    let (nav, _, mut root) = app_at("buttons")?;
    let f = frame(&mut root, 800.0, 600.0);
    assert!(!f.has_text("Filter pages"), "drawer collapsed to the rail");
    assert!(f.has_text("Buttons and FAB"));
    let ids = ids_of(root.as_ref());
    click_id(&mut root, &f, &ids, "appbar:menu")?;
    let f = frame(&mut root, 800.0, 600.0);
    assert!(f.has_text("Filter pages"));
    // Choosing a page closes it again on a narrow window.
    click(&mut root, &f, "Icon and toggle buttons")?;
    let f = frame(&mut root, 800.0, 600.0);
    assert_eq!(nav.snapshot().page(), Some("icon_buttons"));
    assert!(!f.has_text("Filter pages"));
    // Back to a wide window: the drawer is open by default.
    let f = frame(&mut root, W, H);
    assert!(f.has_text("Filter pages"));
    Ok(())
}

#[test]
fn chrome_regions_do_not_overlap() -> Result<(), String> {
    let (_, ids, mut root) = app_at("inputs")?;
    let f = frame(&mut root, W, H);
    let rail = f.boxes[&ids["rail"]];
    let drawer = f.boxes[&ids["drawer"]];
    let viewport = f.boxes[&ids["viewport"]];
    let title = f
        .text
        .iter()
        .find(|t| t.text == "Iron Gallery")
        .ok_or("title")?;
    assert!(title.baseline_y < rail.y, "app bar above the rail");
    assert!(rail.x + rail.width <= drawer.x + 0.5);
    assert!(drawer.x + drawer.width <= viewport.x + 0.5);
    assert!(viewport.x + viewport.width <= W + 0.5);
    assert!(rail.width > 40.0 && drawer.width >= 250.0 && viewport.width > 600.0);
    let search = f
        .text
        .iter()
        .find(|t| t.text.starts_with("Search"))
        .ok_or("search")?;
    assert!(search.x > title.x + title.clip_bounds[2]);
    Ok(())
}

#[test]
fn inputs_keep_error_visible_and_select_survives_repeated_real_click_flow() -> Result<(), String> {
    let (_, _, mut root) = app_at("inputs")?;
    let mut manager = InteractionManager::new();
    let error_color = ThemeManager::default().scheme().error.to_linear_f32_rgba();
    for _ in 0..20 {
        let f = frame(&mut root, W, H);
        for error in f
            .text
            .iter()
            .filter(|c| c.size_pt == 11 && c.color == error_color && !c.text.is_empty())
        {
            assert!(
                error.baseline_y + 4.0 <= error.clip_bounds[1] + error.clip_bounds[3],
                "error line clipped: {error:?}"
            );
        }
        let select = f
            .text
            .iter()
            .find(|c| c.text.starts_with("Rust edition:"))
            .ok_or("select not rendered")?;
        let point = LogicalPoint::new(select.x + 4.0, select.baseline_y - 8.0);
        manager.on_pointer_down(point, 0, &f.hits, &mut root, &f.boxes);
        assert_ne!(
            manager.on_pointer_up(point, 0, &f.hits, &mut root, &f.boxes),
            EventResponse::Ignored
        );
    }
    Ok(())
}

/// Portuguese library default texts that must not appear with the en-US locale.
const PT_BR_ONLY_TOKENS: &[&str] = &[
    "Confirmar",
    "Cancelar",
    "Buscar",
    "Fechar",
    "Voltar ao topo",
    "Próxima",
    "Anterior",
    "Página",
    "Carregando",
    "Sugestões",
    "Linha do tempo",
];

/// Collects the accessible names and values of the whole tree.
fn collect_a11y(widget: &dyn Widget, boxes: &LayoutBoxes, out: &mut Vec<String>) {
    if let Some(rect) = boxes.get(&widget.id()) {
        if let Some(node) = widget.accessibility_node(*rect) {
            out.extend(node.label);
            out.extend(node.value);
            out.extend(node.description);
        }
    }
    for child in widget.children() {
        collect_a11y(child.as_ref(), boxes, out);
    }
}

#[test]
fn en_us_gallery_pages_show_no_pt_br_default_texts() -> Result<(), String> {
    let mut theme = ThemeManager::default();
    theme.set_locale_tag("en-US");
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    let catalog = get_catalog();
    pages.extend(catalog.iter().map(|i| i.id));
    let mut offenders = Vec::new();
    for page in pages {
        let (_, _, mut root) = app_at(page)?;
        let f = frame_with_theme(&mut root, W, H, &theme);
        let mut texts: Vec<String> = f.text.iter().map(|t| t.text.to_string()).collect();
        collect_a11y(root.as_ref(), &f.boxes, &mut texts);
        for text in &texts {
            for token in PT_BR_ONLY_TOKENS {
                if text.contains(token) {
                    offenders.push(format!("{page}: {token:?} in {text:?}"));
                }
            }
        }
    }
    offenders.sort();
    offenders.dedup();
    assert!(
        offenders.is_empty(),
        "textos pt-BR em en-US:\n{}",
        offenders.join("\n")
    );
    Ok(())
}

#[test]
fn platforms_page_counts_match_the_catalog_and_the_filter_is_kept() -> Result<(), String> {
    use iron_engine_ui::catalog::{count, Platform};
    let (nav, _, mut root) = app_at("platforms")?;
    let f = frame(&mut root, W, H);
    let counts = format!(
        "Desktop {} · Mobile {} · Ambos {}",
        count(Platform::Desktop),
        count(Platform::Mobile),
        count(Platform::Both)
    );
    assert!(f.has_text(&counts), "counts line: {counts}");
    assert_eq!(nav.platform.try_get(), Some(0));
    click(&mut root, &f, "Mobile")?;
    frame(&mut root, W, H);
    assert_eq!(nav.platform.try_get(), Some(2));
    let f = frame(&mut root, W, H);
    assert!(f.has_text(&counts), "counts stay after the filter changes");
    Ok(())
}

/// The theme editor page is in the catalog, builds and shows its controls,
/// its preview and its export (Rust by default).
#[test]
fn theme_editor_page_shows_controls_preview_and_export() -> Result<(), String> {
    let (_, _, mut root) = app_at("theme-editor")?;
    let f = frame(&mut root, W, H);
    assert!(f.has_text("Theme editor"), "page title");
    assert!(f.has_text("Apply to the gallery"), "apply button");
    assert!(
        f.has_text("Pick the seed, the variant, the contrast and the mode. The preview and the code change as you edit."),
        "intro line of the page"
    );
    assert!(f.finite());
    Ok(())
}

/// A saved theme becomes the settings of the gallery (dark mode and preset).
#[test]
fn saved_theme_sets_dark_mode_and_preset() -> Result<(), String> {
    let app = GalleryApp::new()
        .with_saved_theme(Some(true), Some("ocean"))
        .with_initial_page("theme-editor")?;
    let index = iron_engine_ui::design::presets::ThemePreset::all()
        .iter()
        .position(|p| p.id == "ocean")
        .ok_or("preset ocean")?;
    assert_eq!(app.nav.prefs.dark.try_get(), Some(true));
    assert_eq!(app.nav.prefs.preset.try_get(), Some(index + 1));
    Ok(())
}

/// Signal-4: a demo page is built inside its own `Owner`, so dropping the owner
/// (what the gallery does when the page changes) frees the page's nodes. Each
/// rebuild of the same page must return the live graph to the same size.
#[test]
fn page_owner_frees_the_demo_graph_on_every_rebuild() -> Result<(), String> {
    use iron_engine_ui::core::graph::live_node_count;
    let mut counts = Vec::new();
    for _ in 0..3 {
        let before = live_node_count();
        let owner = Owner::new();
        let demo = owner.run(|| build_demo("modal"));
        let built = live_node_count();
        drop(demo);
        drop(owner);
        counts.push((built > before, live_node_count() == before));
    }
    assert!(
        counts.iter().all(|(built, _)| *built),
        "the demo creates no nodes"
    );
    assert!(
        counts.iter().all(|(_, freed)| *freed),
        "owner drop left nodes: {counts:?}"
    );
    Ok(())
}

/// Rebuilding the gallery (chrome and page) many times keeps the
/// reactive graph bounded: each rebuild frees what the previous one created.
/// The router keeps up to `KEEP_HIDDEN` hidden pages alive with
/// their demos, so the count settles once that budget is full.
#[test]
fn repeated_rebuilds_do_not_grow_the_reactive_graph() {
    use iron_engine_ui::core::graph::live_node_count;
    let mut app = GalleryApp::new()
        .with_initial_page("buttons")
        .unwrap_or_default();
    let pages = ["inputs", "buttons"];
    for _ in 0..KEEP_HIDDEN {
        for page in pages {
            app.nav.select(page);
            app.rebuild();
        }
    }
    let settled = live_node_count();
    for _ in 0..5 {
        for page in pages {
            app.nav.select(page);
            app.rebuild();
        }
    }
    assert_eq!(live_node_count(), settled, "rebuilds leaked graph nodes");
}

/// Hot reload with state on the gallery's inputs page: values and the page
/// scroll are saved, changed and restored; focus comes back by its position
/// in the focus order; a restart (the snapshot goes through its text form and
/// the page is built after a pending restore) gets the saved values back.
#[test]
#[cfg_attr(
    not(debug_assertions),
    ignore = "the hot-reload state slots exist only with debug assertions (`hot_state::SLOTS_ENABLED`)"
)]
fn gallery_inputs_state_round_trips_through_dev_snapshot() -> Result<(), String> {
    use iron_engine_ui::core::interaction::request_focus_path;
    use iron_engine_ui::dev::{capture_state, restore_state, StateSnapshot};
    const PAGE: &str = "inputs";
    const SITE: &str = "gallery/inputs/site";
    const QUANTITY: &str = "gallery/inputs/quantity";
    const COMMENT: &str = "gallery/inputs/comment";
    const SCROLL: &str = "@scroll/gallery/inputs/scroll";

    // The page, laid out. The scroll state is the one the viewport renders.
    let mut app = GalleryApp::new().with_initial_page(PAGE)?;
    let scroll = app.page_scroll_state(PAGE);
    let mut root: Box<dyn Widget> = Box::new(app);
    let f = frame(&mut root, W, H);
    assert!(f.finite());

    // Values: the live named signals take a snapshot like a restore does.
    let mut values = StateSnapshot::default();
    values.insert(SITE.into(), "exemplo.dev".into());
    values.insert(QUANTITY.into(), "7.5".into());
    values.insert(COMMENT.into(), "linha 1\nlinha 2 ção".into());
    let report = restore_state(&values);
    assert!(report.mismatched.is_empty(), "{report:?}");
    assert_eq!(report.restored, 3, "{report:?}");
    scroll.store(0.0, 120.0);

    // Focus: the second focus target of the page.
    let order = InteractionManager::focus_order(&f.hits);
    let target = *order.get(1).ok_or("fewer than two focus targets")?;
    let mut mgr = InteractionManager::new();
    mgr.focused_widget = Some(target);
    let focus_index = mgr.focus_path(&f.hits).ok_or("focus not in the order")?;
    assert_eq!(focus_index, 1);

    let snap = capture_state();
    assert_eq!(snap.get(SITE), Some("exemplo.dev"));
    assert_eq!(snap.get(QUANTITY), Some("7.5"));
    assert_eq!(snap.get(SCROLL), Some("0,120"));

    // Change everything, then restore the saved snapshot.
    let mut changed = StateSnapshot::default();
    changed.insert(SITE.into(), "outro".into());
    changed.insert(QUANTITY.into(), "1".into());
    changed.insert(COMMENT.into(), String::new());
    restore_state(&changed);
    scroll.store(0.0, 0.0);
    assert_eq!(capture_state().get(SITE), Some("outro"));
    let report = restore_state(&snap);
    assert!(report.mismatched.is_empty(), "{report:?}");
    let back = capture_state();
    assert_eq!(back.get(SITE), Some("exemplo.dev"));
    assert_eq!(back.get(QUANTITY), Some("7.5"));
    assert_eq!(back.get(COMMENT), Some("linha 1\nlinha 2 ção"));
    assert_eq!((scroll.offset_x(), scroll.offset()), (0.0, 120.0));

    // Focus by position: lay out again, ask for the saved index, reconcile
    // with a fresh manager (as a restarted host would have).
    let f = frame(&mut root, W, H);
    request_focus_path(focus_index);
    let mut fresh = InteractionManager::new();
    let _ = fresh.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(fresh.focus_path(&f.hits), Some(focus_index));

    // Restart: the old page and its scroll state are gone, the snapshot
    // comes back from its text form, and the next build takes the values.
    let text = snap.to_text();
    drop(root);
    drop(scroll);
    let _ = capture_state(); // prunes the dead scroll slot, as a new process starts clean
    let parsed = StateSnapshot::from_text(&text).ok_or("snapshot text does not parse")?;
    let pending = restore_state(&parsed);
    assert!(pending.pending > 0, "no page yet, values wait: {pending:?}");

    let mut root: Box<dyn Widget> = Box::new(GalleryApp::new().with_initial_page(PAGE)?);
    let _ = frame(&mut root, W, H);
    let back = capture_state();
    assert_eq!(back.get(SITE), Some("exemplo.dev"));
    assert_eq!(back.get(QUANTITY), Some("7.5"));
    assert_eq!(back.get(COMMENT), Some("linha 1\nlinha 2 ção"));
    assert_eq!(back.get(SCROLL), Some("0,120"));
    Ok(())
}

/// Native pages (WebView) hide while the overlay layer has content. With
/// nothing open, the gallery chrome must leave that layer empty, or the
/// page would never show.
#[test]
fn closed_gallery_leaves_the_overlay_layer_empty_for_native_pages() -> Result<(), String> {
    use iron_engine_ui::window::WinitApp;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};
    for page in ["webview", "home", "buttons"] {
        let seen = Rc::new(Cell::new(None));
        let observed = seen.clone();
        let mut host = WinitApp::new("gallery overlay", 1280, 800)
            .with_root(GalleryApp::new().with_initial_page(page)?)
            .with_frame_observer(Box::new(move |info| observed.set(Some(info.overlay_open))));
        let mut now = Instant::now();
        for _ in 0..40 {
            assert!(host.build_main_scene(1280, 800));
            now += Duration::from_millis(16);
            host.step_frame_with_now(now);
        }
        assert!(host.build_main_scene(1280, 800));
        assert_eq!(seen.get(), Some(false), "{page}: nothing is open");
    }
    Ok(())
}

/// Found on macOS: the settings popover opened over the WebView
/// page and the native page stayed on top of it.
#[test]
fn settings_popover_over_the_webview_page_hides_native_pages() -> Result<(), String> {
    use iron_engine_ui::window::WinitApp;
    use std::cell::Cell;
    use std::rc::Rc;
    let gallery = GalleryApp::new().with_initial_page("webview")?;
    let settings = gallery
        .ids
        .get("appbar:settings")
        .copied()
        .ok_or("appbar:settings")?;
    let seen = Rc::new(Cell::new(None));
    let observed = seen.clone();
    let mut host = WinitApp::new("gallery overlay", 1280, 800)
        .with_root(gallery)
        .with_frame_observer(Box::new(move |info| observed.set(Some(info.overlay_open))));
    assert!(host.build_main_scene(1280, 800));
    assert_eq!(seen.get(), Some(false), "closed: the page shows");
    let rect = host.widget_rect(settings).ok_or("settings rect")?;
    host.pointer_moved(LogicalPoint::new(
        rect.x + rect.width / 2.0,
        rect.y + rect.height / 2.0,
    ));
    host.pointer_button(true, 0);
    host.pointer_button(false, 0);
    host.drain_pending_tasks();
    for _ in 0..3 {
        assert!(host.build_main_scene(1280, 800));
    }
    assert_eq!(seen.get(), Some(true), "settings open: the page hides");
    Ok(())
}

fn find_all<'a, T: 'static>(widget: &'a dyn Widget, out: &mut Vec<&'a T>) {
    if let Some(found) = widget.as_any().downcast_ref::<T>() {
        out.push(found);
    }
    for child in widget.children() {
        find_all(child.as_ref(), out);
    }
}

/// Reproduced headless: the gallery's motion-preview
/// switch makes the Bézier editor animate under a real host.
#[test]
fn bezier_preview_switch_animates_the_editor_under_a_host() -> Result<(), String> {
    use iron_engine_ui::prelude::*;
    use iron_engine_ui::widgets::Md3BezierEditor;
    use iron_engine_ui::window::WinitApp;
    use std::time::{Duration, Instant};
    let gallery = GalleryApp::new().with_initial_page("specialized_inputs")?;
    let mut host = WinitApp::new("gallery preview", 1280, 4000).with_root(gallery);
    host.set_reduced_motion(false);
    let mut now = Instant::now();
    let mut frame = |host: &mut WinitApp| {
        now += Duration::from_millis(16);
        let animating = host.step_frame_with_now(now).1;
        assert!(host.build_main_scene(1280, 4000));
        animating
    };
    for _ in 0..8 {
        frame(&mut host);
    }
    let root = host.root_widget_mut().ok_or("root")?;
    let mut editors = Vec::new();
    find_all::<Md3BezierEditor>(root.as_ref(), &mut editors);
    let editor_id = editors.first().ok_or("editor")?.id();
    let mut switches = Vec::new();
    find_all::<Md3Switch>(root.as_ref(), &mut switches);
    let switch_ids: Vec<WidgetId> = switches.iter().map(|s| s.id()).collect();
    let editor_rect = host.widget_rect(editor_id).ok_or("editor rect")?;
    // The preview switch is the last one above the editor.
    let switch = switch_ids
        .iter()
        .filter_map(|id| host.widget_rect(*id).map(|r| (*id, r)))
        .filter(|(_, r)| r.y < editor_rect.y)
        .max_by(|a, b| a.1.y.total_cmp(&b.1.y))
        .ok_or("switch")?
        .1;
    host.pointer_moved(LogicalPoint::new(switch.x + 10.0, switch.y + 10.0));
    host.pointer_button(true, 0);
    host.pointer_button(false, 0);
    host.drain_pending_tasks();
    let animating: Vec<bool> = (0..12).map(|_| frame(&mut host)).collect();
    let root = host.root_widget_mut().ok_or("root")?;
    let editor = find_typed::<Md3BezierEditor>(root.as_ref(), editor_id).ok_or("editor")?;
    let point = editor.preview_point();
    assert!(
        animating.iter().filter(|a| **a).count() >= 8 && point.is_some(),
        "preview on: {animating:?} point {point:?} previewing {}",
        editor.is_previewing()
    );
    Ok(())
}

/// Responsive shell (MD3 window classes): a phone gets the navigation bar at
/// the bottom and no rail; a medium window the rail; every page fits the
/// width, with nothing reachable only past the screen edge (content that
/// scrolls sideways is cut by its own scroller, not by the screen).
#[test]
fn every_page_fits_phone_and_tablet_widths() -> Result<(), String> {
    let catalog = get_catalog();
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    pages.extend(catalog.iter().map(|i| i.id));
    for page in pages {
        for (w, phone) in [(360.0, true), (700.0, false)] {
            let (_, _, mut root) = app_at(page)?;
            let f = frame(&mut root, w, 760.0);
            let shown = |key: &str| {
                ids_of(root.as_ref())
                    .get(key)
                    .is_some_and(|id| contains_id(root.as_ref(), *id))
            };
            assert_eq!(shown("navbar"), phone, "{page} at {w}: bottom bar");
            assert_eq!(shown("rail"), !phone, "{page} at {w}: rail");
            assert!(f.finite(), "{page} at {w}");
            let over: Vec<String> = f
                .hits
                .iter()
                .filter(|h| {
                    let clip_right = h.clip.x + h.clip.width;
                    h.rect.x + h.rect.width > w + 1.0
                        && h.clip.x < w
                        && clip_right > h.clip.x
                        && clip_right >= w - 1.0
                })
                .map(|h| format!("{:?} at {:.0}+{:.0}", h.id, h.rect.x, h.rect.width))
                .collect();
            assert!(over.is_empty(), "{page} at {w}: past the edge {over:?}");
        }
    }
    Ok(())
}

/// No text is taller than the box around it, at any width: a box measured in
/// another width than the one it gets has the height of fewer lines, and
/// what is below cuts or covers the rest.
#[test]
fn no_page_cuts_its_text() -> Result<(), String> {
    fn walk(widget: &dyn Widget, boxes: &LayoutBoxes, out: &mut Vec<String>) {
        let own = boxes.get(&widget.id());
        for child in widget.children() {
            let child = child.as_ref();
            if let (Some(own), Some(r)) = (own, boxes.get(&child.id())) {
                let past = (r.y + r.height) - (own.y + own.height);
                if past > 1.0
                    && own.height > 0.0
                    && widget.scroll_marks().is_none()
                    && child.widget_type_name().ends_with("Md3Text")
                {
                    out.push(format!(
                        "{} in {} ({:?}): {past:.0} dp",
                        child.widget_type_name(),
                        widget.widget_type_name(),
                        widget.id().origin()
                    ));
                }
            }
            walk(child, boxes, out);
        }
    }
    let mut cut = Vec::new();
    for page in std::iter::once(HOME_PAGE).chain(get_catalog().iter().map(|i| i.id)) {
        for width in [360.0, 411.0, 480.0, 605.0, 800.0, 1280.0] {
            let (_, _, mut root) = app_at(page)?;
            let f = frame(&mut root, width, 800.0);
            let mut found = Vec::new();
            walk(root.as_ref(), &f.boxes, &mut found);
            cut.extend(found.into_iter().map(|t| format!("{page} at {width}: {t}")));
        }
    }
    assert!(cut.is_empty(), "{}\n{}", cut.len(), cut.join("\n"));
    Ok(())
}

/// On a phone the page list replaces the page (list-detail, one pane):
/// choosing a page closes it and shows the page; the demo keeps its state.
#[test]
fn phone_list_replaces_the_page_and_choosing_one_shows_it() -> Result<(), String> {
    let (nav, _, mut root) = app_at("buttons")?;
    let f = frame(&mut root, 360.0, 760.0);
    assert!(f.has_text("Buttons and FAB"));
    assert!(!f.has_text("Filter pages"));
    let ids = ids_of(root.as_ref());
    click_id(&mut root, &f, &ids, "appbar:menu")?;
    let f = frame(&mut root, 360.0, 760.0);
    assert!(f.has_text("Filter pages"), "the list is shown");
    let ids = ids_of(root.as_ref());
    let viewport = ids.get("viewport").copied().ok_or("viewport id")?;
    assert!(
        !contains_id(root.as_ref(), viewport),
        "the page waits off screen"
    );
    click(&mut root, &f, "Icon and toggle buttons")?;
    let f = frame(&mut root, 360.0, 760.0);
    assert_eq!(nav.snapshot().page(), Some("icon_buttons"));
    assert!(!f.has_text("Filter pages"));
    assert!(f.has_text("Icon and toggle buttons"));
    Ok(())
}

#[test]
fn buttons_page_shows_variants_side_by_side() -> Result<(), String> {
    let (_, _, mut root) = app_at("buttons")?;
    let f = frame(&mut root, W, H);
    let lines: Vec<f32> = [
        "Filled",
        "Elevated",
        "Tonal",
        "Outlined",
        "Text",
        "With icon",
    ]
    .iter()
    .map(|t| f.baseline(t).ok_or(format!("no {t}")))
    .collect::<Result<_, _>>()?;
    assert!(
        lines.iter().all(|y| (y - lines[0]).abs() < 1.0),
        "variants and states share one row: {lines:?}"
    );
    Ok(())
}

/// Every demo mounts inside a failure boundary, and a lease the demo took
/// with the guardian is released when its page goes away.
/// A page hidden by the router (another section shown) stays alive
/// with its demo and keeps its leases; going back past it removes it.
#[test]
fn demos_mount_in_a_failure_boundary_and_leave_releases_their_leases() -> Result<(), String> {
    use iron_engine_ui::guardian::{hold, OwnerId};
    use std::cell::Cell;
    use std::rc::Rc;
    let app = GalleryApp::new().with_initial_page("buttons")?;
    let driver = app.probe_driver();
    let nav = app.nav;
    let mut root: Box<dyn Widget> = Box::new(app);
    frame(&mut root, W, H);
    driver.navigate("inputs");
    frame(&mut root, W, H);
    let (page, demo) = shown_demo(root.as_ref()).ok_or("no demo mounted")?;
    assert_eq!(page, "inputs");
    find_typed::<Md3FailureBoundary>(root.as_ref(), demo).ok_or("demo not in a boundary")?;
    let released = Rc::new(Cell::new(false));
    let flag = released.clone();
    let _lease = hold(OwnerId(demo.0), "teste", move || flag.set(true));
    driver.navigate("springs");
    frame(&mut root, W, H);
    assert!(!released.get(), "a hidden page keeps its demo and leases");
    assert!(nav.go_back());
    frame(&mut root, W, H);
    assert!(nav.go_back());
    frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("buttons"));
    assert!(released.get(), "leaving the page releases its leases");
    Ok(())
}

/// Back and forward return to the page and to the tab it showed.
#[test]
fn history_walks_back_and_forward_with_the_tab() -> Result<(), String> {
    let (nav, _, mut root) = app_at("inputs")?;
    assert!(!nav.go_back(), "the first page has no history");
    nav.set_tab(PageTab::Code);
    frame(&mut root, W, H);
    nav.select("menus");
    frame(&mut root, W, H);
    assert_eq!(
        Some(nav.snapshot().tab()),
        Some(PageTab::Code),
        "the tab is kept"
    );
    assert!(nav.go_back());
    frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("inputs"));
    assert!(nav.go_forward());
    frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("menus"));
    Ok(())
}

/// The category of the breadcrumb opens the drawer on that category.
#[test]
fn breadcrumb_category_opens_only_that_category() -> Result<(), String> {
    let (nav, _, mut root) = app_at("inputs")?;
    nav.drawer.set(Some(false));
    let f = frame(&mut root, W, H);
    assert!(!f.has_text("Filter pages"));
    click_nth(&mut root, &f, "Text input", 0)?;
    let f = frame(&mut root, W, H);
    assert!(f.has_text("Filter pages"), "the drawer is open");
    let open = nav.expanded[0].try_get().ok_or("expanded")?;
    assert_eq!(open.iter().filter(|o| **o).count(), 1);
    Ok(())
}

/// Copying says it happened, in both outcomes.
#[test]
fn copying_code_confirms_on_screen() -> Result<(), String> {
    let (nav, _, mut root) = app_at("buttons")?;
    nav.set_tab(PageTab::Code);
    frame(&mut root, W, H);
    let f = frame(&mut root, W, H);
    click(&mut root, &f, "Copy code")?;
    let mut f = frame(&mut root, W, H);
    for _ in 0..20 {
        root.tick(1.0 / 60.0);
        f = frame(&mut root, W, H);
    }
    let shown = f
        .text
        .iter()
        .find(|t| t.text == "Code copied" || t.text == "Could not copy")
        .ok_or("no confirmation on screen")?;
    assert!(
        shown.baseline_y < H,
        "the confirmation is inside the window"
    );
    assert!(f.has_text("Code copied") || f.has_text("Could not copy"));
    Ok(())
}

/// The palette finds a page by the singular of its title.
#[test]
fn search_terms_reach_the_singular_and_english() -> Result<(), String> {
    let item = get_catalog()
        .into_iter()
        .find(|i| i.id == "buttons")
        .ok_or("buttons")?;
    let terms = search_terms(&item);
    assert!(terms.iter().any(|t| t == "botao"), "{terms:?}");
    assert!(terms.iter().any(|t| t == "button"), "{terms:?}");
    Ok(())
}

/// No decorative chip waits for a press in the page header.
#[test]
fn page_header_states_facts_without_chips() -> Result<(), String> {
    let (_, _, mut root) = app_at("inputs")?;
    let f = frame(&mut root, W, H);
    assert!(f.text.iter().any(|t| t.text.contains("Desktop and web")));
    assert!(!f.has_text("Keyboard · APG") && !f.has_text("Accessible"));
    Ok(())
}

/// First transform found depth-first (the shell's entry wraps the page).
fn first_transform(widget: &dyn Widget) -> Option<&iron_engine_ui::prelude::Md3Transform> {
    if let Some(found) = widget
        .as_any()
        .downcast_ref::<iron_engine_ui::prelude::Md3Transform>()
    {
        return Some(found);
    }
    widget
        .children()
        .iter()
        .find_map(|c| first_transform(c.as_ref()))
}

/// A new page enters with motion, settles opaque and then costs nothing.
#[test]
fn a_new_page_enters_with_motion_and_settles() -> Result<(), String> {
    let (nav, _, mut root) = app_at("buttons")?;
    root.downcast_mut::<GalleryApp>().ok_or("app")?.entry_motion = true;
    nav.drawer.set(Some(true));
    frame(&mut root, W, H);
    for _ in 0..30 {
        root.tick(1.0 / 60.0);
    }
    nav.select("menus");
    frame(&mut root, W, H);
    let entering = first_transform(root.as_ref()).ok_or("the page has no entry motion")?;
    assert!(entering.opacity < 0.5, "starts faded: {}", entering.opacity);
    for _ in 0..180 {
        root.tick(1.0 / 60.0);
        frame(&mut root, W, H);
    }
    let settled = first_transform(root.as_ref()).ok_or("transform")?;
    assert!((settled.opacity - 1.0).abs() < 1e-3, "{}", settled.opacity);
    assert!(!root.tick(1.0 / 60.0), "no work once it settled");
    Ok(())
}

/// Changing the tab animates the panel, not the page header.
#[test]
fn a_new_tab_enters_with_motion() -> Result<(), String> {
    let (nav, _, mut root) = app_at("menus")?;
    root.downcast_mut::<GalleryApp>().ok_or("app")?.entry_motion = true;
    frame(&mut root, W, H);
    nav.set_tab(PageTab::Code);
    frame(&mut root, W, H);
    let entering = first_transform(root.as_ref()).ok_or("the tab has no entry motion")?;
    assert!(entering.opacity < 0.5, "{}", entering.opacity);
    Ok(())
}

/// System Back: committing walks the history; a cancelled gesture does not.
#[test]
fn system_back_commit_goes_back_and_cancel_stays() -> Result<(), String> {
    let (nav, _, mut root) = app_at("inputs")?;
    frame(&mut root, W, H);
    nav.select("menus");
    frame(&mut root, W, H);
    assert!(
        root.predictive_back(Some(0.4)),
        "the gesture previews a page"
    );
    root.predictive_back(None);
    frame(&mut root, W, H);
    assert_eq!(
        nav.snapshot().page(),
        Some("menus"),
        "cancel keeps the page"
    );
    assert!(root.dismiss_active_modal(), "commit is taken");
    frame(&mut root, W, H);
    assert_eq!(nav.snapshot().page(), Some("inputs"), "commit goes back");
    Ok(())
}

/// The route is the URL (the page tab in the query); the MCP hooks
/// read it and open links, old ids (`home`, `menus`) included.
#[test]
fn the_router_owns_the_url_and_old_ids_still_open() -> Result<(), String> {
    let (nav, _, mut root) = app_at("inputs")?;
    frame(&mut root, W, H);
    nav.set_tab(PageTab::Code);
    frame(&mut root, W, H);
    let hooks = root.downcast_ref::<GalleryApp>().ok_or("app")?.mcp_hooks();
    let current = hooks.current_page.clone().ok_or("current_page")?;
    let navigate = hooks.navigate.clone().ok_or("navigate")?;
    assert_eq!(current(), "/inputs?tab=code");
    assert!(navigate("home"));
    frame(&mut root, W, H);
    assert_eq!(current(), "/");
    assert!(navigate("menus"));
    let f = frame(&mut root, W, H);
    assert_eq!(current(), "/menus");
    assert!(f.has_text("Open menu"));
    assert!(navigate("/springs?tab=code"));
    frame(&mut root, W, H);
    assert_eq!(nav.snapshot().tab(), PageTab::Code);
    assert!(!navigate("nao-existe"));
    assert!(hooks.pages.iter().any(|(url, _)| url == "/inputs"));
    assert!(hooks.commands.is_some());
    Ok(())
}

/// A section keeps its page alive while another one shows: coming
/// back finds the same demo, not a new one.
#[test]
fn a_hidden_section_keeps_its_page_and_demo() -> Result<(), String> {
    let (nav, _, mut root) = app_at("inputs")?;
    frame(&mut root, W, H);
    let before = shown_demo(root.as_ref()).ok_or("demo")?;
    nav.open_section(GallerySection::Animations);
    frame(&mut root, W, H);
    assert_eq!(
        shown_demo(root.as_ref()).map(|(page, _)| page),
        Some("springs")
    );
    nav.open_section(GallerySection::Components);
    frame(&mut root, W, H);
    assert_eq!(shown_demo(root.as_ref()), Some(before));
    Ok(())
}

/// "Open this page in a new window" opens the gallery on the same
/// route in a window of its own, with its own router and history: going
/// elsewhere there leaves the main window where it was.
#[test]
fn the_page_window_has_its_own_router_and_history() -> Result<(), String> {
    use iron_engine_ui::core::conductor::HeadlessHost;
    let mut host = HeadlessHost::new();
    let app = GalleryApp::new()
        .with_metrics_controls(host.handle())
        .with_initial_page("inputs")?;
    let (nav, registry) = (app.nav, app.registry.clone());
    let mut root: Box<dyn Widget> = Box::new(app);
    frame(&mut root, W, H);
    nav.set_tab(PageTab::Code);
    frame(&mut root, W, H);
    assert!(registry.run("page.window"));
    assert!(host.opened_windows().is_empty(), "on the host's next turn");
    let _ = host.drain();
    let window = host.opened_windows().first().ok_or("no window")?;
    let window = window.downcast_ref::<GalleryApp>().ok_or("not a gallery")?;
    let main = nav.router().ok_or("router")?;
    assert_eq!(
        window.router().current_url().as_deref(),
        Some("/inputs?tab=code")
    );
    assert!(
        !window.router().can_history_back(),
        "its history starts there"
    );
    assert_eq!(main.windows(), 2);

    // Going elsewhere in the new window leaves the main one alone.
    let other = window.router();
    other.navigate(crate::routes::GalleryRoute::page(
        PageId::find("menus").ok_or("menus")?,
        PageTab::Example,
    ));
    assert_eq!(other.current_url().as_deref(), Some("/menus"));
    assert!(other.can_history_back());
    frame(&mut root, W, H);
    assert_eq!(main.current_url().as_deref(), Some("/inputs?tab=code"));
    assert!(
        main.can_history_back(),
        "the main window kept its own history"
    );
    main.history_back();
    assert_eq!(main.current_url().as_deref(), Some("/inputs"));
    assert_eq!(other.current_url().as_deref(), Some("/menus"));
    Ok(())
}

/// The navigation comes back on a launch without a destination; a
/// launch that names one (`--page=`, a link) wins over it.
#[test]
fn saved_navigation_is_restored_only_without_a_destination() -> Result<(), String> {
    use iron_engine_ui::core::saved_state::{self, MemoryStore, SaveMode, SaveOutcome};
    use std::sync::Arc;
    let store = MemoryStore::default();
    let run = |page: Option<&'static str>, store: MemoryStore, act: bool| {
        std::thread::spawn(move || -> Result<(String, usize), String> {
            let mut app = GalleryApp::new();
            if let Some(page) = page {
                app = app.with_initial_page(page)?;
            }
            let app = app.with_saved_navigation(page.is_some());
            let nav = app.nav;
            let mut root: Box<dyn Widget> = Box::new(app);
            saved_state::open(Some(Arc::new(store)));
            frame(&mut root, W, H);
            if act {
                nav.open_section(GallerySection::Animations);
                frame(&mut root, W, H);
                nav.select("curves");
                frame(&mut root, W, H);
                nav.set_tab(PageTab::Code);
                frame(&mut root, W, H);
            }
            let router = nav.router().ok_or("router")?;
            let url = router.current_url().unwrap_or_default();
            let back = router
                .read(|nav| nav.state().active_stack().map(|s| s.entries().len()))
                .flatten()
                .unwrap_or(0);
            if let SaveOutcome::Failed(error) = saved_state::save(SaveMode::Blocking) {
                return Err(error);
            }
            Ok((url, back))
        })
        .join()
        .map_err(|_| "thread".to_owned())?
    };
    let (url, _) = run(None, store.clone(), true)?;
    assert_eq!(url, "/curves?tab=code");
    // A launch without a destination finds it, with the section's stack
    // (springs under curves; the timeline starts anew).
    let (url, stack) = run(None, store.clone(), false)?;
    assert_eq!(url, "/curves?tab=code");
    assert_eq!(stack, 2);
    // `--page=menus` wins; its navigation is what is kept from then on.
    let (url, _) = run(Some("menus"), store.clone(), false)?;
    assert_eq!(url, "/menus");
    let (url, _) = run(None, store, false)?;
    assert_eq!(url, "/menus");
    Ok(())
}

/// On the web the router owns the address. An old `?page=` link
/// opens its page and the address becomes the router's (rewritten, not
/// pushed, page parameters kept); the breadcrumb links are real links,
/// with the address of their route, and Ctrl+click opens a new tab.
#[test]
fn the_browser_address_is_the_router_s_and_breadcrumb_links_open_new_tabs() -> Result<(), String> {
    use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree};
    use iron_engine_ui::platform::{BrowserHistory, MemoryBrowserHistory};
    let history = MemoryBrowserHistory::new("/?page=inputs&mcp=1");
    let app = GalleryApp::new().with_browser_history(
        std::rc::Rc::new(history.clone()),
        routes::browser_routing(&history.location(), None),
    );
    let nav = app.nav;
    let mut root: Box<dyn Widget> = Box::new(app);
    let f = frame(&mut root, W, H);
    assert_eq!(history.location(), "/inputs?mcp=1");
    assert_eq!(history.len(), 1);
    assert_eq!(history.title(), "Text fields · Iron Gallery");
    nav.set_tab(PageTab::Code);
    frame(&mut root, W, H);
    assert_eq!(history.location(), "/inputs?tab=code&mcp=1");
    history.back();
    let f2 = frame(&mut root, W, H);
    assert_eq!(
        nav.snapshot().tab(),
        PageTab::Example,
        "Back restores the tab"
    );
    let _ = f;
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &f2.boxes);
    let link = |label: &str| {
        tree.nodes
            .values()
            .find(|n| n.role == AccessibilityRole::Link && n.label.as_deref() == Some(label))
            .cloned()
    };
    let home = link("Home").ok_or("Home link")?;
    assert_eq!(home.link_url.as_deref(), Some("/?mcp=1"));
    assert_eq!(
        link("Components").and_then(|n| n.link_url).as_deref(),
        Some("/inputs?mcp=1")
    );
    let (x, y) = (
        home.bounds.x + home.bounds.width * 0.5,
        home.bounds.y + home.bounds.height * 0.5,
    );
    let hit = InteractionManager::hit_test(&f2.hits, LogicalPoint::new(x, y)).ok_or("hit")?;
    let (id, rect) = (hit.id, hit.rect);
    root.dispatch_event_to_target(id, &DomEvent::pointer_down(x, y, 0), rect);
    root.dispatch_event_to_target(id, &DomEvent::pointer_up(x, y, 0), rect);
    root.dispatch_event_to_target(
        id,
        &DomEvent::click(x, y).with_modifiers(true, false, false),
        rect,
    );
    frame(&mut root, W, H);
    assert_eq!(history.opened_tabs(), vec!["/?mcp=1".to_owned()]);
    assert_eq!(history.location(), "/inputs?mcp=1", "this tab stays");
    Ok(())
}

/// What one frame draws, as comparable text, with culling on or off.
struct Drawn {
    primitives: Vec<(String, bool)>,
    text: Vec<(String, bool)>,
    boxes: LayoutBoxes,
}

/// Renders `root` once. Each command is paired with whether it is inside the
/// window by a margin that covers a shadow (64 pt) and the clip it draws with.
fn drawn(
    root: &mut Box<dyn Widget>,
    width: f32,
    height: f32,
    culling: bool,
    cache: Option<&mut iron_engine_ui::core::paint_cache::PaintCache>,
) -> Drawn {
    iron_engine_ui::core::widget::set_paint_culling(culling);
    let (mut primitives, mut text, mut overlays, mut overlay_text) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut hits, mut boxes) = (Vec::new(), LayoutBoxes::default());
    let mut output = RenderOutput::new(
        &mut primitives,
        &mut text,
        &mut overlays,
        &mut overlay_text,
        &mut hits,
        &mut boxes,
    );
    if let Some(cache) = cache {
        output.paint_cache = Some(cache);
        output.ordered_effects_only = true;
    }
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(width, height),
        &ThemeManager::default(),
        width,
        height,
        &mut output,
    );
    iron_engine_ui::core::widget::set_paint_culling(true);
    let view = LayoutRect::new(0.0, 0.0, width, height);
    let inside = |bounds: [f32; 4], clip: [f32; 4], margin: f32| {
        let grown = LayoutRect::new(
            bounds[0] - margin,
            bounds[1] - margin,
            bounds[2] + 2.0 * margin,
            bounds[3] + 2.0 * margin,
        );
        let clip = LayoutRect::new(clip[0], clip[1], clip[2], clip[3]);
        !grown.intersect(clip).intersect(view).is_empty()
    };
    let mut out = Drawn {
        primitives: Vec::new(),
        text: Vec::new(),
        boxes,
    };
    for p in primitives.iter().chain(overlays.iter()) {
        // As far as the shaders draw around the bounds, and a pixel of edge.
        let margin = p.shadow_margin() + 1.0;
        out.primitives
            .push((format!("{p:?}"), inside(p.bounds, p.clip_bounds, margin)));
    }
    for t in text.iter().chain(overlay_text.iter()) {
        let clip = LayoutRect::new(
            t.clip_bounds[0],
            t.clip_bounds[1],
            t.clip_bounds[2],
            t.clip_bounds[3],
        );
        let visible = !clip.intersect(view).is_empty()
            && t.x < width
            && t.baseline_y > -32.0
            && t.baseline_y < height + 32.0;
        out.text.push((format!("{t:?}"), visible));
    }
    out
}

/// Everything the unculled frame draws inside the window, the culled one draws too.
///
/// A page can still be settling after its first frame (something measured
/// later, an image that arrives): a warm-up frame comes first, and the pages
/// whose two unculled frames differ are skipped and counted (`Ok(false)`).
fn culling_keeps_what_shows(
    label: &str,
    root: &mut Box<dyn Widget>,
    w: f32,
    h: f32,
) -> Result<bool, String> {
    drop(drawn(root, w, h, false, None));
    let full = drawn(root, w, h, false, None);
    let again = drawn(root, w, h, false, None);
    let (mut a, mut b) = (
        full.primitives
            .iter()
            .map(|p| p.0.clone())
            .collect::<Vec<_>>(),
        again
            .primitives
            .iter()
            .map(|p| p.0.clone())
            .collect::<Vec<_>>(),
    );
    a.sort();
    b.sort();
    let (mut ta, mut tb) = (
        full.text.iter().map(|p| p.0.clone()).collect::<Vec<_>>(),
        again.text.iter().map(|p| p.0.clone()).collect::<Vec<_>>(),
    );
    ta.sort();
    tb.sort();
    if a != b || ta != tb {
        return Ok(false);
    }
    let culled = drawn(root, w, h, true, None);
    if let Err(missing) = superset(label, &full, &culled) {
        // An image decoded off the UI thread can land between the
        // unculled frames and the culled one (media_r9, 1 in 16 loaded
        // runs): when an unculled frame drawn now differs, the page changed,
        // not the culling.
        let after = drawn(root, w, h, false, None);
        let mut c = after
            .primitives
            .iter()
            .map(|p| p.0.clone())
            .collect::<Vec<_>>();
        let mut tc = after.text.iter().map(|p| p.0.clone()).collect::<Vec<_>>();
        c.sort();
        tc.sort();
        if c != a || tc != ta {
            return Ok(false);
        }
        return Err(missing);
    }
    Ok(true)
}

/// The first widget (by tree position) whose box differs between two identical
/// pages, one rendered with culling and one without: a widget that learns its
/// size while it is drawn keeps the wrong one when it is never drawn.
fn first_size_difference(
    a: &dyn Widget,
    b: &dyn Widget,
    boxes_a: &LayoutBoxes,
    boxes_b: &LayoutBoxes,
    path: &mut Vec<&'static str>,
) -> Option<String> {
    path.push(a.widget_type_name());
    if let (Some(ra), Some(rb)) = (boxes_a.get(&a.id()), boxes_b.get(&b.id())) {
        if (ra.width - rb.width).abs() > 0.01 || (ra.height - rb.height).abs() > 0.01 {
            // Report the deepest widget whose box differs.
            let deeper = a
                .children()
                .iter()
                .zip(b.children().iter())
                .find_map(|(x, y)| {
                    first_size_difference(x.as_ref(), y.as_ref(), boxes_a, boxes_b, path)
                });
            return Some(deeper.unwrap_or_else(|| {
                format!(
                    "{}: {:.0} x {:.0} culled, {:.0} x {:.0} not",
                    path[path.len().saturating_sub(3)..].join(" > "),
                    ra.width,
                    ra.height,
                    rb.width,
                    rb.height
                )
            }));
        }
    }
    let found = a
        .children()
        .iter()
        .zip(b.children().iter())
        .find_map(|(x, y)| first_size_difference(x.as_ref(), y.as_ref(), boxes_a, boxes_b, path));
    path.pop();
    found
}

/// Every command of `full` inside the window is in `culled`.
fn superset(label: &str, full: &Drawn, culled: &Drawn) -> Result<(), String> {
    for (kind, full, culled) in [
        ("primitive", &full.primitives, &culled.primitives),
        ("text", &full.text, &culled.text),
    ] {
        let mut have: HashMap<&str, usize> = HashMap::new();
        for (s, _) in culled {
            *have.entry(s.as_str()).or_default() += 1;
        }
        for (s, visible) in full {
            if !visible {
                continue;
            }
            let n = have.entry(s.as_str()).or_default();
            if *n == 0 {
                return Err(format!("{label}: culling left out a visible {kind}: {s}"));
            }
            *n -= 1;
        }
    }
    Ok(())
}

/// On every page of the gallery, at two window widths and before and
/// after scrolling, culling leaves out nothing that is in the window. A page
/// that fails has a widget that draws far from its own box and must say
/// `renders_out_of_sight`.
#[test]
fn culling_leaves_out_nothing_visible_on_any_page() -> Result<(), String> {
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    pages.extend(get_catalog().iter().map(|i| i.id));
    let (mut compared, mut unstable, mut moved) = (0usize, Vec::new(), 0usize);
    for page in pages {
        for width in [700.0, 1280.0] {
            let (_, _, mut root) = app_at(page)?;
            let label = format!("{page} at {width}, top");
            if culling_keeps_what_shows(&label, &mut root, width, H)? {
                compared += 1;
            } else {
                unstable.push(label);
            }
            // Scroll the page body with the wheel, as a user would, and look again.
            for step in 1..=2 {
                let f = frame(&mut root, width, H);
                let before: Vec<f32> = f.text.iter().map(|t| t.baseline_y).collect();
                let (x, y) = (width * 0.6, H * 0.5);
                if let Some(hit) = InteractionManager::hit_test(&f.hits, LogicalPoint::new(x, y)) {
                    let (id, rect) = (hit.id, hit.rect);
                    root.dispatch_event_to_target(
                        id,
                        &DomEvent::with_coords(
                            DomEventKind::Wheel {
                                delta_x: 0.0,
                                delta_y: -700.0,
                            },
                            x,
                            y,
                        ),
                        rect,
                    );
                }
                root.tick(1.0 / 60.0);
                let after: Vec<f32> = frame(&mut root, width, H)
                    .text
                    .iter()
                    .map(|t| t.baseline_y)
                    .collect();
                if before != after {
                    moved += 1;
                }
                let label = format!("{page} at {width}, scrolled {step}");
                if culling_keeps_what_shows(&label, &mut root, width, H)? {
                    compared += 1;
                } else {
                    unstable.push(label);
                }
            }
        }
    }
    println!("{compared} frames compared, {} skipped as unstable: {unstable:?}; the wheel moved the page {moved} times", unstable.len());
    assert!(compared > 200, "the comparison is not vacuous: {compared}");
    assert!(
        moved > 60,
        "the scrolled frames are not just the top again: {moved}"
    );
    Ok(())
}

/// The same, after a click on each focusable control of each page,
/// one at a time (menus, dialogs, sheets, popovers and drawers open), with the
/// animations a few frames in and then settled.
#[test]
fn culling_leaves_out_nothing_visible_after_opening_things() -> Result<(), String> {
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    pages.extend(get_catalog().iter().map(|i| i.id));
    let (mut compared, mut clicks) = (0usize, 0usize);
    for page in pages {
        let (_, _, mut root) = app_at(page)?;
        let f = frame(&mut root, W, H);
        let view = LayoutRect::new(0.0, 0.0, W, H);
        let mut targets: Vec<(f32, f32)> = f
            .hits
            .iter()
            .filter(|h| h.is_focusable)
            .filter_map(|h| {
                let r = h.rect.intersect(h.clip).intersect(view);
                (!r.is_empty()).then_some((r.x + r.width * 0.5, r.y + r.height * 0.5))
            })
            .collect();
        targets.dedup_by(|a, b| (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0);
        targets.truncate(6);
        for (i, (x, y)) in targets.into_iter().enumerate() {
            let (_, _, mut root) = app_at(page)?;
            let f = frame(&mut root, W, H);
            if click_at(&mut root, &f, x, y).is_err() {
                continue;
            }
            clicks += 1;
            for ticks in [3, 30] {
                for _ in 0..ticks {
                    root.tick(1.0 / 60.0);
                }
                let label = format!(
                    "{page}, control {i} at ({x:.0}, {y:.0}), {ticks} ticks after the click"
                );
                if culling_keeps_what_shows(&label, &mut root, W, H)? {
                    compared += 1;
                }
            }
        }
    }
    println!("{clicks} clicks, {compared} frames compared");
    assert!(
        clicks > 150 && compared > 300,
        "not vacuous: {clicks} clicks, {compared} frames"
    );
    Ok(())
}

/// The host keeps a paint cache between frames, and a widget that was
/// culled has to draw when a scroll brings it into view. Two identical pages,
/// each with its own cache, one with culling and one without, get the same
/// wheel events; at every step what the unculled one draws inside the window
/// the culled one draws too.
#[test]
fn culling_with_a_paint_cache_leaves_out_nothing_visible_while_scrolling() -> Result<(), String> {
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    pages.extend(get_catalog().iter().map(|i| i.id));
    let (mut compared, mut moved) = (0usize, 0usize);
    for page in pages {
        for width in [700.0, 1280.0] {
            let (_, _, mut a) = app_at(page)?;
            let (_, _, mut b) = app_at(page)?;
            let mut cache_a = iron_engine_ui::core::paint_cache::PaintCache::new();
            let mut cache_b = iron_engine_ui::core::paint_cache::PaintCache::new();
            let mut previous: Vec<f32> = Vec::new();
            for step in 0..6 {
                if step >= 3 {
                    // The same wheel event on both, at the page body; each
                    // page has its own widget ids, so each finds its target.
                    for root in [&mut a, &mut b] {
                        let f = frame(root, width, H);
                        let (x, y) = (width * 0.6, H * 0.5);
                        if let Some(hit) =
                            InteractionManager::hit_test(&f.hits, LogicalPoint::new(x, y))
                        {
                            let (id, rect) = (hit.id, hit.rect);
                            root.dispatch_event_to_target(
                                id,
                                &DomEvent::with_coords(
                                    DomEventKind::Wheel {
                                        delta_x: 0.0,
                                        delta_y: -500.0,
                                    },
                                    x,
                                    y,
                                ),
                                rect,
                            );
                        }
                    }
                }
                for root in [&mut a, &mut b] {
                    root.tick(1.0 / 60.0);
                }
                let culled = drawn(&mut a, width, H, true, Some(&mut cache_a));
                let full = drawn(&mut b, width, H, false, Some(&mut cache_b));
                let now: Vec<f32> = frame(&mut b, width, H)
                    .text
                    .iter()
                    .map(|t| t.baseline_y)
                    .collect();
                if step >= 3 && now != previous {
                    moved += 1;
                }
                previous = now;
                let label = format!("{page} at {width}, step {step}");
                if let Some(d) = first_size_difference(
                    a.as_ref(),
                    b.as_ref(),
                    &culled.boxes,
                    &full.boxes,
                    &mut Vec::new(),
                ) {
                    return Err(format!("{label}: culling changed a size: {d}"));
                }
                superset(&label, &full, &culled)?;
                compared += 1;
            }
        }
    }
    println!("{compared} cached frames compared; the wheel moved the page {moved} times");
    assert!(
        compared > 500 && moved > 60,
        "not vacuous: {compared} frames, {moved} moves"
    );
    Ok(())
}

/// A menu of 40 items that does not fit its window, leaving it as an OS popup
/// window; its `Open` request carries the mirror root and the window size.
type PopupRoot = (Box<dyn Widget>, (f32, f32));
fn os_popup_root(items: usize) -> Result<PopupRoot, String> {
    use iron_engine_ui::core::popup_window::{take_popup_window_requests, PopupWindowRequest};
    let mut menu: Box<dyn Widget> = Box::new(
        iron_engine_ui::widgets::Md3MenuButton::new(
            "More",
            (0..items)
                .map(|i| {
                    iron_engine_ui::prelude::Md3MenuItem::new(
                        format!("item{i}"),
                        format!("Item {i}"),
                    )
                })
                .collect(),
        )
        .with_os_windows(true),
    );
    let _ = take_popup_window_requests();
    let f = frame(&mut menu, 600.0, 160.0);
    let rect = *f.boxes.get(&menu.id()).ok_or("menu box")?;
    let mut click = DomEvent::new(DomEventKind::Click);
    click.client_x = rect.x + rect.width * 0.5;
    click.client_y = rect.y + rect.height * 0.5;
    menu.handle_event(&click, rect);
    drop(drawn(&mut menu, 600.0, 160.0, false, None));
    for request in take_popup_window_requests() {
        if let PopupWindowRequest::Open { root, size, .. } = request {
            // The menu has to stay alive: the mirror posts events back to it.
            std::mem::forget(menu);
            return Ok((root, size));
        }
    }
    Err("the menu did not open an OS popup window".into())
}

/// Native popup windows render their mirror root with
/// `render_widget_tree` and a paint cache of their own (`secondary.rs`),
/// in a window the OS may make smaller than the content. Culling leaves out
/// nothing that shows, and changes no size, in any of those windows.
#[test]
fn culling_leaves_out_nothing_visible_in_a_native_popup_window() -> Result<(), String> {
    iron_engine_ui::core::popup_window::set_os_popup_windows_available(true);
    let result = (|| {
        let (a_root, size) = os_popup_root(40)?;
        drop(a_root);
        let mut compared = 0usize;
        // The window as requested, a short one and a narrow one (an OS that
        // clamps it to the screen).
        for (w, h) in [
            size,
            (size.0, 300.0),
            (size.0, 160.0),
            (size.0 * 0.6, size.1.min(500.0)),
        ] {
            let (mut a, _) = os_popup_root(40)?;
            let (mut b, _) = os_popup_root(40)?;
            let mut cache_a = iron_engine_ui::core::paint_cache::PaintCache::new();
            let mut cache_b = iron_engine_ui::core::paint_cache::PaintCache::new();
            for step in 0..4 {
                for root in [&mut a, &mut b] {
                    root.tick(1.0 / 60.0);
                }
                let culled = drawn(&mut a, w, h, true, Some(&mut cache_a));
                let full = drawn(&mut b, w, h, false, Some(&mut cache_b));
                let label = format!("popup window {w:.0} x {h:.0}, step {step}");
                if let Some(d) = first_size_difference(
                    a.as_ref(),
                    b.as_ref(),
                    &culled.boxes,
                    &full.boxes,
                    &mut Vec::new(),
                ) {
                    return Err(format!("{label}: culling changed a size: {d}"));
                }
                superset(&label, &full, &culled)?;
                assert!(
                    full.text
                        .iter()
                        .any(|(s, visible)| *visible && s.contains("Item 0")),
                    "{label}: the first item shows in the window"
                );
                compared += 1;
            }
        }
        println!("{compared} popup window frames compared");
        Ok(())
    })();
    iron_engine_ui::core::popup_window::set_os_popup_windows_available(false);
    result
}

/// Seen in the native window: on "Cards and table",
/// scrolled, the grid's header was drawn over its rows. Here the page,
/// scrolled at 200 % by notches given faster than the smooth scroll ends,
/// draws the grid with the paint cache exactly where a frame without it does
/// (the cache was ruled out as the cause).
#[test]
fn surfaces_page_scrolled_draws_the_grid_where_a_fresh_frame_does() -> Result<(), String> {
    use iron_engine_ui::window::WinitApp;
    use std::time::{Duration, Instant};
    // The native window where it was seen: 2560x1600 pixels at 200 %.
    const W: u32 = 2560;
    const H: u32 = 1600;
    let wanted = [
        "ID",
        "Module",
        "Version",
        "Status",
        "iron-engine-ui",
        "iron-engine-runtime",
        "md3-design",
    ];
    let run = |retained: bool| -> Result<Vec<(String, i32, i32)>, String> {
        let mut host = WinitApp::new("gallery surfaces", W, H)
            .with_retained_paint(retained)
            .with_root(GalleryApp::new().with_initial_page("surfaces")?);
        host.set_scale_override(Some(2.0));
        let mut now = Instant::now();
        let mut frame = |host: &mut WinitApp| {
            host.drain_pending_tasks();
            now += Duration::from_millis(16);
            host.step_frame_with_now(now);
            assert!(host.build_main_scene(W, H));
        };
        for _ in 0..60 {
            frame(&mut host);
        }
        // Four notches 60 ms apart, three times (down, up, down), at the
        // point the hand used: the smooth scroll of one notch is still
        // running when the next arrives.
        for dy in [-120.0_f32, 120.0, -120.0] {
            for _ in 0..4 {
                host.inject_wheel(LogicalPoint::new(800.0, 450.0), 0.0, dy);
                for _ in 0..4 {
                    frame(&mut host);
                }
            }
            for _ in 0..90 {
                frame(&mut host);
            }
        }
        // An ordered frame (the host's usual path: effects on the page)
        // draws from the scene, with transforms; a flat one from the lists.
        let mut out = Vec::new();
        let scene = host.scene_commands();
        if scene.is_empty() {
            let (_, text, _, _) = host.frame_commands();
            for t in text {
                out.push((t.text.to_string(), t.x, t.baseline_y));
            }
        } else {
            scene_text(scene, iron_engine_ui::render::Affine2::IDENTITY, &mut out);
        }
        let mut out: Vec<(String, i32, i32)> = out
            .into_iter()
            .filter(|(t, _, _)| wanted.contains(&t.as_str()))
            .map(|(t, x, y)| (t, x.round() as i32, y.round() as i32))
            .collect();
        out.sort();
        Ok(out)
    };
    iron_engine_ui::core::widget::set_paint_culling(true);
    let fresh = run(false)?;
    let retained = run(true)?;
    assert!(!fresh.is_empty(), "the grid is on screen");
    assert_eq!(retained, fresh);
    Ok(())
}

/// Text of an ordered scene, as `(text, x, baseline)` on screen.
fn scene_text(
    commands: &[iron_engine_ui::render::PaintCommand],
    matrix: iron_engine_ui::render::Affine2,
    out: &mut Vec<(String, f32, f32)>,
) {
    use iron_engine_ui::render::PaintCommand;
    for command in commands {
        match command {
            PaintCommand::Paint { text, .. } => {
                for t in text {
                    let [x, y] = matrix.point(t.x, t.baseline_y);
                    out.push((t.text.to_string(), x, y));
                }
            }
            PaintCommand::ScopedPaint {
                matrix: m, text, ..
            } => {
                let m = m.then(matrix);
                for t in text {
                    let [x, y] = m.point(t.x, t.baseline_y);
                    out.push((t.text.to_string(), x, y));
                }
            }
            PaintCommand::Transform {
                matrix: m,
                commands,
                ..
            } => {
                scene_text(commands, m.then(matrix), out);
            }
            PaintCommand::Effects { commands, .. } => scene_text(commands, matrix, out),
            _ => {}
        }
    }
}

/// One wheel notch (40 dp, a Windows line) right over the body of
/// the grid of "Cards and table", then frames only while the tree asks for
/// them, as a real host gives them. The body scrolls at most what its rows
/// overflow (12 dp) and ends under the header. Guard for the defect seen in
/// the native window (header over the rows after a wheel); this headless
/// host does not reproduce that defect yet.
#[test]
fn one_wheel_notch_over_the_surfaces_grid_body_leaves_the_header_above_the_rows(
) -> Result<(), String> {
    use iron_engine_ui::window::WinitApp;
    use std::time::{Duration, Instant};
    const W: u32 = 1280;
    const H: u32 = 1000;
    let mut host = WinitApp::new("gallery surfaces", W, H)
        .with_root(GalleryApp::new().with_initial_page("surfaces")?);
    let mut now = Instant::now();
    let mut frame = |host: &mut WinitApp| {
        host.drain_pending_tasks();
        now += Duration::from_millis(16);
        host.step_frame_with_now(now);
        assert!(host.build_main_scene(W, H));
    };
    for _ in 0..60 {
        frame(&mut host);
    }
    let text = |host: &WinitApp| {
        let mut out = Vec::new();
        let scene = host.scene_commands();
        if scene.is_empty() {
            let (_, flat, _, _) = host.frame_commands();
            for t in flat {
                out.push((t.text.to_string(), t.x, t.baseline_y));
            }
        } else {
            scene_text(scene, iron_engine_ui::render::Affine2::IDENTITY, &mut out);
        }
        out
    };
    let before = text(&host);
    let (_, hx, hy) = before
        .iter()
        .find(|(t, _, _)| t == "Module")
        .cloned()
        .ok_or("header drawn")?;
    // Over the second row of the body.
    let at = LogicalPoint::new(hx, hy + 80.0);
    host.pointer_moved(at);
    assert!(
        host.inject_wheel(at, 0.0, -40.0),
        "the grid takes the wheel"
    );
    // Frames only while the tree asks for them, as a real host gives them:
    // the frame the wheel asked for, then one per frame that is animating.
    let mut asked = 0;
    loop {
        host.drain_pending_tasks();
        now += Duration::from_millis(16);
        let (_, animating) = host.step_frame_with_now(now);
        assert!(host.build_main_scene(W, H));
        asked += 1;
        if !animating || asked > 600 {
            break;
        }
    }
    let out = text(&host);
    let y = |label: &str| out.iter().find(|(t, _, _)| t == label).map(|(_, _, y)| *y);
    let header = y("Module").ok_or("header drawn")?;
    let row = y("iron-engine-ui").ok_or("row drawn")?;
    assert!(
        row - header >= 52.0 - 12.0 - 0.5,
        "row 1 at {row}, header at {header} after {asked} frames: the body scrolled past its 12 dp of overflow"
    );
    Ok(())
}

/// The defect seen in the native window: with reduced motion
/// (Windows with visual effects off) a wheel notch scrolls the page at once
/// and the host paints ONE frame, reusing the layout. The grid of "Cards and
/// table" kept its header's rectangle from the last layout and drew the
/// header where it was before the scroll, over the rows that moved.
#[test]
fn one_frame_after_a_page_scroll_moves_the_surfaces_grid_header_with_its_rows() -> Result<(), String>
{
    use iron_engine_ui::window::WinitApp;
    use std::time::{Duration, Instant};
    const W: u32 = 1280;
    const H: u32 = 800;
    let mut host = WinitApp::new("gallery surfaces", W, H)
        .with_root(GalleryApp::new().with_initial_page("surfaces")?);
    host.theme_manager_mut().set_reduced_motion(true);
    let mut now = Instant::now();
    let mut frame = |host: &mut WinitApp| {
        host.drain_pending_tasks();
        now += Duration::from_millis(16);
        host.step_frame_with_now(now);
        assert!(host.build_main_scene(W, H));
    };
    for _ in 0..60 {
        frame(&mut host);
    }
    let y = |host: &WinitApp, label: &str| -> Option<f32> {
        let mut out = Vec::new();
        let (_, flat, _, _) = host.frame_commands();
        for t in flat {
            out.push((t.text.to_string(), t.x, t.baseline_y));
        }
        scene_text(
            host.scene_commands(),
            iron_engine_ui::render::Affine2::IDENTITY,
            &mut out,
        );
        out.iter().find(|(t, _, _)| t == label).map(|(_, _, y)| *y)
    };
    let header = y(&host, "Module").ok_or("header drawn")?;
    let row = y(&host, "iron-engine-ui").ok_or("row drawn")?;
    // Over the page text, away from the grid.
    let at = LogicalPoint::new(700.0, 300.0);
    host.pointer_moved(at);
    assert!(host.inject_wheel(at, 0.0, -40.0));
    // The frame the wheel asked for: painted, with nothing ticked (a real
    // wheel only asks for a redraw).
    assert!(host.build_main_scene(W, H));
    let header_after = y(&host, "Module").ok_or("header drawn")?;
    let row_after = y(&host, "iron-engine-ui").ok_or("row drawn")?;
    println!(
        "header {header} -> {header_after}, row {row} -> {row_after}, solves {}",
        0
    );
    assert!(
        row_after < row,
        "the page scrolled: row {row} -> {row_after}"
    );
    assert_eq!(
        header_after - header,
        row_after - row,
        "the header moves with the rows in the same frame"
    );
    Ok(())
}

/// On every page, with the system's motion on and reduced, the frame
/// drawn for a wheel notch is the settled picture: the host's settled-frame
/// check draws it again from scratch and finds the same thing. A page that
/// fails has a widget that is right only one frame later, which a window at
/// rest never draws (the table header).
#[test]
fn every_page_settles_in_the_frame_of_the_wheel() -> Result<(), String> {
    use iron_engine_ui::window::WinitApp;
    use std::time::{Duration, Instant};
    const W: u32 = 1280;
    const H: u32 = 800;
    let unsettled = || -> Vec<String> {
        iron_engine_runtime::observe::faults()
            .into_iter()
            .filter(|f| f.kind == "frame_not_settled")
            .map(|f| f.message)
            .collect()
    };
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    pages.extend(get_catalog().iter().map(|i| i.id));
    let mut found = Vec::new();
    let mut seen = unsettled().len();
    for page in pages {
        for reduced in [true, false] {
            let mut host = WinitApp::new("gallery settle", W, H)
                .with_root(GalleryApp::new().with_initial_page(page)?);
            host.theme_manager_mut().set_reduced_motion(reduced);
            let mut now = Instant::now();
            let mut frames = |host: &mut WinitApp, count: usize| {
                for _ in 0..count {
                    host.drain_pending_tasks();
                    now += Duration::from_millis(16);
                    host.step_frame_with_now(now);
                    assert!(host.build_main_scene(W, H));
                }
            };
            frames(&mut host, 60);
            host.set_settle_check(true);
            let at = LogicalPoint::new(W as f32 * 0.6, H as f32 * 0.5);
            host.pointer_moved(at);
            frames(&mut host, 4);
            for dy in [-120.0_f32, -120.0, 120.0] {
                host.inject_wheel(at, 0.0, dy);
                frames(&mut host, 40);
            }
            let all = unsettled();
            for message in all.get(seen..).unwrap_or(&[]) {
                found.push(format!("{page} (reduced motion {reduced}): {message}"));
            }
            seen = all.len();
        }
    }
    assert!(
        found.is_empty(),
        "{} frames not settled:\n{}",
        found.len(),
        found.join("\n")
    );
    Ok(())
}

/// The same check through the keyboard: on every page, Tab to each
/// control in turn, activate it with Enter (menus, dialogs, sheets, popovers
/// and pickers open), close with Escape. Every frame that leaves the window
/// at rest must be the settled picture.
#[test]
fn every_page_settles_after_opening_things_with_the_keyboard() -> Result<(), String> {
    use iron_engine_ui::window::WinitApp;
    use std::time::{Duration, Instant};
    const W: u32 = 1280;
    const H: u32 = 800;
    let unsettled = || -> Vec<String> {
        iron_engine_runtime::observe::faults()
            .into_iter()
            .filter(|f| f.kind == "frame_not_settled")
            .map(|f| f.message)
            .collect()
    };
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    pages.extend(get_catalog().iter().map(|i| i.id));
    let mut found = Vec::new();
    let mut seen = unsettled().len();
    for page in pages {
        let mut host = WinitApp::new("gallery settle keys", W, H)
            .with_root(GalleryApp::new().with_initial_page(page)?);
        host.theme_manager_mut().set_reduced_motion(true);
        let mut now = Instant::now();
        let mut frames = |host: &mut WinitApp, count: usize| {
            for _ in 0..count {
                host.drain_pending_tasks();
                now += Duration::from_millis(16);
                host.step_frame_with_now(now);
                assert!(host.build_main_scene(W, H));
            }
        };
        frames(&mut host, 40);
        host.set_settle_check(true);
        for step in 0..30 {
            for (name, key) in [("Tab", 9), ("Enter", 13), ("Escape", 27)] {
                host.inject_key_with(key, false, false, false);
                frames(&mut host, 4);
                let all = unsettled();
                for message in all.get(seen..).unwrap_or(&[]) {
                    found.push(format!("{page}, control {step}, after {name}: {message}"));
                }
                seen = all.len();
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} frames not settled:\n{}",
        found.len(),
        found.join("\n")
    );
    Ok(())
}

/// On every page, once nothing moves, a frame costs nothing: the
/// paint cache skips it whole (no layout, no paint walk). A widget that never
/// reports itself clean (the scroll view and the text field did) made every
/// frame of its page lay out and repaint, hidden at rest because the window
/// draws no frame then, paid on every hover and key. This lists such pages.
///
/// A page with a paint effect in the tree is painted in layer order
/// (the scene is filled), which the flat paint cache does not reuse whole (a
/// known, measured limit); those pages must at least reuse their layout.
/// No text field may be focused at rest (a focused field's caret blinks).
/// Every page rests: a page that stops resting fails here, named with its
/// reason.
#[test]
fn every_page_at_rest_skips_its_frames() -> Result<(), String> {
    use iron_engine_ui::core::diagnostics::UiDiagnostics;
    use iron_engine_ui::core::widget::walk_semantic;
    use iron_engine_ui::widgets::Md3TextField;
    use iron_engine_ui::window::WinitApp;
    use std::time::{Duration, Instant};
    const W: u32 = 1280;
    const H: u32 = 800;
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    pages.extend(get_catalog().iter().map(|i| i.id));
    let mut busy = Vec::new();
    for page in pages {
        let diagnostics = UiDiagnostics::new(16);
        let mut host = WinitApp::new("gallery rest", W, H)
            .with_diagnostics(diagnostics.clone())
            .with_root(GalleryApp::new().with_initial_page(page)?);
        host.theme_manager_mut().set_reduced_motion(true);
        let mut now = Instant::now();
        let mut frame = |host: &mut WinitApp| {
            host.drain_pending_tasks();
            now += Duration::from_millis(16);
            host.step_frame_with_now(now);
            assert!(host.build_main_scene(W, H));
        };
        for _ in 0..120 {
            frame(&mut host);
        }
        // A page's background work (the rasters of the canvas page,
        // `Md3Deferred::background`) runs in real time, and next to every
        // other test of the battery it ended after the 120 frames, inside
        // the measurement ("the layout ran in 2 of 10 frames"). As the MCP's
        // `wait_for_idle` does, the page is not settled while the
        // executors hold a job: wait for them to drain and for 10 quiet
        // frames, up to 10 s of real time; a page that never rests still
        // fails below.
        let settle = Instant::now() + Duration::from_secs(10);
        while Instant::now() < settle {
            let executors = iron_engine_runtime::conductor::executor_stats();
            let busy = [&executors.compute, &executors.io]
                .iter()
                .any(|e| e.queued > 0 || e.running > 0);
            if busy {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            let before = host.paint_stats();
            let work = diagnostics.frame_counters().work;
            for _ in 0..10 {
                frame(&mut host);
            }
            let layouts = diagnostics.frame_counters().work.since(work).layout_calls;
            let skipped = host.paint_stats().since(before).frames_skipped;
            let ordered = !host.scene_commands().is_empty();
            if layouts == 0 && (ordered || skipped == 10) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let before = host.paint_stats();
        let work = diagnostics.frame_counters().work;
        // The widgets repainted at rest, named in the message: the
        // failure of a page under load (`widget_marks: 1`) said only a
        // count.
        let mut repainted = Vec::new();
        // And who woke the frames (job and redraw sites, tick owners):
        // a run saw `widget_marks: 1` with no widget repainted.
        iron_engine_core::core::dirty::set_tick_owner_tracking(true);
        drop(iron_engine_core::core::dirty::take_tick_owners());
        let textures = iron_engine_core::scene::texture::watched_texture_updates();
        let marks = iron_engine_core::core::dirty::marks();
        for _ in 0..10 {
            frame(&mut host);
            repainted.extend(host.repainted_last_frame());
        }
        let owners = iron_engine_core::core::dirty::take_tick_owners();
        iron_engine_core::core::dirty::set_tick_owner_tracking(false);
        let textures = iron_engine_core::scene::texture::watched_texture_updates() - textures;
        let marks = iron_engine_core::core::dirty::marks() - marks;
        let d = host.paint_stats().since(before);
        let named = || {
            let root = host.root_widget();
            repainted
                .iter()
                .take(6)
                .map(|id| {
                    let node = root
                        .and_then(|r| iron_engine_ui::core::widget::find_widget(r, *id))
                        .and_then(|w| w.accessibility_node(LayoutRect::default()));
                    match node {
                        Some(n) => format!("{} {:?} {:?}", id.0, n.role, n.label),
                        None => format!("{} (no semantics)", id.0),
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let layouts = diagnostics.frame_counters().work.since(work).layout_calls;
        // An ordered frame fills the scene; a flat one leaves it empty.
        let ordered = !host.scene_commands().is_empty();
        let mut focused = false;
        if let Some(root) = host.root_widget() {
            walk_semantic(root, &mut |w| {
                focused |= w
                    .downcast_ref::<Md3TextField>()
                    .is_some_and(|f| f.is_focused());
            });
        }
        if focused {
            busy.push(format!("{page}: a text field is focused at rest"));
        }
        if ordered {
            // The repaint reasons are not counted for ordered frames.
            if layouts != 0 {
                busy.push(format!(
                    "{page} (ordered): the layout ran in {layouts} of 10 frames"
                ));
            }
        } else if d.frames_skipped < 10 {
            busy.push(format!(
                "{page}: {} of 10 skipped, {} widgets repainted, {:?}; repainted: {}; \
                 marks +{marks} (watched textures +{textures}); woken by {owners:?}",
                d.frames_skipped,
                d.widgets_generated,
                d.repaint,
                named()
            ));
        }
    }
    assert!(
        busy.is_empty(),
        "{} pages do not rest:\n{}",
        busy.len(),
        busy.join("\n")
    );
    Ok(())
}

/// E3 (global evaluation, V1): the wall-clock budgets run only when
/// `IRON_TIME_BUDGETS` is set (the battery's serial step, in release).
fn time_budgets() -> bool {
    std::env::var_os("IRON_TIME_BUDGETS").is_some()
}

/// `values` sorted, then the value at quantile `q` (nearest rank).
fn quantile_ms(values: &mut [f64], q: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let rank = ((values.len() as f64 * q).ceil() as usize).clamp(1, values.len().max(1));
    values.get(rank - 1).copied().unwrap_or(f64::NAN)
}

/// E3: the engine's share of the start: making the gallery, its host and the
/// first scene of the home page (no window, no GPU device: those are the
/// system's share, which the telemetry of a real run reports as
/// `time_to_first_frame_ms`). The first start of the process is the one a
/// user waits for (cold caches: fonts, shaping, icons); four warm starts
/// after it show the steady cost.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn startup_builds_the_first_scene_in_budget() -> Result<(), String> {
    use iron_engine_ui::window::WinitApp;
    let mut runs = Vec::new();
    for _ in 0..5 {
        let t = std::time::Instant::now();
        let mut host = WinitApp::new("gallery start", 1280, 800)
            .with_root(GalleryApp::new().with_initial_page("home")?);
        assert!(host.build_main_scene(1280, 800));
        let painted = host.repainted_last_frame().len();
        assert!(
            painted > 20,
            "the first scene paints the page ({painted} widgets)"
        );
        runs.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let cold = runs.first().copied().unwrap_or(f64::NAN);
    let warm = quantile_ms(runs.get_mut(1..).unwrap_or(&mut []), 0.5);
    eprintln!("E3 gallery start to first scene: cold {cold:.1} ms, warm median {warm:.1} ms");
    if time_budgets() {
        // E3: about 12 ms cold and 1.8 ms warm here (release, Windows, alone in
        // the process); the limits leave room for a slower run.
        assert!(
            cold < 30.0 && warm < 5.0,
            "cold {cold:.1} ms, warm {warm:.1} ms"
        );
    }
    Ok(())
}

/// E3: p50, p95 and p99 of the host frame (step and scene) while the gallery
/// scrolls its list page back and forth, 240 frames. Every measured frame
/// must repaint something, or the numbers would time an idle host.
#[test]
#[cfg_attr(debug_assertions, ignore = "measurement: run with --release")]
fn host_frame_percentiles_while_scrolling_stay_in_budget() -> Result<(), String> {
    use iron_engine_ui::core::LogicalPoint;
    use iron_engine_ui::window::WinitApp;
    use std::time::{Duration, Instant};
    let mut host = WinitApp::new("gallery frames", 1280, 800)
        .with_root(GalleryApp::new().with_initial_page("lists")?);
    let mut now = Instant::now();
    for _ in 0..30 {
        assert!(host.build_main_scene(1280, 800));
        now += Duration::from_millis(16);
        host.step_frame_with_now(now);
    }
    let mut frames = Vec::new();
    let mut repainted = 0;
    for i in 0..240 {
        // Down first: an upward wheel at the top scrolls nothing.
        let dy = if (i / 40) % 2 == 0 { -60.0 } else { 60.0 };
        let t = Instant::now();
        host.inject_wheel(LogicalPoint::new(640.0, 450.0), 0.0, dy);
        now += Duration::from_millis(16);
        host.step_frame_with_now(now);
        assert!(host.build_main_scene(1280, 800));
        frames.push(t.elapsed().as_secs_f64() * 1000.0);
        if !host.repainted_last_frame().is_empty() {
            repainted += 1;
        }
    }
    assert!(
        repainted >= 200,
        "only {repainted} of 240 frames repainted: nothing scrolled"
    );
    let p50 = quantile_ms(&mut frames, 0.50);
    let p95 = quantile_ms(&mut frames, 0.95);
    let p99 = quantile_ms(&mut frames, 0.99);
    eprintln!(
        "E3 gallery host frame while scrolling: p50 {p50:.2} ms, p95 {p95:.2} ms, p99 {p99:.2} ms ({repainted} of 240 repainted)"
    );
    if time_budgets() {
        // E3: about 0.04 / 0.07 / 0.12 ms here (release, Windows); below a millisecond the limits are 5x or more (timer resolution), and leave
        // room for a slower run, and p99 stays inside a 60 Hz frame.
        assert!(
            p50 < 0.15 && p95 < 0.3 && p99 < 1.0,
            "p50 {p50:.2} / p95 {p95:.2} / p99 {p99:.2} ms"
        );
    }
    Ok(())
}

/// The accessibility audit of every gallery page, as one line per
/// finding (page, severity, rule, role, name, rectangle). Ids are left out
/// because they change between builds; the rest is stable.
fn audit_inventory() -> Result<String, String> {
    use iron_engine_core::inspector::{audit_tree, AuditConfig, Snapshot};
    let mut pages: Vec<&str> = vec![HOME_PAGE];
    pages.extend(get_catalog().iter().map(|i| i.id));
    let mut lines = Vec::new();
    for page in pages {
        let (_, _, mut root) = app_at(page)?;
        let f = frame(&mut root, W, H);
        let tree =
            iron_engine_ui::core::accessibility::AccessibilityTree::build_from_tree_with_hits(
                root.as_ref(),
                &f.boxes,
                &f.hits,
            );
        let snapshot = Snapshot::capture(&tree);
        // A widget whose children outnumber its layout nodes gets
        // wrong boxes; the walk reports it once per type.
        for fault in iron_engine_runtime::observe::faults() {
            if fault.kind != "layout_children_mismatch" {
                continue;
            }
            let mut words = fault.message.split(' ');
            let name = words.next().unwrap_or("");
            let on_page = words
                .next()
                .and_then(|w| w.strip_prefix('#'))
                .and_then(|id| id.parse::<u64>().ok())
                .is_some_and(|id| f.boxes.contains_key(&WidgetId(id)));
            if on_page {
                lines.push(format!("{page}	Error	layout-children-mismatch	{name}"));
            }
        }
        let report = audit_tree(&tree, None, AuditConfig::default());
        if std::env::var("IRON_AUDIT_DEBUG").is_ok_and(|v| v == page) {
            for f in &report.findings {
                let n = snapshot.find(f.node);
                println!(
                    "{} #{} {:?} {:?} {:?}: {}",
                    f.rule.code(),
                    f.node,
                    n.map(|n| &n.role),
                    n.map(|n| &n.label),
                    n.map(|n| n.bounds),
                    f.message
                );
            }
            for n in &snapshot.nodes {
                println!(
                    "node #{} {} {:?} {:?} focusable={} activatable={}",
                    n.id, n.role, n.label, n.bounds, n.focusable, n.activatable
                );
            }
        }
        for finding in report.findings {
            if finding.severity == iron_engine_core::inspector::Severity::Info {
                continue;
            }
            let Some(node) = snapshot.find(finding.node) else {
                continue;
            };
            let b = node.bounds;
            lines.push(format!(
                "{page}\t{:?}\t{}\t{}\t{:?}\t{}x{}@{},{}",
                finding.severity,
                finding.rule.code(),
                node.role,
                node.label.as_deref().unwrap_or(""),
                b.width.round(),
                b.height.round(),
                b.x.round(),
                b.y.round(),
            ));
        }
    }
    lines.sort();
    Ok(lines.join("\n") + "\n")
}

/// No page gains an audit finding. The reference lives in
/// `audit_inventory.txt` next to the crate manifest; `UPDATE_SNAPSHOTS=1` rewrites it after a
/// fix removes findings.
#[test]
fn audit_inventory_does_not_grow() -> Result<(), String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/audit_inventory.txt");
    let now = audit_inventory()?;
    if std::env::var("UPDATE_SNAPSHOTS").is_ok_and(|v| v == "1") {
        std::fs::write(path, &now).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let reference = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let known: std::collections::HashSet<&str> = reference.lines().collect();
    let new: Vec<&str> = now.lines().filter(|l| !known.contains(l)).collect();
    assert!(new.is_empty(), "new audit findings:\n{}", new.join("\n"));
    Ok(())
}

/// With the content under the system bars, the gallery fills the screen and
/// keeps its buttons clear of them.
#[test]
fn buttons_stay_clear_of_the_system_bars() {
    use crate::demos::platforms::system_effects::set_content_under_bars;
    let (top, bottom) = (40.0, 24.0);
    let mut root: Box<dyn Widget> = Box::new(GalleryApp::new());
    for under in [false, true, false] {
        set_content_under_bars(under);
        let mut engine = LayoutEngine::new();
        engine.set_safe_area([top, 0.0, bottom, 0.0]);
        engine.set_covers_safe_area(under);
        let theme = ThemeManager::default();
        let f = frame_with_engine(&mut root, &mut engine, 400.0, 800.0, &theme);
        let shown = f.text.iter().find(|t| t.text == "Home");
        let label = shown.map(|t| t.baseline_y).unwrap_or_default();
        assert!(label > 700.0 && label < 800.0 - bottom, "{under}: {label}");
        let first = f.hits.iter().map(|h| h.rect);
        let first = first.filter(|r| r.width < 100.0 && r.height < 100.0);
        let first = first.map(|r| r.y).fold(f32::MAX, f32::min);
        assert!((top..top + 30.0).contains(&first), "{under}: {first}");
    }
}

/// Opening a page and leaving it, many times, leaves nothing in the graph:
/// each visit is built in its own owner (as `fill_page` does) and laid out,
/// so what is made during layout (the pieces of an animated text) counts.
/// These are the pages that kept signals before they moved to states.
#[test]
fn visiting_a_page_again_and_again_leaves_nothing_behind() {
    use iron_engine_ui::core::graph::{live_node_count, Owner};
    let visit = |id: &'static str| {
        let owner = Owner::new();
        let mut page = owner.run(|| build_demo(id));
        let _ = frame(&mut page, W, H);
        drop(page);
        drop(owner);
    };
    for (id, visits) in [
        ("anim_text", 1000),
        ("anim_layout", 50),
        ("badges_tooltips", 50),
        ("charts_r9", 50),
        ("interop", 50),
    ] {
        // The first visit may fill caches that stay (fonts, the catalog).
        visit(id);
        let before = live_node_count();
        for _ in 0..visits {
            visit(id);
        }
        assert_eq!(
            live_node_count(),
            before,
            "{id}: {visits} visits left {} node(s)",
            live_node_count().saturating_sub(before)
        );
    }
}
