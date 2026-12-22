//! An open modal sits above every non-modal overlay, wherever it is in the
//! tree: a standard sheet wrapping a modal sheet never covers it.

use iron_engine_ui::core::accessibility::AccessibilityTreeBuild;
use iron_engine_ui::core::interaction::WidgetHitBox;
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use iron_engine_ui::widgets::{Md3BottomSheet, SheetController, SheetState};

struct Frame {
    overlay: Vec<PaintCommand>,
    overlay_text: Vec<String>,
    scene_text: Vec<String>,
    hits: Vec<WidgetHitBox>,
}

fn texts(commands: &[PaintCommand], out: &mut Vec<String>) {
    for c in commands {
        match c {
            PaintCommand::Paint { text, .. } | PaintCommand::ScopedPaint { text, .. } => {
                out.extend(text.iter().map(|t| t.text.as_str().to_owned()));
            }
            PaintCommand::Transform { commands, .. } => texts(commands, out),
            _ => {}
        }
    }
}

fn frame(root: &mut Box<dyn Widget>, ordered: bool) -> Frame {
    // These read what the page builds, shown or not (texts below the
    // fold, a sheet still sliding in): every widget draws .
    iron_engine_ui::core::widget::set_paint_culling(false);
    let theme = ThemeManager::default();
    let mut engine = LayoutEngine::new();
    let (mut p, mut t, mut op, mut ot) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut hits = Vec::new();
    let mut boxes = LayoutBoxes::default();
    let (mut main, mut overlay) = (Vec::new(), Vec::new());
    {
        let mut output = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut hits, &mut boxes);
        if ordered {
            output.scene = Some(&mut main);
            output.overlay_scene = Some(&mut overlay);
        }
        render_widget_tree(
            root,
            &mut engine,
            &CssContext::new(800.0, 600.0),
            &theme,
            800.0,
            600.0,
            &mut output,
        );
    }
    let mut scene_text = Vec::new();
    texts(&overlay, &mut scene_text);
    Frame {
        overlay: overlay.clone(),
        overlay_text: ot.iter().map(|c| c.text.as_str().to_owned()).collect(),
        scene_text,
        hits,
    }
}

/// Index of the hit box that takes a press at (x, y): highest layer, then
/// last drawn.
fn top_hit(hits: &[WidgetHitBox], x: f32, y: f32) -> Option<usize> {
    hits.iter()
        .enumerate()
        .filter(|(_, h)| {
            let r = h.rect;
            x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
        })
        .max_by_key(|(i, h)| (h.z_layer, *i))
        .map(|(i, _)| i)
}

/// The outer standard sheet's overlay hit boxes come last: from its panel
/// box (its id on an overlay layer) to the end.
fn standard_overlay_start(hits: &[WidgetHitBox], standard: WidgetId) -> Option<usize> {
    hits.iter()
        .position(|h| h.id == standard && h.z_layer >= u32::MAX / 2)
}

fn position(list: &[String], text: &str) -> Option<usize> {
    list.iter().position(|t| t == text)
}

#[test]
fn an_inner_modal_sheet_paints_and_hits_above_an_outer_standard_sheet() {
    let standard = SheetController::with_state(SheetState::Expanded);
    let modal = SheetController::new();
    modal.show();
    let inner = Md3BottomSheet::modal(Md3Text::new("page"), Md3Text::new("in the modal"), modal);
    let outer = Md3BottomSheet::standard(inner, Md3Text::new("in the standard"), standard);
    let standard_id = outer.id();
    let mut root: Box<dyn Widget> = Box::new(outer);
    for ordered in [false, true] {
        frame(&mut root, ordered);
        let f = frame(&mut root, ordered);
        let paint = if ordered {
            &f.scene_text
        } else {
            &f.overlay_text
        };
        let (m, s) = (
            position(paint, "in the modal"),
            position(paint, "in the standard"),
        );
        assert!(m.is_some() && s.is_some(), "ordered {ordered}: {paint:?}");
        assert!(
            m > s,
            "ordered {ordered}: the modal must be drawn last: {paint:?}"
        );
        // Bottom centre: inside both panels.
        let top = top_hit(&f.hits, 400.0, 590.0);
        let start = standard_overlay_start(&f.hits, standard_id);
        assert!(
            start.is_some(),
            "ordered {ordered}: standard sheet not hit-testable"
        );
        assert!(
            top.zip(start).is_some_and(|(t, s)| t < s),
            "ordered {ordered}: the press went to the standard sheet ({top:?} >= {start:?})"
        );
    }
}

#[test]
fn a_closed_modal_leaves_the_standard_sheet_on_top() {
    let standard = SheetController::with_state(SheetState::Expanded);
    let inner = Md3BottomSheet::modal(
        Md3Text::new("page"),
        Md3Text::new("in the modal"),
        SheetController::new(),
    );
    let outer = Md3BottomSheet::standard(inner, Md3Text::new("in the standard"), standard);
    let standard_id = outer.id();
    let mut root: Box<dyn Widget> = Box::new(outer);
    frame(&mut root, false);
    let f = frame(&mut root, false);
    let top = top_hit(&f.hits, 400.0, 590.0);
    let start = standard_overlay_start(&f.hits, standard_id);
    assert!(
        top.zip(start).is_some_and(|(t, s)| t >= s),
        "{top:?} {start:?}"
    );
}

/// Two nested modal sheets: whichever opened last is on top for drawing,
/// presses, the focus trap and Escape/Back, wherever it is in the tree.
#[test]
fn the_last_opened_modal_is_on_top_in_either_nesting() {
    for inner_last in [true, false] {
        let (outer_c, inner_c) = (SheetController::new(), SheetController::new());
        let inner =
            Md3BottomSheet::modal(Md3Text::new("page"), Md3Text::new("inner"), inner_c.clone());
        let inner_id = inner.id();
        let outer = Md3BottomSheet::modal(inner, Md3Text::new("outer"), outer_c.clone());
        let outer_id = outer.id();
        let mut root: Box<dyn Widget> = Box::new(outer);
        let (first, second) = if inner_last {
            (&outer_c, &inner_c)
        } else {
            (&inner_c, &outer_c)
        };
        first.show();
        frame(&mut root, false);
        second.show();
        frame(&mut root, false);
        let f = frame(&mut root, true);
        let (top_text, low_text, top_id) = if inner_last {
            ("inner", "outer", inner_id)
        } else {
            ("outer", "inner", outer_id)
        };
        let (t, l) = (
            position(&f.scene_text, top_text),
            position(&f.scene_text, low_text),
        );
        assert!(t.is_some() && l.is_some(), "{:?}", f.scene_text);
        assert!(
            t > l,
            "inner_last {inner_last}: drawn order {:?}",
            f.scene_text
        );
        let top = top_hit(&f.hits, 400.0, 590.0).and_then(|i| f.hits.get(i));
        let top_z = top.map(|h| h.z_layer);
        let top_of = |id: WidgetId| {
            f.hits
                .iter()
                .filter(|h| h.id == id)
                .map(|h| h.z_layer)
                .max()
        };
        assert!(
            top_z >= top_of(top_id)
                && top_of(top_id) > top_of(if inner_last { outer_id } else { inner_id }),
            "inner_last {inner_last}: presses"
        );
        assert_eq!(
            root.keyboard_focus_scope().map(|s| s.owner),
            Some(top_id),
            "inner_last {inner_last}: focus trap"
        );
        assert!(root.dismiss_active_modal());
        let (closed, open) = if inner_last {
            (&inner_c, &outer_c)
        } else {
            (&outer_c, &inner_c)
        };
        assert!(
            !closed.is_open(),
            "inner_last {inner_last}: Escape closes the top one"
        );
        assert!(open.is_open(), "inner_last {inner_last}: the other stays");
    }
}

/// The dialog and the modal drawer ask before closing themselves, like the
/// sheets: a refusal keeps them open; the controller still closes them.
#[test]
fn dialog_and_drawer_ask_before_closing() {
    use iron_engine_ui::widgets::{
        DrawerController, DrawerEntry, Md3Modal, Md3NavigationDrawer, ModalController,
        NavDestination,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    for allow in [false, true] {
        let asked = Rc::new(Cell::new(0));
        let a = asked.clone();
        let dialog = ModalController::new();
        dialog.open();
        let mut root: Box<dyn Widget> = Box::new(
            Md3Modal::new(Md3Text::new("page"), Md3Text::new("dialog"), dialog.clone())
                .with_confirm_dismiss(move |_| {
                    a.set(a.get() + 1);
                    allow
                }),
        );
        frame(&mut root, false);
        root.dismiss_active_modal();
        assert_eq!(dialog.is_open(), !allow, "dialog, allow {allow}");
        assert_eq!(asked.get(), 1);

        let asked = Rc::new(Cell::new(0));
        let a = asked.clone();
        let drawer = DrawerController::new();
        drawer.open();
        let mut root: Box<dyn Widget> = Box::new(
            Md3NavigationDrawer::modal(
                "Drawer",
                vec![DrawerEntry::Destination(NavDestination::new(
                    "Home", "home",
                ))],
                drawer.clone(),
            )
            .with_confirm_dismiss(move || {
                a.set(a.get() + 1);
                allow
            }),
        );
        frame(&mut root, false);
        root.dismiss_active_modal();
        assert_eq!(drawer.is_open(), !allow, "drawer, allow {allow}");
        assert_eq!(asked.get(), 1);
        drawer.close();
        assert!(!drawer.is_open(), "the app still controls it");
    }
}

#[cfg(feature = "native-accessibility")]
/// Screen readers: the sheet handle offers Expand while partial and Collapse
/// while expanded (TalkBack, VoiceOver and Narrator list them as actions),
/// and running it moves the sheet.
#[test]
fn the_sheet_handle_offers_expand_and_collapse_to_screen_readers() -> Result<(), &'static str> {
    use accesskit::{Action, ActionRequest, NodeId, TreeId};
    use iron_engine_ui::core::accessibility::AccessibilityTree;
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::core::native_accessibility::{dispatch_action, AccessKitExt};
    let c = SheetController::with_state(SheetState::Partial);
    let mut root: Box<dyn Widget> = Box::new(Md3BottomSheet::modal(
        Md3Text::new("page"),
        Md3Text::new("folha"),
        c.clone(),
    ));
    let mut manager = InteractionManager::default();
    for (state, offered, next) in [
        (SheetState::Partial, Action::Expand, SheetState::Expanded),
        (SheetState::Expanded, Action::Collapse, SheetState::Partial),
    ] {
        assert_eq!(c.state(), state);
        let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            LayoutBoxes::default(),
        );
        let mut engine = LayoutEngine::default();
        for _ in 0..2 {
            render_widget_tree(
                &mut root,
                &mut engine,
                &CssContext::new(800.0, 600.0),
                &ThemeManager::default(),
                800.0,
                600.0,
                &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
            );
        }
        let tree = AccessibilityTree::build_from_tree(root.as_ref(), &boxes);
        let handle = tree
            .nodes
            .values()
            .find(|n| n.expanded.is_some() && n.id != root.id())
            .map(|n| n.id)
            .ok_or("handle node")?;
        let update = tree.to_accesskit(1.0).ok_or("update")?;
        let node = update
            .nodes
            .iter()
            .find(|(n, _)| n.0 == handle.0)
            .map(|(_, n)| n)
            .ok_or("native handle")?;
        assert!(
            node.supports_action(offered),
            "{state:?} offers {offered:?}"
        );
        let wrong = if offered == Action::Expand {
            Action::Collapse
        } else {
            Action::Expand
        };
        assert!(
            !node.supports_action(wrong),
            "{state:?} does not offer {wrong:?}"
        );
        let request = |action| ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: NodeId(handle.0),
            data: None,
        };
        assert!(!dispatch_action(
            &request(wrong),
            &mut root,
            &mut manager,
            &hits,
            &boxes
        ));
        assert_eq!(c.state(), state, "the wrong action does nothing");
        assert!(dispatch_action(
            &request(offered),
            &mut root,
            &mut manager,
            &hits,
            &boxes
        ));
        assert_eq!(c.state(), next);
    }
    Ok(())
}

/// The page bridge and MCP (`web_bridge::dispatch_semantic_action`)
/// expand and collapse the sheet handle like a screen reader does through
/// AccessKit: both go through the same dispatcher.
#[test]
fn the_page_bridge_expands_and_collapses_the_sheet_handle() -> Result<(), &'static str> {
    use iron_engine_ui::core::accessibility::{AccessibilityTree, SemanticAction};
    use iron_engine_ui::core::interaction::InteractionManager;
    use iron_engine_ui::window::web_bridge::dispatch_semantic_action;
    let c = SheetController::with_state(SheetState::Partial);
    let mut root: Box<dyn Widget> = Box::new(Md3BottomSheet::modal(
        Md3Text::new("page"),
        Md3Text::new("folha"),
        c.clone(),
    ));
    let mut manager = InteractionManager::default();
    type Make = fn(WidgetId) -> SemanticAction;
    let (expand, collapse): (Make, Make) = (SemanticAction::Expand, SemanticAction::Collapse);
    for (state, offered, wrong, next) in [
        (SheetState::Partial, expand, collapse, SheetState::Expanded),
        (SheetState::Expanded, collapse, expand, SheetState::Partial),
    ] {
        assert_eq!(c.state(), state);
        let (mut p, mut t, mut o, mut ot, mut hits, mut boxes) = (
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            LayoutBoxes::default(),
        );
        let mut engine = LayoutEngine::default();
        for _ in 0..2 {
            render_widget_tree(
                &mut root,
                &mut engine,
                &CssContext::new(800.0, 600.0),
                &ThemeManager::default(),
                800.0,
                600.0,
                &mut RenderOutput::new(&mut p, &mut t, &mut o, &mut ot, &mut hits, &mut boxes),
            );
        }
        let tree = AccessibilityTree::build_from_tree(root.as_ref(), &boxes);
        let handle = tree
            .nodes
            .values()
            .find(|n| n.expanded.is_some() && n.id != root.id())
            .map(|n| n.id)
            .ok_or("handle node")?;
        assert!(!dispatch_semantic_action(
            &wrong(handle),
            &mut root,
            &mut manager,
            &hits,
            &boxes
        ));
        assert_eq!(c.state(), state, "the wrong action does nothing");
        assert!(dispatch_semantic_action(
            &offered(handle),
            &mut root,
            &mut manager,
            &hits,
            &boxes
        ));
        assert_eq!(c.state(), next);
    }
    Ok(())
}

/// Scales of the transformed groups in `commands` (1.0 = none).
fn scales(commands: &[PaintCommand], out: &mut Vec<f32>) {
    for c in commands {
        if let PaintCommand::Transform {
            matrix, commands, ..
        } = c
        {
            out.push(matrix.max_scale());
            scales(commands, out);
        }
    }
}

/// Predictive Back: while the gesture runs the open modal (sheet or dialog)
/// shrinks a little; cancelled it is whole again; committed it closes.
/// Nothing open: the gesture is left to the platform.
#[test]
fn predictive_back_previews_the_exit_of_the_modal_on_top() {
    use iron_engine_ui::widgets::{Md3Modal, ModalController};
    let sheet = SheetController::with_state(SheetState::Expanded);
    let dialog = ModalController::new();
    dialog.open();
    type IsOpen = Box<dyn Fn() -> bool>;
    let roots: Vec<(Box<dyn Widget>, IsOpen)> = vec![
        (
            Box::new(Md3BottomSheet::modal(
                Md3Text::new("page"),
                Md3Text::new("folha"),
                sheet.clone(),
            )),
            Box::new(move || sheet.is_open()),
        ),
        (
            Box::new(Md3Modal::new(
                Md3Text::new("page"),
                Md3Text::new("dialog"),
                dialog.clone(),
            )),
            Box::new(move || dialog.is_open()),
        ),
    ];
    for (mut root, open) in roots {
        frame(&mut root, true);
        let shrunk = |f: &Frame| {
            let mut s = Vec::new();
            scales(&f.overlay, &mut s);
            s.iter().any(|v| *v < 0.999)
        };
        assert!(!shrunk(&frame(&mut root, true)), "whole at rest");
        assert!(root.predictive_back(Some(0.6)));
        let f = frame(&mut root, true);
        assert!(shrunk(&f), "shrinks during the gesture");
        assert!(root.predictive_back(None));
        assert!(
            !shrunk(&frame(&mut root, true)),
            "whole again when cancelled"
        );
        assert!(root.predictive_back(Some(1.0)));
        assert!(root.dismiss_active_modal(), "committed");
        assert!(!open());
        for _ in 0..60 {
            root.tick(1.0 / 60.0);
        }
        frame(&mut root, true);
        assert!(
            !root.predictive_back(Some(0.5)),
            "nothing open: the platform's"
        );
    }
}
