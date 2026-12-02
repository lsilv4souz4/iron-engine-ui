//! Tabs with panels (`Md3Tabs::with_panels` → `Md3TabView`): only the
//! active panel enters layout, semantics and focus order; automatic
//! or manual activation; Expressive transition that settles.

use crate::support;
use support::*;

use iron_engine_ui::core::accessibility::AccessibilityRole;
use iron_engine_ui::core::interaction::InteractionManager;
use iron_engine_ui::prelude::*;

const W: f32 = 480.0;
const H: f32 = 400.0;

fn items() -> Vec<TabItem> {
    ["General", "Network", "Account"]
        .into_iter()
        .map(TabItem::new)
        .collect()
}

/// Three panels, each with a button; returns the view and the button ids.
fn view(manual: bool) -> (Md3TabView, Vec<WidgetId>) {
    let buttons: Vec<Md3Button> = ["Save general", "Save network", "Save account"]
        .into_iter()
        .map(|l| Md3Button::new(l, ButtonVariant::Filled))
        .collect();
    let ids = buttons.iter().map(|b| b.id()).collect();
    let panels = buttons
        .into_iter()
        .map(|b| Box::new(b) as Box<dyn Widget>)
        .collect();
    let tabs =
        Md3Tabs::new("Preferences", items(), TabsVariant::Primary).with_manual_activation(manual);
    (tabs.with_panels(panels), ids)
}

fn tabs_id(v: &Md3TabView) -> Result<WidgetId, String> {
    Ok(v.tabs().ok_or("tabs")?.id())
}

#[test]
fn inactive_panels_are_absent_from_layout_and_accessibility() -> Result<(), String> {
    let (v, buttons) = view(false);
    let panel_ids = v.panel_ids().to_vec();
    let mut root: Box<dyn Widget> = Box::new(v);
    let frame = Frame::draw(&mut root, W, H);
    assert!(
        frame.boxes.contains_key(&buttons[0]),
        "active content laid out"
    );
    assert!(frame.boxes.contains_key(&panel_ids[0]));
    for hidden in [buttons[1], buttons[2], panel_ids[1], panel_ids[2]] {
        assert!(
            !frame.boxes.contains_key(&hidden),
            "{hidden:?} has no layout"
        );
    }
    let q = A11yQuery::of_frame(root.as_ref(), &frame);
    q.assert_tree_valid()?;
    let panels = q.by_role(AccessibilityRole::TabPanel);
    assert_eq!(panels.len(), 1, "only the active panel is semantic");
    assert_eq!(panels[0].id, panel_ids[0]);
    assert_eq!(panels[0].label.as_deref(), Some("General"));
    for hidden in [buttons[1], buttons[2]] {
        assert!(!q.tree.nodes.contains_key(&hidden));
    }
    let tabs = q.by_role(AccessibilityRole::Tab);
    assert_eq!(tabs.len(), 3);
    for (tab, panel) in tabs.iter().zip(&panel_ids) {
        assert_eq!(tab.controls, vec![*panel], "tab controls its panel");
        assert_eq!(tab.set_size, Some(3));
    }
    // The button sits under the panel.
    let under_panel = q.tree.children.get(&panel_ids[0]).ok_or("panel children")?;
    assert!(under_panel.contains(&buttons[0]));
    Ok(())
}

#[test]
fn automatic_activation_switches_the_panel_with_the_arrow() -> Result<(), String> {
    let (mut v, buttons) = view(false);
    let id = tabs_id(&v)?;
    let rect = std_layout(&mut v, W)?;
    let r = v.dispatch_event_to_target(id, &key(RIGHT), rect);
    assert_eq!(r, EventResponse::Consumed);
    assert_eq!(v.active(), 1);
    let panel = v.active_panel().ok_or("panel")?;
    assert_eq!(panel.content().map(|c| c.id()), Some(buttons[1]));
    let mut root: Box<dyn Widget> = Box::new(v);
    let frame = Frame::draw(&mut root, W, H);
    assert!(frame.boxes.contains_key(&buttons[1]));
    assert!(!frame.boxes.contains_key(&buttons[0]));
    Ok(())
}

#[test]
fn manual_activation_moves_focus_and_enter_selects() -> Result<(), String> {
    let (mut v, _) = view(true);
    let id = tabs_id(&v)?;
    let rect = std_layout(&mut v, W)?;
    v.dispatch_event_to_target(id, &key(RIGHT), rect);
    v.dispatch_event_to_target(id, &key(RIGHT), rect);
    let tabs = v.tabs().ok_or("tabs")?;
    assert_eq!(tabs.focused_index(), 2, "arrows move the focus");
    assert_eq!(tabs.selected(), 0, "but do not select");
    assert_eq!(v.active(), 0);
    let q = A11yQuery::of_widget(tabs, rect);
    let owner = q.tree.nodes.get(&id).ok_or("tab list")?;
    let focused_tab = q.active_descendant_of(owner.id).ok_or("descendant")?;
    assert_eq!(focused_tab.label.as_deref(), Some("Account"));
    assert_eq!(focused_tab.selected, Some(false));
    v.dispatch_event_to_target(id, &key(ENTER), rect);
    assert_eq!(v.active(), 2);
    v.dispatch_event_to_target(id, &key(HOME), rect);
    assert_eq!(v.active(), 2, "Home only moves the focus");
    v.dispatch_event_to_target(id, &key(SPACE), rect);
    assert_eq!(v.active(), 0, "Space activates");
    Ok(())
}

#[test]
fn tab_from_the_tab_list_goes_into_the_active_panel() -> Result<(), String> {
    let (mut v, buttons) = view(false);
    v.select(1);
    let id = tabs_id(&v)?;
    let mut root: Box<dyn Widget> = Box::new(v);
    let frame = Frame::draw(&mut root, W, H);
    let order = InteractionManager::focus_order(&frame.hits);
    let tabs_at = order
        .iter()
        .position(|w| *w == id)
        .ok_or("tabs focusable")?;
    assert_eq!(order.get(tabs_at + 1), Some(&buttons[1]), "{order:?}");
    assert!(!order.contains(&buttons[0]) && !order.contains(&buttons[2]));
    Ok(())
}

#[test]
fn panel_transition_springs_and_settles() -> Result<(), String> {
    let (mut v, _) = view(false);
    let rect = std_layout(&mut v, W)?;
    assert_idle(&mut v, rect)?;
    v.select(2);
    let p = v.active_panel().ok_or("panel")?;
    assert!(p.enter_progress() < 0.01, "starts transparent");
    assert!(p.paint_opacity() < 0.01);
    assert!(v.tick(FRAME));
    let p = v.active_panel().ok_or("panel")?;
    let mid = p.enter_progress();
    assert!(mid > 0.0 && mid < 1.0, "in flight: {mid}");
    assert_ne!(p.paint_transform(rect), Affine2::IDENTITY, "slides in");
    settle(&mut v).ok_or("never settles")?;
    let p = v.active_panel().ok_or("panel")?;
    assert_eq!(p.enter_progress(), 1.0);
    assert_eq!(p.paint_transform(rect), Affine2::IDENTITY);
    assert_idle(&mut v, rect)?;
    Ok(())
}

#[test]
fn reduced_motion_snaps_the_panel() -> Result<(), String> {
    let (mut v, _) = view(false);
    let rect = std_layout(&mut v, W)?;
    v.set_reduced_motion(true);
    settle(&mut v).ok_or("settle")?;
    v.select(1);
    assert_eq!(
        v.active_panel().ok_or("panel")?.enter_progress(),
        1.0,
        "no fade under reduced motion"
    );
    let mut ticks = 0;
    while v.tick(FRAME) {
        ticks += 1;
        if ticks > 30 {
            return Err("still animating".into());
        }
    }
    assert!(ticks <= 1, "only the tab indicator snap remains: {ticks}");
    assert_idle(&mut v, rect)?;
    Ok(())
}

#[test]
fn matrix_tab_view_is_valid_and_idle() -> Result<(), String> {
    for case in matrix() {
        for manual in [false, true] {
            let (mut v, buttons) = view(manual);
            v.select(1);
            let what = format!("manual={manual} {case:?}");
            let rect = layout(&mut v, W, case.metrics)?;
            assert!(rect.height > 0.0, "{what}");
            let mut root: Box<dyn Widget> = Box::new(v);
            let theme = ThemeManager::default();
            let frame = Frame::draw_with(&mut root, W, H, &theme);
            assert!(frame.boxes.contains_key(&buttons[1]), "{what}");
            assert!(!frame.boxes.contains_key(&buttons[0]), "{what}");
            A11yQuery::of_frame(root.as_ref(), &frame)
                .assert_tree_valid()
                .map_err(|e| format!("{what}: {e}"))?;
            assert_idle(root.as_mut(), rect).map_err(|e| format!("{what}: {e}"))?;
        }
    }
    Ok(())
}
