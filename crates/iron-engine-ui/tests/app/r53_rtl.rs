//! The component parts that used to stay left-to-right and now mirror in RTL —
//! the input group's addons, the inside of a toast, the top app bar's icon
//! and title, the date pickers' day grid and the split button.
//!
//! Each RTL test checks the visual order (what comes first is on the right)
//! and that paint, hit testing and accessibility read the same geometry.
//! The LTR golden test fingerprints what each scene draws (primitives,
//! text, overlay, hit boxes, layout boxes and accessibility bounds) and
//! compares it with the values captured before the change.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::support::*;
use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree};
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::core::theme::TextDirection;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{Md3ToastHost, Notification, NotificationController};
use md3_icons::Md3IconPaths;

// ------------------------------------------------------------------ helpers

/// A full frame of `root` in `direction` (layout, paint, hit boxes).
fn frame_in(
    root: &mut Box<dyn Widget>,
    width: f32,
    height: f32,
    direction: TextDirection,
) -> Frame {
    // The focus ring follows the thread-wide focus-visible, which the
    // last InteractionManager published. These scenes draw without one, so
    // they state a fresh manager's decision (nothing pressed yet: the ring
    // shows). On wasm every test shares one thread, and a pointer press of
    // an earlier test (r52_controls) left it off: the date picker drew no
    // ring and its print changed with the order of the tests.
    InteractionManager::new().set_focus_visible(true);
    let mut theme = ThemeManager::default();
    theme.set_text_direction(direction);
    let mut frame = Frame::default();
    let mut engine = LayoutEngine::new();
    render_widget_tree(
        root,
        &mut engine,
        &CssContext::new(width, height)
            .with_ui_metrics(theme.ui_metrics())
            .with_direction(direction),
        &theme,
        width,
        height,
        &mut RenderOutput::new(
            &mut frame.instances,
            &mut frame.text,
            &mut frame.overlay_instances,
            &mut frame.overlay_text,
            &mut frame.hits,
            &mut frame.boxes,
        ),
    );
    frame
}

/// Draws, settles the animations, and draws again. Returns the frame and
/// whether the scene went idle (`tick()` false at rest).
fn settled(
    root: &mut Box<dyn Widget>,
    width: f32,
    height: f32,
    direction: TextDirection,
) -> (Frame, bool) {
    let _ = frame_in(root, width, height, direction);
    let mut idle = false;
    for _ in 0..600 {
        if !root.tick(FRAME) {
            idle = true;
            break;
        }
        let _ = frame_in(root, width, height, direction);
    }
    (frame_in(root, width, height, direction), idle)
}

/// [`settled`] for a scene that must go idle in `direction`.
fn settled_frame(
    root: &mut Box<dyn Widget>,
    width: f32,
    height: f32,
    direction: TextDirection,
) -> Frame {
    let (frame, idle) = settled(root, width, height, direction);
    assert!(idle, "the scene goes idle in {direction:?}");
    frame
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn rect_key(r: &LayoutRect) -> String {
    format!("{:?}", (r.x, r.y, r.width, r.height))
}

/// What a frame draws, where it takes input and what it exposes, without
/// the widget ids (a global counter: they differ between runs).
fn fingerprint(root: &dyn Widget, frame: &Frame) -> u64 {
    let mut s = String::new();
    s.push_str(&format!("{:?}", frame.instances));
    // An effect added later and left empty draws nothing.
    s.push_str(&format!("{:?}", frame.text).replace(", ink: None", ""));
    s.push_str(&format!("{:?}", frame.overlay_instances));
    s.push_str(&format!("{:?}", frame.overlay_text).replace(", ink: None", ""));
    for hit in &frame.hits {
        s.push_str(&format!(
            "{}{}{}{}",
            rect_key(&hit.rect),
            rect_key(&hit.clip),
            hit.z_layer,
            hit.is_focusable
        ));
    }
    let mut boxes: Vec<String> = frame.boxes.values().map(rect_key).collect();
    boxes.sort();
    s.push_str(&boxes.join(";"));
    let tree = AccessibilityTree::build_from_tree(root, &frame.boxes);
    let mut nodes: Vec<String> = tree
        .nodes
        .values()
        .map(|n| format!("{:?}{}{:?}", n.role, rect_key(&n.bounds), n.label))
        .collect();
    nodes.sort();
    s.push_str(&nodes.join(";"));
    fnv(&s)
}

/// Layout of a single widget in `direction`.
fn layout_dir(w: &mut dyn Widget, width: f32, direction: TextDirection) -> LayoutRect {
    let mut engine = LayoutEngine::new();
    let ctx = CssContext::new(width, 800.0).with_direction(direction);
    let node = w.layout(&mut engine, &ctx);
    engine.compute_layout(node, width, 800.0).unwrap();
    engine
        .get_layout_rect(node, iron_engine_ui::layout::Point::ZERO)
        .unwrap()
}

/// `r` reflected inside `c`.
fn mirror(r: LayoutRect, c: LayoutRect) -> LayoutRect {
    LayoutRect::new(
        c.x + c.width - (r.x - c.x) - r.width,
        r.y,
        r.width,
        r.height,
    )
}

fn assert_mirror_of(rtl: LayoutRect, ltr: LayoutRect, c: LayoutRect, what: &str) {
    let m = mirror(ltr, c);
    assert!(
        (rtl.x - m.x).abs() < 0.01
            && (rtl.width - m.width).abs() < 0.01
            && (rtl.y - m.y).abs() < 0.01,
        "{what}: RTL {rtl:?} is not the mirror of LTR {ltr:?} (expected {m:?})"
    );
}

fn text_x(text: &[TextDrawCommand], pick: impl Fn(&TextDrawCommand) -> bool, what: &str) -> f32 {
    text.iter()
        .find(|c| pick(c))
        .map(|c| c.x)
        .unwrap_or_else(|| panic!("{what} is drawn"))
}

fn named(label: &'static str) -> impl Fn(&TextDrawCommand) -> bool {
    move |c| c.text.as_str() == label
}

fn icon(path: &'static str) -> impl Fn(&TextDrawCommand) -> bool {
    move |c| c.icon_path == Some(path)
}

// ------------------------------------------------------------------ scenes

fn input_group() -> Md3InputGroup {
    Md3InputGroup::new(Md3TextField::new("Site"))
        .with_leading_text("https://")
        .with_trailing_text(".com.br")
}

fn toast_host() -> Md3ToastHost {
    let controller = NotificationController::new().with_position(ToastPosition::TopCenter);
    controller.show(
        Notification::info("File saved")
            .with_title("Ready")
            .with_action_label("Undo")
            .with_dismissible(true),
    );
    Md3ToastHost::new(controller, FlexContainer::col())
}

fn top_app_bar() -> Md3TopAppBar {
    Md3TopAppBar::new("Inbox").with_leading_icon(Md3IconPaths::MENU)
}

fn date_picker() -> Md3DatePicker {
    let mut p = Md3DatePicker::new(2026, 11)
        .with_today(CalendarDate::new(2026, 11, 16))
        .with_selected_date(CalendarDate::new(2026, 11, 20));
    p.is_focused = true;
    p
}

fn range_picker() -> Md3DateRangePicker {
    Md3DateRangePicker::new(2026, 11)
        .with_today(CalendarDate::new(2026, 11, 16))
        .with_range(
            CalendarDate::new(2026, 11, 10),
            Some(CalendarDate::new(2026, 11, 12)),
        )
}

fn split_button() -> Md3SplitButton {
    Md3SplitButton::new("Save", "More options").with_icon(Md3IconPaths::HOME)
}

/// Every scene whose LTR drawing must not change, at its viewport size.
fn ltr_scenes() -> Vec<(&'static str, Box<dyn Widget>, f32, f32)> {
    vec![
        ("input_group", Box::new(input_group()), 480.0, 200.0),
        ("toast", Box::new(toast_host()), 600.0, 400.0),
        ("top_app_bar", Box::new(top_app_bar()), 480.0, 200.0),
        ("date_picker", Box::new(date_picker()), 320.0, 600.0),
        ("range_picker", Box::new(range_picker()), 360.0, 600.0),
        ("split_button", Box::new(split_button()), 480.0, 200.0),
    ]
}

/// Recorded with the code before the RTL mirroring (every scene of `ltr_scenes`).
const LTR_GOLDEN: &[(&str, u64)] = &[
    ("input_group", 0x8db0_ce36_8680_1ad2),
    ("toast", 0x2541_9c85_71ed_56aa),
    ("top_app_bar", 0xc7f3_6942_3c25_dc21),
    // The weekday headers announce the whole name;
    // with the initials as label the print is the 0x6059_2da5_07ef_00e8 of
    // before the mirroring.
    // At 320 dp the seven columns take the side margins (45.7 dp a day).
    ("date_picker", 0x6715_0701_20eb_3f53),
    // Neighbouring months' days are shown, as in Md3DatePicker.
    ("range_picker", 0xaf8c_fda7_2057_2f94),
    ("split_button", 0x7b6d_a279_86e6_1e82),
];

#[test]
// The values were recorded with the embedded fonts: without them the text
// measures differently (the facade without default features).
#[cfg_attr(
    not(all(feature = "font-geist", feature = "font-roboto")),
    ignore = "the golden values are of the embedded fonts"
)]
fn r53_rtl_ltr_drawing_is_the_one_from_before() {
    let mut report = Vec::new();
    for (name, mut root, w, h) in ltr_scenes() {
        // The toast host does not go idle while a toast is on screen.
        let (frame, _) = settled(&mut root, w, h, TextDirection::Ltr);
        let print = fingerprint(root.as_ref(), &frame);
        let expected = LTR_GOLDEN.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
        if expected != Some(print) {
            report.push(format!("(\"{name}\", 0x{print:016x}),"));
        }
    }
    assert!(
        report.is_empty(),
        "LTR drawing changed:\n{}",
        report.join("\n")
    );
}

// ------------------------------------------------------------------

/// The 1 dp dividers of an input group (x of their centre line).
fn divider_xs(frame: &Frame) -> Vec<f32> {
    let mut xs: Vec<f32> = frame
        .instances
        .iter()
        .filter(|p| p.bounds[2] == 1.0)
        .map(|p| p.bounds[0] + 0.5)
        .collect();
    xs.sort_by(f32::total_cmp);
    xs
}

#[test]
fn r53_rtl_input_group_addons_and_dividers_mirror() {
    let parts = |direction| {
        let mut root: Box<dyn Widget> = Box::new(input_group());
        let frame = settled_frame(&mut root, 480.0, 200.0, direction);
        let group = root.downcast_ref::<Md3InputGroup>().unwrap();
        let rect = |i: usize| frame.boxes[&group.children()[i].id()];
        let (leading, field, trailing) = (rect(0), rect(1), rect(2));
        (leading, field, trailing, divider_xs(&frame), frame)
    };
    let (l, f, t, ltr_dividers, _) = parts(TextDirection::Ltr);
    assert!(l.x < f.x && f.x < t.x, "LTR: https:// | field | .com.br");
    assert_eq!(ltr_dividers, vec![l.x + l.width, t.x], "LTR dividers");
    let (l, f, t, dividers, frame) = parts(TextDirection::Rtl);
    assert!(
        l.x > f.x && f.x > t.x,
        "RTL: the leading addon is on the right"
    );
    // A divider on each boundary between the parts, as in LTR.
    assert_eq!(
        dividers,
        vec![t.x + t.width, l.x],
        "RTL: one divider on each boundary"
    );
    // The addon texts are drawn inside their parts.
    let https = text_x(&frame.text, named("https://"), "https://");
    let com = text_x(&frame.text, named(".com.br"), ".com.br");
    assert!(https > l.x && https < l.x + l.width, "https:// in its part");
    assert!(com > t.x && com < t.x + t.width, ".com.br in its part");
}

// ------------------------------------------------------------------

/// The toast, its action and its close button (accessibility bounds) and
/// a frame of the toast host in `direction`.
fn toast_parts(direction: TextDirection) -> (LayoutRect, LayoutRect, LayoutRect, Frame) {
    let mut root: Box<dyn Widget> = Box::new(toast_host());
    let (frame, _) = settled(&mut root, 600.0, 400.0, direction);
    let host = root.downcast_ref::<Md3ToastHost>().unwrap();
    assert_eq!(host.painted(), 1, "the toast is on screen");
    let nodes = host.virtual_accessibility_nodes(LayoutRect::new(0.0, 0.0, 600.0, 400.0));
    let toast = nodes
        .iter()
        .find(|n| n.role == AccessibilityRole::Status)
        .unwrap()
        .bounds;
    let button = |label: &str| {
        nodes
            .iter()
            .find(|n| n.role == AccessibilityRole::Button && n.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("{label} button"))
            .bounds
    };
    let (action, close) = (button("Undo"), button("Close"));
    (toast, action, close, frame)
}

#[test]
fn r53_rtl_toast_interior_mirrors() {
    let (lt, la, lc, _) = toast_parts(TextDirection::Ltr);
    let (t, a, c, frame) = toast_parts(TextDirection::Rtl);
    assert_eq!(rect_key(&lt), rect_key(&t), "a centred toast stays put");
    assert_mirror_of(c, lc, t, "close button");
    assert_mirror_of(a, la, t, "action");
    assert!(c.x < a.x, "RTL: the close button is left of the action");
    // Paint follows: the severity icon on the right, then the texts, then
    // the action label and the close icon on the left.
    let text = &frame.overlay_text;
    let close_icon = text_x(text, icon(Md3IconPaths::CLOSE), "close icon");
    let severity = text
        .iter()
        .find(|c| c.icon_path.is_some() && c.icon_path != Some(Md3IconPaths::CLOSE))
        .map(|c| c.x)
        .unwrap();
    let title = text_x(text, named("Ready"), "title");
    let message = text_x(text, named("File saved"), "message");
    let action = text_x(text, named("Undo"), "action label");
    assert!(
        close_icon >= c.x && close_icon < c.x + c.width,
        "the close icon ({close_icon}) is drawn in its button {c:?}"
    );
    assert!(
        action >= a.x && action < a.x + a.width,
        "the action label ({action}) is drawn in its button {a:?}"
    );
    assert!(
        severity > t.x + t.width * 0.5,
        "RTL: the severity icon ({severity}) is at the right of {t:?}"
    );
    for (what, x) in [("title", title), ("message", message)] {
        assert!(
            x > a.x + a.width && x < severity,
            "RTL: the {what} ({x}) is between the action and the icon ({severity})"
        );
    }
}

// ------------------------------------------------------------------

#[test]
fn r53_rtl_top_app_bar_icon_and_title_mirror() {
    let parts = |direction| {
        let mut root: Box<dyn Widget> = Box::new(top_app_bar());
        let frame = settled_frame(&mut root, 480.0, 200.0, direction);
        let bar = root.downcast_ref::<Md3TopAppBar>().unwrap();
        let rect = frame.boxes[&bar.id];
        let heading = bar.virtual_accessibility_nodes(rect)[0].bounds;
        let menu = text_x(&frame.text, icon(Md3IconPaths::MENU), "menu icon");
        let title = frame
            .text
            .iter()
            .find(|c| c.text.as_str() == "Inbox")
            .cloned()
            .expect("title");
        (rect, heading, menu, title)
    };
    let (lr, lh, lmenu, ltitle) = parts(TextDirection::Ltr);
    let (r, h, menu, title) = parts(TextDirection::Rtl);
    assert_eq!(rect_key(&lr), rect_key(&r));
    // The icon: 24 dp from the start edge, the right in RTL.
    assert!(
        (menu - (r.x + r.width - (lmenu - lr.x) - 24.0)).abs() < 0.01,
        "RTL: the menu icon ({menu}) is the mirror of LTR ({lmenu})"
    );
    // The title is right-aligned, ending before the icon.
    assert!(ltitle.x > lmenu, "LTR: the title follows the icon");
    assert!(
        title.x < menu - 12.0 && title.x > r.x + r.width * 0.5,
        "RTL: the title ({}) is at the right, left of the icon ({menu})",
        title.x
    );
    assert_eq!(title.baseline_y, ltitle.baseline_y);
    assert_mirror_of(h, lh, r, "title heading");
}

// ------------------------------------------------------------------

fn first_x(text: &[TextDrawCommand], label: &'static str) -> f32 {
    text_x(text, named(label), label)
}

#[test]
fn r53_rtl_date_picker_grid_runs_right_to_left() {
    let mut ltr = date_picker();
    let lr = layout_dir(&mut ltr, 320.0, TextDirection::Ltr);
    let mut p = date_picker();
    let r = layout_dir(&mut p, 320.0, TextDirection::Rtl);
    // Nov 1 2026 is a Sunday, the first column of the grid.
    for i in [0, 1, 6, 7, 19, 41] {
        assert_mirror_of(
            p.day_bounds(r, i).unwrap(),
            ltr.day_bounds(lr, i).unwrap(),
            r,
            &format!("day cell {i}"),
        );
    }
    // The weekday headers follow the columns.
    let headers = |p: &Md3DatePicker, r| {
        p.virtual_accessibility_nodes(r)
            .into_iter()
            .filter(|n| n.role == AccessibilityRole::ColumnHeader)
            .map(|n| n.bounds)
            .collect::<Vec<_>>()
    };
    for (i, (a, b)) in headers(&ltr, lr).iter().zip(headers(&p, r)).enumerate() {
        assert_mirror_of(b, *a, r, &format!("weekday header {i}"));
    }
    // Paint: the first day and the first initial are on the right.
    let (prims, text) = paint(&p, r);
    assert!(
        first_x(&text, "1") > first_x(&text, "2"),
        "RTL: day 1 is right of day 2"
    );
    assert!(
        first_x(&text, "S") > first_x(&text, "T"),
        "RTL: Sunday's initial is right of Tuesday's"
    );
    let selected = p.day_bounds(r, 19).unwrap();
    assert!(
        prims.iter().any(|q| q.shadow_data == [1.0, 2.0, 0.0, 0.12]
            && (q.bounds[0] + q.bounds[2] * 0.5 - (selected.x + selected.width * 0.5)).abs()
                < 0.01),
        "RTL: the selected pill is painted on the selected cell {selected:?}"
    );
    // Keyboard: ArrowLeft moves to the next day, the one on the left.
    p.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    p.set_focused_date(CalendarDate::new(2026, 11, 1));
    p.handle_event(&key(LEFT), r);
    assert_eq!(
        p.focused_date().day,
        2,
        "RTL: ArrowLeft moves to the day on the left"
    );
    p.handle_event(&key(RIGHT), r);
    assert_eq!(p.focused_date().day, 1, "RTL: ArrowRight moves back");
    // Pointer: a tap on a cell picks the date drawn there.
    let (x, y) = center(p.day_bounds(r, 2).unwrap());
    click(&mut p, r, x, y);
    assert_eq!(p.selected_date, Some(CalendarDate::new(2026, 11, 3)));
}

#[test]
fn r53_rtl_date_range_picker_grid_runs_right_to_left() {
    let mut ltr = range_picker();
    let lr = layout_dir(&mut ltr, 360.0, TextDirection::Ltr);
    let mut p = range_picker();
    let r = layout_dir(&mut p, 360.0, TextDirection::Rtl);
    for i in [0, 1, 6, 9, 11, 34] {
        assert_mirror_of(
            p.day_bounds(r, i).unwrap(),
            ltr.day_bounds(lr, i).unwrap(),
            r,
            &format!("range day cell {i}"),
        );
    }
    // Accessibility reads the same cells.
    let cell = |label: &str| {
        p.virtual_accessibility_nodes(r)
            .into_iter()
            .find(|n| {
                n.role == AccessibilityRole::GridCell
                    && n.label.as_deref().is_some_and(|l| l.starts_with(label))
            })
            .unwrap_or_else(|| panic!("cell {label}"))
            .bounds
    };
    assert_eq!(
        // The days are read with the long date, as in Md3DatePicker.
        rect_key(&cell(
            &iron_engine_ui::locale::DateFormat::long(
                &iron_engine_ui::locale::CalendarLocale::en_us()
            )
            .format(CalendarDate::new(2026, 11, 10))
        )),
        rect_key(&p.day_bounds(r, 9).unwrap())
    );
    let (prims, text) = paint(&p, r);
    assert!(
        first_x(&text, "S") > first_x(&text, "T"),
        "RTL: Sunday's initial is right of Tuesday's"
    );
    assert!(
        first_x(&text, "10") > first_x(&text, "12"),
        "RTL: the range runs to the left"
    );
    // The start's half band is on its inner side: the left in RTL.
    let start = p.day_bounds(r, 9).unwrap();
    let mid = start.x + start.width * 0.5;
    assert!(
        prims.iter().any(|q| (q.bounds[0] - start.x).abs() < 0.01
            && (q.bounds[0] + q.bounds[2] - mid).abs() < 0.01),
        "RTL: the start's half band runs from {} to its centre {mid}",
        start.x
    );
    // Keyboard: ArrowLeft moves to the next day.
    p.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    let before = p.focused_date();
    p.handle_event(&key(LEFT), r);
    assert_eq!(
        p.focused_date(),
        before.add_days(1),
        "RTL: ArrowLeft moves to the day on the left"
    );
    p.handle_event(&key(RIGHT), r);
    assert_eq!(p.focused_date(), before, "RTL: ArrowRight moves back");
}

// ------------------------------------------------------------------

#[test]
fn r53_rtl_split_button_segments_swap() {
    let mut ltr = split_button();
    let lr = layout_dir(&mut ltr, 480.0, TextDirection::Ltr);
    let (ll, lt) = ltr.part_rects(lr);
    let mut b = split_button();
    let r = layout_dir(&mut b, 480.0, TextDirection::Rtl);
    let (l, t) = b.part_rects(r);
    assert_mirror_of(l, ll, r, "leading segment");
    assert_mirror_of(t, lt, r, "trailing segment");
    assert!(l.x > t.x, "RTL: the leading segment is on the right");
    // The outer corners are rounded: the leading segment on its right.
    let radii = b.corner_radii(
        SplitButtonPart::Leading,
        &md3_design::ThemeManager::default(),
    );
    let lradii = ltr.corner_radii(
        SplitButtonPart::Leading,
        &md3_design::ThemeManager::default(),
    );
    assert_eq!(
        radii,
        [lradii[1], lradii[0], lradii[3], lradii[2]],
        "RTL: the leading segment's corners mirror"
    );
    // Paint: the containers, the icon, the label and the chevron.
    let (prims, text) = paint(&b, r);
    assert_eq!(
        rect_key(&LayoutRect::new(
            prims[0].bounds[0],
            prims[0].bounds[1],
            prims[0].bounds[2],
            prims[0].bounds[3]
        )),
        rect_key(&l)
    );
    assert_eq!(prims[0].corner_radii, radii, "the painted leading corners");
    let home = text_x(&text, icon(Md3IconPaths::HOME), "icon");
    let label = text_x(&text, named("Save"), "label");
    let chevron = text_x(&text, icon(Md3IconPaths::ARROW_DROP_DOWN), "chevron");
    assert!(
        home > label && label > chevron,
        "RTL: icon ({home}), label ({label}), chevron ({chevron}) from the right"
    );
    assert!(
        home + 18.0 <= l.x + l.width && label >= l.x,
        "inside the leading segment"
    );
    // Accessibility and the pointer read the same segments.
    let nodes = b.virtual_accessibility_nodes(r);
    assert_eq!(rect_key(&nodes[0].bounds), rect_key(&l));
    assert_eq!(rect_key(&nodes[1].bounds), rect_key(&t));
    let (x, y) = center(t);
    click(&mut b, r, x, y);
    assert!(
        b.is_expanded(),
        "RTL: a tap on the left segment opens the menu"
    );
    // The focus ring is drawn around the focused segment.
    b.handle_event(&DomEvent::new(DomEventKind::Focus), r);
    b.handle_event(&key(HOME), r);
    match b.focus_ring(r, &md3_design::theme::ThemeManager::default()) {
        iron_engine_ui::core::widget::FocusRing::Shape { rect, radii: ring } => {
            assert_eq!(rect_key(&rect), rect_key(&l));
            assert_eq!(ring, radii);
        }
        iron_engine_ui::core::widget::FocusRing::Own => panic!("a ring shape"),
    }
}

#[test]
fn r53_rtl_mirrored_parts_go_idle_in_both_directions() {
    let scenes: Vec<(Box<dyn Widget>, f32)> = vec![
        (Box::new(input_group()), 480.0),
        (Box::new(top_app_bar()), 480.0),
        (Box::new(date_picker()), 320.0),
        (Box::new(range_picker()), 360.0),
        (Box::new(split_button()), 480.0),
    ];
    for (mut root, w) in scenes {
        // A direction change on the same widget repaints and then rests.
        let ltr = settled_frame(&mut root, w, 600.0, TextDirection::Ltr);
        let rtl = settled_frame(&mut root, w, 600.0, TextDirection::Rtl);
        let back = settled_frame(&mut root, w, 600.0, TextDirection::Ltr);
        assert_ne!(
            format!("{:?}{:?}", ltr.instances, ltr.text),
            format!("{:?}{:?}", rtl.instances, rtl.text),
            "RTL draws differently"
        );
        assert_eq!(
            fingerprint(root.as_ref(), &ltr),
            fingerprint(root.as_ref(), &back),
            "back to LTR draws as before"
        );
    }
}
