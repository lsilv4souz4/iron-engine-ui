//! `ButtonSize` of `Md3Button`: the size table (one scale shared with the
//! icon button), the default size painted exactly as before the sizes
//! existed, and the press morph and focus ring that follow the size.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use iron_controls::actions::{ButtonSize, ButtonVariant, Md3Button};
use iron_controls::icon_button::{IconButtonSize, IconButtonWidth};
use iron_controls::widget_kit::size_scale::SIZE_SCALE;
use iron_engine_core::core::metrics::TypeRole;
use iron_engine_core::core::theme::ThemeManager;
use iron_engine_core::core::widget::{tick_child, FocusRing, Widget};
use iron_engine_core::js::events::DomEvent;
use iron_engine_core::layout::engine::LayoutRect;
use iron_engine_core::testing::render;
use md3_design::tokens::CornerRole;

const SIZES: [ButtonSize; 5] = [
    ButtonSize::ExtraSmall,
    ButtonSize::Small,
    ButtonSize::Medium,
    ButtonSize::Large,
    ButtonSize::ExtraLarge,
];

const ICON_SIZES: [IconButtonSize; 5] = [
    IconButtonSize::ExtraSmall,
    IconButtonSize::Small,
    IconButtonSize::Medium,
    IconButtonSize::Large,
    IconButtonSize::ExtraLarge,
];

#[test]
fn the_size_table_follows_the_m3_expressive_tokens() {
    let rows: Vec<_> = SIZES
        .iter()
        .map(|s| {
            let m = s.metrics();
            (
                m.container_height,
                m.icon_size,
                m.icon_label_space,
                m.padding,
                m.label_role,
                m.pressed_corner,
                m.outline_width,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                32.0,
                20,
                4.0,
                12.0,
                TypeRole::LabelLarge,
                CornerRole::Small,
                1.0
            ),
            // The common button: 18 dp icons and 24 dp padding (16 with an icon).
            (
                40.0,
                18,
                8.0,
                24.0,
                TypeRole::LabelLarge,
                CornerRole::Small,
                1.0
            ),
            (
                56.0,
                24,
                8.0,
                24.0,
                TypeRole::TitleMedium,
                CornerRole::Medium,
                1.0
            ),
            (
                96.0,
                32,
                12.0,
                48.0,
                TypeRole::HeadlineSmall,
                CornerRole::Large,
                2.0
            ),
            (
                136.0,
                40,
                16.0,
                64.0,
                TypeRole::HeadlineLarge,
                CornerRole::Large,
                3.0
            ),
        ]
    );
    assert_eq!(ButtonSize::default(), ButtonSize::Small);
    assert_eq!(ButtonSize::Small.metrics().padding_with_icon, 16.0);
}

#[test]
fn button_and_icon_button_read_one_height_table() {
    for ((button, icon), step) in SIZES.iter().zip(ICON_SIZES).zip(SIZE_SCALE) {
        let b = button.metrics();
        let i = icon.metrics(IconButtonWidth::Default);
        assert_eq!(b.container_height, step.container_height);
        assert_eq!(i.container_height, step.container_height);
        assert_eq!(b.pressed_corner, i.pressed_corner);
        assert_eq!(b.outline_width, i.outline_width);
        assert_eq!(button.scale_index(), icon.scale_index());
    }
}

/// Lays `button` out alone and returns its box.
fn laid_out(button: Md3Button) -> (Box<dyn Widget>, LayoutRect) {
    let id = button.id();
    let mut root: Box<dyn Widget> = Box::new(button);
    let frame = render(&mut root, &ThemeManager::default());
    let rect = *frame.boxes.get(&id).expect("laid out");
    (root, rect)
}

#[test]
fn each_size_lays_out_at_its_height_with_its_label_type() {
    let theme = ThemeManager::default();
    for size in SIZES {
        let (root, rect) = laid_out(
            Md3Button::new("Go", ButtonVariant::Filled)
                .with_size(size)
                // Room for the label whatever the test fonts measure.
                .with_full_width(true),
        );
        assert_eq!(rect.height, size.metrics().container_height, "{size:?}");
        let mut text = Vec::new();
        root.render_text(rect, rect, &theme, &mut text);
        let label = text
            .first()
            .unwrap_or_else(|| panic!("{size:?}: no label, box {rect:?}"));
        let role = iron_engine_core::core::metrics::UiMetrics::default()
            .type_style(size.metrics().label_role);
        assert_eq!(label.size_pt, role.size, "{size:?}");
    }
}

#[test]
fn icons_follow_the_size() {
    let theme = ThemeManager::default();
    let (root, rect) = laid_out(
        Md3Button::new("Add", ButtonVariant::Tonal)
            .with_icon(md3_icons::Md3IconPaths::ADD)
            .with_size(ButtonSize::Large),
    );
    let mut text = Vec::new();
    root.render_text(rect, rect, &theme, &mut text);
    let icon = text
        .iter()
        .find(|c| c.icon_path.is_some())
        .expect("the icon");
    assert_eq!(icon.size_pt, 32);
    // The content is centred in the box: the icon starts at least the large
    // padding in, exactly there when the label measures nothing.
    assert!(
        icon.x >= rect.x + 48.0 - 0.01,
        "the large padding: {} vs {}",
        icon.x,
        rect.x
    );
    if !text_measures() {
        assert_eq!(icon.x, rect.x + 48.0, "the large padding");
    }
}

/// Whether the fonts in this build give text a width. The test binary alone
/// has none; built with other crates of the workspace (feature unification)
/// it may load real fonts.
fn text_measures() -> bool {
    let (_, short) = laid_out(Md3Button::new("a", ButtonVariant::Filled));
    let (_, long) = laid_out(Md3Button::new("aaaaaaaaaaaa", ButtonVariant::Filled));
    long.width > short.width
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn default_buttons() -> Vec<Md3Button> {
    use md3_icons::Md3IconPaths;
    vec![
        Md3Button::new("Save", ButtonVariant::Filled),
        Md3Button::new("Send a longer label", ButtonVariant::Outlined),
        Md3Button::new("Add", ButtonVariant::Tonal).with_icon(Md3IconPaths::ADD),
        Md3Button::new("Open", ButtonVariant::Text)
            .with_icon(Md3IconPaths::SEARCH)
            .with_trailing_icon(Md3IconPaths::ADD),
        Md3Button::new("Wide", ButtonVariant::Elevated).with_full_width(true),
        Md3Button::new("", ButtonVariant::Filled).with_icon(Md3IconPaths::ADD),
    ]
}

/// Box, primitives, text and focus ring of a button laid out alone.
fn paint_digest(button: Md3Button) -> String {
    let theme = ThemeManager::default();
    let id = button.id();
    let mut root: Box<dyn Widget> = Box::new(button);
    let frame = render(&mut root, &theme);
    let rect = *frame.boxes.get(&id).expect("laid out");
    let mut text = Vec::new();
    root.render_text(rect, rect, &theme, &mut text);
    let ring = root.focus_ring(rect, &theme);
    // Letters without an outline or a gradient: the field came after the
    // digests below and says nothing about them.
    let text = format!("{text:?}").replace(", ink: None", "");
    format!("{rect:?}|{:?}|{text}|{ring:?}", frame.primitives)
}

/// Digests of [`default_buttons`] painted by the library before `ButtonSize`
/// existed (commit 20ee189d), by the same `paint_digest`.
const BEFORE_SIZES: [u64; 6] = [
    0x278c_e8d3_e484_da3a,
    0xd1c5_28bb_b986_e2b0,
    0x4768_e8d5_0c81_4758,
    0x523b_d950_333b_45af,
    0x39c3_0568_3c3d_cb9e,
    0x122a_ec1c_4d41_83be,
];

#[test]
fn the_default_size_paints_exactly_as_before() {
    let digests: Vec<u64> = default_buttons()
        .into_iter()
        .map(|b| fnv(&paint_digest(b)))
        .collect();
    // The digests were recorded without fonts; with real fonts the label
    // measures and only the comparison below holds.
    if !text_measures() {
        assert_eq!(digests, BEFORE_SIZES);
    }
    // `Small` written out is the default.
    for (plain, small) in default_buttons().into_iter().zip(default_buttons()) {
        assert_eq!(
            paint_digest(plain),
            paint_digest(small.with_size(ButtonSize::Small))
        );
    }
}

/// The container's radii after holding a press for a while.
fn pressed_radii(size: ButtonSize) -> ([f32; 4], [f32; 4], FocusRing) {
    let theme = ThemeManager::default();
    let (mut root, rect) =
        laid_out(Md3Button::new("Hold", ButtonVariant::Outlined).with_size(size));
    let rest = root
        .as_any()
        .downcast_ref::<Md3Button>()
        .expect("button")
        .corner_radii(&theme, rect.height)
        .to_array();
    let (x, y) = (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
    root.handle_event(&DomEvent::pointer_down(x, y, 0), rect);
    for _ in 0..60 {
        tick_child(root.as_mut(), 0.016);
    }
    let pressed = root
        .as_any()
        .downcast_ref::<Md3Button>()
        .expect("button")
        .corner_radii(&theme, rect.height)
        .to_array();
    let ring = root.focus_ring(rect, &theme);
    (rest, pressed, ring)
}

#[test]
fn the_press_morph_and_the_focus_ring_follow_the_size() {
    let theme = ThemeManager::default();
    for size in SIZES {
        let h = size.metrics().container_height;
        let (rest, pressed, ring) = pressed_radii(size);
        assert_eq!(rest, [h * 0.5; 4], "{size:?}: round at rest");
        let expected = theme
            .tokens()
            .shape
            .radius(size.metrics().pressed_corner, h);
        for r in pressed {
            assert!(
                (r - expected).abs() < 0.5,
                "{size:?}: {pressed:?} vs {expected}"
            );
        }
        match ring {
            FocusRing::Shape { radii, .. } => assert_eq!(radii, pressed, "{size:?}"),
            FocusRing::Own => panic!("the button uses the central ring"),
        }
    }
}

#[test]
fn set_size_changes_the_size() {
    let mut button = Md3Button::new("a", ButtonVariant::Filled);
    assert_eq!(button.size(), ButtonSize::Small);
    button.set_size(ButtonSize::Medium);
    assert_eq!(button.size(), ButtonSize::Medium);
}
