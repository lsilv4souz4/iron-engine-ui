//! Central focus ring for the widgets that still used the layout box with a
//! 4dp radius. Each widget with `FocusRing::Shape` has its ring compared with the
//! primitive actually painted (same bounds and same per-corner radii); those that
//! draw their own ring (`FocusRing::Own`) must have no central ring.

use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::{
        interaction::{InteractionManager, WidgetHitBox},
        widget::RenderOutput,
    },
    js::events::{DomEvent, DomEventKind},
    layout::LayoutEngine,
    prelude::*,
    widgets::{
        BreadcrumbItem, FabMenuItem, Md3Breadcrumb, Md3CodeEditor, Md3ColorPicker, Md3FabMenu,
        Md3FloatingToolbar, Md3OtpField, Md3Select, Md3Snackbar, Md3TextArea, Md3Toolbar,
        SnackbarController, SnackbarMessage, ToolbarAction, ToolbarItem, ToolbarSlot,
    },
};
use md3_icons::Md3IconPaths;
use std::collections::HashMap;

const TAB: u32 = 9;
const ENTER: u32 = 13;
const RIGHT: u32 = 39;
const DOWN: u32 = 40;

#[derive(Default)]
struct Frame {
    engine: LayoutEngine,
    p: Vec<GpuPrimitiveInstance>,
    text: Vec<TextDrawCommand>,
    op: Vec<GpuPrimitiveInstance>,
    ot: Vec<TextDrawCommand>,
    hits: Vec<WidgetHitBox>,
    boxes: HashMap<WidgetId, LayoutRect>,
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

    /// Repaints after `keys` and returns the central ring primitives.
    fn ring(
        &mut self,
        root: &mut Box<dyn Widget>,
        m: &mut InteractionManager,
        keys: &[u32],
    ) -> Vec<GpuPrimitiveInstance> {
        for &k in keys {
            self.key(root, m, k);
        }
        self.draw(root);
        let mut ring = Vec::new();
        m.paint_focus_indicator(
            root.as_ref(),
            &self.hits,
            &self.boxes,
            &ThemeManager::default(),
            &mut ring,
        );
        ring
    }
}

/// Mounts `widget`, focuses it with Tab, presses `keys`, and checks that the
/// central ring is painted and that every ring primitive matches one primitive
/// the widget painted itself (same bounds and same per-corner radii).
fn assert_ring_follows_shape(name: &str, widget: Box<dyn Widget>, keys: &[u32]) {
    let id = widget.id();
    let mut col = FlexContainer::new(FlexDivStyle::col().with_width(CssValue::Dp(600.0)));
    col.children.push(widget);
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, TAB);
    assert_eq!(m.focused_widget, Some(id), "{name}: Tab focuses the widget");
    let ring = f.ring(&mut root, &mut m, keys);
    assert!(!ring.is_empty(), "{name}: a focus ring is painted");
    for r in &ring {
        let matched =
            f.p.iter()
                .any(|p| p.bounds == r.bounds && p.corner_radii == r.corner_radii);
        assert!(
            matched,
            "{name}: ring {:?} radii {:?} matches no painted shape: {:?}",
            r.bounds,
            r.corner_radii,
            f.p.iter()
                .map(|p| (p.bounds, p.corner_radii))
                .collect::<Vec<_>>()
        );
    }
}

/// For widgets that paint their own focused indicator: Tab (and `keys`) must
/// leave no central ring, so the layout-box ring cannot sit around the part.
fn assert_own_ring(name: &str, widget: Box<dyn Widget>, keys: &[u32]) {
    let id = widget.id();
    let mut col = FlexContainer::new(FlexDivStyle::col().with_width(CssValue::Dp(600.0)));
    col.children.push(widget);
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, TAB);
    assert_eq!(m.focused_widget, Some(id), "{name}: Tab focuses the widget");
    let ring = f.ring(&mut root, &mut m, keys);
    assert!(ring.is_empty(), "{name}: widget draws its own ring");
}

#[test]
fn select_ring_is_the_field_box() {
    assert_ring_follows_shape(
        "Md3Select",
        Box::new(Md3Select::new("Edition", ["2024", "2021"])),
        &[],
    );
}

#[test]
fn text_area_ring_follows_the_body_outline() {
    assert_ring_follows_shape(
        "Md3TextArea",
        Box::new(Md3TextArea::new("Notes").with_value("a\nb")),
        &[],
    );
}

#[test]
fn code_editor_ring_is_square_like_the_editor() {
    assert_ring_follows_shape(
        "Md3CodeEditor",
        Box::new(Md3CodeEditor::from_text("fn main() {\n    run();\n}")),
        &[],
    );
}

#[test]
fn color_picker_ring_follows_the_container() {
    assert_ring_follows_shape("Md3ColorPicker", Box::new(Md3ColorPicker::default()), &[]);
}

#[test]
fn fab_menu_ring_follows_the_fab_shape() {
    let fab = Md3FabMenu::new(
        "Create",
        Md3IconPaths::ADD,
        vec![
            FabMenuItem::new("Documento", Md3IconPaths::EDIT),
            FabMenuItem::new("Photo", Md3IconPaths::PERSON),
        ],
    );
    assert_ring_follows_shape("Md3FabMenu", Box::new(fab), &[]);
}

#[test]
fn fab_menu_item_paints_its_own_ring() {
    let fab = Md3FabMenu::new(
        "Create",
        Md3IconPaths::ADD,
        vec![
            FabMenuItem::new("Documento", Md3IconPaths::EDIT),
            FabMenuItem::new("Photo", Md3IconPaths::PERSON),
        ],
    );
    // Enter expands the menu; the arrow moves the focus onto the first item.
    assert_own_ring("Md3FabMenu item", Box::new(fab), &[ENTER, DOWN]);
}

#[test]
fn floating_toolbar_ring_follows_the_focused_action() {
    let bar = Md3FloatingToolbar::new(
        "Actions",
        vec![
            ToolbarAction::new("Edit", Md3IconPaths::EDIT),
            ToolbarAction::new("Favorite", Md3IconPaths::FAVORITE).toggleable(false),
        ],
    )
    .with_fab(Md3IconPaths::ADD, "New");
    // Tab focuses the first action; the arrow moves to the second one.
    assert_ring_follows_shape("Md3FloatingToolbar", Box::new(bar), &[RIGHT]);
}

#[test]
fn floating_toolbar_ring_follows_the_fab_slot() {
    let bar = Md3FloatingToolbar::new(
        "Actions",
        vec![ToolbarAction::new("Edit", Md3IconPaths::EDIT)],
    )
    .with_fab(Md3IconPaths::ADD, "New");
    assert_ring_follows_shape("Md3FloatingToolbar fab", Box::new(bar), &[RIGHT]);
}

#[test]
fn toolbar_paints_its_own_item_ring() {
    let bar = Md3Toolbar::new("Formatting").with_item(
        ToolbarSlot::Start,
        ToolbarItem::icon(Md3IconPaths::EDIT, "Edit"),
    );
    assert_own_ring("Md3Toolbar", Box::new(bar), &[]);
}

#[test]
fn breadcrumb_paints_its_own_crumb_ring() {
    let crumbs = Md3Breadcrumb::new(vec![
        BreadcrumbItem::new("Home"),
        BreadcrumbItem::new("Clientes"),
        BreadcrumbItem::new("Contrato"),
    ]);
    assert_own_ring("Md3Breadcrumb", Box::new(crumbs), &[RIGHT]);
}

#[test]
fn otp_field_paints_its_own_active_box() {
    assert_own_ring("Md3OtpField", Box::new(Md3OtpField::new(4)), &[RIGHT]);
}

#[test]
fn snackbar_ring_is_a_pill_on_the_action() {
    let controller = SnackbarController::new();
    controller.show(SnackbarMessage::new("File deleted").with_action("Undo"));
    let snack = Md3Snackbar::new(controller.clone());
    let mut col = FlexContainer::new(FlexDivStyle::col().with_width(CssValue::Dp(600.0)));
    col.children.push(Box::new(snack));
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, TAB);
    let ring = f.ring(&mut root, &mut m, &[]);
    assert_eq!(ring.len(), 1, "snackbar: one ring on the action");
    let r = ring[0];
    // The action is a pill: its radii are half its height on every corner.
    let h = r.bounds[3];
    assert!(r.bounds[2] > h, "snackbar: the action is wider than tall");
    assert_eq!(r.corner_radii, [h * 0.5; 4], "snackbar: pill radii");
}
