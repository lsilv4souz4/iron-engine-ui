#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! IMM-V2: an MCP `click` on an item of an open menu (a popup on the
//! overlay layer) reaches the item.

#![cfg(not(target_arch = "wasm32"))]

use iron_components::security::SecurityProfile;
use iron_components::widgets::{
    ButtonVariant, DynamicView, Md3Button, Md3MenuButton, Md3MenuItem, Md3ScrollView, Md3Select,
};
use iron_engine_core::core::widget::{FlexContainer, Widget};
use iron_engine_core::css::values::CssValue;
use iron_host_winit::WinitApp;
use iron_mcp::{AppHooks, McpConfig};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const W: u32 = 600;
const H: u32 = 400;

struct Session {
    app: WinitApp,
    now: Instant,
}

impl Session {
    fn new(root: impl Widget + 'static) -> Self {
        let profile = SecurityProfile {
            mcp_allowed: true,
            ..SecurityProfile::default()
        };
        let config = McpConfig::from_profile(&profile)
            .unwrap()
            .with_all_tools()
            .with_confirmation(false);
        let app = WinitApp::new("MCP menu", W, H).with_root(root);
        let mut session = Self {
            app: iron_mcp::install(app, config, AppHooks::default()),
            now: Instant::now(),
        };
        session.frames(30);
        session
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.now += Duration::from_millis(16);
            self.app.drain_pending_tasks();
            self.app.step_frame_with_now(self.now);
            assert!(self.app.build_main_scene(W, H));
        }
    }

    fn call(&mut self, tool: &str, arguments: &str) -> String {
        let answer = Arc::new(Mutex::new(None));
        let slot = answer.clone();
        let text = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"{tool}\",\"arguments\":{arguments}}}}}"
        );
        assert!(iron_mcp::submit(
            &self.app.main_handle(),
            text,
            move |reply| {
                *slot.lock().unwrap() = Some(reply);
            }
        ));
        for _ in 0..120 {
            self.frames(1);
            if let Some(reply) = answer.lock().unwrap().take() {
                return reply;
            }
        }
        panic!("{tool}: no answer");
    }
}

fn workspace_button(picked: &Rc<RefCell<Option<String>>>) -> Md3MenuButton {
    let sink = picked.clone();
    Md3MenuButton::new(
        "Editing",
        vec![
            Md3MenuItem::radio("edit", "Editing", true),
            Md3MenuItem::radio("color", "Color", false),
            Md3MenuItem::radio("audio", "Audio", false),
        ],
    )
    .with_variant(ButtonVariant::Outlined)
    .with_icon("dashboard")
    .with_trailing_icon("arrow_drop_down")
    .with_accessible_label("Workspace")
    .with_tooltip("Workspace")
    .with_on_selected(move |id| *sink.borrow_mut() = Some(id.to_owned()))
}

/// The app's shape: the bar is a keyed view over a body whose scroll view
/// lies under the open menu.
#[test]
fn a_click_reaches_a_menu_item_over_a_scroll_view() {
    let picked = Rc::new(RefCell::new(None::<String>));
    let p = picked.clone();
    let mut page = FlexContainer::col();
    page.style.width = CssValue::Percent(100.0);
    page.style.height = CssValue::Percent(100.0);
    page.add_child(DynamicView::new(
        || 0_u8,
        move |_| {
            let mut bar = FlexContainer::row();
            bar.style.min_height = CssValue::Dp(64.0);
            bar.style.flex_shrink = 0.0;
            bar.add_child(workspace_button(&p));
            vec![Box::new(bar) as Box<dyn Widget>]
        },
    ));
    let mut list = FlexContainer::col();
    for i in 0..30 {
        list.add_child(Md3Button::new(format!("Row {i}"), ButtonVariant::Text));
    }
    let mut body = Md3ScrollView::new(list);
    body.style.flex_grow = 1.0;
    page.add_child(body);
    let mut session = Session::new(page);
    let open = session.call("click", "{\"label\":\"Workspace\"}");
    assert!(open.contains("click ok"), "{open}");
    session.frames(1);
    let pick = session.call("click", "{\"label\":\"Editing\"}");
    assert!(pick.contains("click ok"), "{pick}");
    session.frames(5);
    assert_eq!(picked.borrow().as_deref(), Some("edit"));
}

#[test]
fn a_click_reaches_a_radio_item_of_an_open_menu() {
    let picked = Rc::new(RefCell::new(None::<String>));
    let sink = picked.clone();
    let button = Md3MenuButton::new(
        "Workspace",
        vec![
            Md3MenuItem::radio("edit", "Editing", true),
            Md3MenuItem::radio("color", "Color", false),
            Md3MenuItem::radio("audio", "Audio", false),
        ],
    )
    .with_on_selected(move |id| *sink.borrow_mut() = Some(id.to_owned()));
    let mut session = Session::new(button);
    let open = session.call("click", "{\"label\":\"Workspace\"}");
    assert!(open.contains("click ok"), "{open}");
    session.frames(1);
    let pick = session.call("click", "{\"label\":\"Audio\"}");
    assert!(pick.contains("click ok"), "{pick}");
    session.frames(5);
    assert_eq!(picked.borrow().as_deref(), Some("audio"));
}

/// IMM-V2: the label of an open menu's item also names a row scrolled out
/// of a list below. The click takes the one on screen (the item) instead of
/// answering that the label is ambiguous or refusing the hidden row.
#[test]
fn a_label_shared_with_a_scrolled_out_row_clicks_the_menu_item() {
    let picked = Rc::new(RefCell::new(None::<String>));
    let p = picked.clone();
    let row_clicks = Rc::new(RefCell::new(0_u32));
    let rc = row_clicks.clone();
    let mut page = FlexContainer::col();
    page.style.width = CssValue::Percent(100.0);
    page.style.height = CssValue::Percent(100.0);
    let mut bar = FlexContainer::row();
    bar.style.min_height = CssValue::Dp(64.0);
    bar.style.flex_shrink = 0.0;
    bar.add_child(workspace_button(&p));
    page.add_child(bar);
    let mut list = FlexContainer::col();
    for i in 0..30 {
        list.add_child(Md3Button::new(format!("Row {i}"), ButtonVariant::Text));
    }
    // Far below the fold: the same name as the menu item.
    list.add_child(
        Md3Button::new("Audio", ButtonVariant::Text).with_on_click(move || *rc.borrow_mut() += 1),
    );
    let mut body = Md3ScrollView::new(list);
    body.style.flex_grow = 1.0;
    page.add_child(body);
    let mut session = Session::new(page);
    let open = session.call("click", "{\"label\":\"Workspace\"}");
    assert!(open.contains("click ok"), "{open}");
    session.frames(10);
    let pick = session.call("click", "{\"label\":\"Audio\"}");
    assert!(pick.contains("click ok"), "{pick}");
    session.frames(5);
    assert_eq!(picked.borrow().as_deref(), Some("audio"));
    assert_eq!(
        *row_clicks.borrow(),
        0,
        "the scrolled-out row was not clicked"
    );
}

/// Two usable nodes on screen with one label: the answer lists both, with
/// role and label, instead of a bare list of ids.
#[test]
fn an_ambiguous_label_lists_its_candidates() {
    let mut page = FlexContainer::row();
    page.add_child(Md3Button::new("Same", ButtonVariant::Text));
    page.add_child(Md3Button::new("Same", ButtonVariant::Filled));
    let mut session = Session::new(page);
    let answer = session.call("click", "{\"label\":\"Same\"}");
    assert!(answer.contains("2 nodes labeled"), "{answer}");
    assert_eq!(answer.matches("button \\\"Same\\\"").count(), 2, "{answer}");
}

/// IMM-V3 on the real host, as Movie Maker builds it: the app ships only a
/// Rounded subset (no Outlined font), and its menu button, with exactly this
/// chain, sits in a row of a keyed view. The icons were resolved only in
/// Outlined and drew nothing; now they draw in the style the app has.
#[test]
fn menu_button_icons_draw_with_only_a_rounded_font() {
    use iron_engine_core::inspector::MarkKind;
    use md3_icons::MaterialSymbolStyle;
    // This test binary has no symbol feature: what an app with only its own
    // subset sees. Registered before any atlas reads the style.
    let _ = MaterialSymbolStyle::Rounded
        .register_font(include_bytes!("../../md3-icons-rounded/assets/Rounded.ttf"));
    // `cargo test --workspace` unifies features, and another member turns
    // the bundled Outlined font on: the app this test models cannot exist in
    // that build. `cargo test -p iron-mcp` runs it as written.
    if MaterialSymbolStyle::Outlined.is_available() {
        eprintln!("SKIPPED (Outlined font in the build): the test needs an app with only the Rounded font");
        return;
    }
    let build = |icons: bool| {
        let mut page = FlexContainer::col();
        page.add_child(DynamicView::new(
            || 0_u8,
            move |_| {
                let mut bar = FlexContainer::row();
                let items = vec![
                    Md3MenuItem::radio("area:0", "Edição", true),
                    Md3MenuItem::radio("area:1", "Cor", false),
                ];
                let mut b = Md3MenuButton::new("Edição", items)
                    .with_id(iron_engine_core::core::widget::WidgetId::from_key(
                        "barra:area",
                    ))
                    .with_variant(ButtonVariant::Outlined);
                if icons {
                    b = b
                        .with_icon("dashboard")
                        .with_trailing_icon("arrow_drop_down");
                }
                bar.add_child(
                    b.with_accessible_label("Área de trabalho")
                        .with_tooltip("Área de trabalho")
                        .with_on_selected(|_| {}),
                );
                vec![Box::new(bar) as Box<dyn Widget>]
            },
        ));
        page
    };
    let width = |answer: &str| -> f32 {
        let at = answer.find("bounds").expect(answer);
        let nums: Vec<f32> = answer[at..]
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter(|t| !t.is_empty())
            .take(4)
            .map(|t| t.parse().unwrap())
            .collect();
        nums[2]
    };
    let probe = |icons: bool| {
        let mut session = Session::new(build(icons));
        let answer = session.call("read_value", "{\"label\":\"Área de trabalho\"}");
        let w = width(&answer);
        let marks = session
            .app
            .frame_scene_samples()
            .marks
            .iter()
            .filter(|m| m.kind == MarkKind::Icon && m.rect.x < w)
            .count();
        (w, marks)
    };
    let (plain_w, plain_marks) = probe(false);
    let (w, marks) = probe(true);
    // The room of both icons (26 dp each, the side padding 24 -> 16).
    assert!(w > plain_w + 30.0, "{plain_w} -> {w}");
    assert_eq!(plain_marks, 0);
    assert!(marks >= 2, "{marks} icon marks in the button");
}

/// IMM-V6: the mixer's columns all show "Insert 1"; each select is named by
/// its accessible label. The MCP sees that name (not the visible text) and a
/// click by it opens that column's select, whose option then picks.
#[test]
fn a_select_is_clicked_by_its_accessible_label() {
    let picked = Rc::new(RefCell::new(Vec::<(usize, usize)>::new()));
    let mut page = FlexContainer::row();
    for (column, track) in ["Música", "Voz", "Efeitos"].into_iter().enumerate() {
        let sink = picked.clone();
        page.add_child(
            Md3Select::new("Insert 1", ["Nenhum", "Reverb", "Delay"])
                .with_accessible_label(format!("Insert 1 da trilha {track}"))
                .with_on_change(move |selected| {
                    if let Some(&i) = selected.first() {
                        sink.borrow_mut().push((column, i));
                    }
                }),
        );
    }
    let mut session = Session::new(page);
    let visible = session.call("click", "{\"label\":\"Insert 1\"}");
    assert!(!visible.contains("click ok"), "{visible}");
    let open = session.call("click", "{\"label\":\"Insert 1 da trilha Voz\"}");
    assert!(open.contains("click ok"), "{open}");
    session.frames(5);
    let pick = session.call("click", "{\"label\":\"Delay\"}");
    assert!(pick.contains("click ok"), "{pick}");
    session.frames(5);
    assert_eq!(*picked.borrow(), vec![(1, 2)]);
}
