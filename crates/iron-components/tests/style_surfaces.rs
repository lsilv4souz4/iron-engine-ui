//! Pickers and the web view frame follow fill and border of their group.

use iron_components::widgets::Md3DatePicker;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::paint;
use md3_design::{BorderRole, FillRole, SurfaceGroup, SurfacePatch, ThemeManager};

#[test]
fn date_picker_container_follows_the_floating_group() {
    let rect = LayoutRect::new(0.0, 0.0, 360.0, 500.0);
    let picker = Md3DatePicker::new(2025, 6);
    let mut theme = ThemeManager::default();
    theme.set_surface_group(
        SurfaceGroup::Floating,
        SurfacePatch::default()
            .with_fill(FillRole::ContainerLowest)
            .with_border(BorderRole::Primary, 3.0),
    );
    let fill = theme.scheme().surface_container_lowest.to_linear_f32_rgba();
    let first = paint(&picker, rect, &theme);
    assert_eq!(first.bg_color, fill);
    assert_eq!(first.border_width(), 3.0);
    assert_eq!(
        paint(&picker, rect, &ThemeManager::default()).border_width(),
        0.0
    );
}

#[test]
fn color_picker_panel_follows_its_slot() {
    use iron_components::widgets::Md3ColorPicker;
    use md3_design::{SlotPatch, StyleSlot};
    let rect = LayoutRect::new(0.0, 0.0, 360.0, 400.0);
    let picker = Md3ColorPicker::new(md3_design::color::Argb::from_rgb(103, 80, 164));
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::ColorPickerPanel,
        SlotPatch::default().with_surface(
            SurfacePatch::default()
                .with_fill(FillRole::ContainerHighest)
                .with_border(BorderRole::Outline, 2.0),
        ),
    );
    let first = paint(&picker, rect, &theme);
    assert_eq!(
        first.bg_color,
        theme
            .scheme()
            .surface_container_highest
            .to_linear_f32_rgba()
    );
    assert_eq!(first.border_width(), 2.0);
    assert_eq!(
        paint(&picker, rect, &ThemeManager::default()).border_width(),
        0.0
    );
}
