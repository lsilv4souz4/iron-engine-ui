//! Architecture errors that repeated across `iron-controls`,
//! each pinned by the test that failed before its fix.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::cell::Cell;
use std::rc::Rc;

use crate::support::widgets::focus;
use crate::support::{key, std_layout};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use crate::retained_twin::Twin;
use iron_engine_ui::js::events::set_key_repeat;
use iron_engine_ui::prelude::*;
#[cfg(target_arch = "wasm32")]
use iron_engine_ui::time::Instant;
use iron_engine_ui::widgets::{
    ButtonVariant, Md3Button, Md3ContextMenu, Md3IconButton, Md3MenuButton, Md3MenuItem, Md3Select,
    PopupHost,
};

// ---- One activation-key check, and it ignores repeats ----

/// Presses `code` once and lets the system repeat it five times.
fn hold(widget: &mut dyn Widget, code: u32, r: LayoutRect) {
    let _ = widget.handle_event(&key(code), r);
    set_key_repeat(true);
    for _ in 0..5 {
        assert_eq!(
            widget.handle_event(&key(code), r),
            EventResponse::Consumed,
            "a repeat is taken, so no parent acts on it"
        );
    }
    set_key_repeat(false);
}

#[test]
fn a_held_enter_activates_an_icon_button_once() -> Result<(), String> {
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    let mut button =
        Md3IconButton::new("", "Play").with_on_click(move || count.set(count.get() + 1));
    let r = std_layout(&mut button, 200.0)?;
    focus(&mut button, r);
    for code in [13, 32] {
        let before = clicks.get();
        hold(&mut button, code, r);
        assert_eq!(clicks.get(), before + 1, "key {code}: one click");
    }
    Ok(())
}

#[test]
fn a_held_enter_opens_a_select_without_picking() -> Result<(), String> {
    let changes = Rc::new(Cell::new(0));
    let count = changes.clone();
    let mut select = Md3Select::new("Cor", ["Blue", "Green", "Pink"])
        .with_on_change(move |_| count.set(count.get() + 1));
    let r = std_layout(&mut select, 300.0)?;
    focus(&mut select, r);
    // Down opens it with the first option highlighted; a held Enter would
    // pick it, close, then open again on the next repeat.
    let _ = select.handle_event(&key(40), r);
    hold(&mut select, 13, r);
    assert_eq!(changes.get(), 1, "the press picks once");
    assert!(!select.is_open(), "the repeats do not open it again");
    Ok(())
}

#[test]
fn a_held_enter_on_a_menu_button_opens_it_and_picks_nothing() -> Result<(), String> {
    let picks = Rc::new(Cell::new(0));
    let count = picks.clone();
    let mut button = Md3MenuButton::new(
        "Edit",
        vec![
            Md3MenuItem::new("copiar", "Copy"),
            Md3MenuItem::new("colar", "Paste"),
        ],
    )
    .with_on_selected(move |_| count.set(count.get() + 1));
    let r = std_layout(&mut button, 200.0)?;
    focus(&mut button, r);
    hold(&mut button, 13, r);
    assert!(button.is_open(), "the press opens the menu");
    assert_eq!(
        picks.get(),
        0,
        "the repeats do not pick the highlighted item"
    );
    Ok(())
}

// ---- Containers pass `has_open_popup` down ----

#[test]
fn a_menu_button_nested_in_a_column_reports_open_at_the_root() -> Result<(), String> {
    let items = || {
        vec![
            Md3MenuItem::new("copiar", "Copy"),
            Md3MenuItem::new("colar", "Paste"),
        ]
    };
    let closed = FlexContainer::row()
        .with_child(FlexContainer::col().with_child(Md3MenuButton::new("Edit", items())));
    assert!(!closed.has_open_popup(), "nothing open");

    let mut button = Md3MenuButton::new("Edit", items());
    let r = std_layout(&mut button, 200.0)?;
    focus(&mut button, r);
    let _ = button.handle_event(&key(13), r);
    assert!(button.is_open());
    let root = FlexContainer::row().with_child(FlexContainer::col().with_child(button));
    assert!(root.has_open_popup(), "the open menu two containers down");
    Ok(())
}

// ---- One delegation for the transparent wrappers ----

#[test]
fn a_popup_host_takes_part_in_the_retained_contract_of_its_anchor() -> Result<(), String> {
    let button = Md3Button::new("Open", ButtonVariant::Filled);
    let mut host = PopupHost::new(button, Md3ContextMenu::new(Vec::new()));
    assert!(host.dirty_flags().is_some(), "the anchor's marks");
    assert!(host.retained_layout(), "the anchor's retained layout");
    std_layout(&mut host, 200.0)?;
    let _ = host.tick(0.016);
    let _ = host.tick(0.016);
    assert!(host.layout_clean(), "laid out and unchanged");
    if let Some(flags) = host.dirty_flags() {
        flags.settle_tick();
    }
    assert!(host.tick_idle(), "closed and settled: idle");
    host.open();
    assert!(!host.tick_idle(), "the fade waits for its tick");
    Ok(())
}

#[test]
fn a_badged_box_shows_its_child_to_generic_finders() {
    let icon = Md3IconButton::new("", "Inbox");
    let id = icon.id();
    let badged = Md3BadgedBox::new(icon, BadgeContent::Count(3));
    let mut found = None;
    badged.visit_children(&mut |child| {
        found = found.or(child.downcast_ref::<Md3IconButton>().map(|b| b.id()));
    });
    assert_eq!(
        found,
        Some(id),
        "the badged widget itself, not its children"
    );
}

// ---- Event handlers mark only what changed ----

/// Counts the layouts of the widget it wraps (it is that widget's node).
#[derive(Debug)]
struct LayoutProbe {
    inner: Box<dyn Widget>,
    layouts: Rc<Cell<u32>>,
}

impl Widget for LayoutProbe {
    iron_engine_ui::delegate_widget! {
        inner;
        fn layout(
            &mut self,
            engine: &mut iron_engine_ui::layout::engine::LayoutEngine,
            ctx: &iron_engine_ui::css::values::CssContext,
        ) -> iron_engine_ui::layout::NodeId {
            self.layouts.set(self.layouts.get() + 1);
            self.inner.layout(engine, ctx)
        }
        fn retained_layout(&self) -> bool {
            self.inner.retained_layout()
        }
        fn layout_clean(&self) -> bool {
            self.inner.layout_clean()
        }
    }
}

/// Layouts of `widget` while the pointer moves over it ten times, at rest.
fn layouts_under_pointer_moves(widget: Box<dyn Widget>) -> u32 {
    let layouts = Rc::new(Cell::new(0));
    let id = widget.id();
    let probe = LayoutProbe {
        inner: widget,
        layouts: layouts.clone(),
    };
    let mut root = FlexContainer::col();
    root.style = FlexDivStyle::col().with_width(CssValue::Dp(320.0));
    let mut app = WinitApp::new("R52-43", 800, 600).with_root(root.with_child(probe));
    app.theme_manager_mut().set_reduced_motion(true);
    let mut now = Instant::now();
    let mut frame = |app: &mut WinitApp| {
        now += Duration::from_millis(16);
        app.step_frame_with_now(now);
        assert!(app.build_main_scene(800, 600));
    };
    for _ in 0..30 {
        frame(&mut app);
    }
    app.advance_animations(Duration::ZERO);
    for _ in 0..10 {
        frame(&mut app);
    }
    let r = app.widget_rect(id).unwrap_or_default();
    layouts.set(0);
    for i in 0..10 {
        let x = r.x + 10.0 + i as f32 * 3.0;
        app.pointer_moved(LogicalPoint::new(x, r.y + r.height * 0.5));
        frame(&mut app);
    }
    layouts.get()
}

#[test]
fn pointer_moves_over_an_idle_autocomplete_lay_nothing_out() {
    use iron_engine_ui::widgets::Md3Autocomplete;
    let layouts = layouts_under_pointer_moves(Box::new(Md3Autocomplete::new("City")));
    assert_eq!(
        layouts, 0,
        "a pointer move changes nothing the layout reads"
    );
}

#[test]
fn pointer_moves_over_an_idle_input_group_lay_nothing_out() {
    use iron_engine_ui::widgets::{Md3InputGroup, Md3TextField};
    let group = Md3InputGroup::new(Md3TextField::new("Value"));
    let layouts = layouts_under_pointer_moves(Box::new(group));
    assert_eq!(
        layouts, 0,
        "a pointer move changes nothing the layout reads"
    );
}

#[test]
fn pointer_moves_over_an_idle_number_field_lay_nothing_out() {
    use iron_engine_ui::widgets::Md3NumberField;
    let layouts = layouts_under_pointer_moves(Box::new(Md3NumberField::new("Quantity", 3.0)));
    assert_eq!(
        layouts, 0,
        "a pointer move changes nothing the layout reads"
    );
}

// ---- Paint retention lost to public fields ----

/// One frame of `app` at `now` (+16 ms).
fn step(app: &mut WinitApp, now: &mut Instant) {
    *now += Duration::from_millis(16);
    app.drain_pending_tasks();
    app.step_frame_with_now(*now);
    assert!(app.build_main_scene(800, 600));
}

/// Widgets that drew again in the frame where the pointer moves onto a
/// button beside `widget`, the page otherwise at rest.
fn redrawn_beside(widget: Box<dyn Widget>) -> u64 {
    let other = Md3Button::new("Other", ButtonVariant::Text);
    let other_id = other.id();
    let mut root = FlexContainer::col();
    root.style = FlexDivStyle::col().with_width(CssValue::Dp(320.0));
    root.add_child_box(widget);
    root.add_child(other);
    let mut app = WinitApp::new("R52-44", 800, 600).with_root(root);
    app.theme_manager_mut().set_reduced_motion(true);
    let mut now = Instant::now();
    for _ in 0..30 {
        step(&mut app, &mut now);
    }
    app.advance_animations(Duration::ZERO);
    for _ in 0..10 {
        step(&mut app, &mut now);
    }
    let r = app.widget_rect(other_id).unwrap_or_default();
    let before = app.paint_stats();
    app.pointer_moved(LogicalPoint::new(r.x + r.width * 0.5, r.y + r.height * 0.5));
    step(&mut app, &mut now);
    app.paint_stats().since(before).widgets_rendered
}

type Make = fn() -> Box<dyn Widget>;

fn converted() -> Vec<(&'static str, Make)> {
    use iron_engine_ui::prelude::motion::{Md3Animated, MotionProps};
    use iron_engine_ui::widgets::{
        Md3Autocomplete, Md3CircularProgress, Md3FileDropZone, Md3LinearProgress,
        Md3LoadingIndicator, Md3NumberField, Md3TextField, Md3Tooltip,
    };
    vec![
        ("Md3Chip", || Box::new(Md3Chip::new("Filter"))),
        ("Md3TextField", || Box::new(Md3TextField::new("Name"))),
        ("Md3Select", || {
            Box::new(Md3Select::new("Cor", ["Blue", "Green"]))
        }),
        ("Md3List", || {
            Box::new(Md3List::new(
                "List",
                vec![ListItem::new("One"), ListItem::new("Two")],
            ))
        }),
        ("Md3ContextMenu", || {
            Box::new(Md3ContextMenu::new(vec![Md3MenuItem::new("a", "Open")]))
        }),
        ("Md3Tooltip", || Box::new(Md3Tooltip::new("Hint"))),
        ("Md3MenuButton", || {
            Box::new(Md3MenuButton::new(
                "Edit",
                vec![Md3MenuItem::new("a", "Open")],
            ))
        }),
        ("Md3Autocomplete", || Box::new(Md3Autocomplete::new("City"))),
        ("Md3NumberField", || {
            Box::new(Md3NumberField::new("Qty", 2.0))
        }),
        ("Md3LinearProgress", || {
            Box::new(Md3LinearProgress::default().with_progress(Some(0.4)))
        }),
        ("Md3CircularProgress", || {
            Box::new(Md3CircularProgress::default().with_progress(Some(0.4)))
        }),
        ("Md3FileDropZone", || Box::new(Md3FileDropZone::default())),
        ("Md3LoadingIndicator", || {
            Box::new(Md3LoadingIndicator::determinate("Loading", 0.5))
        }),
        ("Md3Animated", || {
            Box::new(Md3Animated::new(
                MotionProps::new(),
                Md3Text::new("Animated"),
            ))
        }),
    ]
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_converted_widget_is_not_drawn_again_when_its_neighbour_changes() {
    let baseline = redrawn_beside(Box::new(Md3Text::new("Text")));
    for (name, make) in converted() {
        let redrawn = redrawn_beside(make());
        assert_eq!(
            redrawn, baseline,
            "{name}: its paint is copied, as a text's is (it drew every frame)"
        );
    }
}

// The direct-write test is gone with the public fields
// it wrote: every drawn field is now changed through a setter that marks
// (r53_private_fields.rs).

fn page_of<T: Widget + 'static>(widget: T) -> (FlexContainer, WidgetId) {
    let id = widget.id();
    let mut col = FlexContainer::col();
    col.style = col.style.with_padding_all(40.0);
    col.add_child(widget);
    col.add_child(Md3Text::new("R52 below"));
    (col, id)
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn a_chip_changed_through_its_setters_paints_as_from_scratch() {
    let mut twin = Twin::new(|| page_of(Md3Chip::new("R52 Filter")));
    twin.assert_rests("chip");
    twin.change_first::<Md3Chip>(|c| c.set_label("R52 Other"));
    twin.assert_same("set_label");
    twin.change_first::<Md3Chip>(|c| c.set_is_selected(true));
    twin.assert_same("set_is_selected");
    twin.change_first::<Md3Chip>(|c| c.set_kind(ChipKind::Input));
    twin.assert_same("set_kind");
    twin.change_first::<Md3Chip>(|c| c.set_disabled(true));
    twin.assert_same("set_disabled");
    twin.change_first::<Md3Chip>(|c| c.set_disabled(false));
    twin.change_first::<Md3Chip>(|c| c.set_leading_icon(Some(md3_icons::Md3IconPaths::HOME)));
    twin.assert_same("set_leading_icon");
    twin.change_first::<Md3Chip>(|c| c.set_leading_symbol(Some('\u{e88a}')));
    twin.assert_same("set_leading_symbol");
    twin.change_first::<Md3Chip>(|c| c.set_symbol_style(md3_icons::MaterialSymbolStyle::Rounded));
    twin.assert_same("set_symbol_style");
    let at = twin.center();
    twin.both(|app| {
        app.pointer_moved(at);
    });
    twin.assert_same("hover");
    twin.click(at);
    twin.assert_same("click");
    twin.assert_rests("chip after the changes");
}

#[test]
#[cfg_attr(target_arch = "wasm32", ignore = "needs a GPU device (WinitApp scene)")]
fn the_retained_widgets_with_public_fields_paint_as_from_scratch() {
    let mut twin = Twin::new(|| {
        let items = vec![ListItem::new("R52 One"), ListItem::new("R52 Two")];
        page_of(Md3List::new("R52", items).with_selection(ListSelection::Single))
    });
    twin.change_first::<Md3List>(|l| assert_eq!(l.set_selected_indices(&[1]), Ok(())));
    twin.assert_same("list selection");

    // The progress bars, the drop zone, the loading
    // indicator, the tooltip, the context menu, the select, the text field
    // and the button are changed through setters, in r53_private_fields.rs.

    let mut twin = Twin::new(|| {
        page_of(Md3MenuButton::new(
            "R52 Edit",
            vec![Md3MenuItem::new("a", "R52 Open")],
        ))
    });
    let at = twin.center();
    twin.click(at);
    twin.assert_same("menu button open");
}

// ---- A pick closes the menu for the app's rebuild too ----

/// The app rebuilds a menu button with the same id inside its
/// `on_selected` (the pick changes the model). A pick made through the
/// accessibility tree (screen reader, MCP `click`) closed the menu without
/// telling the open-state carry, so the rebuilt button opened it again.
#[test]
fn a_menu_button_picked_through_accessibility_stays_closed_after_a_rebuild() -> Result<(), String> {
    let id = iron_engine_ui::core::widget::WidgetId::next();
    let build = || {
        Md3MenuButton::new(
            "Workspace",
            vec![
                Md3MenuItem::new("edit", "Edit"),
                Md3MenuItem::new("mix", "Mix"),
            ],
        )
        .with_id(id)
    };
    let picked = Rc::new(std::cell::RefCell::new(String::new()));
    let sink = picked.clone();
    let mut button = build().with_on_selected(move |id| *sink.borrow_mut() = id.to_owned());
    let r = std_layout(&mut button, 200.0)?;
    focus(&mut button, r);
    let _ = button.handle_event(&key(13), r);
    assert!(button.is_open(), "Enter opens the menu");
    let _ = std_layout(&mut button, 200.0)?;
    let nodes = button.virtual_accessibility_nodes(r);
    // The open `Menu` comes first, its items nested inside it.
    let target = nodes
        .iter()
        .filter(|n| n.virtual_parent.is_some())
        .nth(1)
        .map(|n| n.id)
        .ok_or("the open menu holds its items")?;
    let _ = button.handle_event(
        &iron_engine_ui::js::events::DomEvent::new(
            iron_engine_ui::js::events::DomEventKind::AccessibilityItem {
                target,
                activate: true,
            },
        ),
        r,
    );
    assert_eq!(picked.borrow().as_str(), "mix", "the item is picked");
    assert!(!button.is_open(), "the pick closes the menu");
    // The app's rebuild: the old button goes, a new one with the same id
    // is laid out.
    drop(button);
    let mut rebuilt = build();
    let _ = std_layout(&mut rebuilt, 200.0)?;
    assert!(!rebuilt.is_open(), "the rebuilt button stays closed");
    Ok(())
}
