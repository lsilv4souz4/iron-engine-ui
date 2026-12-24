//! RTL mirroring and accessibility in `iron-components`.
//!
//! The RTL tests check the visual order (item 0 on the right, ArrowLeft
//! moving to the item on its left), not only the indices. The LTR golden
//! test proves the mirroring left LTR pixel-identical: it fingerprints what
//! each page draws (primitives, text, overlay, hit boxes and layout boxes)
//! and compares it with the values captured before the change.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;

use crate::support::*;
use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibilityTree};
use iron_engine_ui::core::theme::TextDirection;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::Step;
use iron_engine_ui::widgets::{
    ButtonGroupItem, ButtonGroupSelection, ButtonGroupVariant, FabMenuItem, Md3BottomSheet,
    Md3ButtonGroup, Md3FabMenu, Md3SegmentedButton, Md3SplitPane, Md3ToastHost, Notification,
    NotificationController, SegmentedButtonMode, SegmentedButtonSegment, SplitPaneAxis,
};
use md3_icons::Md3IconPaths;

// ------------------------------------------------------------------ helpers

/// A full frame of `root` in `direction` (layout, paint, hit boxes).
fn frame_in(
    root: &mut Box<dyn Widget>,
    width: f32,
    height: f32,
    direction: TextDirection,
) -> Frame {
    let mut theme = ThemeManager::default();
    // The tree takes the direction from the theme.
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

/// Draws, settles the animations, and draws again.
fn settled_frame(
    root: &mut Box<dyn Widget>,
    width: f32,
    height: f32,
    direction: TextDirection,
) -> Frame {
    let _ = frame_in(root, width, height, direction);
    for _ in 0..600 {
        if !root.tick(FRAME) {
            break;
        }
        let _ = frame_in(root, width, height, direction);
    }
    frame_in(root, width, height, direction)
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn rect_key(r: &LayoutRect) -> String {
    format!("{:?}", (r.x, r.y, r.width, r.height))
}

/// What a frame draws and where it takes input, without the widget ids
/// (they come from a global counter and differ between runs).
fn fingerprint(frame: &Frame) -> u64 {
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
    fnv(&s)
}

fn seg(label: &str) -> SegmentedButtonSegment {
    SegmentedButtonSegment::new(label)
}

fn segmented() -> Md3SegmentedButton {
    Md3SegmentedButton::new(
        "View",
        vec![
            seg("Day"),
            seg("Week").with_icon(Md3IconPaths::HOME),
            seg("Month"),
        ],
        SegmentedButtonMode::Single,
    )
    .unwrap()
    .with_selected_indices(vec![1])
}

fn button_group(variant: ButtonGroupVariant) -> Md3ButtonGroup {
    Md3ButtonGroup::new(
        "Group",
        vec![
            ButtonGroupItem::text("One"),
            ButtonGroupItem::text("Two").with_icon(Md3IconPaths::HOME),
            ButtonGroupItem::icon(Md3IconPaths::SEARCH, "Search"),
        ],
        variant,
    )
    .with_selection(ButtonGroupSelection::Single)
    .with_selected_indices(vec![0])
}

fn toolbar() -> Md3Toolbar {
    Md3Toolbar::new("Bar")
        .with_items(
            ToolbarSlot::Start,
            vec![
                ToolbarItem::icon(Md3IconPaths::HOME, "Home"),
                ToolbarItem::icon(Md3IconPaths::SEARCH, "Search"),
            ],
        )
        .with_item(ToolbarSlot::Center, ToolbarItem::button("Center"))
        .with_items(
            ToolbarSlot::End,
            vec![ToolbarItem::toggle(
                Md3IconPaths::FAVORITE,
                "Favorite",
                true,
            )],
        )
}

fn floating() -> Md3FloatingToolbar {
    Md3FloatingToolbar::new(
        "Floating",
        vec![
            ToolbarAction::new("Home", Md3IconPaths::HOME),
            ToolbarAction::new("Search", Md3IconPaths::SEARCH),
            ToolbarAction::new("Edit", Md3IconPaths::EDIT),
        ],
    )
    .with_fab(Md3IconPaths::ADD, "New")
}

#[cfg(feature = "components-media")]
fn carousel() -> Md3Carousel {
    let pages = (0..5)
        .map(|i| Box::new(Md3Text::new(format!("Page {i}"))) as Box<dyn Widget>)
        .collect();
    Md3Carousel::new(pages, CarouselController::default()).with_page_width(160.0)
}

fn split_pane() -> Md3SplitPane {
    Md3SplitPane::new(
        "Split",
        SplitPaneAxis::Horizontal,
        vec![
            Box::new(Md3Text::new("A")),
            Box::new(Md3Text::new("B")),
            Box::new(Md3Text::new("C")),
        ],
    )
    .with_ratios(&[0.2, 0.3, 0.5])
}

fn stepper(orientation: StepperOrientation) -> Md3Stepper {
    Md3Stepper::new(
        "Steps",
        vec![
            Step::new("Account").with_subtitle("Data"),
            Step::new("Address"),
            Step::new("Fim"),
        ],
    )
    .with_orientation(orientation)
    .with_mode(StepperMode::Free)
    .with_active(1)
}

fn timeline(align: TimelineAlign, orientation: TimelineOrientation) -> Md3Timeline {
    Md3Timeline::new(vec![
        TimelineEvent::new("Order")
            .with_subtitle("Received")
            .with_time("09:00")
            .with_content(Md3Text::new("Detail")),
        TimelineEvent::new("Sending").with_time("12:00"),
        TimelineEvent::new("Delivery")
            .with_icon(Md3IconPaths::CHECK)
            .with_content(Md3Text::new("Signed")),
    ])
    .with_align(align)
    .with_orientation(orientation)
}

fn chips() -> Md3ChipsField {
    Md3ChipsField::new("Labels").with_values(vec!["um".to_string(), "dois".to_string()])
}

fn fab_menu() -> FlexContainer {
    let menu = Md3FabMenu::new(
        "Actions",
        Md3IconPaths::ADD,
        vec![
            FabMenuItem::new("Edit", Md3IconPaths::EDIT),
            FabMenuItem::new("Share", Md3IconPaths::SHARE),
        ],
    )
    .with_expanded(true);
    FlexContainer::col().with_child(menu)
}

fn toast(position: ToastPosition) -> Md3ToastHost {
    let controller = NotificationController::new().with_position(position);
    controller.show(Notification::info("Saved"));
    Md3ToastHost::new(controller, FlexContainer::col())
}

/// Every page whose LTR paint must not change, at its viewport size.
fn ltr_pages() -> Vec<(&'static str, Box<dyn Widget>, f32, f32)> {
    let side_open = || SheetController::with_state(SheetState::Expanded);
    vec![
        ("segmented", Box::new(segmented()), 480.0, 200.0),
        (
            "group_connected",
            Box::new(button_group(ButtonGroupVariant::Connected)),
            480.0,
            200.0,
        ),
        (
            "group_standard",
            Box::new(button_group(ButtonGroupVariant::Standard)),
            480.0,
            200.0,
        ),
        ("toolbar_wide", Box::new(toolbar()), 600.0, 200.0),
        ("toolbar_narrow", Box::new(toolbar()), 200.0, 200.0),
        ("floating", Box::new(floating()), 480.0, 200.0),
        #[cfg(feature = "components-media")]
        ("carousel", Box::new(carousel()), 480.0, 200.0),
        (
            "side_modal",
            Box::new(
                Md3SideSheet::modal(FlexContainer::col(), Md3Text::new("Content"), side_open())
                    .with_title("Filters"),
            ),
            600.0,
            400.0,
        ),
        (
            "side_standard",
            Box::new(
                Md3SideSheet::standard(FlexContainer::col(), Md3Text::new("Content"), side_open())
                    .with_title("Filters"),
            ),
            600.0,
            400.0,
        ),
        (
            "bottom_modal",
            Box::new(Md3BottomSheet::modal(
                FlexContainer::col(),
                Md3Text::new("Content"),
                SheetController::with_state(SheetState::Partial),
            )),
            480.0,
            600.0,
        ),
        ("split_pane", Box::new(split_pane()), 600.0, 200.0),
        (
            "stepper_h",
            Box::new(stepper(StepperOrientation::Horizontal)),
            480.0,
            300.0,
        ),
        (
            "stepper_v",
            Box::new(stepper(StepperOrientation::Vertical)),
            480.0,
            400.0,
        ),
        (
            "timeline_left",
            Box::new(timeline(TimelineAlign::Left, TimelineOrientation::Vertical)),
            480.0,
            600.0,
        ),
        (
            "timeline_right",
            Box::new(timeline(
                TimelineAlign::Right,
                TimelineOrientation::Vertical,
            )),
            480.0,
            600.0,
        ),
        (
            "timeline_alternate",
            Box::new(timeline(
                TimelineAlign::Alternate,
                TimelineOrientation::Vertical,
            )),
            480.0,
            600.0,
        ),
        (
            "timeline_horizontal",
            Box::new(timeline(
                TimelineAlign::Left,
                TimelineOrientation::Horizontal,
            )),
            600.0,
            400.0,
        ),
        ("chips", Box::new(chips()), 480.0, 200.0),
        ("fab_menu", Box::new(fab_menu()), 480.0, 600.0),
        (
            "toast_top_start",
            Box::new(toast(ToastPosition::TopStart)),
            600.0,
            400.0,
        ),
        (
            "toast_top_end",
            Box::new(toast(ToastPosition::TopEnd)),
            600.0,
            400.0,
        ),
        (
            "toast_bottom_start",
            Box::new(toast(ToastPosition::BottomStart)),
            600.0,
            400.0,
        ),
    ]
}

/// LTR fingerprints captured before the RTL change (with the embedded
/// Geist font, the default; other faces change the text widths).
const LTR_GOLDEN: &[(&str, u64)] = &[
    ("segmented", 0xedd135464db3a630),
    // Each connected button is at least 48 dp wide.
    ("group_connected", 0x0b6f0ec1dbf6372a),
    ("group_standard", 0x44fefe7d1e03aacb),
    ("toolbar_wide", 0xd4607c85b343b600),
    ("toolbar_narrow", 0xc6ff000c79a0b30d),
    ("floating", 0x666ea88239a71c7a),
    ("carousel", 0xba866ed6357f424e),
    ("side_modal", 0xceb75d6486bd23d7),
    // The panel has a box of its own, where its scroll action is sent.
    ("side_standard", 0xc581b2e795026f4d),
    ("bottom_modal", 0x1630051ace19d864),
    ("split_pane", 0xc57d1ecbfa7b322a),
    ("stepper_h", 0xfe705cddf2440137),
    ("stepper_v", 0x950a05e9de293df6),
    ("timeline_left", 0x6efca3f0a092af6c),
    ("timeline_right", 0xc3a69ae279cf1827),
    ("timeline_alternate", 0x75cdc99eec0683b2),
    ("timeline_horizontal", 0xf7d0dc03434c9911),
    // The chips and the text now sit in their own boxes in the body.
    ("chips", 0x27c8f21f654594e6),
    // A container whose content fits no longer cuts the shadows at its edge.
    ("fab_menu", 0x37744e9dfa48a5f9),
    ("toast_top_start", 0xe34828d4943b7484),
    ("toast_top_end", 0x5dc0d3c034ff012f),
    ("toast_bottom_start", 0xf6e2604a34eddd27),
];

#[test]
fn ltr_paint_is_unchanged_by_the_rtl_mirroring() {
    if !cfg!(feature = "font-geist") {
        eprintln!("SKIPPED (no Geist font): the recorded paint was made with it");
        return;
    }
    let mut report = Vec::new();
    for (name, mut root, w, h) in ltr_pages() {
        let print = fingerprint(&settled_frame(&mut root, w, h, TextDirection::Ltr));
        let expected = LTR_GOLDEN.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
        if expected != Some(print) {
            report.push(format!("(\"{name}\", 0x{print:016x}),"));
        }
    }
    assert!(
        report.is_empty(),
        "LTR paint changed:\n{}",
        report.join("\n")
    );
}

// ------------------------------------------------------------------ RTL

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

/// Every RTL rectangle is the exact reflection of its LTR one in `c`.
fn assert_mirrored(ltr: &[LayoutRect], rtl: &[LayoutRect], c: LayoutRect, what: &str) {
    assert_eq!(ltr.len(), rtl.len(), "{what}: same count");
    for (i, (a, b)) in ltr.iter().zip(rtl).enumerate() {
        let x = c.x + c.width - (a.x - c.x) - a.width;
        assert!(
            (b.x - x).abs() < 0.01 && (b.width - a.width).abs() < 0.01 && b.y == a.y,
            "{what}: item {i} RTL {b:?} is not the mirror of LTR {a:?}"
        );
    }
}

/// Visual order right to left: item 0 rightmost, each next one to its left.
fn assert_right_to_left(rects: &[LayoutRect], what: &str) {
    for (i, pair) in rects.windows(2).enumerate() {
        assert!(
            pair[0].x > pair[1].x,
            "{what}: item {i} ({}) must be right of item {} ({})",
            pair[0].x,
            i + 1,
            pair[1].x
        );
    }
}

fn focus_rect(w: &dyn Widget, rect: LayoutRect) -> (LayoutRect, [f32; 4]) {
    match w.focus_ring(rect, &md3_design::theme::ThemeManager::default()) {
        iron_engine_ui::core::widget::FocusRing::Shape { rect, radii } => (rect, radii),
        iron_engine_ui::core::widget::FocusRing::Own => panic!("no focus ring shape"),
    }
}

fn focus() -> DomEvent {
    DomEvent::new(DomEventKind::Focus)
}

#[test]
fn segmented_button_is_mirrored_in_rtl() {
    let mut ltr = segmented();
    let lr = layout_dir(&mut ltr, 480.0, TextDirection::Ltr);
    let mut rtl = segmented();
    let rr = layout_dir(&mut rtl, 480.0, TextDirection::Rtl);
    let rects =
        |w: &Md3SegmentedButton, r| (0..3).map(|i| w.segment_rect(r, i)).collect::<Vec<_>>();
    let (lrects, rrects) = (rects(&ltr, lr), rects(&rtl, rr));
    assert_mirrored(&lrects, &rrects, ltr.container_rect(lr), "segmented");
    assert_right_to_left(&rrects, "segmented RTL");
    // ArrowLeft from segment 0 moves to segment 1, which is on its left.
    rtl.handle_event(&focus(), rr);
    rtl.handle_event(&key(HOME), rr);
    assert_eq!(rtl.focus_index(), 0);
    let (ring0, radii0) = focus_rect(&rtl, rr);
    rtl.handle_event(&key(LEFT), rr);
    assert_eq!(
        rtl.focus_index(),
        1,
        "RTL: ArrowLeft moves to the next segment"
    );
    let (ring1, _) = focus_rect(&rtl, rr);
    assert!(ring1.x < ring0.x, "the next segment is to the left");
    // Segment 0 is rounded on its right side (the start side in RTL).
    assert!(
        radii0[0] == 0.0 && radii0[1] > 0.0 && radii0[2] > 0.0 && radii0[3] == 0.0,
        "{radii0:?}"
    );
    // Paint and accessibility follow the same rectangles.
    let (prims, text) = paint(&rtl, rr);
    assert!(
        prims[0].bounds[0] > prims[1].bounds[0],
        "segment 0 painted rightmost"
    );
    let dia = text.iter().find(|c| c.text.as_str() == "Day").unwrap();
    let mes = text.iter().find(|c| c.text.as_str() == "Month").unwrap();
    assert!(dia.x > mes.x, "the first label is painted on the right");
    // The check icon of the selected segment follows its label in RTL.
    let label = text.iter().find(|c| c.text.as_str() == "Week").unwrap();
    let check = text
        .iter()
        .find(|c| c.icon_path == Some(Md3IconPaths::CHECK))
        .unwrap();
    assert!(
        check.x > label.x,
        "RTL: the check icon is right of its label"
    );
    let nodes = rtl.virtual_accessibility_nodes(rr);
    for (i, n) in nodes.iter().enumerate() {
        assert_eq!(
            rect_key(&n.bounds),
            rect_key(&rrects[i]),
            "a11y bounds of {i}"
        );
    }
    // A click on the rightmost segment selects segment 0.
    let (x, y) = center(rrects[0]);
    click(&mut rtl, rr, x, y);
    assert_eq!(rtl.selected_indices(), vec![0]);
}

#[test]
fn button_group_is_mirrored_in_rtl() {
    for variant in [ButtonGroupVariant::Connected, ButtonGroupVariant::Standard] {
        let mut ltr = button_group(variant);
        let lr = layout_dir(&mut ltr, 480.0, TextDirection::Ltr);
        let mut rtl = button_group(variant);
        let rr = layout_dir(&mut rtl, 480.0, TextDirection::Rtl);
        let rrects = rtl.button_rects(rr);
        assert_mirrored(&ltr.button_rects(lr), &rrects, rr, "group");
        assert_right_to_left(&rrects, "group RTL");
        rtl.handle_event(&focus(), rr);
        rtl.handle_event(&key(HOME), rr);
        rtl.handle_event(&key(LEFT), rr);
        assert_eq!(
            rtl.focus_index(),
            1,
            "RTL: ArrowLeft moves to the next button"
        );
        let (ring, _) = focus_rect(&rtl, rr);
        assert_eq!(rect_key(&ring), rect_key(&rrects[1]));
        assert!(rrects[1].x < rrects[0].x);
        let nodes = rtl.virtual_accessibility_nodes(rr);
        for (i, r) in rrects.iter().enumerate() {
            let n = nodes.iter().find(|n| n.id == rtl.item_ids()[i]).unwrap();
            assert_eq!(rect_key(&n.bounds), rect_key(r), "a11y bounds of {i}");
        }
        let (x, y) = center(rrects[2]);
        click(&mut rtl, rr, x, y);
        assert_eq!(
            rtl.selected_indices(),
            vec![2],
            "hit testing follows the mirror"
        );
    }
    // Connected: the outer corners swap, the inner ones stay between items.
    let mut ltr = button_group(ButtonGroupVariant::Connected);
    let lr = layout_dir(&mut ltr, 480.0, TextDirection::Ltr);
    let mut rtl = button_group(ButtonGroupVariant::Connected);
    let rr = layout_dir(&mut rtl, 480.0, TextDirection::Rtl);
    let h = rtl.button_rects(rr)[1].height;
    let [tl, tr, br, bl] = ltr.corner_radii(1, h, &md3_design::ThemeManager::default());
    assert_eq!(
        rtl.corner_radii(1, h, &md3_design::ThemeManager::default()),
        [tr, tl, bl, br]
    );
    let last = rtl.corner_radii(2, h, &md3_design::ThemeManager::default());
    assert!(
        last[0] > last[1],
        "the last item is round on its left: {last:?}"
    );
    let (_, text) = paint(&rtl, rr);
    let um = text.iter().find(|c| c.text.as_str() == "One").unwrap();
    let dois = text.iter().find(|c| c.text.as_str() == "Two").unwrap();
    assert!(um.x > dois.x, "the first label is painted on the right");
    let home = text
        .iter()
        .find(|c| c.icon_path == Some(Md3IconPaths::HOME))
        .unwrap();
    assert!(home.x > dois.x, "RTL: the icon follows its label");
    let _ = lr;
}

#[test]
fn toolbar_is_mirrored_in_rtl() {
    for width in [600.0, 200.0] {
        let mut ltr = toolbar();
        let lr = layout_dir(&mut ltr, width, TextDirection::Ltr);
        let mut rtl = toolbar();
        let rr = layout_dir(&mut rtl, width, TextDirection::Rtl);
        let (la, ra) = (ltr.arrange(lr), rtl.arrange(rr));
        assert_eq!(la.visible, ra.visible, "same overflow at {width}");
        assert_mirrored(&la.rects, &ra.rects, rr, "toolbar");
        assert_right_to_left(&ra.rects, "toolbar RTL");
        if let (Some(lo), Some(ro)) = (la.overflow, ra.overflow) {
            assert_mirrored(&[lo], &[ro], rr, "overflow");
            assert!(
                ro.x < ra.rects[ra.visible - 1].x,
                "RTL: overflow at the left end"
            );
        }
        rtl.handle_event(&focus(), rr);
        rtl.handle_event(&key(HOME), rr);
        assert_eq!(rtl.focus_index(), 0);
        rtl.handle_event(&key(LEFT), rr);
        assert_eq!(rtl.focus_index(), 1, "RTL: ArrowLeft moves to item 1");
        assert!(ra.rects[1].x < ra.rects[0].x, "item 1 is to the left");
        let (_, text) = paint(&rtl, rr);
        let home = text.iter().find(|c| {
            c.icon_path.is_some() && c.x > ra.rects[0].x && c.x < ra.rects[0].x + ra.rects[0].width
        });
        assert!(home.is_some(), "item 0 painted in its mirrored rect");
        let nodes = rtl.virtual_accessibility_nodes(rr);
        let ids = rtl.item_ids();
        for (i, id) in ids.iter().enumerate().take(ra.visible) {
            let n = nodes.iter().find(|n| n.id == *id).unwrap();
            assert_eq!(rect_key(&n.bounds), rect_key(&ra.rects[i]), "a11y {i}");
        }
    }
}

fn text_x(frame: &Frame, text: &str) -> f32 {
    frame
        .text
        .iter()
        .chain(&frame.overlay_text)
        .find(|c| c.text.as_str() == text)
        .unwrap_or_else(|| panic!("{text} not painted"))
        .x
}

#[test]
#[cfg(feature = "components-media")]
fn carousel_pages_run_right_to_left_in_rtl() {
    let mut root: Box<dyn Widget> = Box::new(carousel());
    let f = settled_frame(&mut root, 480.0, 200.0, TextDirection::Rtl);
    let (p0, p1) = (text_x(&f, "Page 0"), text_x(&f, "Page 1"));
    assert!(p0 > p1, "RTL: page 0 ({p0}) right of page 1 ({p1})");
    assert!(p0 >= 480.0 - 160.0, "RTL: page 0 at the right edge ({p0})");
    // ArrowLeft goes to page 1, which slides into the right edge.
    let rect = LayoutRect::new(0.0, 0.0, 480.0, 200.0);
    root.handle_event(&key(LEFT), rect);
    let f = settled_frame(&mut root, 480.0, 200.0, TextDirection::Rtl);
    let p1 = text_x(&f, "Page 1");
    assert!(
        p1 >= 480.0 - 160.0,
        "RTL: page 1 now at the right edge ({p1})"
    );
    assert!(text_x(&f, "Page 2") < p1, "page 2 follows on the left");
    // A horizontal wheel toward the left reveals the next page in RTL.
    let mut root: Box<dyn Widget> = Box::new(carousel());
    let _ = settled_frame(&mut root, 480.0, 200.0, TextDirection::Rtl);
    let wheel = DomEvent::new(DomEventKind::Wheel {
        delta_x: 60.0,
        delta_y: 0.0,
    });
    root.handle_event(&wheel, rect);
    let f = settled_frame(&mut root, 480.0, 200.0, TextDirection::Rtl);
    assert!(text_x(&f, "Page 1") >= 480.0 - 160.0, "wheel went forward");
}

#[test]
fn side_sheet_is_anchored_left_in_rtl() {
    let viewport = LayoutRect::new(0.0, 0.0, 600.0, 800.0);
    for modal in [true, false] {
        let make = || {
            let c = SheetController::with_state(SheetState::Expanded);
            let s = if modal {
                Md3SideSheet::modal(FlexContainer::col(), Md3Text::new("Content"), c)
            } else {
                Md3SideSheet::standard(FlexContainer::col(), Md3Text::new("Content"), c)
            };
            s.with_title("Filters")
        };
        let mut ltr = make();
        layout_dir(&mut ltr, 600.0, TextDirection::Ltr);
        let mut rtl = make();
        layout_dir(&mut rtl, 600.0, TextDirection::Rtl);
        let (lp, rp) = (ltr.panel_rect(viewport), rtl.panel_rect(viewport));
        assert_eq!(lp.x + lp.width, 600.0, "LTR: panel on the right");
        assert_eq!(rp.x, 0.0, "RTL: panel on the left");
        assert_mirrored(&[lp], &[rp], viewport, "panel");
        let close = rtl.close_button_rect(viewport);
        assert!(
            close.x < rp.x + rp.width * 0.5,
            "RTL: close button on the left of the panel"
        );
        assert_mirrored(
            &[ltr.close_button_rect(viewport)],
            &[close],
            viewport,
            "close",
        );
        let mut title = Vec::new();
        rtl.render_overlay_text(viewport, viewport, &ThemeManager::default(), &mut title);
        let t = title.iter().find(|c| c.text.as_str() == "Filters").unwrap();
        assert!(
            t.x > close.x + close.width,
            "RTL: title right of the close button"
        );
        // The close button node has the same bounds.
        let tree = AccessibilityTree::build_from_tree(&rtl, &Default::default());
        let node = tree.nodes.get(&rtl.close_button_id()).unwrap();
        assert_eq!(rect_key(&node.bounds), rect_key(&close));
    }
}

#[test]
fn bottom_sheet_close_button_is_at_the_start_end_in_rtl() {
    let viewport = LayoutRect::new(0.0, 0.0, 480.0, 800.0);
    let mut root: Box<dyn Widget> = Box::new(Md3BottomSheet::modal(
        FlexContainer::col(),
        Md3Text::new("Content"),
        SheetController::with_state(SheetState::Partial),
    ));
    let f = settled_frame(&mut root, 480.0, 800.0, TextDirection::Rtl);
    let close = f
        .overlay_text
        .iter()
        .find(|c| c.icon_path == Some(Md3IconPaths::CLOSE))
        .unwrap();
    assert!(close.x < viewport.width * 0.5, "RTL: the X is on the left");
    let mut root: Box<dyn Widget> = Box::new(Md3BottomSheet::modal(
        FlexContainer::col(),
        Md3Text::new("Content"),
        SheetController::with_state(SheetState::Partial),
    ));
    let f = settled_frame(&mut root, 480.0, 800.0, TextDirection::Ltr);
    let close = f
        .overlay_text
        .iter()
        .find(|c| c.icon_path == Some(Md3IconPaths::CLOSE))
        .unwrap();
    assert!(close.x > viewport.width * 0.5, "LTR: the X is on the right");
}

#[test]
fn split_pane_dividers_follow_the_rtl_panes() {
    let mut root: Box<dyn Widget> = Box::new(split_pane());
    let f = settled_frame(&mut root, 600.0, 200.0, TextDirection::Rtl);
    let rect = LayoutRect::new(0.0, 0.0, 600.0, 200.0);
    let pane = root.downcast_ref::<Md3SplitPane>().unwrap();
    let panes = pane.pane_rects(rect);
    assert_right_to_left(&panes, "panes RTL");
    // The layout engine put each pane where `pane_rects` says.
    for (i, child) in pane.children().iter().enumerate() {
        let b = f.boxes.get(&child.id()).unwrap();
        assert!(
            (b.x - panes[i].x).abs() < 0.5 && (b.width - panes[i].width).abs() < 0.5,
            "pane {i}: layout {b:?} vs geometry {:?}",
            panes[i]
        );
    }
    // Divider 0 sits between pane 0 (right) and pane 1 (left).
    let line = pane.handle_rects(rect)[0];
    assert!(
        (line.x + line.width - panes[0].x).abs() < 0.5,
        "divider at the left of pane 0"
    );
    let a11y = pane.virtual_accessibility_nodes(rect);
    assert_eq!(
        rect_key(&a11y[0].bounds),
        rect_key(&pane.grab_rects(rect)[0])
    );
    // ArrowLeft moves divider 0 to the left: pane 0 grows.
    let before = pane.pane_sizes(rect)[0];
    root.handle_event(&focus(), rect);
    root.handle_event(&key(LEFT), rect);
    let pane = root.downcast_ref::<Md3SplitPane>().unwrap();
    assert!(
        pane.pane_sizes(rect)[0] > before,
        "RTL: ArrowLeft grows pane 0"
    );
    // Dragging the divider to the left grows pane 0 too.
    let mut root: Box<dyn Widget> = Box::new(split_pane());
    let _ = settled_frame(&mut root, 600.0, 200.0, TextDirection::Rtl);
    let pane = root.downcast_ref::<Md3SplitPane>().unwrap();
    let before = pane.pane_sizes(rect)[0];
    let (x, y) = center(pane.grab_rects(rect)[0]);
    root.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    root.handle_event(
        &DomEvent::new(DomEventKind::PointerMove { x: x - 30.0, y }),
        rect,
    );
    let pane = root.downcast_ref::<Md3SplitPane>().unwrap();
    assert!(
        (pane.pane_sizes(rect)[0] - before - 30.0).abs() < 0.5,
        "RTL: a drag to the left grows pane 0 by the distance"
    );
}

#[test]
fn stepper_is_mirrored_in_rtl() {
    // Horizontal: step 0 on the right, connectors between mirrored circles.
    let mut ltr = stepper(StepperOrientation::Horizontal);
    let lr = layout_dir(&mut ltr, 480.0, TextDirection::Ltr);
    let mut rtl = stepper(StepperOrientation::Horizontal);
    let rr = layout_dir(&mut rtl, 480.0, TextDirection::Rtl);
    let headers = rtl.header_rects(rr);
    assert_mirrored(&ltr.header_rects(lr), &headers, rr, "headers");
    assert_right_to_left(&headers, "stepper RTL");
    assert_mirrored(
        &ltr.connector_rects(lr),
        &rtl.connector_rects(rr),
        rr,
        "connectors",
    );
    let c = rtl.connector_rects(rr)[0];
    let circles = rtl.circle_rects(rr);
    assert!(c.width > 0.0 && c.x > circles[1].x && c.x + c.width < circles[0].x);
    rtl.handle_event(&focus(), rr);
    let start = rtl.focused_index();
    rtl.handle_event(&key(LEFT), rr);
    assert_eq!(
        rtl.focused_index(),
        start + 1,
        "RTL: ArrowLeft goes to the next step"
    );
    assert!(headers[start + 1].x < headers[start].x);
    let nodes = rtl.virtual_accessibility_nodes(rr);
    for (i, h) in headers.iter().enumerate() {
        let n = nodes.iter().find(|n| n.id == rtl.item_ids()[i]).unwrap();
        assert_eq!(rect_key(&n.bounds), rect_key(h), "a11y {i}");
    }
    // Vertical: circles at the right edge, titles to their left.
    let mut rtl = stepper(StepperOrientation::Vertical);
    let rr = layout_dir(&mut rtl, 480.0, TextDirection::Rtl);
    let circle = rtl.circle_rects(rr)[0];
    assert!(circle.x > rr.x + rr.width * 0.5, "RTL: circle at the right");
    let (_, text) = paint(&rtl, rr);
    let title = text.iter().find(|c| c.text.as_str() == "Account").unwrap();
    assert!(title.x < circle.x, "RTL: title left of its circle");
}

#[test]
fn timeline_sides_and_columns_are_mirrored_in_rtl() {
    // Vertical, Left: the text is right of the spine in RTL, and the
    // content block on the same side as its header.
    let mut root: Box<dyn Widget> =
        Box::new(timeline(TimelineAlign::Left, TimelineOrientation::Vertical));
    let f = settled_frame(&mut root, 480.0, 600.0, TextDirection::Rtl);
    let marker = f
        .instances
        .iter()
        .find(|p| p.corner_radii[0] > 0.0)
        .unwrap();
    let pedido = text_x(&f, "Order");
    assert!(marker.bounds[0] < 240.0, "RTL Left: spine on the left");
    assert!(
        pedido > marker.bounds[0],
        "RTL Left: text right of the spine"
    );
    assert!(
        text_x(&f, "Detail") > marker.bounds[0],
        "content on the text side"
    );
    let t = root.downcast_ref::<Md3Timeline>().unwrap();
    assert!(!t.is_left(0), "is_left reports the drawn side");
    // Alternate: event 0 on the right in RTL, event 1 on the left.
    let mut root: Box<dyn Widget> = Box::new(timeline(
        TimelineAlign::Alternate,
        TimelineOrientation::Vertical,
    ));
    let f = settled_frame(&mut root, 480.0, 600.0, TextDirection::Rtl);
    assert!(text_x(&f, "Order") > 240.0 && text_x(&f, "Sending") < 240.0);
    // Horizontal: event 0 in the rightmost column, content under it.
    let mut root: Box<dyn Widget> = Box::new(timeline(
        TimelineAlign::Left,
        TimelineOrientation::Horizontal,
    ));
    let f = settled_frame(&mut root, 600.0, 400.0, TextDirection::Rtl);
    let t = root.downcast_ref::<Md3Timeline>().unwrap();
    let rect = *f.boxes.get(&t.id).unwrap();
    let items = t.item_rects(rect);
    assert_right_to_left(&items, "timeline RTL");
    let (p, e) = (text_x(&f, "Order"), text_x(&f, "Delivery"));
    assert!(p > e, "RTL: event 0 right of event 2");
    for (label, item) in [("Detail", items[0]), ("Signed", items[2])] {
        let x = text_x(&f, label);
        assert!(
            x >= item.x - 0.5 && x < item.x + item.width,
            "{label} ({x}) under its column {item:?}"
        );
    }
    let nodes = t.virtual_accessibility_nodes(rect);
    assert_eq!(rect_key(&nodes[0].bounds), rect_key(&items[0]));
    // Connectors have a positive width between the mirrored markers.
    assert!(f.instances.iter().all(|p| p.bounds[2] >= 0.0));
}

#[test]
fn chips_field_follows_rtl() {
    let mut root: Box<dyn Widget> = Box::new(chips());
    let f = settled_frame(&mut root, 480.0, 200.0, TextDirection::Rtl);
    let (um, dois) = (text_x(&f, "um"), text_x(&f, "dois"));
    assert!(um > dois, "RTL: chip 0 right of chip 1");
    assert!(text_x(&f, "Labels") > 240.0, "RTL: label at the right");
    let rect = LayoutRect::new(0.0, 0.0, 480.0, 200.0);
    root.handle_event(&focus(), rect);
    // From the empty input (left of the chips), ArrowRight reaches the
    // last chip, and again the chip to its right.
    root.handle_event(&key(RIGHT), rect);
    let field = root.downcast_ref::<Md3ChipsField>().unwrap();
    assert_eq!(
        field.focused_chip(),
        Some(1),
        "RTL: ArrowRight to the last chip"
    );
    root.handle_event(&key(RIGHT), rect);
    let field = root.downcast_ref::<Md3ChipsField>().unwrap();
    assert_eq!(
        field.focused_chip(),
        Some(0),
        "RTL: ArrowRight to the chip on the right"
    );
    root.handle_event(&key(LEFT), rect);
    let field = root.downcast_ref::<Md3ChipsField>().unwrap();
    assert_eq!(
        field.focused_chip(),
        Some(1),
        "RTL: ArrowLeft back to the chip on the left"
    );
}

#[test]
fn fab_menu_items_line_up_with_the_fab_start_in_rtl() {
    let mut root: Box<dyn Widget> = Box::new(fab_menu());
    let f = settled_frame(&mut root, 480.0, 600.0, TextDirection::Rtl);
    let fab = f
        .instances
        .iter()
        .find(|p| p.bg_color[3] > 0.0 && p.bounds[2] >= 48.0)
        .unwrap()
        .bounds;
    let pills: Vec<_> = f
        .overlay_instances
        .iter()
        .filter(|p| p.bg_color[3] > 0.0)
        .collect();
    assert!(!pills.is_empty(), "the open menu paints its items");
    for p in &pills {
        assert!(
            (p.bounds[0] - fab[0]).abs() < 0.5,
            "RTL: item aligned to the FAB's left edge"
        );
    }
    let edit = f
        .overlay_text
        .iter()
        .find(|c| c.icon_path == Some(Md3IconPaths::EDIT))
        .unwrap();
    assert!(
        edit.x > text_x(&f, "Edit"),
        "RTL: the icon is right of its label"
    );
}

#[test]
fn toast_start_and_end_follow_the_direction() {
    let left_edge = |position, direction| {
        let mut root: Box<dyn Widget> = Box::new(toast(position));
        let f = settled_frame(&mut root, 600.0, 400.0, direction);
        let host = root.downcast_ref::<Md3ToastHost>().unwrap();
        let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
        let node = host
            .virtual_accessibility_nodes(rect)
            .into_iter()
            .find(|n| n.role == AccessibilityRole::Status)
            .unwrap();
        let _ = f;
        node.bounds.x
    };
    let ltr_start = left_edge(ToastPosition::TopStart, TextDirection::Ltr);
    let rtl_start = left_edge(ToastPosition::TopStart, TextDirection::Rtl);
    let rtl_end = left_edge(ToastPosition::BottomEnd, TextDirection::Rtl);
    assert!(ltr_start < 300.0, "LTR: start is the left");
    assert!(rtl_start > ltr_start, "RTL: start is the right");
    assert!((rtl_end - ltr_start).abs() < 0.5, "RTL: end is the left");
}

// ------------------------------------------------------------------ a11y

#[test]
fn segmented_segments_have_no_english_value() {
    let mut s = segmented();
    let r = layout_dir(&mut s, 480.0, TextDirection::Ltr);
    for (i, n) in s.virtual_accessibility_nodes(r).iter().enumerate() {
        assert_eq!(
            n.value, None,
            "segment {i}: the state is in toggled/selected"
        );
        assert_eq!(n.selected, Some(i == 1));
        assert!(n.toggled.is_some());
    }
}

#[test]
fn snackbar_is_a_status_like_the_info_toast() {
    let controller = SnackbarController::new();
    let mut s = Md3Snackbar::new(controller.clone());
    controller.show(SnackbarMessage::new("Saved").with_duration(SnackbarDuration::Indefinite));
    settle(&mut s);
    let r = layout_dir(&mut s, 400.0, TextDirection::Ltr);
    let node = s.accessibility_node(r).unwrap();
    assert_eq!(node.role, AccessibilityRole::Status);
    assert_eq!(node.live, None, "read by announce(), not as a live region");
    // Md3ToastHost uses Status for its polite (info) toasts.
    let mut root: Box<dyn Widget> = Box::new(toast(ToastPosition::TopStart));
    let _ = settled_frame(&mut root, 600.0, 400.0, TextDirection::Ltr);
    let host = root.downcast_ref::<Md3ToastHost>().unwrap();
    let rect = LayoutRect::new(0.0, 0.0, 600.0, 400.0);
    assert!(host
        .virtual_accessibility_nodes(rect)
        .iter()
        .any(|n| n.role == AccessibilityRole::Status));
}

#[test]
#[cfg(feature = "components-media")]
fn carousel_buttons_have_their_own_bounds() {
    for direction in [TextDirection::Ltr, TextDirection::Rtl] {
        let mut c = carousel();
        let r = layout_dir(&mut c, 480.0, direction);
        let nodes = c.virtual_accessibility_nodes(r);
        assert_eq!(nodes.len(), 2);
        let (prev, next) = (nodes[0].bounds, nodes[1].bounds);
        for b in [prev, next] {
            assert!(
                b.width <= 48.0 && b.height <= 48.0 && b.width > 0.0,
                "{b:?}"
            );
            assert!(b.x >= r.x && b.x + b.width <= r.x + r.width);
        }
        if direction == TextDirection::Rtl {
            assert!(prev.x > next.x, "RTL: previous at the right edge");
        } else {
            assert!(prev.x < next.x, "LTR: previous at the left edge");
        }
    }
}

#[test]
fn date_picker_exposes_what_is_on_screen() {
    use iron_engine_ui::widgets::{DatePickerView, Md3DatePicker};
    let mut p = Md3DatePicker::new(2026, 11);
    let r = layout_dir(&mut p, 320.0, TextDirection::Ltr);
    let nodes = p.virtual_accessibility_nodes(r);
    // Day labels carry the long form.
    assert!(
        nodes
            .iter()
            .any(|n| n.label.as_deref() == Some("November 15, 2026")),
        "long date label"
    );
    // The weekday header row is exposed, in the locale's order.
    let headers: Vec<_> = nodes
        .iter()
        .filter(|n| n.role == AccessibilityRole::ColumnHeader)
        .collect();
    assert_eq!(headers.len(), 7);
    // The whole name of the day, not the drawn initial.
    assert_eq!(headers[0].label.as_deref(), Some("Sunday"));
    assert!(headers.windows(2).all(|w| w[0].bounds.x < w[1].bounds.x));
    // Years: only the visible ones, none disabled.
    p.set_view(DatePickerView::Years);
    let nodes = p.virtual_accessibility_nodes(r);
    let years: Vec<_> = nodes
        .iter()
        .filter(|n| n.label.as_deref().is_some_and(|l| l.parse::<i32>().is_ok()))
        .collect();
    assert!(
        !years.is_empty() && years.len() < 60,
        "{} year nodes",
        years.len()
    );
    assert!(years.iter().all(|n| !n.is_disabled && n.bounds.width > 0.0));
    // Months: clipped by the body, under the header.
    p.set_view(DatePickerView::Months);
    let nodes = p.virtual_accessibility_nodes(r);
    let title = nodes.iter().find(|n| n.expanded.is_some()).unwrap().bounds;
    for n in nodes.iter().filter(|n| n.expanded.is_none()) {
        assert!(
            n.bounds.y >= title.y + title.height - 0.5
                && n.bounds.y + n.bounds.height <= r.y + r.height - 8.0 + 0.01,
            "month {:?} inside the body, under the header {title:?}",
            n.label
        );
    }
}

#[test]
fn date_picker_month_arrows_are_icons_with_48dp_targets() {
    use iron_engine_ui::widgets::Md3DatePicker;
    let mut p = Md3DatePicker::new(2026, 11);
    let r = layout_dir(&mut p, 320.0, TextDirection::Ltr);
    let (_, text) = paint(&p, r);
    assert!(
        !text
            .iter()
            .any(|c| c.text.as_str() == "◀" || c.text.as_str() == "▶"),
        "no text glyphs for the arrows"
    );
    let arrows: Vec<_> = text
        .iter()
        .filter(|c| {
            c.icon_path
                .is_some_and(|p| p.starts_with("M14 7") || p.starts_with("M10 17"))
        })
        .collect();
    assert_eq!(arrows.len(), 2, "two arrow icons");
    let nodes = p.virtual_accessibility_nodes(r);
    let target = |label: &str| {
        nodes
            .iter()
            .find(|n| n.label.as_deref() == Some(label))
            .unwrap()
            .bounds
    };
    let (prev, next) = (target("Previous month"), target("Next month"));
    for b in [prev, next] {
        assert!(b.width >= 48.0 && b.height >= 48.0, "48 dp target: {b:?}");
    }
    assert!(
        prev.x + prev.width <= next.x + 0.01,
        "targets do not overlap"
    );
    // Each drawn arrow sits inside its own target.
    for (icon, t) in arrows.iter().zip([prev, next]) {
        let (cx, cy) = (icon.x + 12.0, icon.baseline_y + 12.0);
        assert!(
            t.contains_point(cx, cy),
            "arrow at ({cx}, {cy}) inside {t:?}"
        );
    }
    // The pointer uses the same targets: a tap near the outer edge works.
    let (_, y) = center(prev);
    click(&mut p, r, prev.x + 2.0, y);
    assert_eq!(p.month, 10, "previous month");
    click(&mut p, r, next.x + next.width - 2.0, y);
    click(&mut p, r, next.x + next.width - 2.0, y);
    assert_eq!(p.month, 12, "next month twice");
}

#[test]
fn top_app_bar_is_a_toolbar_with_a_heading() {
    use iron_engine_ui::widgets::Md3TopAppBar;
    let mut bar = Md3TopAppBar::new("Inbox");
    let r = layout_dir(&mut bar, 480.0, TextDirection::Ltr);
    let node = bar.accessibility_node(r).unwrap();
    assert_eq!(node.role, AccessibilityRole::Toolbar);
    let nodes = bar.virtual_accessibility_nodes(r);
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].role, AccessibilityRole::Heading);
    assert_eq!(nodes[0].label.as_deref(), Some("Inbox"));
    assert_eq!(nodes[0].level, Some(1));
    let mut boxes = LayoutBoxes::default();
    boxes.insert(bar.id, r);
    let tree = AccessibilityTree::build_from_tree(&bar, &boxes);
    assert!(
        tree.nodes.contains_key(&nodes[0].id),
        "the heading is in the tree"
    );
}

#[test]
fn adaptive_scaffold_uses_the_nav_core_roles() {
    use iron_engine_ui::widgets::{Md3AdaptiveScaffold, NavigationItem};
    let mut s = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("Home", Md3IconPaths::HOME, true),
        NavigationItem::new("Search", Md3IconPaths::SEARCH, false),
    ]);
    let r = layout_dir(&mut s, 400.0, TextDirection::Ltr);
    assert_eq!(
        s.accessibility_node(r).unwrap().role,
        AccessibilityRole::Navigation
    );
    let items = s.virtual_accessibility_nodes(r);
    assert!(items.iter().all(|n| n.role == AccessibilityRole::Button));
    assert_eq!(items[0].selected, Some(true));
    assert_eq!(items[1].selected, Some(false));
    // The same roles as the navigation bar (NavCore).
    let mut bar = Md3NavigationBar::new(
        "Nav",
        vec![
            NavDestination::new("Home", "home"),
            NavDestination::new("Search", "search"),
        ],
    );
    let br = layout_dir(&mut bar, 400.0, TextDirection::Ltr);
    assert_eq!(
        bar.accessibility_node(br).unwrap().role,
        AccessibilityRole::Navigation
    );
    assert!(bar
        .virtual_accessibility_nodes(br)
        .iter()
        .all(|n| n.role == AccessibilityRole::Button));
}

#[test]
fn modal_describes_itself_with_the_supporting_text() {
    let controller = ModalController::new();
    controller.open();
    let modal = Md3Modal::new(FlexContainer::col(), FlexContainer::col(), controller)
        .with_title("Delete?")
        .with_description("The file goes to the trash.");
    let node = modal
        .accessibility_node(LayoutRect::new(0.0, 0.0, 400.0, 300.0))
        .unwrap();
    assert_eq!(node.role, AccessibilityRole::Dialog);
    assert_eq!(node.label.as_deref(), Some("Delete?"));
    assert_eq!(
        node.description.as_deref(),
        Some("The file goes to the trash.")
    );
}

#[test]
fn floating_toolbar_is_mirrored_in_rtl() {
    let mut ltr = floating();
    let lr = layout_dir(&mut ltr, 480.0, TextDirection::Ltr);
    let mut rtl = floating();
    let rr = layout_dir(&mut rtl, 480.0, TextDirection::Rtl);
    let rects = rtl.action_rects(rr);
    assert_mirrored(&ltr.action_rects(lr), &rects, rr, "floating");
    assert_right_to_left(&rects, "floating RTL");
    let fab = rtl.fab_rect(rr).unwrap();
    assert!(
        fab.x + fab.width <= rtl.container_rect(rr).x,
        "RTL: the FAB is on the left"
    );
    rtl.handle_event(&focus(), rr);
    assert_eq!(rtl.focus_index(), 0);
    rtl.handle_event(&key(LEFT), rr);
    assert_eq!(rtl.focus_index(), 1, "RTL: ArrowLeft moves to action 1");
    let (ring, _) = focus_rect(&rtl, rr);
    assert_eq!(rect_key(&ring), rect_key(&rects[1]));
    assert!(rects[1].x < rects[0].x);
    let (x, y) = center(rects[0]);
    let hits = std::rc::Rc::new(std::cell::Cell::new(None));
    let sink = hits.clone();
    let mut rtl = floating().with_on_action(move |i| sink.set(Some(i)));
    let rr = layout_dir(&mut rtl, 480.0, TextDirection::Rtl);
    click(&mut rtl, rr, x, y);
    assert_eq!(hits.get(), Some(0), "the rightmost action is action 0");
}

/// The outline gap of the text area sits over the label: at the left edge in
/// LTR and at the right edge in RTL, 12 dp from the corner, one line long.
#[test]
fn text_area_outline_notch_follows_the_direction() {
    let paint = |direction| {
        let mut area = iron_engine_ui::widgets::Md3TextArea::new("Notes");
        let rect = layout_dir(&mut area, 400.0, direction);
        let theme = ThemeManager::default();
        let mut out = Vec::new();
        area.render(rect, rect, &theme, &mut out);
        let notch = out
            .iter()
            .map(|p| (p.notch_data[0], p.notch_data[1]))
            .find(|(a, b)| b > a)
            .expect("an outline with a notch");
        (rect, notch)
    };
    let (r, (s, e)) = paint(TextDirection::Ltr);
    assert_eq!(s, r.x + 12.0, "LTR notch starts 12 dp from the left");
    assert!(e > s && e < r.x + r.width * 0.5);
    let (r, (s, e)) = paint(TextDirection::Rtl);
    assert_eq!(
        e,
        r.x + r.width - 12.0,
        "RTL notch ends 12 dp from the right"
    );
    assert!(e > s && s > r.x + r.width * 0.5);
}
