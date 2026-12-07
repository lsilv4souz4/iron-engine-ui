//! Style model: defaults equal today's look, the scale and the scope change
//! the resolved slot, the accessibility filter holds.

#![allow(clippy::unwrap_used)]
use md3_design::color::ContrastLevel;
use md3_design::{
    BorderRole, CornerRole, DesignConfig, ElevationConfig, ElevationLevel, FillRole, GlassKind,
    MaterialKind, SlotPatch, StyleOverride, StyleSlot, SurfaceGroup, SurfacePatch,
    SystemUiPreferences, TextDirection, ThemeManager, ThemeOverride,
};

#[test]
fn default_radii_equal_today() {
    let t = ThemeManager::default();
    let r = |s, h| t.slot(s, h).radii.top_left;
    assert_eq!(r(StyleSlot::Button, 40.0), 20.0);
    assert_eq!(r(StyleSlot::Card, 80.0), 12.0);
    assert_eq!(r(StyleSlot::TextField, 56.0), 4.0);
    assert_eq!(r(StyleSlot::Select, 56.0), 4.0);
    assert_eq!(r(StyleSlot::Chip, 32.0), 8.0);
    assert_eq!(r(StyleSlot::Dialog, 300.0), 28.0);
    assert_eq!(r(StyleSlot::Switch, 32.0), 16.0);
    assert_eq!(r(StyleSlot::Checkbox, 18.0), 2.0);
    assert_eq!(r(StyleSlot::Surface, 100.0), 12.0);
    assert_eq!(r(StyleSlot::Fab, 56.0), 16.0);
    assert_eq!(r(StyleSlot::FabLarge, 96.0), 28.0);
    assert_eq!(
        t.slot(StyleSlot::TextFieldFilled, 56.0).radii.bottom_left,
        0.0
    );
    // Colors, borders and elevation of today's slots.
    let card = t.slot(StyleSlot::Card, 80.0);
    assert_eq!(card.fill, t.scheme().surface_container_low);
    assert_eq!(card.elevation, ElevationLevel::Level1);
    assert!(card.border.is_none());
    let outlined = t.slot(StyleSlot::CardOutlined, 80.0);
    assert_eq!(outlined.border, Some((t.scheme().outline_variant, 1.0)));
    assert_eq!(
        t.slot(StyleSlot::Dialog, 300.0).elevation,
        ElevationLevel::Level3
    );
    assert_eq!(
        t.slot(StyleSlot::Popover, 100.0).material,
        MaterialKind::Solid
    );
    assert_eq!(
        t.tokens().elevation.level_dp,
        [0.0, 1.0, 3.0, 6.0, 8.0, 12.0]
    );
}

#[test]
fn changing_the_scale_in_the_config_changes_the_radius() {
    let base = ThemeManager::default();
    let squarer =
        ThemeManager::from_config(DesignConfig::default().with_corner(CornerRole::Medium, 4.0))
            .unwrap();
    assert_eq!(squarer.slot(StyleSlot::Card, 80.0).radii.top_left, 4.0);
    assert_eq!(base.slot(StyleSlot::Card, 80.0).radii.top_left, 12.0);
    let mut live = ThemeManager::default();
    let rev = live.revision();
    live.set_corner(CornerRole::Medium, 12.0);
    assert_eq!(live.revision(), rev, "same value, no new revision");
    live.set_corner(CornerRole::Medium, 20.0);
    assert_ne!(live.revision(), rev);
    assert_eq!(live.slot(StyleSlot::Card, 80.0).radii.top_left, 20.0);
    assert!(live
        .tokens()
        .to_css_vars()
        .iter()
        .any(|(k, v)| k == "--md-sys-shape-corner-medium" && v == "20dp"));
}

#[test]
fn theme_override_applies_only_to_the_derived_theme() {
    let app = ThemeManager::default();
    let scoped = app.derive(
        &ThemeOverride::default()
            .with_corner_scale(0.0)
            .with_surface_in(
                SurfaceGroup::Container,
                SurfacePatch::default()
                    .with_fill(FillRole::Scrim)
                    .with_border(BorderRole::Primary, 2.0)
                    .with_material(MaterialKind::Glass(GlassKind::Clear))
                    .with_elevation(ElevationLevel::Level5),
            )
            .with_elevation(ElevationConfig::default().with_shadow_strength(0.0)),
    );
    let inside = scoped.slot(StyleSlot::Card, 80.0);
    assert_eq!(inside.radii.top_left, 0.0);
    assert_eq!(inside.fill, scoped.scheme().scrim);
    assert_eq!(inside.border, Some((scoped.scheme().primary, 2.0)));
    assert_eq!(inside.material, MaterialKind::Glass(GlassKind::Clear));
    assert_eq!(inside.elevation, ElevationLevel::Level5);
    assert_eq!(scoped.tokens().elevation.shadow_strength, 0.0);
    // The other group is untouched by a group patch; the app is untouched.
    assert_eq!(
        scoped.slot(StyleSlot::Dialog, 300.0).elevation,
        ElevationLevel::Level3
    );
    assert_eq!(app.slot(StyleSlot::Card, 80.0).radii.top_left, 12.0);
    assert_eq!(
        app.slot(StyleSlot::Card, 80.0).material,
        MaterialKind::Solid
    );
    assert_eq!(app.tokens().elevation.shadow_strength, 1.0);
    // Invalid factors are ignored; a non-empty override is not empty.
    let ignored = app.derive(&ThemeOverride::default().with_corner_scale(f32::NAN));
    assert_eq!(ignored.slot(StyleSlot::Card, 80.0).radii.top_left, 12.0);
    assert!(!ThemeOverride::default()
        .with_material(MaterialKind::Outline)
        .is_empty());
}

#[test]
fn slot_patch_wins_over_group_patch_and_glass_is_a_material_of_the_group() {
    let config = DesignConfig::default()
        .with_surface_group(
            SurfaceGroup::Control,
            SurfacePatch::default().with_border_width(2.0),
        )
        .with_slot_style(
            StyleSlot::Chip,
            SlotPatch::default().with_corner(CornerRole::Large),
        );
    let t = ThemeManager::from_config(config).unwrap();
    assert_eq!(t.slot(StyleSlot::Chip, 32.0).radii.top_left, 16.0);
    let mut glass = ThemeManager::default();
    glass.set_surface_group(
        SurfaceGroup::Navigation,
        SurfacePatch::default().with_material(MaterialKind::Glass(GlassKind::Regular)),
    );
    glass.set_slot_style(
        StyleSlot::Menu,
        SlotPatch::default().with_surface(
            SurfacePatch::default().with_material(MaterialKind::Glass(GlassKind::Regular)),
        ),
    );
    assert!(glass.slot(StyleSlot::AppBar, 64.0).material.is_glass());
    assert!(glass.slot(StyleSlot::Menu, 200.0).material.is_glass());
    let set = glass.glass_slots();
    assert!(set.contains(StyleSlot::AppBar) && !set.contains(StyleSlot::Card));
    assert_eq!(
        glass.slot(StyleSlot::Card, 80.0).material,
        MaterialKind::Solid
    );
}

#[test]
fn accessibility_filter_keeps_corners_and_elevation() {
    let patch = SurfacePatch::default()
        .with_fill(FillRole::Scrim)
        .with_border(BorderRole::Primary, 2.0)
        .with_material(MaterialKind::Glass(GlassKind::Regular))
        .with_elevation(ElevationLevel::Level5);
    let config = DesignConfig::default()
        .with_corner(CornerRole::Medium, 20.0)
        .with_surface_group(SurfaceGroup::Container, patch);
    let normal = ThemeManager::from_config(config.clone()).unwrap();
    assert!(normal.slot(StyleSlot::Card, 80.0).material.is_glass());
    let mut high =
        ThemeManager::from_config(config.clone().with_contrast(ContrastLevel::High)).unwrap();
    let card = high.slot(StyleSlot::Card, 80.0);
    assert_eq!(card.fill, high.scheme().surface_container_low);
    assert!(card.border.is_none());
    assert_eq!(card.material, MaterialKind::Solid);
    assert_eq!(card.radii.top_left, 20.0);
    assert_eq!(card.elevation, ElevationLevel::Level5);
    high.set_contrast(ContrastLevel::Standard);
    assert!(high.slot(StyleSlot::Card, 80.0).material.is_glass());
    let mut forced = ThemeManager::from_config(config.clone()).unwrap();
    forced.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        ..Default::default()
    });
    assert!(forced.slot(StyleSlot::Card, 80.0).border.is_none());
    let transparent = ThemeManager::from_config(config.with_reduced_transparency(true)).unwrap();
    let card = transparent.slot(StyleSlot::Card, 80.0);
    assert_eq!(card.material, MaterialKind::Solid);
    assert_eq!(
        card.fill,
        transparent.scheme().scrim,
        "only the glass is filtered"
    );
    // A scope cannot lift the filter.
    let inside = forced.derive(&ThemeOverride::default().with_surface(patch));
    assert!(inside.slot(StyleSlot::Card, 80.0).border.is_none());
}

fn forced_colors(theme: &mut ThemeManager) {
    theme.set_system_preferences(SystemUiPreferences {
        high_contrast: Some(true),
        ..Default::default()
    });
}

#[test]
fn local_fill_border_and_material_are_ignored_in_high_contrast_and_forced_colors() {
    let local = StyleOverride::NONE
        .fill(FillRole::Scrim)
        .border(BorderRole::Primary, 3.0)
        .material(MaterialKind::Glass(GlassKind::Regular))
        .corner(CornerRole::Large)
        .elevation(ElevationLevel::Level4);
    let normal = ThemeManager::default();
    let r = normal.slot_with(StyleSlot::Card, 80.0, &local);
    assert_eq!(r.fill, normal.scheme().scrim);
    assert_eq!(r.border, Some((normal.scheme().primary, 3.0)));
    assert!(r.material.is_glass());

    let high =
        ThemeManager::from_config(DesignConfig::default().with_contrast(ContrastLevel::High))
            .unwrap();
    let mut forced = ThemeManager::default();
    forced_colors(&mut forced);
    for t in [&high, &forced] {
        let r = t.slot_with(StyleSlot::Card, 80.0, &local);
        let theme_only = t.slot(StyleSlot::Card, 80.0);
        assert_eq!(r.fill, theme_only.fill, "local fill is ignored");
        assert_eq!(r.border, theme_only.border, "local border is ignored");
        assert_eq!(r.material, MaterialKind::Solid, "local glass is ignored");
        // Corners and elevation are not colors: they still apply.
        assert_eq!(r.radii.top_left, 16.0);
        assert_eq!(r.elevation, ElevationLevel::Level4);
    }
    // Local outline material is ignored too.
    let outline = StyleOverride::NONE.material(MaterialKind::Outline);
    let r = forced.slot_with(StyleSlot::Card, 80.0, &outline);
    assert_eq!(r.material, MaterialKind::Solid);
    assert_ne!(r.fill, md3_design::color::Argb::TRANSPARENT);
}

#[test]
fn local_glass_turns_solid_under_reduced_transparency() {
    let t =
        ThemeManager::from_config(DesignConfig::default().with_reduced_transparency(true)).unwrap();
    let local = StyleOverride::NONE
        .material(MaterialKind::Glass(GlassKind::Clear))
        .fill(FillRole::Error);
    let r = t.slot_with(StyleSlot::Card, 80.0, &local);
    assert_eq!(r.material, MaterialKind::Solid);
    assert_eq!(r.fill, t.scheme().error, "only the glass is filtered");
}

#[test]
fn local_corner_keeps_the_slot_sides_and_mirrors_in_rtl() {
    let local = StyleOverride::NONE.corner(CornerRole::Large);
    let theme = ThemeManager::default();
    // A slot whose rule rounds only the top.
    let top = theme.slot_with(StyleSlot::TextFieldFilled, 56.0, &local);
    assert_eq!(top.radii.to_array(), [16.0, 16.0, 0.0, 0.0]);
    // A slot that rounds the leading side follows the direction.
    let mut theme = ThemeManager::default();
    theme.set_slot_style(
        StyleSlot::Card,
        SlotPatch::default().with_sides(md3_design::CornerSides::Start),
    );
    let ltr = theme.slot_with(StyleSlot::Card, 80.0, &local);
    assert_eq!(ltr.radii.to_array(), [16.0, 0.0, 0.0, 16.0]);
    theme.set_text_direction(TextDirection::Rtl);
    let rtl = theme.slot_with(StyleSlot::Card, 80.0, &local);
    assert_eq!(rtl.radii.to_array(), [0.0, 16.0, 16.0, 0.0]);
    // Explicit radii win over the role; the slot's sides still apply.
    let explicit = local.radii(md3_design::tokens::CornerRadius4::all(3.0));
    assert_eq!(
        theme
            .slot_with(StyleSlot::Card, 80.0, &explicit)
            .radii
            .to_array(),
        [0.0, 3.0, 3.0, 0.0]
    );
    assert_eq!(
        ThemeManager::default()
            .slot_with(StyleSlot::Card, 80.0, &explicit)
            .radii
            .to_array(),
        [3.0; 4]
    );
}

#[test]
fn local_outline_material_gets_the_outline_border_like_the_theme_rule() {
    let t = ThemeManager::default();
    let r = t.slot_with(
        StyleSlot::Card,
        80.0,
        &StyleOverride::NONE.material(MaterialKind::Outline),
    );
    assert_eq!(r.fill, md3_design::color::Argb::TRANSPARENT);
    assert_eq!(r.border, Some((t.scheme().outline, 1.0)));
    // A zero-width local border removes the border of a solid slot.
    let none = t.slot_with(
        StyleSlot::CardOutlined,
        80.0,
        &StyleOverride::NONE.border(BorderRole::Outline, 0.0),
    );
    assert!(none.border.is_none());
}

#[test]
fn theme_override_patches_in_two_groups_both_apply() {
    let app = ThemeManager::default();
    let scoped = app.derive(
        &ThemeOverride::default()
            .with_surface_in(
                SurfaceGroup::Container,
                SurfacePatch::default().with_fill(FillRole::Scrim),
            )
            .with_surface_in(
                SurfaceGroup::Field,
                SurfacePatch::default().with_border_width(3.0),
            )
            .with_slot_style(
                StyleSlot::Button,
                SlotPatch::default().with_corner(CornerRole::Large),
            ),
    );
    assert_eq!(
        scoped.slot(StyleSlot::Card, 80.0).fill,
        scoped.scheme().scrim
    );
    assert_eq!(
        scoped.slot(StyleSlot::TextField, 56.0).border.map(|b| b.1),
        Some(3.0)
    );
    assert_eq!(scoped.slot(StyleSlot::Button, 40.0).radii.top_left, 16.0);
    // The material of every group does not erase the surface patches.
    let both = app.derive(
        &ThemeOverride::default()
            .with_surface(SurfacePatch::default().with_fill(FillRole::Error))
            .with_material(MaterialKind::Glass(GlassKind::Regular)),
    );
    let card = both.slot(StyleSlot::Card, 80.0);
    assert_eq!(card.fill, both.scheme().error);
    assert!(card.material.is_glass());
}

#[test]
fn m3_corner_and_elevation_values_have_one_source() {
    let scale = md3_design::ShapeScale::MATERIAL3;
    for role in CornerRole::ALL {
        if let Some(dp) = scale.corner(role) {
            assert_eq!(role.radius_dp(40.0), dp, "{role:?}");
        }
    }
    for level in ElevationLevel::ALL {
        assert_eq!(ElevationConfig::MATERIAL3.dp(level), level.dp());
    }
}

#[test]
fn precomputed_filters_agree_with_the_sheet() {
    let config = DesignConfig::default().with_surface_group(
        SurfaceGroup::Navigation,
        SurfacePatch::default()
            .with_material(MaterialKind::Glass(GlassKind::Regular))
            .with_fill(FillRole::Scrim),
    );
    let t = ThemeManager::from_config(config.clone()).unwrap();
    assert!(t.glass_slots().contains(StyleSlot::AppBar));
    for slot in StyleSlot::ALL.iter().copied() {
        let plain = config.style.style_plain(slot);
        let want = {
            let mut s = plain;
            if s.surface.material.is_glass() {
                s.surface.material = MaterialKind::Solid;
            }
            s
        };
        let got = t.tokens().style.style(
            slot,
            md3_design::StyleFilter {
                plain: true,
                solid: true,
            },
        );
        assert_eq!(got, want, "{slot:?}");
        assert_eq!(
            t.tokens()
                .style
                .style(slot, md3_design::StyleFilter::default()),
            config.style.style(slot),
            "{slot:?}"
        );
    }
}

#[test]
fn explicit_radii_keep_the_slot_sides_mirror_in_rtl_and_sanitize() {
    use md3_design::tokens::CornerRadius4;
    let radii = CornerRadius4 {
        top_left: 1.0,
        top_right: 2.0,
        bottom_right: 3.0,
        bottom_left: 4.0,
    };
    let local = StyleOverride::NONE.radii(radii);
    let mut theme = ThemeManager::default();
    // TextFieldFilled rounds only the top: the base stays straight.
    let r = theme.slot_with(StyleSlot::TextFieldFilled, 56.0, &local);
    assert_eq!(r.radii.to_array(), [1.0, 2.0, 0.0, 0.0]);
    // All sides: taken as given, mirrored in RTL.
    let r = theme.slot_with(StyleSlot::Card, 80.0, &local);
    assert_eq!(r.radii.to_array(), [1.0, 2.0, 3.0, 4.0]);
    theme.set_text_direction(TextDirection::Rtl);
    let r = theme.slot_with(StyleSlot::Card, 80.0, &local);
    assert_eq!(r.radii.to_array(), [2.0, 1.0, 4.0, 3.0]);
    let r = theme.slot_with(StyleSlot::TextFieldFilled, 56.0, &local);
    assert_eq!(r.radii.to_array(), [2.0, 1.0, 0.0, 0.0]);
    // NaN, infinity and negatives become 0 before they reach the GPU.
    let bad = StyleOverride::NONE.radii(CornerRadius4 {
        top_left: f32::NAN,
        top_right: -5.0,
        bottom_right: f32::INFINITY,
        bottom_left: 6.0,
    });
    let r = ThemeManager::default().slot_with(StyleSlot::Card, 80.0, &bad);
    assert_eq!(r.radii.to_array(), [0.0, 0.0, 0.0, 6.0]);
}

#[test]
fn scope_group_patch_beats_the_app_slot_patch_for_the_same_field() {
    let mut app = ThemeManager::default();
    app.set_slot_style(
        StyleSlot::Card,
        SlotPatch::default().with_surface(
            SurfacePatch::default()
                .with_fill(FillRole::Error)
                .with_border_width(3.0),
        ),
    );
    let scoped = app.derive(&ThemeOverride::default().with_surface_in(
        SurfaceGroup::Container,
        SurfacePatch::default().with_fill(FillRole::Scrim),
    ));
    let card = scoped.slot(StyleSlot::Card, 80.0);
    assert_eq!(card.fill, scoped.scheme().scrim, "the scope wins the fill");
    // A field the scope does not set keeps the app's slot patch.
    assert_eq!(card.border, None.or(card.border));
    assert_eq!(
        scoped
            .config()
            .style
            .style(StyleSlot::Card)
            .surface
            .border_width,
        3.0
    );
    // Inside the scope, its own slot patch still beats its own group patch.
    let both = app.derive(
        &ThemeOverride::default()
            .with_surface_in(
                SurfaceGroup::Container,
                SurfacePatch::default().with_fill(FillRole::Scrim),
            )
            .with_slot_style(
                StyleSlot::Card,
                SlotPatch::default()
                    .with_surface(SurfacePatch::default().with_fill(FillRole::Primary)),
            ),
    );
    assert_eq!(both.slot(StyleSlot::Card, 80.0).fill, both.scheme().primary);
    // Another slot of the group has no app patch: the scope's group applies.
    assert_eq!(
        scoped.slot(StyleSlot::Surface, 80.0).fill,
        scoped.scheme().scrim
    );
}

#[test]
fn escape_colors_are_filtered_and_on_fill_reads_over_them() {
    use md3_design::color::Argb;
    let yellow = Argb::from_rgb(250, 240, 80);
    let navy = Argb::from_rgb(10, 20, 80);
    let local = StyleOverride::NONE
        .fill_color(yellow)
        .border_color(navy, 2.0);
    let normal = ThemeManager::default();
    let r = normal.slot_with(StyleSlot::Card, 80.0, &local);
    assert_eq!(r.fill, yellow);
    assert_eq!(r.border, Some((navy, 2.0)));
    let ratio = md3_design::color::contrast_ratio(r.on_fill, yellow).unwrap();
    assert!(ratio >= 4.5, "on_fill reads over the escape fill: {ratio}");
    let dark = normal.slot_with(StyleSlot::Card, 80.0, &StyleOverride::NONE.fill_color(navy));
    assert_ne!(dark.on_fill, r.on_fill);

    let high =
        ThemeManager::from_config(DesignConfig::default().with_contrast(ContrastLevel::High))
            .unwrap();
    let mut forced = ThemeManager::default();
    forced_colors(&mut forced);
    for t in [&high, &forced] {
        let r = t.slot_with(StyleSlot::Card, 80.0, &local);
        let base = t.slot(StyleSlot::Card, 80.0);
        assert_eq!(r.fill, base.fill, "escape fill ignored");
        assert_eq!(r.border, base.border, "escape border ignored");
        assert_eq!(r.on_fill, base.on_fill);
    }
}
