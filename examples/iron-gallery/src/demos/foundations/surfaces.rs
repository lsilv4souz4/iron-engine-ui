//! Composition of public library APIs; no local widget or shader implementation.
use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::page::Page;
use crate::template::{section, Playground};
use iron_engine_ui::core::test_tag::TestTagExt;
use iron_engine_ui::css::Overflow;
use iron_engine_ui::design::app_style::{BorderRole, FillRole, StyleOverride};
use iron_engine_ui::design::color::{contrast_ratio, readable_foreground, Argb, Oklch};
use iron_engine_ui::design::{ColorRole, VisualProfile};
use iron_engine_ui::layout::AlignItems;
use iron_engine_ui::prelude::motion::*;
use iron_engine_ui::prelude::*;
use md3_icons::Md3IconPaths;

/// Colored stripes behind the material: the blur only shows over a backdrop.
fn stripes_backdrop() -> FlexContainer {
    let mut stripes = FlexContainer::row();
    stripes.style = stripes
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(340.0));
    for index in 0..30 {
        let mut style = FlexDivStyle::col()
            .with_width(CssValue::Dp(16.0))
            .with_height(CssValue::Percent(100.0));
        style.flex_grow = 1.0;
        style.flex_shrink = 0.0;
        stripes.add_child(
            Md3Surface {
                bg_color: Some(if index % 2 == 0 {
                    Argb::from_rgb(57, 112, 199)
                } else {
                    Argb::from_rgb(228, 170, 100)
                }),
                flex_style: style,
                ..Default::default()
            }
            .with_style(
                iron_engine_ui::design::app_style::StyleOverride::NONE
                    .corner(iron_engine_ui::design::tokens::CornerRole::None),
            ),
        );
    }
    stripes
}

/// Material playground: blur radius and reduced transparency.
pub fn build_material_playground() -> Box<dyn Widget> {
    let blur = Signal::new(16.0f32);
    let reduced = Signal::new(false);
    let key = move || {
        (
            blur.try_get().unwrap_or(16.0),
            reduced.try_get().unwrap_or(false),
        )
    };
    Playground::new(key, |&(blur, reduced)| {
        let mut stage = FlexContainer::col();
        stage.style = stage
            .style
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(340.0));
        stage.style.flex_shrink = 0.0;
        let style = FlexDivStyle::col()
            .with_position(LayoutPosition::Absolute)
            .with_inset(
                CssValue::Dp(24.0),
                CssValue::Auto,
                CssValue::Auto,
                CssValue::Dp(16.0),
            )
            .with_width(CssValue::Percent(85.0))
            .with_height(CssValue::Dp(200.0))
            .with_padding_all(16.0);
        let material = Md3Material::new(
            MaterialStyle {
                radius: blur,
                reduced_transparency: reduced,
                tint: [0.9, 0.9, 0.9, 0.35],
                ..Default::default()
            },
            Md3Text::new(tr("Library material")),
        )
        .with_theme_surface()
        .with_layout_style(style);
        stage.add_child(stripes_backdrop());
        stage.add_child(material);
        Box::new(stage)
    })
    .slider(tr("Blur (dp)"), 0.0, 32.0, blur)
    .switch(tr("Reduced transparency"), reduced)
    .code(move || {
        let (blur, reduced) = key();
        format!(
            "let material = Md3Material::new(\n    MaterialStyle {{ radius: {blur:.0}.0, reduced_transparency: {reduced}, tint: [0.9, 0.9, 0.9, 0.35], ..Default::default() }},\n    content,\n)\n.with_theme_surface();"
        )
    })
    .build()
}

/// Corners playground: geometry (circular or G2) and radius.
pub fn build_geometry_playground() -> Box<dyn Widget> {
    let geometry = Signal::new(1usize);
    let radius = Signal::new(28.0f32);
    let key = move || {
        (
            geometry.try_get().unwrap_or(1),
            radius.try_get().unwrap_or(28.0),
        )
    };
    Playground::new(key, |&(index, radius)| {
        let corner_geometry = if index == 0 {
            CornerGeometry::Circular
        } else {
            CornerGeometry::Continuous
        };
        Box::new(Md3Surface {
            corner_geometry,
            bg_color: Some(Argb::from_rgb(103, 80, 164)),
            flex_style: FlexDivStyle::col()
                .with_width(CssValue::Dp(200.0))
                .with_height(CssValue::Dp(140.0)),
            ..Default::default()
        }
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE
                .radii(iron_engine_ui::design::tokens::CornerRadius4::all(radius))
                .border(iron_engine_ui::design::app_style::BorderRole::Outline, 2.0),
        ))
    })
    .select(
        tr("Geometry"),
        &[tr("Circular"), tr("Continuous G2")],
        geometry,
    )
    .slider(tr("Radius (dp)"), 0.0, 64.0, radius)
    .code(move || {
        let (index, radius) = key();
        let name = if index == 0 { "Circular" } else { "Continuous" };
        format!(
            "let surface = Md3Surface {{\n    corner_radii: CornerRadius4::all({radius:.0}.0),\n    corner_geometry: CornerGeometry::{name},\n    ..Default::default()\n}};"
        )
    })
    .build()
}

pub fn build_material_demo() -> Box<dyn Widget> {
    let radius = Signal::new(16.0f32);
    let reduced = Signal::new(false);
    let background = MotionController::default();
    let mut controls = wrap_row(8.0);
    for value in [0.0, 8.0, 24.0] {
        let state = radius;
        controls.add_child(
            Md3Button::new(format!("Blur {value:.0} dp"), ButtonVariant::Tonal).with_on_click(
                move || {
                    state.set_if_changed(value);
                },
            ),
        );
    }
    let move_bg = background.clone();
    controls.add_child(
        Md3Button::new(tr("Move backdrop"), ButtonVariant::Outlined)
            .with_on_click(move || move_bg.reverse()),
    );
    let reduce = reduced;
    controls.add_child(
        Md3Button::new(tr("Reduced transparency"), ButtonVariant::Outlined)
            .with_on_click(move || reduce.set(!reduce.get())),
    );
    let backdrop = Md3Transform::new(Affine2::IDENTITY, stripes_backdrop())
        .with_layout_style(FlexDivStyle::col().with_width(CssValue::Percent(120.0)))
        .with_motion(
            background,
            TransformPose::default(),
            TransformPose {
                translation: [-24.0, 0.0],
                ..Default::default()
            },
        );
    let actions = Signal::new(0u32);
    let increment = actions;
    let action_count = actions;
    let content = Md3Card::new(CardVariant::Filled)
        .with_child(Md3Text::new(tr("Library material")))
        .with_child(Md3TextField::new(tr("Text stays sharp")))
        .with_child(
            Md3Button::new(tr("Interactive component"), ButtonVariant::Filled)
                .with_on_click(move || increment.set(increment.get() + 1)),
        )
        .with_child(DynamicView::new(
            move || action_count.get(),
            |value| {
                vec![Box::new(Md3Text::new(if is_pt() {
                    format!("Ações no material: {value}")
                } else {
                    format!("Actions on the material: {value}")
                })) as Box<dyn Widget>]
            },
        ));
    let style = FlexDivStyle::col()
        .with_position(LayoutPosition::Absolute)
        .with_inset(
            CssValue::Dp(24.0),
            CssValue::Auto,
            CssValue::Auto,
            CssValue::Dp(16.0),
        )
        .with_width(CssValue::Percent(85.0))
        .with_height(CssValue::Dp(290.0))
        .with_padding_all(16.0);
    let material = Md3Material::new(
        MaterialStyle {
            tint: [0.9, 0.9, 0.9, 0.35],
            ..Default::default()
        },
        content,
    )
    .with_theme_surface()
    .with_layout_style(style);
    // The radius and the reduced transparency are declared layout
    // inputs (applied when they change, not polled on every layout).
    let material = StateObserver::new(material, |_| {})
        .with_layout_input(
            move || radius.get(),
            |surface, radius| {
                surface.material_mut().radius = radius;
            },
        )
        .with_layout_input(
            move || reduced.get(),
            |surface, reduced| {
                surface.material_mut().reduced_transparency = reduced;
            },
        );
    let mut stage = FlexContainer::col();
    stage.style = stage
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(340.0));
    stage.style.flex_shrink = 0.0;
    stage.add_child(backdrop);
    stage.add_child(material);
    Box::new(FlexContainer::col().with_child(Md3Text::new(tr("The material captures the backdrop before painting the field and the button. Move the backdrop and compare the radii; the opaque fallback keeps the components usable.")))
        .with_child(section(tr("Controls"), "", controls))
        .with_child(section(tr("Material over the backdrop"), "", stage)))
}

pub fn build_geometry_demo() -> Box<dyn Widget> {
    let geometry = Signal::new(CornerGeometry::Continuous);
    let mut buttons = FlexContainer::row();
    buttons.style.gap_col = CssValue::Dp(12.0);
    for (label, value) in [
        (tr("Circular"), CornerGeometry::Circular),
        (tr("Continuous G2"), CornerGeometry::Continuous),
    ] {
        let state = geometry;
        buttons.add_child(
            Md3Button::new(label, ButtonVariant::Tonal).with_on_click(move || {
                state.set_if_changed(value);
            }),
        );
    }
    let mut samples = AdaptiveBox::new(480.0);
    samples.style.gap_col = CssValue::Dp(16.0);
    samples.style.gap_row = CssValue::Dp(16.0);
    for radius in [12.0, 28.0, 48.0] {
        let surface = Md3Surface {
            bg_color: Some(Argb::from_rgb(103, 80, 164)),
            flex_style: FlexDivStyle::col()
                .with_width(CssValue::Dp(140.0))
                .with_height(CssValue::Dp(110.0)),
            ..Default::default()
        }
        .with_style(
            iron_engine_ui::design::app_style::StyleOverride::NONE
                .radii(iron_engine_ui::design::tokens::CornerRadius4::all(radius))
                .border(iron_engine_ui::design::app_style::BorderRole::Outline, 2.0),
        );
        let state = geometry;
        samples.add_child(
            FlexContainer::col()
                .with_child(Md3Text::new(if is_pt() {
                    format!("Raio {radius} dp")
                } else {
                    format!("Radius {radius} dp")
                }))
                .with_child(StateObserver::new(surface, |_| {}).with_layout_input(
                    move || state.get(),
                    |surface, geometry| surface.corner_geometry = geometry,
                )),
        );
    }
    Box::new(FlexContainer::col().with_child(Md3Text::new(tr("Superellipse with exponent four, with a continuous curvature transition to the sides. Switch to compare.")))
        .with_child(section(tr("Controls"), "", buttons))
        .with_child(section(tr("Radii"), "", samples))
        .with_child(section(
            tr("Colors by theme role"),
            tr("Background and border come from scheme roles, read at paint time: switch light/dark and the colors change without rebuilding the tree."),
            role_surfaces(),
        )))
}

/// Background and border roles of [`Md3Surface`] used in the sample (background, border, label).
type RolePair = (FillRole, BorderRole, &'static str);
const ROLE_SURFACES: [RolePair; 3] = [
    (
        FillRole::ContainerHigh,
        BorderRole::OutlineVariant,
        "surface_container_high · outline_variant",
    ),
    (
        FillRole::SecondaryContainer,
        BorderRole::Secondary,
        "secondary_container · secondary",
    ),
    (
        FillRole::TertiaryContainer,
        BorderRole::Tertiary,
        "tertiary_container · tertiary",
    ),
];

/// Surfaces whose fill and border are roles of the style.
fn role_surfaces() -> AdaptiveBox {
    let mut row = AdaptiveBox::new(480.0);
    row.style.gap_col = CssValue::Dp(16.0);
    row.style.gap_row = CssValue::Dp(16.0);
    for (bg, border, label) in ROLE_SURFACES {
        let surface = Md3Surface {
            flex_style: FlexDivStyle::col()
                .with_width(CssValue::Dp(140.0))
                .with_height(CssValue::Dp(72.0)),
            ..Default::default()
        }
        .with_style(StyleOverride::NONE.fill(bg).border(border, 2.0));
        row.add_child(
            FlexContainer::col()
                .with_child(Md3Text::new(label))
                .with_child(surface),
        );
    }
    row
}

pub fn build_perceptual_color_demo() -> Box<dyn Widget> {
    let seed = Signal::new(Argb::from_rgb(103, 80, 164));
    let mut controls = FlexContainer::row();
    controls.style.gap_col = CssValue::Dp(8.0);
    for (label, color) in [
        (tr("Purple"), Argb::from_rgb(103, 80, 164)),
        (tr("Blue"), Argb::from_rgb(0, 80, 220)),
        (tr("Green"), Argb::from_rgb(0, 160, 90)),
    ] {
        let state = seed;
        controls.add_child(
            Md3Button::new(label, ButtonVariant::Tonal).with_on_click(move || {
                state.set_if_changed(color);
            }),
        );
    }
    let read = seed;
    let build = seed;
    let palette = DynamicView::new(
        move || read.get(),
        move |_| {
            let base = Oklch::from_argb(build.get());
            (1..=9)
                .map(|step| {
                    let color = Oklch {
                        lightness: step as f64 / 10.0,
                        ..base
                    }
                    .to_argb(255)
                    .unwrap_or(Argb::BLACK);
                    let foreground =
                        readable_foreground(color, Argb::WHITE, 4.5).unwrap_or(Argb::BLACK);
                    let ratio = contrast_ratio(color, foreground).unwrap_or(1.0);
                    let label = Md3Text::new(if is_pt() {
                        format!(
                            "{} · contraste {:.2}:1 · L {:.1}",
                            color.to_hex(),
                            ratio,
                            step as f64 / 10.0
                        )
                    } else {
                        format!(
                            "{} · contrast {:.2}:1 · L {:.1}",
                            color.to_hex(),
                            ratio,
                            step as f64 / 10.0
                        )
                    })
                    .with_color(foreground);
                    let mut card = Md3Card::new(CardVariant::Filled).with_bg_color(color);
                    card.add_child(label);
                    Box::new(card) as Box<dyn Widget>
                })
                .collect()
        },
    );
    Box::new(FlexContainer::col().with_child(Md3Text::new(tr("OKLCH palette with chroma reduction to sRGB. The text is chosen by the contrast of the opaque pair.")))
        .with_child(section(tr("Controls"), "", controls))
        .with_child(section(tr("Palette"), "", palette)))
}

pub const PAGE_MATERIALS: Page = Page::new("materials",build_material_demo,GallerySection::Foundations,"Shape and surface","Optical materials","Ordered backdrop blur, sharp content and opaque fallback.","let surface = Md3Material::new(MaterialStyle::default(), form)\n    .with_theme_surface(); // WinitApp composes it automatically").with_playground(build_material_playground);

pub const PAGE_CONTINUOUS_GEOMETRY: Page = Page::new(
    "continuous_geometry",
    build_geometry_demo,
    GallerySection::Foundations,
    "Shape and surface",
    "Continuous G2 corners",
    "Circular corners and the library's superellipse, compared on the same screen.",
    "let surface = Md3Surface::default()\n    .with_corner_geometry(CornerGeometry::Continuous)\n    .with_bg_role(|s| s.secondary_container)\n    .with_border_role(|s| s.secondary);",
)
.with_playground(build_geometry_playground);

pub const PAGE_PERCEPTUAL_COLOR: Page = Page::new("perceptual_color",build_perceptual_color_demo,GallerySection::Foundations,"Color and theme","Perceptual OKLCH colors","Gamut mapping and contrast of opaque pairs.","let color = Oklch::from_argb(seed).to_argb(255).unwrap_or(seed);\nlet text = readable_foreground(background, preferred, 4.5)\n    .unwrap_or(Argb::from_rgb(0, 0, 0));");

/// Size of the picture behind the glass, in pixels.
const RIBBONS: (u32, u32) = (1560, 450);

/// Ribbons over a gradient: curves, thin bright lines, bright and dark areas
/// and saturated color, so the bend, the parted colors and the adaptation of
/// the glass all show. Drawn once.
fn ribbons() -> std::sync::Arc<[u8]> {
    static PIXELS: std::sync::OnceLock<std::sync::Arc<[u8]>> = std::sync::OnceLock::new();
    PIXELS.get_or_init(|| paint_ribbons().into()).clone()
}

fn paint_ribbons() -> Vec<u8> {
    // Height, slope, swing, waves and half width of each ribbon, and its color.
    const BANDS: [([f32; 5], [f32; 3]); 5] = [
        ([0.16, 0.10, 0.12, 1.3, 0.050], [0.90, 0.22, 0.27]),
        ([0.40, -0.18, 0.16, 1.0, 0.075], [0.08, 0.09, 0.11]),
        ([0.62, 0.22, 0.10, 1.7, 0.040], [1.00, 0.79, 0.24]),
        ([0.80, -0.10, 0.14, 1.2, 0.085], [0.16, 0.62, 0.56]),
        ([0.30, 0.45, 0.08, 2.1, 0.030], [0.51, 0.22, 0.93]),
    ];
    let (width, height) = RIBBONS;
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let u = x as f32 / width as f32;
            let v = y as f32 / height as f32;
            let mut color = [0.95 - 0.55 * u, 0.93 - 0.42 * u, 0.90 - 0.18 * u - 0.1 * v];
            for ([at, slope, swing, waves, half], ink) in BANDS {
                let turn = (u * waves + at) * std::f32::consts::TAU;
                let center = at + slope * (u - 0.5) + swing * turn.sin();
                let across = (v - center) / half;
                // Half a pixel of soft edge, a shaded body and a bright line.
                let cover = ((1.0 - across.abs()) * half * height as f32 + 0.5).clamp(0.0, 1.0);
                let body = 0.62 + 0.38 * (1.0 - across * across).max(0.0);
                let line = (-((across + 0.45) * 7.0).powi(2)).exp() * 0.75;
                for (channel, ink) in color.iter_mut().zip(ink) {
                    let lit = ink * body + (1.0 - ink * body) * line;
                    *channel += (lit - *channel) * cover;
                }
            }
            pixels.extend(color.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8));
            pixels.push(255);
        }
    }
    pixels
}

/// The ribbons, as wide as the stage that moves them.
fn color_backdrop() -> Md3Image {
    let (width, height) = RIBBONS;
    Md3Image::new(ImageSource::rgba(width, height, ribbons()))
        .with_fit(Fit::Cover)
        .decorative()
        .with_layout_style(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Dp(300.0)),
        )
}

/// A moving backdrop and one glass element laid over it.
fn glass_stage(glass: impl Widget + 'static, background: MotionController) -> FlexContainer {
    let backdrop = Md3Transform::new(Affine2::IDENTITY, color_backdrop())
        .with_layout_style(FlexDivStyle::col().with_width(CssValue::Percent(130.0)))
        .with_motion(
            background,
            TransformPose::default(),
            TransformPose {
                translation: [-120.0, 0.0],
                ..Default::default()
            },
        );
    let mut stage = FlexContainer::col();
    stage.style = stage
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(300.0))
        .with_overflow(Overflow::Hidden);
    stage.style.flex_shrink = 0.0;
    stage.add_child(backdrop);
    stage.add_child(glass);
    stage
}

fn floating(top: f32, left: f32, width: CssValue, height: f32) -> FlexDivStyle {
    FlexDivStyle::row()
        .with_position(LayoutPosition::Absolute)
        .with_inset(
            CssValue::Dp(top),
            CssValue::Auto,
            CssValue::Auto,
            CssValue::Dp(left),
        )
        .with_width(width)
        .with_height(CssValue::Dp(height))
        .with_padding(0.0, 20.0, 0.0, 20.0)
}

/// A floating surface at 48 dp from the start, `width` dp wide or what a
/// narrow stage has left of it.
fn floating_up_to(top: f32, width: f32, height: f32) -> FlexDivStyle {
    let mut style = floating(top, 48.0, CssValue::Dp(width), height);
    style.max_width = CssValue::Percent(80.0);
    style
}

/// One button that opens into a row of them, each with its own piece of glass.
fn glass_group_stage(background: MotionController) -> FlexContainer {
    let open = Signal::new(false);
    let icon = |path, label| Md3IconButton::new(path, tr(label));
    let group = Md3GlassGroup::new(GlassVariant::Regular)
        .with_layout_style(
            floating(120.0, 48.0, CssValue::Auto, 56.0)
                .with_padding(0.0, 0.0, 0.0, 0.0)
                .with_gap(8.0),
        )
        .with_interactive(true)
        .with_item(
            icon(Md3IconPaths::ADD, "More actions").with_on_click(move || open.set(!open.get())),
        );
    let group = StateObserver::new(group, |_| {}).with_layout_input(
        move || open.get(),
        move |group: &mut Md3GlassGroup, open| {
            group.truncate_items(1);
            if open {
                group.add_item(icon(Md3IconPaths::EDIT, "Edit"));
                group.add_item(icon(Md3IconPaths::SHARE, "Share"));
                group.add_item(icon(Md3IconPaths::FAVORITE, "Favorite"));
            }
        },
    );
    glass_stage(group, background)
}

/// A blur that fades across the surface, and fine noise over it.
fn fading_blur(background: MotionController) -> FlexContainer {
    let fading = Signal::new(true);
    let grain = Signal::new(0.0f32);
    let surface = Md3Material::new(
        MaterialStyle {
            radius: 24.0,
            ..Default::default()
        },
        Md3Text::new(tr("Text over the blur")),
    )
    .with_theme_surface()
    .with_layout_style(
        floating(24.0, 24.0, CssValue::Percent(80.0), 240.0)
            .with_align_items(AlignItems::FlexStart)
            .with_padding_all(20.0),
    );
    let surface = StateObserver::new(surface, |_| {}).with_layout_input(
        move || (fading.get(), grain.get()),
        |surface: &mut Md3Material, (fading, grain)| {
            let style = surface.material_mut();
            style.ramp = fading.then(|| MaterialRamp::from_edge(MaterialEdge::Top));
            style.grain = grain;
        },
    );
    let mut view = FlexContainer::col();
    view.style = view.style.with_gap(12.0);
    let mut progressive = wrap_row(12.0)
        .with_child(Md3Switch::new(fading).with_label(tr("Progressive blur")))
        .with_child(Md3Text::new(tr("Progressive blur")));
    progressive.style.align_items = Some(AlignItems::Center);
    view.with_child(progressive)
        .with_child(Md3Text::new(tr("Grain")))
        .with_child(
            Md3Slider::new(tr("Grain"), 0.0, 1.0, 0.0)
                .with_on_change(move |value| grain.set(value)),
        )
        .with_child(glass_stage(surface, background))
}

/// A list that blurs as it goes under the bar laid over it.
fn scroll_edge_stage() -> FlexContainer {
    let mut lines = FlexContainer::col();
    lines.style = lines
        .style
        .with_gap(12.0)
        .with_padding(72.0, 24.0, 24.0, 24.0);
    for line in 1..=24 {
        lines.add_child(Md3Text::new(format!("{} {line}", tr("Line"))));
    }
    let bar = FlexContainer::new(floating(0.0, 0.0, CssValue::Percent(100.0), 64.0).with_gap(8.0))
        .with_child(Md3Text::new(tr("Scroll the list")));
    let mut stage = FlexContainer::col();
    stage.style = stage
        .style
        .with_width(CssValue::Percent(100.0))
        .with_height(CssValue::Dp(300.0));
    stage.style.flex_shrink = 0.0;
    stage
        .with_child(
            Md3ScrollView::new(lines).with_edge_effect(ScrollEdgeEffect::soft(64.0).with_end(40.0)),
        )
        .with_child(bar)
}

/// Controls on glass whose handles turn into a clear lens while held.
fn lens_controls(background: MotionController) -> impl Widget {
    let mut panel = Md3Material::glass(
        GlassVariant::Regular,
        FlexContainer::new(
            FlexDivStyle::col()
                .with_width(CssValue::Percent(100.0))
                .with_gap(12.0),
        )
        .with_child(Md3Slider::new(tr("Volume"), 0.0, 1.0, 0.45).with_test_tag("glass.lens.volume"))
        .with_child(Md3RangeSlider::new(
            tr("Price range"),
            0.0,
            100.0,
            (20.0, 70.0),
        ))
        .with_child(
            Md3Switch::new(true)
                .with_label(tr("Wi-Fi"))
                .with_test_tag("glass.lens.wifi"),
        ),
    )
    .with_layout_style(floating(24.0, 24.0, CssValue::Percent(80.0), 220.0).with_padding_all(24.0));
    panel.material_mut().corner_radius = 28.0;
    ThemeScope::new(
        ThemeOverride::new().with_profile(&VisualProfile::md3_glass()),
        glass_stage(panel, background),
    )
}

/// The optics of one piece of glass, changed live.
fn glass_lab(background: MotionController) -> FlexContainer {
    let tuning = Signal::new(GlassTuning::NONE);
    let mut lens = Md3Material::glass(
        GlassVariant::Clear,
        Md3Text::new(tr("Move the sliders below")),
    )
    .with_interactive(true)
    .with_layout_style(floating_up_to(76.0, 360.0, 148.0).with_align_items(AlignItems::Center));
    lens.material_mut().corner_radius = 40.0;
    let lens = StateObserver::new(lens, |_| {}).with_layout_input(
        move || tuning.get(),
        |surface: &mut Md3Material, tuning| surface.set_glass_tuning(tuning),
    );
    type Knob = (&'static str, f32, f32, fn(GlassTuning, f32) -> GlassTuning);
    const KNOBS: [Knob; 6] = [
        ("Blur", 32.0, 0.0, GlassTuning::with_blur),
        ("Lens", 48.0, 24.0, GlassTuning::with_lens),
        ("Color dispersion", 1.0, 0.2, GlassTuning::with_dispersion),
        ("Edge light", 1.0, 0.8, GlassTuning::with_specular),
        ("Light all around", 1.0, 0.3, GlassTuning::with_rim),
        ("Shadow", 1.0, 0.2, GlassTuning::with_shadow),
    ];
    let mut knobs = wrap_row(16.0);
    for (name, max, start, set) in KNOBS {
        let mut knob = FlexContainer::col()
            .with_child(Md3Text::new(tr(name)))
            .with_child(
                Md3Slider::new(tr(name), 0.0, max, start)
                    .with_on_change(move |value| tuning.set(set(tuning.get(), value))),
            );
        knob.style = knob.style.with_width(CssValue::Dp(240.0));
        knobs.add_child(knob);
    }
    let mut lab = FlexContainer::col();
    lab.style = lab.style.with_gap(12.0);
    lab.with_child(glass_stage(lens, background))
        .with_child(knobs)
}

pub fn build_glass_demo() -> Box<dyn Widget> {
    let background = MotionController::default();
    let dimming = Signal::new(false);
    let mut controls = wrap_row(8.0);
    let move_bg = background.clone();
    controls.add_child(
        Md3Button::new(tr("Move backdrop"), ButtonVariant::Outlined)
            .with_on_click(move || move_bg.reverse()),
    );
    let dim = dimming;
    controls.add_child(
        Md3Button::new(tr("Darken the clear glass"), ButtonVariant::Outlined)
            .with_on_click(move || dim.set(!dim.get())),
    );

    // Regular: a bar with text, lighting up where it is pressed. The text
    // takes what the button leaves and wraps there.
    let mut bar_text =
        FlexContainer::col().with_child(Md3Text::new(tr("Glass bar: touch to light up")));
    bar_text.style = bar_text
        .style
        .with_flex_grow(1.0)
        .with_flex_basis(CssValue::Dp(0.0));
    bar_text.style.min_width = CssValue::Dp(0.0);
    let mut bar = Md3Material::glass(
        GlassVariant::Regular,
        FlexContainer::new(
            FlexDivStyle::space_between()
                .with_width(CssValue::Percent(100.0))
                .with_align_items(AlignItems::Center),
        )
        .with_child(bar_text)
        .with_child(Md3Button::new(tr("Action"), ButtonVariant::Text)),
    )
    .with_interactive(true)
    .with_layout_style({
        // As tall as the text it holds, from the height of a bar.
        let mut style = floating(24.0, 24.0, CssValue::Percent(80.0), 64.0)
            .with_align_items(AlignItems::Center)
            .with_padding(8.0, 20.0, 8.0, 20.0);
        style.height = CssValue::Auto;
        style.min_height = CssValue::Dp(64.0);
        style
    });
    bar.material_mut().corner_radius = 32.0;

    // Clear: media controls over the picture, optional dimming layer.
    let mut controls_pill = Md3Material::glass(
        GlassVariant::Clear,
        FlexContainer::new(
            FlexDivStyle::space_between()
                .with_width(CssValue::Percent(100.0))
                .with_height(CssValue::Percent(100.0)),
        )
        .with_child(Md3Text::new(tr("Play · 01:24 / 03:10"))),
    )
    .with_interactive(true)
    .with_layout_style(floating_up_to(120.0, 320.0, 56.0));
    controls_pill.material_mut().corner_radius = 28.0;
    let read = dimming;
    let clear = StateObserver::new(controls_pill, |_| {})
        .with_layout_input(move || read.get(), |surface, dim| surface.set_dimming(dim));

    // Ink that takes color from what is behind it, in three levels, under an
    // intensity that scales the glass of this stage.
    let intensity = Signal::new(1.0f32);
    let ink = |text, role| Md3Text::new(tr(text)).with_color_role(role);
    let mut inks = Md3Material::glass(
        GlassVariant::Regular,
        FlexContainer::col()
            .with_child(ink("Title over glass", ColorRole::VibrantPrimary))
            .with_child(ink("Supporting text", ColorRole::VibrantSecondary))
            .with_child(ink("Quiet detail", ColorRole::VibrantTertiary)),
    )
    .with_layout_style(floating_up_to(48.0, 320.0, 120.0));
    inks.material_mut().corner_radius = 24.0;
    let vibrant = FlexContainer::col()
        .with_child(
            Md3Slider::new(tr("Glass intensity"), 0.0, 1.0, 1.0)
                .with_on_change(move |value| intensity.set(value)),
        )
        .with_child(ThemeScope::new(
            Prop::derived(move || {
                ThemeOverride::default().with_glass_intensity(intensity.try_get().unwrap_or(1.0))
            }),
            glass_stage(inks, background.clone()),
        ));

    Box::new(
        crate::template::column(crate::template::GAP_PAGE)
            .with_child(Md3Text::new(tr(
                "Dynamic glass: blur, lens at the edges, edge light from the top left and adaptation to the backdrop so the text stays legible (minimum contrast of 4.5:1). Use it only on the navigation layer, never on content, and do not mix the variants on the same screen. Reduced transparency makes the glass opaque; high contrast makes it opaque with an outline. To see glass bars, menus and sheets, turn on Settings › Glass on components.",
            )))
            .with_child(section(tr("Controls"), "", controls))
            .with_child(section(
                tr("Regular (bars, menus, sheets with text)"),
                "",
                glass_stage(bar, background.clone()),
            ))
            .with_child(section(
                tr("Clear (only over photo and video)"),
                "",
                glass_stage(clear, background.clone()),
            ))
            .with_child(section(
                tr("Optics, live"),
                tr("Each slider changes one property of the glass above it."),
                glass_lab(background.clone()),
            ))
            .with_child(section(
                tr("Handles that turn into a lens"),
                tr("In the MD3Glass profile, hold or drag a handle: it lifts into clear glass that bends the track under it."),
                lens_controls(background.clone()),
            ))
            .with_child(section(
                tr("Ink that follows the backdrop, and glass intensity"),
                "",
                vibrant,
            ))
            .with_child(section(
                tr("Blur that fades, and fine grain"),
                tr("A progressive blur has no hard edge over the picture. A little grain hides the color bands of a wide blur; the slider goes far beyond that so it can be seen."),
                fading_blur(background.clone()),
            ))
            .with_child(section(
                tr("Pieces that join and part"),
                "",
                glass_group_stage(background),
            ))
            .with_child(section(
                tr("Content that blurs under a bar"),
                "",
                scroll_edge_stage(),
            )),
    )
}

pub const PAGE_GLASS: Page = Page::new(
    "glass",
    build_glass_demo,
    GallerySection::Foundations,
    "Shape and surface",
    "Glass",
    "Dynamic glass material, regular and clear, with accessibility rules.",
    "let bar = Md3Material::glass(GlassVariant::Regular, content)\n    .with_interactive(true);\n// Bars, menus and sheets:\n// DesignConfig::with_surface_group(SurfaceGroup::Navigation, glass)",
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::common::test_frame::Frame;

    #[test]
    fn surface_playgrounds_build_and_lay_out() {
        let builds: [fn() -> Box<dyn Widget>; 2] =
            [build_material_playground, build_geometry_playground];
        for build in builds {
            let mut root = build();
            let mut frame = Frame::default();
            frame.draw(&mut root);
            assert!(frame.text.iter().any(|t| t.text == "Properties"));
        }
    }

    /// The page surfaces paint the theme role and follow the light/dark switch
    /// in the same tree; the page goes idle after it settles.
    #[test]
    fn geometry_page_surfaces_paint_theme_roles_in_light_and_dark() {
        use iron_engine_ui::core::widget::RenderOutput;
        use iron_engine_ui::layout::LayoutEngine;

        let mut root = build_geometry_demo();
        let mut theme = ThemeManager::default();
        let paint = |root: &mut Box<dyn Widget>, theme: &ThemeManager| {
            let mut primitives = Vec::new();
            let mut boxes = LayoutBoxes::default();
            render_widget_tree(
                root,
                &mut LayoutEngine::new(),
                &CssContext::new(1280.0, 1800.0),
                theme,
                1280.0,
                1800.0,
                &mut RenderOutput::new(
                    &mut primitives,
                    &mut Vec::new(),
                    &mut Vec::new(),
                    &mut Vec::new(),
                    &mut Vec::new(),
                    &mut boxes,
                ),
            );
            primitives
        };
        for dark in [false, true] {
            theme.set_dark_mode(dark);
            let primitives = paint(&mut root, &theme);
            for (bg, border, label) in ROLE_SURFACES {
                let (bg, border) = (
                    bg.color(theme.scheme()).to_linear_f32_rgba(),
                    border.color(theme.scheme()).to_linear_f32_rgba(),
                );
                assert!(
                    primitives
                        .iter()
                        .any(|p| p.bg_color == bg && p.border_color == border),
                    "{label} (dark: {dark}) was not painted with the theme roles"
                );
            }
        }
        assert!((0..20).any(|_| !root.tick(1.0)), "the page settles");
        assert!(!root.tick(1.0), "idle at rest");
    }
}
