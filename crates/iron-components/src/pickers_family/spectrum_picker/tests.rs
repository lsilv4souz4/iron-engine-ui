//! Tests of the spectrum picker.
//! Split out of `spectrum_picker.rs`; every public item keeps its
//! `crate::widgets::spectrum_picker` path.

use super::*;

fn square_rect() -> LayoutRect {
    LayoutRect::new(
        0.0,
        0.0,
        200.0,
        md3_design::ComponentMetrics::MATERIAL3
            .spectrum
            .square_height,
    )
}

fn bar_rect() -> LayoutRect {
    LayoutRect::new(
        0.0,
        0.0,
        220.0,
        md3_design::ComponentMetrics::MATERIAL3.spectrum.bar_height,
    )
}

fn control_id(picker: &Md3SpectrumPicker, part: Part) -> Option<WidgetId> {
    picker.inner.children().iter().find_map(|c| {
        c.downcast_ref::<Control>()
            .filter(|c| c.part == part)
            .map(|c| c.id)
    })
}

fn swatches_id(picker: &Md3SpectrumPicker) -> Option<WidgetId> {
    picker
        .inner
        .children()
        .iter()
        .find_map(|c| c.downcast_ref::<Swatches>().map(|s| s.id))
}

fn send(picker: &mut Md3SpectrumPicker, id: Option<WidgetId>, kind: DomEventKind, r: LayoutRect) {
    let Some(id) = id else {
        return;
    };
    picker.dispatch_event_to_target(id, &DomEvent::new(kind), r);
}

fn key(code: u32, shift: bool) -> DomEventKind {
    DomEventKind::KeyDown {
        key_code: code,
        shift,
        ctrl: false,
        alt: false,
    }
}

#[test]
fn hsv_round_trip() {
    let zero = Hsv {
        h: 0.0,
        s: 0.0,
        v: 0.0,
    };
    for (r, g, b, h) in [(255, 0, 0, 0.0), (0, 255, 0, 120.0), (0, 0, 255, 240.0)] {
        let hsv = rgb_to_hsv(r, g, b, zero);
        assert!((hsv.h - h).abs() < 1e-9 && hsv.s == 1.0 && hsv.v == 1.0);
        assert_eq!(hsv_to_rgb(hsv), (r, g, b));
    }
    for (r, g, b) in [(18, 52, 86), (250, 128, 7), (1, 2, 3), (200, 200, 201)] {
        assert_eq!(hsv_to_rgb(rgb_to_hsv(r, g, b, zero)), (r, g, b));
    }
}

#[test]
fn gray_and_black_keep_hue() {
    let blue = rgb_to_hsv(
        0,
        0,
        255,
        Hsv {
            h: 0.0,
            s: 0.0,
            v: 0.0,
        },
    );
    let gray = rgb_to_hsv(128, 128, 128, blue);
    assert_eq!(gray.h, 240.0);
    assert_eq!(gray.s, 0.0);
    let black = rgb_to_hsv(0, 0, 0, blue);
    assert_eq!((black.h, black.s, black.v), (240.0, 1.0, 0.0));
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(0, 0, 255));
    picker.set_color(Argb::from_rgb(0, 0, 0));
    assert_eq!(picker.hsv().0, 240.0);
}

#[test]
fn click_in_square_sets_saturation_and_value() {
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(255, 0, 0));
    let id = control_id(&picker, Part::Square);
    send(
        &mut picker,
        id,
        DomEventKind::PointerDown {
            x: 50.0,
            y: md3_design::ComponentMetrics::MATERIAL3
                .spectrum
                .square_height
                * 0.25,
            button: 0,
        },
        square_rect(),
    );
    let (h, s, v) = picker.hsv();
    assert_eq!(h, 0.0);
    assert!((s - 0.25).abs() < 1e-6);
    assert!((v - 0.75).abs() < 1e-6);
    assert_eq!(picker.color(), Argb::from_rgb(191, 143, 143));
}

#[test]
fn drag_on_hue_bar_keeps_saturation_and_value() {
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(200, 100, 100));
    let (_, s0, v0) = picker.hsv();
    let id = control_id(&picker, Part::Hue);
    let r = bar_rect();
    send(
        &mut picker,
        id,
        DomEventKind::PointerDown {
            x: 20.0,
            y: 12.0,
            button: 0,
        },
        r,
    );
    // Track spans 10..210: the middle is 180°.
    send(
        &mut picker,
        id,
        DomEventKind::PointerMove { x: 110.0, y: 30.0 },
        r,
    );
    let (h, s, v) = picker.hsv();
    assert!((h - 180.0).abs() < 1e-6, "{h}");
    assert_eq!((s, v), (s0, v0));
    send(
        &mut picker,
        id,
        DomEventKind::PointerUp {
            x: 110.0,
            y: 30.0,
            button: 0,
        },
        r,
    );
    send(
        &mut picker,
        id,
        DomEventKind::PointerMove { x: 10.0, y: 12.0 },
        r,
    );
    assert!(
        (picker.hsv().0 - 180.0).abs() < 1e-6,
        "no drag after release"
    );
}

#[test]
fn arrows_move_thumbs() {
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(255, 0, 0));
    let hue = control_id(&picker, Part::Hue);
    send(&mut picker, hue, DomEventKind::Focus, bar_rect());
    send(&mut picker, hue, key(39, false), bar_rect());
    assert_eq!(picker.hsv().0, 1.0);
    send(&mut picker, hue, key(39, true), bar_rect());
    assert_eq!(picker.hsv().0, 11.0);
    let square = control_id(&picker, Part::Square);
    send(&mut picker, square, DomEventKind::Focus, square_rect());
    send(&mut picker, square, key(37, true), square_rect());
    send(&mut picker, square, key(40, false), square_rect());
    let (_, s, v) = picker.hsv();
    assert!((s - 0.9).abs() < 1e-9 && (v - 0.99).abs() < 1e-9);
}

#[test]
fn alpha_bar_is_optional() {
    let picker = Md3SpectrumPicker::new(Argb::from_rgb(1, 2, 3));
    assert!(!picker.has_alpha());
    assert!(control_id(&picker, Part::Alpha).is_none());
    let mut picker = picker.with_alpha(true);
    assert!(control_id(&picker, Part::Alpha).is_some());
    let id = control_id(&picker, Part::Alpha);
    send(
        &mut picker,
        id,
        DomEventKind::PointerDown {
            x: 110.0,
            y: 12.0,
            button: 0,
        },
        bar_rect(),
    );
    assert_eq!(picker.color().a(), 128);
    assert!(picker.hex_text().ends_with("80"));
}

#[test]
fn hex_input_with_alpha() {
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(1, 2, 3)).with_alpha(true);
    let id = Some(picker.hex_id);
    send(
        &mut picker,
        id,
        DomEventKind::AccessibilitySetValue("#FF000080".into()),
        square_rect(),
    );
    assert_eq!(picker.color(), Argb::from_argb(0x80, 0xFF, 0, 0));
    assert_eq!(picker.hex_error(), None);
    send(
        &mut picker,
        id,
        DomEventKind::AccessibilitySetValue("#zz".into()),
        square_rect(),
    );
    assert!(picker.hex_error().is_some());
    assert_eq!(picker.color(), Argb::from_argb(0x80, 0xFF, 0, 0));
    // Without alpha, 8 digits are not a color.
    let mut plain = Md3SpectrumPicker::new(Argb::from_rgb(1, 2, 3));
    let id = Some(plain.hex_id);
    send(
        &mut plain,
        id,
        DomEventKind::AccessibilitySetValue("#FF000080".into()),
        square_rect(),
    );
    assert!(plain.hex_error().is_some());
}

#[test]
fn preset_click_selects() {
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(1, 2, 3))
        .with_presets(vec![Argb::from_rgb(10, 20, 30), Argb::from_rgb(0, 128, 0)]);
    let id = swatches_id(&picker);
    let r = LayoutRect::new(0.0, 0.0, 280.0, 100.0);
    let geometry = SwatchGeometry::new(280.0, 2, 0, UiMetrics::default());
    let cell = geometry.cell(r, 2, 0, 1);
    let mut click = DomEvent::new(DomEventKind::Click);
    click.client_x = cell.x + 4.0;
    click.client_y = cell.y + 4.0;
    if let Some(id) = id {
        picker.dispatch_event_to_target(id, &click, r);
    }
    assert_eq!(picker.color(), Argb::from_rgb(0, 128, 0));
    assert_eq!(picker.hex_text(), "#008000");
}

#[test]
fn recent_list_is_updated_deduped_and_capped() {
    let recent = Signal::new(vec![Argb::from_rgb(9, 9, 9)]);
    let colors: Vec<Argb> = (0..10).map(|i| Argb::from_rgb(i * 20, 0, 0)).collect();
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(1, 2, 3))
        .with_presets(colors.clone())
        .with_recent(recent);
    let id = swatches_id(&picker);
    send(&mut picker, id, DomEventKind::Focus, square_rect());
    for _ in 0..10 {
        send(&mut picker, id, key(13, false), square_rect());
        send(&mut picker, id, key(39, false), square_rect());
    }
    let list = recent.with(|v| v.clone());
    assert_eq!(list.len(), RECENT_MAX);
    assert_eq!(list.first().copied(), colors.last().copied());
    // Selecting an existing one moves it to the front without repeating.
    send(&mut picker, id, key(36, false), square_rect());
    send(&mut picker, id, key(13, false), square_rect());
    let list = recent.with(|v| v.clone());
    assert_eq!(list.len(), RECENT_MAX);
    assert_eq!(list.first().copied(), colors.first().copied());
    assert_eq!(
        list.iter()
            .filter(|c| Some(**c) == colors.first().copied())
            .count(),
        1
    );
}

#[test]
fn on_change_fires_for_user_changes_only() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(255, 0, 0))
        .with_on_change(move |c| log.borrow_mut().push(c));
    picker.set_color(Argb::from_rgb(0, 0, 255));
    assert!(seen.borrow().is_empty());
    let id = control_id(&picker, Part::Hue);
    send(
        &mut picker,
        id,
        DomEventKind::PointerDown {
            x: 10.0,
            y: 12.0,
            button: 0,
        },
        bar_rect(),
    );
    assert_eq!(seen.borrow().as_slice(), &[Argb::from_rgb(255, 0, 0)]);
    assert_eq!(picker.hex_text(), "#FF0000");
}

#[test]
fn rgb_inputs_update_color() {
    let mut picker = Md3SpectrumPicker::new(Argb::from_rgb(10, 20, 30));
    let id = picker.rgb_ids.get(1).copied();
    send(
        &mut picker,
        id,
        DomEventKind::AccessibilitySetValue("200".into()),
        square_rect(),
    );
    assert_eq!(picker.color(), Argb::from_rgb(10, 200, 30));
    let without = Md3SpectrumPicker::new(Argb::from_rgb(10, 20, 30)).with_rgb_inputs(false);
    assert!(without.children().len() < picker.children().len());
}

#[test]
fn settles_idle() {
    let mut picker =
        Md3SpectrumPicker::new(Argb::from_rgb(10, 20, 30)).with_recent(Signal::new(Vec::new()));
    for _ in 0..3 {
        picker.tick(0.016);
    }
    assert!(!picker.tick(0.016));
}
