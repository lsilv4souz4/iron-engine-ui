//! Central focus ring for widgets whose focus lands on a part published as a
//! virtual node (split pane handle, adaptive scaffold target). Keyboard focus
//! stays on the owner widget (`active_descendant` points at the part), so the
//! ring is requested from the owner and must match the painted part, or not
//! exist when the owner draws its own ring.

use iron_engine_ui::layout::engine::LayoutBoxes;
use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        interaction::{HitGeometry, InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
    widgets::{Md3SplitPane, SplitPaneAxis},
};
use md3_icons::Md3IconPaths;

const TAB: u32 = 9;
const RIGHT: u32 = 39;

#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: LayoutBoxes,
}

impl Frame {
    fn draw(&mut self, root: &mut Box<dyn Widget>) {
        self.p.clear();
        self.text.clear();
        self.op.clear();
        self.ot.clear();
        self.hits.clear();
        self.boxes.clear();
        render_widget_tree(
            root,
            &mut self.engine,
            &CssContext::new(800.0, 600.0),
            &ThemeManager::default(),
            800.0,
            600.0,
            &mut RenderOutput::new(
                &mut self.p,
                &mut self.text,
                &mut self.op,
                &mut self.ot,
                &mut self.hits,
                &mut self.boxes,
            ),
        );
    }

    fn key(&self, root: &mut Box<dyn Widget>, m: &mut InteractionManager, key_code: u32) {
        m.dispatch_keyboard_event(
            &DomEvent::new(DomEventKind::KeyDown {
                key_code,
                ctrl: false,
                shift: false,
                alt: false,
            }),
            root,
            &self.hits,
            &self.boxes,
        );
    }
}

struct Mounted {
    root: Box<dyn Widget>,
    f: Frame,
    m: InteractionManager,
    ring: Vec<GpuPrimitiveInstance>,
}

/// Mounts `widget` in a 600x300 column, focuses it with Tab, presses `keys`,
/// repaints and collects the central ring.
fn mount(widget: Box<dyn Widget>, keys: &[u32]) -> Mounted {
    let id = widget.id();
    let mut col = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Dp(600.0))
            .with_height(CssValue::Dp(300.0)),
    );
    col.children.push(widget);
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, TAB);
    assert_eq!(m.focused_widget, Some(id), "Tab focuses the widget");
    for &k in keys {
        f.key(&mut root, &mut m, k);
    }
    f.draw(&mut root);
    let mut ring = Vec::new();
    m.paint_focus_indicator(
        root.as_ref(),
        &f.hits,
        &f.boxes,
        &ThemeManager::default(),
        &mut ring,
    );
    Mounted { root, f, m, ring }
}

fn empty_pane() -> Box<dyn Widget> {
    Box::new(FlexContainer::new(
        FlexDivStyle::col().with_height(CssValue::Dp(100.0)),
    ))
}

fn split() -> Box<dyn Widget> {
    Box::new(Md3SplitPane::new(
        "Painéis",
        SplitPaneAxis::Horizontal,
        vec![empty_pane(), empty_pane(), empty_pane()],
    ))
}

#[test]
#[cfg_attr(
    target_arch = "wasm32",
    ignore = "needs fresh thread-local state; wasm32 runs every test on one thread (passes alone)"
)]
fn split_pane_handle_has_no_central_ring_only_its_own() {
    let x = mount(split(), &[RIGHT]);
    assert!(x.ring.is_empty(), "no central ring around the handle band");
    assert!(
        x.f.p.iter().any(|p| {
            let [_, _, w, h] = p.bounds;
            p.border_color[3] > 0.0 && p.corner_radii == [w.min(h) * 0.5; 4]
        }),
        "the active handle paints its own pill ring"
    );
}

#[test]
fn transformed_split_pane_handle_gets_no_layout_box_ring() {
    let mut x = mount(split(), &[]);
    for h in x.f.hits.iter_mut() {
        h.geometry = Some(HitGeometry {
            matrix: Affine2::translation(5.0, 5.0).into(),
            clips: vec![],
        });
    }
    let mut scene = Vec::new();
    x.m.paint_transformed_focus_indicator(
        x.root.as_ref(),
        &x.f.hits,
        &ThemeManager::default(),
        &mut scene,
    );
    assert!(scene.is_empty(), "no 4dp ring around the grab band");
}

#[test]
fn adaptive_scaffold_ring_follows_the_selected_pill() {
    let scaffold = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("A", Md3IconPaths::HOME, true),
        NavigationItem::new("B", Md3IconPaths::HOME, false),
        NavigationItem::new("C", Md3IconPaths::HOME, false),
    ])
    .with_animated_navigation(false);
    let x = mount(Box::new(scaffold), &[RIGHT]);
    assert_eq!(x.ring.len(), 1, "one ring");
    let r = x.ring[0];
    assert_eq!(r.corner_radii, [16.0; 4], "pill radii");
    assert!(
        r.bounds[2] < 600.0 && r.bounds[3] < 300.0,
        "ring is the destination, not the scaffold box"
    );
    assert!(
        x.f.p
            .iter()
            .any(|p| p.bounds == r.bounds && p.corner_radii == r.corner_radii),
        "ring {:?} matches the painted pill",
        r.bounds
    );
}
