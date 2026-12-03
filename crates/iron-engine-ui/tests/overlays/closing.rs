//! Single visibility signal
//! (a skeleton scrolled out or not painted by its parent stops asking for
//! frames; `Md3Deferred` with no extra frame using a waker), `Md3BlockUi`
//! that covers only its own child and does not change a modal's scope,
//! `Md3ScrollToTop` taking no space when hidden, `aria-busy` on both bridges
//! and the composition of F6 / Ctrl+F6 with the toast stack.
// Test/example code: an out-of-range index fails the test, it is not a user-facing crash.
#![allow(clippy::indexing_slicing)]

use crate::support;
use support::*;

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use iron_engine_ui::core::conductor::{HeadlessHost, TestRuntime};
use iron_engine_ui::core::coords::LogicalPoint;
use iron_engine_ui::core::interaction::{
    pending_focus_request, request_focus_after_layout, take_focus_request, FocusTiming,
    InteractionManager, WidgetHitBox,
};
use iron_engine_ui::core::widget::{render_widget_tree, FlexContainer, RenderOutput};
use iron_engine_ui::css::values::CssContext;
use iron_engine_ui::js::events::{DomEvent, DomEventKind};
use iron_engine_ui::layout::engine::LayoutEngine;
use iron_engine_ui::layout::LayoutRect;
use iron_engine_ui::prelude::gpu::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    Md3BlockUi, Md3Deferred, Md3Modal, Md3ScrollToTop, Md3ScrollView, Md3Skeleton, Md3SplitPane,
    Md3ToastHost, ModalController, Notification, NotificationController, ScrollState,
    SplitPaneAxis,
};

const W: f32 = 400.0;
const H: f32 = 300.0;

/// One frame with a persistent layout engine (like a real window: the
/// paint pass number is per engine).
struct Window {
    engine: LayoutEngine,
    theme: ThemeManager,
}

impl Window {
    fn new() -> Self {
        Self {
            engine: LayoutEngine::new(),
            theme: ThemeManager::default(),
        }
    }

    fn draw(
        &mut self,
        root: &mut Box<dyn Widget>,
    ) -> (Vec<WidgetHitBox>, HashMap<WidgetId, LayoutRect>) {
        let (mut a, mut b, mut c, mut d) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut hits, mut boxes) = (Vec::new(), HashMap::new());
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(W, H).with_ui_metrics(self.theme.ui_metrics()),
            &self.theme,
            W,
            H,
            &mut RenderOutput::new(&mut a, &mut b, &mut c, &mut d, &mut hits, &mut boxes),
        );
        (hits, boxes)
    }
}

fn skeleton_page() -> (Box<dyn Widget>, ScrollState) {
    let state = ScrollState::new();
    let mut body = FlexContainer::col();
    body.add_child(Md3Skeleton::list_item());
    let mut spacer = FlexContainer::col();
    spacer.style.height = CssValue::Dp(2000.0);
    body.add_child(spacer);
    let mut view = Md3ScrollView::new(body).with_state(state.clone());
    view.style.width = CssValue::Percent(100.0);
    view.style.height = CssValue::Dp(H);
    (Box::new(view), state)
}

fn scroll_view(root: &mut Box<dyn Widget>) -> Result<&mut Md3ScrollView, String> {
    root.as_any_mut()
        .downcast_mut::<Md3ScrollView>()
        .ok_or_else(|| "root is not the scroll view".to_string())
}

#[test]
fn skeleton_scrolled_out_of_a_scroll_view_requests_no_frames() -> Result<(), String> {
    let (mut root, _state) = skeleton_page();
    let mut window = Window::new();
    window.draw(&mut root);
    assert!(root.tick(FRAME), "on screen: the shimmer animates");

    scroll_view(&mut root)?.scroll_to(1500.0);
    // Settle the scroll, then the page must be idle.
    let mut idle = false;
    for _ in 0..240 {
        window.draw(&mut root);
        if !root.tick(FRAME) {
            idle = true;
            break;
        }
    }
    assert!(idle, "scrolled out: no frame requested");
    window.draw(&mut root);
    assert!(!root.tick(FRAME), "stays idle");

    scroll_view(&mut root)?.scroll_to(0.0);
    window.draw(&mut root);
    window.draw(&mut root);
    assert!(root.tick(FRAME), "back on screen: the shimmer restarts");
    Ok(())
}

/// A parent that stops painting its child (like a list that culls rows
/// outside the viewport) without ever painting it with an empty clip.
#[derive(Debug)]
struct Culling {
    id: WidgetId,
    children: Vec<Box<dyn Widget>>,
    culled: Rc<Cell<bool>>,
}

impl Widget for Culling {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(
        &mut self,
        engine: &mut LayoutEngine,
        ctx: &CssContext,
    ) -> iron_engine_ui::layout::NodeId {
        let child = self.children[0].layout(engine, ctx);
        let node = engine
            .create_flex_node(
                &FlexDivStyle::col()
                    .with_width(CssValue::Percent(100.0))
                    .with_height(CssValue::Percent(100.0)),
                ctx,
            )
            .unwrap_or_else(|_| engine.fallback_leaf_node());
        let _ = engine.set_children(node, &[child]);
        node
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn children(&self) -> &[Box<dyn Widget>] {
        if self.culled.get() {
            &[]
        } else {
            &self.children
        }
    }
    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }
    fn tick(&mut self, dt: f32) -> bool {
        self.children[0].tick(dt)
    }
}

#[test]
fn skeleton_skipped_by_its_parent_stops_ticking() {
    let culled = Rc::new(Cell::new(false));
    let mut root: Box<dyn Widget> = Box::new(Culling {
        id: WidgetId::next(),
        children: vec![Box::new(Md3Skeleton::text(2))],
        culled: culled.clone(),
    });
    let mut window = Window::new();
    window.draw(&mut root);
    assert!(root.tick(FRAME));
    culled.set(true);
    window.draw(&mut root);
    assert!(
        !root.tick(FRAME),
        "one paint pass without the skeleton: it is not on screen"
    );
    culled.set(false);
    window.draw(&mut root);
    assert!(root.tick(FRAME));
}

#[test]
fn skeleton_wakes_the_host_when_it_comes_back() {
    let culled = Rc::new(Cell::new(false));
    let wakes = Arc::new(AtomicUsize::new(0));
    let mut root: Box<dyn Widget> = Box::new(Culling {
        id: WidgetId::next(),
        children: vec![Box::new(Md3Skeleton::rect(80.0, 20.0))],
        culled: culled.clone(),
    });
    let counter = wakes.clone();
    root.children_mut()[0].set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let mut window = Window::new();
    window.draw(&mut root);
    window.draw(&mut root);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "visible all the time: no wake"
    );
    culled.set(true);
    window.draw(&mut root);
    culled.set(false);
    window.draw(&mut root);
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "came back: one wake");
}

#[test]
fn deferred_with_a_host_wake_needs_no_active_tick() -> Result<(), String> {
    let built = Rc::new(Cell::new(0));
    let b = built.clone();
    let mut deferred = Md3Deferred::new(move || {
        b.set(b.get() + 1);
        Box::new(FlexContainer::col())
    });
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    deferred.set_wakeup_notifier(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let mut page = FlexContainer::col();
    page.style.width = CssValue::Percent(100.0);
    page.style.height = CssValue::Percent(100.0);
    page.add_child(deferred);
    let mut root: Box<dyn Widget> = Box::new(page);
    let mut window = Window::new();
    window.draw(&mut root);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "the paint asked for the frame"
    );
    assert!(!root.tick(FRAME), "no extra frame requested by the tick");
    window.draw(&mut root);
    assert_eq!(
        built.get(),
        1,
        "mounted on the frame requested by the waker"
    );
    assert!(!root.tick(FRAME));
    Ok(())
}

fn click_at(
    root: &mut Box<dyn Widget>,
    hits: &[WidgetHitBox],
    boxes: &HashMap<WidgetId, LayoutRect>,
    at: (f32, f32),
) {
    let mut im = InteractionManager::new();
    let p = LogicalPoint::new(at.0, at.1);
    im.on_pointer_down(p, 0, hits, root, boxes);
    im.on_pointer_up(p, 0, hits, root, boxes);
}

#[test]
fn blocked_ui_covers_only_its_child_not_a_modal_above() -> Result<(), String> {
    let (blocked_clicks, bc) = counter();
    let big = Md3Button::new("Content", ButtonVariant::Filled)
        .with_on_click(move || bc.set(bc.get() + 1));
    let mut page = FlexContainer::col();
    page.style.width = CssValue::Percent(100.0);
    page.style.height = CssValue::Percent(100.0);
    page.add_child(Md3BlockUi::new(big).with_blocked(true));
    let (ok_clicks, oc) = counter();
    let ok =
        Md3Button::new("OK", ButtonVariant::Filled).with_on_click(move || oc.set(oc.get() + 1));
    let ok_id = ok.id();
    let controller = ModalController::new();
    controller.open();
    let mut root: Box<dyn Widget> =
        Box::new(Md3Modal::new(page, ok, controller).with_animated_reveal(false));
    let frame = Frame::draw(&mut root, W, H);
    let r = *frame.boxes.get(&ok_id).ok_or("OK has no box")?;
    click_at(&mut root, &frame.hits, &frame.boxes, center(r));
    assert_eq!(
        ok_clicks.get(),
        1,
        "the modal above the block receives the click"
    );
    assert_eq!(blocked_clicks.get(), 0);
    Ok(())
}

#[test]
fn blocked_ui_inside_a_modal_keeps_the_modal_scope() -> Result<(), String> {
    let outside = Md3Button::new("Outside", ButtonVariant::Filled);
    let outside_id = outside.id();
    let inside = Md3Button::new("Inside", ButtonVariant::Filled);
    let inside_id = inside.id();
    let mut content = FlexContainer::col();
    content.add_child(outside);
    content.add_child(Md3BlockUi::new(inside).with_blocked(true));
    let controller = ModalController::new();
    controller.open();
    let modal =
        Md3Modal::new(FlexContainer::col(), content, controller).with_animated_reveal(false);
    let modal_id = modal.id();
    let mut root: Box<dyn Widget> = Box::new(modal);
    let frame = Frame::draw(&mut root, W, H);
    let scope = root.keyboard_focus_scope().ok_or("no scope")?;
    assert_eq!(scope.owner, modal_id, "the scope is still the modal's");
    let mut im = InteractionManager::new();
    let mut visited = Vec::new();
    for _ in 0..6 {
        im.dispatch_keyboard_event(&key(TAB), &mut root, &frame.hits, &frame.boxes);
        visited.extend(im.focused_widget);
    }
    assert!(
        visited.contains(&outside_id),
        "Tab reaches the rest of the modal: {visited:?}"
    );
    assert!(
        !visited.contains(&inside_id),
        "Tab does not enter the block"
    );

    // The blocked child is not the pointer target.
    let r = *frame.boxes.get(&inside_id).ok_or("Inside has no box")?;
    let (x, y) = center(r);
    let top = frame
        .hits
        .iter()
        .enumerate()
        .filter(|(_, h)| h.rect.contains_point(x, y) && !h.clip.intersect(h.rect).is_empty())
        .max_by_key(|(i, h)| (h.z_layer, *i))
        .map(|(_, h)| h.id);
    assert_ne!(
        top,
        Some(inside_id),
        "the blocked child is not a click target"
    );
    Ok(())
}

#[test]
fn scroll_to_top_takes_no_space_while_hidden() -> Result<(), String> {
    let state = ScrollState::new();
    let mut button = Md3ScrollToTop::new(state.clone());
    let r = std_layout(&mut button, 120.0)?;
    assert!(button.is_collapsed());
    assert_eq!((r.width, r.height), (0.0, 0.0), "hidden: takes no space");
    state.store(0.0, 900.0);
    for _ in 0..240 {
        if !button.tick(FRAME) {
            break;
        }
    }
    let r = std_layout(&mut button, 120.0)?;
    assert!(r.height >= 56.0, "visible: measures the FAB ({r:?})");
    Ok(())
}

#[test]
fn busy_reaches_the_web_mirror_and_accesskit() {
    use iron_engine_ui::core::accessibility::{AccessibilityRole, AccessibleNode};
    let node = AccessibleNode::new(
        WidgetId::next(),
        AccessibilityRole::Group,
        LayoutRect::default(),
    )
    .with_busy(true);
    assert!(node.busy);
    #[cfg(feature = "native-accessibility")]
    {
        use iron_engine_ui::core::accessibility::AccessibilityTree;
        use iron_engine_ui::core::native_accessibility::AccessKitExt;
        let mut tree = AccessibilityTree::new();
        let root = WidgetId::next();
        tree.insert_node(
            AccessibleNode::new(root, AccessibilityRole::Group, LayoutRect::default()),
            None,
        );
        let id = node.id;
        tree.insert_node(node, Some(root));
        let nodes = tree.to_accesskit(1.0).map(|u| u.nodes).unwrap_or_default();
        let busy = nodes
            .iter()
            .find(|(n, _)| n.0 == id.0)
            .map(|(_, n)| n.is_busy());
        assert_eq!(busy, Some(true));
    }
}

fn split_in_toasts() -> (Box<dyn Widget>, NotificationController) {
    let c = NotificationController::new();
    let split = Md3SplitPane::new(
        "Editor",
        SplitPaneAxis::Horizontal,
        vec![
            Box::new(FlexContainer::col()) as Box<dyn Widget>,
            Box::new(FlexContainer::col()),
            Box::new(FlexContainer::col()),
        ],
    );
    let mut page = FlexContainer::col();
    page.style.width = CssValue::Percent(100.0);
    page.style.height = CssValue::Percent(100.0);
    page.add_child(split);
    (Box::new(Md3ToastHost::new(c.clone(), page)), c)
}

fn split_of(root: &dyn Widget, id: WidgetId) -> Option<&Md3SplitPane> {
    iron_engine_ui::core::widget::find_widget(root, id)
        .and_then(|w| w.as_any().downcast_ref::<Md3SplitPane>())
}

#[test]
fn f6_on_a_focused_split_pane_stays_there_and_falls_to_toasts_otherwise() -> Result<(), String> {
    let _rt = TestRuntime::new();
    let _hh = HeadlessHost::new();
    let (mut root, c) = split_in_toasts();
    c.show(Notification::info("Saved"));
    root.tick(FRAME);
    let frame = Frame::draw(&mut root, W, H);
    let split_id = frame
        .hits
        .iter()
        .find(|h| {
            iron_engine_ui::core::widget::find_widget(root.as_ref(), h.id)
                .is_some_and(|w| w.as_any().is::<Md3SplitPane>())
        })
        .map(|h| h.id)
        .ok_or("divider has no box")?;
    let mut im = InteractionManager::new();
    im.set_keyboard_focus(Some(split_id), &mut root, &frame.boxes);
    let _ = take_focus_request();
    let f6 = KeyDsl::press("F6")?;
    assert_eq!(
        im.dispatch_keyboard_event(&f6, &mut root, &frame.hits, &frame.boxes),
        EventResponse::Consumed
    );
    assert_eq!(
        split_of(root.as_ref(), split_id).map(Md3SplitPane::active_handle),
        Some(1)
    );
    assert_ne!(
        im.focused_widget.map(|f| f != split_id),
        Some(true),
        "focus stays on the divider"
    );

    // Without focus on the splitter, F6 reaches the toast stack.
    let mut im = InteractionManager::new();
    im.dispatch_keyboard_event(&f6, &mut root, &frame.hits, &frame.boxes);
    assert_eq!(
        split_of(root.as_ref(), split_id).map(Md3SplitPane::active_handle),
        Some(1),
        "the divider did not change"
    );
    assert!(
        im.focused_widget != Some(split_id),
        "focus was requested for the toast stack"
    );
    Ok(())
}

#[test]
fn focus_requests_share_one_slot_with_a_timing() {
    let a = WidgetId::next();
    let b = WidgetId::next();
    iron_engine_ui::core::interaction::request_focus(a);
    request_focus_after_layout(b);
    assert_eq!(pending_focus_request(), Some((b, FocusTiming::AfterLayout)));
    assert_eq!(take_focus_request(), None, "the last request wins");
    assert_eq!(
        iron_engine_ui::core::interaction::take_deferred_focus_request(),
        Some(b)
    );
    assert_eq!(pending_focus_request(), None);
}

#[test]
fn ctrl_f6_still_reaches_the_docking_workspace_inside_a_toast_host() {
    use iron_engine_core::docking::{DockCommand, DockZone, PanelId, WorkspaceModel};
    use iron_engine_ui::docking::{DockWorkspaceView, PanelRegistry};
    use iron_engine_ui::widgets::Md3InternalWindow;
    let _rt = TestRuntime::new();
    let mut ws = WorkspaceModel::new();
    let _ = ws.apply(DockCommand::DockPanel {
        source_panel: PanelId::new("terminal"),
        target_group: None,
        zone: DockZone::CenterTab,
    });
    let view = DockWorkspaceView::new(ws, PanelRegistry::new())
        .with_floating_window(Md3InternalWindow::new("A", 10.0, 10.0, 200.0, 120.0))
        .with_floating_window(Md3InternalWindow::new("B", 40.0, 40.0, 200.0, 120.0));
    let c = NotificationController::new();
    let mut root: Box<dyn Widget> = Box::new(Md3ToastHost::new(c, view));
    let frame = Frame::draw(&mut root, W, H);
    let mut im = InteractionManager::new();
    let ctrl_f6 = DomEvent::new(DomEventKind::KeyDown {
        key_code: 117,
        shift: false,
        ctrl: true,
        alt: false,
    });
    im.dispatch_keyboard_event(&ctrl_f6, &mut root, &frame.hits, &frame.boxes);
    let mut top = None;
    iron_engine_ui::core::widget::walk_semantic(root.as_ref(), &mut |w| {
        if let Some(v) = w.as_any().downcast_ref::<DockWorkspaceView>() {
            top = v.floating_windows.last().map(|w| w.title.clone());
        }
    });
    assert_eq!(
        top.as_deref(),
        Some("A"),
        "Ctrl+F6 brings the next window to the front"
    );
}
