//! MD3 states and accessible semantics per component.
//! Each fixed control has a test of the semantic node (role, name,
//! disabled/selected/toggled) and of not reacting when disabled.
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleNode, AccessibleToggled};
#[cfg(feature = "native-accessibility")]
use iron_engine_ui::core::native_accessibility::AccessKitExt;
// The AccessKit bridge tests only exist with the native-accessibility feature.
#[cfg(feature = "native-accessibility")]
use iron_engine_ui::core::accessibility::{AccessibilityTree, AccessibleText};
use iron_engine_ui::docking::{DockTabGroup, TabAction};
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{CalendarLocale, ChipKind, WindowControl};
use md3_design::color::{Argb, ContrastLevel};
use std::cell::Cell;
use std::rc::Rc;

fn key(code: u32) -> DomEvent {
    key_with(code, false, false)
}
fn key_with(code: u32, shift: bool, ctrl: bool) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift,
        ctrl,
        alt: false,
    })
}
fn item(target: WidgetId, activate: bool) -> DomEvent {
    DomEvent::new(DomEventKind::AccessibilityItem { target, activate })
}
fn counter() -> (Rc<Cell<u32>>, impl Fn() + 'static) {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    (count, move || c.set(c.get() + 1))
}
fn node(widget: &dyn Widget, rect: LayoutRect) -> Result<AccessibleNode, &'static str> {
    widget
        .accessibility_node(rect)
        .ok_or("missing accessibility node")
}
fn theme(dark: bool) -> ThemeManager {
    ThemeManager::new(Argb::from_rgb(103, 80, 164), dark, ContrastLevel::Standard)
}

#[test]
fn fab_has_name_role_states_and_ignores_input_when_disabled() -> Result<(), &'static str> {
    let r = LayoutRect::new(0.0, 0.0, 56.0, 56.0);
    let (count, on_click) = counter();
    let mut fab =
        Md3Fab::regular(md3_icons::Md3IconPaths::ADD, "New document").with_on_click(on_click);
    let n = node(&fab, r)?;
    assert_eq!(n.role, AccessibilityRole::Button);
    assert_eq!(n.label.as_deref(), Some("New document"));
    assert!(n.is_focusable && !n.is_disabled);
    fab.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    fab.handle_event(&DomEvent::pointer_down(20.0, 20.0, 0), r);
    assert!(fab.is_pressed() && fab.is_focused());
    assert!(node(&fab, r)?.is_focused);
    fab.handle_event(&DomEvent::pointer_up(20.0, 20.0, 0), r);
    fab.handle_event(&DomEvent::click(20.0, 20.0), r);
    assert_eq!(count.get(), 1);
    // State layer: focus paints on_primary_container with opacity > 0.
    // The visible focus comes from the thread's last manager; the test does
    // not go through one, so it declares it (on wasm the tests share the
    // thread).
    iron_engine_ui::core::interaction::InteractionManager::new().set_focus_visible(true);
    for _ in 0..60 {
        fab.tick(1.0 / 60.0);
    }
    let mut out = Vec::new();
    fab.render(r, r, &theme(false), &mut out);
    assert!(out[0].state_color[3] > 0.0);

    let mut disabled = Md3Fab::large(md3_icons::Md3IconPaths::ADD, "Disabled").with_disabled(true);
    let (count, on_click) = counter();
    disabled = disabled.with_on_click(on_click);
    let n = node(&disabled, r)?;
    assert!(n.is_disabled && !n.is_focusable);
    assert!(!disabled.is_focusable());
    assert_ne!(
        disabled.handle_event(&DomEvent::click(20.0, 20.0), r),
        EventResponse::Consumed
    );
    disabled.handle_event(&key(13), r);
    assert_eq!(count.get(), 0);
    Ok(())
}

#[test]
fn chip_kinds_have_md3_behaviour_semantics_and_disabled_state() -> Result<(), &'static str> {
    let r = LayoutRect::new(0.0, 0.0, 160.0, 32.0);
    // Filter: toggles and exposes CheckBox with a typed state.
    let changes = Rc::new(Cell::new(None));
    let seen = changes.clone();
    let mut filter = Md3Chip::filter("Rust").with_on_change(move |s| seen.set(Some(s)));
    filter.handle_event(&DomEvent::click(10.0, 10.0), r);
    assert!(filter.is_selected());
    assert_eq!(changes.get(), Some(true));
    let n = node(&filter, r)?;
    assert_eq!(n.role, AccessibilityRole::CheckBox);
    assert_eq!(n.toggled, Some(AccessibleToggled::True));
    assert_eq!(n.label.as_deref(), Some("Rust"));

    // Assist and Suggestion: action, no toggling.
    for kind in [ChipKind::Assist, ChipKind::Suggestion] {
        let (count, on_click) = counter();
        let mut chip = Md3Chip::new("Action")
            .with_kind(kind)
            .with_on_click(on_click);
        chip.handle_event(&key(32), r);
        assert!(!chip.is_selected(), "{kind:?} must not toggle");
        assert_eq!(count.get(), 1);
        assert_eq!(node(&chip, r)?.role, AccessibilityRole::Button);
        assert!(node(&chip, r)?.toggled.is_none());
    }

    // Input: removal by Delete, by the × and by the accessible action.
    let (removed, on_remove) = counter();
    let mut input = Md3Chip::input("Tag").with_on_remove(on_remove);
    let virtuals = input.virtual_accessibility_nodes(r);
    assert_eq!(virtuals.len(), 1);
    assert_eq!(virtuals[0].id, input.remove_button_id());
    assert_eq!(virtuals[0].label.as_deref(), Some("Remove Tag"));
    input.handle_event(&key(46), r);
    input.handle_event(&DomEvent::click(r.width - 6.0, 16.0), r);
    input.handle_event(&item(input.remove_button_id(), true), r);
    assert_eq!(removed.get(), 3);
    assert!(Md3Chip::filter("x")
        .virtual_accessibility_nodes(r)
        .is_empty());

    // Hover produces a state layer; disabled neither reacts nor paints one.
    let mut hovered = Md3Chip::assist("Hover");
    hovered.handle_event(&DomEvent::pointer_move(10.0, 10.0), r);
    assert!(hovered.is_hovered());
    for _ in 0..60 {
        hovered.tick(1.0 / 60.0);
    }
    let mut out = Vec::new();
    hovered.render(r, r, &theme(false), &mut out);
    assert_eq!(out.len(), 2, "container + state layer");

    let (count, on_click) = counter();
    let mut disabled = Md3Chip::filter("Off")
        .with_disabled(true)
        .with_on_click(on_click);
    assert_eq!(
        disabled.handle_event(&DomEvent::click(10.0, 10.0), r),
        EventResponse::Ignored
    );
    disabled.handle_event(&key(13), r);
    assert!(!disabled.is_selected());
    assert_eq!(count.get(), 0);
    assert!(!disabled.is_focusable());
    let n = node(&disabled, r)?;
    assert!(n.is_disabled && !n.is_focusable);
    let (_, _, enabled_fg) = Md3Chip::filter("Off").resolve_colors(theme(false).scheme());
    let (_, _, disabled_fg) = disabled.resolve_colors(theme(false).scheme());
    assert_ne!(enabled_fg, disabled_fg);
    Ok(())
}

#[test]
fn switch_and_checkbox_paint_disabled_and_state_layers() -> Result<(), &'static str> {
    let r = LayoutRect::new(0.0, 0.0, 52.0, 32.0);
    let s = theme(false);
    for selected in [false, true] {
        let enabled = Md3Switch::new(selected);
        let disabled = Md3Switch::new(selected).with_disabled(true);
        assert_ne!(
            enabled.resolve_colors(s.scheme()),
            disabled.resolve_colors(s.scheme())
        );
    }
    let mut sw = Md3Switch::new(false).with_label("Wi-Fi");
    let n = node(&sw, r)?;
    assert_eq!(n.role, AccessibilityRole::Switch);
    assert_eq!(n.label.as_deref(), Some("Wi-Fi"));
    assert_eq!(n.toggled, Some(AccessibleToggled::False));
    sw.handle_event(&DomEvent::pointer_move(10.0, 10.0), r);
    sw.handle_event(&DomEvent::pointer_down(10.0, 10.0, 0), r);
    assert!(sw.is_hovered() && sw.is_pressed());
    for _ in 0..60 {
        sw.tick(1.0 / 60.0);
    }
    let mut out = Vec::new();
    sw.render(r, r, &s, &mut out);
    assert_eq!(out.len(), 3, "track + 40dp state layer + thumb");
    assert_eq!(out[1].bounds[2], 40.0);

    let mut disabled = Md3Switch::new(true).with_disabled(true);
    assert_ne!(
        disabled.handle_event(&DomEvent::click(10.0, 10.0), r),
        EventResponse::Consumed
    );
    disabled.handle_event(&DomEvent::pointer_move(10.0, 10.0), r);
    assert!(disabled.is_selected && !disabled.is_hovered());
    assert!(node(&disabled, r)?.is_disabled);

    let box_r = LayoutRect::new(0.0, 0.0, 18.0, 18.0);
    let mut check = Md3Checkbox::new(CheckState::Indeterminate).with_label("All");
    let n = node(&check, box_r)?;
    assert_eq!(n.toggled, Some(AccessibleToggled::Mixed));
    assert_eq!(n.label.as_deref(), Some("All"));
    assert!(n.value.is_none(), "state goes in `toggled`, not in text");
    check.handle_event(&DomEvent::new(DomEventKind::Focus), box_r);
    assert!(check.is_focused() && node(&check, box_r)?.is_focused);
    let checked = Md3Checkbox::new(CheckState::Checked);
    let disabled_check = Md3Checkbox::new(CheckState::Checked).with_disabled(true);
    assert_ne!(
        checked.resolve_colors(s.scheme()),
        disabled_check.resolve_colors(s.scheme())
    );
    let mut disabled_check = disabled_check;
    disabled_check.handle_event(&key(32), box_r);
    assert_eq!(disabled_check.state, CheckState::Checked);
    Ok(())
}

#[test]
fn mdi_window_buttons_are_named_icons_and_act_on_release_or_assistive_action(
) -> Result<(), &'static str> {
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 240.0);
    let (closed, on_close) = counter();
    let mut win = Md3InternalWindow::new("Inspetor", 0.0, 0.0, 320.0, 240.0)
        .with_child(Md3Text::new("Content"))
        .with_on_close(on_close);
    let virtuals = win.virtual_accessibility_nodes(rect);
    let labels: Vec<_> = virtuals.iter().filter_map(|n| n.label.as_deref()).collect();
    assert_eq!(labels, ["Close", "Maximize", "Minimize"]);
    assert!(virtuals.iter().all(|n| n.role == AccessibilityRole::Button));

    // Vector icons (or Material Symbols), never 'x', '+', '-'.
    let mut text = Vec::new();
    win.render_text(rect, rect, &theme(false), &mut text);
    assert!(!text
        .iter()
        .any(|t| matches!(t.text.as_str(), "x" | "+" | "-")));
    assert!(
        text.iter()
            .filter(|t| t.icon_path.is_some() || t.material_symbol.is_some())
            .count()
            >= 3
    );

    let tb = win.titlebar_rect(rect);
    let close = win.control_rect(WindowControl::Close, tb);
    // Dragging from the X and releasing outside does not close.
    win.handle_event(
        &DomEvent::pointer_down(close.x + 4.0, close.y + 4.0, 0),
        rect,
    );
    win.handle_event(&DomEvent::pointer_up(100.0, 100.0, 0), rect);
    assert_eq!(closed.get(), 0);
    win.handle_event(
        &DomEvent::pointer_down(close.x + 4.0, close.y + 4.0, 0),
        rect,
    );
    assert_eq!(closed.get(), 0, "PointerDown alone must not close");
    win.handle_event(&DomEvent::pointer_up(close.x + 4.0, close.y + 4.0, 0), rect);
    assert_eq!(closed.get(), 1);

    // Accessible action on the virtual buttons.
    win.handle_event(&item(win.control_id(WindowControl::Maximize), true), rect);
    assert!(win.is_maximized);
    assert_eq!(win.control_label(WindowControl::Maximize), "Restore");
    win.handle_event(&item(win.control_id(WindowControl::Close), true), rect);
    assert_eq!(closed.get(), 2);

    // Keyboard: Ctrl+F9 minimizes through the global shortcut route.
    let boxes = LayoutBoxes::default();
    assert_eq!(
        win.handle_global_shortcut(&key_with(120, false, true), &boxes),
        EventResponse::Consumed
    );
    assert!(win.is_minimized);
    Ok(())
}

#[test]
fn buttons_disable_per_variant_ripple_on_press_and_expose_selection() -> Result<(), &'static str> {
    let s = theme(false);
    let r = LayoutRect::new(10.0, 10.0, 120.0, 40.0);
    for (variant, container, outline) in [
        (ButtonVariant::Filled, true, false),
        (ButtonVariant::Tonal, true, false),
        (ButtonVariant::Elevated, true, false),
        (ButtonVariant::Outlined, false, true),
        (ButtonVariant::Text, false, false),
    ] {
        let button = Md3Button::new("Off", variant).with_disabled(true);
        let (bg, _, border, _, _) = button.resolve_colors(s.scheme());
        assert_eq!(bg != Argb::TRANSPARENT, container, "{variant:?} container");
        assert_eq!(border != Argb::TRANSPARENT, outline, "{variant:?} outline");
    }
    let mut button = Md3Button::new("Ok", ButtonVariant::Filled);
    button.handle_event(&DomEvent::pointer_down(30.0, 25.0, 0), r);
    assert!(button.tick(1.0 / 60.0), "ripple expands");
    let instance = button.to_gpu_instance(r.to_array(), r.to_array(), &s);
    assert!(instance.ripple_data[2] > 0.0 && instance.ripple_data[3] > 0.0);
    assert_eq!(instance.ripple_data[0], 30.0, "absolute pixel origin");
    button.handle_event(&DomEvent::pointer_up(30.0, 25.0, 0), r);
    for _ in 0..30 {
        button.tick(1.0 / 60.0);
    }
    assert!(!button.tick(1.0 / 60.0), "ripple settles");

    let mut reduced = Md3Button::new("Ok", ButtonVariant::Filled);
    reduced.set_reduced_motion(true);
    reduced.handle_event(&DomEvent::pointer_down(30.0, 25.0, 0), r);
    assert_eq!(reduced.ripple_state().opacity, 0.0);

    let (count, on_click) = counter();
    let mut disabled = Md3Button::new("Off", ButtonVariant::Text)
        .with_disabled(true)
        .with_on_click(on_click);
    disabled.handle_event(&DomEvent::click(30.0, 25.0), r);
    disabled.handle_event(&key(13), r);
    assert_eq!(count.get(), 0);
    assert!(node(&disabled, r)?.is_disabled);

    let selected = Md3Button::new("Item", ButtonVariant::Tonal).with_selected(true);
    assert_eq!(node(&selected, r)?.selected, Some(true));
    assert_eq!(
        node(&Md3Button::new("x", ButtonVariant::Text), r)?.selected,
        None
    );
    Ok(())
}

#[test]
fn primitives_resolve_theme_roles_unless_color_is_explicit() {
    let r = LayoutRect::new(0.0, 0.0, 100.0, 16.0);
    let dark = theme(true);
    let paint = |w: &dyn Widget| {
        let mut out = Vec::new();
        w.render(r, r, &dark, &mut out);
        out[0].bg_color
    };
    let s = dark.scheme();
    assert_eq!(
        paint(&Md3Divider::horizontal_default()),
        s.outline_variant.to_linear_f32_rgba()
    );
    assert_eq!(
        paint(&Md3Badge::count_default(3)),
        s.error.to_linear_f32_rgba()
    );
    assert_eq!(
        paint(&Md3Surface::default()),
        s.surface.to_linear_f32_rgba()
    );
    let explicit = Argb::from_rgb(1, 2, 3);
    assert_eq!(
        paint(&Md3Divider::horizontal(explicit)),
        explicit.to_linear_f32_rgba()
    );
    let surface = Md3Surface {
        bg_color: Some(explicit),
        ..Default::default()
    };
    assert_eq!(paint(&surface), explicit.to_linear_f32_rgba());

    let mut text = Vec::new();
    Md3Icon::from_path(md3_icons::Md3IconPaths::HOME).render_text(r, r, &dark, &mut text);
    assert_eq!(text[0].color, s.on_surface_variant.to_linear_f32_rgba());
    let mut text = Vec::new();
    Md3Badge::count_default(7).render_text(r, r, &dark, &mut text);
    assert_eq!(text[0].color, s.on_error.to_linear_f32_rgba());
}

#[test]
fn select_is_a_combobox_whose_arrows_highlight_and_enter_commits() -> Result<(), &'static str> {
    let changes = Rc::new(Cell::new(None));
    let seen = changes.clone();
    let mut select = Md3Select::new("Edition", ["2024", "2021", "2018"])
        .with_on_change(move |selected| seen.set(selected.first().copied()));
    // Materializes the option IDs.
    select.layout(
        &mut iron_engine_ui::layout::LayoutEngine::default(),
        &CssContext::new(300.0, 400.0),
    );
    let r = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    let n = node(&select, r)?;
    assert_eq!(n.role, AccessibilityRole::ComboBox);
    assert_eq!(n.expanded, Some(false));
    assert!(select.virtual_accessibility_nodes(r).is_empty());

    select.handle_event(&key(40), r);
    assert!(select.is_open());
    assert_eq!(select.selected_index(), None, "arrow must not commit");
    assert_eq!(select.highlighted_index(), Some(0));
    select.handle_event(&key(40), r);
    assert_eq!(select.highlighted_index(), Some(1));
    let n = node(&select, r)?;
    assert_eq!(n.expanded, Some(true));
    assert_eq!(n.active_descendant, select.option_id(1));
    // The `ListBox` container the combobox controls, then its options.
    let nodes = select.virtual_accessibility_nodes(r);
    assert_eq!(nodes.len(), 4);
    assert_eq!(nodes[0].role, AccessibilityRole::ListBox);
    assert_eq!(n.controls, vec![nodes[0].id]);
    let options = &nodes[1..];
    assert!(options
        .iter()
        .all(|o| o.role == AccessibilityRole::ListBoxOption));
    select.handle_event(&key(27), r);
    assert!(!select.is_open());
    assert_eq!(select.selected_index(), None, "Esc restores");
    assert_eq!(changes.get(), None);

    select.handle_event(&key(40), r);
    select.handle_event(&key(13), r);
    assert_eq!(select.selected_index(), Some(0));
    assert_eq!(changes.get(), Some(0));
    select.handle_event(&key(13), r);
    let target = select.option_id(2).ok_or("option id")?;
    select.handle_event(&item(target, true), r);
    assert_eq!(select.selected_index(), Some(2));
    assert_eq!(changes.get(), Some(2));
    assert!(!select.is_open());

    let mut disabled = Md3Select::new("Off", ["A"]).with_disabled(true);
    disabled.handle_event(&key(40), r);
    assert!(!disabled.is_open() && disabled.selected_index().is_none());
    assert!(node(&disabled, r)?.is_disabled);
    Ok(())
}

#[test]
fn context_menu_flips_and_clamps_inside_the_viewport() {
    let viewport = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    let mut menu = Md3ContextMenu::new(vec![
        Md3MenuItem::new("a", "One"),
        Md3MenuItem::new("b", "Two"),
        Md3MenuItem::new("c", "Three"),
    ]);
    menu.show(390.0, 290.0);
    menu.place_in(LayoutRect::new(390.0, 290.0, 0.0, 0.0), viewport);
    let b = menu.bounds();
    assert!(b.y + b.height <= viewport.height, "flipped up");
    assert!(b.y < 290.0);
    assert!(b.x + b.width <= viewport.width && b.x >= 0.0, "clamped");

    // Tab context menu: opens at the point, but the overlay positions it
    // against the window viewport, not against the group.
    let mut group = DockTabGroup::new(NodeIndex(1), vec![PanelId::new("a"), PanelId::new("b")]);
    let group_rect = LayoutRect::new(300.0, 250.0, 100.0, 50.0);
    assert!(!group.overlay_uses_window_viewport());
    group.handle_event(&DomEvent::pointer_down(310.0, 270.0, 2), group_rect);
    assert!(group.context_menu.is_some());
    assert!(group.overlay_uses_window_viewport());
    let mut out = Vec::new();
    group.render_overlay(group_rect, viewport, &theme(false), &mut out);
    let painted = LayoutRect::new(
        out[0].bounds[0],
        out[0].bounds[1],
        out[0].bounds[2],
        out[0].bounds[3],
    );
    assert!(painted.y + painted.height <= viewport.height + 0.01);
    assert!(painted.x + painted.width <= viewport.width + 0.01);
}

#[test]
fn scaffold_exposes_destinations_and_activates_them_by_assistive_action() -> Result<(), &'static str>
{
    let mut scaffold = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("Home", md3_icons::Md3IconPaths::HOME, true),
        NavigationItem::new("Settings", md3_icons::Md3IconPaths::SETTINGS, false),
    ]);
    let r = LayoutRect::new(0.0, 0.0, 400.0, 600.0);
    let nodes = scaffold.virtual_accessibility_nodes(r);
    assert_eq!(nodes.len(), 2);
    // The roles of NavCore (bar, rail, drawer): Navigation + Button.
    assert!(nodes.iter().all(|n| n.role == AccessibilityRole::Button));
    assert_eq!(nodes[0].selected, Some(true));
    assert_eq!(nodes[1].selected, Some(false));
    assert_eq!(nodes[1].label.as_deref(), Some("Settings"));
    let root = node(&scaffold, r)?;
    assert_eq!(root.role, AccessibilityRole::Navigation);
    assert_eq!(root.active_descendant, scaffold.item_id(0));
    let target = scaffold.item_id(1).ok_or("item id")?;
    assert_eq!(
        scaffold.handle_event(&item(target, true), r),
        EventResponse::Consumed
    );
    assert_eq!(scaffold.selected_index(), 1);
    assert_eq!(
        scaffold.navigation_mode(r.width),
        iron_engine_ui::widgets::NavigationMode::BottomBar
    );
    Ok(())
}

/// The weekday column headers announce the whole name of the day in
/// the locale, in the grid's order; the initial ("T", "S") said nothing.
#[test]
fn date_picker_weekday_headers_announce_the_whole_name() {
    let r = LayoutRect::new(0.0, 0.0, 320.0, 360.0);
    let headers = |locale: CalendarLocale| -> Vec<String> {
        Md3DatePicker::new(2024, 2)
            .with_locale(locale)
            .virtual_accessibility_nodes(r)
            .into_iter()
            .filter(|n| n.role == AccessibilityRole::ColumnHeader)
            .filter_map(|n| n.label)
            .collect()
    };
    let en = headers(CalendarLocale::en_us().with_first_weekday(1));
    assert_eq!(en.first().map(String::as_str), Some("Monday"));
    assert_eq!(en.last().map(String::as_str), Some("Sunday"));
    let pt = headers(CalendarLocale::pt_br());
    assert_eq!(
        pt,
        [
            "domingo",
            "segunda-feira",
            "terça-feira",
            "quarta-feira",
            "quinta-feira",
            "sexta-feira",
            "sábado"
        ]
    );
    for locale in [
        CalendarLocale::de_de(),
        CalendarLocale::fr_fr(),
        CalendarLocale::es_es(),
        CalendarLocale::ja_jp(),
    ] {
        let names = headers(locale);
        assert_eq!(names.len(), 7);
        assert!(names.iter().all(|n| n.chars().count() > 1), "{names:?}");
    }
}

#[test]
fn date_picker_injects_locale_first_weekday_and_today() -> Result<(), &'static str> {
    let default = Md3DatePicker::default();
    assert!(default.selected_date.is_none(), "no fixed selection");
    assert!(default.today.is_none(), "today is injected by the app");

    let today = md3_design::motion::CalendarDate::new(2024, 2, 14);
    let picker = Md3DatePicker::new(2024, 2)
        .with_locale(CalendarLocale::en_us().with_first_weekday(1))
        .with_today(today);
    let grid = picker.get_month_grid();
    // Monday in the first column; 1 Feb 2024 was a Thursday.
    assert_eq!(grid.cells[0].day_of_week(), 1);
    assert_eq!(
        grid.cells[3],
        md3_design::motion::CalendarDate::new(2024, 2, 1)
    );
    let r = LayoutRect::new(0.0, 0.0, 320.0, 360.0);
    let nodes = picker.virtual_accessibility_nodes(r);
    let today_node = nodes
        .iter()
        .find(|n| n.description.as_deref() == Some("Today"))
        .ok_or("today node")?;
    // The long form of the locale, not the numeric short date.
    assert_eq!(today_node.label.as_deref(), Some("February 14, 2024"));
    assert!(nodes
        .iter()
        .any(|n| n.label.as_deref() == Some("Previous month")));
    let mut text = Vec::new();
    picker.render_text(r, r, &theme(false), &mut text);
    assert!(text.iter().any(|t| t.text.starts_with("February")));
    assert_eq!(node(&picker, r)?.label.as_deref(), Some("Date"));
    // pt-BR is still available explicitly.
    let pt = Md3DatePicker::new(2024, 2).with_locale(CalendarLocale::pt_br());
    assert_eq!(
        pt.locale.format_date(today),
        "14/02/2024",
        "pt-BR dd/mm/yyyy"
    );
    Ok(())
}

#[test]
fn singular_transform_still_delivers_keyboard_focus_and_blur() {
    let (count, on_click) = counter();
    let button = Md3Button::new("Inside", ButtonVariant::Filled).with_on_click(on_click);
    let id = button.id();
    let mut transform = Md3Transform::new(Affine2::scale(0.0, 0.0), button);
    let r = LayoutRect::new(0.0, 0.0, 100.0, 40.0);
    for kind in [DomEventKind::Focus, DomEventKind::Blur] {
        assert_ne!(
            transform.dispatch_event_to_target(id, &DomEvent::new(kind), r),
            EventResponse::Ignored
        );
    }
    transform.dispatch_event_to_target(id, &key(13), r);
    assert_eq!(count.get(), 1, "keyboard reaches content");
    assert_eq!(
        transform.dispatch_event_to_target(id, &DomEvent::click(10.0, 10.0), r),
        EventResponse::Ignored,
        "pointer needs an invertible matrix"
    );
}

#[test]
fn carousel_trackpad_swipe_advances_exactly_one_page() {
    let controller = CarouselController::default();
    let pages: Vec<Box<dyn Widget>> = (0..5)
        .map(|i| Box::new(Md3Text::new(format!("{i}"))) as Box<dyn Widget>)
        .collect();
    let mut carousel = Md3Carousel::new(pages, controller.clone());
    let r = LayoutRect::new(0.0, 0.0, 300.0, 200.0);
    let id = carousel.id();
    let wheel = DomEvent::with_coords(
        DomEventKind::Wheel {
            delta_x: -4.0,
            delta_y: 0.0,
        },
        10.0,
        10.0,
    );
    for _ in 0..30 {
        carousel.dispatch_event_to_target(id, &wheel, r);
    }
    assert_eq!(controller.selected(), 1);
    // End of the gesture (silence > 150 ms): the next gesture advances again.
    for _ in 0..20 {
        carousel.tick(1.0 / 60.0);
    }
    for _ in 0..30 {
        carousel.dispatch_event_to_target(id, &wheel, r);
    }
    assert_eq!(controller.selected(), 2);
}

#[test]
fn tab_bar_exposes_tabs_and_is_keyboard_operable() -> Result<(), &'static str> {
    let a = PanelId::new("a");
    let b = PanelId::new("b");
    let mut group = DockTabGroup::new(NodeIndex(1), vec![a.clone(), b.clone()]);
    group.set_title(a.clone(), "File");
    group.set_title(b.clone(), "Output");
    let r = LayoutRect::new(0.0, 0.0, 400.0, 300.0);
    assert!(group.is_focusable());
    let root = node(&group, r)?;
    assert_eq!(root.role, AccessibilityRole::TabList);
    assert_eq!(root.active_descendant, Some(group.tab_semantic_ids(&a).0));
    // Two tab groups of a dock are told apart by their first tab.
    assert_eq!(root.label.as_deref(), Some("Tabs: File"));
    let nodes = group.virtual_accessibility_nodes(r);
    let tabs: Vec<_> = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::Tab)
        .collect();
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0].label.as_deref(), Some("File"));
    assert_eq!(tabs[0].selected, Some(true));
    assert_eq!(tabs[1].selected, Some(false));
    assert!(nodes
        .iter()
        .any(|n| n.label.as_deref() == Some("Close Output")));

    // Keys only act when the bar is focused.
    group.handle_event(&key(39), r);
    assert_eq!(group.active_tab.as_ref(), Some(&a));
    group.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    assert!(group.is_bar_focused() && node(&group, r)?.is_focused);
    group.handle_event(&key(39), r);
    assert_eq!(group.active_tab.as_ref(), Some(&b));
    assert_eq!(group.pending_action, Some(TabAction::Select(b.clone())));
    group.handle_event(&key(46), r);
    assert_eq!(group.pending_action, Some(TabAction::Close(b.clone())));
    group.handle_event(&key_with(121, true, false), r);
    assert!(group.context_menu.is_some(), "Shift+F10 opens the menu");
    group.context_menu = None;

    // Accessible actions: select a tab and request close (with the workspace's veto).
    let (tab_a, close_a) = group.tab_semantic_ids(&a);
    group.handle_event(&item(tab_a, true), r);
    assert_eq!(group.active_tab.as_ref(), Some(&a));
    group.handle_event(&item(close_a, true), r);
    assert_eq!(group.pending_action, Some(TabAction::Close(a.clone())));
    assert!(group.tabs.contains(&a), "the group never closes by itself");
    group.handle_event(&DomEvent::new(DomEventKind::Blur), r);
    assert!(!group.is_bar_focused());
    Ok(())
}

#[cfg(feature = "native-accessibility")]
#[test]
fn native_bridge_maps_new_roles_and_typed_states() -> Result<(), &'static str> {
    let root_id = WidgetId::next();
    let r = LayoutRect::new(0.0, 0.0, 10.0, 10.0);
    let mut tree = AccessibilityTree::new();
    tree.insert_node(
        AccessibleNode::new(root_id, AccessibilityRole::Group, r),
        None,
    );
    let heading = WidgetId::next();
    let combo = WidgetId::next();
    let check = WidgetId::next();
    let status = WidgetId::next();
    tree.insert_node(
        AccessibleNode::new(heading, AccessibilityRole::Heading, r).with_level(2),
        Some(root_id),
    );
    tree.insert_node(
        AccessibleNode::new(combo, AccessibilityRole::ComboBox, r).with_expanded(true),
        Some(root_id),
    );
    // A textual `value` no longer decides the state: only `toggled`.
    tree.insert_node(
        AccessibleNode::new(check, AccessibilityRole::CheckBox, r)
            .with_value("checked")
            .with_toggled(AccessibleToggled::Mixed),
        Some(root_id),
    );
    tree.insert_node(
        AccessibleNode::new(status, AccessibilityRole::Status, r)
            .with_live(iron_engine_ui::core::accessibility::AccessibleLive::Polite),
        Some(root_id),
    );
    let update = tree.to_accesskit(1.0).ok_or("update")?;
    let find = |id: WidgetId| {
        update
            .nodes
            .iter()
            .find(|(n, _)| n.0 == id.0)
            .map(|(_, n)| n)
            .ok_or("node")
    };
    assert_eq!(find(root_id)?.role(), accesskit::Role::Group);
    assert_eq!(find(heading)?.role(), accesskit::Role::Heading);
    assert_eq!(find(heading)?.level(), Some(2));
    assert_eq!(find(combo)?.is_expanded(), Some(true));
    assert!(find(combo)?.supports_action(accesskit::Action::Click));
    assert_eq!(find(check)?.toggled(), Some(accesskit::Toggled::Mixed));
    assert_eq!(find(status)?.live(), Some(accesskit::Live::Polite));
    Ok(())
}

#[cfg(feature = "native-accessibility")]
#[test]
fn oversized_grapheme_drops_only_its_own_text_run() -> Result<(), &'static str> {
    let field = WidgetId::next();
    let (first, second) = (WidgetId::next(), WidgetId::next());
    // One grapheme with more than 255 bytes (base + 200 combining marks).
    let huge: String = std::iter::once('a')
        .chain(std::iter::repeat_n('\u{301}', 200))
        .collect();
    let value = format!("ok\n{huge}");
    let r = LayoutRect::new(0.0, 0.0, 200.0, 40.0);
    let mut n = AccessibleNode::new(field, AccessibilityRole::TextField, r);
    n.text = Some(AccessibleText {
        run: first,
        value,
        anchor: 4,
        focus: 4,
        readonly: false,
        line_runs: vec![first, second],
        geometry: Vec::new(),
        anchor_affinity: CaretAffinity::Leading,
        focus_affinity: CaretAffinity::Leading,
    });
    let mut tree = AccessibilityTree::new();
    tree.insert_node(n, None);
    let update = tree.to_accesskit(1.0).ok_or("update")?;
    let runs: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::TextRun)
        .map(|(id, _)| id.0)
        .collect();
    assert_eq!(runs, vec![first.0], "the valid line keeps its run");
    let field_node = update
        .nodes
        .iter()
        .find(|(id, _)| id.0 == field.0)
        .map(|(_, n)| n)
        .ok_or("field")?;
    let selection = field_node.text_selection().ok_or("selection")?;
    assert_eq!(
        selection.focus.node.0, first.0,
        "anchored to an emitted run"
    );
    Ok(())
}

#[test]
fn heading_text_and_selectable_tile_expose_typed_semantics() -> Result<(), &'static str> {
    let r = LayoutRect::new(0.0, 0.0, 100.0, 20.0);
    let heading = Md3Text::new("Selection").with_heading_level(2);
    let n = node(&heading, r)?;
    assert_eq!(n.role, AccessibilityRole::Heading);
    assert_eq!(n.level, Some(2));
    assert_eq!(
        node(&Md3Text::new("x"), r)?.role,
        AccessibilityRole::StaticText
    );
    let tile = Md3SelectableTile::new("Item").with_selected_when(|| true);
    assert_eq!(node(&tile, r)?.selected, Some(true));
    let menu = Md3MenuButton::new("Actions", vec![Md3MenuItem::new("a", "A")]);
    assert_eq!(node(&menu, r)?.expanded, Some(false));
    Ok(())
}

/// End-to-end native action: virtual buttons of a non-focusable owner (MDI
/// title bar) and of a focusable owner (tab bar) can be activated.
#[cfg(feature = "native-accessibility")]
#[test]
fn native_click_reaches_mdi_and_tab_virtual_buttons() -> Result<(), &'static str> {
    use accesskit::{Action, ActionRequest, NodeId, TreeId};
    use iron_engine_ui::core::{
        interaction::InteractionManager, native_accessibility::dispatch_action,
        widget::RenderOutput,
    };
    let click = |id: WidgetId| ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: NodeId(id.0),
        data: None,
    };
    let draw = |root: &mut Box<dyn Widget>| {
        let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            LayoutBoxes::default(),
        );
        render_widget_tree(
            root,
            &mut iron_engine_ui::layout::LayoutEngine::default(),
            &CssContext::new(640.0, 480.0),
            &ThemeManager::default(),
            640.0,
            480.0,
            &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
        );
        (hits, boxes)
    };

    let (closed, on_close) = counter();
    let win = Md3InternalWindow::new("Janela", 0.0, 0.0, 320.0, 240.0)
        .with_child(Md3Text::new("Content"))
        .with_on_close(on_close);
    let close = win.control_id(WindowControl::Close);
    let mut root: Box<dyn Widget> = Box::new(win);
    let (hits, boxes) = draw(&mut root);
    let mut manager = InteractionManager::default();
    assert!(dispatch_action(
        &click(close),
        &mut root,
        &mut manager,
        &hits,
        &boxes
    ));
    assert_eq!(closed.get(), 1);
    assert_eq!(manager.focused_widget, None, "chrome never takes focus");

    let a = PanelId::new("a");
    let b = PanelId::new("b");
    let group = DockTabGroup::new(NodeIndex(1), vec![a.clone(), b.clone()]);
    let (tab_b, _) = group.tab_semantic_ids(&b);
    let group_id = group.id();
    let mut root: Box<dyn Widget> = Box::new(group);
    let (hits, boxes) = draw(&mut root);
    let tree = AccessibilityTree::build_from_tree(root.as_ref(), &boxes);
    assert_eq!(tree.virtual_owners.get(&tab_b), Some(&group_id));
    assert!(dispatch_action(
        &click(tab_b),
        &mut root,
        &mut manager,
        &hits,
        &boxes
    ));
    let group = root
        .downcast_ref::<iron_engine_ui::docking::DockTabGroup>()
        .ok_or("group")?;
    assert_eq!(group.active_tab.as_ref(), Some(&b));
    assert_eq!(manager.focused_widget, Some(group_id));
    Ok(())
}

/// A screen reader activating an
/// open select's combobox through AccessKit chose the option at the middle
/// of the grown box. The activation lands on the node's own middle (the
/// header), as on the web and MCP paths: it closes and chooses nothing.
#[cfg(feature = "native-accessibility")]
#[test]
fn native_click_on_an_open_select_closes_it_without_choosing() {
    use accesskit::{Action, ActionRequest, NodeId, TreeId};
    use iron_engine_ui::core::{
        interaction::InteractionManager, native_accessibility::dispatch_action,
        widget::RenderOutput,
    };
    use iron_engine_ui::widgets::Md3Select;
    let click = |id: WidgetId| ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: NodeId(id.0),
        data: None,
    };
    let draw = |root: &mut Box<dyn Widget>| {
        let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            LayoutBoxes::default(),
        );
        render_widget_tree(
            root,
            &mut iron_engine_ui::layout::LayoutEngine::default(),
            &CssContext::new(400.0, 600.0),
            &ThemeManager::default(),
            400.0,
            600.0,
            &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
        );
        (hits, boxes)
    };
    let changes = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = changes.clone();
    let select = Md3Select::new("Animation", ["None", "Fade", "Slide", "Zoom", "Typewriter"])
        .with_on_change(move |selected| log.borrow_mut().extend_from_slice(selected));
    let id = select.id();
    let mut root: Box<dyn Widget> = Box::new(select);
    let mut manager = InteractionManager::default();
    let (hits, boxes) = draw(&mut root);
    assert!(
        dispatch_action(&click(id), &mut root, &mut manager, &hits, &boxes),
        "opens"
    );
    let (hits, boxes) = draw(&mut root);
    assert!(
        dispatch_action(&click(id), &mut root, &mut manager, &hits, &boxes),
        "closes"
    );
    assert!(
        changes.borrow().is_empty(),
        "no option chosen: {:?}",
        changes.borrow()
    );
}

/// A disabled button takes its container and content opacities from
/// the theme's state layers (12% and 38% by default), as its hover and press
/// already do. They were the literals 31 and 97 of 255.
#[test]
fn a_disabled_button_follows_the_state_layers_of_the_theme() {
    use iron_engine_ui::design::tokens::StateLayerOpacity;
    let scheme = *theme(false).scheme();
    let mut button = Md3Button::new("Off", ButtonVariant::Filled).with_disabled(true);
    let (container, content, ..) = button.resolve_colors(&scheme);
    assert_eq!(
        (container.a(), content.a()),
        (31, 97),
        "the Material defaults"
    );
    let layers = StateLayerOpacity {
        disabled_container: 0.2,
        disabled_content: 0.5,
        ..StateLayerOpacity::DEFAULT
    };
    let mut engine = iron_engine_ui::layout::LayoutEngine::new();
    let ctx = CssContext::new(400.0, 300.0).with_state_layers(layers);
    button.layout(&mut engine, &ctx);
    let (container, content, ..) = button.resolve_colors(&scheme);
    assert_eq!((container.a(), content.a()), (51, 128));
}

/// In a touch window the title bar buttons of an internal window take
/// 48 dp cells (the drawn circle stays 26 dp); with a pointer they keep
/// their 26 dp, above the 24 dp minimum.
#[test]
fn window_buttons_take_48_dp_cells_in_a_touch_window() -> Result<(), String> {
    let side = |width: f32| -> Result<(LayoutRect, LayoutRect), String> {
        let mut win = Md3InternalWindow::new("Inspetor", 0.0, 0.0, 320.0, 240.0);
        let mut engine = iron_engine_ui::layout::engine::LayoutEngine::default();
        let _ = Widget::layout(&mut win, &mut engine, &CssContext::new(width, 600.0));
        let rect = LayoutRect::new(0.0, 0.0, 320.0, 240.0);
        let node = win
            .virtual_accessibility_nodes(rect)
            .into_iter()
            .find(|n| n.label.as_deref() == Some("Close"))
            .ok_or("close")?;
        let tb = win.titlebar_rect(rect);
        Ok((node.bounds, win.control_rect(WindowControl::Close, tb)))
    };
    let (target, drawn) = side(1200.0)?;
    assert!(target.width >= 24.0, "pointer {target:?}");
    assert_eq!(drawn.width, 26.0);
    let (target, drawn) = side(400.0)?;
    assert!(
        target.width >= 48.0 && target.height >= 48.0,
        "touch {target:?}"
    );
    assert_eq!(drawn.width, 26.0, "the drawing keeps its size");
    Ok(())
}

/// Outside a touch window a finger gets the whole height of the title bar on
/// each button; a mouse there drags the window. The accessible rectangle does
/// not depend on the pointer.
#[test]
fn a_finger_presses_a_window_button_over_the_bar_height() {
    use iron_engine_ui::js::events::set_pointer_is_touch;
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 240.0);
    let press = |finger: bool| {
        set_pointer_is_touch(finger);
        let (closed, on_close) = counter();
        let mut win =
            Md3InternalWindow::new("Inspetor", 0.0, 0.0, 320.0, 240.0).with_on_close(on_close);
        let tb = win.titlebar_rect(rect);
        let close = win.control_rect(WindowControl::Close, tb);
        let (x, y) = (close.x + close.width * 0.5, tb.y + 3.0);
        assert!(y < close.y, "above the drawn circle");
        win.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
        let dragging = win.is_dragging;
        win.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
        let node = win
            .virtual_accessibility_nodes(rect)
            .first()
            .map(|n| n.bounds);
        set_pointer_is_touch(false);
        assert_eq!(node, Some(close));
        (closed.get(), dragging)
    };
    assert_eq!(press(true), (1, false));
    assert_eq!(press(false), (0, true));
}

/// Outside a touch window the circles are 30 dp apart: a finger presses each
/// one up to halfway to the next, the last one up to the end of the bar and
/// the first one 24 dp from its center into the title. A mouse keeps the
/// circles.
#[test]
fn a_finger_between_window_buttons_presses_the_nearest() {
    use iron_engine_ui::js::events::set_pointer_is_touch;
    let rect = LayoutRect::new(0.0, 0.0, 320.0, 240.0);
    let pressed = |finger: bool, x: f32| {
        set_pointer_is_touch(finger);
        let (closed, on_close) = counter();
        let mut win =
            Md3InternalWindow::new("Inspetor", 0.0, 0.0, 320.0, 240.0).with_on_close(on_close);
        let y = win.titlebar_rect(rect).height * 0.5;
        win.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
        win.handle_event(&DomEvent::pointer_up(x, y, 0), rect);
        set_pointer_is_touch(false);
        (win.is_minimized, win.is_maximized, closed.get())
    };
    let none = (false, false, 0);
    let (minimize, maximize, close) = ((true, false, 0), (false, true, 0), (false, false, 1));
    // The centers are at 241, 271 and 301.
    for (x, finger, mouse) in [
        (216.0, none, none),
        (218.0, minimize, none),
        (255.0, minimize, none),
        (257.0, maximize, none),
        (285.0, maximize, none),
        (287.0, close, none),
        (301.0, close, close),
        (319.0, close, none),
    ] {
        assert_eq!(pressed(true, x), finger, "finger at {x}");
        assert_eq!(pressed(false, x), mouse, "mouse at {x}");
    }
}
