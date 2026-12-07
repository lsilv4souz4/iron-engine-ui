#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Snackbar, toast and floating toolbar take their corners from the theme's
//! corner scale and from their slot.

use iron_components::widgets::{
    Md3FloatingToolbar, Md3Snackbar, Md3ToastHost, Notification, NotificationController,
    NotificationDuration, SnackbarController, SnackbarMessage, ToolbarAction,
};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use iron_engine_core::testing::{frame, paint_all, render};
use md3_design::{CornerRole, SlotPatch, StyleSlot};

fn has_radii(prims: &[GpuPrimitiveInstance], radii: [f32; 4]) -> bool {
    prims.iter().any(|p| p.corner_radii == radii)
}

fn snackbar() -> Box<dyn Widget> {
    let controller = SnackbarController::new();
    controller.show(SnackbarMessage::new("Saved").with_action("Undo"));
    Box::new(Md3Snackbar::new(controller))
}

fn toast() -> Box<dyn Widget> {
    let controller = NotificationController::new();
    controller.show(Notification::new("Saved").with_duration(NotificationDuration::Indefinite));
    Box::new(Md3ToastHost::new(
        controller,
        iron_components::widgets::text::Md3Text::new("Page"),
    ))
}

fn toolbar() -> Box<dyn Widget> {
    Box::new(Md3FloatingToolbar::new(
        "Actions",
        vec![ToolbarAction::new("Edit", md3_icons::Md3IconPaths::EDIT)],
    ))
}

#[test]
fn snackbar_follows_the_corner_scale() {
    let base = ThemeManager::default();
    assert!(has_radii(&frame(snackbar(), &base), [4.0; 4]));
    let mut themed = ThemeManager::default();
    themed.set_corner(CornerRole::ExtraSmall, 10.0);
    let prims = frame(snackbar(), &themed);
    assert!(has_radii(&prims, [10.0; 4]));
    assert!(!has_radii(&prims, [4.0; 4]));
}

#[test]
fn toast_follows_the_corner_scale() {
    let base = ThemeManager::default();
    assert!(has_radii(&frame(toast(), &base), [12.0; 4]));
    let mut themed = ThemeManager::default();
    themed.set_corner(CornerRole::Medium, 7.0);
    let prims = frame(toast(), &themed);
    assert!(has_radii(&prims, [7.0; 4]));
    assert!(!has_radii(&prims, [12.0; 4]));
}

#[test]
fn floating_toolbar_follows_its_slot_corner() {
    let base = ThemeManager::default();
    let default_prims = frame(toolbar(), &base);
    assert!(!has_radii(&default_prims, [12.0; 4]), "a pill by default");
    let mut themed = ThemeManager::default();
    themed.set_slot_style(
        StyleSlot::FloatingToolbar,
        SlotPatch::default().with_corner(CornerRole::Medium),
    );
    assert!(has_radii(&frame(toolbar(), &themed), [12.0; 4]));
    let mut scaled = ThemeManager::default();
    scaled.set_slot_style(
        StyleSlot::FloatingToolbar,
        SlotPatch::default().with_corner(CornerRole::Medium),
    );
    scaled.set_corner(CornerRole::Medium, 5.0);
    assert!(has_radii(&frame(toolbar(), &scaled), [5.0; 4]));
}

fn patched(slot: StyleSlot) -> ThemeManager {
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        slot,
        SlotPatch::default().with_surface(
            md3_design::SurfacePatch::default()
                .with_fill(md3_design::FillRole::Primary)
                .with_border(md3_design::BorderRole::Tertiary, 3.0),
        ),
    );
    theme
}

fn fill_and_border(prims: &[GpuPrimitiveInstance], theme: &ThemeManager) -> (bool, bool) {
    let fill = theme.scheme().primary.to_linear_f32_rgba();
    let border = theme.scheme().tertiary.to_linear_f32_rgba();
    (
        prims.iter().any(|p| p.bg_color[..3] == fill[..3]),
        prims
            .iter()
            .any(|p| p.border_color[..3] == border[..3] && p.border_width() == 3.0),
    )
}

#[test]
fn snackbar_and_toast_fill_and_border_follow_the_theme() {
    let base = ThemeManager::default();
    let t = patched(StyleSlot::Snackbar);
    assert_eq!(
        fill_and_border(&frame(snackbar(), &base), &base),
        (false, false)
    );
    assert_eq!(fill_and_border(&frame(snackbar(), &t), &t), (true, true));
    let t = patched(StyleSlot::Toast);
    assert_eq!(
        fill_and_border(&frame(toast(), &base), &base),
        (false, false)
    );
    assert_eq!(fill_and_border(&frame(toast(), &t), &t), (true, true));
}

#[test]
fn toast_draws_no_focus_ring_of_its_own() {
    let theme = ThemeManager::default();
    let prims = frame(toast(), &theme);
    assert!(
        prims.iter().all(|p| p.border_width() != 2.0),
        "the ring comes from the engine"
    );
}

#[test]
fn scaffold_indicator_follows_its_slot() {
    use iron_components::widgets::{Md3AdaptiveScaffold, NavigationItem};
    use iron_engine_core::layout::engine::LayoutRect;
    let make = || {
        Md3AdaptiveScaffold::new(vec![
            NavigationItem::new("A", md3_icons::Md3IconPaths::EDIT, true),
            NavigationItem::new("B", md3_icons::Md3IconPaths::EDIT, false),
        ])
    };
    let paint =
        |theme: &ThemeManager| paint_all(&make(), LayoutRect::new(0.0, 0.0, 400.0, 700.0), theme);
    let base = ThemeManager::default();
    let sec = base.scheme().secondary_container.to_linear_f32_rgba();
    assert!(paint(&base).iter().any(|p| p.bg_color == sec));
    let t = patched(StyleSlot::NavigationIndicator);
    let prims = paint(&t);
    assert_eq!(fill_and_border(&prims, &t), (true, true));
}

#[test]
fn toast_focus_ring_follows_the_slot_corner() {
    use iron_engine_core::core::widget::{find_focus_ring_of, FocusRing};

    let ring_radii = |theme: &ThemeManager| {
        let mut host = toast();
        let hits = render(&mut host, theme).hits;
        // The toast is the hit box that is not a widget of the tree but that
        // the host names a ring for.
        hits.iter()
            .find_map(|h| match find_focus_ring_of(&*host, h.id, h.rect, theme) {
                Some(FocusRing::Shape { radii, .. }) => Some(radii),
                _ => None,
            })
    };

    let base = ThemeManager::default();
    assert_eq!(ring_radii(&base), Some([12.0; 4]));
    let mut themed = ThemeManager::default();
    themed.set_corner(CornerRole::Medium, 7.0);
    assert_eq!(ring_radii(&themed), Some([7.0; 4]));
}

#[test]
fn toast_focus_ring_inside_a_theme_scope_uses_the_scope_corner() {
    use iron_engine_core::core::widget::ThemeScope;
    use iron_engine_core::core::widget::{find_focus_ring_of, find_focus_ring_scoped, FocusRing};
    use md3_design::ThemeOverride;

    let app = ThemeManager::default();
    let mut scoped: Box<dyn Widget> = Box::new(ThemeScope::new_boxed(
        ThemeOverride::default().with_corner(CornerRole::Medium, 7.0),
        toast(),
    ));
    let hits = render(&mut scoped, &app).hits;
    let (id, rect) = hits
        .iter()
        .find(|h| find_focus_ring_of(&*scoped, h.id, h.rect, &app).is_some())
        .map(|h| (h.id, h.rect))
        .unwrap();
    let ring = find_focus_ring_of(&*scoped, id, rect, &app);
    assert!(matches!(ring, Some(FocusRing::Shape { radii, .. }) if radii == [7.0; 4]));
    // The host paints the stroke with the same scope.
    let (_, theme) = find_focus_ring_scoped(&*scoped, id, rect, &app).unwrap();
    assert!(theme.is_some_and(|t| t.tokens().shape.medium == 7.0));
}

#[test]
fn snackbar_action_reads_over_a_light_fill() {
    use iron_engine_core::layout::engine::LayoutRect;
    use md3_design::color::contrast_ratio;
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::Snackbar,
        SlotPatch::default().with_surface(
            md3_design::SurfacePatch::default().with_fill(md3_design::FillRole::Surface),
        ),
    );
    let action_color = |theme: &ThemeManager| {
        let mut bar = snackbar();
        for _ in 0..120 {
            bar.tick(0.016);
        }
        let r = LayoutRect::new(0.0, 0.0, 400.0, 56.0);
        let mut text = Vec::new();
        bar.render_text(r, r, theme, &mut text);
        text.iter()
            .find(|t| &*t.text == "Undo")
            .expect("the action is drawn")
            .color
    };
    let s = theme.scheme();
    let painted = action_color(&theme);
    let candidates = [s.primary, s.on_surface, s.inverse_primary];
    let argb = candidates
        .into_iter()
        .find(|c| c.to_linear_f32_rgba()[..3] == painted[..3])
        .expect("a scheme color");
    assert!(contrast_ratio(argb, s.surface).unwrap() >= 4.5);
    // The default look keeps the scheme's own action color.
    let base = ThemeManager::default();
    assert_eq!(
        action_color(&base)[..3],
        base.scheme().inverse_primary.to_linear_f32_rgba()[..3]
    );
}

#[test]
fn snackbar_action_ring_is_the_pill_of_the_full_role() {
    use iron_engine_core::core::widget::FocusRing;
    use iron_engine_core::layout::engine::LayoutRect;
    let theme = ThemeManager::default();
    let bar = snackbar();
    let r = LayoutRect::new(0.0, 0.0, 400.0, 56.0);
    let FocusRing::Shape { rect, radii } = bar.focus_ring(r, &theme) else {
        panic!("a shape");
    };
    assert_eq!(radii, [rect.height * 0.5; 4]);
}

/// The ring of a control whose surface comes from a slot takes the corner
/// that slot gives (here moved to `ExtraLarge`), not a fixed role.
#[test]
fn rings_follow_the_corner_of_the_painted_slot() {
    use iron_components::widgets::{
        Md3AdaptiveScaffold, Md3ColorPicker, Md3DocumentEditor, Md3TimePicker, NavigationItem,
    };
    use iron_engine_core::core::widget::FocusRing;
    use iron_engine_core::layout::engine::LayoutRect;
    let ring = |w: &dyn Widget, theme: &ThemeManager| match w
        .focus_ring(LayoutRect::new(0.0, 0.0, 400.0, 700.0), theme)
    {
        FocusRing::Shape { rect, radii } => (rect, radii),
        FocusRing::Own => panic!("the central ring"),
    };
    let scaffold = Md3AdaptiveScaffold::new(vec![
        NavigationItem::new("A", md3_icons::Md3IconPaths::EDIT, true),
        NavigationItem::new("B", md3_icons::Md3IconPaths::EDIT, false),
    ]);
    let document = Md3DocumentEditor::from_markdown("text");
    let time = Md3TimePicker::new(10, 30, false);
    let color = Md3ColorPicker::new(md3_design::color::Argb::from_rgb(10, 100, 200));
    let cases: [(&dyn Widget, StyleSlot); 4] = [
        (&scaffold, StyleSlot::NavigationIndicator),
        (&document, StyleSlot::Document),
        (&time, StyleSlot::TimePicker),
        (&color, StyleSlot::ColorPickerPanel),
    ];
    let mut moved = ThemeManager::default();
    for (_, slot) in cases {
        moved.set_slot_style(
            slot,
            SlotPatch::default().with_corner(CornerRole::ExtraLarge),
        );
    }
    for (widget, slot) in cases {
        let (rect, radii) = ring(widget, &moved);
        assert_eq!(
            radii,
            moved.slot(slot, rect.height).radii.to_array(),
            "{slot:?}"
        );
        assert_eq!(radii, [28.0; 4], "{slot:?}");
    }
}
