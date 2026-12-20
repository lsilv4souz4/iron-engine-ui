//! Panels that come in place or out of an element, and bars that make room.
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use iron_engine_ui::core::scroll_controller::ScrollState;
use iron_engine_ui::core::widget::{RenderOutput, TextDrawCommand};
use iron_engine_ui::layout::{LayoutEngine, LayoutRect};
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use md3_icons::Md3IconPaths;
use std::collections::HashMap;

const WINDOW: (f32, f32) = (400.0, 600.0);

#[derive(Default)]
struct Frame {
    scene: Vec<PaintCommand>,
    overlay: Vec<PaintCommand>,
    text: Vec<TextDrawCommand>,
    boxes: HashMap<WidgetId, LayoutRect>,
}

fn draw(root: &mut Box<dyn Widget>) -> Frame {
    draw_with(root, false)
}

fn draw_with(root: &mut Box<dyn Widget>, reduced_motion: bool) -> Frame {
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(reduced_motion);
    let mut frame = Frame::default();
    let (mut p, mut op, mut ot, mut h) = Default::default();
    let mut out = RenderOutput::new(
        &mut p,
        &mut frame.text,
        &mut op,
        &mut ot,
        &mut h,
        &mut frame.boxes,
    );
    out.scene = Some(&mut frame.scene);
    out.overlay_scene = Some(&mut frame.overlay);
    render_widget_tree(
        root,
        &mut LayoutEngine::new(),
        &CssContext::new(WINDOW.0, WINDOW.1),
        &theme,
        WINDOW.0,
        WINDOW.1,
        &mut out,
    );
    frame
}

/// The panel of the overlay: where it is now and how opaque.
fn pose(frame: &Frame) -> Option<(Affine2, f32)> {
    fn last(commands: &[PaintCommand]) -> Option<(Affine2, f32)> {
        commands.iter().rev().find_map(|command| match command {
            PaintCommand::Transform {
                matrix, opacity, ..
            } => Some((*matrix, *opacity)),
            PaintCommand::Effects { commands, .. } => last(commands),
            _ => None,
        })
    }
    last(&frame.overlay)
}

fn settle(root: &mut Box<dyn Widget>) {
    for _ in 0..600 {
        draw(root);
        if !root.tick(1.0 / 60.0) {
            return;
        }
    }
    panic!("it never rests");
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

#[test]
fn a_dialog_comes_out_of_the_button_and_goes_back() {
    let (controller, button) = (ModalController::new(), SharedElement::new());
    let source = Md3Animated::new(
        MotionProps::new(),
        Md3Button::new("Details", ButtonVariant::Filled),
    )
    .with_shared_element(&button);
    let page = FlexContainer::new(
        FlexDivStyle::col().with_align_items(iron_engine_ui::layout::AlignItems::FlexStart),
    )
    .with_child(source);
    let modal = Md3Modal::new(page, Md3Text::new("All about it"), controller.clone())
        .with_entrance(PanelEntrance::From(button.clone()));
    let mut root: Box<dyn Widget> = Box::new(modal);
    settle(&mut root);
    assert!(draw(&mut root).overlay.is_empty());
    let place = button.place().expect("the button is on the screen");

    controller.open();
    root.tick(1.0 / 60.0);
    let (start, first) = pose(&draw(&mut root)).expect("on its way");
    assert!(first > 0.0 && first < 1.0);
    let middle = Affine2::point(start, 200.0, 300.0);
    assert!(middle[1] < 200.0, "near the button, at the top: {middle:?}");
    assert!(start.max_scale() < 0.7, "small: {start:?}");
    let mut last = start.max_scale();
    while last < 1.0 {
        root.tick(1.0 / 60.0);
        let (matrix, _) = pose(&draw(&mut root)).expect("on its way");
        assert!(matrix.max_scale() >= last - 1e-3, "it only grows");
        last = matrix.max_scale();
    }
    settle(&mut root);
    assert_eq!(pose(&draw(&mut root)), Some((Affine2::IDENTITY, 1.0)));

    controller.close();
    for _ in 0..4 {
        root.tick(1.0 / 60.0);
    }
    let (back, _) = pose(&draw(&mut root)).expect("on its way back");
    assert!(back.max_scale() < 1.0);
    settle(&mut root);
    assert!(draw(&mut root).overlay.is_empty());
    assert_eq!(button.place(), Some(place));
}

#[test]
fn a_sheet_in_place_has_its_height_from_the_start() {
    let controller = SheetController::new();
    let mut content = FlexDivStyle::col().with_height(CssValue::Dp(200.0));
    content.flex_shrink = 0.0;
    let content = FlexContainer::new(content).with_child(Md3Text::new("Content"));
    let sheet = Md3BottomSheet::modal(FlexContainer::col(), content, controller.clone())
        .with_entrance(PanelEntrance::InPlace);
    let mut root: Box<dyn Widget> = Box::new(sheet);
    settle(&mut root);
    controller.show();
    root.tick(1.0 / 60.0);
    // Top of the panel, the second thing painted after the scrim.
    let top = |frame: &Frame| {
        frame.overlay.iter().find_map(|command| match command {
            PaintCommand::Transform { commands, .. } => commands.iter().find_map(|c| match c {
                PaintCommand::Paint { primitives, .. } => primitives
                    .iter()
                    .filter(|p| p.bounds[3] < WINDOW.1)
                    .map(|p| p.bounds[1])
                    .reduce(f32::min),
                _ => None,
            }),
            _ => None,
        })
    };
    let frame = draw(&mut root);
    let (matrix, opacity) = pose(&frame).expect("on its way");
    assert!(opacity < 1.0 && matrix != Affine2::IDENTITY);
    let first = top(&frame).expect("the panel");
    settle(&mut root);
    let frame = draw(&mut root);
    assert_eq!(pose(&frame), Some((Affine2::IDENTITY, 1.0)));
    let end = top(&frame).expect("the panel");
    assert!(close(first, end), "it did not slide: {first} {end}");

    controller.hide();
    for _ in 0..4 {
        root.tick(1.0 / 60.0);
    }
    let frame = draw(&mut root);
    assert!(close(top(&frame).expect("still there"), end));
    assert!(pose(&frame).expect("fading").1 < 1.0);
    settle(&mut root);
    assert!(draw(&mut root).overlay.is_empty());
}

#[test]
fn reduced_motion_only_fades() {
    let controller = ModalController::new();
    let modal = Md3Modal::new(
        FlexContainer::col(),
        Md3Text::new("Text"),
        controller.clone(),
    )
    .with_entrance(PanelEntrance::InPlace);
    let sheets = SheetController::new();
    let sheet = Md3SideSheet::modal(FlexContainer::col(), Md3Text::new("Side"), sheets.clone())
        .with_entrance(PanelEntrance::InPlace);
    let roots: [Box<dyn Widget>; 2] = [Box::new(modal), Box::new(sheet)];
    for mut root in roots {
        draw_with(&mut root, true);
        controller.open();
        sheets.show();
        root.tick(0.016);
        root.tick(0.016);
        let (matrix, opacity) = pose(&draw_with(&mut root, true)).expect("fading");
        assert_eq!(matrix, Affine2::IDENTITY);
        assert!(opacity > 0.0 && opacity < 1.0, "{opacity}");
        controller.close();
        sheets.hide();
    }
}

fn scrolled(height: f32) -> ScrollState {
    let state = ScrollState::new();
    state.store_extents((400.0, 500.0), (400.0, height));
    state
}

#[test]
fn a_navigation_bar_shrinks_to_the_touch_target_and_returns() {
    let scroll = scrolled(3000.0);
    let bar = Md3NavigationBar::new(
        "Main",
        vec![
            NavDestination::new("Home", Md3IconPaths::HOME),
            NavDestination::new("Search", Md3IconPaths::SEARCH),
        ],
    )
    .with_minimize_on_scroll(&scroll);
    let id = bar.id;
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::new(FlexDivStyle::col().with_width(CssValue::Dp(WINDOW.0))).with_child(bar),
    );
    settle(&mut root);
    let height = |root: &mut Box<dyn Widget>| draw(root).boxes[&id].height;
    // Labels on the screen, the opaque ones.
    let labels = |root: &mut Box<dyn Widget>| {
        let text = draw(root).text;
        text.iter().filter(|t| t.text == "Home").count()
    };
    let full = height(&mut root);
    assert_eq!((full, labels(&mut root)), (64.0, 1));

    scroll.store(0.0, 200.0);
    root.tick(1.0 / 60.0);
    root.tick(1.0 / 60.0);
    let between = height(&mut root);
    assert!(between < full && between > 48.0, "{between}");
    settle(&mut root);
    assert_eq!((height(&mut root), labels(&mut root)), (48.0, 0));

    scroll.store(0.0, 150.0);
    settle(&mut root);
    assert_eq!((height(&mut root), labels(&mut root)), (full, 1));
    scroll.store(0.0, 400.0);
    settle(&mut root);
    scroll.store(0.0, 0.0);
    settle(&mut root);
    assert_eq!(height(&mut root), full, "at the top");
}

#[test]
fn a_floating_toolbar_leaves_its_button() {
    let scroll = scrolled(3000.0);
    let toolbar = Md3FloatingToolbar::new(
        "Tools",
        vec![ToolbarAction::new("Edit", Md3IconPaths::EDIT)],
    )
    .with_minimize_on_scroll(&scroll);
    let id = toolbar.id;
    let mut root: Box<dyn Widget> = Box::new(
        FlexContainer::new(
            FlexDivStyle::col().with_align_items(iron_engine_ui::layout::AlignItems::FlexStart),
        )
        .with_child(toolbar),
    );
    settle(&mut root);
    let full = draw(&mut root).boxes[&id].width;
    scroll.store(0.0, 100.0);
    settle(&mut root);
    let small = draw(&mut root).boxes[&id].width;
    assert!(small < full, "{small} {full}");
    scroll.store(0.0, 0.0);
    settle(&mut root);
    assert_eq!(draw(&mut root).boxes[&id].width, full);
}
