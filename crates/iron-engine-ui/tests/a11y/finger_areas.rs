//! The finger area a component declares for a part (`with_finger_area`) is the
//! area where a finger's press does what the part does, and the audit of a
//! real sheet over a page that scrolls.

#![allow(clippy::expect_used)]

use crate::support::Frame;
use iron_engine_core::docking::{NodeIndex, PanelId};
use iron_engine_core::inspector::{audit_tree, AuditConfig, AuditReport, Rule};
use iron_engine_ui::{
    core::{
        accessibility::{AccessibilityTree, AccessibilityTreeBuild, AccessibleNode},
        interaction::InteractionManager,
    },
    docking::DockTabGroup,
    layout::LayoutRect,
    prelude::*,
    widgets::{Md3BottomSheet, Md3DiffView, Md3InternalWindow, SheetController, SheetState},
};

const W: f32 = 600.0;
const H: f32 = 400.0;

/// A frame, with its tree.
fn frame(root: &mut Box<dyn Widget>) -> (Frame, AccessibilityTree) {
    // The second frame has what the first one measured.
    Frame::draw(root, W, H);
    let frame = Frame::draw(root, W, H);
    let tree =
        AccessibilityTree::build_from_tree_with_hits(root.as_ref(), &frame.boxes, &frame.hits);
    (frame, tree)
}

fn labelled<'a>(tree: &'a AccessibilityTree, label: &str) -> &'a AccessibleNode {
    let named = |n: &&AccessibleNode| n.label.as_deref().is_some_and(|l| l.ends_with(label));
    let mut found: Vec<_> = tree.nodes.values().filter(named).collect();
    // "Alpha" and not "Close Alpha".
    found.sort_by_key(|n| (n.label.as_ref().map(String::len), n.id.0));
    found.first().copied().expect(label)
}

/// A tap of a finger through the host's input path.
fn tap(root: &mut Box<dyn Widget>, frame: &Frame, x: f32, y: f32) {
    let mut manager = InteractionManager::new();
    manager.touch_input = true;
    let at = LogicalPoint::new(x, y);
    manager.on_pointer_down(at, 0, &frame.hits, root, &frame.boxes);
    manager.on_pointer_up(at, 0, &frame.hits, root, &frame.boxes);
    iron_engine_ui::js::events::set_pointer_is_touch(false);
}

/// Taps just inside and just outside each side of the area declared for the
/// node `label`: `acts` tells whether the part did its work.
fn matches(
    label: &str,
    build: impl Fn() -> Box<dyn Widget>,
    acts: impl Fn(&mut Box<dyn Widget>) -> bool,
) -> LayoutRect {
    let mut root = build();
    let (_, tree) = frame(&mut root);
    let (_, area) = labelled(&tree, label).finger_area().expect(label);
    let (left, right) = (area.x, area.x + area.width);
    let (top, bottom) = (area.y, area.y + area.height);
    let (cx, cy) = (left + area.width * 0.5, top + area.height * 0.5);
    const IN: f32 = 0.5;
    let points = [
        (cx, cy, true),
        (left + IN, top + IN, true),
        (right - IN, top + IN, true),
        (left + IN, bottom - IN, true),
        (right - IN, bottom - IN, true),
        (left - IN, cy, false),
        (right + IN, cy, false),
        (cx, top - IN, false),
        (cx, bottom + IN, false),
    ];
    for (x, y, inside) in points {
        let mut root = build();
        let (frame, _) = frame(&mut root);
        tap(&mut root, &frame, x, y);
        assert_eq!(acts(&mut root), inside, "{label} at ({x}, {y}) of {area:?}");
    }
    area
}

/// Puts `child` 60 dp below the top and 60 dp from the left, 400 × 300.
fn placed(child: impl Widget + 'static) -> Box<dyn Widget> {
    let mut page = FlexContainer::col();
    page.style.width = CssValue::Percent(100.0);
    page.style.height = CssValue::Percent(100.0);
    page.style.padding_top = CssValue::Dp(60.0);
    page.style.padding_left = CssValue::Dp(60.0);
    let mut holder = FlexContainer::col();
    holder.style.width = CssValue::Dp(400.0);
    holder.style.height = CssValue::Dp(300.0);
    holder.add_child(child);
    page.add_child(holder);
    Box::new(page)
}

fn find<T: Widget + 'static, R>(
    w: &mut dyn Widget,
    read: &mut impl FnMut(&mut T) -> R,
) -> Option<R> {
    if let Some(found) = w.downcast_mut::<T>() {
        return Some(read(found));
    }
    let mut out = None;
    for child in w.children_mut() {
        out = out.or_else(|| find(child.as_mut(), read));
    }
    out
}

fn small(report: &AuditReport, node: &AccessibleNode) -> Option<String> {
    let mut found = report.findings.iter();
    found
        .find(|f| f.rule == Rule::SmallTarget && f.node == node.id.0)
        .map(|f| f.message.clone())
}

#[test]
fn a_dock_tab_and_its_close_button_declare_what_a_finger_reaches() {
    let build = || {
        let mut group = DockTabGroup::new(NodeIndex(1), vec![PanelId::new("a"), PanelId::new("b")]);
        for (id, title) in [("a", "Alpha"), ("b", "Beta")] {
            group.set_title(PanelId::new(id), title);
        }
        group.select_tab(PanelId::new("b"));
        placed(group)
    };
    let actions = |root: &mut Box<dyn Widget>| {
        find(root.as_mut(), &mut |g: &mut DockTabGroup| {
            format!("{:?}", g.pending_action)
        })
        .unwrap_or_default()
    };
    let close = matches("Close Alpha", build, |root| {
        actions(root).starts_with("Some(Close")
    });
    assert_eq!((close.width, close.height), (48.0, 48.0));
    let mut root = build();
    let (_, tree) = frame(&mut root);
    let tab = matches("Alpha", build, |root| {
        actions(root).contains("Select(") && actions(root).contains("\"a\"")
    });
    assert_eq!((tab.width, tab.height), (72.0, 48.0));
    let report = audit_tree(&tree, None, AuditConfig::default());
    for label in ["Close Alpha", "Close Beta"] {
        assert_eq!(small(&report, labelled(&tree, label)), None);
    }
}

#[test]
fn the_title_bar_buttons_declare_what_a_finger_reaches() {
    let build =
        || -> Box<dyn Widget> { placed(Md3InternalWindow::new("Panel", 0.0, 0.0, 320.0, 240.0)) };
    let state = |root: &mut Box<dyn Widget>| {
        find(root.as_mut(), &mut |w: &mut Md3InternalWindow| {
            (w.close_requested, w.is_maximized, w.is_minimized)
        })
    };
    let expected = [
        ("Close", (true, false, false), 34.0),
        ("Maximize", (false, true, false), 30.0),
        ("Minimize", (false, false, true), 39.0),
    ];
    for (label, pressed, width) in expected {
        let area = matches(label, build, |root| state(root) == Some(pressed));
        assert_eq!((area.width, area.height), (width, 40.0), "{label}");
        let mut root = build();
        let (_, tree) = frame(&mut root);
        let report = audit_tree(&tree, None, AuditConfig::default());
        let says = small(&report, labelled(&tree, label)).unwrap_or_default();
        let gives = format!("gives a finger {width}×40 dp");
        assert!(says.contains(&gives), "{label}: {says}");
    }
}

/// `n` numbered lines, with the `changed` ones different in the second text.
fn texts(n: usize, changed: &[usize]) -> (String, String) {
    let text = |mark: &str| {
        (0..n)
            .map(|i| match changed.contains(&i) {
                true => format!("line {i} {mark}\n"),
                false => format!("line {i}\n"),
            })
            .collect::<String>()
    };
    (text("old"), text("new"))
}

#[test]
fn a_fold_of_the_diff_declares_what_a_finger_reaches() {
    let (old, new) = texts(60, &[2, 40]);
    let build = || {
        let view = Md3DiffView::from_texts(old.clone(), new.clone());
        placed(view.with_height(300.0))
    };
    let folds = |root: &mut Box<dyn Widget>| {
        find(root.as_mut(), &mut |d: &mut Md3DiffView| d.folded_count())
    };
    let mut root = build();
    let (_, tree) = frame(&mut root);
    let all = folds(&mut root).unwrap_or_default();
    assert!(all > 0);
    let label = labelled(&tree, "unchanged lines").label.clone();
    let label = label.unwrap_or_default();
    let area = matches(&label, build, |root| folds(root) == Some(all - 1));
    assert_eq!(area.height, 48.0);
    let report = audit_tree(&tree, None, AuditConfig::default());
    assert_eq!(small(&report, labelled(&tree, &label)), None);
}

/// A standard sheet at the bottom of the window: a button of the page beside
/// its handle has its whole area once the page scrolls, and the page is not
/// taken for something that left the sheet.
#[test]
fn a_page_that_scrolls_clears_the_sheet_over_it() {
    let findings = |rows: usize, scrolls: bool| {
        let mut page = FlexContainer::col();
        page.style.width = CssValue::Dp(W);
        page.style.flex_shrink = 0.0;
        for i in 0..rows {
            let button = Md3Button::new(format!("Row {i}"), ButtonVariant::Filled);
            let mut row = FlexContainer::col();
            row.style.height = CssValue::Dp(75.5);
            row.style.flex_shrink = 0.0;
            row.add_child(button.with_full_width(true));
            page.add_child(row);
        }
        let controller = SheetController::with_state(SheetState::Peek);
        let content = Md3Text::new("Details");
        let sheet = Md3BottomSheet::standard(page, content, controller);
        let mut root: Box<dyn Widget> = if scrolls {
            Box::new(Md3ScrollView::new(sheet))
        } else {
            Box::new(sheet)
        };
        let (_, tree) = frame(&mut root);
        let report = audit_tree(&tree, None, AuditConfig::default());
        let rows = tree.nodes.values().filter(|n| {
            let row = n.label.as_deref().is_some_and(|l| l.starts_with("Row"));
            row && report.findings.iter().any(|f| f.node == n.id.0)
        });
        (rows.count(), report.to_text())
    };
    let (found, text) = findings(20, true);
    assert_eq!(found, 0, "{text}");
    assert!(!text.contains(Rule::FocusOrder.code()), "{text}");
    // Nothing scrolls: the row at the handle stays there.
    let (found, text) = findings(5, false);
    assert_eq!(found, 1, "{text}");
}
