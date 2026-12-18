//! Tiered menus (`Md3TieredMenu`, static and popup), panel
//! menu (`Md3PanelMenu`, over the accordion engine) and mega menu
//! (`Md3MegaMenu`). Each variant reacts to the keyboard like the menu bar.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleToggled};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3MegaMenu, Md3MenuBar, Md3PanelMenu, Md3TieredMenu, MegaMenuCategory, MegaMenuColumn,
    MenuModel, PanelMenuSection, SAFE_TRIANGLE_DELAY_S,
};

fn tree() -> Vec<Md3MenuItem> {
    vec![
        Md3MenuItem::new("new", "&New"),
        Md3MenuItem::new("share", "&Share").with_submenu(vec![
            Md3MenuItem::new("mail", "Email"),
            Md3MenuItem::new("social", "&Networks").with_submenu(vec![
                Md3MenuItem::new("site", "Website"),
                Md3MenuItem::new("more", "&More").with_submenu(vec![
                    Md3MenuItem::new("a", "Alpha"),
                    Md3MenuItem::new("b", "Beta"),
                ]),
            ]),
        ]),
        Md3MenuItem::separator(),
        Md3MenuItem::checkbox("pin", "&Pin", false),
        Md3MenuItem::new("del", "Delete").disabled(),
        Md3MenuItem::new("quit", "&Quit"),
    ]
}

fn log() -> (Rc<RefCell<Vec<String>>>, impl Fn(&str) + 'static) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    (log, move |id: &str| sink.borrow_mut().push(id.to_owned()))
}

fn press(w: &mut dyn Widget, rect: LayoutRect, code: KeyCode) -> EventResponse {
    w.handle_event(&key(code.vk()), rect)
}

fn focus(w: &mut dyn Widget) {
    w.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
}

#[test]
fn tiered_menu_static_reacts_to_the_keyboard_like_the_menu_bar() -> Result<(), String> {
    let (actions, cb) = log();
    let mut menu = Md3TieredMenu::new(tree()).with_on_action(cb);
    let rect = std_layout(&mut menu, 600.0)?;
    focus(&mut menu);
    assert_eq!(
        menu.active_label().as_deref(),
        Some("New"),
        "focus lights the first"
    );
    press(&mut menu, rect, KeyCode::ArrowUp);
    assert_eq!(
        menu.active_label().as_deref(),
        Some("Quit"),
        "Up wraps around"
    );
    press(&mut menu, rect, KeyCode::ArrowUp);
    assert_eq!(
        menu.active_label().as_deref(),
        Some("Pin"),
        "skips the disabled one"
    );
    press(&mut menu, rect, KeyCode::Home);
    press(&mut menu, rect, KeyCode::ArrowDown);
    // Three submenu levels by keyboard only.
    press(&mut menu, rect, KeyCode::ArrowRight);
    assert_eq!(
        (menu.open_depth(), menu.active_label().as_deref()),
        (2, Some("Email"))
    );
    press(&mut menu, rect, KeyCode::End);
    press(&mut menu, rect, KeyCode::ArrowRight);
    press(&mut menu, rect, KeyCode::End);
    press(&mut menu, rect, KeyCode::Enter);
    assert_eq!(
        (menu.open_depth(), menu.active_label().as_deref()),
        (4, Some("Alpha"))
    );
    press(&mut menu, rect, KeyCode::Escape);
    press(&mut menu, rect, KeyCode::ArrowLeft);
    press(&mut menu, rect, KeyCode::ArrowLeft);
    assert_eq!(
        (menu.open_depth(), menu.active_label().as_deref()),
        (1, Some("Share"))
    );
    // Escape and Left on the static list belong to the page.
    assert_eq!(
        press(&mut menu, rect, KeyCode::Escape),
        EventResponse::Ignored
    );
    assert_eq!(
        press(&mut menu, rect, KeyCode::ArrowLeft),
        EventResponse::Ignored
    );
    // Mnemonic toggles the checkbox; type-ahead moves.
    press(&mut menu, rect, KeyCode::P);
    assert!(menu.is_checked("pin"));
    press(&mut menu, rect, KeyCode::D);
    assert_eq!(
        menu.active_label().as_deref(),
        Some("Pin"),
        "Delete is disabled"
    );
    press(&mut menu, rect, KeyCode::N);
    press(&mut menu, rect, KeyCode::Enter);
    assert_eq!(actions.borrow().as_slice(), ["pin", "new", "new"]);
    assert_eq!(menu.open_depth(), 1, "the static list stays visible");
    Ok(())
}

#[test]
fn tiered_menu_popup_opens_from_its_button_and_closes_on_activation() -> Result<(), String> {
    let (actions, cb) = log();
    let mut menu = Md3TieredMenu::popup("Actions", tree()).with_on_action(cb);
    let rect = std_layout(&mut menu, 600.0)?;
    focus(&mut menu);
    assert!(!menu.is_open());
    press(&mut menu, rect, KeyCode::ArrowUp);
    assert_eq!(menu.active_label().as_deref(), Some("Quit"));
    press(&mut menu, rect, KeyCode::Escape);
    assert!(!menu.is_open(), "Escape closes the popup");
    press(&mut menu, rect, KeyCode::Enter);
    press(&mut menu, rect, KeyCode::ArrowDown);
    press(&mut menu, rect, KeyCode::ArrowRight);
    press(&mut menu, rect, KeyCode::Enter);
    assert_eq!(actions.borrow().as_slice(), ["mail"]);
    assert!(!menu.is_open());
    let a11y = A11yQuery::of_widget(&menu, rect);
    a11y.assert_tree_valid()?;
    let button = a11y.by_role(AccessibilityRole::Button);
    assert_eq!(button.len(), 1);
    assert_eq!(button[0].expanded, Some(false));
    Ok(())
}

#[test]
fn tiered_menu_three_levels_fit_and_the_safe_triangle_waits() -> Result<(), String> {
    let menu = Md3TieredMenu::new(tree());
    let mut root: Box<dyn Widget> = Box::new(menu);
    let (w, h) = (420.0, 300.0);
    let frame = Frame::draw(&mut root, w, h);
    let rect = *frame.boxes.get(&root.id()).ok_or("no box")?;
    let menu = root
        .as_any_mut()
        .downcast_mut::<Md3TieredMenu>()
        .ok_or("type")?;
    focus(menu);
    press(menu, rect, KeyCode::ArrowDown);
    press(menu, rect, KeyCode::ArrowRight);
    press(menu, rect, KeyCode::End);
    press(menu, rect, KeyCode::ArrowRight);
    press(menu, rect, KeyCode::End);
    press(menu, rect, KeyCode::ArrowRight);
    assert_eq!(menu.open_depth(), 4);
    Frame::draw(&mut root, w, h);
    let menu = root
        .as_any()
        .downcast_ref::<Md3TieredMenu>()
        .ok_or("type")?;
    for r in menu.menu_rects() {
        assert!(
            r.x >= -0.5 && r.y >= -0.5 && r.x + r.width <= w + 0.5 && r.y + r.height <= h + 0.5,
            "{r:?} outside the window {w}x{h}"
        );
    }

    // Pointer: hover opens, moving toward the submenu over another item waits.
    let mut menu = Md3TieredMenu::new(tree());
    let rect = std_layout(&mut menu, 600.0)?;
    let mut root: Box<dyn Widget> = Box::new(menu);
    Frame::draw(&mut root, 900.0, 700.0);
    let menu = root
        .as_any_mut()
        .downcast_mut::<Md3TieredMenu>()
        .ok_or("type")?;
    let first = menu.menu_rects()[0];
    let mut y = first.y + 2.0;
    while menu.open_depth() < 2 && y < first.y + first.height {
        menu.handle_event(&DomEvent::pointer_move(first.x + 20.0, y), rect);
        y += 4.0;
    }
    assert_eq!(menu.open_depth(), 2, "hover opens Share");
    let sub = menu.menu_rects()[1];
    menu.handle_event(&DomEvent::pointer_move(first.x + 21.0, y), rect);
    menu.handle_event(&DomEvent::pointer_move(sub.x - 4.0, y + 70.0), rect);
    assert_eq!(menu.open_depth(), 2, "safe triangle");
    let frames = (SAFE_TRIANGLE_DELAY_S / FRAME).ceil() as usize + 2;
    assert!(menu.tick(FRAME));
    for _ in 0..frames {
        menu.tick(FRAME);
    }
    assert_eq!(menu.open_depth(), 1);
    assert_idle(menu, rect)?;
    Ok(())
}

#[test]
fn tiered_menu_accessibility_roles() -> Result<(), String> {
    let mut menu = Md3TieredMenu::new(tree());
    let rect = std_layout(&mut menu, 600.0)?;
    focus(&mut menu);
    press(&mut menu, rect, KeyCode::ArrowDown);
    press(&mut menu, rect, KeyCode::ArrowRight);
    let a11y = A11yQuery::of_widget(&menu, rect);
    a11y.assert_tree_valid()?;
    assert_eq!(
        a11y.by_role(AccessibilityRole::Menu).len(),
        2,
        "the list and the submenu"
    );
    let check = a11y.by_role(AccessibilityRole::MenuItemCheckBox);
    assert_eq!(check.len(), 1);
    assert_eq!(check[0].toggled, Some(AccessibleToggled::False));
    let share = a11y.by_label("Share").ok_or("no item")?;
    assert_eq!(share.expanded, Some(true));
    let active = a11y
        .active_descendant_of(menu.id())
        .ok_or("no active item")?;
    assert_eq!(active.label.as_deref(), Some("Email"));
    Ok(())
}

fn sections() -> Vec<PanelMenuSection> {
    vec![
        PanelMenuSection::new(
            "Files",
            vec![
                Md3MenuItem::new("docs", "&Documents"),
                Md3MenuItem::new("img", "&Images").with_submenu(vec![
                    Md3MenuItem::new("raw", "RAW"),
                    Md3MenuItem::new("jpg", "JPG"),
                ]),
            ],
        )
        .with_expanded(true),
        PanelMenuSection::new(
            "Account",
            vec![
                Md3MenuItem::new("profile", "&Profile"),
                Md3MenuItem::new("logout", "&Sign out"),
            ],
        ),
    ]
}

#[test]
fn panel_menu_reuses_the_accordion_and_the_menu_keyboard() -> Result<(), String> {
    let (actions, cb) = log();
    let panel = Md3PanelMenu::new(sections()).with_on_action(cb);
    let headers = panel.accordion().header_ids().to_vec();
    let lists = panel.menu_ids().to_vec();
    assert!(panel.accordion().is_expanded(0) && !panel.accordion().is_expanded(1));
    let mut root: Box<dyn Widget> = Box::new(panel);
    let frame = Frame::draw(&mut root, 600.0, 600.0);
    let mut im = InteractionManager::new();
    // Tab: first header, then the open section's list.
    im.dispatch_keyboard_event(&key(9), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(im.focused_widget, Some(headers[0]));
    // APG accordion: Down moves to the next header.
    im.dispatch_keyboard_event(
        &key(KeyCode::ArrowDown.vk()),
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert_eq!(im.focused_widget, Some(headers[1]));
    im.dispatch_keyboard_event(
        &key(KeyCode::Enter.vk()),
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    let panel = root.as_any().downcast_ref::<Md3PanelMenu>().ok_or("type")?;
    assert!(panel.accordion().is_expanded(1), "Enter opens the section");
    settle(root.as_mut());
    let frame = Frame::draw(&mut root, 600.0, 600.0);
    im.set_keyboard_focus(Some(lists[0]), &mut root, &frame.boxes);
    // Inside a section: the tiered menu keyboard.
    for code in [
        KeyCode::ArrowDown,
        KeyCode::ArrowRight,
        KeyCode::ArrowDown,
        KeyCode::Enter,
    ] {
        im.dispatch_keyboard_event(&key(code.vk()), &mut root, &frame.hits, &frame.boxes);
    }
    im.set_keyboard_focus(Some(lists[1]), &mut root, &frame.boxes);
    im.dispatch_keyboard_event(&key(KeyCode::S.vk()), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(actions.borrow().as_slice(), ["jpg", "logout"]);
    let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
    a11y.assert_tree_valid()?;
    assert!(a11y.by_role(AccessibilityRole::Menu).len() >= 2);
    assert!(a11y.by_label("Profile").is_some());
    settle(root.as_mut());
    assert!(!root.tick(FRAME), "at rest");
    Ok(())
}

fn categories() -> Vec<MegaMenuCategory> {
    vec![
        MegaMenuCategory::new(
            "&Products",
            vec![
                MegaMenuColumn::new(
                    "Hardware",
                    vec![
                        Md3MenuItem::new("laptop", "Notebooks"),
                        Md3MenuItem::new("desk", "Desktops"),
                        Md3MenuItem::new("mon", "Monitors").disabled(),
                        Md3MenuItem::new("acc", "Accessories"),
                    ],
                ),
                MegaMenuColumn::new(
                    "Software",
                    vec![
                        Md3MenuItem::new("os", "Systems"),
                        Md3MenuItem::new("office", "Office"),
                    ],
                ),
                MegaMenuColumn::new(
                    "Services",
                    vec![
                        Md3MenuItem::new("cloud", "Cloud"),
                        Md3MenuItem::checkbox("support", "Support 24h", false),
                    ],
                ),
            ],
        ),
        MegaMenuCategory::new(
            "&Company",
            vec![MegaMenuColumn::new(
                "About",
                vec![
                    Md3MenuItem::new("team", "Team"),
                    Md3MenuItem::new("jobs", "Careers"),
                ],
            )],
        ),
    ]
}

#[test]
fn mega_menu_columns_react_to_the_keyboard_like_the_menu_bar() -> Result<(), String> {
    let (actions, cb) = log();
    let mut mega = Md3MegaMenu::new(categories()).with_on_action(cb);
    let rect = std_layout(&mut mega, 900.0)?;
    focus(&mut mega);
    press(&mut mega, rect, KeyCode::ArrowRight);
    assert_eq!(mega.focused_title(), 1);
    press(&mut mega, rect, KeyCode::ArrowRight);
    assert_eq!(mega.focused_title(), 0, "wraps around");
    press(&mut mega, rect, KeyCode::ArrowDown);
    assert_eq!(
        (mega.open_category(), mega.cursor()),
        (Some(0), Some((0, 0)))
    );
    press(&mut mega, rect, KeyCode::ArrowDown);
    press(&mut mega, rect, KeyCode::ArrowDown);
    assert_eq!(
        mega.active_label().as_deref(),
        Some("Accessories"),
        "skips the disabled one"
    );
    press(&mut mega, rect, KeyCode::ArrowDown);
    assert_eq!(
        mega.active_label().as_deref(),
        Some("Notebooks"),
        "the column wraps around"
    );
    press(&mut mega, rect, KeyCode::End);
    press(&mut mega, rect, KeyCode::ArrowRight);
    assert_eq!(
        mega.cursor(),
        Some((1, 1)),
        "Right goes to the next column, nearest row"
    );
    press(&mut mega, rect, KeyCode::ArrowRight);
    press(&mut mega, rect, KeyCode::ArrowRight);
    assert_eq!(
        (mega.open_category(), mega.active_label().as_deref()),
        (Some(1), Some("Team")),
        "in the last column, Right goes to the next category"
    );
    press(&mut mega, rect, KeyCode::ArrowLeft);
    assert_eq!(
        mega.open_category(),
        Some(0),
        "Left in the first column goes back"
    );
    press(&mut mega, rect, KeyCode::Escape);
    assert_eq!(mega.open_category(), None);
    press(&mut mega, rect, KeyCode::ArrowUp);
    assert_eq!(mega.active_label().as_deref(), Some("Accessories"));
    press(&mut mega, rect, KeyCode::C);
    assert_eq!(mega.active_label().as_deref(), Some("Cloud"), "type-ahead");
    press(&mut mega, rect, KeyCode::ArrowDown);
    press(&mut mega, rect, KeyCode::Enter);
    assert!(mega.is_checked("support"));
    assert_eq!(actions.borrow().as_slice(), ["support"]);
    assert_eq!(mega.open_category(), None);
    // Mnemonic on the titles.
    press(&mut mega, rect, KeyCode::C);
    assert_eq!(mega.open_category(), Some(1));
    Ok(())
}

#[test]
fn mega_menu_overlay_fits_and_exposes_groups() -> Result<(), String> {
    for case in matrix() {
        let mut mega = Md3MegaMenu::new(categories());
        layout(&mut mega, 700.0, case.metrics)?;
        focus(&mut mega);
        press(
            &mut mega,
            LayoutRect::new(0.0, 0.0, 700.0, 48.0),
            KeyCode::ArrowDown,
        );
        let mut root: Box<dyn Widget> = Box::new(mega);
        let theme = ThemeManager::default();
        let frame = Frame::draw_with(&mut root, 700.0, 500.0, &theme);
        assert!(!frame.overlay_instances.is_empty(), "{case:?}");
        let mega = root.as_any().downcast_ref::<Md3MegaMenu>().ok_or("type")?;
        let panel = mega.panel_rect().ok_or("no panel")?;
        assert!(
            panel.x >= -0.5 && panel.x + panel.width <= 700.5 && panel.y + panel.height <= 500.5,
            "{case:?}: {panel:?}"
        );
        let a11y = A11yQuery::of_frame(root.as_ref(), &frame);
        a11y.assert_tree_valid()?;
        assert_eq!(a11y.by_role(AccessibilityRole::Group).len(), 3, "{case:?}");
        assert_eq!(a11y.by_role(AccessibilityRole::MenuItemCheckBox).len(), 1);
    }
    let mut mega = Md3MegaMenu::new(categories());
    let rect = std_layout(&mut mega, 900.0)?;
    assert_idle(&mut mega, rect)?;
    Ok(())
}

#[test]
fn mega_menu_pointer_switches_categories_and_activates() -> Result<(), String> {
    let (actions, cb) = log();
    let mega = Md3MegaMenu::new(categories()).with_on_action(cb);
    let mut root: Box<dyn Widget> = Box::new(mega);
    let frame = Frame::draw(&mut root, 900.0, 600.0);
    let rect = *frame.boxes.get(&root.id()).ok_or("no box")?;
    let mega = root
        .as_any_mut()
        .downcast_mut::<Md3MegaMenu>()
        .ok_or("type")?;
    let titles = mega.title_rects(rect);
    let (x0, y0) = center(titles[0]);
    click(mega, rect, x0, y0);
    assert_eq!(mega.open_category(), Some(0));
    let (x1, y1) = center(titles[1]);
    mega.handle_event(&DomEvent::pointer_move(x1, y1), rect);
    assert_eq!(
        mega.open_category(),
        Some(1),
        "hover switches the open category"
    );
    let panel = mega.panel_rect().ok_or("no panel")?;
    let mut y = panel.y;
    while mega.cursor().is_none() && y < panel.y + panel.height {
        mega.handle_event(&DomEvent::pointer_move(panel.x + 30.0, y), rect);
        y += 4.0;
    }
    assert_eq!(mega.active_label().as_deref(), Some("Team"));
    click(mega, rect, panel.x + 30.0, y - 4.0);
    assert_eq!(actions.borrow().as_slice(), ["team"]);
    assert_eq!(mega.open_category(), None);
    Ok(())
}

#[test]
fn mega_menu_items_nest_in_their_column_inside_the_panel() -> Result<(), String> {
    let mut mega = Md3MegaMenu::new(categories());
    let rect = std_layout(&mut mega, 900.0)?;
    focus(&mut mega);
    press(&mut mega, rect, KeyCode::ArrowDown);
    let a11y = A11yQuery::of_widget(&mega, rect);
    a11y.assert_tree_valid()?;
    let item = a11y.by_label("Notebooks").ok_or("no Notebooks")?;
    let group = a11y.parent_of(item.id).ok_or("Notebooks has no parent")?;
    assert_eq!(group.role, AccessibilityRole::Group);
    assert_eq!(group.label.as_deref(), Some("Hardware"));
    let panel = a11y.parent_of(group.id).ok_or("the column has no parent")?;
    assert_eq!(panel.role, AccessibilityRole::Menu);
    assert_eq!(
        a11y.parent_of(panel.id).map(|p| p.id),
        Some(mega.id()),
        "the panel sits beside its title, in the bar"
    );
    Ok(())
}

#[test]
fn tiered_menu_popup_items_nest_inside_its_menu() -> Result<(), String> {
    let mut menu = Md3TieredMenu::popup("Actions", tree());
    let rect = std_layout(&mut menu, 600.0)?;
    focus(&mut menu);
    press(&mut menu, rect, KeyCode::Enter);
    press(&mut menu, rect, KeyCode::ArrowDown);
    press(&mut menu, rect, KeyCode::ArrowRight);
    let a11y = A11yQuery::of_widget(&menu, rect);
    a11y.assert_tree_valid()?;
    let share = a11y.by_label("Share").ok_or("no Share")?;
    let root = a11y.parent_of(share.id).ok_or("Share has no parent")?;
    assert_eq!(root.role, AccessibilityRole::Menu);
    let email = a11y.by_label("Email").ok_or("no Email")?;
    let sub = a11y.parent_of(email.id).ok_or("Email has no parent")?;
    assert_eq!(sub.role, AccessibilityRole::Menu);
    assert_eq!(sub.label.as_deref(), Some("Share"));
    assert_eq!(a11y.parent_of(sub.id).map(|p| p.id), Some(root.id));
    Ok(())
}

/// The open title or button `trigger` controls (`aria-controls`) a `Menu`
/// node that is in the tree.
fn assert_controls_its_menu(
    a11y: &A11yQuery,
    trigger: &str,
    who: &str,
) -> Result<WidgetId, String> {
    let node = a11y
        .by_label(trigger)
        .ok_or(format!("{who}: no {trigger}"))?;
    assert_eq!(node.expanded, Some(true), "{who}: the trigger is expanded");
    assert!(node.has_popup.is_some(), "{who}: the trigger has a popup");
    let [menu] = node.controls.as_slice() else {
        return Err(format!("{who}: controls {:?}", node.controls));
    };
    let target = a11y
        .tree
        .nodes
        .get(menu)
        .ok_or(format!("{who}: the controlled id is not in the tree"))?;
    assert_eq!(target.role, AccessibilityRole::Menu, "{who}");
    Ok(*menu)
}

#[test]
fn menu_bar_mega_and_tiered_titles_control_their_open_menu() -> Result<(), String> {
    // Menu bar: the open title controls the first level's `Menu`.
    let mut bar = Md3MenuBar::new(vec![
        MenuModel::new("File", vec![Md3MenuItem::new("new", "New")]),
        MenuModel::new("Edit", vec![Md3MenuItem::new("copy", "Copy")]),
    ]);
    let rect = std_layout(&mut bar, 800.0)?;
    let closed = A11yQuery::of_widget(&bar, rect);
    let file = closed.by_label("File").ok_or("no File")?;
    assert!(file.controls.is_empty(), "a closed title controls nothing");
    focus(&mut bar);
    press(&mut bar, rect, KeyCode::ArrowDown);
    let a11y = A11yQuery::of_widget(&bar, rect);
    a11y.assert_tree_valid()?;
    let menu = assert_controls_its_menu(&a11y, "File", "menu bar")?;
    let new = a11y.by_label("New").ok_or("no New")?;
    assert_eq!(a11y.parent_of(new.id).map(|p| p.id), Some(menu));
    let edit = a11y.by_label("Edit").ok_or("no Edit")?;
    assert!(edit.controls.is_empty(), "only the open title controls");

    // Mega menu: the open title controls its panel.
    let mut mega = Md3MegaMenu::new(categories());
    let rect = std_layout(&mut mega, 900.0)?;
    focus(&mut mega);
    press(&mut mega, rect, KeyCode::ArrowDown);
    let a11y = A11yQuery::of_widget(&mega, rect);
    a11y.assert_tree_valid()?;
    assert_controls_its_menu(&a11y, "Products", "mega menu")?;

    // Tiered menu with a trigger: the button controls its menu.
    let mut menu = Md3TieredMenu::popup("Actions", tree());
    let rect = std_layout(&mut menu, 600.0)?;
    focus(&mut menu);
    press(&mut menu, rect, KeyCode::Enter);
    let a11y = A11yQuery::of_widget(&menu, rect);
    a11y.assert_tree_valid()?;
    let root = assert_controls_its_menu(&a11y, "Actions", "tiered menu")?;
    let share = a11y.by_label("Share").ok_or("no Share")?;
    assert_eq!(a11y.parent_of(share.id).map(|p| p.id), Some(root));
    press(&mut menu, rect, KeyCode::Escape);
    let a11y = A11yQuery::of_widget(&menu, rect);
    let button = a11y.by_label("Actions").ok_or("no Actions")?;
    assert!(
        button.controls.is_empty(),
        "a closed menu is not controlled"
    );
    Ok(())
}
