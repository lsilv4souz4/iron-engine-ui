//! Menu bar on the canvas with submenus, checkboxes, radios,
//! mnemonics (Alt+letter), Alt/F10 to enter and leave, accelerators that
//! fire with the menus closed, safe triangle and three levels of submenu
//! inside the window.

use crate::support;
use support::*;

use std::cell::RefCell;
use std::rc::Rc;

use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleToggled};
use iron_engine_ui::core::interaction::{pending_focus_request, FocusTiming, InteractionManager};
use iron_engine_ui::core::keyboard::{KeyChord, KeyCode};
use iron_engine_ui::core::widget::FlexContainer;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3MenuBar, MenuModel, SAFE_TRIANGLE_DELAY_S};

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap_or(KeyChord::new(KeyCode::F12))
}

fn model() -> Vec<MenuModel> {
    vec![
        MenuModel::new(
            "&Arquivo",
            vec![
                Md3MenuItem::new("new", "&Novo").with_accelerator(chord("Ctrl+N")),
                Md3MenuItem::new("open", "A&brir").with_accelerator(chord("Ctrl+O")),
                Md3MenuItem::new("export", "&Exportar").with_submenu(vec![
                    Md3MenuItem::new("pdf", "PDF"),
                    Md3MenuItem::new("image", "&Imagem").with_submenu(vec![
                        Md3MenuItem::new("png", "PNG"),
                        Md3MenuItem::new("more", "&Mais formatos").with_submenu(vec![
                            Md3MenuItem::new("webp", "WebP"),
                            Md3MenuItem::new("avif", "AVIF"),
                        ]),
                    ]),
                ]),
                Md3MenuItem::separator(),
                Md3MenuItem::new("save", "&Salvar").with_accelerator(chord("Ctrl+S")),
                Md3MenuItem::new("save_as", "Salvar &como"),
                Md3MenuItem::new("print", "Imprimir")
                    .with_accelerator(chord("Ctrl+P"))
                    .disabled(),
                Md3MenuItem::separator(),
                Md3MenuItem::new("quit", "Sa&ir"),
            ],
        ),
        MenuModel::new(
            "&Editar",
            vec![
                Md3MenuItem::new("undo", "&Desfazer").with_accelerator(chord("Ctrl+Z")),
                Md3MenuItem::new("redo", "&Refazer").disabled(),
                Md3MenuItem::separator(),
                Md3MenuItem::checkbox("wrap", "&Quebra de linha", false)
                    .with_accelerator(chord("Alt+Z")),
            ],
        ),
        MenuModel::new(
            "E&xibir",
            vec![
                Md3MenuItem::radio("zoom100", "Zoom 100%", true),
                Md3MenuItem::radio("zoom200", "Zoom 200%", false),
                Md3MenuItem::separator(),
                Md3MenuItem::checkbox("grid", "&Grade", true),
            ],
        ),
        MenuModel::new("Aj&uda", vec![Md3MenuItem::new("about", "&Sobre")]),
    ]
}

fn bar_with_log() -> (Md3MenuBar, Rc<RefCell<Vec<String>>>) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let bar = Md3MenuBar::new(model()).with_on_action(move |id| sink.borrow_mut().push(id.into()));
    (bar, log)
}

fn press(bar: &mut Md3MenuBar, code: KeyCode) -> EventResponse {
    bar.handle_event(&key(code.vk()), LayoutRect::new(0.0, 0.0, 800.0, 48.0))
}

fn key_alt(code: u32) -> DomEvent {
    DomEvent::new(DomEventKind::KeyDown {
        key_code: code,
        shift: false,
        ctrl: false,
        alt: true,
    })
}

fn focus(bar: &mut Md3MenuBar) {
    bar.handle_event(&DomEvent::new(DomEventKind::Focus), LayoutRect::default());
}

#[test]
fn apg_keyboard_moves_between_menus_and_through_three_submenu_levels() {
    let (mut bar, log) = bar_with_log();
    focus(&mut bar);
    // Left/Right among the top menus, wrapping; Home/End.
    press(&mut bar, KeyCode::ArrowRight);
    assert_eq!(bar.focused_title(), 1);
    press(&mut bar, KeyCode::Home);
    press(&mut bar, KeyCode::ArrowLeft);
    assert_eq!(bar.focused_title(), 3, "Left on the first wraps around");
    press(&mut bar, KeyCode::End);
    press(&mut bar, KeyCode::ArrowRight);
    assert_eq!(bar.focused_title(), 0, "Right on the last wraps around");

    // Down opens at the first item; Up opens at the last.
    press(&mut bar, KeyCode::ArrowDown);
    assert_eq!(bar.open_menu(), Some(0));
    assert_eq!(bar.active_label().as_deref(), Some("Novo"));
    press(&mut bar, KeyCode::Escape);
    assert_eq!(
        bar.open_menu(),
        None,
        "Escape on the first level closes the menu"
    );
    press(&mut bar, KeyCode::ArrowUp);
    assert_eq!(bar.active_label().as_deref(), Some("Sair"));
    // Down wraps, skipping separators and disabled items.
    press(&mut bar, KeyCode::ArrowDown);
    assert_eq!(bar.active_label().as_deref(), Some("Novo"));
    press(&mut bar, KeyCode::ArrowUp);
    press(&mut bar, KeyCode::ArrowUp);
    assert_eq!(
        bar.active_label().as_deref(),
        Some("Salvar como"),
        "Imprimir (disabled) and the separator are left out"
    );
    press(&mut bar, KeyCode::Home);
    press(&mut bar, KeyCode::ArrowDown);
    press(&mut bar, KeyCode::ArrowDown);
    assert_eq!(bar.active_label().as_deref(), Some("Exportar"));

    // Right opens the submenu at its first item, three levels deep.
    press(&mut bar, KeyCode::ArrowRight);
    assert_eq!(
        (bar.open_depth(), bar.active_label().as_deref()),
        (2, Some("PDF"))
    );
    press(&mut bar, KeyCode::ArrowDown);
    press(&mut bar, KeyCode::ArrowRight);
    assert_eq!(
        (bar.open_depth(), bar.active_label().as_deref()),
        (3, Some("PNG"))
    );
    press(&mut bar, KeyCode::End);
    press(&mut bar, KeyCode::Enter);
    assert_eq!(
        (bar.open_depth(), bar.active_label().as_deref()),
        (4, Some("WebP"))
    );
    // Left and Escape close only one level each.
    press(&mut bar, KeyCode::ArrowLeft);
    assert_eq!(
        (bar.open_depth(), bar.active_label().as_deref()),
        (3, Some("Mais formatos"))
    );
    press(&mut bar, KeyCode::Escape);
    assert_eq!(
        (bar.open_depth(), bar.active_label().as_deref()),
        (2, Some("Imagem"))
    );
    press(&mut bar, KeyCode::ArrowLeft);
    assert_eq!(bar.open_depth(), 1);
    // Left on the first level goes to the previous top menu (wrapping).
    press(&mut bar, KeyCode::ArrowLeft);
    assert_eq!(
        (bar.open_menu(), bar.active_label().as_deref()),
        (Some(3), Some("Sobre"))
    );
    // Right on an item without a submenu goes to the next top menu.
    press(&mut bar, KeyCode::ArrowRight);
    assert_eq!(
        (bar.open_menu(), bar.active_label().as_deref()),
        (Some(0), Some("Novo"))
    );
    // Down to a submenu item, then Enter opens it; Enter on a leaf activates.
    press(&mut bar, KeyCode::ArrowDown);
    press(&mut bar, KeyCode::ArrowDown);
    press(&mut bar, KeyCode::Space);
    press(&mut bar, KeyCode::Enter);
    assert_eq!(log.borrow().as_slice(), ["pdf"]);
    assert_eq!(bar.open_menu(), None, "activating closes all levels");
}

#[test]
fn type_ahead_and_mnemonics_inside_a_menu() {
    let (mut bar, log) = bar_with_log();
    focus(&mut bar);
    press(&mut bar, KeyCode::ArrowDown);
    // "S" has two items with an S label (Salvar, Salvar como, Sair): the
    // mnemonic of Salvar is S, Sair's is I; one S mnemonic → it activates.
    press(&mut bar, KeyCode::S);
    assert_eq!(log.borrow().as_slice(), ["save"]);
    // Type-ahead on a menu whose items have no mnemonic for the letter.
    press(&mut bar, KeyCode::ArrowDown);
    press(&mut bar, KeyCode::P);
    assert_eq!(
        bar.active_label().as_deref(),
        Some("Novo"),
        "Imprimir is disabled"
    );
    // Mnemonic opening a submenu.
    press(&mut bar, KeyCode::E);
    assert_eq!(
        (bar.open_depth(), bar.active_label().as_deref()),
        (2, Some("PDF"))
    );
    // Letter on the top level titles: mnemonic of a title opens it.
    press(&mut bar, KeyCode::Escape);
    press(&mut bar, KeyCode::Escape);
    assert_eq!(bar.open_menu(), None);
    press(&mut bar, KeyCode::X);
    assert_eq!(bar.open_menu(), Some(2), "X is the mnemonic of Exibir");
}

#[test]
fn check_and_radio_items_toggle_and_report_actions() {
    let (mut bar, log) = bar_with_log();
    focus(&mut bar);
    press(&mut bar, KeyCode::End);
    press(&mut bar, KeyCode::ArrowLeft); // Exibir
    press(&mut bar, KeyCode::ArrowDown);
    press(&mut bar, KeyCode::ArrowDown);
    press(&mut bar, KeyCode::Enter);
    assert!(bar.is_checked("zoom200") && !bar.is_checked("zoom100"));
    press(&mut bar, KeyCode::ArrowDown);
    press(&mut bar, KeyCode::ArrowUp);
    press(&mut bar, KeyCode::Enter);
    assert!(!bar.is_checked("grid"), "Grade toggles");
    assert_eq!(log.borrow().as_slice(), ["zoom200", "grid"]);
}

/// Page with a (focused) button and the bar.
type Page = (
    Box<dyn Widget>,
    WidgetId,
    WidgetId,
    Rc<RefCell<Vec<String>>>,
);

fn page() -> Page {
    let button = Md3Button::new("Documento", ButtonVariant::Filled);
    let button_id = button.id();
    let (bar, log) = bar_with_log();
    let bar_id = bar.id();
    let mut col = FlexContainer::col();
    col.style.width = CssValue::Percent(100.0);
    col.add_child(bar);
    col.add_child(button);
    (Box::new(col), bar_id, button_id, log)
}

fn bar_of(root: &dyn Widget) -> Option<&Md3MenuBar> {
    root.children()
        .first()
        .and_then(|w| w.as_any().downcast_ref::<Md3MenuBar>())
}

const W: f32 = 800.0;
const H: f32 = 600.0;

#[test]
fn alt_a_opens_arquivo_from_anywhere_and_escape_gives_focus_back() -> Result<(), String> {
    let (mut root, bar_id, button_id, _) = page();
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    im.set_keyboard_focus(Some(button_id), &mut root, &frame.boxes);

    im.dispatch_keyboard_event(
        &KeyDsl::press("Alt+A")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    let bar = bar_of(root.as_ref()).ok_or("no bar")?;
    assert_eq!(bar.open_menu(), Some(0), "Alt+A opens Arquivo");
    assert_eq!(bar.active_label().as_deref(), Some("Novo"));
    assert!(bar.shows_mnemonics());
    assert_eq!(im.focused_widget, Some(bar_id), "focus goes to the bar");

    let frame = Frame::draw(&mut root, W, H);
    im.dispatch_keyboard_event(
        &key(KeyCode::Escape.vk()),
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert_eq!(bar_of(root.as_ref()).ok_or("no bar")?.open_menu(), None);
    assert_eq!(
        im.focused_widget,
        Some(bar_id),
        "closing the menu leaves focus on the title"
    );
    let frame = Frame::draw(&mut root, W, H);
    im.dispatch_keyboard_event(
        &key(KeyCode::Escape.vk()),
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert_eq!(
        im.focused_widget,
        Some(button_id),
        "Escape gives focus back"
    );

    // Activating an item gives the focus back after the next layout (the
    // light-dismiss box still covers the window during the event).
    im.dispatch_keyboard_event(
        &KeyDsl::press("Alt+A")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    let frame = Frame::draw(&mut root, W, H);
    im.dispatch_keyboard_event(
        &key(KeyCode::Enter.vk()),
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert_eq!(
        pending_focus_request(),
        Some((button_id, FocusTiming::AfterLayout))
    );
    Ok(())
}

#[test]
fn alt_alone_toggles_the_menu_bar_focus() {
    let (mut root, bar_id, button_id, _) = page();
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    im.set_keyboard_focus(Some(button_id), &mut root, &frame.boxes);
    alt_tap(&mut im, &mut root, &frame);
    assert_eq!(im.focused_widget, Some(bar_id), "Alt goes to the bar");
    assert!(bar_of(root.as_ref()).is_some_and(|b| b.shows_mnemonics() && b.open_menu().is_none()));
    alt_tap(&mut im, &mut root, &frame);
    assert_eq!(
        im.focused_widget,
        Some(button_id),
        "Alt again gives focus back"
    );
    assert!(bar_of(root.as_ref()).is_some_and(|b| !b.shows_mnemonics()));
    // F10 as well.
    im.dispatch_keyboard_event(&key(121), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(im.focused_widget, Some(bar_id));
}

#[test]
fn accelerators_fire_with_the_menus_closed() -> Result<(), String> {
    let (mut root, _, button_id, log) = page();
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    im.set_keyboard_focus(Some(button_id), &mut root, &frame.boxes);
    im.dispatch_keyboard_event(
        &KeyDsl::press("Ctrl+S")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    im.dispatch_keyboard_event(
        &KeyDsl::press("Alt+Z")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    // Disabled item: its accelerator does nothing.
    im.dispatch_keyboard_event(
        &KeyDsl::press("Ctrl+P")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert_eq!(log.borrow().as_slice(), ["save", "wrap"]);
    let bar = bar_of(root.as_ref()).ok_or("no bar")?;
    assert!(
        bar.is_checked("wrap"),
        "the accelerator toggles the checkbox"
    );
    assert_eq!(bar.open_menu(), None, "no menu opened");
    assert_eq!(im.focused_widget, Some(button_id), "focus did not change");
    assert!(bar.accelerator_conflicts().is_empty());
    assert_eq!(bar.shortcuts().len(), 6);
    Ok(())
}

fn open_three_levels(bar: &mut Md3MenuBar, top: usize) {
    focus(bar);
    for _ in 0..top {
        press(bar, KeyCode::ArrowRight);
    }
    press(bar, KeyCode::ArrowDown);
    press(bar, KeyCode::ArrowDown);
    press(bar, KeyCode::ArrowDown);
    press(bar, KeyCode::ArrowRight); // Exportar
    press(bar, KeyCode::ArrowDown);
    press(bar, KeyCode::ArrowRight); // Imagem
    press(bar, KeyCode::End);
    press(bar, KeyCode::ArrowRight); // Mais formatos
}

#[test]
fn three_submenu_levels_fit_inside_a_small_window() -> Result<(), String> {
    for (w, h) in [(800.0, 600.0), (360.0, 300.0), (360.0, 640.0)] {
        let (bar, _) = bar_with_log();
        let mut root: Box<dyn Widget> = Box::new(bar);
        Frame::draw(&mut root, w, h);
        let bar = root
            .as_any_mut()
            .downcast_mut::<Md3MenuBar>()
            .ok_or("no bar")?;
        open_three_levels(bar, 0);
        assert_eq!(bar.open_depth(), 4);
        Frame::draw(&mut root, w, h);
        let bar = root.as_any().downcast_ref::<Md3MenuBar>().ok_or("no bar")?;
        let rects = bar.menu_rects();
        assert_eq!(rects.len(), 4);
        let view = LayoutRect::new(0.0, 0.0, w, h);
        for r in &rects {
            assert!(
                r.x >= view.x - 0.5
                    && r.y >= view.y - 0.5
                    && r.x + r.width <= view.x + view.width + 0.5
                    && r.y + r.height <= view.y + view.height + 0.5,
                "{r:?} is outside {view:?}"
            );
        }
        if w < 600.0 {
            assert!(
                rects.windows(2).any(|p| p[1].x < p[0].x),
                "some submenu flips to the left: {rects:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn pointer_opens_switches_on_hover_and_uses_the_safe_triangle() -> Result<(), String> {
    let (bar, log) = bar_with_log();
    let mut root: Box<dyn Widget> = Box::new(bar);
    let frame = Frame::draw(&mut root, W, H);
    let rect = *frame.boxes.get(&root.id()).ok_or("no box")?;
    let bar = root
        .as_any_mut()
        .downcast_mut::<Md3MenuBar>()
        .ok_or("no bar")?;
    let titles = bar.title_rects(rect);
    let (x, y) = center(titles[0]);
    click(bar, rect, x, y);
    assert_eq!(bar.open_menu(), Some(0));
    assert_eq!(
        bar.active_item(),
        None,
        "opened by the pointer, nothing lit"
    );
    // Hover over another title switches the open menu.
    let (x1, y1) = center(titles[1]);
    bar.handle_event(&DomEvent::pointer_move(x1, y1), rect);
    assert_eq!(bar.open_menu(), Some(1));
    bar.handle_event(&DomEvent::pointer_move(x, y), rect);
    assert_eq!(bar.open_menu(), Some(0));

    let levels = bar.menu_rects();
    // Hover "Exportar" (third row) opens its submenu.
    let mut hovered = None;
    let mut y_probe = levels[0].y + 2.0;
    while y_probe < levels[0].y + levels[0].height {
        bar.handle_event(&DomEvent::pointer_move(levels[0].x + 20.0, y_probe), rect);
        if bar.open_depth() == 2 {
            hovered = Some(y_probe);
            break;
        }
        y_probe += 4.0;
    }
    let export_y = hovered.ok_or("hover did not open the Exportar submenu")?;
    let sub = bar.menu_rects()[1];
    // Move diagonally toward the submenu, crossing the next item: the switch waits.
    let from = (levels[0].x + 20.0, export_y);
    let to = (levels[0].x + levels[0].width - 4.0, export_y + 80.0);
    assert!(to.0 < sub.x, "the target is still in the parent menu");
    bar.handle_event(&DomEvent::pointer_move(from.0 + 1.0, from.1), rect);
    bar.handle_event(&DomEvent::pointer_move(to.0, to.1), rect);
    assert_eq!(
        bar.open_depth(),
        2,
        "the submenu stays open (safe triangle)"
    );
    assert!(bar.tick(FRAME), "the pending switch asks for frames");
    let frames = (SAFE_TRIANGLE_DELAY_S / FRAME).ceil() as usize + 2;
    for _ in 0..frames {
        bar.tick(FRAME);
    }
    assert!(!bar.tick(FRAME), "after the delay, at rest");
    assert_eq!(bar.open_depth(), 1, "the switch happened after the delay");

    // Click on a leaf activates it.
    bar.handle_event(
        &DomEvent::pointer_move(levels[0].x + 20.0, levels[0].y + 10.0),
        rect,
    );
    let first = bar.menu_rects()[0];
    click(bar, rect, first.x + 20.0, first.y + 12.0);
    assert_eq!(log.borrow().as_slice(), ["new"]);
    assert_eq!(bar.open_menu(), None);
    // Light dismiss: click outside closes without an action.
    click(bar, rect, x, y);
    assert_eq!(bar.open_menu(), Some(0));
    click(bar, rect, 700.0, 500.0);
    assert_eq!(bar.open_menu(), None);
    assert_eq!(log.borrow().len(), 1);
    Ok(())
}

#[test]
fn accessibility_roles_and_active_descendant() -> Result<(), String> {
    let (mut bar, _) = bar_with_log();
    let rect = std_layout(&mut bar, 800.0)?;
    let closed = A11yQuery::of_widget(&bar, rect);
    closed.assert_tree_valid()?;
    assert_eq!(closed.by_role(AccessibilityRole::MenuBar).len(), 1);
    assert_eq!(
        closed.by_role(AccessibilityRole::MenuItem).len(),
        4,
        "the titles"
    );
    assert_eq!(closed.by_role(AccessibilityRole::Menu).len(), 0);
    let arquivo = closed.by_label("Arquivo").ok_or("no Arquivo")?;
    assert_eq!(arquivo.expanded, Some(false));
    assert!(arquivo.has_popup.is_some());

    focus(&mut bar);
    press(&mut bar, KeyCode::End);
    press(&mut bar, KeyCode::ArrowLeft); // Exibir
    press(&mut bar, KeyCode::ArrowDown);
    let open = A11yQuery::of_widget(&bar, rect);
    open.assert_tree_valid()?;
    assert_eq!(open.by_role(AccessibilityRole::Menu).len(), 1);
    let radios = open.by_role(AccessibilityRole::MenuItemRadio);
    assert_eq!(radios.len(), 2);
    assert_eq!(radios[0].toggled, Some(AccessibleToggled::True));
    assert_eq!(radios[0].pos_in_set, Some(1));
    assert_eq!(radios[0].set_size, Some(3), "the separator does not count");
    let checks = open.by_role(AccessibilityRole::MenuItemCheckBox);
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].label.as_deref(), Some("Grade"));
    let active = open
        .active_descendant_of(bar.id())
        .ok_or("no active descendant")?;
    assert_eq!(active.label.as_deref(), Some("Zoom 100%"));
    assert!(AccessibilityRole::MenuItemRadio.is_activatable());
    assert!(AccessibilityRole::MenuItemCheckBox.is_activatable());

    // Assistive activation of an item.
    let target = open.by_label("Zoom 200%").ok_or("no item")?.id;
    bar.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target,
            activate: true,
        }),
        rect,
    );
    assert!(bar.is_checked("zoom200"));
    assert_eq!(bar.last_action(), Some("zoom200"));
    Ok(())
}

#[test]
fn menu_bar_across_the_metrics_matrix() -> Result<(), String> {
    for case in matrix() {
        let (mut bar, _) = bar_with_log();
        let rect = layout(&mut bar, 900.0, case.metrics)?;
        let style = case
            .metrics
            .type_style(iron_engine_ui::core::metrics::TypeRole::LabelLarge);
        assert!(
            rect.height >= style.line_height,
            "{case:?}: bar too short ({})",
            rect.height
        );
        let titles = bar.title_rects(rect);
        assert!(
            titles
                .windows(2)
                .all(|p| p[0].x + p[0].width <= p[1].x + 0.01),
            "{case:?}: overlapping titles"
        );
        open_three_levels(&mut bar, 0);
        let mut root: Box<dyn Widget> = Box::new(bar);
        let theme = ThemeManager::default();
        let frame = Frame::draw_with(&mut root, 900.0, 700.0, &theme);
        assert!(
            !frame.overlay_instances.is_empty(),
            "{case:?}: menus in the overlay"
        );
        let bar = root.as_any().downcast_ref::<Md3MenuBar>().ok_or("no bar")?;
        for r in bar.menu_rects() {
            assert!(
                r.x >= -0.5 && r.y >= -0.5 && r.x + r.width <= 900.5 && r.y + r.height <= 700.5,
                "{case:?}: {r:?} outside the window"
            );
        }
    }
    Ok(())
}

#[test]
fn menu_bar_settles_idle() -> Result<(), String> {
    let (mut bar, _) = bar_with_log();
    let rect = std_layout(&mut bar, 800.0)?;
    assert_idle(&mut bar, rect)?;
    open_three_levels(&mut bar, 0);
    assert_idle(&mut bar, rect)?;
    assert!(!bar.tick(FRAME));
    Ok(())
}

fn alt_up() -> DomEvent {
    DomEvent::new(DomEventKind::KeyUp { key_code: 18 })
}

/// Alt pressed and released on its own.
fn alt_tap(im: &mut InteractionManager, root: &mut Box<dyn Widget>, frame: &Frame) {
    im.dispatch_keyboard_event(&key_alt(18), root, &frame.hits, &frame.boxes);
    im.dispatch_keyboard_event(&alt_up(), root, &frame.hits, &frame.boxes);
}

#[test]
fn alt_acts_on_release_only_when_nothing_else_was_pressed() -> Result<(), String> {
    let (mut root, bar_id, button_id, _) = page();
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    im.set_keyboard_focus(Some(button_id), &mut root, &frame.boxes);

    // Alt down alone does nothing yet.
    im.dispatch_keyboard_event(&key_alt(18), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        im.focused_widget,
        Some(button_id),
        "a pressed Alt does not activate"
    );
    // Alt+Tab: Tab in between disarms the release.
    im.dispatch_keyboard_event(&key_alt(9), &mut root, &frame.hits, &frame.boxes);
    let focus = im.focused_widget;
    im.dispatch_keyboard_event(&alt_up(), &mut root, &frame.hits, &frame.boxes);
    assert_ne!(
        im.focused_widget,
        Some(bar_id),
        "Alt+Tab does not activate the bar"
    );
    assert_eq!(im.focused_widget, focus);

    // Alt+letter without a mnemonic: no toggle on release either.
    im.set_keyboard_focus(Some(button_id), &mut root, &frame.boxes);
    im.dispatch_keyboard_event(&key_alt(18), &mut root, &frame.hits, &frame.boxes);
    im.dispatch_keyboard_event(
        &KeyDsl::press("Alt+Q")?,
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    im.dispatch_keyboard_event(&alt_up(), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        im.focused_widget,
        Some(button_id),
        "Alt+Q does not activate the bar"
    );

    // Alt + pointer press: no toggle.
    im.dispatch_keyboard_event(&key_alt(18), &mut root, &frame.hits, &frame.boxes);
    let _ = im.on_pointer_down(
        iron_engine_ui::core::coords::LogicalPoint { x: 790.0, y: 590.0 },
        0,
        &frame.hits,
        &mut root,
        &frame.boxes,
    );
    let before = im.focused_widget;
    im.dispatch_keyboard_event(&alt_up(), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        im.focused_widget, before,
        "Alt+click does not activate the bar"
    );
    assert_ne!(im.focused_widget, Some(bar_id));

    // A clean tap still works.
    im.set_keyboard_focus(Some(button_id), &mut root, &frame.boxes);
    alt_tap(&mut im, &mut root, &frame);
    assert_eq!(im.focused_widget, Some(bar_id));
    Ok(())
}

#[test]
fn leaving_the_bar_with_nothing_focused_before_clears_the_focus() {
    let (mut root, bar_id, _, _) = page();
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    assert_eq!(im.focused_widget, None);
    alt_tap(&mut im, &mut root, &frame);
    assert_eq!(im.focused_widget, Some(bar_id), "Alt goes to the bar");
    alt_tap(&mut im, &mut root, &frame);
    assert_eq!(im.focused_widget, None, "Alt again returns to no focus");
    // F10 and Escape as well.
    im.dispatch_keyboard_event(&key(121), &mut root, &frame.hits, &frame.boxes);
    assert_eq!(im.focused_widget, Some(bar_id), "F10 goes to the bar");
    im.dispatch_keyboard_event(
        &key(KeyCode::Escape.vk()),
        &mut root,
        &frame.hits,
        &frame.boxes,
    );
    assert_eq!(im.focused_widget, None, "Escape returns to no focus");
}
