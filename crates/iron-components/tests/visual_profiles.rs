//! The visual profiles on the common controls: in each of the four factory
//! profiles the layout box, the painted parts and the accessibility node
//! come from the same sizes of the theme, and going through the profiles
//! and back paints the first picture again.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../iron-controls/tests/support/state_contract.rs"]
mod state_contract;

use iron_components::widgets::otp_field::Md3OtpField;
use iron_components::widgets::radio::Md3RadioButton;
use iron_components::widgets::slider::Md3Slider;
use iron_controls::actions::{ButtonVariant, Md3Button};
use iron_controls::icon_button::Md3IconButton;
use iron_controls::inputs::Md3TextField;
use iron_controls::selection::{CheckState, Md3Checkbox, Md3Switch};
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::Widget;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::scene::instance::GpuPrimitiveInstance;
use md3_design::{
    ComponentMetrics, DesignConfig, Facet, FieldLabelMode, ProfileKind, ThemeOverride,
    VisualProfile,
};
use state_contract::Stage;

const ICON: &str = "M4 4h16v16H4z";

fn theme_of(kind: ProfileKind) -> ThemeManager {
    let profile = kind.profile().expect("a factory profile");
    ThemeManager::from_config(DesignConfig::default().with_profile(&profile)).expect("valid")
}

fn inside(p: &GpuPrimitiveInstance, rect: LayoutRect, what: &str) {
    let [x, y, w, h] = p.bounds;
    let slack = 0.01;
    assert!(
        x >= rect.x - slack
            && y >= rect.y - slack
            && x + w <= rect.x + rect.width + slack
            && y + h <= rect.y + rect.height + slack,
        "{what}: {:?} leaves {rect:?}",
        p.bounds
    );
}

fn node_rect(stage: &Stage) -> LayoutRect {
    stage
        .root
        .accessibility_node(stage.rect)
        .expect("an accessibility node")
        .bounds
}

fn sized(prims: &[GpuPrimitiveInstance], w: f32, h: f32) -> Vec<GpuPrimitiveInstance> {
    prims
        .iter()
        .filter(|p| (p.bounds[2] - w).abs() < 0.01 && (p.bounds[3] - h).abs() < 0.01)
        .copied()
        .collect()
}

#[test]
fn the_default_profile_keeps_the_built_in_sizes() {
    let theme = theme_of(ProfileKind::Md3Default);
    assert_eq!(*theme.component_metrics(), ComponentMetrics::MATERIAL3);
    assert_eq!(theme.ui_metrics(), ThemeManager::default().ui_metrics());
    let switch = Stage::new(Md3Switch::new(false), &theme);
    assert_eq!((switch.rect.width, switch.rect.height), (52.0, 32.0));
    let check = Stage::new(Md3Checkbox::new(CheckState::Checked), &theme);
    assert_eq!((check.rect.width, check.rect.height), (40.0, 40.0));
    let button = Stage::new(Md3Button::new("OK", ButtonVariant::Filled), &theme);
    assert_eq!((button.rect.width, button.rect.height), (88.0, 40.0));
    let field = Stage::new(Md3TextField::outlined("Name"), &theme);
    assert_eq!(field.rect.height, 64.0);
}

#[test]
fn the_switch_is_one_geometry_in_every_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let m = theme.component_metrics().switch;
        for selected in [false, true] {
            for icon in [false, true] {
                let mut switch = Md3Switch::new(selected);
                if icon {
                    switch = switch.with_thumb_icon(ICON);
                }
                let position = if selected { 1.0 } else { 0.0 };
                let stage = Stage::new(switch, &theme);
                let fixed = theme.anatomy().switch_thumb == md3_design::SwitchThumb::Fixed;
                let thumb = m.thumb_size(position, icon, fixed);
                assert_eq!(
                    (stage.rect.width, stage.rect.height),
                    (m.track_width, m.track_height),
                    "{kind:?}"
                );
                assert_eq!(node_rect(&stage), stage.rect, "{kind:?}");
                let prims = stage.paint_all(&theme);
                // The track is the layout box; the thumb stays inside it.
                assert_eq!(prims[0].bounds, stage.rect.to_array(), "{kind:?}");
                let thumb_side = thumb;
                let thumbs = sized(&prims, thumb_side, thumb_side);
                assert!(!thumbs.is_empty(), "{kind:?}: no thumb of {thumb_side} dp");
                for t in &thumbs {
                    inside(t, stage.rect, "thumb");
                }
            }
        }
    }
}

#[test]
fn the_checkbox_box_sits_in_its_target_in_every_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let m = theme.component_metrics().checkbox;
        for state in [
            CheckState::Unchecked,
            CheckState::Checked,
            CheckState::Indeterminate,
        ] {
            let stage = Stage::new(Md3Checkbox::new(state), &theme);
            assert_eq!(
                (stage.rect.width, stage.rect.height),
                (m.target, m.target),
                "{kind:?}"
            );
            assert_eq!(node_rect(&stage), stage.rect);
            let prims = stage.paint_all(&theme);
            let boxes = sized(&prims, m.box_size, m.box_size);
            assert_eq!(boxes.len(), 1, "{kind:?} {state:?}");
            let b = boxes[0].bounds;
            assert!((b[0] + b[2] * 0.5 - (stage.rect.x + m.target * 0.5)).abs() < 0.01);
            // The mark never leaves the box.
            let side = LayoutRect::new(b[0], b[1], b[2], b[3]);
            for p in prims.iter().filter(|p| p.bounds[2] < m.box_size) {
                inside(p, side, "mark");
            }
        }
    }
}

#[test]
fn the_radio_ring_and_dot_follow_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let c = *theme.component_metrics();
        let mut radio = Md3RadioButton::new("Option");
        radio.set_selected(true);
        let mut stage = Stage::new(radio, &theme);
        stage.settle();
        assert!(stage.rect.height >= c.touch_target, "{kind:?}");
        let prims = stage.paint_all(&theme);
        assert_eq!(
            sized(&prims, c.radio.ring, c.radio.ring).len(),
            1,
            "{kind:?}"
        );
        assert_eq!(sized(&prims, c.radio.dot, c.radio.dot).len(), 1, "{kind:?}");
        for p in &prims {
            inside(p, stage.rect, "radio part");
        }
    }
}

#[test]
fn the_button_and_icon_button_take_their_sizes_from_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let c = *theme.component_metrics();
        let button = Stage::new(Md3Button::new("OK", ButtonVariant::Filled), &theme);
        assert_eq!(button.rect.height, c.control.button_height, "{kind:?}");
        assert_eq!(button.rect.width, c.button.min_width, "{kind:?}");
        assert_eq!(node_rect(&button), button.rect);
        assert_eq!(
            button.paint_all(&theme)[0].bounds,
            button.rect.to_array(),
            "{kind:?}"
        );

        let icon = Stage::new(Md3IconButton::new(ICON, "Edit"), &theme);
        let side = c.icon_button.size.max(c.touch_target);
        assert_eq!(
            (icon.rect.width, icon.rect.height),
            (side, side),
            "{kind:?}"
        );
        let container = sized(
            &icon.paint_all(&theme),
            c.icon_button.size,
            c.icon_button.size,
        );
        assert!(!container.is_empty(), "{kind:?}");
        inside(&container[0], icon.rect, "icon button container");
    }
}

#[test]
fn the_field_label_sits_where_the_profile_says() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let c = *theme.component_metrics();
        let stage = Stage::new(Md3TextField::outlined("Name"), &theme);
        let label = theme
            .ui_metrics()
            .type_style(md3_design::TypeRole::LabelLarge);
        let slot = match theme.anatomy().field_label {
            FieldLabelMode::Floating => 8.0,
            FieldLabelMode::Above => label.line_height + c.field.label_gap,
        };
        assert_eq!(stage.rect.height, slot + c.control.field_height, "{kind:?}");
        // The container starts below the label slot.
        let body = stage.paint_all(&theme)[0].bounds;
        assert_eq!(body[1], stage.rect.y + slot, "{kind:?}");
        assert_eq!(body[3], c.control.field_height, "{kind:?}");
    }
}

#[test]
fn the_code_boxes_and_the_slider_follow_the_profile() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let c = *theme.component_metrics();
        let otp = Stage::new(Md3OtpField::new(6), &theme);
        assert_eq!(
            otp.rect.width,
            6.0 * c.otp.cell_width + 5.0 * c.otp.cell_gap,
            "{kind:?}"
        );
        let cells = sized(&otp.paint_all(&theme), c.otp.cell_width, c.otp.cell_height);
        assert_eq!(cells.len(), 6, "{kind:?}");

        let slider = Stage::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0), &theme);
        let prims = slider.paint_all(&theme);
        let handles = sized(&prims, c.slider.handle_width, c.slider.handle_height);
        assert_eq!(handles.len(), 1, "{kind:?}");
        inside(&handles[0], slider.rect, "slider handle");
    }
}

#[test]
fn going_through_the_profiles_and_back_paints_the_first_picture() {
    let first = theme_of(ProfileKind::Md3Default);
    let make: [fn() -> Box<dyn Widget>; 8] = [
        || Box::new(Md3Switch::new(true)),
        || Box::new(Md3Checkbox::new(CheckState::Checked)),
        || Box::new(Md3Button::new("Save", ButtonVariant::Filled)),
        || Box::new(Md3TextField::outlined("Name")),
        || Box::new(Md3OtpField::new(4)),
        || Box::new(Md3IconButton::new(ICON, "Edit")),
        || Box::new(Md3Slider::new("Volume", 0.0, 100.0, 40.0)),
        || Box::new(Md3TextField::filled("City")),
    ];
    for make in make {
        let stage = Stage::boxed(make(), &first);
        let (rect, picture) = (stage.rect, stage.paint_all(&first));
        let mut root = stage.root;
        for kind in [
            ProfileKind::Md3Glass,
            ProfileKind::Md3Crisp,
            ProfileKind::Md3Minimal,
        ] {
            let theme = theme_of(kind);
            let stage = Stage::boxed(root, &theme);
            let prims = stage.paint_all(&theme);
            assert!(!prims.is_empty());
            // As an instance born with the profile.
            let born = Stage::boxed(make(), &theme);
            assert_eq!(stage.rect, born.rect, "{kind:?}");
            let born = born.paint_all(&theme);
            assert_eq!(prims.len(), born.len(), "{kind:?}");
            for (a, b) in prims.iter().zip(&born) {
                assert_eq!(a.bounds, b.bounds, "{kind:?}");
            }
            root = stage.root;
        }
        let back = Stage::boxed(root, &first);
        assert_eq!(back.rect, rect);
        assert_eq!(back.paint_all(&first), picture);
    }
}

#[test]
fn a_profile_can_be_given_to_a_part_of_the_screen_or_mixed() {
    let app = ThemeManager::default();
    let crisp = VisualProfile::md3_crisp();
    let panel = app.derive(&ThemeOverride::new().with_profile(&crisp).with_dark(true));
    assert!(panel.is_dark() && !app.is_dark());
    assert_eq!(*panel.component_metrics(), ComponentMetrics::CRISP);
    assert_eq!(*app.component_metrics(), ComponentMetrics::MATERIAL3);
    assert_eq!(panel.profile().kind(), ProfileKind::Md3Crisp);

    // The measures of one profile under the shape of another.
    let mixed = VisualProfile::mix()
        .with_facet_from(Facet::Measures, &crisp)
        .with_facet_from(Facet::Shape, &VisualProfile::md3_glass());
    let theme = ThemeManager::from_config(DesignConfig::default().with_profile(&mixed)).unwrap();
    let button = Stage::new(Md3Button::new("OK", ButtonVariant::Filled), &theme);
    assert_eq!(button.rect.height, 32.0);
    assert_eq!(
        theme.corner_geometry(),
        md3_design::CornerGeometry::Continuous
    );
}

#[test]
fn a_change_of_colors_keeps_the_metrics_and_a_profile_changes_them() {
    let mut theme = ThemeManager::default();
    let metrics = theme.ui_metrics();
    theme.set_dark_mode(true);
    assert_eq!(theme.ui_metrics(), metrics, "colors do not ask for layout");
    theme.set_profile(&VisualProfile::md3_glass());
    assert_ne!(theme.ui_metrics(), metrics, "a profile does");
    assert!(theme.is_dark(), "and keeps the colors");
}

/// A component that only arranges or wraps others has no sizes of its own:
/// its box is made of the children's, so it follows the profile through them.
#[test]
fn a_container_follows_the_profile_through_its_children() {
    use iron_engine_core::core::widget::FlexContainer;
    let make = || {
        let mut col = FlexContainer::col();
        col.style = col.style.with_gap(8.0);
        col.add_child(Md3Button::new("Save", ButtonVariant::Filled));
        col.add_child(Md3Switch::new(true));
        col
    };
    let mut heights = Vec::new();
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let button = Stage::new(Md3Button::new("Save", ButtonVariant::Filled), &theme);
        let switch = Stage::new(Md3Switch::new(true), &theme);
        let col = Stage::new(make(), &theme);
        assert_eq!(
            col.rect.height,
            button.rect.height + 8.0 + switch.rect.height,
            "{kind:?}"
        );
        heights.push(col.rect.height);
    }
    assert!(heights.iter().any(|h| *h != heights[0]));
}

#[test]
fn a_round_slider_handle_stays_inside_the_box_at_both_ends() {
    for kind in ProfileKind::FACTORY {
        let theme = theme_of(kind);
        let m = theme.component_metrics().slider;
        for value in [0.0, 1.0] {
            let stage = Stage::new(Md3Slider::new("Volume", 0.0, 1.0, value), &theme);
            let prims = stage.paint_all(&theme);
            for handle in sized(&prims, m.handle_width, m.handle_height) {
                inside(&handle, stage.rect, "handle");
            }
        }
    }
}
