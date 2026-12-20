//! `Md3GlassGroup`: the pieces follow their items, bud and are absorbed, and
//! the group stays one material.
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use iron_engine_ui::core::widget::RenderOutput;
use iron_engine_ui::layout::LayoutEngine;
use iron_engine_ui::prelude::*;
use iron_engine_ui::render::PaintCommand;
use std::collections::HashMap;

/// A leaf of a fixed size.
fn leaf(width: f32) -> FlexContainer {
    let mut style = FlexDivStyle::row()
        .with_width(CssValue::Dp(width))
        .with_height(CssValue::Dp(40.0));
    style.flex_shrink = 0.0;
    FlexContainer::new(style)
}

fn group(widths: &[f32]) -> Md3GlassGroup {
    widths
        .iter()
        .fold(Md3GlassGroup::new(GlassVariant::Regular), |g, w| {
            g.with_item(leaf(*w))
        })
}

/// Lays the tree out, hands the boxes over, and returns what it paints.
fn draw(root: &mut Box<dyn Widget>) -> Vec<PaintCommand> {
    draw_with(root, &ThemeManager::default())
}

fn draw_with(root: &mut Box<dyn Widget>, theme: &ThemeManager) -> Vec<PaintCommand> {
    let mut boxes = HashMap::new();
    let mut scene = Vec::new();
    for pass in 0..2 {
        scene.clear();
        boxes.clear();
        let (mut p, mut t, mut op, mut ot, mut h) = Default::default();
        let mut overlay = Vec::new();
        let mut out = RenderOutput::new(&mut p, &mut t, &mut op, &mut ot, &mut h, &mut boxes);
        out.scene = Some(&mut scene);
        out.overlay_scene = Some(&mut overlay);
        render_widget_tree(
            root,
            &mut LayoutEngine::new(),
            &CssContext::new(600.0, 400.0),
            theme,
            600.0,
            400.0,
            &mut out,
        );
        if pass == 0 {
            root.update_layout_boxes(&boxes);
        }
    }
    scene
}

/// Rectangles of the pieces of the only material.
fn pieces(scene: &[PaintCommand]) -> Vec<LayoutRect> {
    fn find(scene: &[PaintCommand], out: &mut Vec<Vec<LayoutRect>>) {
        for command in scene {
            match command {
                PaintCommand::Material { union, .. } => out.push(
                    union
                        .iter()
                        .flat_map(|u| u.shapes().iter().map(|s| s.rect))
                        .collect(),
                ),
                PaintCommand::Transform { commands, .. } => find(commands, out),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    find(scene, &mut found);
    assert_eq!(found.len(), 1, "one material for the whole group");
    found.remove(0)
}

fn edit(root: &mut Box<dyn Widget>, change: impl FnOnce(&mut Md3GlassGroup)) {
    change(
        root.as_any_mut()
            .downcast_mut::<Md3GlassGroup>()
            .expect("group"),
    );
}

/// Ticks until it rests; the number of frames it took.
fn settle(root: &mut Box<dyn Widget>) -> usize {
    (0..240)
        .position(|_| !root.tick(1.0 / 60.0))
        .expect("the group rests")
}

#[test]
fn each_item_has_its_piece_in_place_from_the_first_frame() {
    let mut root: Box<dyn Widget> = Box::new(group(&[40.0, 100.0]));
    let drawn = pieces(&draw(&mut root));
    let [a, b] = drawn[..] else {
        panic!("{drawn:?}")
    };
    assert_eq!((a.width, b.width), (40.0, 100.0));
    assert_eq!(b.x - (a.x + a.width), 8.0);
    assert_eq!(settle(&mut root), 0, "nothing to animate at rest");
}

#[test]
fn a_new_item_buds_off_its_neighbor_and_a_removed_one_goes_back() {
    let mut root: Box<dyn Widget> = Box::new(group(&[40.0]));
    let first = pieces(&draw(&mut root))[0];
    settle(&mut root);

    edit(&mut root, |g| g.add_item(leaf(40.0)));
    let drawn = pieces(&draw(&mut root));
    assert_eq!(drawn.len(), 2);
    let inside = |r: &LayoutRect| r.x >= first.x && r.x + r.width <= first.x + first.width;
    assert!(inside(&drawn[1]), "starts inside the neighbor: {drawn:?}");
    assert!(settle(&mut root) > 3, "and travels");
    let arrived = pieces(&draw(&mut root))[1];
    assert!((arrived.x - (first.x + 48.0)).abs() < 0.5, "{arrived:?}");
    assert!((arrived.width - 40.0).abs() < 0.5);

    edit(&mut root, |g| g.truncate_items(1));
    assert_eq!(pieces(&draw(&mut root)).len(), 2, "still leaving");
    settle(&mut root);
    assert_eq!(pieces(&draw(&mut root)).len(), 1, "absorbed");
}

#[test]
fn reduced_motion_places_the_pieces_at_once() {
    let mut root: Box<dyn Widget> = Box::new(group(&[40.0]));
    let mut theme = ThemeManager::default();
    theme.set_reduced_motion(true);
    draw_with(&mut root, &theme);
    edit(&mut root, |g| g.add_item(leaf(40.0)));
    let drawn = pieces(&draw_with(&mut root, &theme));
    assert_eq!(drawn[1].x - drawn[0].x, 48.0);
    assert_eq!(settle(&mut root), 0);
    edit(&mut root, |g| g.truncate_items(1));
    assert_eq!(pieces(&draw_with(&mut root, &theme)).len(), 1);
}

#[test]
fn the_edge_bands_come_after_the_content_and_before_the_scrollbar() {
    let mut lines = FlexContainer::col();
    for _ in 0..40 {
        lines.add_child(Md3Text::new("Line"));
    }
    let view = Md3ScrollView::new(lines).with_edge_effect(ScrollEdgeEffect::soft(40.0));
    let mut root: Box<dyn Widget> = Box::new(view);
    let scene = draw(&mut root);
    assert!(root.requires_ordered_paint());
    let at = |test: fn(&PaintCommand) -> bool| scene.iter().rposition(test);
    let band = at(|c| matches!(c, PaintCommand::Material { .. })).expect("the end has a band");
    let text =
        at(|c| matches!(c, PaintCommand::Paint { text, .. } if !text.is_empty())).expect("text");
    let bar = at(|c| matches!(c, PaintCommand::Paint { primitives, .. } if !primitives.is_empty()))
        .expect("scrollbar");
    assert!(text < band && band < bar, "{text} < {band} < {bar}");
}

#[test]
fn the_theme_gives_every_scrolling_area_its_edges() {
    let bands = |view: Md3ScrollView, depth: f32| -> Vec<f32> {
        let mut theme = ThemeManager::default();
        theme.set_scroll_edges(depth);
        let mut root: Box<dyn Widget> = Box::new(view);
        draw_with(&mut root, &theme)
            .iter()
            .filter_map(|c| match c {
                PaintCommand::Material { rect, .. } => Some(rect.height),
                _ => None,
            })
            .collect()
    };
    let view = || {
        let mut lines = FlexContainer::col();
        for i in 0..30 {
            lines.add_child(Md3Text::new(format!("Line {i}")));
        }
        Md3ScrollView::new(lines)
    };
    assert!(bands(view(), 0.0).is_empty(), "off by default");
    // At the start of the content only the end has something hidden.
    assert_eq!(bands(view(), 24.0), [24.0]);
    // A view with its own effect keeps it.
    let own = view().with_edge_effect(ScrollEdgeEffect::soft(16.0));
    assert_eq!(bands(own, 24.0), [16.0]);
}
