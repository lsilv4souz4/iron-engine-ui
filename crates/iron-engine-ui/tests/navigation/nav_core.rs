//! The adaptive scaffold navigates through `NavCore` and
//! reports the user's selection; the standalone radio in a group gains the
//! arrow navigation of `Md3RadioGroup`; segmented button and button group share the same
//! event handling.

use crate::support;
use support::*;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use iron_engine_ui::core::keyboard::KeyCode;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;

fn press(w: &mut dyn Widget, rect: LayoutRect, k: KeyCode) -> EventResponse {
    w.handle_event(&key(k.vk()), rect)
}

fn scaffold() -> Md3AdaptiveScaffold {
    Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("A", md3_icons::Md3IconPaths::HOME, true),
        NavigationItem::new("B", md3_icons::Md3IconPaths::HOME, false),
        NavigationItem::new("C", md3_icons::Md3IconPaths::HOME, false),
    ])
}

#[test]
fn scaffold_on_select_fires_for_keyboard_and_click_only() -> Result<(), String> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut s = scaffold().with_on_select(move |i| log.borrow_mut().push(i));
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 600.0);
    s.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
    assert_eq!(
        press(&mut s, rect, KeyCode::ArrowRight),
        EventResponse::Consumed
    );
    assert_eq!(s.selected_index(), 1);
    assert_eq!(
        press(&mut s, rect, KeyCode::ArrowUp),
        EventResponse::Consumed
    );
    assert_eq!(s.selected_index(), 0);
    assert_eq!(
        press(&mut s, rect, KeyCode::ArrowLeft),
        EventResponse::Consumed
    );
    assert_eq!(s.selected_index(), 2, "arrows wrap like before");
    let b = s
        .navigation_item_bounds(rect, 1)
        .ok_or("no bounds for item 1")?;
    let (x, y) = center(b);
    assert_eq!(click(&mut s, rect, x, y), EventResponse::Consumed);
    assert_eq!(s.selected_index(), 1);
    assert!(s.items()[1].is_selected && !s.items()[0].is_selected);
    // Clicking the selected destination again does not re-notify.
    click(&mut s, rect, x, y);
    // Programmatic selection never notifies.
    s.set_selected(0);
    assert_eq!(s.selected_index(), 0);
    assert_eq!(*seen.borrow(), vec![1, 0, 2, 1]);
    Ok(())
}

#[test]
fn scaffold_home_end_and_screen_reader_activation() -> Result<(), String> {
    let count = Rc::new(Cell::new(0));
    let c = count.clone();
    let mut s = scaffold().with_on_select(move |_| c.set(c.get() + 1));
    let rect = LayoutRect::new(0.0, 0.0, 400.0, 600.0);
    assert_eq!(press(&mut s, rect, KeyCode::End), EventResponse::Consumed);
    assert_eq!(s.selected_index(), 2);
    assert_eq!(press(&mut s, rect, KeyCode::Home), EventResponse::Consumed);
    assert_eq!(s.selected_index(), 0);
    let target = s.item_id(1).ok_or("no id for item 1")?;
    s.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target,
            activate: false,
        }),
        rect,
    );
    assert_eq!(
        s.selected_index(),
        1,
        "screen reader item selects as before"
    );
    assert_eq!(count.get(), 3);
    // Direct writes to the public fields are respected.
    s.set_selected(2);
    assert_eq!(
        press(&mut s, rect, KeyCode::ArrowDown),
        EventResponse::Consumed
    );
    assert_eq!(s.selected_index(), 0);
    Ok(())
}

fn theme() -> ThemeManager {
    ThemeManager::new(
        md3_design::color::Argb::from_rgb(103, 80, 164),
        false,
        md3_design::color::ContrastLevel::Standard,
    )
}

/// Item 25: the legacy indicators now paint through the shared progress
/// primitives; the instances must be exactly the ones painted before.
#[test]
fn legacy_progress_primitives_are_unchanged() {
    let t = theme();
    let s = t.scheme();
    let rect = LayoutRect::new(10.0, 20.0, 200.0, 4.0);
    let clip = LayoutRect::new(0.0, 0.0, 500.0, 500.0);
    let mut out = Vec::new();
    Md3LinearProgress::determined(0.5).render(rect, clip, &t, &mut out);
    let expected = |bounds: [f32; 4], color: [f32; 4]| GpuPrimitiveInstance {
        bounds,
        clip_bounds: clip.to_array(),
        corner_radii: [2.0; 4],
        bg_color: color,
        ..Default::default()
    };
    assert_eq!(out.len(), 2);
    assert_eq!(
        out[0],
        expected(
            rect.to_array(),
            s.surface_container_highest.to_linear_f32_rgba()
        )
    );
    assert_eq!(
        out[1],
        expected([10.0, 20.0, 100.0, 4.0], s.primary.to_linear_f32_rgba())
    );

    let rect = LayoutRect::new(0.0, 0.0, 48.0, 48.0);
    let mut out = Vec::new();
    Md3CircularProgress::determined(0.25).render(rect, clip, &t, &mut out);
    assert_eq!(out.len(), 24);
    let radius = 22.0_f32;
    let a = -std::f32::consts::FRAC_PI_2;
    assert_eq!(
        out[0],
        GpuPrimitiveInstance {
            bounds: [
                24.0 + radius * a.cos() - 2.0,
                24.0 + radius * a.sin() - 2.0,
                4.0,
                4.0
            ],
            clip_bounds: clip.intersect(rect).to_array(),
            corner_radii: [2.0; 4],
            bg_color: s.primary.to_linear_f32_rgba(),
            ..Default::default()
        }
    );
}

/// Item 26: a grouped `Md3RadioButton` roves with the arrows like
/// `Md3RadioGroup`: Down/Right next, Up/Left previous, wrapping, skipping
/// disabled members, selecting on move and moving keyboard focus.
#[test]
fn grouped_radio_buttons_rove_with_arrows() -> Result<(), String> {
    use iron_engine_ui::core::interaction::take_focus_request;
    let controller = RadioGroupController::new(Some(0));
    let picked = Rc::new(RefCell::new(Vec::new()));
    let mut radios: Vec<Md3RadioButton> = (0..4)
        .map(|i| {
            let log = picked.clone();
            Md3RadioButton::new(format!("R{i}"))
                .in_group(&controller, i)
                .with_disabled(i == 2)
                .with_on_select(move || log.borrow_mut().push(i))
        })
        .collect();
    let rect = LayoutRect::new(0.0, 0.0, 120.0, 48.0);
    let _ = take_focus_request();
    let steps = [
        (0, KeyCode::ArrowDown, 1),
        (1, KeyCode::ArrowRight, 3), // disabled member skipped
        (3, KeyCode::ArrowDown, 0),  // wraps to the first
        (0, KeyCode::ArrowUp, 3),    // wraps to the last
        (3, KeyCode::ArrowLeft, 1),
    ];
    for (from, k, to) in steps {
        let r = radios.get_mut(from).ok_or("no radio")?;
        assert_eq!(press(r, rect, k), EventResponse::Consumed);
        assert_eq!(controller.selected(), Some(to));
    }
    assert_eq!(*picked.borrow(), vec![1, 3, 0, 3, 1]);
    assert_eq!(take_focus_request(), Some(radios[1].id));
    Ok(())
}

#[test]
fn standalone_radio_ignores_arrows() {
    let mut r = Md3RadioButton::new("solo");
    let rect = LayoutRect::new(0.0, 0.0, 120.0, 48.0);
    assert_eq!(
        press(&mut r, rect, KeyCode::ArrowDown),
        EventResponse::Ignored
    );
}

/// Item 26: segmented button and button group share event handling; this
/// fixes the behaviour both had before (arrows move focus only, wrap,
/// Home/End, Enter activates, screen reader focus vs activation).
#[test]
fn segmented_and_button_group_share_focus_semantics() -> Result<(), String> {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let log = changes.clone();
    let mut seg = Md3SegmentedButton::new(
        "s",
        vec![
            SegmentedButtonSegment::new("a"),
            SegmentedButtonSegment::new("b"),
            SegmentedButtonSegment::new("c"),
        ],
        SegmentedButtonMode::Single,
    )
    .map_err(|e| e.to_string())?
    .with_on_change(move |s| log.borrow_mut().push(s.to_vec()));
    let mut group = Md3ButtonGroup::new(
        "g",
        vec![
            ButtonGroupItem::text("a"),
            ButtonGroupItem::text("b"),
            ButtonGroupItem::text("c"),
        ],
        ButtonGroupVariant::Standard,
    )
    .with_selection(ButtonGroupSelection::Single);
    let rect = LayoutRect::new(0.0, 0.0, 300.0, 48.0);
    for w in [&mut seg as &mut dyn Widget, &mut group as &mut dyn Widget] {
        w.handle_event(&DomEvent::new(DomEventKind::Focus), rect);
        assert_eq!(press(w, rect, KeyCode::ArrowLeft), EventResponse::Consumed);
        assert_eq!(press(w, rect, KeyCode::ArrowDown), EventResponse::Ignored);
        assert_eq!(press(w, rect, KeyCode::Home), EventResponse::Consumed);
        assert_eq!(press(w, rect, KeyCode::End), EventResponse::Consumed);
        assert_eq!(press(w, rect, KeyCode::Enter), EventResponse::Consumed);
    }
    assert_eq!(seg.focus_index(), 2);
    assert_eq!(group.focus_index(), 2);
    assert_eq!(seg.selected_indices(), vec![2]);
    assert_eq!(group.selected_indices(), vec![2]);
    assert_eq!(*changes.borrow(), vec![vec![2]]);
    let target = seg.segment_ids()[0];
    seg.handle_event(
        &DomEvent::new(DomEventKind::AccessibilityItem {
            target,
            activate: false,
        }),
        rect,
    );
    assert_eq!(seg.focus_index(), 0);
    assert_eq!(seg.selected_indices(), vec![2], "focus only, no activation");
    Ok(())
}
