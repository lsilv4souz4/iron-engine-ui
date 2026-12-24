//! Frames with no visible change. Each test runs the windowless
//! host (`WinitApp` with diagnostics) through the same path as real
//! events and checks that whatever does not change the screen costs no `tick`, frame or
//! layout. Virtual time (`TestRuntime`) where there is a timer.
use crate::support::widgets::center;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        conductor::TestRuntime,
        diagnostics::{UiDiagnostics, WorkCounters},
    },
    layout::LayoutRect,
    prelude::*,
};

use iron_engine_ui::window::HostInstant as Instant;
use std::{cell::RefCell, rc::Rc, time::Duration};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;
const FRAME: Duration = Duration::from_millis(16);

struct Host {
    app: WinitApp,
    diagnostics: UiDiagnostics,
    rt: Option<TestRuntime>,
    now: Instant,
}

impl Host {
    fn new(root: impl Widget + 'static, rt: Option<TestRuntime>) -> Self {
        let diagnostics = UiDiagnostics::new(4096);
        let app = WinitApp::new("Frames", WIDTH, HEIGHT)
            .with_root(root)
            .with_diagnostics(diagnostics.clone());
        let mut host = Self {
            app,
            diagnostics,
            rt,
            now: Instant::now(),
        };
        host.settle();
        host
    }
    fn work(&self) -> WorkCounters {
        self.diagnostics.frame_counters().work
    }
    /// One host iteration: virtual time and the animation clock move one
    /// frame; returns whether something still animates.
    fn step(&mut self) -> bool {
        if let Some(rt) = &self.rt {
            rt.advance(FRAME);
        }
        self.now += FRAME;
        self.app.step_frame_with_now(self.now).1
    }
    fn frame(&mut self) {
        assert!(self.app.build_main_scene(WIDTH, HEIGHT), "layout rejected");
    }
    /// Draws and ticks until nothing animates; returns the frames drawn.
    fn settle(&mut self) -> usize {
        let mut frames = 0;
        loop {
            frames += 1;
            self.frame();
            if !self.step() {
                return frames;
            }
            assert!(frames < 2000, "never settled");
        }
    }
}

// ------------------------------------------------------------------ 2a

type Results = Rc<RefCell<Vec<(String, SnackbarResult)>>>;

fn snackbar_host() -> (Host, SnackbarController, Results) {
    let rt = TestRuntime::new();
    let controller = SnackbarController::new();
    let results: Results = Rc::default();
    let log = results.clone();
    controller.set_on_result(move |m, r| log.borrow_mut().push((m.text.clone(), r)));
    let mut root = FlexContainer::col();
    root.add_child(Md3Snackbar::new(controller.clone()));
    (Host::new(root, Some(rt)), controller, results)
}

#[test]
fn a_visible_snackbar_costs_no_tick_until_its_timeout() {
    let (mut host, controller, results) = snackbar_host();
    controller.show(SnackbarMessage::new("File saved"));
    let enter = host.settle();
    assert!(enter > 1, "the enter animation ran ({enter} frames)");
    assert_eq!(
        controller.current().map(|m| m.text).as_deref(),
        Some("File saved")
    );
    // Resting on screen: the host only waits for the conductor timer.
    let before = host.work();
    let mut waited = Duration::ZERO;
    while controller.elapsed() < 3.9 {
        assert!(
            !host.step(),
            "ticking while the message rests ({waited:?} after {enter} frames)"
        );
        waited += FRAME;
    }
    let rest = host.work();
    assert_eq!(
        rest.active_ticks, before.active_ticks,
        "no active tick at rest"
    );
    assert_eq!(
        rest.widget_ticks, before.widget_ticks,
        "no widget visited at rest"
    );
    assert!(results.borrow().is_empty());
    assert!(waited > Duration::from_secs(3), "rested {waited:?}");
    // The deadline fires the timeout once, and the exit animates.
    let mut exit = 0;
    while results.borrow().is_empty() {
        host.frame();
        host.step();
        exit += 1;
        assert!(exit < 40, "timeout never fired");
    }
    let exit_frames = host.settle();
    assert!(exit_frames > 1, "the exit animation ran");
    assert_eq!(
        *results.borrow(),
        vec![("File saved".to_owned(), SnackbarResult::TimedOut)]
    );
    assert!(controller.current().is_none());
    for _ in 0..100 {
        assert!(!host.step());
    }
    assert_eq!(results.borrow().len(), 1, "result reported once");
}

#[test]
fn long_indefinite_and_action_snackbars_keep_their_behaviour() {
    let (mut host, controller, results) = snackbar_host();
    controller.show(SnackbarMessage::new("Long").with_duration(SnackbarDuration::Long));
    controller.show(SnackbarMessage::new("With action").with_action("Undo"));
    host.settle();
    let before = host.work();
    // Nine seconds in: the Long one is still there and nothing ticked.
    for _ in 0..(9_000 / 16) {
        assert!(!host.step());
    }
    assert_eq!(host.work().active_ticks, before.active_ticks);
    assert!(results.borrow().is_empty());
    for _ in 0..(1_200 / 16) {
        host.frame();
        host.step();
    }
    assert_eq!(
        results.borrow().first().cloned(),
        Some(("Long".to_owned(), SnackbarResult::TimedOut))
    );
    // The action message is Indefinite: a minute later it is still shown.
    host.settle();
    for _ in 0..(60_000 / 16) {
        assert!(!host.step());
    }
    assert_eq!(
        controller.current().map(|m| m.text).as_deref(),
        Some("With action")
    );
    controller.perform_action();
    host.settle();
    assert_eq!(
        results.borrow().last().cloned(),
        Some(("With action".to_owned(), SnackbarResult::ActionPerformed))
    );
    // Dismissed before its timeout: the timer is cancelled, one result only.
    controller.show(SnackbarMessage::new("Short"));
    host.settle();
    controller.dismiss();
    for _ in 0..(6_000 / 16) {
        host.frame();
        host.step();
    }
    let curtas: Vec<_> = results
        .borrow()
        .iter()
        .filter(|(text, _)| text == "Short")
        .map(|(_, r)| *r)
        .collect();
    assert_eq!(curtas, vec![SnackbarResult::Dismissed]);
}

// ------------------------------------------------------------------ 2b

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs fresh thread-local state; wasm32 runs every test on one thread (passes alone)"
)]
fn the_tooltip_delay_costs_no_tick() -> Result<(), String> {
    let rt = TestRuntime::new();
    let tooltip = Md3TooltipBox::new(
        Md3IconButton::new(md3_icons::Md3IconPaths::SHARE, "Share"),
        TooltipContent::plain("Share link"),
    );
    let anchor = tooltip.id();
    let mut root = FlexContainer::col();
    root.add_child(tooltip);
    let mut host = Host::new(root, Some(rt));
    let rect = host.app.widget_rect(anchor).ok_or("anchor not laid out")?;
    let shown = |host: &Host| {
        host.app
            .frame_commands()
            .3
            .iter()
            .any(|c| c.text.contains("Share link"))
    };
    let start = host.rt.as_ref().map(TestRuntime::now).unwrap_or_default();
    host.app.pointer_moved(center(rect));
    // The hover state layer animates; then everything rests while the
    // 0.5 s delay runs on a conductor timer.
    host.settle();
    let elapsed = |host: &Host| host.rt.as_ref().map(TestRuntime::now).unwrap_or_default() - start;
    assert!(
        elapsed(&host) < Duration::from_millis(500),
        "ticked through the delay ({:?})",
        elapsed(&host)
    );
    assert!(!shown(&host));
    let before = host.work();
    while elapsed(&host) + FRAME < Duration::from_millis(500) {
        assert!(!host.step(), "ticking during the delay");
    }
    assert_eq!(host.work().active_ticks, before.active_ticks);
    // The deadline wakes the tooltip, which fades in.
    let mut steps = 0;
    while !shown(&host) {
        host.frame();
        host.step();
        steps += 1;
        assert!(steps < 10, "the tooltip never appeared");
    }
    assert!(host.settle() > 1, "fade-in frames");
    assert!(shown(&host));
    Ok(())
}

#[test]
fn starting_the_tooltip_delay_asks_for_no_frame() -> Result<(), String> {
    let rt = TestRuntime::new();
    // A hit-testable anchor with no hover look of its own: only the tooltip
    // reacts to the pointer.
    #[derive(Debug)]
    struct Plain(WidgetId);
    impl Widget for Plain {
        fn id(&self) -> WidgetId {
            self.0
        }
        fn layout(
            &mut self,
            engine: &mut iron_engine_ui::layout::LayoutEngine,
            ctx: &CssContext,
        ) -> iron_engine_ui::layout::NodeId {
            let style = FlexDivStyle::row()
                .with_width(CssValue::Dp(48.0))
                .with_height(CssValue::Dp(48.0));
            engine
                .create_flex_node(&style, ctx)
                .unwrap_or_else(|_| engine.fallback_leaf_node())
        }
        fn render(
            &self,
            _: LayoutRect,
            _: LayoutRect,
            _: &ThemeManager,
            _: &mut Vec<GpuPrimitiveInstance>,
        ) {
        }
    }
    let tooltip = Md3TooltipBox::new(Plain(WidgetId::next()), TooltipContent::plain("Home"));
    let anchor = tooltip.id();
    let mut root = FlexContainer::col();
    root.add_child(tooltip);
    let mut host = Host::new(root, Some(rt));
    let rect = host.app.widget_rect(anchor).ok_or("anchor not laid out")?;
    assert!(
        !host.app.pointer_moved(center(rect)),
        "the delay runs on a timer: nothing to draw yet"
    );
    assert!(!host.step());
    let mut steps = 0;
    while !host
        .app
        .frame_commands()
        .3
        .iter()
        .any(|c| c.text.contains("Home"))
    {
        host.frame();
        host.step();
        steps += 1;
        assert!(steps < 60, "the tooltip never appeared");
    }
    Ok(())
}

// ------------------------------------------------------------------ 2c

/// Overlay instances of the last frame (menus paint there).
fn overlay(host: &Host) -> Vec<GpuPrimitiveInstance> {
    host.app.frame_commands().2.to_vec()
}

#[test]
fn menu_moves_inside_one_item_are_ignored_and_padding_clears_the_highlight() -> Result<(), String> {
    let button = Md3MenuButton::new(
        "File",
        vec![
            Md3MenuItem::new("abrir", "Open"),
            Md3MenuItem::new("salvar", "Save"),
            Md3MenuItem::new("fechar", "Close"),
        ],
    );
    let id = button.id();
    let mut root = FlexContainer::col();
    root.add_child(button);
    let mut host = Host::new(root, None);
    let rect = host.app.widget_rect(id).ok_or("button not laid out")?;
    host.app.pointer_moved(center(rect));
    host.app.pointer_button(true, 0);
    host.app.pointer_button(false, 0);
    host.settle();
    // Park the pointer beside the button, then read the menu without hover.
    let x = rect.x + 24.0;
    host.app
        .pointer_moved(LogicalPoint::new(x, rect.y + rect.height + 1.0));
    host.settle();
    let unlit = overlay(&host);
    // Walk down from the button: the first move that changes something
    // entered the first item.
    let mut y = rect.y + rect.height + 1.0;
    let item_top = loop {
        y += 1.0;
        assert!(y < rect.y + 200.0, "no menu item below the button");
        if host.app.pointer_moved(LogicalPoint::new(x, y)) {
            break y;
        }
    };
    host.settle();
    assert_ne!(overlay(&host), unlit, "the item is highlighted");
    let lit = overlay(&host);
    // Moving inside the same item changes nothing: no frame, no layout.
    let before = host.work();
    for step in 1..=6 {
        assert!(
            !host
                .app
                .pointer_moved(LogicalPoint::new(x + step as f32, item_top + 2.0)),
            "a move inside one item asked for a frame"
        );
    }
    assert!(!host.step(), "nothing to tick");
    assert_eq!(host.work().layout_solves, before.layout_solves);
    assert_eq!(overlay(&host), lit);
    // Back into the menu's top padding: the highlight goes away.
    assert!(
        host.app.pointer_moved(LogicalPoint::new(x, item_top - 1.0)),
        "leaving the item for the padding must repaint"
    );
    host.settle();
    assert_eq!(
        overlay(&host),
        unlit,
        "stale highlight after leaving the item"
    );
    Ok(())
}

// ------------------------------------------------------------------ 2d

/// Two moves to each point; every one must change nothing.
fn assert_still(host: &mut Host, points: &[(f32, f32)], what: &str) {
    let before = host.work();
    for &(x, y) in points {
        for dx in [0.0, 3.0] {
            assert!(
                !host.app.pointer_moved(LogicalPoint::new(x + dx, y)),
                "{what}: a move at ({x}, {y}) asked for a frame"
            );
        }
    }
    assert!(!host.step(), "{what}: something ticked");
    let after = host.work();
    assert_eq!(
        after.layout_solves, before.layout_solves,
        "{what}: layout ran"
    );
    assert_eq!(after.active_ticks, before.active_ticks, "{what}: ticked");
}

#[test]
fn hovering_an_open_modal_costs_nothing() {
    let controller = ModalController::new();
    let modal = Md3Modal::new(
        FlexContainer::col().with_child(Md3Button::new("Background", ButtonVariant::Filled)),
        Md3Text::new("Dialog content without controls"),
        controller.clone(),
    )
    .with_size(300.0, 200.0);
    let mut host = Host::new(modal, None);
    controller.open();
    host.settle();
    host.app.pointer_moved(LogicalPoint::new(20.0, 580.0));
    host.settle();
    // Scrim corners and the dialog's own surface.
    assert_still(
        &mut host,
        &[(20.0, 580.0), (780.0, 20.0), (400.0, 300.0), (420.0, 320.0)],
        "modal",
    );
}

#[test]
fn hovering_the_scrim_of_an_open_modal_bottom_sheet_costs_nothing() {
    let controller = SheetController::new();
    let sheet = Md3BottomSheet::modal(
        FlexContainer::col().with_child(Md3Button::new("Background", ButtonVariant::Filled)),
        Md3Text::new("Sheet content without controls"),
        controller.clone(),
    );
    let mut host = Host::new(sheet, None);
    controller.show();
    host.settle();
    host.app.pointer_moved(LogicalPoint::new(20.0, 20.0));
    host.settle();
    assert_still(
        &mut host,
        &[(20.0, 20.0), (780.0, 60.0), (400.0, 30.0)],
        "sheet scrim",
    );
}

// ------------------------------------------------------------------ 2e

#[test]
fn leaving_a_button_group_gap_costs_no_frame() -> Result<(), String> {
    let group = Md3ButtonGroup::new(
        "Actions",
        vec![
            ButtonGroupItem::text("One"),
            ButtonGroupItem::text("Two"),
            ButtonGroupItem::text("Three"),
        ],
        ButtonGroupVariant::Standard,
    );
    let id = group.id;
    let mut root = FlexContainer::col();
    root.add_child(Md3Text::new("Button group"));
    root.add_child(group);
    let mut host = Host::new(root, None);
    let rect = host.app.widget_rect(id).ok_or("group not laid out")?;
    let y = rect.y + rect.height / 2.0;
    // Walk right from inside the first button: the second change is the
    // step from the first button into the gap after it.
    let mut x = rect.x + 2.0;
    host.app.pointer_moved(LogicalPoint::new(x, y));
    host.settle();
    let gap = loop {
        x += 0.5;
        assert!(x < rect.x + rect.width, "no gap between the buttons");
        if host.app.pointer_moved(LogicalPoint::new(x, y)) {
            break x;
        }
    };
    host.settle();
    // Parked in the gap with nothing lit; leaving the group changes nothing.
    assert!(!host.app.pointer_moved(LogicalPoint::new(gap + 0.2, y)));
    assert_still(
        &mut host,
        &[(gap, rect.y + rect.height + 80.0)],
        "leaving the gap",
    );
    Ok(())
}

#[test]
fn moving_from_the_scrim_into_a_modal_sheet_costs_nothing() {
    let controller = SheetController::new();
    let sheet = Md3BottomSheet::modal(
        FlexContainer::col().with_child(Md3Button::new("Background", ButtonVariant::Filled)),
        Md3Text::new("Sheet content without controls"),
        controller.clone(),
    );
    let mut host = Host::new(sheet, None);
    controller.show();
    host.settle();
    host.app.pointer_moved(LogicalPoint::new(20.0, 20.0));
    host.settle();
    assert_still(
        &mut host,
        &[(20.0, 20.0), (300.0, 560.0), (500.0, 580.0), (40.0, 30.0)],
        "sheet",
    );
}

// ------------------------------------------------------------------ Data and media widgets

/// Moves the pointer to the center of the widget, settles and checks that moving
/// again (and slightly sideways, within the same point) asks for no frame or
/// layout. Applies to data and media widgets once settled.
fn assert_centre_is_still(root: impl Widget + 'static, what: &str) -> Result<(), String> {
    let id = root.id();
    let mut host = Host::new(root, None);
    let rect = host.app.widget_rect(id).ok_or("widget not laid out")?;
    host.app.pointer_moved(center(rect));
    host.settle();
    // An image still being prepared on another thread is not at rest yet.
    #[cfg(feature = "image-png")]
    for _ in 0..5_000 {
        if iron_engine_ui::widgets::image_decodes_in_flight() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    host.settle();
    let c = center(rect);
    assert_still(&mut host, &[(c.x, c.y)], what);
    Ok(())
}

#[test]
fn hovering_a_settled_data_grid_costs_no_frame_twice() -> Result<(), String> {
    use iron_engine_ui::widgets::{CellValue, Column, ColumnWidth, Md3DataGrid, VecRowProvider};
    let data = (0..500)
        .map(|i| {
            vec![
                CellValue::Integer(i as i64),
                CellValue::Text(format!("Customer {i}")),
            ]
        })
        .collect();
    let grid = Md3DataGrid::new(
        vec![
            Column::new("id", "Code").with_width(ColumnWidth::Fixed(110.0)),
            Column::new("nome", "Name").with_width(ColumnWidth::Flex(1.0)),
        ],
        VecRowProvider::new(["id", "nome"], data),
    )
    .with_label("Customers")
    .with_height(400.0);
    assert_centre_is_still(grid, "data grid")
}

#[test]
fn hovering_a_settled_tree_costs_no_frame_twice() -> Result<(), String> {
    use iron_engine_ui::widgets::tree_view::{Md3TreeView, NodeId, TreeNode, VecTreeProvider};
    let nodes: Vec<TreeNode> = (0..10)
        .map(|r| {
            TreeNode::new(format!("Folder {r}")).with_children(
                (0..50)
                    .map(|f| TreeNode::new(format!("arquivo-{r}-{f}")))
                    .collect(),
            )
        })
        .collect();
    let expanded: Vec<NodeId> = (0..10 as NodeId).collect();
    let tree = Md3TreeView::new(VecTreeProvider::new(nodes))
        .with_expanded(expanded)
        .with_height(400.0);
    assert_centre_is_still(tree, "tree view")
}

#[test]
fn hovering_a_settled_virtual_list_costs_no_frame_twice() -> Result<(), String> {
    use iron_engine_ui::widgets::Md3VirtualList;
    let list = Md3VirtualList::from_labels(10_000, |i| format!("Item {i}")).with_height(400.0);
    assert_centre_is_still(list, "virtual list")
}

#[cfg(feature = "charts")]
#[test]
fn hovering_a_settled_chart_costs_no_frame_twice() -> Result<(), String> {
    use iron_engine_ui::charts::{Md3Chart, Series};
    let chart = Md3Chart::bar(
        vec!["Jan".into(), "Fev".into(), "Mar".into()],
        vec![Series::from_values("2025", &[10.0, 20.0, 15.0])],
    );
    assert_centre_is_still(chart, "chart")
}

#[cfg(feature = "image-png")]
#[test]
fn hovering_a_settled_image_costs_no_frame_twice() -> Result<(), String> {
    use iron_engine_ui::widgets::Md3Image;
    let pixels: Vec<u8> = (0..64 * 64)
        .flat_map(|i: u32| [i as u8, 9, (i / 64) as u8, 128])
        .collect();
    let image = Md3Image::new(ImageSource::rgba(64, 64, pixels)).with_size(64.0, 64.0);
    assert_centre_is_still(image, "image")
}
