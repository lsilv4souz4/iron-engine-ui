//! Central focus ring for the widgets that still used the layout box with a
//! 4dp radius. Each widget with `FocusRing::Shape` has its ring compared with the
//! primitive actually painted (same bounds and same per-corner radii); those that
//! draw their own ring (`FocusRing::Own`) must have no central ring.

use iron_engine_ui::prelude::gpu::GpuPrimitiveInstance;
use iron_engine_ui::{
    core::interaction::{InteractionManager, WidgetHitBox},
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

use super::focus_ring_frame::Frame;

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
    // A ring is the painted shape itself, or the shape grown by the focus gap
    // and the stroke width with concentric corners (FocusRing::outside).
    let out = iron_engine_ui::core::widget::FOCUS_GAP_DP
        + ThemeManager::default().focus_indicator().width;
    for r in &ring {
        let matched = f.p.iter().any(|p| {
            let grown = [
                p.bounds[0] - out,
                p.bounds[1] - out,
                p.bounds[2] + 2.0 * out,
                p.bounds[3] + 2.0 * out,
            ];
            (p.bounds == r.bounds && p.corner_radii == r.corner_radii)
                || (r.bounds == grown && r.corner_radii == p.corner_radii.map(|c| c + out))
        });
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

/// IMM-V5: with focus on the dialog itself (`InitialFocus::Dialog`) and a key
/// pressed, the ring goes around the dialog card (its painted rectangle and
/// the `Dialog` slot's corners), never around the window the scrim covers.
#[test]
fn modal_focused_on_the_dialog_rings_the_card_not_the_window() {
    use iron_engine_ui::widgets::InitialFocus;

    const SPACE: u32 = 32;
    let controller = ModalController::new();
    let modal = Md3Modal::new(
        Md3Text::new("fundo"),
        Md3Button::new("Ok", ButtonVariant::Text),
        controller.clone(),
    )
    .with_initial_focus(InitialFocus::Dialog)
    .with_animated_reveal(false);
    let modal_id = modal.id();
    let mut root: Box<dyn Widget> = Box::new(modal);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    controller.open();
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    assert_eq!(m.focused_widget, Some(modal_id), "focus on the dialog");
    let ring = f.ring(&mut root, &mut m, &[SPACE]);
    assert_eq!(m.focused_widget, Some(modal_id), "Space keeps the focus");
    assert!(!ring.is_empty(), "the focused dialog shows a ring");
    let window = [0.0, 0.0, 800.0, 600.0];
    let card = ring[0];
    assert_ne!(card.bounds, window, "the ring is not the window");
    assert!(
        card.bounds[2] < 800.0 && card.bounds[3] < 600.0,
        "the ring is inside the window: {:?}",
        card.bounds
    );
    let theme = ThemeManager::default();
    let radii = theme
        .slot(
            iron_engine_ui::design::app_style::StyleSlot::Dialog,
            card.bounds[3],
        )
        .radii
        .to_array();
    for r in &ring {
        assert_eq!(r.bounds, card.bounds, "one ring shape");
        assert_eq!(r.corner_radii, radii, "the Dialog slot's corners");
    }
    let painted =
        f.op.iter()
            .any(|p| p.bounds == card.bounds && p.corner_radii == card.corner_radii);
    assert!(
        painted,
        "ring {:?} radii {:?} matches the painted card: {:?}",
        card.bounds,
        card.corner_radii,
        f.op.iter()
            .map(|p| (p.bounds, p.corner_radii))
            .collect::<Vec<_>>()
    );
}

/// A full-screen view fills the window: focused itself, it shows no central
/// ring (it would outline the app window, IMM-V5).
#[test]
fn fullscreen_view_focused_shows_no_window_ring() {
    let controller = FullscreenController::new();
    let view = FullscreenView::new(Md3Text::new("foto"), controller.clone())
        .with_window_fullscreen(false)
        .with_animated_reveal(false);
    let id = view.id();
    let mut root: Box<dyn Widget> = Box::new(view);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    controller.enter();
    f.draw(&mut root);
    m.reconcile_keyboard_focus(&mut root, &f.hits, &f.boxes);
    if m.focused_widget != Some(id) {
        m.set_keyboard_focus(Some(id), &mut root, &f.boxes);
    }
    assert_eq!(m.focused_widget, Some(id), "focus on the view");
    m.set_focus_visible(true);
    let ring = f.ring(&mut root, &mut m, &[]);
    assert!(ring.is_empty(), "no ring around the window: {ring:?}");
}

/// Modal overlay that keeps the default `focus_ring` (its layout box).
#[derive(Debug)]
struct WindowOverlayProbe {
    id: WidgetId,
    modal: bool,
}

impl Widget for WindowOverlayProbe {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn layout(&mut self, e: &mut LayoutEngine, c: &CssContext) -> iron_engine_ui::layout::NodeId {
        e.create_flex_node(&FlexDivStyle::default(), c)
            .unwrap_or_else(|_| e.fallback_leaf_node())
    }
    fn render(
        &self,
        _: LayoutRect,
        _: LayoutRect,
        _: &ThemeManager,
        _: &mut Vec<GpuPrimitiveInstance>,
    ) {
    }
    fn is_focusable(&self) -> bool {
        true
    }
    fn overlay_is_modal(&self) -> bool {
        self.modal
    }
}

/// The default is safe for the whole class (IMM-V5): a modal overlay whose
/// ring would cover its whole hit clip (the window) gets no central ring,
/// while the same box on a widget that is not a modal overlay keeps its ring.
#[test]
fn modal_overlay_with_the_default_ring_never_outlines_the_window() {
    let window = LayoutRect::new(0.0, 0.0, 800.0, 600.0);
    for modal in [true, false] {
        let id = WidgetId::next();
        let root: Box<dyn Widget> = Box::new(WindowOverlayProbe { id, modal });
        let hits = vec![WidgetHitBox {
            geometry: None,
            id,
            rect: window,
            clip: window,
            z_layer: u32::MAX / 2,
            is_focusable: true,
        }];
        let boxes = HashMap::from([(id, window)]);
        let mut m = InteractionManager::new();
        m.focused_widget = Some(id);
        m.set_focus_visible(true);
        let mut ring = Vec::new();
        m.paint_focus_indicator(
            root.as_ref(),
            &hits,
            &boxes,
            &ThemeManager::default(),
            &mut ring,
        );
        assert_eq!(ring.is_empty(), modal, "modal overlay {modal}: {ring:?}");
    }
}

/// A container that clips its children and hugs a filled button (a bar
/// slot, a row in a fading or sliding transition) has the button's own box
/// as its clip. The ring drawn outside the shape must stay whole: cut at the
/// box it kept only the rounded corners.
#[test]
fn a_ring_outside_the_shape_is_not_cut_by_a_parent_that_hugs_the_widget() {
    let button = Md3Button::new("Export", ButtonVariant::Filled);
    let id = button.id();
    let mut row = FlexContainer::row();
    row.style.overflow = iron_engine_ui::layout::Overflow::Hidden;
    row.children.push(Box::new(button));
    let mut col = FlexContainer::new(FlexDivStyle::col().with_width(CssValue::Dp(600.0)));
    col.style.align_items = Some(iron_engine_ui::layout::AlignItems::FlexStart);
    col.style = col.style.with_padding(24.0, 24.0, 24.0, 24.0);
    col.children.push(Box::new(row));
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, TAB);
    assert_eq!(m.focused_widget, Some(id));
    let ring = f.ring(&mut root, &mut m, &[]);
    assert!(!ring.is_empty(), "a focus ring is painted");
    let hit = f.hits.iter().find(|h| h.id == id).map(|h| (h.rect, h.clip));
    let (rect, clip) = hit.unwrap_or_default();
    assert_eq!(clip, rect, "the setup clips the button at its own box");
    let bounds = ring[0].bounds;
    assert!(
        bounds[2] > rect.width && bounds[3] > rect.height,
        "the ring is drawn outside the filled shape: {bounds:?} vs {rect:?}"
    );
    // One region, holding the whole ring.
    assert_eq!(ring.len(), 1, "{ring:?}");
    let c = ring[0].clip_bounds;
    assert!(
        c[0] <= bounds[0]
            && c[1] <= bounds[1]
            && c[0] + c[2] >= bounds[0] + bounds[2]
            && c[1] + c[3] >= bounds[1] + bounds[3],
        "the ring is whole: clip {c:?}, ring {bounds:?}"
    );
}

/// A clip that cuts into the widget (a row scrolled half out of its list)
/// still cuts the ring there.
#[test]
fn a_clip_that_cuts_into_the_widget_still_cuts_the_ring() {
    let button = Md3Button::new("Export", ButtonVariant::Filled);
    let id = button.id();
    let mut row = FlexContainer::new(FlexDivStyle::row().with_height(CssValue::Dp(20.0)));
    row.style.overflow = iron_engine_ui::layout::Overflow::Hidden;
    row.style.align_items = Some(iron_engine_ui::layout::AlignItems::FlexStart);
    row.children.push(Box::new(button));
    let mut col = FlexContainer::new(FlexDivStyle::col().with_width(CssValue::Dp(600.0)));
    col.style.align_items = Some(iron_engine_ui::layout::AlignItems::FlexStart);
    col.style = col.style.with_padding(24.0, 24.0, 24.0, 24.0);
    col.children.push(Box::new(row));
    let mut root: Box<dyn Widget> = Box::new(col);
    let mut f = Frame::default();
    let mut m = InteractionManager::new();
    f.draw(&mut root);
    f.key(&mut root, &mut m, TAB);
    assert_eq!(m.focused_widget, Some(id));
    let ring = f.ring(&mut root, &mut m, &[]);
    let (rect, clip) = f
        .hits
        .iter()
        .find(|h| h.id == id)
        .map(|h| (h.rect, h.clip))
        .unwrap_or_default();
    assert!(
        clip.height < rect.height,
        "the row cuts the button: {clip:?} {rect:?}"
    );
    for r in &ring {
        let c = r.clip_bounds;
        assert!(
            c[1] + c[3] <= clip.y + clip.height + 0.01,
            "the ring stops at the cut: {c:?} vs {clip:?}"
        );
    }
}
